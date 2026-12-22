#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod error;
mod live;
mod mock;
mod tree;

use std::future::Future;

pub use error::A11yError;
pub use live::{LiveA11y, a11y_bus_status};
pub use mock::MockA11y;
pub use tree::{A11yElement, A11yNode, A11yQuery, ClickVia, match_nodes};

pub trait A11yControl {
    fn find(
        &mut self,
        query: &A11yQuery,
    ) -> impl Future<Output = Result<Option<A11yElement>, A11yError>>;

    fn list(
        &mut self,
        app: Option<&str>,
    ) -> impl Future<Output = Result<Vec<A11yElement>, A11yError>>;

    fn click(
        &mut self,
        element: &A11yElement,
        via: ClickVia,
    ) -> impl Future<Output = Result<ClickResult, A11yError>>;

    fn set_text(
        &mut self,
        element: &A11yElement,
        text: &str,
    ) -> impl Future<Output = Result<bool, A11yError>>;

    fn read(&mut self, element: &A11yElement) -> impl Future<Output = Result<String, A11yError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClickResult {
    Action,
    NeedMouse { x: i32, y: i32 },
}
