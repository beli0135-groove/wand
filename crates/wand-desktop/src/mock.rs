use std::time::Duration;

use crate::error::DesktopError;
use crate::{Button, DesktopInput, KeyCode};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesktopCall {
    Move {
        x: i32,
        y: i32,
        relative: bool,
        dur_ms: u128,
    },
    Click {
        button: Button,
        count: u8,
    },
    Type {
        text: String,
        delay_ms: u128,
    },
    Key {
        code: u16,
    },
    Hotkey {
        codes: Vec<u16>,
    },
}

#[derive(Debug, Default)]
pub struct MockDesktop {
    pub calls: Vec<DesktopCall>,
}

impl DesktopInput for MockDesktop {
    async fn move_pointer(
        &mut self,
        x: i32,
        y: i32,
        relative: bool,
        dur: Duration,
    ) -> Result<(), DesktopError> {
        self.calls.push(DesktopCall::Move {
            x,
            y,
            relative,
            dur_ms: dur.as_millis(),
        });
        Ok(())
    }

    async fn click(&mut self, button: Button, count: u8) -> Result<(), DesktopError> {
        self.calls.push(DesktopCall::Click { button, count });
        Ok(())
    }

    async fn type_text(&mut self, text: &str, delay: Duration) -> Result<(), DesktopError> {
        self.calls.push(DesktopCall::Type {
            text: text.to_owned(),
            delay_ms: delay.as_millis(),
        });
        Ok(())
    }

    async fn key(&mut self, key: KeyCode) -> Result<(), DesktopError> {
        self.calls.push(DesktopCall::Key { code: key.code() });
        Ok(())
    }

    async fn hotkey(&mut self, keys: &[KeyCode]) -> Result<(), DesktopError> {
        self.calls.push(DesktopCall::Hotkey {
            codes: keys.iter().map(|key| key.code()).collect(),
        });
        Ok(())
    }
}
