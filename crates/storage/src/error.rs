//! Stable, structured storage errors.
//!
//! Error text never contains request URLs, authorization headers, cookies,
//! signed query strings, or credential values. Transport backends therefore
//! report classified failures instead of forwarding their native error text.

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub type StorageResult<T> = Result<T, StorageError>;

/// A failure while listing, testing, opening, or reading a source.
#[derive(Debug, Error)]
pub enum StorageError {
    #[error("invalid configuration ({code}): {message}")]
    InvalidConfig { code: String, message: String },

    #[error("authentication required ({code}): {message}")]
    AuthRequired { code: String, message: String },

    #[error("unsupported capability ({code}): {message}")]
    UnsupportedCapability { code: String, message: String },

    #[error("remote entry was not found")]
    NotFound { code: String, message: String },

    #[error("permission denied ({code}): {message}")]
    PermissionDenied { code: String, message: String },

    #[error("range is not satisfiable: requested offset {start}, length {length}, resource length {total:?}")]
    RangeNotSatisfiable {
        start: u64,
        length: u64,
        total: Option<u64>,
    },

    #[error("remote link expired")]
    LinkExpired,

    #[error("remote protocol error ({code}): {message}")]
    Protocol { code: String, message: String },

    #[error("remote HTTP {status} ({code})")]
    Http {
        status: u16,
        code: String,
        message: String,
    },

    #[error("network failure ({code})")]
    Network { code: String, message: String },

    #[error("vault failure ({code}): {message}")]
    Vault { code: String, message: String },

    #[error("local I/O failure ({code})")]
    Io { code: String, message: String },
}

impl StorageError {
    /// A non-secret, machine-readable error code suitable for persistence in
    /// `ProviderConfig::last_error_code` or a scan run.
    pub fn code(&self) -> &str {
        match self {
            Self::InvalidConfig { code, .. }
            | Self::AuthRequired { code, .. }
            | Self::UnsupportedCapability { code, .. }
            | Self::NotFound { code, .. }
            | Self::PermissionDenied { code, .. }
            | Self::Protocol { code, .. }
            | Self::Http { code, .. }
            | Self::Network { code, .. }
            | Self::Vault { code, .. }
            | Self::Io { code, .. } => code,
            Self::RangeNotSatisfiable { .. } => "range_not_satisfiable",
            Self::LinkExpired => "link_expired",
        }
    }

    pub fn auth_required(&self) -> bool {
        matches!(self, Self::AuthRequired { .. })
    }

    pub fn unsupported(&self) -> bool {
        matches!(self, Self::UnsupportedCapability { .. })
    }

    pub fn invalid_config(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::InvalidConfig {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn auth(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::AuthRequired {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn unsupported_capability(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::UnsupportedCapability {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn protocol(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Protocol {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn network(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Network {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn vault(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Vault {
            code: code.into(),
            message: message.into(),
        }
    }
}

/// Optional health detail that may accompany a typed storage error without
/// changing the public `Result<ConnectionReport, StorageError>` contract.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ErrorContext {
    pub driver: Option<String>,
    pub retryable: bool,
}

pub(crate) fn truncate_message(text: &str, limit: usize) -> String {
    let cleaned: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(limit)
        .collect();
    cleaned.trim().to_string()
}
