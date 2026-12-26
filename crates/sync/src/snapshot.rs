//! Gzipped JSON library snapshot stored as `library_snapshot.json.gz`.

use crate::error::SyncError;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{Read, Write};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LibrarySnapshot {
    pub data: Value,
    #[serde(default)]
    pub updated_at: i64,
}

impl LibrarySnapshot {
    pub fn new(data: Value, updated_at: i64) -> Self {
        Self { data, updated_at }
    }

    pub fn to_gzip_bytes(&self) -> Result<Vec<u8>, SyncError> {
        let json = serde_json::to_vec(self).map_err(|e| SyncError::Serialization(e.to_string()))?;
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(&json)
            .map_err(|e| SyncError::Compression(e.to_string()))?;
        encoder
            .finish()
            .map_err(|e| SyncError::Compression(e.to_string()))
    }

    pub fn from_gzip_bytes(bytes: &[u8]) -> Result<Self, SyncError> {
        let mut decoder = GzDecoder::new(bytes);
        let mut json = Vec::new();
        decoder
            .read_to_end(&mut json)
            .map_err(|e| SyncError::Compression(e.to_string()))?;
        serde_json::from_slice(&json).map_err(|e| SyncError::Serialization(e.to_string()))
    }
}
