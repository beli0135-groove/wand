use thiserror::Error;

#[derive(Debug, Error)]
#[error("{message}")]
pub struct WindowError {
    pub message: String,
}

impl WindowError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}
