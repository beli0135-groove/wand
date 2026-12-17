#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod error;
mod keys;
mod layout;
mod mock;
mod probe;
mod uinput;
mod xtest;

pub use error::DesktopError;
pub use evdev::KeyCode;
pub use keys::{parse_chord, parse_key};
pub use mock::{DesktopCall, MockDesktop};
pub use probe::{
    BackendChoice, BackendKind, SessionKind, SessionSnapshot, select_backend, uinput_hint,
    uinput_is_writable,
};
pub use uinput::UinputDesktop;
pub use xtest::XTestDesktop;

use std::future::Future;
use std::time::Duration;

/// One desktop input device for a whole script run.
///
/// Implementations are awaited on a current-thread runtime. The returned futures
/// do not need to be `Send`.
pub trait DesktopInput {
    fn move_pointer(
        &mut self,
        x: i32,
        y: i32,
        relative: bool,
        dur: Duration,
    ) -> impl Future<Output = Result<(), DesktopError>>;

    fn click(
        &mut self,
        button: crate::Button,
        count: u8,
    ) -> impl Future<Output = Result<(), DesktopError>>;

    fn type_text(
        &mut self,
        text: &str,
        delay: Duration,
    ) -> impl Future<Output = Result<(), DesktopError>>;

    fn key(&mut self, key: KeyCode) -> impl Future<Output = Result<(), DesktopError>>;

    fn hotkey(&mut self, keys: &[KeyCode]) -> impl Future<Output = Result<(), DesktopError>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}
