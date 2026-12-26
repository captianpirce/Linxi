//! Remote object storage trait and WebDAV adapter backed by `sonora-storage`.

use crate::error::SyncError;
use sonora_storage::{default_transport, WebDavClient, WebDavOptions, WebDavPrecondition};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct WebDavConfig {
    pub url: String,
    pub username: String,
    pub password: String,
    pub root_path: String,
}

impl WebDavConfig {
    pub fn new(url: String, username: String, password: String, root_path: String) -> Self {
        Self {
            url,
            username,
            password,
            root_path,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteObject {
    pub body: Vec<u8>,
    pub etag: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PutCondition {
    Any,
    Create,
    Replace(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PutOutcome {
    Created { etag: Option<String> },
    Updated { etag: Option<String> },
}

impl PutOutcome {
    pub fn etag(&self) -> Option<&str> {
        match self {
            Self::Created { etag } | Self::Updated { etag } => etag.as_deref(),
        }
    }
}

pub trait RemoteStore: Send + Sync {
    fn mkcol(&self, collection: &str) -> Result<(), SyncError>;
    fn get(&self, file: &str) -> Result<Option<RemoteObject>, SyncError>;
    fn put(&self, file: &str, body: &[u8], condition: PutCondition) -> Result<PutOutcome, SyncError>;
}

pub struct WebDavRemote {
    client: WebDavClient,
}

impl WebDavRemote {
    pub fn new(config: WebDavConfig) -> Result<Self, SyncError> {
        if config.url.trim().is_empty() {
            return Err(SyncError::InvalidConfig("WebDAV URL is empty".into()));
        }
        let transport = Arc::new(
            default_transport()
                .map_err(|e| SyncError::Remote(e.to_string()))?
                .clone(),
        );
        let options = WebDavOptions {
            base_url: config.url.clone(),
            root_path: config.root_path.clone(),
            username: if config.username.trim().is_empty() {
                None
            } else {
                Some(config.username.clone())
            },
        };
        let mut secrets = BTreeMap::new();
        if !config.password.is_empty() {
            secrets.insert("password".into(), config.password.clone());
        }
        let client = WebDavClient::new(transport, &options, &secrets).map_err(|e| {
            if e.auth_required() {
                SyncError::Auth(e.to_string())
            } else {
                SyncError::Remote(e.to_string())
            }
        })?;
        Ok(Self { client })
    }
}

fn content_type_for(file: &str) -> &'static str {
    if file.ends_with(".gz") {
        "application/gzip"
    } else if file.ends_with(".json") {
        "application/json"
    } else {
        "application/octet-stream"
    }
}

impl RemoteStore for WebDavRemote {
    fn mkcol(&self, collection: &str) -> Result<(), SyncError> {
        self.client.mkcol(collection).map_err(|e| {
            if e.auth_required() {
                SyncError::Auth(e.to_string())
            } else {
                SyncError::Remote(e.to_string())
            }
        })
    }

    fn get(&self, file: &str) -> Result<Option<RemoteObject>, SyncError> {
        let etag = self.client.head(file).ok().and_then(|h| h.etag);
        match self.client.get(file) {
            Ok(body) => Ok(Some(RemoteObject { body, etag })),
            Err(e) if e.code().contains("not_found") => Ok(None),
            Err(e) if e.auth_required() => Err(SyncError::Auth(e.to_string())),
            Err(e) => Err(SyncError::Remote(e.to_string())),
        }
    }

    fn put(&self, file: &str, body: &[u8], condition: PutCondition) -> Result<PutOutcome, SyncError> {
        // For unconditional overwrites (e.g. compressed library snapshots or
        // ETag-less WebDAV targets), write to a temporary sibling and
        // atomically MOVE into place; clean up and fall back to direct PUT if
        // the server does not support WebDAV MOVE.
        if matches!(condition, PutCondition::Any) {
            let tmp_file = format!("{file}.tmp");
            if self
                .client
                .put(&tmp_file, body, content_type_for(file), WebDavPrecondition::None)
                .is_ok()
            {
                if self.client.move_object(&tmp_file, file).is_ok() {
                    let etag = self.client.head(file).ok().and_then(|h| h.etag);
                    return Ok(PutOutcome::Updated { etag });
                }
                let _ = self.client.delete(&tmp_file);
            }
        }

        let precondition = match &condition {
            PutCondition::Any => WebDavPrecondition::None,
            PutCondition::Create => WebDavPrecondition::IfNoneMatchStar,
            PutCondition::Replace(etag) => WebDavPrecondition::IfMatch(etag.as_str()),
        };
        match self.client.put(file, body, content_type_for(file), precondition) {
            Ok(etag) => match condition {
                PutCondition::Create => Ok(PutOutcome::Created { etag }),
                _ => Ok(PutOutcome::Updated { etag }),
            },
            Err(e) if e.code().contains("precondition") => Err(SyncError::PreconditionFailed),
            Err(e) if e.auth_required() => Err(SyncError::Auth(e.to_string())),
            Err(e) => Err(SyncError::Remote(e.to_string())),
        }
    }
}
