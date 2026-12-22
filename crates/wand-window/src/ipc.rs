use std::process::Command;
use std::time::Duration;

use serde_json::Value;

use crate::{Rect, WindowControl, WindowError, WindowInfo, WindowTarget};

pub trait Runner {
    fn run(&mut self, program: &str, args: &[&str]) -> Result<String, WindowError>;
}

#[derive(Debug, Default)]
pub struct Fixture {
    pub next: Vec<Result<String, String>>,
    pub calls: Vec<(String, Vec<String>)>,
}

impl Runner for Fixture {
    fn run(&mut self, program: &str, args: &[&str]) -> Result<String, WindowError> {
        self.calls.push((
            program.to_owned(),
            args.iter().map(|arg| (*arg).to_owned()).collect(),
        ));
        if self.next.is_empty() {
            Err(WindowError::new("no fixture reply"))
        } else {
            self.next.remove(0).map_err(WindowError::new)
        }
    }
}

pub struct ProcessRunner;

impl Runner for ProcessRunner {
    fn run(&mut self, program: &str, args: &[&str]) -> Result<String, WindowError> {
        let output = Command::new(program)
            .args(args)
            .output()
            .map_err(|err| WindowError::new(format!("{program} is not available: {err}")))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            Err(WindowError::new(format!(
                "{program} failed: {}",
                String::from_utf8_lossy(&output.stderr)
            )))
        }
    }
}

pub struct SwayWindow<R> {
    runner: R,
}

pub struct HyprlandWindow<R> {
    runner: R,
}

pub struct GnomeWindow<R> {
    runner: R,
}

impl SwayWindow<ProcessRunner> {
    pub fn connect() -> Self {
        Self {
            runner: ProcessRunner,
        }
    }
}

impl HyprlandWindow<ProcessRunner> {
    pub fn connect() -> Self {
        Self {
            runner: ProcessRunner,
        }
    }
}

impl GnomeWindow<ProcessRunner> {
    pub fn connect() -> Self {
        Self {
            runner: ProcessRunner,
        }
    }
}

impl<R: Runner> SwayWindow<R> {
    pub fn from_runner(runner: R) -> Self {
        Self { runner }
    }

    fn tree(&mut self) -> Result<Vec<WindowInfo>, WindowError> {
        let text = self.runner.run("swaymsg", &["-t", "get_tree"])?;
        let value = serde_json::from_str::<Value>(&text)
            .map_err(|err| WindowError::new(format!("sway returned {text}: {err}")))?;
        let mut windows = Vec::new();
        walk_sway(&value, &mut windows, None, false);
        Ok(windows)
    }
}

impl<R: Runner> WindowControl for SwayWindow<R> {
    async fn find(
        &mut self,
        title: &str,
        class: Option<&str>,
        pid: Option<i32>,
    ) -> Result<WindowInfo, WindowError> {
        self.tree()?
            .into_iter()
            .find(|window| {
                window.title.contains(title)
                    && class.is_none_or(|class| window.class == class)
                    && pid.is_none_or(|pid| window.pid == pid)
            })
            .ok_or_else(|| WindowError::new(format!("no window matching {title}")))
    }

    async fn activate(
        &mut self,
        target: &WindowTarget,
        _timeout: Duration,
    ) -> Result<(), WindowError> {
        let id = self.con_id(target).await?;
        self.runner
            .run("swaymsg", &[&format!("[con_id={id}]"), "focus"])?;
        Ok(())
    }

    async fn wait(
        &mut self,
        title: &str,
        class: Option<&str>,
        _timeout: Duration,
    ) -> Result<WindowInfo, WindowError> {
        self.find(title, class, None).await
    }

    async fn active(&mut self) -> Result<WindowInfo, WindowError> {
        self.tree()?
            .into_iter()
            .find(|window| window.class == "focused")
            .ok_or_else(|| WindowError::new("no active window"))
    }

    async fn list(&mut self) -> Result<Vec<WindowInfo>, WindowError> {
        let mut windows = self.tree()?;
        for window in &mut windows {
            if window.class == "focused" {
                window.class.clear();
            }
        }
        Ok(windows)
    }

    async fn close(&mut self, target: &WindowTarget) -> Result<(), WindowError> {
        let id = self.con_id(target).await?;
        self.runner
            .run("swaymsg", &[&format!("[con_id={id}]"), "kill"])?;
        Ok(())
    }

    async fn minimize(&mut self, target: &WindowTarget) -> Result<(), WindowError> {
        let id = self.con_id(target).await?;
        self.runner.run(
            "swaymsg",
            &[&format!("[con_id={id}]"), "move", "scratchpad"],
        )?;
        Ok(())
    }

    async fn move_to(&mut self, target: &WindowTarget, x: i32, y: i32) -> Result<(), WindowError> {
        let info = self.info_of(target).await?;
        if info.tiled == Some(true) {
            return Err(WindowError::new("window is tiled; float it first"));
        }
        self.runner.run(
            "swaymsg",
            &[
                &format!("[con_id={}]", info.handle),
                "move",
                "position",
                &x.to_string(),
                &y.to_string(),
            ],
        )?;
        Ok(())
    }

    async fn resize(&mut self, target: &WindowTarget, w: i32, h: i32) -> Result<(), WindowError> {
        let info = self.info_of(target).await?;
        if info.tiled == Some(true) {
            return Err(WindowError::new("window is tiled; float it first"));
        }
        self.runner.run(
            "swaymsg",
            &[
                &format!("[con_id={}]", info.handle),
                "resize",
                "set",
                &w.to_string(),
                &h.to_string(),
            ],
        )?;
        Ok(())
    }

    async fn maximize(&mut self, _target: &WindowTarget, _on: bool) -> Result<(), WindowError> {
        Err(WindowError::new("win.maximize is not supported on Sway"))
    }

    async fn set_workspace(
        &mut self,
        target: &WindowTarget,
        workspace: &str,
    ) -> Result<(), WindowError> {
        let id = self.con_id(target).await?;
        self.runner.run(
            "swaymsg",
            &[
                &format!("[con_id={id}]"),
                "move",
                "container",
                "to",
                "workspace",
                workspace,
            ],
        )?;
        Ok(())
    }
}

impl<R: Runner> SwayWindow<R> {
    async fn con_id(&mut self, target: &WindowTarget) -> Result<String, WindowError> {
        match target {
            WindowTarget::Handle(handle) => Ok(handle.clone()),
            WindowTarget::Title(title) => Ok(self.find(title, None, None).await?.handle),
        }
    }

    async fn info_of(&mut self, target: &WindowTarget) -> Result<WindowInfo, WindowError> {
        match target {
            WindowTarget::Handle(handle) => self
                .tree()?
                .into_iter()
                .find(|window| window.handle == *handle)
                .ok_or_else(|| WindowError::new("no window to control")),
            WindowTarget::Title(title) => self.find(title, None, None).await,
        }
    }
}

fn walk_sway(value: &Value, out: &mut Vec<WindowInfo>, workspace: Option<&str>, floating: bool) {
    let kind = value.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let name = value.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let workspace = if kind == "workspace" {
        Some(name)
    } else {
        workspace
    };
    let focused = value.get("focused").and_then(|v| v.as_bool()) == Some(true);
    let app = value
        .get("app_id")
        .or_else(|| {
            value
                .get("window_properties")
                .and_then(|props| props.get("class"))
        })
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if value.get("app_id").is_some() || value.get("window_properties").is_some() {
        let geometry = value.get("rect").and_then(|rect| {
            Some(Rect {
                x: rect.get("x")?.as_i64()? as i32,
                y: rect.get("y")?.as_i64()? as i32,
                w: rect.get("width")?.as_i64()? as i32,
                h: rect.get("height")?.as_i64()? as i32,
            })
        });
        let fullscreen = value
            .get("fullscreen_mode")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            > 0;
        out.push(WindowInfo {
            title: name.to_owned(),
            class: if focused {
                "focused".to_owned()
            } else {
                app.to_owned()
            },
            pid: value.get("pid").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
            handle: value
                .get("id")
                .and_then(|v| v.as_i64())
                .unwrap_or(0)
                .to_string(),
            geometry,
            focused: Some(focused),
            minimized: Some(workspace == Some("__i3_scratch")),
            maximized: Some(fullscreen),
            workspace: workspace.map(str::to_owned),
            tiled: Some(!floating),
        });
    }
    if let Some(nodes) = value.get("nodes").and_then(|v| v.as_array()) {
        for node in nodes {
            walk_sway(node, out, workspace, false);
        }
    }
    if let Some(nodes) = value.get("floating_nodes").and_then(|v| v.as_array()) {
        for node in nodes {
            walk_sway(node, out, workspace, true);
        }
    }
}

impl<R: Runner> HyprlandWindow<R> {
    pub fn from_runner(runner: R) -> Self {
        Self { runner }
    }

    fn clients(&mut self) -> Result<Vec<WindowInfo>, WindowError> {
        let text = self.runner.run("hyprctl", &["clients", "-j"])?;
        let value = serde_json::from_str::<Value>(&text)
            .map_err(|err| WindowError::new(format!("hyprctl returned {text}: {err}")))?;
        let Some(list) = value.as_array() else {
            return Err(WindowError::new("hyprctl clients was not a list"));
        };
        Ok(list.iter().filter_map(hypr_window).collect())
    }
}

impl HyprlandWindow<ProcessRunner> {}

impl<R: Runner> WindowControl for HyprlandWindow<R> {
    async fn find(
        &mut self,
        title: &str,
        class: Option<&str>,
        pid: Option<i32>,
    ) -> Result<WindowInfo, WindowError> {
        self.clients()?
            .into_iter()
            .find(|window| {
                window.title.contains(title)
                    && class.is_none_or(|class| window.class == class)
                    && pid.is_none_or(|pid| window.pid == pid)
            })
            .ok_or_else(|| WindowError::new(format!("no window matching {title}")))
    }

    async fn activate(
        &mut self,
        target: &WindowTarget,
        _timeout: Duration,
    ) -> Result<(), WindowError> {
        let address = self.address(target).await?;
        self.runner.run(
            "hyprctl",
            &["dispatch", "focuswindow", &format!("address:{address}")],
        )?;
        Ok(())
    }

    async fn wait(
        &mut self,
        title: &str,
        class: Option<&str>,
        _timeout: Duration,
    ) -> Result<WindowInfo, WindowError> {
        self.find(title, class, None).await
    }

    async fn active(&mut self) -> Result<WindowInfo, WindowError> {
        let text = self.runner.run("hyprctl", &["activewindow", "-j"])?;
        let value = serde_json::from_str::<Value>(&text)
            .map_err(|err| WindowError::new(format!("hyprctl returned {text}: {err}")))?;
        hypr_window(&value).ok_or_else(|| WindowError::new("no active window"))
    }

    async fn list(&mut self) -> Result<Vec<WindowInfo>, WindowError> {
        self.clients()
    }

    async fn close(&mut self, target: &WindowTarget) -> Result<(), WindowError> {
        let address = self.address(target).await?;
        self.runner.run(
            "hyprctl",
            &["dispatch", "closewindow", &format!("address:{address}")],
        )?;
        Ok(())
    }

    async fn minimize(&mut self, target: &WindowTarget) -> Result<(), WindowError> {
        let address = self.address(target).await?;
        self.runner.run(
            "hyprctl",
            &[
                "dispatch",
                "movetoworkspacesilent",
                &format!("special:minimized,address:{address}"),
            ],
        )?;
        Ok(())
    }

    async fn move_to(&mut self, target: &WindowTarget, x: i32, y: i32) -> Result<(), WindowError> {
        let info = self.info_of(target).await?;
        if info.tiled == Some(true) {
            return Err(WindowError::new("window is tiled; float it first"));
        }
        self.runner.run(
            "hyprctl",
            &[
                "dispatch",
                "movewindowpixel",
                &format!("exact {x} {y},address:{}", info.handle),
            ],
        )?;
        Ok(())
    }

    async fn resize(&mut self, target: &WindowTarget, w: i32, h: i32) -> Result<(), WindowError> {
        let info = self.info_of(target).await?;
        if info.tiled == Some(true) {
            return Err(WindowError::new("window is tiled; float it first"));
        }
        self.runner.run(
            "hyprctl",
            &[
                "dispatch",
                "resizewindowpixel",
                &format!("exact {w} {h},address:{}", info.handle),
            ],
        )?;
        Ok(())
    }

    async fn maximize(&mut self, _target: &WindowTarget, _on: bool) -> Result<(), WindowError> {
        Err(WindowError::new(
            "win.maximize is not supported on Hyprland",
        ))
    }

    async fn set_workspace(
        &mut self,
        target: &WindowTarget,
        workspace: &str,
    ) -> Result<(), WindowError> {
        let address = self.address(target).await?;
        self.runner.run(
            "hyprctl",
            &[
                "dispatch",
                "movetoworkspacesilent",
                &format!("{workspace},address:{address}"),
            ],
        )?;
        Ok(())
    }
}

impl<R: Runner> HyprlandWindow<R> {
    async fn address(&mut self, target: &WindowTarget) -> Result<String, WindowError> {
        match target {
            WindowTarget::Handle(handle) => Ok(handle.clone()),
            WindowTarget::Title(title) => Ok(self.find(title, None, None).await?.handle),
        }
    }

    async fn info_of(&mut self, target: &WindowTarget) -> Result<WindowInfo, WindowError> {
        match target {
            WindowTarget::Handle(handle) => self
                .clients()?
                .into_iter()
                .find(|window| window.handle == *handle)
                .ok_or_else(|| WindowError::new("no window to control")),
            WindowTarget::Title(title) => self.find(title, None, None).await,
        }
    }
}

fn hypr_window(value: &Value) -> Option<WindowInfo> {
    let address = value.get("address")?.as_str()?.to_owned();
    let geometry = match (
        value.get("at").and_then(|v| v.as_array()),
        value.get("size").and_then(|v| v.as_array()),
    ) {
        (Some(at), Some(size)) if at.len() >= 2 && size.len() >= 2 => Some(Rect {
            x: at[0].as_i64().unwrap_or(0) as i32,
            y: at[1].as_i64().unwrap_or(0) as i32,
            w: size[0].as_i64().unwrap_or(0) as i32,
            h: size[1].as_i64().unwrap_or(0) as i32,
        }),
        _ => None,
    };
    let workspace = value.get("workspace").and_then(|ws| {
        ws.get("name")
            .and_then(|v| v.as_str())
            .map(str::to_owned)
            .or_else(|| {
                ws.get("id")
                    .and_then(|v| v.as_i64())
                    .map(|id| id.to_string())
            })
    });
    Some(WindowInfo {
        title: value
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned(),
        class: value
            .get("class")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned(),
        pid: value.get("pid").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
        handle: address,
        geometry,
        focused: value
            .get("focusHistoryID")
            .and_then(|v| v.as_i64())
            .map(|id| id == 0),
        minimized: Some(workspace.as_deref() == Some("special:minimized")),
        maximized: value
            .get("fullscreen")
            .and_then(|v| v.as_bool())
            .or_else(|| {
                value
                    .get("fullscreen")
                    .and_then(|v| v.as_i64())
                    .map(|mode| mode != 0)
            }),
        workspace,
        tiled: value
            .get("floating")
            .and_then(|v| v.as_bool())
            .map(|floating| !floating),
    })
}

const GNOME_DEST: &str = "org.gnome.Shell.Extensions.Windows";
const GNOME_PATH: &str = "/org/gnome/Shell/Extensions/Windows";

impl<R: Runner> GnomeWindow<R> {
    pub fn from_runner(runner: R) -> Self {
        Self { runner }
    }

    fn call(&mut self, method: &str, arg: Option<&str>) -> Result<String, WindowError> {
        let method = format!("{GNOME_DEST}.{method}");
        let mut args = vec![
            "call",
            "--session",
            "--dest",
            GNOME_DEST,
            "--object-path",
            GNOME_PATH,
            "--method",
        ];
        args.push(method.as_str());
        if let Some(arg) = arg {
            args.push(arg);
        }
        self.runner.run("gdbus", &args).map_err(|err| {
            if err.message.contains("not available") || err.message.contains("failed") {
                WindowError::new("GNOME Window Calls extension is not available")
            } else {
                err
            }
        })
    }

    fn list_json(&mut self) -> Result<Vec<WindowInfo>, WindowError> {
        let text = self.call("List", None)?;
        let text = gnome_payload(&text);
        let value = serde_json::from_str::<Value>(&text)
            .map_err(|err| WindowError::new(format!("GNOME returned {text}: {err}")))?;
        let Some(list) = value.as_array() else {
            return Err(WindowError::new("GNOME window list was not a list"));
        };
        Ok(list
            .iter()
            .filter_map(|item| {
                let id = item.get("id").and_then(|v| v.as_i64())?;
                let geometry = match (
                    item.get("x").and_then(|v| v.as_i64()),
                    item.get("y").and_then(|v| v.as_i64()),
                    item.get("width")
                        .or_else(|| item.get("w"))
                        .and_then(|v| v.as_i64()),
                    item.get("height")
                        .or_else(|| item.get("h"))
                        .and_then(|v| v.as_i64()),
                ) {
                    (Some(x), Some(y), Some(w), Some(h)) => Some(Rect {
                        x: x as i32,
                        y: y as i32,
                        w: w as i32,
                        h: h as i32,
                    }),
                    _ => None,
                };
                Some(WindowInfo {
                    title: item
                        .get("title")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_owned(),
                    class: item
                        .get("wm_class")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_owned(),
                    pid: item.get("pid").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                    handle: id.to_string(),
                    geometry,
                    focused: item.get("focus").and_then(|v| v.as_bool()),
                    minimized: item.get("minimized").and_then(|v| v.as_bool()),
                    maximized: item.get("maximized").and_then(|v| v.as_bool()),
                    workspace: item.get("workspace").map(|value| match value {
                        Value::String(text) => text.clone(),
                        other => other.to_string(),
                    }),
                    tiled: None,
                })
            })
            .collect())
    }
}

fn gnome_payload(text: &str) -> String {
    let trimmed = text.trim();
    if let Some(start) = trimmed.find('[')
        && let Some(end) = trimmed.rfind(']')
    {
        return trimmed[start..=end].to_owned();
    }
    trimmed.trim_matches('\'').to_owned()
}

impl<R: Runner> WindowControl for GnomeWindow<R> {
    async fn find(
        &mut self,
        title: &str,
        class: Option<&str>,
        pid: Option<i32>,
    ) -> Result<WindowInfo, WindowError> {
        self.list_json()?
            .into_iter()
            .find(|window| {
                window.title.contains(title)
                    && class.is_none_or(|class| window.class == class)
                    && pid.is_none_or(|pid| window.pid == pid)
            })
            .ok_or_else(|| WindowError::new(format!("no window matching {title}")))
    }

    async fn activate(
        &mut self,
        target: &WindowTarget,
        _timeout: Duration,
    ) -> Result<(), WindowError> {
        let id = self.gnome_id(target).await?;
        self.call("Activate", Some(&id))?;
        Ok(())
    }

    async fn wait(
        &mut self,
        title: &str,
        class: Option<&str>,
        _timeout: Duration,
    ) -> Result<WindowInfo, WindowError> {
        self.find(title, class, None).await
    }

    async fn active(&mut self) -> Result<WindowInfo, WindowError> {
        self.list_json()?
            .into_iter()
            .next()
            .ok_or_else(|| WindowError::new("no active window"))
    }

    async fn list(&mut self) -> Result<Vec<WindowInfo>, WindowError> {
        self.list_json()
    }

    async fn close(&mut self, target: &WindowTarget) -> Result<(), WindowError> {
        let id = self.gnome_id(target).await?;
        self.call("Close", Some(&id))?;
        Ok(())
    }

    async fn minimize(&mut self, target: &WindowTarget) -> Result<(), WindowError> {
        let id = self.gnome_id(target).await?;
        self.call("Minimize", Some(&id))?;
        Ok(())
    }

    async fn move_to(
        &mut self,
        _target: &WindowTarget,
        _x: i32,
        _y: i32,
    ) -> Result<(), WindowError> {
        Err(WindowError::new(
            "win.move is not supported on GNOME Wayland",
        ))
    }

    async fn resize(
        &mut self,
        _target: &WindowTarget,
        _w: i32,
        _h: i32,
    ) -> Result<(), WindowError> {
        Err(WindowError::new(
            "win.resize is not supported on GNOME Wayland",
        ))
    }

    async fn maximize(&mut self, target: &WindowTarget, on: bool) -> Result<(), WindowError> {
        let id = self.gnome_id(target).await?;
        let method = if on { "Maximize" } else { "Unmaximize" };
        self.call(method, Some(&id))
            .map_err(|_| WindowError::new("win.maximize is not supported on GNOME Wayland"))?;
        Ok(())
    }

    async fn set_workspace(
        &mut self,
        target: &WindowTarget,
        workspace: &str,
    ) -> Result<(), WindowError> {
        let id = self.gnome_id(target).await?;
        self.call("MoveToWorkspace", Some(&format!("{id} {workspace}")))
            .map_err(|_| WindowError::new("win.workspace is not supported on GNOME Wayland"))?;
        Ok(())
    }
}

impl<R: Runner> GnomeWindow<R> {
    async fn gnome_id(&mut self, target: &WindowTarget) -> Result<String, WindowError> {
        match target {
            WindowTarget::Handle(handle) => Ok(handle.clone()),
            WindowTarget::Title(title) => Ok(self.find(title, None, None).await?.handle),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes() -> &'static str {
        r#"[{"id":7,"title":"Notes","wm_class":"notes","pid":4}]"#
    }

    #[test]
    fn gnome_sway_and_hyprland_fixtures_find_activate_close_and_minimize() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let mut gnome = GnomeWindow::from_runner(Fixture {
                next: vec![
                    Ok(notes().to_owned()),
                    Ok("()".to_owned()),
                    Ok(notes().to_owned()),
                    Ok("()".to_owned()),
                    Ok(notes().to_owned()),
                    Ok("()".to_owned()),
                ],
                calls: Vec::new(),
            });
            let found = gnome.find("Notes", None, None).await.expect("gnome find");
            assert_eq!(found.handle, "7");
            gnome
                .activate(&WindowTarget::Handle(found.handle.clone()), Duration::from_secs(1))
                .await
                .expect("gnome activate");
            gnome
                .close(&WindowTarget::Title("Notes".to_owned()))
                .await
                .expect("gnome close");
            gnome
                .minimize(&WindowTarget::Handle("7".to_owned()))
                .await
                .expect("gnome minimize");
            assert!(gnome.runner.calls.iter().any(|(_, args)| {
                args.iter().any(|arg| arg.contains("Activate"))
            }));
            assert!(gnome.runner.calls.iter().any(|(_, args)| {
                args.iter().any(|arg| arg.contains("Close"))
            }));
            assert!(gnome.runner.calls.iter().any(|(_, args)| {
                args.iter().any(|arg| arg.contains("Minimize"))
            }));

            let tree = r#"{"id":1,"name":"root","nodes":[{"id":10,"name":"Notes","app_id":"notes","pid":4,"focused":true,"nodes":[]}]}"#;
            let mut sway = SwayWindow::from_runner(Fixture {
                next: vec![
                    Ok(tree.to_owned()),
                    Ok(String::new()),
                    Ok(tree.to_owned()),
                    Ok(String::new()),
                    Ok(tree.to_owned()),
                    Ok(String::new()),
                ],
                calls: Vec::new(),
            });
            let found = sway.find("Notes", None, None).await.expect("sway find");
            assert_eq!(found.handle, "10");
            sway.activate(&WindowTarget::Handle("10".to_owned()), Duration::from_secs(1))
                .await
                .expect("sway activate");
            sway.close(&WindowTarget::Handle("10".to_owned()))
                .await
                .expect("sway close");
            sway.minimize(&WindowTarget::Handle("10".to_owned()))
                .await
                .expect("sway minimize");

            let clients = r#"[{"address":"0xabc","title":"Notes","class":"notes","pid":4}]"#;
            let mut hypr = HyprlandWindow::from_runner(Fixture {
                next: vec![
                    Ok(clients.to_owned()),
                    Ok(String::new()),
                    Ok(clients.to_owned()),
                    Ok(String::new()),
                    Ok(clients.to_owned()),
                    Ok(String::new()),
                ],
                calls: Vec::new(),
            });
            let found = hypr.find("Notes", None, None).await.expect("hypr find");
            assert_eq!(found.handle, "0xabc");
            hypr.activate(&WindowTarget::Handle("0xabc".to_owned()), Duration::from_secs(1))
                .await
                .expect("hypr activate");
            hypr.close(&WindowTarget::Handle("0xabc".to_owned()))
                .await
                .expect("hypr close");
            hypr.minimize(&WindowTarget::Handle("0xabc".to_owned()))
                .await
                .expect("hypr minimize");
        });
    }

    #[test]
    fn fixtures_read_geometry_and_refuse_tiled_or_unsupported_placement() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let gnome_json = r#"[{"id":7,"title":"Notes","wm_class":"notes","pid":4,"x":10,"y":20,"width":300,"height":200,"focus":true,"minimized":false,"maximized":true,"workspace":1}]"#;
            let mut gnome = GnomeWindow::from_runner(Fixture {
                next: vec![Ok(gnome_json.to_owned()), Ok(gnome_json.to_owned())],
                calls: Vec::new(),
            });
            let found = gnome.find("Notes", None, None).await.expect("gnome find");
            assert_eq!(
                found.geometry,
                Some(Rect {
                    x: 10,
                    y: 20,
                    w: 300,
                    h: 200
                })
            );
            assert_eq!(found.focused, Some(true));
            assert_eq!(found.maximized, Some(true));
            let err = gnome
                .move_to(&WindowTarget::Handle("7".to_owned()), 1, 2)
                .await
                .unwrap_err();
            assert!(err.message.contains("GNOME Wayland"));

            let tree = r#"{"id":1,"name":"root","nodes":[{"id":2,"name":"1","type":"workspace","nodes":[{"id":10,"name":"Notes","app_id":"notes","pid":4,"focused":true,"rect":{"x":8,"y":9,"width":100,"height":50},"nodes":[]}]}]}"#;
            let mut sway = SwayWindow::from_runner(Fixture {
                next: vec![Ok(tree.to_owned()), Ok(tree.to_owned())],
                calls: Vec::new(),
            });
            let found = sway.find("Notes", None, None).await.expect("sway find");
            assert_eq!(
                found.geometry,
                Some(Rect {
                    x: 8,
                    y: 9,
                    w: 100,
                    h: 50
                })
            );
            assert_eq!(found.tiled, Some(true));
            let err = sway
                .move_to(&WindowTarget::Handle("10".to_owned()), 1, 2)
                .await
                .unwrap_err();
            assert!(err.message.contains("tiled"));
            let err = sway
                .maximize(&WindowTarget::Handle("10".to_owned()), true)
                .await
                .unwrap_err();
            assert!(err.message.contains("Sway"));

            let clients = r#"[{"address":"0xabc","title":"Notes","class":"notes","pid":4,"at":[4,5],"size":[80,40],"floating":true,"fullscreen":false,"workspace":{"name":"2"}}]"#;
            let mut hypr = HyprlandWindow::from_runner(Fixture {
                next: vec![Ok(clients.to_owned())],
                calls: Vec::new(),
            });
            let found = hypr.find("Notes", None, None).await.expect("hypr find");
            assert_eq!(
                found.geometry,
                Some(Rect {
                    x: 4,
                    y: 5,
                    w: 80,
                    h: 40
                })
            );
            assert_eq!(found.workspace.as_deref(), Some("2"));
            assert_eq!(found.tiled, Some(false));
        });
    }

    #[test]
    fn missing_extension_and_missing_windows_are_errors() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        runtime.block_on(async {
            let mut gnome = GnomeWindow::from_runner(Fixture {
                next: vec![Err("gdbus failed".to_owned())],
                calls: Vec::new(),
            });
            let err = gnome.find("Notes", None, None).await.unwrap_err();
            assert!(err.message.contains("Window Calls"));

            let mut sway = SwayWindow::from_runner(Fixture {
                next: vec![Ok(r#"{"id":1,"nodes":[]}"#.to_owned())],
                calls: Vec::new(),
            });
            let err = sway.find("Notes", None, None).await.unwrap_err();
            assert!(err.message.contains("no window matching"));

            let mut hypr = HyprlandWindow::from_runner(Fixture {
                next: vec![Ok("[]".to_owned())],
                calls: Vec::new(),
            });
            let err = hypr.find("Notes", None, None).await.unwrap_err();
            assert!(err.message.contains("no window matching"));
        });
    }
}
