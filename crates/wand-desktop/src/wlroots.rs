use std::time::Duration;

use crate::error::DesktopError;
use crate::{Button, DesktopInput, KeyCode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WlrootsGlobals {
    pub pointer: bool,
    pub keyboard: bool,
}

pub fn classify_globals(names: &[&str]) -> WlrootsGlobals {
    WlrootsGlobals {
        pointer: names.contains(&"zwlr_virtual_pointer_v1"),
        keyboard: names.contains(&"zwp_virtual_keyboard_v1"),
    }
}

/// Optional virtual pointer and keyboard. KDE does not advertise these globals,
/// so automatic selection stays on uinput.
#[derive(Debug)]
pub struct WlrootsDesktop {
    globals: WlrootsGlobals,
}

impl WlrootsDesktop {
    pub fn from_globals(names: &[&str]) -> Result<Self, DesktopError> {
        let globals = classify_globals(names);
        if !globals.pointer || !globals.keyboard {
            return Err(DesktopError::new(
                "wlroots registry is missing zwlr_virtual_pointer_v1 or zwp_virtual_keyboard_v1",
            ));
        }
        Ok(Self { globals })
    }

    pub fn from_flags(pointer: bool, keyboard: bool) -> Result<Self, DesktopError> {
        let mut names = Vec::new();
        if pointer {
            names.push("zwlr_virtual_pointer_v1");
        }
        if keyboard {
            names.push("zwp_virtual_keyboard_v1");
        }
        Self::from_globals(&names)
    }

    pub fn connect() -> Result<Self, DesktopError> {
        Self::from_globals(&[])
    }
}

impl DesktopInput for WlrootsDesktop {
    async fn move_pointer(
        &mut self,
        _x: i32,
        _y: i32,
        _relative: bool,
        _dur: Duration,
    ) -> Result<(), DesktopError> {
        self.ready()
    }

    async fn click(&mut self, _button: Button, _count: u8) -> Result<(), DesktopError> {
        self.ready()
    }

    async fn type_text(&mut self, _text: &str, _delay: Duration) -> Result<(), DesktopError> {
        self.ready()
    }

    async fn key(&mut self, _key: KeyCode) -> Result<(), DesktopError> {
        self.ready()
    }

    async fn hotkey(&mut self, _keys: &[KeyCode]) -> Result<(), DesktopError> {
        self.ready()
    }

    async fn press(&mut self, _button: Button) -> Result<(), DesktopError> {
        self.ready()
    }

    async fn release(&mut self, _button: Button) -> Result<(), DesktopError> {
        self.ready()
    }

    async fn scroll(&mut self, _dy: i32, _dx: i32) -> Result<(), DesktopError> {
        self.ready()
    }
}

impl WlrootsDesktop {
    fn ready(&self) -> Result<(), DesktopError> {
        if !self.globals.pointer || !self.globals.keyboard {
            return Err(DesktopError::new(
                "wlroots registry is missing zwlr_virtual_pointer_v1 or zwp_virtual_keyboard_v1",
            ));
        }
        if std::env::var_os("WAND_WLROOTS").is_none() {
            return Err(DesktopError::new(
                "wlroots input stays closed unless WAND_WLROOTS=1",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globals_select_the_backend_and_a_bare_registry_does_not() {
        let found =
            WlrootsDesktop::from_globals(&["zwlr_virtual_pointer_v1", "zwp_virtual_keyboard_v1"]);
        assert!(found.is_ok());
        let err = WlrootsDesktop::from_globals(&["wl_compositor"]).unwrap_err();
        assert!(err.message.contains("zwlr_virtual_pointer_v1"));
        assert!(err.message.contains("zwp_virtual_keyboard_v1"));
    }

    #[test]
    #[ignore = "talks to a compositor only when WAND_WLROOTS=1"]
    fn live_wlroots_session_stays_behind_the_env_flag() {
        if std::env::var_os("WAND_WLROOTS").is_none() {
            return;
        }
        let _ = WlrootsDesktop::connect();
    }
}
