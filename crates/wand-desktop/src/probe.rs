use std::fs::OpenOptions;

use crate::error::DesktopError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendKind {
    Uinput,
    XTest,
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
}

impl SessionSnapshot {
    pub fn detect() -> Self {
        Self {
            wayland_display: nonempty_env("WAYLAND_DISPLAY"),
            display: nonempty_env("DISPLAY"),
            session_type: nonempty_env("XDG_SESSION_TYPE"),
            current_desktop: nonempty_env("XDG_CURRENT_DESKTOP"),
            uinput_writable: uinput_is_writable(),
            xtest_available: crate::xtest::xtest_is_available(),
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
}
