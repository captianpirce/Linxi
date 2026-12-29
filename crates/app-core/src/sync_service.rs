use crate::{AppCore, AppError, AppResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sonora_core::{now_ms, AppSettings, SyncSettings};
use sonora_sync::{
    sync_with_remote, LibrarySnapshot, PlaylistTombstone, PreferredSource, RemoteStore,
    SettingsFile, SyncConfig, SyncPayload, SyncSummary, UserState, WebDavConfig, WebDavRemote,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone, Default)]
pub struct SyncRuntime {
    pub running: bool,
    pub progress: f64,
    pub message: String,
    pub last_result: Option<String>,
    pub cancel: Arc<AtomicBool>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SyncStateView {
    pub settings: SyncSettings,
    pub has_passphrase: bool,
    pub has_webdav_password: bool,
    pub running: bool,
    pub progress: f64,
    pub message: String,
    pub last_result: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionTestResult {
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemotePreviewItem {
    pub kind: String,
    pub label: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemotePreview {
    pub preview_id: Option<String>,
    pub downloads: u32,
    pub uploads: u32,
    pub conflicts: u32,
    pub items: Vec<RemotePreviewItem>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SyncProgress {
    pub state: String,
    pub phase: String,
    pub message: String,
    pub percent: f64,
    pub done: bool,
    pub error: Option<String>,
}

fn e2a(e: impl std::fmt::Display) -> AppError {
    AppError::new("sync", e.to_string())
}

fn webdav_secret_key() -> &'static str {
    "sync_webdav"
}

impl AppCore {
    pub(crate) fn load_tombstones(&self) -> BTreeMap<String, PlaylistTombstone> {
        std::fs::read_to_string(&self.tombstones_path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub(crate) fn save_tombstones(&self, tombstones: &BTreeMap<String, PlaylistTombstone>) {
        if let Some(parent) = self.tombstones_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(tombstones) {
            let tmp = self.tombstones_path.with_extension("json.tmp");
            if std::fs::write(&tmp, bytes).is_ok() {
                let _ = std::fs::rename(&tmp, &self.tombstones_path);
            }
        }
    }

    pub(crate) fn load_preferred_meta(&self) -> BTreeMap<String, PreferredSource> {
        std::fs::read_to_string(&self.preferred_meta_path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub(crate) fn save_preferred_meta(&self, prefs: &BTreeMap<String, PreferredSource>) {
        if let Some(parent) = self.preferred_meta_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(prefs) {
            let tmp = self.preferred_meta_path.with_extension("json.tmp");
            if std::fs::write(&tmp, bytes).is_ok() {
                let _ = std::fs::rename(&tmp, &self.preferred_meta_path);
            }
        }
    }

    fn sync_password(&self) -> AppResult<String> {
        let vault = self.vault.lock().map_err(|_| AppError::internal("vault lock poisoned"))?;
        let map = vault
            .get::<BTreeMap<String, String>>(webdav_secret_key(), "webdav_sync")
            .map_err(e2a)?
            .unwrap_or_default();
        Ok(map.get("password").cloned().unwrap_or_default())
    }

    pub fn sync_set_webdav_password(&self, password: &str) -> AppResult<()> {
        let mut map = BTreeMap::new();
        map.insert("password".to_string(), password.to_string());
        self.vault.lock().map_err(|_| AppError::internal("vault lock poisoned"))?
            .put(webdav_secret_key(), "webdav_sync", &map).map_err(e2a)?;
        Ok(())
    }

    pub fn sync_get_state(&self) -> SyncStateView {
        let runtime = self.sync_runtime.lock().map(|r| r.clone()).unwrap_or_default();
        let has_passphrase = self.sync_passphrase.lock().map(|p| p.is_some()).unwrap_or(false);
        let has_webdav_password = self.sync_password().map(|p| !p.is_empty()).unwrap_or(false);
        SyncStateView {
            settings: self.settings.get().sync,
            has_passphrase,
            has_webdav_password,
            running: runtime.running,
            progress: runtime.progress,
            message: runtime.message,
            last_result: runtime.last_result,
        }
    }

    pub fn sync_update_config(&self, config: SyncSettings) -> AppResult<SyncStateView> {
        if !config.url.is_empty() {
            let trimmed = config.url.trim();
            if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
                return Err(AppError::invalid("WebDAV 地址需以 http:// 或 https:// 开头"));
            }
        }
        self.settings.update(serde_json::json!({ "sync": config })).map_err(|e| AppError::new("settings", e.to_string()))?;
        Ok(self.sync_get_state())
    }

    pub fn sync_set_passphrase(&self, passphrase: &str) -> AppResult<()> {
        if passphrase.len() < 8 {
            return Err(AppError::invalid("同步口令至少 8 个字符"));
        }
        // Derive/wrap locally once to validate the passphrase and vault serialisation.
        self.vault.lock().map_err(|_| AppError::internal("vault lock poisoned"))?
            .export_encrypted(passphrase).map_err(e2a)?;
        *self.sync_passphrase.lock().map_err(|_| AppError::internal("passphrase lock poisoned"))? =
            Some(zeroize::Zeroizing::new(passphrase.to_owned()));
        Ok(())
    }

    fn sync_config(&self, cfg: &SyncSettings, password: String) -> SyncConfig {
        SyncConfig {
            enabled: cfg.enabled,
            webdav: WebDavConfig::new(cfg.url.clone(), cfg.username.clone(), password, cfg.root_path.clone()),
            sync_settings: cfg.sync_settings,
            sync_user_state: cfg.sync_user_state,
            sync_library_snapshot: cfg.sync_library_snapshot,
            sync_credentials: cfg.sync_credentials,
        }
    }

    pub fn sync_test_connection(&self, config: &SyncSettings, password: Option<String>) -> AppResult<ConnectionTestResult> {
        let pw = password.unwrap_or(self.sync_password()?);
        let url = config.url.trim();
        if url.is_empty() {
            return Err(AppError::invalid("请填写 WebDAV 地址"));
        }
        let options = sonora_storage::WebDavOptions {
            base_url: url.to_string(),
            root_path: config.root_path.clone(),
            username: if config.username.is_empty() { None } else { Some(config.username.clone()) },
        };
        let mut secrets = BTreeMap::new();
        secrets.insert("password".to_string(), pw);
        let transport = std::sync::Arc::new(sonora_storage::default_transport().map_err(e2a)?.clone());
        let client = sonora_storage::WebDavClient::new(transport, &options, &secrets)
            .map_err(e2a)?;
        match client.list("") {
            Ok(entries) => Ok(ConnectionTestResult { ok: true, message: format!("WebDAV 连接成功，根目录有 {} 个条目", entries.len()) }),
            Err(e) if e.code().contains("not_found") => Ok(ConnectionTestResult { ok: true, message: "WebDAV 已连接；同步目录将在首次同步时创建".into() }),
            Err(e) => Ok(ConnectionTestResult { ok: false, message: e.to_string() }),
        }
    }

    fn build_user_state(&self) -> AppResult<UserState> {
        let lib = &self.library;
        let raw = lib.export_snapshot_json().map_err(e2a)?;
        let value: Value = serde_json::from_str(&raw).map_err(e2a)?;
        let mut state = UserState::default();
        let mut updated = 0i64;
        if let Some(tracks) = value.get("tracks").and_then(Value::as_array) {
            for t in tracks {
                let id = t.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                if id.is_empty() {
                    continue;
                }
                let stamp = t.get("updated_at").and_then(Value::as_i64).unwrap_or(0);
                updated = updated.max(stamp);
                if t.get("favorite").and_then(Value::as_bool).unwrap_or(false) {
                    state.favorites.insert(id.clone());
                }
                if let Some(at) = t.get("last_played_at").and_then(Value::as_i64) {
                    state.recents.insert(id.clone(), at);
                }
                if let Some(count) = t.get("play_count").and_then(Value::as_u64) {
                    if count > 0 { state.play_counts.insert(id.clone(), count); }
                }
            }
        }
        if let Some(playlists) = value.get("playlists").and_then(Value::as_array) {
            for p in playlists {
                let id = p.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                if id.is_empty() { continue; }
                let name = p.get("name").and_then(Value::as_str).unwrap_or("歌单").to_string();
                let description = p.get("description").and_then(Value::as_str).map(str::to_string);
                let revision = p.get("revision").and_then(Value::as_i64).unwrap_or(1).max(1) as u64;
                let created_at = p.get("created_at").and_then(Value::as_i64).unwrap_or(0);
                let updated_at = p.get("updated_at").and_then(Value::as_i64).unwrap_or(0);
                let mut track_ids: Vec<(i64, String)> = p.get("entries").and_then(Value::as_array).map(|entries| {
                    entries.iter().filter_map(|en| {
                        Some((en.get("position").and_then(Value::as_i64).unwrap_or(0), en.get("track_id").and_then(Value::as_str)?.to_string()))
                    }).collect()
                }).unwrap_or_default();
                track_ids.sort_by_key(|v| v.0);
                state.playlists.insert(id.clone(), sonora_sync::Playlist {
                    id, name, description, track_ids: track_ids.into_iter().map(|v| v.1).collect(),
                    revision, created_at, updated_at,
                });
                updated = updated.max(updated_at);
            }
        }
        for (id, revision) in self.load_tombstones() {
            // A strictly newer live revision resurrects a playlist; a stale
            // local tombstone must not hide it on the next merge.
            let resurrected = state.playlists.get(&id).map(|p| p.revision > revision.revision).unwrap_or(false);
            if !resurrected {
                updated = updated.max(revision.deleted_at);
                state.playlist_tombstones.insert(id, revision);
            }
        }
        // Explicit source overrides only. Their LWW timestamp is stored in a
        // small sidecar because the library schema intentionally has no clock
        // for this preference. Older libraries without sidecar metadata use
        // the track's updated_at as a conservative fallback.
        let stored = self.load_preferred_meta();
        for (id, pref) in &stored {
            state.preferred_sources.insert(id.clone(), pref.clone());
        }
        let track_ids: Vec<String> = value.get("tracks").and_then(Value::as_array).map(|tracks| {
            tracks.iter().filter_map(|t| t.get("id").and_then(Value::as_str).map(str::to_string)).collect()
        }).unwrap_or_default();
        for id in track_ids {
            if stored.contains_key(&id) { continue; }
            if let Ok(Some(source)) = lib.preferred_source_override(&id) {
                let stamp = value.get("tracks").and_then(Value::as_array).and_then(|tracks| {
                    tracks.iter().find(|t| t.get("id").and_then(Value::as_str) == Some(id.as_str()))
                        .and_then(|t| t.get("updated_at")).and_then(Value::as_i64)
                }).unwrap_or_else(now_ms);
                state.preferred_sources.insert(id, PreferredSource { source_id: Some(source), updated_at: stamp.max(1) });
                updated = updated.max(stamp);
            }
        }
        state.updated_at = updated;
        Ok(state)
    }

    fn apply_merged_state(&self, settings_file: &SettingsFile, merged: &UserState, apply_settings: bool) -> AppResult<()> {
        if apply_settings {
            let value = settings_file.to_value();
            if let Ok(mut next) = serde_json::from_value::<AppSettings>(value) {
                let local = self.settings.get();
                if next.scraper.acoustid_client_key.is_empty() && !local.scraper.acoustid_client_key.is_empty() {
                    next.scraper.acoustid_client_key = local.scraper.acoustid_client_key;
                }
                next.playback.output_device = local.playback.output_device;
                next.cache.cache_dir = local.cache.cache_dir;
                if let Some(ref font_path) = next.appearance.lyrics_font_path {
                    if !std::path::Path::new(font_path).is_file() {
                        next.appearance.lyrics_font_path = local.appearance.lyrics_font_path;
                    }
                }
                if self.settings.set(next.clone()).is_ok() {
                    self.on_settings_changed(&next);
                }
            }
        }
        // Favorites and plays are restored when they map to a local logical track.
        { let lib = &self.library;
            for id in &merged.favorites {
                if lib.get_track(id).ok().flatten().is_some() {
                    let _ = lib.set_favorite(id, true);
                }
            }
            // Play counts are max-merged counters, not event deltas. Write the
            // merged snapshot values directly so repeated syncs never inflate
            // play_count (historical bug in a naive record_play_at loop).
            for id in merged.recents.keys().chain(merged.play_counts.keys()) {
                if lib.get_track(id).ok().flatten().is_some() {
                    let last_played_at = merged.recents.get(id).copied();
                    let play_count = merged.play_counts.get(id).map(|v| (*v).min(i64::MAX as u64) as i64);
                    let _ = lib.set_play_stats(id, last_played_at, play_count);
                }
            }
            // LWW explicit source choice. A source ID from another device may
            // not exist locally yet; keep its winning timestamp in the sidecar
            // so a later sync can apply it once that physical source appears.
            for (track_id, pref) in &merged.preferred_sources {
                if lib.get_track(track_id).ok().flatten().is_none() { continue; }
                if let Some(source) = &pref.source_id {
                    if lib.get_track(track_id).ok().flatten().map(|d| d.sources.iter().any(|s| &s.id == source)).unwrap_or(false) {
                        let _ = lib.set_preferred_source(track_id, Some(source));
                    }
                } else {
                    let _ = lib.set_preferred_source(track_id, None);
                }
            }
        }
        self.save_preferred_meta(&merged.preferred_sources);
        // Playlist sync uses stable IDs, whole-record revision winners and
        // durable tombstones. Materialise the effective merged view back into
        // SQLite without bumping the winning revision.
        let tombstones = &merged.playlist_tombstones;
        let mut effective_live = Vec::new();
        for playlist in merged.playlists.values() {
            let hidden = tombstones.get(&playlist.id).map(|t| playlist.revision <= t.revision).unwrap_or(false);
            if !hidden {
                effective_live.push(sonora_library::SyncedPlaylist {
                    id: playlist.id.clone(),
                    name: playlist.name.clone(),
                    description: playlist.description.clone(),
                    track_ids: playlist.track_ids.clone(),
                    revision: playlist.revision,
                    created_at: playlist.created_at,
                    updated_at: playlist.updated_at,
                });
            }
        }
        let live_ids: BTreeSet<&str> = effective_live.iter().map(|p| p.id.as_str()).collect();
        let deleted: Vec<String> = tombstones.keys().filter(|id| !live_ids.contains(id.as_str())).cloned().collect();
        { let lib = &self.library;
            let _ = lib.apply_synced_playlists(&effective_live, &deleted);
        }
        let effective_tombstones: BTreeMap<String, PlaylistTombstone> = tombstones.iter()
            .filter(|(id, _)| !live_ids.contains(id.as_str()))
            .map(|(id, t)| (id.clone(), t.clone())).collect();
        self.save_tombstones(&effective_tombstones);
        Ok(())
    }

    /// Blocking sync entry. The Tauri layer runs it on a worker thread.
    pub fn sync_run(&self) -> AppResult<SyncProgress> {
        self.sync_run_impl(None)
    }

    /// Shared orchestration used by the real WebDAV path and deterministic
    /// injected-store tests.
    fn sync_run_impl(&self, remote_override: Option<&dyn RemoteStore>) -> AppResult<SyncProgress> {
        let settings = self.settings.get();
        let sync = settings.sync.clone();
        if !sync.enabled {
            return Err(AppError::new("sync_disabled", "请先开启 WebDAV 同步"));
        }
        if sync.url.trim().is_empty() {
            return Err(AppError::invalid("请填写 WebDAV 同步地址"));
        }
        let password = self.sync_password()?;
        let config = self.sync_config(&sync, password);
        {
            let mut rt = self.sync_runtime.lock().map_err(|_| AppError::internal("sync lock poisoned"))?;
            if rt.running { return Err(AppError::new("sync_busy", "同步正在进行中")); }
            rt.running = true;
            rt.progress = 0.05;
            rt.message = "正在读取远端并合并".into();
            rt.cancel.store(false, Ordering::SeqCst);
        }
        let outcome = (|| -> AppResult<SyncSummary> {
            let mut sync_safe_settings = settings.clone();
            sync_safe_settings.scraper.acoustid_client_key.clear();
            sync_safe_settings.cache.cache_dir = None;
            let settings_file = SettingsFile::from_serializable(&sync_safe_settings, now_ms()).map_err(e2a)?;
            let user_state = self.build_user_state()?;
            let snapshot = if sync.sync_library_snapshot {
                let raw = self.library.export_snapshot_json().map_err(e2a)?;
                let data: Value = serde_json::from_str(&raw).map_err(e2a)?;
                Some(LibrarySnapshot::new(data, now_ms()))
            } else { None };
            let envelope = if sync.sync_credentials {
                let pass = self.sync_passphrase.lock().map_err(|_| AppError::internal("passphrase lock poisoned"))?.clone();
                match pass {
                    Some(p) => {
                        let bytes = self.vault.lock().map_err(|_| AppError::internal("vault lock poisoned"))?
                            .export_encrypted(&p).map_err(e2a)?;
                        Some(String::from_utf8(bytes).map_err(e2a)?)
                    }
                    None => return Err(AppError::new("passphrase_required", "同步凭据前请设置同步口令")),
                }
            } else { None };
            {
                if let Ok(mut rt) = self.sync_runtime.lock() { rt.progress = 0.25; rt.message = "正在上传变更".into(); }
            }
            let payload = SyncPayload::new(settings_file, user_state, snapshot, envelope);
            match remote_override {
                Some(remote) => sync_with_remote(remote, &config, payload),
                None => {
                    let remote = WebDavRemote::new(config.webdav.clone()).map_err(e2a)?;
                    sync_with_remote(&remote, &config, payload)
                }
            }.map_err(e2a)
        })();
        let mut rt = self.sync_runtime.lock().map_err(|_| AppError::internal("sync lock poisoned"))?;
        rt.running = false;
        match outcome {
            Ok(summary) if !rt.cancel.load(Ordering::SeqCst) => {
                self.apply_merged_state(&summary.merged.settings, &summary.merged.user_state, sync.sync_settings)?;
                if let Some(snap) = &summary.merged.library_snapshot {
                    let json = serde_json::to_string(&snap.data).map_err(e2a)?;
                    self.library
                        .import_snapshot_json(&json, true).map_err(e2a)?;
                }
                if let Some(envelope) = &summary.merged.credentials_envelope {
                    if sync.sync_credentials {
                        if let Some(pass) = self.sync_passphrase.lock().map_err(|_| AppError::internal("passphrase lock poisoned"))?.as_ref() {
                            self.vault.lock().map_err(|_| AppError::internal("vault lock poisoned"))?
                                .import_with_passphrase(envelope.as_bytes(), pass).map_err(e2a)?;
                        }
                    }
                }
                rt.progress = 1.0;
                rt.message = format!("同步完成：上传 {} 项，未变更 {} 项", summary.uploaded.len(), summary.unchanged.len());
                rt.last_result = Some(rt.message.clone());
                let etag = summary.etags.values().next().cloned();
                drop(rt);
                let mut updated = self.settings.get();
                updated.sync.last_sync_at = Some(now_ms());
                updated.sync.remote_etag = etag;
                updated.sync.last_error = None;
                let _ = self.settings.set(updated);
                Ok(SyncProgress { state: "done".into(), phase: "complete".into(), message: "同步完成".into(), percent: 100.0, done: true, error: None })
            }
            Ok(_) => {
                rt.message = "同步已取消".into();
                Ok(SyncProgress { state: "cancelled".into(), phase: "cancelled".into(), message: rt.message.clone(), percent: rt.progress, done: true, error: None })
            }
            Err(err) => {
                rt.message = err.message.clone();
                rt.last_result = Some(err.message.clone());
                drop(rt);
                let _ = self.settings.update(serde_json::json!({"sync":{"last_error":err.message}}));
                Err(err)
            }
        }
    }

    pub fn sync_cancel(&self) {
        if let Ok(rt) = self.sync_runtime.lock() {
            rt.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// Non-destructive preview: probes which enabled backup objects already exist remotely.
    pub fn sync_preview_remote(&self) -> AppResult<RemotePreview> {
        let settings = self.settings.get().sync;
        if !settings.enabled { return Err(AppError::new("sync_disabled", "请先开启 WebDAV 同步")); }
        let password = self.sync_password()?;
        let options = sonora_storage::WebDavOptions { base_url: settings.url.clone(), root_path: settings.root_path.clone(), username: if settings.username.is_empty() { None } else { Some(settings.username.clone()) } };
        let mut secrets = BTreeMap::new(); secrets.insert("password".into(), password);
        let transport = std::sync::Arc::new(sonora_storage::default_transport().map_err(e2a)?.clone());
        let client = sonora_storage::WebDavClient::new(transport, &options, &secrets).map_err(e2a)?;
        let entries = client.list("").unwrap_or_default();
        let names: BTreeSet<String> = entries.into_iter().map(|e| e.name).collect();
        let mut items = Vec::new();
        for (enabled, file, label) in [
            (settings.sync_settings, "settings.json", "偏好设置"),
            (settings.sync_user_state, "user_state.json", "歌单与收藏"),
            (settings.sync_library_snapshot, "library_snapshot.json.gz", "曲库快照"),
            (settings.sync_credentials, "credentials.enc.json", "加密凭据"),
        ] {
            if enabled {
                let remote = names.contains(file);
                items.push(RemotePreviewItem { kind: if remote { "conflict".into() } else { "upload".into() }, label: label.into(), detail: Some(if remote { "远端已有此项目，将按修订号/时间戳合并" } else { "将在首次同步时创建" }.into()) });
            }
        }
        let uploads = items.iter().filter(|i| i.kind == "upload").count() as u32;
        let conflicts = items.iter().filter(|i| i.kind == "conflict").count() as u32;
        Ok(RemotePreview { preview_id: None, downloads: 0, uploads, conflicts, items, message: Some("预览不会修改任何一端数据".into()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sonora_core::{new_id, now_ms, TrackQuery};
    use sonora_sync::{PutCondition, PutOutcome, RemoteObject, SyncError};
    use std::sync::atomic::AtomicU64;
    use std::sync::Mutex;

    #[derive(Default)]
    struct MemoryRemote {
        files: Mutex<BTreeMap<String, (Vec<u8>, String)>>,
        rev: AtomicU64,
    }

    impl MemoryRemote {
        fn seed(&self, key: &str, bytes: Vec<u8>) {
            let etag = format!("\"seed-{}\"", self.rev.fetch_add(1, Ordering::SeqCst) + 1);
            self.files.lock().unwrap().insert(key.into(), (bytes, etag));
        }
        fn body(&self, key: &str) -> Option<Vec<u8>> {
            self.files.lock().unwrap().get(key).map(|(b, _)| b.clone())
        }
    }

    impl RemoteStore for MemoryRemote {
        fn mkcol(&self, _collection: &str) -> Result<(), SyncError> { Ok(()) }
        fn get(&self, file: &str) -> Result<Option<RemoteObject>, SyncError> {
            Ok(self.files.lock().unwrap().get(file).map(|(body, etag)| RemoteObject { body: body.clone(), etag: Some(etag.clone()) }))
        }
        fn put(&self, file: &str, body: &[u8], condition: PutCondition) -> Result<PutOutcome, SyncError> {
            let mut files = self.files.lock().unwrap();
            let existing = files.get(file).cloned();
            match (&condition, &existing) {
                (PutCondition::Create, Some(_)) => return Err(SyncError::PreconditionFailed),
                (PutCondition::Replace(etag), Some((_, current))) if etag != current => return Err(SyncError::PreconditionFailed),
                (PutCondition::Replace(_), None) => return Err(SyncError::PreconditionFailed),
                _ => {}
            }
            let next = self.rev.fetch_add(1, Ordering::SeqCst) + 1;
            let etag = format!("\"rev-{next}\"");
            files.insert(file.to_string(), (body.to_vec(), etag.clone()));
            Ok(if existing.is_some() { PutOutcome::Updated { etag: Some(etag) } } else { PutOutcome::Created { etag: Some(etag) } })
        }
    }

    #[test]
    fn app_core_sync_roundtrip_uploads_settings_and_applies_remote_field_winner() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp").join(format!("sync-app-{}", new_id()));
        std::fs::create_dir_all(&base).unwrap();
        let core = AppCore::open_for_test(&base, [11u8; 32]).unwrap();
        assert!(core.sync_run_impl(None).is_err(), "disabled sync should be reported before network access");
        let updated = core.settings_update(serde_json::json!({"appearance":{"theme":"dark","accent_color":"#112233"}})).unwrap();
        assert_eq!(updated.appearance.theme, "dark");
        let mut cfg = core.settings_get().unwrap().sync;
        cfg.enabled = true;
        cfg.url = "https://example.invalid/dav".into();
        cfg.username = "alice".into();
        cfg.root_path = "sonora-test".into();
        cfg.sync_settings = true;
        cfg.sync_user_state = true;
        cfg.sync_library_snapshot = false;
        cfg.sync_credentials = false;
        core.sync_update_config(cfg).unwrap();
        core.sync_set_webdav_password("s3cret").unwrap();
        let local_list = core.playlists_create("Roadtrip", Some("本地歌单")).unwrap();
        let remote = MemoryRemote::default();
        let first = core.sync_run_impl(Some(&remote)).expect("first settings sync");
        assert!(first.done && first.error.is_none());
        let remote_settings = remote.body("settings.json").expect("settings.json uploaded");
        let parsed: SettingsFile = serde_json::from_slice(&remote_settings).unwrap();
        assert_eq!(parsed.field("appearance.theme").unwrap().value, serde_json::json!("dark"));
        assert_eq!(parsed.field("appearance.accent_color").unwrap().value, serde_json::json!("#112233"));
        assert!(remote.body("user_state.json").is_some(), "user state enabled should upload");
        assert!(remote.body("library_snapshot.json.gz").is_none(), "disabled snapshot should stay absent");
        let remote_user: UserState = serde_json::from_slice(&remote.body("user_state.json").unwrap()).unwrap();
        assert_eq!(remote_user.playlists.get(&local_list.id).unwrap().name, "Roadtrip");

        // A second device wins the theme field with a newer timestamp. Sync
        // must merge into the local JSON store and update AppCore settings. It
        // also edits the shared playlist and creates a new stable-ID playlist.
        let mut newer = parsed.clone();
        newer.set_field("appearance.theme", serde_json::json!("light"), now_ms() + 600_000);
        remote.seed("settings.json", serde_json::to_vec(&newer).unwrap());
        let mut remote_user_next = remote_user.clone();
        let stamp = now_ms() + 600_000;
        if let Some(p) = remote_user_next.playlists.get_mut(&local_list.id) {
            p.name = "Roadtrip Synced".into();
            p.description = Some("来自另一台设备".into());
            p.revision = 7;
            p.updated_at = stamp;
        }
        remote_user_next.playlists.insert("remote-favorites".into(), sonora_sync::Playlist {
            id: "remote-favorites".into(),
            name: "远端收藏歌单".into(),
            description: None,
            // This logical track is not present locally; the playlist must
            // still materialise and skip the unknown member safely.
            track_ids: vec!["missing-on-this-device".into()],
            revision: 3,
            created_at: stamp - 1000,
            updated_at: stamp,
        });
        remote_user_next.updated_at = stamp;
        remote.seed("user_state.json", serde_json::to_vec(&remote_user_next).unwrap());
        let second = core.sync_run_impl(Some(&remote)).expect("second settings sync");
        assert!(second.done);
        assert_eq!(core.settings_get().unwrap().appearance.theme, "light", "remote newer field should win");
        assert_eq!(core.settings_get().unwrap().appearance.accent_color, "#112233", "unrelated local field should survive");
        assert_eq!(core.library_query_tracks(TrackQuery::default()).unwrap().tracks.len(), 0);
        let synced = core.playlists_list().unwrap();
        let renamed = synced.iter().find(|p| p.id == local_list.id).expect("stable local playlist id kept");
        assert_eq!(renamed.name, "Roadtrip Synced");
        assert_eq!(renamed.revision, 7, "winning revision preserved without a local bump");
        let applied_remote = synced.iter().find(|p| p.id == "remote-favorites").expect("remote playlist materialised with its stable id");
        assert_eq!(applied_remote.name, "远端收藏歌单");
        assert_eq!(applied_remote.revision, 3);
        assert_eq!(applied_remote.track_count, 0, "unknown track skipped safely");

        // Local deletion must produce a durable tombstone and win the next
        // merge, removing the remote playlist for other devices as well.
        core.playlists_delete("remote-favorites").unwrap();
        let third = core.sync_run_impl(Some(&remote)).expect("third sync propagates deletion");
        assert!(third.done);
        assert!(core.playlists_list().unwrap().iter().all(|p| p.id != "remote-favorites"));
        let uploaded: UserState = serde_json::from_slice(&remote.body("user_state.json").unwrap()).unwrap();
        let tomb = uploaded.playlist_tombstones.get("remote-favorites").expect("durable tombstone uploaded");
        assert!(tomb.revision >= 3);
        drop(core);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn merged_play_counts_are_materialised_as_maxima_without_incrementing() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp").join(format!("sync-stats-{}", new_id()));
        std::fs::create_dir_all(&base).unwrap();
        let core = AppCore::open_for_test(&base, [12u8; 32]).unwrap();
        let provider = core.providers_create(sonora_core::ProviderUpsert {
            id: None,
            category: sonora_core::ProviderCategory::Local,
            subtype: sonora_core::ProviderSubtype::Local,
            display_name: "Stats fixture".into(),
            config: BTreeMap::from([("path".into(), Value::String(base.to_string_lossy().into_owned()))]),
            enabled: true,
            priority: 1,
            secrets: None,
        }).unwrap();
        let track_id;
        {
            let lib = &core.library;
            let request = sonora_core::ScanRequest { provider_id: provider.id.clone(), mode: sonora_core::ScanMode::Incremental, folder: None, reread_tags: false };
            let run = lib.begin_scan(&request).unwrap();
            lib.stage_parsed_entries(&run.id, &[sonora_core::ParsedScanEntry {
                remote_key: "counted.flac".into(), remote_path: "counted.flac".into(),
                file_size: 4096, mtime_ms: Some(1000), etag: None,
                metadata: sonora_core::MediaMetadata {
                    title: "Counted".into(), artists: vec!["Sonora".into()],
                    duration_ms: 120_000, ..Default::default()
                },
                sidecar_lrc: None,
            }]).unwrap();
            lib.commit_scan(&run.id).unwrap();
            track_id = lib.list_tracks(&TrackQuery::default()).unwrap()[0].id.clone();
        }
        let mut merged = UserState::default();
        merged.favorites.insert(track_id.clone());
        merged.recents.insert(track_id.clone(), 1_000_000);
        merged.play_counts.insert(track_id.clone(), 5);
        let source_id = core.library_get_track(&track_id).unwrap().sources[0].id.clone();
        merged.preferred_sources.insert(track_id.clone(), PreferredSource {
            source_id: Some(source_id.clone()), updated_at: 150,
        });
        core.apply_merged_state(&SettingsFile::default(), &merged, false).unwrap();
        let first = core.library_get_track(&track_id).unwrap().track;
        assert!(first.favorite);
        assert_eq!(first.last_played_at, Some(1_000_000));
        assert_eq!(first.play_count, 5);
        assert_eq!(core.library.preferred_source_override(&track_id).unwrap(), Some(source_id.clone()));
        let uploaded_state = core.build_user_state().unwrap();
        assert_eq!(uploaded_state.preferred_sources.get(&track_id).unwrap().updated_at, 150);
        assert_eq!(uploaded_state.preferred_sources.get(&track_id).unwrap().source_id.as_deref(), Some(source_id.as_str()));
        // Reconciling the same/another merged snapshot must not double count.
        merged.recents.insert(track_id.clone(), 2_000_000);
        merged.play_counts.insert(track_id.clone(), 7);
        merged.preferred_sources.insert(track_id.clone(), PreferredSource { source_id: None, updated_at: 250 });
        core.apply_merged_state(&SettingsFile::default(), &merged, false).unwrap();
        let second = core.library_get_track(&track_id).unwrap().track;
        assert_eq!(second.last_played_at, Some(2_000_000));
        assert_eq!(second.play_count, 7, "count must equal merged maximum, not previous + delta");
        assert_eq!(core.library.preferred_source_override(&track_id).unwrap(), None);
        let cleared = core.build_user_state().unwrap();
        assert_eq!(cleared.preferred_sources.get(&track_id).unwrap().source_id, None);
        assert_eq!(cleared.preferred_sources.get(&track_id).unwrap().updated_at, 250);
        core.apply_merged_state(&SettingsFile::default(), &merged, false).unwrap();
        assert_eq!(core.library_get_track(&track_id).unwrap().track.play_count, 7);
        drop(core);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn sync_settings_redacts_scraper_api_key_and_preserves_local() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("sync-redact-{}", new_id()));
        std::fs::create_dir_all(&base).unwrap();
        let core = AppCore::open_for_test(&base, [5u8; 32]).unwrap();
        let mut cfg = core.settings_get().unwrap().scraper;
        cfg.acoustid_client_key = "secret-acoustid-key-123".into();
        core.scraper_config_update(cfg).unwrap();

        let mut sync_cfg = core.settings_get().unwrap().sync;
        sync_cfg.enabled = true;
        sync_cfg.url = "https://dav.example.com/dav".into();
        sync_cfg.sync_settings = true;
        sync_cfg.sync_user_state = false;
        sync_cfg.sync_library_snapshot = false;
        sync_cfg.sync_credentials = false;
        core.sync_update_config(sync_cfg).unwrap();

        let remote = MemoryRemote::default();
        core.sync_run_impl(Some(&remote)).unwrap();

        let (uploaded, _etag) = remote.files.lock().unwrap().get("settings.json").cloned().unwrap();
        let text = String::from_utf8(uploaded).unwrap();
        assert!(!text.contains("secret-acoustid-key-123"), "acoustid_client_key must be redacted from synced settings.json");

        // Applying remote settings with empty key must preserve local key.
        assert_eq!(core.settings_get().unwrap().scraper.acoustid_client_key, "secret-acoustid-key-123");
        drop(core);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn sync_apply_settings_preserves_local_device_and_missing_font_path() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("sync-local-fields-{}", new_id()));
        std::fs::create_dir_all(&base).unwrap();
        let core = AppCore::open_for_test(&base, [8u8; 32]).unwrap();
        core.settings_update(serde_json::json!({
            "playback": { "output_device": "Local Studio DAC" },
            "appearance": { "lyrics_font_path": "C:/local/fonts/keep.ttf" }
        })).unwrap();

        let mut remote_settings = core.settings_get().unwrap();
        remote_settings.playback.output_device = Some("Other Machine Speakers".into());
        remote_settings.appearance.lyrics_font_path = Some("Z:/nonexistent/remote-font-12345.ttf".into());
        remote_settings.playback.lan_first = false;
        let sf = SettingsFile::from_serializable(&remote_settings, now_ms()).unwrap();
        core.apply_merged_state(&sf, &UserState::default(), true).unwrap();

        let merged = core.settings_get().unwrap();
        assert_eq!(merged.playback.output_device.as_deref(), Some("Local Studio DAC"));
        assert_eq!(merged.appearance.lyrics_font_path.as_deref(), Some("C:/local/fonts/keep.ttf"));
        assert!(!merged.playback.lan_first, "non-local-only synced settings should still apply");
        drop(core);
        let _ = std::fs::remove_dir_all(base);
    }
}
