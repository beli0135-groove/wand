#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod cdp;
mod error;
mod mock;

pub use cdp::{CdpBrowser, find_chromium};
pub use error::BrowserError;
pub use mock::{BrowserCall, MockBrowser};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TabInfo {
    pub index: i64,
    pub title: String,
    pub url: String,
    pub active: bool,
}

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
    fn type_text(
        &mut self,
        selector: &str,
        text: &str,
        delay: Duration,
    ) -> impl Future<Output = Result<(), BrowserError>>;
    fn press(
        &mut self,
        key: &str,
        selector: Option<&str>,
    ) -> impl Future<Output = Result<(), BrowserError>>;
    fn screenshot(
        &mut self,
        path: &str,
        selector: Option<&str>,
    ) -> impl Future<Output = Result<(), BrowserError>>;
    fn eval(&mut self, source: &str) -> impl Future<Output = Result<String, BrowserError>>;
    fn eval_json_value(
        &mut self,
        source: &str,
    ) -> impl Future<Output = Result<serde_json::Value, BrowserError>>;
    fn exists(
        &mut self,
        selector: &str,
        state: ElementState,
        timeout: Duration,
    ) -> impl Future<Output = Result<bool, BrowserError>>;
    fn move_to(
        &mut self,
        selector: &str,
        human: bool,
        offset: Option<(i32, i32)>,
    ) -> impl Future<Output = Result<(), BrowserError>>;
    fn bring_to_front(&mut self) -> impl Future<Output = Result<(), BrowserError>>;
    fn tabs(&mut self) -> impl Future<Output = Result<Vec<TabInfo>, BrowserError>>;
    fn switch_tab_index(&mut self, index: i64) -> impl Future<Output = Result<(), BrowserError>>;
    fn switch_tab_title(&mut self, title: &str) -> impl Future<Output = Result<(), BrowserError>>;
    fn switch_tab_url(&mut self, url: &str) -> impl Future<Output = Result<(), BrowserError>>;
    fn new_tab(&mut self, url: &str) -> impl Future<Output = Result<(), BrowserError>>;
    fn close_tab(&mut self) -> impl Future<Output = Result<(), BrowserError>>;
    fn frame(&mut self, selector: Option<&str>) -> impl Future<Output = Result<(), BrowserError>>;
    fn set_dialog_policy(
        &mut self,
        accept: bool,
        prompt: Option<&str>,
    ) -> impl Future<Output = Result<(), BrowserError>>;
    fn upload(
        &mut self,
        selector: &str,
        paths: &[String],
    ) -> impl Future<Output = Result<(), BrowserError>>;
    fn wait_download(
        &mut self,
        dir: Option<&str>,
        timeout: Duration,
    ) -> impl Future<Output = Result<String, BrowserError>>;
}

pub fn prepare_screenshot(path: &str) -> Result<(), BrowserError> {
    let path = std::path::Path::new(path);
    if let Some(parent) = path.parent() {
        if parent.as_os_str().is_empty() {
            return Ok(());
        }
        std::fs::create_dir_all(parent).map_err(|err| {
            BrowserError::new(format!(
                "could not create screenshot directory {}: {err}",
                parent.display()
            ))
        })?;
    }
    Ok(())
}
