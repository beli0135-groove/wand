#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod check;
mod error;
mod op;

pub use check::lower;
pub use error::CheckError;
pub use op::*;
pub use wand_syntax::{DurationMs, Span};
