use std::fs::OpenOptions;
use std::process::{Command, Stdio};

use crate::error::DesktopError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    Uinput,
    XTest,
    Portal,
    Wlroots,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionKind {
    Wayland,
    X11,
    Unknown,
}

/// Session facts supplied by the caller. Tests build this directly so they do not
/// write process environment variables.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionSnapshot {
    pub wayland_display: Option<String>,
    pub display: Option<String>,
    pub session_type: Option<String>,
    pub current_desktop: Option<String>,
    pub uinput_writable: bool,
    pub xtest_available: bool,
    pub portal_pointer: bool,
    pub portal_keyboard: bool,
    pub portal_eis: bool,
    pub wlroots_pointer: bool,
    pub wlroots_keyboard: bool,
}

impl SessionSnapshot {
    pub fn detect() -> Self {
        let portal = portal_name_is_owned();
        Self {
            wayland_display: nonempty_env("WAYLAND_DISPLAY"),
            display: nonempty_env("DISPLAY"),
            session_type: nonempty_env("XDG_SESSION_TYPE"),
            current_desktop: nonempty_env("XDG_CURRENT_DESKTOP"),
            uinput_writable: uinput_is_writable(),
            xtest_available: crate::xtest::xtest_is_available(),
            portal_pointer: portal,
            portal_keyboard: portal,
            portal_eis: false,
            wlroots_pointer: false,
            wlroots_keyboard: false,
        }
    }

    pub fn session_kind(&self) -> SessionKind {
        if self.wayland_display.is_some() || eq_ignore_ascii(&self.session_type, "wayland") {
            SessionKind::Wayland
        } else if eq_ignore_ascii(&self.session_type, "x11") || self.display.is_some() {
            SessionKind::X11
        } else {
            SessionKind::Unknown
        }
    }

    pub fn desktop_name(&self) -> &str {
        self.current_desktop.as_deref().unwrap_or("unknown")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendChoice {
    pub kind: BackendKind,
    pub reason: String,
}

pub fn select_backend(
    snapshot: &SessionSnapshot,
    forced: Option<BackendKind>,
) -> Result<BackendChoice, DesktopError> {
    match forced {
        Some(BackendKind::Uinput) => {
            if snapshot.uinput_writable {
                Ok(BackendChoice {
                    kind: BackendKind::Uinput,
                    reason: "forced uinput".to_owned(),
                })
            } else {
                Err(DesktopError::with_hint(
                    "uinput was requested but /dev/uinput is not writable",
                    uinput_hint(),
                ))
            }
        }
        Some(BackendKind::Portal) => {
            if snapshot.portal_pointer || snapshot.portal_keyboard {
                Ok(BackendChoice {
                    kind: BackendKind::Portal,
                    reason: if snapshot.portal_eis {
                        "forced portal, EIS offered".to_owned()
                    } else {
                        "forced portal".to_owned()
                    },
                })
            } else {
                Err(DesktopError::new(
                    "portal session has neither pointer nor keyboard",
                ))
            }
        }
        Some(BackendKind::Wlroots) => {
            if snapshot.wlroots_pointer && snapshot.wlroots_keyboard {
                Ok(BackendChoice {
                    kind: BackendKind::Wlroots,
                    reason: "forced wlroots".to_owned(),
                })
            } else {
                Err(DesktopError::new(
                    "wlroots registry is missing zwlr_virtual_pointer_v1 or zwp_virtual_keyboard_v1",
                ))
            }
        }
        Some(BackendKind::XTest) => {
            if snapshot.session_kind() == SessionKind::Wayland {
                Err(DesktopError::new(
                    "xtest was requested on a Wayland session; XTest there only reaches XWayland clients",
                ))
            } else if snapshot.xtest_available {
                Ok(BackendChoice {
                    kind: BackendKind::XTest,
                    reason: "forced xtest".to_owned(),
                })
            } else {
                Err(DesktopError::new(
                    "xtest was requested but the XTEST extension is not available",
                ))
            }
        }
        None => auto_backend(snapshot),
    }
}

fn auto_backend(snapshot: &SessionSnapshot) -> Result<BackendChoice, DesktopError> {
    match snapshot.session_kind() {
        SessionKind::Wayland if snapshot.uinput_writable => Ok(BackendChoice {
            kind: BackendKind::Uinput,
            reason: "Wayland session and /dev/uinput is writable".to_owned(),
        }),
        SessionKind::Wayland => Err(DesktopError::with_hint(
            "Wayland session but /dev/uinput is not writable",
            uinput_hint(),
        )),
        SessionKind::X11 if snapshot.xtest_available => Ok(BackendChoice {
            kind: BackendKind::XTest,
            reason: "X11 session with the XTEST extension".to_owned(),
        }),
        SessionKind::X11 if snapshot.uinput_writable => Ok(BackendChoice {
            kind: BackendKind::Uinput,
            reason: "X11 session without XTEST; /dev/uinput is writable".to_owned(),
        }),
        SessionKind::X11 => Err(DesktopError::new(
            "X11 session but neither XTEST nor a writable /dev/uinput is available",
        )),
        SessionKind::Unknown => Err(DesktopError::new("no Wayland or X11 session was detected")),
    }
}

pub fn uinput_hint() -> &'static str {
    "Grant this user access to /dev/uinput with a uaccess udev rule, or join the input group and log in again. wand doctor prints the rule."
}

fn portal_name_is_owned() -> bool {
    Command::new("busctl")
        .args(["--user", "status", "org.freedesktop.portal.Desktop"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

pub fn uinput_is_writable() -> bool {
    OpenOptions::new()
        .read(true)
        .write(true)
        .open("/dev/uinput")
        .is_ok()
}

fn nonempty_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn eq_ignore_ascii(value: &Option<String>, expected: &str) -> bool {
    value
        .as_deref()
        .is_some_and(|text| text.eq_ignore_ascii_case(expected))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(wayland: bool, display: bool, uinput: bool, xtest: bool) -> SessionSnapshot {
        SessionSnapshot {
            wayland_display: wayland.then(|| "wayland-1".to_owned()),
            display: display.then(|| ":0".to_owned()),
            session_type: None,
            current_desktop: Some("KDE".to_owned()),
            uinput_writable: uinput,
            xtest_available: xtest,
            portal_pointer: false,
            portal_keyboard: false,
            portal_eis: false,
            wlroots_pointer: false,
            wlroots_keyboard: false,
        }
    }

    #[test]
    fn wayland_wins_over_display() {
        let choice = select_backend(&snap(true, true, true, true), None).unwrap();
        assert_eq!(choice.kind, BackendKind::Uinput);
    }

    #[test]
    fn x11_chooses_xtest() {
        let choice = select_backend(&snap(false, true, true, true), None).unwrap();
        assert_eq!(choice.kind, BackendKind::XTest);
    }

    #[test]
    fn unwritable_uinput_on_wayland_names_the_hint() {
        let err = select_backend(&snap(true, true, false, true), None).unwrap_err();
        assert!(err.hint.unwrap().contains("uinput"));
    }

    #[test]
    fn forced_backend_that_is_missing_fails() {
        let err = select_backend(&snap(false, true, false, false), Some(BackendKind::Uinput))
            .unwrap_err();
        assert!(err.message.contains("uinput"));
    }

    #[test]
    fn named_portal_and_wlroots_are_selected_and_auto_stays_on_uinput() {
        let mut snap = snap(true, true, true, false);
        snap.current_desktop = Some("KDE".to_owned());
        snap.portal_pointer = true;
        snap.portal_keyboard = true;
        snap.portal_eis = true;
        snap.wlroots_pointer = true;
        snap.wlroots_keyboard = true;
        assert_eq!(
            select_backend(&snap, Some(BackendKind::Portal))
                .unwrap()
                .kind,
            BackendKind::Portal
        );
        assert_eq!(
            select_backend(&snap, Some(BackendKind::Wlroots))
                .unwrap()
                .kind,
            BackendKind::Wlroots
        );
        assert_eq!(
            select_backend(&snap, None).unwrap().kind,
            BackendKind::Uinput
        );
        snap.wlroots_pointer = false;
        snap.wlroots_keyboard = false;
        assert_eq!(
            select_backend(&snap, None).unwrap().kind,
            BackendKind::Uinput
        );
        let err = select_backend(&snap, Some(BackendKind::Wlroots)).unwrap_err();
        assert!(err.message.contains("zwlr_virtual_pointer_v1"));
        snap.portal_pointer = false;
        snap.portal_keyboard = false;
        let err = select_backend(&snap, Some(BackendKind::Portal)).unwrap_err();
        assert!(err.message.contains("pointer"));
        assert!(err.message.contains("keyboard"));
    }
}
