use std::time::Duration;

use evdev::uinput::VirtualDevice;
use evdev::{
    AbsoluteAxisCode, AttributeSet, EventType, InputEvent, RelativeAxisCode, UinputAbsSetup,
};

use crate::clipboard::StagedClipboard;
use crate::error::DesktopError;
use crate::keys::tracked_keys;
use crate::layout::LayoutMap;
use crate::screen::screen_span;
use crate::{Button, DesktopInput, KeyCode};

pub struct UinputDesktop {
    device: VirtualDevice,
    width: i32,
    height: i32,
    layout: LayoutMap,
}

impl UinputDesktop {
    pub fn open() -> Result<Self, DesktopError> {
        let (width, height) = screen_span();
        let abs =
            |axis, maximum| UinputAbsSetup::new(axis, evdev::AbsInfo::new(0, 0, maximum, 0, 0, 1));
        let mut relative = AttributeSet::new();
        relative.insert(RelativeAxisCode::REL_X);
        relative.insert(RelativeAxisCode::REL_Y);
        let mut keys = tracked_keys();
        keys.insert(KeyCode::BTN_LEFT);
        keys.insert(KeyCode::BTN_RIGHT);
        keys.insert(KeyCode::BTN_MIDDLE);
        let device = VirtualDevice::builder()
            .map_err(|err| DesktopError::with_hint(err.to_string(), crate::uinput_hint()))?
            .name(b"wand")
            .with_keys(&keys)
            .and_then(|builder| builder.with_relative_axes(&relative))
            .and_then(|builder| builder.with_absolute_axis(&abs(AbsoluteAxisCode::ABS_X, width)))
            .and_then(|builder| builder.with_absolute_axis(&abs(AbsoluteAxisCode::ABS_Y, height)))
            .and_then(|builder| builder.build())
            .map_err(|err| DesktopError::with_hint(err.to_string(), crate::uinput_hint()))?;
        Ok(Self {
            device,
            width,
            height,
            layout: LayoutMap::from_system()?,
        })
    }
}

impl DesktopInput for UinputDesktop {
    async fn move_pointer(
        &mut self,
        x: i32,
        y: i32,
        relative: bool,
        dur: Duration,
    ) -> Result<(), DesktopError> {
        if relative {
            emit(
                &mut self.device,
                &[
                    InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_X.0, x),
                    InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_Y.0, y),
                ],
            )?;
        } else {
            let x = x.clamp(0, self.width);
            let y = y.clamp(0, self.height);
            emit(
                &mut self.device,
                &[
                    InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_X.0, x),
                    InputEvent::new(EventType::ABSOLUTE.0, AbsoluteAxisCode::ABS_Y.0, y),
                ],
            )?;
        }
        // Wayland does not report the cursor position, so the duration is a pause
        // after the move rather than a path sampled along the way.
        if !dur.is_zero() {
            tokio::time::sleep(dur).await;
        }
        Ok(())
    }

    async fn click(&mut self, button: Button, count: u8) -> Result<(), DesktopError> {
        let code = button_code(button);
        for _ in 0..count {
            emit(
                &mut self.device,
                &[InputEvent::new(EventType::KEY.0, code, 1)],
            )?;
            emit(
                &mut self.device,
                &[InputEvent::new(EventType::KEY.0, code, 0)],
            )?;
        }
        Ok(())
    }

    async fn type_text(&mut self, text: &str, delay: Duration) -> Result<(), DesktopError> {
        for ch in text.chars() {
            if let Some((code, shift)) = self.layout.key_for(ch) {
                let mut events = Vec::new();
                if shift {
                    events.push(InputEvent::new(
                        EventType::KEY.0,
                        KeyCode::KEY_LEFTSHIFT.0,
                        1,
                    ));
                }
                events.push(InputEvent::new(EventType::KEY.0, code.0, 1));
                events.push(InputEvent::new(EventType::KEY.0, code.0, 0));
                if shift {
                    events.push(InputEvent::new(
                        EventType::KEY.0,
                        KeyCode::KEY_LEFTSHIFT.0,
                        0,
                    ));
                }
                emit(&mut self.device, &events)?;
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
        emit(
            &mut self.device,
            &[
                InputEvent::new(EventType::KEY.0, key.0, 1),
                InputEvent::new(EventType::KEY.0, key.0, 0),
            ],
        )
    }

    async fn hotkey(&mut self, keys: &[KeyCode]) -> Result<(), DesktopError> {
        let mut events = Vec::with_capacity(keys.len() * 2);
        for key in keys {
            events.push(InputEvent::new(EventType::KEY.0, key.0, 1));
        }
        for key in keys.iter().rev() {
            events.push(InputEvent::new(EventType::KEY.0, key.0, 0));
        }
        emit(&mut self.device, &events)
    }

    async fn press(&mut self, button: Button) -> Result<(), DesktopError> {
        emit(
            &mut self.device,
            &[InputEvent::new(EventType::KEY.0, button_code(button), 1)],
        )
    }

    async fn release(&mut self, button: Button) -> Result<(), DesktopError> {
        emit(
            &mut self.device,
            &[InputEvent::new(EventType::KEY.0, button_code(button), 0)],
        )
    }

    async fn scroll(&mut self, dy: i32, dx: i32) -> Result<(), DesktopError> {
        let mut events = Vec::new();
        if dy != 0 {
            events.push(InputEvent::new(
                EventType::RELATIVE.0,
                RelativeAxisCode::REL_WHEEL.0,
                -dy,
            ));
        }
        if dx != 0 {
            events.push(InputEvent::new(
                EventType::RELATIVE.0,
                RelativeAxisCode::REL_HWHEEL.0,
                dx,
            ));
        }
        if events.is_empty() {
            return Ok(());
        }
        emit(&mut self.device, &events)
    }
}

fn emit(device: &mut VirtualDevice, events: &[InputEvent]) -> Result<(), DesktopError> {
    device
        .emit(events)
        .map_err(|err| DesktopError::new(format!("uinput write failed: {err}")))
}

fn button_code(button: Button) -> u16 {
    match button {
        Button::Left => evdev::KeyCode::BTN_LEFT.0,
        Button::Right => evdev::KeyCode::BTN_RIGHT.0,
        Button::Middle => evdev::KeyCode::BTN_MIDDLE.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "creates a uinput device and destroys it without emitting events"]
    fn create_and_drop_without_events() {
        let device = UinputDesktop::open().expect("uinput device");
        drop(device);
    }
}
