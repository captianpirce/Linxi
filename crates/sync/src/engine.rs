//! Orchestrates conditional WebDAV fetch, merge, and upload for Sonora sync.

use crate::error::SyncError;
use crate::settings::SettingsFile;
use crate::snapshot::LibrarySnapshot;
use crate::user_state::UserState;
use crate::webdav::{PutCondition, RemoteStore, WebDavConfig};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct SyncConfig {
    pub enabled: bool,
    pub webdav: WebDavConfig,
    pub sync_settings: bool,
    pub sync_user_state: bool,
    pub sync_library_snapshot: bool,
    pub sync_credentials: bool,
}

#[derive(Debug, Clone)]
pub struct SyncPayload {
    pub settings: SettingsFile,
    pub user_state: UserState,
    pub library_snapshot: Option<LibrarySnapshot>,
    pub credentials_envelope: Option<String>,
}

impl SyncPayload {
    pub fn new(
        settings: SettingsFile,
        user_state: UserState,
        library_snapshot: Option<LibrarySnapshot>,
        credentials_envelope: Option<String>,
    ) -> Self {
        Self {
            settings,
            user_state,
            library_snapshot,
            credentials_envelope,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SyncSummary {
    pub merged: SyncPayload,
    pub uploaded: Vec<String>,
    pub unchanged: Vec<String>,
    pub etags: BTreeMap<String, String>,
}

#[allow(clippy::too_many_arguments)]
fn upload_if_changed(
    remote: &dyn RemoteStore,
    name: &str,
    local_bytes: &[u8],
    existing_body: Option<&[u8]>,
    existing_etag: Option<&str>,
    uploaded: &mut Vec<String>,
    unchanged: &mut Vec<String>,
    etags: &mut BTreeMap<String, String>,
) -> Result<(), SyncError> {
    if existing_body == Some(local_bytes) {
        unchanged.push(name.to_string());
        if let Some(etag) = existing_etag {
            etags.insert(name.to_string(), etag.to_string());
        }
        return Ok(());
    }
    let cond = match (existing_body, existing_etag) {
        (None, _) => PutCondition::Create,
        (Some(_), Some(etag)) => PutCondition::Replace(etag.to_string()),
        (Some(_), None) => PutCondition::Any,
    };
    let outcome = remote.put(name, local_bytes, cond)?;
    uploaded.push(name.to_string());
    if let Some(etag) = outcome.etag() {
        etags.insert(name.to_string(), etag.to_string());
    }
    Ok(())
}

pub fn sync_with_remote(
    remote: &dyn RemoteStore,
    config: &SyncConfig,
    local: SyncPayload,
) -> Result<SyncSummary, SyncError> {
    if !config.enabled {
        return Err(SyncError::InvalidConfig("sync is disabled".into()));
    }
    remote.mkcol("")?;

    let mut uploaded = Vec::new();
    let mut unchanged = Vec::new();
    let mut etags = BTreeMap::new();

    // 1. Settings (per-field LWW)
    let merged_settings = if config.sync_settings {
        let remote_obj = remote.get("settings.json")?;
        let merged = match &remote_obj {
            Some(obj) => {
                let r: SettingsFile = serde_json::from_slice(&obj.body)
                    .map_err(|e| SyncError::Serialization(e.to_string()))?;
                local.settings.merge(&r)
            }
            None => local.settings.clone(),
        };
        let bytes =
            serde_json::to_vec(&merged).map_err(|e| SyncError::Serialization(e.to_string()))?;
        upload_if_changed(
            remote,
            "settings.json",
            &bytes,
            remote_obj.as_ref().map(|o| o.body.as_slice()),
            remote_obj.as_ref().and_then(|o| o.etag.as_deref()),
            &mut uploaded,
            &mut unchanged,
            &mut etags,
        )?;
        merged
    } else {
        local.settings
    };

    // 2. User state (favorites union, recents/counts max, playlist revisions + tombstones, LWW preferred sources)
    let merged_user_state = if config.sync_user_state {
        let remote_obj = remote.get("user_state.json")?;
        let merged = match &remote_obj {
            Some(obj) => {
                let r: UserState = serde_json::from_slice(&obj.body)
                    .map_err(|e| SyncError::Serialization(e.to_string()))?;
                local.user_state.merge(&r)
            }
            None => local.user_state.clone(),
        };
        let bytes =
            serde_json::to_vec(&merged).map_err(|e| SyncError::Serialization(e.to_string()))?;
        upload_if_changed(
            remote,
            "user_state.json",
            &bytes,
            remote_obj.as_ref().map(|o| o.body.as_slice()),
            remote_obj.as_ref().and_then(|o| o.etag.as_deref()),
            &mut uploaded,
            &mut unchanged,
            &mut etags,
        )?;
        merged
    } else {
        local.user_state
    };

    // 3. Library snapshot (gzip JSON, newest timestamp wins)
    let merged_snapshot = if config.sync_library_snapshot {
        let remote_obj = remote.get("library_snapshot.json.gz")?;
        let remote_snap = match &remote_obj {
            Some(obj) => Some(LibrarySnapshot::from_gzip_bytes(&obj.body)?),
            None => None,
        };
        let remote_won = match (&local.library_snapshot, &remote_snap) {
            (Some(l), Some(r)) => r.updated_at > l.updated_at,
            (None, Some(_)) => true,
            _ => false,
        };
        let chosen = if remote_won {
            remote_snap
        } else {
            local.library_snapshot
        };
        if let Some(snap) = &chosen {
            if remote_won {
                unchanged.push("library_snapshot.json.gz".to_string());
                if let Some(etag) = remote_obj.as_ref().and_then(|o| o.etag.as_deref()) {
                    etags.insert("library_snapshot.json.gz".to_string(), etag.to_string());
                }
            } else {
                let bytes = snap.to_gzip_bytes()?;
                upload_if_changed(
                    remote,
                    "library_snapshot.json.gz",
                    &bytes,
                    remote_obj.as_ref().map(|o| o.body.as_slice()),
                    remote_obj.as_ref().and_then(|o| o.etag.as_deref()),
                    &mut uploaded,
                    &mut unchanged,
                    &mut etags,
                )?;
            }
        }
        chosen
    } else {
        None
    };

    // 4. Encrypted credential vault envelope (never plaintext)
    let merged_credentials = if config.sync_credentials {
        let remote_obj = remote.get("credentials.enc.json")?;
        let chosen = local.credentials_envelope.clone().or_else(|| {
            remote_obj
                .as_ref()
                .and_then(|o| String::from_utf8(o.body.clone()).ok())
        });
        if let Some(env) = &chosen {
            upload_if_changed(
                remote,
                "credentials.enc.json",
                env.as_bytes(),
                remote_obj.as_ref().map(|o| o.body.as_slice()),
                remote_obj.as_ref().and_then(|o| o.etag.as_deref()),
                &mut uploaded,
                &mut unchanged,
                &mut etags,
            )?;
        }
        chosen
    } else {
        None
    };

    Ok(SyncSummary {
        merged: SyncPayload::new(
            merged_settings,
            merged_user_state,
            merged_snapshot,
            merged_credentials,
        ),
        uploaded,
        unchanged,
        etags,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::webdav::{PutOutcome, RemoteObject};
    use std::sync::Mutex;

    #[derive(Default)]
    struct MockRemote {
        files: Mutex<BTreeMap<String, RemoteObject>>,
        puts: Mutex<Vec<(String, PutCondition)>>,
    }

    impl RemoteStore for MockRemote {
        fn mkcol(&self, _collection: &str) -> Result<(), SyncError> {
            Ok(())
        }
        fn get(&self, file: &str) -> Result<Option<RemoteObject>, SyncError> {
            Ok(self.files.lock().unwrap().get(file).cloned())
        }
        fn put(
            &self,
            file: &str,
            body: &[u8],
            condition: PutCondition,
        ) -> Result<PutOutcome, SyncError> {
            let mut files = self.files.lock().unwrap();
            let exists = files.contains_key(file);
            if matches!(condition, PutCondition::Create) && exists {
                return Err(SyncError::PreconditionFailed);
            }
            self.puts
                .lock()
                .unwrap()
                .push((file.to_string(), condition));
            files.insert(
                file.to_string(),
                RemoteObject {
                    body: body.to_vec(),
                    etag: None,
                },
            );
            Ok(if exists {
                PutOutcome::Updated { etag: None }
            } else {
                PutOutcome::Created { etag: None }
            })
        }
    }

    fn base_config() -> SyncConfig {
        SyncConfig {
            enabled: true,
            webdav: WebDavConfig::new(
                "https://dav.invalid".into(),
                "user".into(),
                "pass".into(),
                "linxi".into(),
            ),
            sync_settings: false,
            sync_user_state: false,
            sync_library_snapshot: false,
            sync_credentials: false,
        }
    }

    #[test]
    fn sync_overwrites_existing_remote_file_without_etag_using_put_any() {
        let remote = MockRemote::default();
        let mut old_settings = SettingsFile::default();
        old_settings.set_field("appearance.theme", serde_json::json!("light"), 10);
        remote.files.lock().unwrap().insert(
            "settings.json".into(),
            RemoteObject {
                body: serde_json::to_vec(&old_settings).unwrap(),
                etag: None,
            },
        );
        let mut local_settings = SettingsFile::default();
        local_settings.set_field("appearance.theme", serde_json::json!("dark"), 20);
        let mut cfg = base_config();
        cfg.sync_settings = true;
        let summary = sync_with_remote(
            &remote,
            &cfg,
            SyncPayload::new(local_settings, UserState::default(), None, None),
        )
        .unwrap();
        assert_eq!(summary.uploaded, vec!["settings.json"]);
        assert_eq!(
            *remote.puts.lock().unwrap(),
            vec![("settings.json".into(), PutCondition::Any)]
        );
    }

    #[test]
    fn sync_does_not_reupload_remote_winning_library_snapshot() {
        let remote = MockRemote::default();
        let newer = LibrarySnapshot::new(serde_json::json!({"tracks": ["r"]}), 200);
        remote.files.lock().unwrap().insert(
            "library_snapshot.json.gz".into(),
            RemoteObject {
                body: newer.to_gzip_bytes().unwrap(),
                etag: Some("\"snap-2\"".into()),
            },
        );
        let older = LibrarySnapshot::new(serde_json::json!({"tracks": ["l"]}), 100);
        let mut cfg = base_config();
        cfg.sync_library_snapshot = true;
        let summary = sync_with_remote(
            &remote,
            &cfg,
            SyncPayload::new(SettingsFile::default(), UserState::default(), Some(older), None),
        )
        .unwrap();
        assert!(summary.uploaded.is_empty());
        assert_eq!(summary.unchanged, vec!["library_snapshot.json.gz"]);
        assert_eq!(
            summary.etags.get("library_snapshot.json.gz").map(String::as_str),
            Some("\"snap-2\"")
        );
        assert_eq!(summary.merged.library_snapshot.unwrap().updated_at, 200);
        assert!(remote.puts.lock().unwrap().is_empty());
    }
}
