#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod error;
mod ewmh;
mod ipc;
mod kwin;
mod mock;

use std::future::Future;
use std::time::Duration;

pub use error::WindowError;
pub use ewmh::EwmhWindow;
pub use ipc::{Fixture, GnomeWindow, HyprlandWindow, ProcessRunner, SwayWindow};
pub use kwin::KwinWindow;
pub use mock::{MockWindow, WindowCall};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WindowInfo {
    pub title: String,
    pub class: String,
    pub pid: i32,
    pub handle: String,
    pub geometry: Option<Rect>,
    pub focused: Option<bool>,
    pub minimized: Option<bool>,
    pub maximized: Option<bool>,
    pub workspace: Option<String>,
    pub tiled: Option<bool>,
}

impl WindowInfo {
    pub fn new(
        title: impl Into<String>,
        class: impl Into<String>,
        pid: i32,
        handle: impl Into<String>,
    ) -> Self {
        Self {
            title: title.into(),
            class: class.into(),
            pid,
            handle: handle.into(),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowTarget {
    Title(String),
    Handle(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowBackendKind {
    Kwin,
    Ewmh,
    Gnome,
    Sway,
    Hyprland,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowSession {
    pub wayland: bool,
    pub x11: bool,
    pub desktop: String,
}

pub fn select_window_backend(session: &WindowSession) -> Result<WindowBackendKind, WindowError> {
    let desktop = session.desktop.to_ascii_lowercase();
    let named = |needle: &str| desktop.split(':').any(|part| part == needle);
    if session.wayland && named("kde") {
        Ok(WindowBackendKind::Kwin)
    } else if session.wayland && named("gnome") {
        Ok(WindowBackendKind::Gnome)
    } else if named("sway") {
        Ok(WindowBackendKind::Sway)
    } else if named("hyprland") {
        Ok(WindowBackendKind::Hyprland)
    } else if session.x11 && !session.wayland {
        Ok(WindowBackendKind::Ewmh)
    } else {
        Err(WindowError::new(format!(
            "window control is not available on {} {}",
            if session.wayland {
                "wayland"
            } else {
                "this session"
            },
            session.desktop
        )))
    }
}

/// One window backend for a whole script run.
///
/// `find` returns the first match and fails when nothing matches.
/// `activate` brings that window to the front and waits until it is active
/// or the timeout fires.
pub trait WindowControl {
    fn find(
        &mut self,
        title: &str,
        class: Option<&str>,
        pid: Option<i32>,
    ) -> impl Future<Output = Result<WindowInfo, WindowError>>;

    fn activate(
        &mut self,
        target: &WindowTarget,
        timeout: Duration,
    ) -> impl Future<Output = Result<(), WindowError>>;

    fn wait(
        &mut self,
        title: &str,
        class: Option<&str>,
        timeout: Duration,
    ) -> impl Future<Output = Result<WindowInfo, WindowError>>;

    fn active(&mut self) -> impl Future<Output = Result<WindowInfo, WindowError>>;

    fn list(&mut self) -> impl Future<Output = Result<Vec<WindowInfo>, WindowError>>;

    fn close(&mut self, target: &WindowTarget) -> impl Future<Output = Result<(), WindowError>>;

    fn minimize(&mut self, target: &WindowTarget) -> impl Future<Output = Result<(), WindowError>>;

    fn move_to(
        &mut self,
        target: &WindowTarget,
        x: i32,
        y: i32,
    ) -> impl Future<Output = Result<(), WindowError>> {
        let _ = (target, x, y);
        async {
            Err(WindowError::new(
                "win.move is not supported on this backend",
            ))
        }
    }

    fn resize(
        &mut self,
        target: &WindowTarget,
        w: i32,
        h: i32,
    ) -> impl Future<Output = Result<(), WindowError>> {
        let _ = (target, w, h);
        async {
            Err(WindowError::new(
                "win.resize is not supported on this backend",
            ))
        }
    }

    fn maximize(
        &mut self,
        target: &WindowTarget,
        on: bool,
    ) -> impl Future<Output = Result<(), WindowError>> {
        let _ = (target, on);
        async {
            Err(WindowError::new(
                "win.maximize is not supported on this backend",
            ))
        }
    }

    fn set_workspace(
        &mut self,
        target: &WindowTarget,
        workspace: &str,
    ) -> impl Future<Output = Result<(), WindowError>> {
        let _ = (target, workspace);
        async {
            Err(WindowError::new(
                "win.workspace is not supported on this backend",
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kde_wayland_uses_kwin_and_x11_uses_ewmh() {
        let kind = select_window_backend(&WindowSession {
            wayland: true,
            x11: true,
            desktop: "KDE".to_owned(),
        })
        .unwrap();
        assert_eq!(kind, WindowBackendKind::Kwin);
        let kind = select_window_backend(&WindowSession {
            wayland: false,
            x11: true,
            desktop: "KDE".to_owned(),
        })
        .unwrap();
        assert_eq!(kind, WindowBackendKind::Ewmh);
        let kind = select_window_backend(&WindowSession {
            wayland: true,
            x11: false,
            desktop: "GNOME".to_owned(),
        })
        .unwrap();
        assert_eq!(kind, WindowBackendKind::Gnome);
        let kind = select_window_backend(&WindowSession {
            wayland: true,
            x11: false,
            desktop: "sway".to_owned(),
        })
        .unwrap();
        assert_eq!(kind, WindowBackendKind::Sway);
        let kind = select_window_backend(&WindowSession {
            wayland: true,
            x11: false,
            desktop: "Hyprland".to_owned(),
        })
        .unwrap();
        assert_eq!(kind, WindowBackendKind::Hyprland);
    }
}
