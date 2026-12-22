use std::time::Duration;

use crate::{WindowControl, WindowError, WindowInfo, WindowTarget};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowCall {
    Find { title: String },
    Activate,
    Wait { title: String },
    Active,
    List,
    Close,
    Minimize,
    Move { x: i32, y: i32 },
    Resize { w: i32, h: i32 },
    Maximize { on: bool },
    Workspace { workspace: String },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MockWindow {
    pub calls: Vec<WindowCall>,
    pub windows: Vec<WindowInfo>,
    pub active: Option<String>,
    pub placement_error: Option<String>,
}

impl MockWindow {
    fn matches<'a>(
        &'a self,
        title: &str,
        class: Option<&str>,
        pid: Option<i32>,
    ) -> Option<&'a WindowInfo> {
        self.windows.iter().find(|window| {
            window.title.contains(title)
                && class.is_none_or(|class| window.class == class)
                && pid.is_none_or(|pid| window.pid == pid)
        })
    }
}

impl WindowControl for MockWindow {
    async fn find(
        &mut self,
        title: &str,
        class: Option<&str>,
        pid: Option<i32>,
    ) -> Result<WindowInfo, WindowError> {
        self.calls.push(WindowCall::Find {
            title: title.to_owned(),
        });
        self.matches(title, class, pid)
            .cloned()
            .ok_or_else(|| WindowError::new(format!("no window matching {title}")))
    }

    async fn activate(
        &mut self,
        target: &WindowTarget,
        _timeout: Duration,
    ) -> Result<(), WindowError> {
        self.calls.push(WindowCall::Activate);
        let info = match target {
            WindowTarget::Handle(handle) => {
                self.windows.iter().find(|window| window.handle == *handle)
            }
            WindowTarget::Title(title) => self.matches(title, None, None),
        };
        let info = info.ok_or_else(|| WindowError::new("no window to activate"))?;
        self.active = Some(info.handle.clone());
        Ok(())
    }

    async fn wait(
        &mut self,
        title: &str,
        class: Option<&str>,
        _timeout: Duration,
    ) -> Result<WindowInfo, WindowError> {
        self.calls.push(WindowCall::Wait {
            title: title.to_owned(),
        });
        self.matches(title, class, None)
            .cloned()
            .ok_or_else(|| WindowError::new(format!("timed out waiting for {title}")))
    }

    async fn active(&mut self) -> Result<WindowInfo, WindowError> {
        self.calls.push(WindowCall::Active);
        let handle = self
            .active
            .as_deref()
            .ok_or_else(|| WindowError::new("no active window"))?;
        self.windows
            .iter()
            .find(|window| window.handle == handle)
            .cloned()
            .ok_or_else(|| WindowError::new("no active window"))
    }

    async fn list(&mut self) -> Result<Vec<WindowInfo>, WindowError> {
        self.calls.push(WindowCall::List);
        Ok(self.windows.clone())
    }

    async fn close(&mut self, target: &WindowTarget) -> Result<(), WindowError> {
        self.calls.push(WindowCall::Close);
        let handle = self.resolve(target)?;
        self.windows.retain(|window| window.handle != handle);
        if self.active.as_deref() == Some(handle.as_str()) {
            self.active = None;
        }
        Ok(())
    }

    async fn minimize(&mut self, target: &WindowTarget) -> Result<(), WindowError> {
        self.calls.push(WindowCall::Minimize);
        let _ = self.resolve(target)?;
        Ok(())
    }

    async fn move_to(&mut self, target: &WindowTarget, x: i32, y: i32) -> Result<(), WindowError> {
        self.calls.push(WindowCall::Move { x, y });
        let _ = self.resolve(target)?;
        self.refuse_placement()
    }

    async fn resize(&mut self, target: &WindowTarget, w: i32, h: i32) -> Result<(), WindowError> {
        self.calls.push(WindowCall::Resize { w, h });
        let _ = self.resolve(target)?;
        self.refuse_placement()
    }

    async fn maximize(&mut self, target: &WindowTarget, on: bool) -> Result<(), WindowError> {
        self.calls.push(WindowCall::Maximize { on });
        let _ = self.resolve(target)?;
        self.refuse_placement()
    }

    async fn set_workspace(
        &mut self,
        target: &WindowTarget,
        workspace: &str,
    ) -> Result<(), WindowError> {
        self.calls.push(WindowCall::Workspace {
            workspace: workspace.to_owned(),
        });
        let _ = self.resolve(target)?;
        self.refuse_placement()
    }
}

impl MockWindow {
    fn resolve(&self, target: &WindowTarget) -> Result<String, WindowError> {
        let info = match target {
            WindowTarget::Handle(handle) => {
                self.windows.iter().find(|window| window.handle == *handle)
            }
            WindowTarget::Title(title) => self.matches(title, None, None),
        };
        info.map(|window| window.handle.clone())
            .ok_or_else(|| WindowError::new("no window to control"))
    }

    fn refuse_placement(&self) -> Result<(), WindowError> {
        if let Some(message) = &self.placement_error {
            Err(WindowError::new(message.clone()))
        } else {
            Ok(())
        }
    }
}
