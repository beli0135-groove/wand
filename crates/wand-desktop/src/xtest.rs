use std::time::Duration;

use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::xproto::{
    BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, KEY_PRESS_EVENT, KEY_RELEASE_EVENT,
    MOTION_NOTIFY_EVENT,
};
use x11rb::protocol::xtest::{ConnectionExt, X11_EXTENSION_NAME};
use x11rb::rust_connection::RustConnection;

use crate::clipboard::StagedClipboard;
use crate::error::DesktopError;
use crate::layout::LayoutMap;
use crate::{Button, DesktopInput, KeyCode};

pub struct XTestDesktop {
    conn: RustConnection,
    root: u32,
    layout: LayoutMap,
}

impl XTestDesktop {
    pub fn connect() -> Result<Self, DesktopError> {
        let (conn, screen_num) = x11rb::connect(None).map_err(|err| {
            DesktopError::new(format!("could not connect to the X server: {err}"))
        })?;
        let present = conn
            .extension_information(X11_EXTENSION_NAME)
            .map_err(|err| DesktopError::new(err.to_string()))?
            .is_some();
        if !present {
            return Err(DesktopError::new("the X server does not offer XTEST"));
        }
        let root = conn.setup().roots.get(screen_num).map(|screen| screen.root);
        let Some(root) = root else {
            return Err(DesktopError::new("the X server has no default screen"));
        };
        Ok(Self {
            conn,
            root,
            layout: LayoutMap::from_system()?,
        })
    }
}

pub fn xtest_is_available() -> bool {
    let Ok((conn, _)) = x11rb::connect(None) else {
        return false;
    };
    conn.extension_information(X11_EXTENSION_NAME)
        .ok()
        .flatten()
        .is_some()
}

impl DesktopInput for XTestDesktop {
    async fn move_pointer(
        &mut self,
        x: i32,
        y: i32,
        relative: bool,
        dur: Duration,
    ) -> Result<(), DesktopError> {
        let detail = u8::from(relative);
        self.fake(
            MOTION_NOTIFY_EVENT,
            detail,
            if relative { 0 } else { self.root },
            i16_coord(x),
            i16_coord(y),
        )?;
        if !dur.is_zero() {
            tokio::time::sleep(dur).await;
        }
        Ok(())
    }

    async fn click(&mut self, button: Button, count: u8) -> Result<(), DesktopError> {
        let detail = match button {
            Button::Left => 1,
            Button::Middle => 2,
            Button::Right => 3,
        };
        for _ in 0..count {
            self.fake(BUTTON_PRESS_EVENT, detail, 0, 0, 0)?;
            self.fake(BUTTON_RELEASE_EVENT, detail, 0, 0, 0)?;
        }
        Ok(())
    }

    async fn type_text(&mut self, text: &str, delay: Duration) -> Result<(), DesktopError> {
        for ch in text.chars() {
            if let Some((code, shift)) = self.layout.key_for(ch) {
                if shift {
                    self.tap(KeyCode::KEY_LEFTSHIFT, true)?;
                }
                self.tap(code, true)?;
                self.tap(code, false)?;
                if shift {
                    self.tap(KeyCode::KEY_LEFTSHIFT, false)?;
                }
            } else {
                let staged = StagedClipboard::stage(ch)?;
                self.hotkey(&[KeyCode::KEY_LEFTCTRL, KeyCode::KEY_V])
                    .await?;
                staged.restore()?;
            }
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
        }
        Ok(())
    }

    async fn key(&mut self, key: KeyCode) -> Result<(), DesktopError> {
        self.tap(key, true)?;
        self.tap(key, false)
    }

    async fn hotkey(&mut self, keys: &[KeyCode]) -> Result<(), DesktopError> {
        for key in keys {
            self.tap(*key, true)?;
        }
        for key in keys.iter().rev() {
            self.tap(*key, false)?;
        }
        Ok(())
    }

    async fn press(&mut self, button: Button) -> Result<(), DesktopError> {
        self.fake(BUTTON_PRESS_EVENT, button_detail(button), 0, 0, 0)
    }

    async fn release(&mut self, button: Button) -> Result<(), DesktopError> {
        self.fake(BUTTON_RELEASE_EVENT, button_detail(button), 0, 0, 0)
    }

    async fn scroll(&mut self, dy: i32, dx: i32) -> Result<(), DesktopError> {
        let vertical = if dy > 0 { 5 } else { 4 };
        for _ in 0..dy.unsigned_abs() {
            self.fake(BUTTON_PRESS_EVENT, vertical, 0, 0, 0)?;
            self.fake(BUTTON_RELEASE_EVENT, vertical, 0, 0, 0)?;
        }
        let horizontal = if dx > 0 { 7 } else { 6 };
        for _ in 0..dx.unsigned_abs() {
            self.fake(BUTTON_PRESS_EVENT, horizontal, 0, 0, 0)?;
            self.fake(BUTTON_RELEASE_EVENT, horizontal, 0, 0, 0)?;
        }
        Ok(())
    }
}

fn button_detail(button: Button) -> u8 {
    match button {
        Button::Left => 1,
        Button::Middle => 2,
        Button::Right => 3,
    }
}

impl XTestDesktop {
    fn tap(&self, key: KeyCode, down: bool) -> Result<(), DesktopError> {
        let kind = if down {
            KEY_PRESS_EVENT
        } else {
            KEY_RELEASE_EVENT
        };
        let code = u8::try_from(key.code().saturating_add(8)).map_err(|_| {
            DesktopError::new(format!("keycode {} does not fit in X11", key.code()))
        })?;
        self.fake(kind, code, 0, 0, 0)
    }

    fn fake(&self, kind: u8, detail: u8, root: u32, x: i16, y: i16) -> Result<(), DesktopError> {
        self.conn
            .xtest_fake_input(kind, detail, 0, root, x, y, 0)
            .map_err(|err| DesktopError::new(err.to_string()))?
            .check()
            .map_err(|err| DesktopError::new(err.to_string()))
    }
}

fn i16_coord(value: i32) -> i16 {
    i16::try_from(value).unwrap_or(if value < 0 { i16::MIN } else { i16::MAX })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "runs only under a dedicated X server such as Xvfb, never against a Wayland DISPLAY"]
    fn connects_when_a_dedicated_x_server_is_present() {
        if std::env::var_os("WAND_XVFB").is_none() {
            return;
        }
        XTestDesktop::connect().expect("XTEST on the dedicated server");
    }
}
