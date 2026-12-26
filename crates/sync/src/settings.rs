//! Per-field Last-Write-Wins (LWW) settings document for WebDAV sync.

use crate::error::SyncError;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingsField {
    pub value: Value,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SettingsFile {
    #[serde(default)]
    pub fields: BTreeMap<String, SettingsField>,
}

impl SettingsFile {
    pub fn from_serializable<T: Serialize>(value: &T, now_ms: i64) -> Result<Self, SyncError> {
        let json = serde_json::to_value(value).map_err(|e| SyncError::Serialization(e.to_string()))?;
        let mut fields = BTreeMap::new();
        flatten_value("", &json, now_ms, &mut fields);
        Ok(Self { fields })
    }

    pub fn field(&self, path: &str) -> Option<&SettingsField> {
        self.fields.get(path)
    }

    pub fn set_field(&mut self, path: impl Into<String>, value: Value, updated_at: i64) {
        self.fields.insert(path.into(), SettingsField { value, updated_at });
    }

    pub fn merge(&self, other: &Self) -> Self {
        let mut merged = self.fields.clone();
        for (key, remote) in &other.fields {
            match merged.get(key) {
                Some(local) if local.updated_at >= remote.updated_at => {}
                _ => {
                    merged.insert(key.clone(), remote.clone());
                }
            }
        }
        Self { fields: merged }
    }

    pub fn to_value(&self) -> Value {
        let mut root = Value::Object(Map::new());
        for (path, field) in &self.fields {
            insert_path(&mut root, path, field.value.clone());
        }
        root
    }
}

fn flatten_value(prefix: &str, value: &Value, stamp: i64, out: &mut BTreeMap<String, SettingsField>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                let path = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten_value(&path, v, stamp, out);
            }
        }
        _ => {
            if !prefix.is_empty() {
                out.insert(
                    prefix.to_string(),
                    SettingsField {
                        value: value.clone(),
                        updated_at: stamp,
                    },
                );
            }
        }
    }
}

fn insert_path(root: &mut Value, path: &str, leaf: Value) {
    let parts: Vec<&str> = path.split('.').collect();
    let mut cursor = root;
    for (idx, part) in parts.iter().enumerate() {
        let is_last = idx + 1 == parts.len();
        if is_last {
            if let Value::Object(map) = cursor {
                map.insert((*part).to_string(), leaf);
            }
            return;
        }
        if !cursor.is_object() {
            *cursor = Value::Object(Map::new());
        }
        if let Value::Object(map) = cursor {
            cursor = map
                .entry((*part).to_string())
                .or_insert_with(|| Value::Object(Map::new()));
        } else {
            return;
        }
    }
}
