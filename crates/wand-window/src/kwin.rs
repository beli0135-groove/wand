use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tokio::sync::oneshot;
use zbus::interface;
use zbus::proxy::Proxy;

use crate::{WindowControl, WindowError, WindowInfo, WindowTarget};

#[derive(Debug, Deserialize)]
struct Listed {
    windows: Vec<ListedWindow>,
    active: String,
}

#[derive(Debug, Deserialize)]
struct ListedWindow {
    handle: String,
    title: String,
    class: String,
    pid: i32,
    // KWin 6 reports logical coordinates, which are fractional under
    // fractional scaling (e.g. y = 193.73), so accept ints and floats.
    #[serde(default, deserialize_with = "rounded_coord")]
    x: Option<i32>,
    #[serde(default, deserialize_with = "rounded_coord")]
    y: Option<i32>,
    #[serde(default, deserialize_with = "rounded_coord")]
    w: Option<i32>,
    #[serde(default, deserialize_with = "rounded_coord")]
    h: Option<i32>,
    #[serde(default)]
    minimized: Option<bool>,
    #[serde(default)]
    maximized: Option<bool>,
    #[serde(default)]
    workspace: Option<String>,
}

/// Deserializes an optional KWin coordinate that may be an integer or a float,
/// rounding floats to the nearest pixel.
fn rounded_coord<'de, D>(deserializer: D) -> Result<Option<i32>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let Some(number) = Option::<serde_json::Number>::deserialize(deserializer)? else {
        return Ok(None);
    };
    if let Some(value) = number.as_i64() {
        return i32::try_from(value)
            .map(Some)
            .map_err(|_| serde::de::Error::custom(format!("coordinate {value} is out of range")));
    }
    let value = number
        .as_f64()
        .ok_or_else(|| serde::de::Error::custom(format!("coordinate {number} is not a number")))?;
    if !value.is_finite() {
        return Err(serde::de::Error::custom(format!(
            "coordinate {value} is not finite"
        )));
    }
    let rounded = value.round();
    if rounded < f64::from(i32::MIN) || rounded > f64::from(i32::MAX) {
        return Err(serde::de::Error::custom(format!(
            "coordinate {value} is out of range"
        )));
    }
    Ok(Some(rounded as i32))
}

struct Bridge {
    tx: Mutex<Option<oneshot::Sender<String>>>,
}

#[interface(name = "dev.wand.Window")]
impl Bridge {
    #[zbus(name = "reply")]
    fn reply(&self, payload: String) {
        let Ok(mut slot) = self.tx.lock() else {
            return;
        };
        if let Some(sender) = slot.take() {
            let _ = sender.send(payload);
        }
    }
}

pub struct KwinWindow {
    connection: zbus::Connection,
    service: String,
}

impl KwinWindow {
    pub async fn connect() -> Result<Self, WindowError> {
        let connection = zbus::Connection::session()
            .await
            .map_err(|err| WindowError::new(format!("could not reach the session bus: {err}")))?;
        let service = format!("dev.wand.pid{}", std::process::id());
        connection
            .request_name(service.as_str())
            .await
            .map_err(|err| WindowError::new(format!("could not claim {service}: {err}")))?;
        Ok(Self {
            connection,
            service,
        })
    }

    async fn snapshot(&self) -> Result<Listed, WindowError> {
        let script = r#"
const wins = workspace.windowList();
const out = [];
for (const w of wins) {
  const geo = w.frameGeometry;
  out.push({
    handle: String(w.internalId),
    title: String(w.caption),
    class: String(w.resourceClass),
    pid: w.pid,
    x: geo ? geo.x : null,
    y: geo ? geo.y : null,
    w: geo ? geo.width : null,
    h: geo ? geo.height : null,
    minimized: !!w.minimized,
    maximized: w.maximizeMode === 3,
    workspace: w.desktops && w.desktops.length ? String(w.desktops[0]) : null
  });
}
const active = workspace.activeWindow;
const payload = JSON.stringify({
  windows: out,
  active: active ? String(active.internalId) : ""
});
callDBus(SERVICE, "/dev/wand/Window", "dev.wand.Window", "reply", payload);
"#;
        let payload = self.run_script(script, None).await?;
        serde_json::from_str(&payload)
            .map_err(|err| WindowError::new(format!("KWin returned {payload}: {err}")))
    }

    async fn run_script(&self, body: &str, handle: Option<&str>) -> Result<String, WindowError> {
        let (tx, rx) = oneshot::channel();
        let bridge = Bridge {
            tx: Mutex::new(Some(tx)),
        };
        self.connection
            .object_server()
            .at("/dev/wand/Window", bridge)
            .await
            .map_err(|err| WindowError::new(err.to_string()))?;
        let service = &self.service;
        let mut source = body.replace("SERVICE", &format!("\"{service}\""));
        if let Some(handle) = handle {
            source = source.replace("HANDLE", &format!("\"{handle}\""));
        }
        source = format!(
            "try {{\n{source}\n}} catch (e) {{\n  callDBus(\"{service}\", \"/dev/wand/Window\", \"dev.wand.Window\", \"reply\", \"error:\" + e);\n}}\n"
        );
        let dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let path = dir.join(format!("wand-kwin-{}.js", std::process::id()));
        std::fs::write(&path, &source).map_err(|err| WindowError::new(err.to_string()))?;
        let path_text = path.display().to_string();
        let scripting = Proxy::new(
            &self.connection,
            "org.kde.KWin",
            "/Scripting",
            "org.kde.kwin.Scripting",
        )
        .await
        .map_err(|err| WindowError::new(err.to_string()))?;
        let script_id: i32 = scripting
            .call("loadScript", &(path_text.clone(),))
            .await
            .map_err(|err| WindowError::new(format!("KWin loadScript failed: {err}")))?;
        let loaded_deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let loaded: bool = scripting
                .call("isScriptLoaded", &(path_text.clone(),))
                .await
                .map_err(|err| WindowError::new(format!("KWin isScriptLoaded failed: {err}")))?;
            if loaded {
                break;
            }
            if Instant::now() >= loaded_deadline {
                let _: Result<(), zbus::Error> =
                    scripting.call("unloadScript", &(path_text.clone(),)).await;
                let _ = std::fs::remove_file(&path);
                let _ = self
                    .connection
                    .object_server()
                    .remove::<Bridge, _>("/dev/wand/Window")
                    .await;
                return Err(WindowError::new(format!("KWin did not load {path_text}")));
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let script_path = format!("/Scripting/Script{script_id}");
        let script = Proxy::new(
            &self.connection,
            "org.kde.KWin",
            script_path.as_str(),
            "org.kde.kwin.Script",
        )
        .await
        .map_err(|err| WindowError::new(err.to_string()))?;
        let _: () = script
            .call("run", &())
            .await
            .map_err(|err| WindowError::new(format!("KWin script failed to run: {err}")))?;
        let waited = tokio::time::timeout(Duration::from_secs(2), rx).await;
        let _: Result<(), zbus::Error> =
            scripting.call("unloadScript", &(path_text.clone(),)).await;
        let _ = std::fs::remove_file(&path);
        let _ = self
            .connection
            .object_server()
            .remove::<Bridge, _>("/dev/wand/Window")
            .await;
        let payload = waited
            .map_err(|_| {
                WindowError::new(format!(
                    "timed out waiting for KWin after loading {path_text}"
                ))
            })?
            .map_err(|_| WindowError::new("KWin reply was dropped"))?;
        if let Some(message) = payload.strip_prefix("error:") {
            return Err(WindowError::new(format!("KWin script failed: {message}")));
        }
        Ok(payload)
    }

    fn info_from(window: ListedWindow) -> WindowInfo {
        let geometry = match (window.x, window.y, window.w, window.h) {
            (Some(x), Some(y), Some(w), Some(h)) => Some(crate::Rect { x, y, w, h }),
            _ => None,
        };
        WindowInfo {
            title: window.title,
            class: window.class,
            pid: window.pid,
            handle: window.handle,
            geometry,
            focused: None,
            minimized: window.minimized,
            maximized: window.maximized,
            workspace: window.workspace,
            tiled: None,
        }
    }
}

impl WindowControl for KwinWindow {
    async fn find(
        &mut self,
        title: &str,
        class: Option<&str>,
        pid: Option<i32>,
    ) -> Result<WindowInfo, WindowError> {
        let listed = self.snapshot().await?;
        listed
            .windows
            .into_iter()
            .find(|window| {
                window.title.contains(title)
                    && class.is_none_or(|class| window.class == class)
                    && pid.is_none_or(|pid| window.pid == pid)
            })
            .map(Self::info_from)
            .ok_or_else(|| WindowError::new(format!("no window matching {title}")))
    }

    async fn activate(
        &mut self,
        target: &WindowTarget,
        timeout: Duration,
    ) -> Result<(), WindowError> {
        let listed = self.snapshot().await?;
        let handle = match target {
            WindowTarget::Handle(handle) => handle.clone(),
            WindowTarget::Title(title) => listed
                .windows
                .iter()
                .find(|window| window.title.contains(title))
                .map(|window| window.handle.clone())
                .ok_or_else(|| WindowError::new(format!("no window matching {title}")))?,
        };
        let script = r#"
for (const w of workspace.windowList()) {
  if (String(w.internalId) === HANDLE) {
    workspace.activeWindow = w;
    break;
  }
}
callDBus(SERVICE, "/dev/wand/Window", "dev.wand.Window", "reply", "ok");
"#;
        self.run_script(script, Some(&handle)).await?;
        let deadline = Instant::now() + timeout;
        loop {
            let listed = self.snapshot().await?;
            if listed.active == handle {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(WindowError::new(
                    "timed out waiting for the window to focus",
                ));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn wait(
        &mut self,
        title: &str,
        class: Option<&str>,
        timeout: Duration,
    ) -> Result<WindowInfo, WindowError> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Ok(info) = self.find(title, class, None).await {
                return Ok(info);
            }
            if Instant::now() >= deadline {
                return Err(WindowError::new(format!("timed out waiting for {title}")));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn active(&mut self) -> Result<WindowInfo, WindowError> {
        let listed = self.snapshot().await?;
        listed
            .windows
            .into_iter()
            .find(|window| window.handle == listed.active)
            .map(Self::info_from)
            .ok_or_else(|| WindowError::new("no active window"))
    }

    async fn list(&mut self) -> Result<Vec<WindowInfo>, WindowError> {
        let listed = self.snapshot().await?;
        let active = listed.active.clone();
        Ok(listed
            .windows
            .into_iter()
            .map(|window| {
                let mut info = Self::info_from(window);
                info.focused = Some(info.handle == active);
                info
            })
            .collect())
    }

    async fn close(&mut self, target: &WindowTarget) -> Result<(), WindowError> {
        let handle = self.handle_of(target).await?;
        let script = r#"
for (const w of workspace.windowList()) {
  if (String(w.internalId) === HANDLE) {
    w.closeWindow();
    break;
  }
}
callDBus(SERVICE, "/dev/wand/Window", "dev.wand.Window", "reply", "ok");
"#;
        self.run_script(script, Some(&handle)).await?;
        Ok(())
    }

    async fn minimize(&mut self, target: &WindowTarget) -> Result<(), WindowError> {
        let handle = self.handle_of(target).await?;
        let script = r#"
for (const w of workspace.windowList()) {
  if (String(w.internalId) === HANDLE) {
    w.minimized = true;
    break;
  }
}
callDBus(SERVICE, "/dev/wand/Window", "dev.wand.Window", "reply", "ok");
"#;
        self.run_script(script, Some(&handle)).await?;
        Ok(())
    }

    async fn move_to(&mut self, target: &WindowTarget, x: i32, y: i32) -> Result<(), WindowError> {
        let handle = self.handle_of(target).await?;
        let script = format!(
            r#"
for (const w of workspace.windowList()) {{
  if (String(w.internalId) === HANDLE) {{
    const g = w.frameGeometry;
    w.frameGeometry = {{ x: {x}, y: {y}, width: g.width, height: g.height }};
    break;
  }}
}}
callDBus(SERVICE, "/dev/wand/Window", "dev.wand.Window", "reply", "ok");
"#
        );
        self.run_script(&script, Some(&handle)).await?;
        Ok(())
    }

    async fn resize(&mut self, target: &WindowTarget, w: i32, h: i32) -> Result<(), WindowError> {
        let handle = self.handle_of(target).await?;
        let script = format!(
            r#"
for (const w of workspace.windowList()) {{
  if (String(w.internalId) === HANDLE) {{
    const g = w.frameGeometry;
    w.frameGeometry = {{ x: g.x, y: g.y, width: {w}, height: {h} }};
    break;
  }}
}}
callDBus(SERVICE, "/dev/wand/Window", "dev.wand.Window", "reply", "ok");
"#
        );
        self.run_script(&script, Some(&handle)).await?;
        Ok(())
    }

    async fn maximize(&mut self, target: &WindowTarget, on: bool) -> Result<(), WindowError> {
        let handle = self.handle_of(target).await?;
        let flag = if on { "true" } else { "false" };
        let script = format!(
            r#"
for (const w of workspace.windowList()) {{
  if (String(w.internalId) === HANDLE) {{
    w.setMaximize({flag}, {flag});
    break;
  }}
}}
callDBus(SERVICE, "/dev/wand/Window", "dev.wand.Window", "reply", "ok");
"#
        );
        self.run_script(&script, Some(&handle)).await?;
        Ok(())
    }

    async fn set_workspace(
        &mut self,
        target: &WindowTarget,
        workspace: &str,
    ) -> Result<(), WindowError> {
        let handle = self.handle_of(target).await?;
        let quoted =
            serde_json::to_string(workspace).map_err(|err| WindowError::new(err.to_string()))?;
        let script = format!(
            r#"
const wanted = {quoted};
let desktop = null;
for (const d of workspace.desktops) {{
  if (String(d) === wanted || String(d.id) === wanted || String(d.name) === wanted || String(d.x11DesktopNumber) === wanted) {{
    desktop = d;
    break;
  }}
}}
if (!desktop) {{
  callDBus(SERVICE, "/dev/wand/Window", "dev.wand.Window", "reply", "error:no workspace matching " + wanted);
}} else {{
  for (const w of workspace.windowList()) {{
    if (String(w.internalId) === HANDLE) {{
      w.desktops = [desktop];
      break;
    }}
  }}
  callDBus(SERVICE, "/dev/wand/Window", "dev.wand.Window", "reply", "ok");
}}
"#
        );
        self.run_script(&script, Some(&handle)).await?;
        Ok(())
    }
}

impl KwinWindow {
    async fn handle_of(&mut self, target: &WindowTarget) -> Result<String, WindowError> {
        match target {
            WindowTarget::Handle(handle) => Ok(handle.clone()),
            WindowTarget::Title(title) => Ok(self.find(title, None, None).await?.handle),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::WindowControl;

    #[test]
    #[ignore = "talks to the KWin session bus and does not move the pointer"]
    fn lists_windows_on_kde() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let mut windows = super::KwinWindow::connect().await.expect("kwin");
            let windows_listed = windows.list().await.expect("list");
            for window in windows_listed {
                let _ = window.geometry;
            }
        });
    }

    #[test]
    fn reads_fractional_kwin_coordinates() {
        let payload = r#"{"windows":[
            {"handle":"a","title":"Home / X - Brave","class":"brave-browser","pid":6491,
             "x":1920,"y":193.7324920354917,"w":1080.4,"h":1023.5},
            {"handle":"b","title":"left","class":"x","pid":1,
             "x":-12.6,"y":-0.5,"w":800,"h":600},
            {"handle":"c","title":"none","class":"x","pid":2,
             "x":null,"y":null,"w":null,"h":null},
            {"handle":"d","title":"missing","class":"x","pid":3}
        ],"active":"a"}"#;
        let listed: super::Listed = serde_json::from_str(payload).unwrap();
        let a = &listed.windows[0];
        assert_eq!(
            (a.x, a.y, a.w, a.h),
            (Some(1920), Some(194), Some(1080), Some(1024))
        );
        let b = &listed.windows[1];
        assert_eq!(
            (b.x, b.y, b.w, b.h),
            (Some(-13), Some(-1), Some(800), Some(600))
        );
        assert_eq!(listed.windows[2].x, None);
        assert_eq!(listed.windows[3].y, None);
        assert_eq!(listed.active, "a");
    }

    #[test]
    fn rejects_non_numeric_kwin_coordinates() {
        let payload = r#"{"windows":[{"handle":"a","title":"t","class":"c","pid":1,"x":"left"}],"active":""}"#;
        assert!(serde_json::from_str::<super::Listed>(payload).is_err());
    }
}
