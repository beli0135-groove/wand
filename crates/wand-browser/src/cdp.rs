use std::path::PathBuf;
use std::time::{Duration, Instant};

use chromiumoxide::browser::{Browser, BrowserConfig};
use chromiumoxide::page::Page;
use chromiumoxide_cdp::cdp::browser_protocol::input::{
    DispatchMouseEventParams, DispatchMouseEventType, MouseButton,
};
use chromiumoxide_cdp::cdp::js_protocol::runtime::EvaluateParams;
use futures::StreamExt;
use tokio::task::JoinHandle;

use crate::{
    Browser as BrowserTrait, BrowserError, Button, ElementState, LoadWait, OpenOptions, SelectBy,
};

#[derive(Default)]
pub struct CdpBrowser {
    browser: Option<Browser>,
    page: Option<Page>,
    handler: Option<JoinHandle<()>>,
}

impl CdpBrowser {
    pub async fn load_html(&mut self, html: &str) -> Result<(), BrowserError> {
        self.page()?.set_content(html).await.map_err(cdp_err)?;
        Ok(())
    }

    fn page(&self) -> Result<&Page, BrowserError> {
        self.page
            .as_ref()
            .ok_or_else(|| BrowserError::new("browser is not open"))
    }

    fn page_open(&self) -> Result<(), BrowserError> {
        if self.page.is_some() {
            Ok(())
        } else {
            Err(BrowserError::new("no page is open"))
        }
    }

    async fn eval_json(&self, expression: String) -> Result<serde_json::Value, BrowserError> {
        let params = EvaluateParams::builder()
            .expression(expression)
            .await_promise(true)
            .return_by_value(true)
            .build()
            .map_err(BrowserError::new)?;
        let result = self.page()?.evaluate(params).await.map_err(cdp_err)?;
        result
            .into_value()
            .map_err(|err| BrowserError::new(err.to_string()))
    }
}

impl BrowserTrait for CdpBrowser {
    async fn open(&mut self, options: OpenOptions) -> Result<(), BrowserError> {
        if self.browser.is_some() {
            return Err(BrowserError::new("browser is already open"));
        }
        let (browser, mut handler) = if let Some(url) = options.attach {
            Browser::connect(url).await.map_err(cdp_err)?
        } else {
            let executable = find_chromium()
                .ok_or_else(|| BrowserError::new("chromium was not found on PATH"))?;
            let mut builder = BrowserConfig::builder().chrome_executable(executable);
            if !options.headless {
                builder = builder.with_head();
            }
            if let Some(profile) = options.profile {
                builder = builder.user_data_dir(profile);
            }
            let config = builder.build().map_err(BrowserError::new)?;
            Browser::launch(config).await.map_err(cdp_err)?
        };
        let handler = tokio::spawn(async move {
            while let Some(event) = handler.next().await {
                if event.is_err() {
                    break;
                }
            }
        });
        let page = browser.new_page("about:blank").await.map_err(cdp_err)?;
        self.browser = Some(browser);
        self.page = Some(page);
        self.handler = Some(handler);
        Ok(())
    }

    async fn close(&mut self) -> Result<(), BrowserError> {
        if let Some(browser) = self.browser.as_mut() {
            browser.close().await.map_err(cdp_err)?;
        }
        if let Some(handler) = self.handler.take() {
            handler.abort();
        }
        self.page = None;
        self.browser = None;
        Ok(())
    }

    async fn goto(&mut self, url: &str, wait: LoadWait) -> Result<(), BrowserError> {
        self.page()?.goto(url).await.map_err(cdp_err)?;
        if matches!(wait, LoadWait::Idle) {
            let _ = self
                .eval_json(
                    "(function(){return new Promise(function(resolve){requestIdleCallback(function(){resolve(true);},{timeout:1500});});})()"
                        .to_owned(),
                )
                .await?;
        }
        Ok(())
    }

    async fn click(
        &mut self,
        selector: &str,
        button: Button,
        count: u8,
        timeout: Duration,
    ) -> Result<(), BrowserError> {
        self.wait_for(selector, ElementState::Visible, timeout)
            .await?;
        let quoted =
            serde_json::to_string(selector).map_err(|err| BrowserError::new(err.to_string()))?;
        let _ = self
            .eval_json(format!(
                "(function(){{const el=document.querySelector({quoted}); if(el) el.scrollIntoView({{block:'center',inline:'center'}}); return true;}})()"
            ))
            .await?;
        let element = self.page()?.find_element(selector).await.map_err(cdp_err)?;
        let point = element.clickable_point().await.map_err(cdp_err)?;
        let mouse = mouse_button(button);
        let pressed = match button {
            Button::Left => 1,
            Button::Right => 2,
            Button::Middle => 4,
        };
        for index in 1..=count {
            self.page()?.move_mouse(point).await.map_err(cdp_err)?;
            self.dispatch_mouse(
                point.x,
                point.y,
                mouse.clone(),
                pressed,
                i64::from(index),
                true,
            )
            .await?;
            self.dispatch_mouse(point.x, point.y, mouse.clone(), 0, i64::from(index), false)
                .await?;
        }
        Ok(())
    }

    async fn fill(
        &mut self,
        selector: &str,
        text: &str,
        timeout: Duration,
    ) -> Result<(), BrowserError> {
        self.wait_for(selector, ElementState::Visible, timeout)
            .await?;
        let payload = serde_json::json!({ "sel": selector, "text": text });
        let ok = self
            .eval_json(format!(
                "(function(){{const p={payload}; const el=document.querySelector(p.sel); if(!el) return false; el.focus(); el.value=p.text; el.dispatchEvent(new Event('input',{{bubbles:true}})); el.dispatchEvent(new Event('change',{{bubbles:true}})); return true;}})()"
            ))
            .await?;
        if ok.as_bool() != Some(true) {
            return Err(BrowserError::new(format!("could not fill {selector}")));
        }
        Ok(())
    }

    async fn wait_for(
        &mut self,
        selector: &str,
        state: ElementState,
        timeout: Duration,
    ) -> Result<(), BrowserError> {
        let deadline = Instant::now() + timeout;
        let failure = format!("timed out waiting for {selector}");
        loop {
            let got = self.element_state(selector).await?;
            if matches_state(state, &got) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(BrowserError::new(failure));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn read(
        &mut self,
        selector: &str,
        attr: Option<&str>,
        timeout: Duration,
    ) -> Result<String, BrowserError> {
        self.wait_for(selector, ElementState::Attached, timeout)
            .await?;
        let payload = serde_json::json!({ "sel": selector, "attr": attr });
        let value = self
            .eval_json(format!(
                "(function(){{const p={payload}; const el=document.querySelector(p.sel); if(!el) return null; if(p.attr) return el.getAttribute(p.attr); return el.innerText;}})()"
            ))
            .await?;
        match value {
            serde_json::Value::String(text) => Ok(text),
            serde_json::Value::Null => Err(BrowserError::new(format!("could not read {selector}"))),
            other => Ok(other.to_string()),
        }
    }

    async fn select(
        &mut self,
        selector: &str,
        value: &str,
        by: SelectBy,
        timeout: Duration,
    ) -> Result<(), BrowserError> {
        self.wait_for(selector, ElementState::Visible, timeout)
            .await?;
        let by = match by {
            SelectBy::Value => "value",
            SelectBy::Label => "label",
        };
        let payload = serde_json::json!({ "sel": selector, "value": value, "by": by });
        let ok = self
            .eval_json(format!(
                "(function(){{const p={payload}; const el=document.querySelector(p.sel); if(!el||!el.options) return false; let found=false; for (const opt of el.options) {{ const hit=p.by==='label'?opt.label===p.value:opt.value===p.value; if(hit){{el.value=opt.value; found=true; break;}} }} if(!found) return false; el.dispatchEvent(new Event('input',{{bubbles:true}})); el.dispatchEvent(new Event('change',{{bubbles:true}})); return true;}})()"
            ))
            .await?;
        if ok.as_bool() != Some(true) {
            return Err(BrowserError::new(format!(
                "could not select {value} in {selector}"
            )));
        }
        Ok(())
    }

    async fn type_text(
        &mut self,
        selector: &str,
        text: &str,
        delay: Duration,
    ) -> Result<(), BrowserError> {
        self.page_open()?;
        self.wait_for(selector, ElementState::Visible, Duration::from_secs(10))
            .await?;
        let payload = serde_json::json!({ "sel": selector });
        let ok = self
            .eval_json(format!(
                "(function(){{const p={payload}; const el=document.querySelector(p.sel); if(!el) return false; el.focus(); return true;}})()"
            ))
            .await?;
        if ok.as_bool() != Some(true) {
            return Err(BrowserError::new(format!("could not focus {selector}")));
        }
        for ch in text.chars() {
            let payload = serde_json::json!({ "ch": ch.to_string() });
            self.eval_json(format!(
                "(function(){{const p={payload}; document.execCommand('insertText', false, p.ch); return true;}})()"
            ))
            .await?;
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
        }
        Ok(())
    }

    async fn press(&mut self, key: &str, selector: Option<&str>) -> Result<(), BrowserError> {
        self.page_open()?;
        if let Some(selector) = selector {
            self.wait_for(selector, ElementState::Visible, Duration::from_secs(10))
                .await?;
            let payload = serde_json::json!({ "sel": selector });
            self.eval_json(format!(
                "(function(){{const p={payload}; const el=document.querySelector(p.sel); if(el) el.focus(); return true;}})()"
            ))
            .await?;
        }
        let payload = serde_json::json!({ "key": key });
        let ok = self
            .eval_json(format!(
                "(function(){{const p={payload}; const parts=p.key.split('+'); const key=parts.pop(); const target=document.activeElement||document.body; const down=name=>target.dispatchEvent(new KeyboardEvent('keydown',{{key:name,bubbles:true}})); const up=name=>target.dispatchEvent(new KeyboardEvent('keyup',{{key:name,bubbles:true}})); for (const name of parts) down(name); down(key); up(key); for (const name of parts.reverse()) up(name); return true;}})()"
            ))
            .await?;
        if ok.as_bool() != Some(true) {
            return Err(BrowserError::new(format!("could not press {key}")));
        }
        Ok(())
    }

    async fn screenshot(&mut self, path: &str, selector: Option<&str>) -> Result<(), BrowserError> {
        self.page_open()?;
        crate::prepare_screenshot(path)?;
        let params = if let Some(selector) = selector {
            let quoted = serde_json::to_string(selector)
                .map_err(|err| BrowserError::new(err.to_string()))?;
            let value = self
                .eval_json(format!(
                    "(function(){{const el=document.querySelector({quoted}); if(!el) return null; const r=el.getBoundingClientRect(); return {{x:r.x,y:r.y,width:r.width,height:r.height}};}})()"
                ))
                .await?;
            let clip = value
                .as_object()
                .ok_or_else(|| BrowserError::new(format!("could not screenshot {selector}")))?;
            let x = clip.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let y = clip.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
            let width = clip.get("width").and_then(|v| v.as_f64()).unwrap_or(1.0);
            let height = clip.get("height").and_then(|v| v.as_f64()).unwrap_or(1.0);
            let viewport = chromiumoxide_cdp::cdp::browser_protocol::page::Viewport::builder()
                .x(x)
                .y(y)
                .width(width)
                .height(height)
                .scale(1.0)
                .build()
                .map_err(BrowserError::new)?;
            chromiumoxide::page::ScreenshotParams::builder()
                .clip(viewport)
                .build()
        } else {
            chromiumoxide::page::ScreenshotParams::builder().build()
        };
        let bytes = self.page()?.screenshot(params).await.map_err(cdp_err)?;
        std::fs::write(path, bytes).map_err(|err| BrowserError::new(err.to_string()))?;
        Ok(())
    }

    async fn eval(&mut self, source: &str) -> Result<String, BrowserError> {
        self.page_open()?;
        let value = CdpBrowser::eval_json(self, source.to_owned()).await?;
        match value {
            serde_json::Value::String(text) => Ok(text),
            other => Ok(other.to_string()),
        }
    }

    async fn move_to(
        &mut self,
        selector: &str,
        human: bool,
        offset: Option<(i32, i32)>,
    ) -> Result<(), BrowserError> {
        self.page_open()?;
        let quoted =
            serde_json::to_string(selector).map_err(|err| BrowserError::new(err.to_string()))?;
        self.eval_json(format!(
            "(function(){{const el=document.querySelector({quoted}); if(el) el.scrollIntoView({{block:'center',inline:'center'}}); return true;}})()"
        ))
        .await?;
        let element = self.page()?.find_element(selector).await.map_err(cdp_err)?;
        let point = element.clickable_point().await.map_err(cdp_err)?;
        let (ox, oy) = offset.unwrap_or((0, 0));
        let target = (point.x + f64::from(ox), point.y + f64::from(oy));
        if human {
            let steps = 8;
            for step in 1..=steps {
                let t = f64::from(step) / f64::from(steps);
                self.page()?
                    .move_mouse(chromiumoxide::layout::Point {
                        x: target.0 * t,
                        y: target.1 * t,
                    })
                    .await
                    .map_err(cdp_err)?;
            }
        } else {
            self.page()?
                .move_mouse(chromiumoxide::layout::Point {
                    x: target.0,
                    y: target.1,
                })
                .await
                .map_err(cdp_err)?;
        }
        Ok(())
    }

    async fn bring_to_front(&mut self) -> Result<(), BrowserError> {
        self.page_open()?;
        self.page()?.bring_to_front().await.map_err(cdp_err)?;
        Ok(())
    }
}

impl CdpBrowser {
    async fn element_state(&self, selector: &str) -> Result<String, BrowserError> {
        let quoted =
            serde_json::to_string(selector).map_err(|err| BrowserError::new(err.to_string()))?;
        let value = self
            .eval_json(format!(
                "(function(){{const el=document.querySelector({quoted}); if(!el) return 'missing'; const style=getComputedStyle(el); const rect=el.getBoundingClientRect(); const shown=style.visibility!=='hidden'&&style.display!=='none'&&rect.width>0&&rect.height>0; if(!shown) return 'hidden'; if(el.disabled) return 'disabled'; return 'visible';}})()"
            ))
            .await?;
        value
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| BrowserError::new("element state was not a string"))
    }

    async fn dispatch_mouse(
        &self,
        x: f64,
        y: f64,
        button: MouseButton,
        buttons: i64,
        count: i64,
        down: bool,
    ) -> Result<(), BrowserError> {
        let kind = if down {
            DispatchMouseEventType::MousePressed
        } else {
            DispatchMouseEventType::MouseReleased
        };
        let params = DispatchMouseEventParams::builder()
            .r#type(kind)
            .x(x)
            .y(y)
            .button(button)
            .buttons(buttons)
            .click_count(count)
            .build()
            .map_err(BrowserError::new)?;
        self.page()?.execute(params).await.map_err(cdp_err)?;
        Ok(())
    }
}

fn matches_state(wanted: ElementState, got: &str) -> bool {
    match wanted {
        ElementState::Visible => got == "visible",
        ElementState::Hidden => got == "hidden" || got == "missing",
        ElementState::Attached => got != "missing",
    }
}

fn mouse_button(button: Button) -> MouseButton {
    match button {
        Button::Left => MouseButton::Left,
        Button::Right => MouseButton::Right,
        Button::Middle => MouseButton::Middle,
    }
}

fn cdp_err(err: impl ToString) -> BrowserError {
    BrowserError::new(err.to_string())
}

pub fn find_chromium() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for name in [
            "chromium",
            "chromium-browser",
            "google-chrome-stable",
            "google-chrome",
        ] {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORM: &str = r#"<!doctype html>
<html><body>
<input id="name">
<select id="color"><option value="red">Red</option><option value="blue">Blue</option></select>
<button id="go">Go</button>
<div id="out"></div>
<script>
document.getElementById("go").addEventListener("click", () => {
  const name = document.getElementById("name").value;
  const color = document.getElementById("color").value;
  document.getElementById("out").textContent = name + " " + color;
});
</script>
</body></html>"#;

    #[tokio::test]
    #[ignore = "needs chromium on PATH; headless form fill, select, click, and read"]
    async fn headless_form_round_trip() {
        if find_chromium().is_none() {
            return;
        }
        let mut browser = CdpBrowser::default();
        browser
            .open(OpenOptions {
                headless: true,
                ..OpenOptions::default()
            })
            .await
            .expect("launch");
        browser.load_html(FORM).await.expect("html");
        let timeout = Duration::from_secs(5);
        browser.fill("#name", "Ada", timeout).await.expect("fill");
        browser
            .select("#color", "red", SelectBy::Value, timeout)
            .await
            .expect("select");
        browser
            .click("#go", Button::Left, 1, timeout)
            .await
            .expect("click");
        let text = browser.read("#out", None, timeout).await.expect("read");
        assert_eq!(text.trim(), "Ada red");
        browser.close().await.expect("close");
    }
}
