#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod ast;
mod blocks;
mod error;
mod fmt;
mod include;
mod parser;
mod shape;

pub use ast::*;
pub use error::SyntaxError;
pub use fmt::{format_script, format_source};
pub use include::{ExpandError, expand_imports, expand_includes};
pub use parser::parse;
pub use shape::{is_builtin, is_builtin_fn};

pub type Span = std::ops::Range<usize>;
