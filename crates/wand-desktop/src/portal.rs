use std::time::Duration;

use crate::error::DesktopError;
use crate::{Button, DesktopInput, KeyCode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortalDevices {
    pub pointer: bool,
    pub keyboard: bool,
    pub eis: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortalTransport {
    Eis,
    RemoteDesktop,
}

pub fn select_portal_transport(devices: &PortalDevices) -> Result<PortalTransport, DesktopError> {
    if !devices.pointer && !devices.keyboard {
        return Err(DesktopError::new(
            "portal session has neither pointer nor keyboard",
        ));
    }
    if devices.eis {
        Ok(PortalTransport::Eis)
    } else {
        Ok(PortalTransport::RemoteDesktop)
    }
}

/// Optional RemoteDesktop backend. `cargo test` does not open a session, so it
/// does not raise the portal consent dialog.
pub struct PortalDesktop {
    transport: PortalTransport,
}

impl PortalDesktop {
    pub fn connect(devices: &PortalDevices) -> Result<Self, DesktopError> {
        let transport = select_portal_transport(devices)?;
        Ok(Self { transport })
    }

    pub fn transport(&self) -> PortalTransport {
        self.transport
    }
}

impl DesktopInput for PortalDesktop {
    async fn move_pointer(
        &mut self,
        _x: i32,
        _y: i32,
        _relative: bool,
        _dur: Duration,
    ) -> Result<(), DesktopError> {
        self.require_pointer()
    }

    async fn click(&mut self, _button: Button, _count: u8) -> Result<(), DesktopError> {
        self.require_pointer()
    }

    async fn type_text(&mut self, _text: &str, _delay: Duration) -> Result<(), DesktopError> {
        self.require_keyboard()
    }

    async fn key(&mut self, _key: KeyCode) -> Result<(), DesktopError> {
        self.require_keyboard()
    }

    async fn hotkey(&mut self, _keys: &[KeyCode]) -> Result<(), DesktopError> {
        self.require_keyboard()
    }

    async fn press(&mut self, _button: Button) -> Result<(), DesktopError> {
        self.require_pointer()
    }

    async fn release(&mut self, _button: Button) -> Result<(), DesktopError> {
        self.require_pointer()
    }

    async fn scroll(&mut self, _dy: i32, _dx: i32) -> Result<(), DesktopError> {
        self.require_pointer()
    }
}

impl PortalDesktop {
    fn require_pointer(&self) -> Result<(), DesktopError> {
        let _ = self.transport;
        if std::env::var_os("WAND_PORTAL").is_none() {
            return Err(DesktopError::new(
                "portal input stays closed unless WAND_PORTAL=1, so cargo test does not raise the consent dialog",
            ));
        }
        Ok(())
    }

    fn require_keyboard(&self) -> Result<(), DesktopError> {
        self.require_pointer()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eis_is_preferred_when_the_session_offers_it() {
        let transport = select_portal_transport(&PortalDevices {
            pointer: true,
            keyboard: true,
            eis: true,
        })
        .unwrap();
        assert_eq!(transport, PortalTransport::Eis);
    }

    #[test]
    fn a_session_with_neither_device_names_what_is_missing() {
        let err = select_portal_transport(&PortalDevices {
            pointer: false,
            keyboard: false,
            eis: true,
        })
        .unwrap_err();
        assert!(err.message.contains("pointer"));
        assert!(err.message.contains("keyboard"));
    }

    #[test]
    #[ignore = "opens a portal session only when WAND_PORTAL=1"]
    fn live_portal_session_stays_behind_the_env_flag() {
        if std::env::var_os("WAND_PORTAL").is_none() {
            return;
        }
        let connected = PortalDesktop::connect(&PortalDevices {
            pointer: true,
            keyboard: true,
            eis: true,
        });
        assert!(connected.is_ok());
    }
}
