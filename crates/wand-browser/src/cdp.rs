use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chromiumoxide::browser::{Browser, BrowserConfig};
use chromiumoxide::page::Page;
use chromiumoxide_cdp::cdp::browser_protocol::browser::{
    EventDownloadProgress, EventDownloadWillBegin, SetDownloadBehaviorBehavior,
    SetDownloadBehaviorParams,
};
use chromiumoxide_cdp::cdp::browser_protocol::dom::SetFileInputFilesParams;
use chromiumoxide_cdp::cdp::browser_protocol::input::{
    DispatchMouseEventParams, DispatchMouseEventType, MouseButton,
};
use chromiumoxide_cdp::cdp::browser_protocol::page::{
    EnableParams, EventJavascriptDialogOpening, HandleJavaScriptDialogParams,
};
use chromiumoxide_cdp::cdp::js_protocol::runtime::EvaluateParams;
use futures::StreamExt;
use tokio::task::JoinHandle;

use crate::{
    Browser as BrowserTrait, BrowserError, Button, ElementState, LoadWait, OpenOptions, SelectBy,
    TabInfo,
};

#[derive(Default)]
struct DialogPolicy {
    next: Option<(bool, Option<String>)>,
}

#[derive(Default)]
struct DownloadState {
    names: HashMap<String, String>,
    ready: VecDeque<String>,
    failed: Option<String>,
    dir: PathBuf,
}

pub struct CdpBrowser {
    browser: Option<Browser>,
    page: Option<Page>,
    handler: Option<JoinHandle<()>>,
    frame_chain: Vec<String>,
    dialog: Arc<Mutex<DialogPolicy>>,
    dialog_task: Option<JoinHandle<()>>,
    downloads: Arc<Mutex<DownloadState>>,
    download_task: Option<JoinHandle<()>>,
    download_dir: PathBuf,
}

impl Default for CdpBrowser {
    fn default() -> Self {
        Self {
            browser: None,
            page: None,
            handler: None,
            frame_chain: Vec::new(),
            dialog: Arc::new(Mutex::new(DialogPolicy::default())),
            dialog_task: None,
            downloads: Arc::new(Mutex::new(DownloadState::default())),
            download_task: None,
            download_dir: PathBuf::new(),
        }
    }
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
        let expression = self.scoped_expression(&expression)?;
        let params = EvaluateParams::builder()
            .expression(expression)
            .await_promise(true)
            .return_by_value(true)
            .build()
            .map_err(BrowserError::new)?;
        let result = self.page()?.evaluate(params).await.map_err(cdp_err)?;
        let value = result
            .into_value()
            .map_err(|err| BrowserError::new(err.to_string()))?;
        frame_error(&value)?;
        Ok(value)
    }

    async fn eval_json_raw(&self, expression: String) -> Result<serde_json::Value, BrowserError> {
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

    fn scoped_expression(&self, expression: &str) -> Result<String, BrowserError> {
        if self.frame_chain.is_empty() {
            return Ok(expression.to_owned());
        }
        let chain = serde_json::to_string(&self.frame_chain)
            .map_err(|err| BrowserError::new(err.to_string()))?;
        Ok(format!(
            "(function(){{const chain={chain}; let wandDoc=document; let wandWin=window; for (const sel of chain) {{ const frame=wandDoc.querySelector(sel); if(!frame) return {{__wand:'missing-frame', sel:sel}}; try {{ if(!frame.contentDocument) return {{__wand:'cross-origin'}}; wandDoc=frame.contentDocument; wandWin=frame.contentWindow; }} catch (err) {{ return {{__wand:'cross-origin'}}; }} }} return (function(document, window){{ return ({expression}); }})(wandDoc, wandWin); }})()"
        ))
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
        self.download_dir = default_download_dir();
        std::fs::create_dir_all(&self.download_dir).map_err(|err| {
            BrowserError::new(format!(
                "could not create download directory {}: {err}",
                self.download_dir.display()
            ))
        })?;
        if let Ok(mut state) = self.downloads.lock() {
            state.dir = self.download_dir.clone();
        }
        set_download_path(&browser, &self.download_dir).await?;
        self.arm_downloads(&browser).await?;
        self.browser = Some(browser);
        self.page = Some(page);
        self.handler = Some(handler);
        self.frame_chain.clear();
        self.arm_dialogs().await?;
        Ok(())
    }

    async fn close(&mut self) -> Result<(), BrowserError> {
        if let Some(browser) = self.browser.as_mut() {
            browser.close().await.map_err(cdp_err)?;
        }
        if let Some(handler) = self.handler.take() {
            handler.abort();
        }
        if let Some(task) = self.dialog_task.take() {
            task.abort();
        }
        if let Some(task) = self.download_task.take() {
            task.abort();
        }
        self.page = None;
        self.browser = None;
        self.frame_chain.clear();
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
        let point = if self.frame_chain.is_empty() {
            let element = self.page()?.find_element(selector).await.map_err(cdp_err)?;
            element.clickable_point().await.map_err(cdp_err)?
        } else {
            self.framed_point(selector).await?
        };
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

    async fn eval_json_value(&mut self, source: &str) -> Result<serde_json::Value, BrowserError> {
        self.page_open()?;
        CdpBrowser::eval_json(self, source.to_owned()).await
    }

    async fn exists(
        &mut self,
        selector: &str,
        state: ElementState,
        timeout: Duration,
    ) -> Result<bool, BrowserError> {
        self.page_open()?;
        let deadline = Instant::now() + timeout;
        loop {
            let got = self.element_state(selector).await?;
            if matches_state(state, &got) {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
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
        let point = if self.frame_chain.is_empty() {
            let element = self.page()?.find_element(selector).await.map_err(cdp_err)?;
            element.clickable_point().await.map_err(cdp_err)?
        } else {
            self.framed_point(selector).await?
        };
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

    async fn tabs(&mut self) -> Result<Vec<TabInfo>, BrowserError> {
        self.page_open()?;
        self.list_tabs().await
    }

    async fn switch_tab_index(&mut self, index: i64) -> Result<(), BrowserError> {
        self.page_open()?;
        let pages = self.page_list().await?;
        let page = pages
            .get(usize::try_from(index).unwrap_or(usize::MAX))
            .cloned()
            .ok_or_else(|| BrowserError::new(format!("no tab matching {index}")))?;
        self.activate_page(page).await
    }

    async fn switch_tab_title(&mut self, title: &str) -> Result<(), BrowserError> {
        self.page_open()?;
        let pages = self.page_list().await?;
        for page in pages {
            let name = page.get_title().await.map_err(cdp_err)?.unwrap_or_default();
            if name.contains(title) {
                return self.activate_page(page).await;
            }
        }
        Err(BrowserError::new(format!("no tab matching {title}")))
    }

    async fn switch_tab_url(&mut self, url: &str) -> Result<(), BrowserError> {
        self.page_open()?;
        let pages = self.page_list().await?;
        for page in pages {
            let current = page.url().await.map_err(cdp_err)?.unwrap_or_default();
            if current.contains(url) {
                return self.activate_page(page).await;
            }
        }
        Err(BrowserError::new(format!("no tab matching {url}")))
    }

    async fn new_tab(&mut self, url: &str) -> Result<(), BrowserError> {
        self.page_open()?;
        let browser = self
            .browser
            .as_ref()
            .ok_or_else(|| BrowserError::new("browser is not open"))?;
        let page = browser.new_page(url).await.map_err(cdp_err)?;
        self.activate_page(page).await
    }

    async fn close_tab(&mut self) -> Result<(), BrowserError> {
        self.page_open()?;
        let current = self.page()?.clone();
        current.close().await.map_err(cdp_err)?;
        let pages = self.page_list().await?;
        let page = pages
            .last()
            .cloned()
            .ok_or_else(|| BrowserError::new("no page is open"))?;
        self.activate_page(page).await
    }

    async fn frame(&mut self, selector: Option<&str>) -> Result<(), BrowserError> {
        self.page_open()?;
        match selector {
            None => {
                self.frame_chain.clear();
                Ok(())
            }
            Some(selector) => {
                let quoted = serde_json::to_string(selector)
                    .map_err(|err| BrowserError::new(err.to_string()))?;
                let value = self
                    .eval_json(format!(
                        "(function(){{const el=document.querySelector({quoted}); if(!el) return 'missing'; try {{ if(!el.contentDocument) return 'cross-origin'; }} catch (err) {{ return 'cross-origin'; }} return 'ok'; }})()"
                    ))
                    .await?;
                match value.as_str() {
                    Some("ok") => {
                        self.frame_chain.push(selector.to_owned());
                        Ok(())
                    }
                    Some("cross-origin") => {
                        Err(BrowserError::new("cross-origin frame is not supported"))
                    }
                    _ => Err(BrowserError::new(format!(
                        "could not find frame {selector}"
                    ))),
                }
            }
        }
    }

    async fn set_dialog_policy(
        &mut self,
        accept: bool,
        prompt: Option<&str>,
    ) -> Result<(), BrowserError> {
        self.page_open()?;
        let mut policy = self
            .dialog
            .lock()
            .map_err(|_| BrowserError::new("dialog policy lock failed"))?;
        policy.next = Some((accept, prompt.map(str::to_owned)));
        Ok(())
    }

    async fn upload(&mut self, selector: &str, paths: &[String]) -> Result<(), BrowserError> {
        self.page_open()?;
        self.wait_for(selector, ElementState::Attached, Duration::from_secs(10))
            .await?;
        let files = paths.to_vec();
        if self.frame_chain.is_empty() {
            let element = self.page()?.find_element(selector).await.map_err(cdp_err)?;
            let params = SetFileInputFilesParams::builder()
                .files(files)
                .node_id(element.node_id)
                .build()
                .map_err(BrowserError::new)?;
            self.page()?.execute(params).await.map_err(cdp_err)?;
        } else {
            let quoted = serde_json::to_string(selector)
                .map_err(|err| BrowserError::new(err.to_string()))?;
            let expression =
                self.scoped_expression(&format!("document.querySelector({quoted})"))?;
            let params = EvaluateParams::builder()
                .expression(expression)
                .return_by_value(false)
                .build()
                .map_err(BrowserError::new)?;
            let result = self.page()?.evaluate(params).await.map_err(cdp_err)?;
            let object_id = result
                .object()
                .object_id
                .clone()
                .ok_or_else(|| BrowserError::new(format!("could not upload to {selector}")))?;
            let params = SetFileInputFilesParams::builder()
                .files(files)
                .object_id(object_id)
                .build()
                .map_err(BrowserError::new)?;
            self.page()?.execute(params).await.map_err(cdp_err)?;
        }
        Ok(())
    }

    async fn wait_download(
        &mut self,
        dir: Option<&str>,
        timeout: Duration,
    ) -> Result<String, BrowserError> {
        self.page_open()?;
        if let Some(dir) = dir {
            let path = PathBuf::from(dir);
            std::fs::create_dir_all(&path).map_err(|err| {
                BrowserError::new(format!(
                    "could not create download directory {}: {err}",
                    path.display()
                ))
            })?;
            if let Some(browser) = self.browser.as_ref() {
                set_download_path(browser, &path).await?;
            }
            self.download_dir = path.clone();
            if let Ok(mut state) = self.downloads.lock() {
                relocate_ready(&mut state, &path);
                state.dir = path;
            }
        }
        let deadline = Instant::now() + timeout;
        loop {
            {
                let mut state = self
                    .downloads
                    .lock()
                    .map_err(|_| BrowserError::new("download lock failed"))?;
                if let Some(message) = state.failed.take() {
                    return Err(BrowserError::new(message));
                }
                if let Some(path) = state.ready.pop_front() {
                    return Ok(path);
                }
            }
            if Instant::now() >= deadline {
                return Err(BrowserError::new("timed out waiting for a download"));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

impl CdpBrowser {
    async fn page_list(&self) -> Result<Vec<Page>, BrowserError> {
        let browser = self
            .browser
            .as_ref()
            .ok_or_else(|| BrowserError::new("browser is not open"))?;
        browser.pages().await.map_err(cdp_err)
    }

    async fn list_tabs(&self) -> Result<Vec<TabInfo>, BrowserError> {
        let pages = self.page_list().await?;
        let current = self.page()?.target_id().clone();
        let mut tabs = Vec::new();
        for (index, page) in pages.iter().enumerate() {
            tabs.push(TabInfo {
                index: i64::try_from(index).unwrap_or(i64::MAX),
                title: page.get_title().await.map_err(cdp_err)?.unwrap_or_default(),
                url: page.url().await.map_err(cdp_err)?.unwrap_or_default(),
                active: page.target_id() == &current,
            });
        }
        Ok(tabs)
    }

    async fn activate_page(&mut self, page: Page) -> Result<(), BrowserError> {
        page.bring_to_front().await.map_err(cdp_err)?;
        self.page = Some(page);
        self.frame_chain.clear();
        self.arm_dialogs().await
    }

    async fn arm_dialogs(&mut self) -> Result<(), BrowserError> {
        if let Some(task) = self.dialog_task.take() {
            task.abort();
        }
        let page = self.page()?.clone();
        page.execute(EnableParams::default())
            .await
            .map_err(cdp_err)?;
        let mut events = page
            .event_listener::<EventJavascriptDialogOpening>()
            .await
            .map_err(cdp_err)?;
        let dialog = Arc::clone(&self.dialog);
        self.dialog_task = Some(tokio::spawn(async move {
            while let Some(event) = events.next().await {
                let (accept, prompt) = {
                    let mut policy = match dialog.lock() {
                        Ok(policy) => policy,
                        Err(_) => break,
                    };
                    match policy.next.take() {
                        Some(next) => next,
                        None => (
                            matches!(
                                event.r#type,
                                chromiumoxide_cdp::cdp::browser_protocol::page::DialogType::Alert
                            ),
                            None,
                        ),
                    }
                };
                let mut params = HandleJavaScriptDialogParams::new(accept);
                if let Some(prompt) = prompt {
                    params.prompt_text = Some(prompt);
                }
                let _ = page.execute(params).await;
            }
        }));
        Ok(())
    }

    async fn arm_downloads(&mut self, browser: &Browser) -> Result<(), BrowserError> {
        if let Some(task) = self.download_task.take() {
            task.abort();
        }
        let mut began = browser
            .event_listener::<EventDownloadWillBegin>()
            .await
            .map_err(cdp_err)?;
        let mut progress = browser
            .event_listener::<EventDownloadProgress>()
            .await
            .map_err(cdp_err)?;
        let downloads = Arc::clone(&self.downloads);
        self.download_task = Some(tokio::spawn(async move {
            loop {
                tokio::select! {
                    event = began.next() => {
                        let Some(event) = event else { break; };
                        if let Ok(mut state) = downloads.lock() {
                            state.names.insert(event.guid.clone(), event.suggested_filename.clone());
                        }
                    }
                    event = progress.next() => {
                        let Some(event) = event else { break; };
                        match event.state {
                            chromiumoxide_cdp::cdp::browser_protocol::browser::DownloadProgressState::Completed => {
                                if let Ok(mut state) = downloads.lock() {
                                    let dest = finish_download(
                                        &mut state,
                                        &event.guid,
                                        event.file_path.as_deref(),
                                    );
                                    state.ready.push_back(dest);
                                }
                            }
                            chromiumoxide_cdp::cdp::browser_protocol::browser::DownloadProgressState::Canceled => {
                                if let Ok(mut state) = downloads.lock() {
                                    state.failed = Some("download was canceled".to_owned());
                                }
                            }
                            chromiumoxide_cdp::cdp::browser_protocol::browser::DownloadProgressState::InProgress => {}
                        }
                    }
                }
            }
        }));
        Ok(())
    }

    async fn framed_point(
        &self,
        selector: &str,
    ) -> Result<chromiumoxide::layout::Point, BrowserError> {
        let chain = serde_json::to_string(&self.frame_chain)
            .map_err(|err| BrowserError::new(err.to_string()))?;
        let quoted =
            serde_json::to_string(selector).map_err(|err| BrowserError::new(err.to_string()))?;
        let value = self
            .eval_json_raw(format!(
                "(function(){{const chain={chain}; let doc=document; let x=0; let y=0; for (const sel of chain) {{ const frame=doc.querySelector(sel); if(!frame) return null; const box=frame.getBoundingClientRect(); x+=box.x; y+=box.y; if(!frame.contentDocument) return null; doc=frame.contentDocument; }} const el=doc.querySelector({quoted}); if(!el) return null; const rect=el.getBoundingClientRect(); return {{x:x+rect.x+rect.width/2, y:y+rect.y+rect.height/2}}; }})()"
            ))
            .await?;
        let object = value
            .as_object()
            .ok_or_else(|| BrowserError::new(format!("could not find {selector}")))?;
        Ok(chromiumoxide::layout::Point {
            x: object.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0),
            y: object.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0),
        })
    }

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

fn frame_error(value: &serde_json::Value) -> Result<(), BrowserError> {
    match value.get("__wand").and_then(|item| item.as_str()) {
        Some("cross-origin") => Err(BrowserError::new("cross-origin frame is not supported")),
        Some("missing-frame") => {
            let sel = value
                .get("sel")
                .and_then(|item| item.as_str())
                .unwrap_or("frame");
            Err(BrowserError::new(format!("could not find frame {sel}")))
        }
        _ => Ok(()),
    }
}

fn default_download_dir() -> PathBuf {
    std::env::var_os("XDG_DOWNLOAD_DIR")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

async fn set_download_path(browser: &Browser, dir: &Path) -> Result<(), BrowserError> {
    let params = SetDownloadBehaviorParams::builder()
        .behavior(SetDownloadBehaviorBehavior::AllowAndName)
        .download_path(dir.display().to_string())
        .events_enabled(true)
        .build()
        .map_err(BrowserError::new)?;
    browser.execute(params).await.map_err(cdp_err)?;
    Ok(())
}

fn finish_download(state: &mut DownloadState, guid: &str, file_path: Option<&str>) -> String {
    let name = state
        .names
        .get(guid)
        .cloned()
        .unwrap_or_else(|| guid.to_owned());
    let dir = if state.dir.as_os_str().is_empty() {
        default_download_dir()
    } else {
        state.dir.clone()
    };
    let source = file_path
        .map(PathBuf::from)
        .unwrap_or_else(|| dir.join(guid));
    let dest = unique_path(&dir, &name);
    if source != dest {
        let _ = std::fs::rename(&source, &dest);
    }
    dest.display().to_string()
}

fn relocate_ready(state: &mut DownloadState, dir: &Path) {
    let mut moved = VecDeque::new();
    while let Some(old) = state.ready.pop_front() {
        let old_path = PathBuf::from(&old);
        let name = old_path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("download");
        let dest = unique_path(dir, name);
        if old_path != dest {
            let _ = std::fs::rename(&old_path, &dest);
        }
        moved.push_back(dest.display().to_string());
    }
    state.ready = moved;
}

fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(name);
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| format!(".{ext}"))
        .unwrap_or_default();
    for index in 1..10_000 {
        let next = dir.join(format!("{stem}-{index}{ext}"));
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!("{stem}-dup{ext}"))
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

    #[test]
    fn download_finish_and_relocate_use_the_current_directory() {
        let root = std::env::temp_dir().join(format!("wand-dl-{}", std::process::id()));
        let first = root.join("first");
        let second = root.join("second");
        let _ = std::fs::create_dir_all(&first);
        let _ = std::fs::create_dir_all(&second);
        let guid = "abc123";
        std::fs::write(first.join(guid), b"payload").unwrap();
        let mut state = DownloadState {
            dir: first.clone(),
            ..DownloadState::default()
        };
        state.names.insert(guid.to_owned(), "report.txt".to_owned());
        let placed = finish_download(&mut state, guid, None);
        assert_eq!(placed, first.join("report.txt").display().to_string());
        assert!(first.join("report.txt").is_file());
        state.ready.push_back(placed);
        relocate_ready(&mut state, &second);
        state.dir = second.clone();
        assert_eq!(
            state.ready.front().map(String::as_str),
            Some(second.join("report.txt").display().to_string().as_str())
        );
        assert!(second.join("report.txt").is_file());
        assert!(!first.join("report.txt").exists());
        std::fs::write(second.join("dup-guid"), b"again").unwrap();
        state
            .names
            .insert("dup-guid".to_owned(), "report.txt".to_owned());
        let again = finish_download(&mut state, "dup-guid", None);
        assert_eq!(again, second.join("report-1.txt").display().to_string());
        let _ = std::fs::remove_dir_all(&root);
    }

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

    const TABS: &str = r#"<!doctype html>
<html><body>
<a id="popup" href="about:blank" target="_blank">tab</a>
<iframe id="pay" srcdoc="<button id='inner'>Pay</button>"></iframe>
<button id="ask" onclick="window.answer = confirm('ok?')">Ask</button>
<input id="file" type="file">
<a id="save" download="note.txt" href="data:text/plain,hello">Save</a>
<div id="out"></div>
</body></html>"#;

    #[tokio::test]
    #[ignore = "needs chromium on PATH; headless tabs, frame, dialog, upload, and download"]
    async fn headless_tabs_frame_dialog_upload_download() {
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
        browser.load_html(TABS).await.expect("html");
        let timeout = Duration::from_secs(8);
        browser
            .click("#popup", Button::Left, 1, timeout)
            .await
            .expect("popup");
        tokio::time::sleep(Duration::from_millis(300)).await;
        let tabs = browser.tabs().await.expect("tabs");
        assert!(tabs.len() >= 2, "{tabs:?}");
        browser.switch_tab_index(1).await.expect("switch");
        browser.switch_tab_index(0).await.expect("back");
        browser.frame(Some("#pay")).await.expect("frame");
        let inner = browser.read("#inner", None, timeout).await.expect("inner");
        assert_eq!(inner.trim(), "Pay");
        browser.frame(None).await.expect("main");
        browser.set_dialog_policy(true, None).await.expect("dialog");
        browser
            .click("#ask", Button::Left, 1, timeout)
            .await
            .expect("ask");
        let dir = std::env::temp_dir().join(format!("wand-upload-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("up.txt");
        std::fs::write(&file, "hi").expect("write");
        browser
            .upload("#file", &[file.display().to_string()])
            .await
            .expect("upload");
        browser
            .click("#save", Button::Left, 1, timeout)
            .await
            .expect("save");
        let downloaded = browser
            .wait_download(Some(dir.to_str().expect("dir")), timeout)
            .await
            .expect("download");
        assert!(std::path::Path::new(&downloaded).exists(), "{downloaded}");
        browser.close().await.expect("close");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
