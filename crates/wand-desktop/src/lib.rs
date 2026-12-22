#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod clipboard;
mod curve;
mod error;
mod keys;
mod layout;
mod mock;
mod portal;
mod probe;
mod screen;
mod uinput;
mod wlroots;
mod xtest;

pub use clipboard::{
    MemoryClipboard, clipboard_clear, clipboard_get, clipboard_set, clipboard_status,
    set_clipboard_test_env,
};
pub use curve::{sample_curve, sample_line};
pub use error::DesktopError;
pub use evdev::KeyCode;
pub use keys::{parse_chord, parse_key};
pub use mock::{DesktopCall, MockDesktop};
pub use portal::{PortalDesktop, PortalDevices, PortalTransport, select_portal_transport};
pub use probe::{
    BackendChoice, BackendKind, SessionKind, SessionSnapshot, select_backend, uinput_hint,
    uinput_is_writable,
};
pub use screen::{OutputLayout, desktop_outputs};
pub use uinput::UinputDesktop;
pub use wlroots::{WlrootsDesktop, WlrootsGlobals, classify_globals};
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

    fn press(&mut self, button: Button) -> impl Future<Output = Result<(), DesktopError>>;

    fn release(&mut self, button: Button) -> impl Future<Output = Result<(), DesktopError>>;

    fn scroll(&mut self, dy: i32, dx: i32) -> impl Future<Output = Result<(), DesktopError>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}
