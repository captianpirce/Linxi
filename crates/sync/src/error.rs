//! Typed errors for the WebDAV sync engine.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum SyncError {
    #[error("remote precondition failed (concurrent modification)")]
    PreconditionFailed,
    #[error("invalid sync configuration: {0}")]
    InvalidConfig(String),
    #[error("serialization failed: {0}")]
    Serialization(String),
    #[error("compression failed: {0}")]
    Compression(String),
    #[error("remote storage error: {0}")]
    Remote(String),
    #[error("authentication failed: {0}")]
    Auth(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
