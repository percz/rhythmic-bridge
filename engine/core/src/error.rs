//! Error type shared by every crate. Library code never panics on user input.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum RbError {
    #[error("invalid parameter: {0}")]
    InvalidParameter(String),
    #[error("audio error: {0}")]
    Audio(String),
    #[error("analysis error: {0}")]
    Analysis(String),
    #[error("export error: {0}")]
    Export(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("insufficient rhythmic information: {0}")]
    InsufficientRhythm(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Other(String),
}

pub type RbResult<T> = Result<T, RbError>;

impl RbError {
    pub fn invalid(msg: impl Into<String>) -> Self {
        RbError::InvalidParameter(msg.into())
    }
}
