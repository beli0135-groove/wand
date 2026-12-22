#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod capture;
mod error;
mod image;
mod matching;
mod mock;

use std::future::Future;

pub use capture::{CaptureKind, LiveScreen, capture_status, portal_available, select_capture};
pub use error::ScreenError;
pub use image::{Frame, OutputMap, decode_png, encode_png};

pub fn image_output() -> OutputMap {
    OutputMap {
        logical_x: 0,
        logical_y: 0,
        logical_w: 64,
        logical_h: 64,
        physical_x: 0,
        physical_y: 0,
        scale: 1.0,
    }
}
pub use matching::{MatchHit, find_template, pixel_color};
pub use mock::MockScreen;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Region {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

pub trait ScreenCapture {
    fn capture(&mut self) -> impl Future<Output = Result<Frame, ScreenError>>;
}
