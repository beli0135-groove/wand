#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod cdp;
mod error;
mod mock;

pub use cdp::{CdpBrowser, find_chromium};
pub use error::BrowserError;
pub use mock::{BrowserCall, MockBrowser};

use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadWait {
    Load,
    Idle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementState {
    Visible,
    Hidden,
    Attached,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectBy {
    Value,
    Label,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OpenOptions {
    pub headless: bool,
    pub profile: Option<PathBuf>,
    pub attach: Option<String>,
}

/// One browser session for a whole script run.
pub trait Browser {
    fn open(&mut self, options: OpenOptions) -> impl Future<Output = Result<(), BrowserError>>;
    fn close(&mut self) -> impl Future<Output = Result<(), BrowserError>>;
    fn goto(&mut self, url: &str, wait: LoadWait)
    -> impl Future<Output = Result<(), BrowserError>>;
    fn click(
        &mut self,
        selector: &str,
        button: Button,
        count: u8,
        timeout: Duration,
    ) -> impl Future<Output = Result<(), BrowserError>>;
    fn fill(
        &mut self,
        selector: &str,
        text: &str,
        timeout: Duration,
    ) -> impl Future<Output = Result<(), BrowserError>>;
    fn wait_for(
        &mut self,
        selector: &str,
        state: ElementState,
        timeout: Duration,
    ) -> impl Future<Output = Result<(), BrowserError>>;
    fn read(
        &mut self,
        selector: &str,
        attr: Option<&str>,
        timeout: Duration,
    ) -> impl Future<Output = Result<String, BrowserError>>;
    fn select(
        &mut self,
        selector: &str,
        value: &str,
        by: SelectBy,
        timeout: Duration,
    ) -> impl Future<Output = Result<(), BrowserError>>;
}
