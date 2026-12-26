use crate::{AppCore, AppError, AppResult};
use serde::{Deserialize, Serialize};
use sonora_core::{
    AlbumSummary, AppBootstrap, ArtistSummary, BrowseQuery, ChannelStatus, DriverDescriptor,
    FolderEntry, GenreSummary, LibraryCounts, LyricsDocument, OnlineState, Playlist, ProviderCategory,
    ProviderConfig, ProviderSubtype, ProviderUpsert, SecretInput, Track, TrackDetail, TrackQuery,
    CLOUD_CHANNELS,
};
use sonora_storage::descriptors;
use std::collections::BTreeMap;

#[derive(Debug, Serialize, Deserialize)]
pub struct LibraryListResult {
    pub tracks: Vec<Track>,
    pub total: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PlaylistDetail {
    pub playlist: Playlist,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SearchResults {
    pub query: String,
    pub tracks: Vec<Track>,
    pub albums: Vec<AlbumSummary>,
    pub artists: Vec<ArtistSummary>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ArtistDetail {
    pub artist: Option<ArtistSummary>,
    pub albums: Vec<AlbumSummary>,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AlbumDetail {
    pub album: Option<AlbumSummary>,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GenreDetail {
    pub tracks: Vec<Track>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TracksResult {
    pub tracks: Vec<Track>,
}

fn map_lib(e: impl std::fmt::Display, code: &str) -> AppError {
    AppError::new(code, e.to_string())
}

fn check_provider_type(category: ProviderCategory, subtype: ProviderSubtype) -> AppResult<()> {
    if category != subtype.category() {
        return Err(AppError::invalid(format!(
            "{} 通道不属于 {} 分类",
            subtype.label(),
            category.label()
        )));
    }
    Ok(())
}

/// Full descriptor list, or the single descriptor matching a requested subtype.
pub fn descriptor_list(subtype: Option<ProviderSubtype>) -> Vec<DriverDescriptor> {
    match subtype {
        Some(s) => vec![descriptors::descriptor(s)],
        None => descriptors::descriptors(),
    }
}

fn connection_config_changed(
    old: &BTreeMap<String, serde_json::Value>,
    new: &BTreeMap<String, serde_json::Value>,
) -> bool {
    const NON_CONNECTION_KEYS: &[&str] = &[
        "root_id",
        "root_path",
        "app_name",
        "page_size",
        "limit_rate",
        "order_by",
        "order_direction",
    ];
    let mut keys: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    for k in old.keys().chain(new.keys()) {
        if !NON_CONNECTION_KEYS.contains(&k.as_str()) {
            keys.insert(k.as_str());
        }
    }
    keys.into_iter().any(|k| old.get(k) != new.get(k))
}

impl AppCore {
    pub fn bootstrap(&self) -> AppResult<AppBootstrap> {
        let lib = &self.library;
        let providers = lib.list_providers().map_err(|e| map_lib(e, "providers"))?;
        let counts = lib.library_counts().map_err(|e| map_lib(e, "library"))?;
        let channels = CLOUD_CHANNELS
            .iter()
            .map(|&channel| {
                let subtype = channel.subtype();
                let matching: Vec<&ProviderConfig> = providers.iter().filter(|p| p.subtype == subtype).collect();
                ChannelStatus {
                    channel,
                    label: channel.label().to_string(),
                    online: matching.iter().any(|p| p.enabled && p.online_state == OnlineState::Online),
                    configured: matching.iter().any(|p| p.has_credentials || p.subtype == ProviderSubtype::WebdavCloud),
                    instance_count: matching.len(),
                }
            })
            .collect();
        let onboarding_note = if providers.is_empty() {
            "添加本地文件夹或连接你的存储源。聆汐默认优先读取已有内嵌标签、封面与同目录歌词。".into()
        } else {
            String::new()
        };
        Ok(AppBootstrap {
            settings: self.settings.get(),
            providers,
            cloud_channels: channels,
            library_counts: LibraryCounts { tracks: counts.tracks, albums: counts.albums, artists: counts.artists, playlists: counts.playlists },
            core_label: sonora_core::AUDIO_CORE_LABEL.into(),
            onboarding_note,
            audio_output: self.output_summary(),
        })
    }

    pub fn settings_get(&self) -> AppResult<sonora_core::AppSettings> {
        Ok(self.settings.get())
    }

    pub fn settings_update(&self, patch: serde_json::Value) -> AppResult<sonora_core::AppSettings> {
        let next = self.settings.update(patch).map_err(|e| map_lib(e, "settings"))?;
        self.on_settings_changed(&next);
        Ok(next)
    }

    pub fn providers_list(&self) -> AppResult<Vec<ProviderConfig>> {
        self.library
            .list_providers().map_err(|e| map_lib(e, "providers"))
    }

    pub fn providers_describe(&self, subtype: Option<ProviderSubtype>) -> Vec<DriverDescriptor> {
        descriptor_list(subtype)
    }

    pub(crate) fn secrets(&self, provider_id: &str) -> AppResult<BTreeMap<String, String>> {
        let vault = self.vault.lock().map_err(|_| AppError::internal("vault lock poisoned"))?;
        Ok(vault
            .get::<BTreeMap<String, String>>(provider_id, "provider_secrets")
            .map_err(|e| AppError::new("vault", e.to_string()))?
            .unwrap_or_default())
    }

    /// Merge updated credential keys into the encrypted vault without wiping
    /// unrelated keys or resetting `OnlineState`.
    pub fn providers_merge_secret(&self, provider_id: &str, updates: BTreeMap<String, String>) -> AppResult<()> {
        if updates.is_empty() {
            return Ok(());
        }
        let vault = self.vault.lock().map_err(|_| AppError::internal("vault lock poisoned"))?;
        let mut merged = vault
            .get::<BTreeMap<String, String>>(provider_id, "provider_secrets")
            .map_err(|e| AppError::new("vault", e.to_string()))?
            .unwrap_or_default();
        for (k, v) in updates {
            if !v.trim().is_empty() {
                merged.insert(k, v);
            }
        }
        vault
            .put(provider_id, "provider_secrets", &merged)
            .map_err(|e| AppError::new("vault", e.to_string()))?;
        Ok(())
    }

    /// Build a driver callback that persists rotated tokens/cookies silently.
    pub(crate) fn secret_callback(&self, provider_id: &str) -> sonora_storage::SecretUpdateCallback {
        let vault = self.vault.clone();
        let pid = provider_id.to_string();
        std::sync::Arc::new(move |updates: BTreeMap<String, String>| {
            if updates.is_empty() {
                return;
            }
            if let Ok(guard) = vault.lock() {
                let mut merged = guard
                    .get::<BTreeMap<String, String>>(&pid, "provider_secrets")
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                for (k, v) in updates {
                    if !v.trim().is_empty() {
                        merged.insert(k, v);
                    }
                }
                let _ = guard.put(&pid, "provider_secrets", &merged);
            }
        })
    }

    pub fn providers_create(&self, mut input: ProviderUpsert) -> AppResult<ProviderConfig> {
        check_provider_type(input.category, input.subtype)?;
        if input.display_name.trim().is_empty() {
            input.display_name = input.subtype.label().into();
        }
        let id = input.id.clone().unwrap_or_else(sonora_core::new_id);
        input.id = Some(id.clone());
        let values = input.secrets.as_ref().map(|s| s.values.clone()).unwrap_or_default();
        if !values.is_empty() {
            self.vault.lock().map_err(|_| AppError::internal("vault lock poisoned"))?
                .put(&id, "provider_secrets", &values)
                .map_err(|e| AppError::new("vault", e.to_string()))?;
        }
        input.secrets = if values.is_empty() {
            None
        } else {
            Some(SecretInput { credential_ref: Some(id.clone()), values: BTreeMap::new() })
        };
        let result = self.library
            .create_provider(&input).map_err(|e| map_lib(e, "providers"));
        if result.is_err() && !values.is_empty() {
            let _ = self.vault.lock().map(|v| v.delete(&id, "provider_secrets"));
        }
        result
    }

    pub fn providers_update(&self, id: &str, mut input: ProviderUpsert) -> AppResult<ProviderConfig> {
        check_provider_type(input.category, input.subtype)?;
        let existing = self.get_provider(id)?;
        input.id = Some(id.to_owned());
        let values = input.secrets.as_ref().map(|s| s.values.clone()).unwrap_or_default();
        if !values.is_empty() {
            let vault = self.vault.lock().map_err(|_| AppError::internal("vault lock poisoned"))?;
            let mut merged = vault
                .get::<BTreeMap<String, String>>(id, "provider_secrets")
                .map_err(|e| AppError::new("vault", e.to_string()))?
                .unwrap_or_default();
            for (k, v) in &values {
                if !v.trim().is_empty() {
                    merged.insert(k.clone(), v.clone());
                }
            }
            vault
                .put(id, "provider_secrets", &merged)
                .map_err(|e| AppError::new("vault", e.to_string()))?;
        }
        let has_ref = !values.is_empty() || existing.has_credentials;
        input.secrets = if has_ref {
            Some(SecretInput { credential_ref: Some(id.to_owned()), values: BTreeMap::new() })
        } else {
            None
        };
        let updated = self.library.update_provider(id, &input).map_err(|e| map_lib(e, "providers"))?;
        let needs_recheck = !values.is_empty()
            || existing.category != input.category
            || existing.subtype != input.subtype
            || connection_config_changed(&existing.config, &input.config);
        if needs_recheck {
            // Connection details or credentials changed; make the next probe explicit.
            let _ = self.library.update_provider_health(id, OnlineState::Unknown, None);
        }
        Ok(self.get_provider(id).unwrap_or(updated))
    }

    pub fn providers_mark_online(&self, provider_id: &str) -> AppResult<ProviderConfig> {
        self.library
            .update_provider_health(provider_id, OnlineState::Online, None)
            .map_err(|e| map_lib(e, "providers"))
    }

    pub fn providers_remove(&self, id: &str) -> AppResult<()> {
        self.get_provider(id)?;
        self.library
            .delete_provider(id).map_err(|e| map_lib(e, "providers"))?;
        let _ = self.vault.lock().map(|v| v.delete(id, "provider_secrets"));
        Ok(())
    }

    pub fn providers_set_enabled(&self, id: &str, enabled: bool) -> AppResult<ProviderConfig> {
        let p = self.library.set_provider_enabled(id, enabled).map_err(|e| map_lib(e, "providers"))?;
        if !enabled {
            let _ = self.library.update_provider_health(id, OnlineState::Disabled, None);
        }
        Ok(self.get_provider(id).unwrap_or(p))
    }

    pub fn providers_save_secret(&self, provider_id: &str, values: BTreeMap<String, String>) -> AppResult<()> {
        let existing = self.get_provider(provider_id)?;
        self.providers_merge_secret(provider_id, values)?;
        let input = ProviderUpsert {
            id: Some(provider_id.into()),
            category: existing.category,
            subtype: existing.subtype,
            display_name: existing.display_name,
            config: existing.config,
            enabled: existing.enabled,
            priority: existing.priority,
            secrets: Some(SecretInput { credential_ref: Some(provider_id.into()), values: BTreeMap::new() }),
        };
        let _ = self.library.update_provider(provider_id, &input);
        let _ = self.library.update_provider_health(provider_id, OnlineState::Unknown, None);
        Ok(())
    }

    pub fn providers_logout(&self, provider_id: &str) -> AppResult<()> {
        self.get_provider(provider_id)?;
        let _ = self.vault.lock().map(|v| v.delete(provider_id, "provider_secrets"));
        // Update with a fresh upsert that carries no credential_ref. library clears binding.
        let existing = self.get_provider(provider_id)?;
        let input = ProviderUpsert {
            id: Some(provider_id.into()),
            category: existing.category,
            subtype: existing.subtype,
            display_name: existing.display_name,
            config: existing.config,
            enabled: existing.enabled,
            priority: existing.priority,
            secrets: Some(SecretInput { credential_ref: None, values: BTreeMap::new() }),
        };
        let _ = self.library.update_provider(provider_id, &input);
        let _ = self.library.update_provider_health(provider_id, OnlineState::AuthRequired, None);
        Ok(())
    }

    pub fn providers_check(&self, id: &str) -> AppResult<ProviderConfig> {
        let provider = self.get_provider(id)?;
        if !provider.enabled {
            let lib = &self.library;
            return lib.update_provider_health(id, OnlineState::Disabled, None).map_err(|e| map_lib(e, "providers"));
        }
        let secrets = self.secrets(id)?;
        let callback = self.secret_callback(id);
        match sonora_storage::test_connection_with_callback(&provider, &secrets, Some(callback)) {
            Ok(report) => {
                self.library
                    .update_provider_health(id, if report.online { OnlineState::Online } else { OnlineState::Offline }, None)
                    .map_err(|e| map_lib(e, "providers"))
            }
            Err(e) => {
                let state = if e.auth_required() { OnlineState::AuthRequired } else { OnlineState::Offline };
                let code = e.code().to_string();
                self.library
                    .update_provider_health(id, state, Some(&code)).map_err(|e| map_lib(e, "providers"))
            }
        }
    }

    pub fn providers_check_all(&self) -> AppResult<Vec<ProviderConfig>> {
        let ids: Vec<String> = self.providers_list()?.into_iter().map(|p| p.id).collect();
        std::thread::scope(|scope| {
            for chunk in ids.chunks(6) {
                let handles: Vec<_> = chunk
                    .iter()
                    .map(|id| scope.spawn(move || { let _ = self.providers_check(id); }))
                    .collect();
                for h in handles {
                    let _ = h.join();
                }
            }
        });
        self.providers_list()
    }

    pub fn library_query_tracks(&self, query: TrackQuery) -> AppResult<LibraryListResult> {
        let lib = &self.library;
        let tracks = lib.list_tracks(&query).map_err(|e| map_lib(e, "library"))?;
        let total = lib.count_tracks(&query, None).map_err(|e| map_lib(e, "library"))?;
        Ok(LibraryListResult { tracks, total })
    }

    pub fn library_get_track(&self, id: &str) -> AppResult<TrackDetail> {
        self.library
            .get_track(id).map_err(|e| map_lib(e, "library"))?
            .ok_or_else(|| AppError::not_found("曲目不存在或已从曲库移除"))
    }

    pub fn library_list_artists(&self, query: BrowseQuery) -> AppResult<Vec<ArtistSummary>> {
        self.library
            .list_artists(&query).map_err(|e| map_lib(e, "library"))
    }

    pub fn library_get_artist(&self, name: &str) -> AppResult<ArtistDetail> {
        let lib = &self.library;
        let artists = lib.list_artists(&BrowseQuery { search: Some(name.into()), limit: 0, offset: 0 }).map_err(|e| map_lib(e, "library"))?;
        let artist = artists.into_iter().find(|a| a.name == name);
        let artist_id = artist.as_ref().map(|a| a.id.as_str());
        let tracks = lib.tracks_by_artist(name).map_err(|e| map_lib(e, "library"))?;
        let albums = lib.list_albums(&BrowseQuery { search: None, limit: 0, offset: 0 }).map_err(|e| map_lib(e, "library"))?
            .into_iter()
            .filter(|al| tracks.iter().any(|t| t.album.as_deref() == Some(al.album.as_str()) && t.album_artist.as_deref() == al.album_artist.as_deref()))
            .collect();
        let _ = artist_id;
        Ok(ArtistDetail { artist, albums, tracks })
    }

    pub fn library_list_albums(&self, query: BrowseQuery) -> AppResult<Vec<AlbumSummary>> {
        self.library
            .list_albums(&query).map_err(|e| map_lib(e, "library"))
    }

    pub fn library_get_album(&self, key: &str) -> AppResult<AlbumDetail> {
        let lib = &self.library;
        let albums = lib.list_albums(&BrowseQuery { search: None, limit: 0, offset: 0 }).map_err(|e| map_lib(e, "library"))?;
        let album = albums.iter().find(|a| a.key == key).cloned().or_else(|| {
            // Accept the legacy "<album artist>\u{1f}<album>" representation as well.
            let (aa, name) = key.split_once('\u{1f}').unwrap_or(("", key));
            albums.into_iter().find(|a| a.album == name && (aa.is_empty() || a.album_artist.as_deref() == Some(aa)))
        });
        let tracks = album.as_ref().map(|a| {
            lib.tracks_by_album(&a.album).unwrap_or_default().into_iter().filter(|t| t.album_artist == a.album_artist).collect()
        }).unwrap_or_default();
        Ok(AlbumDetail { album, tracks })
    }

    pub fn library_list_genres(&self, query: BrowseQuery) -> AppResult<Vec<GenreSummary>> {
        self.library
            .list_genres(&query).map_err(|e| map_lib(e, "library"))
    }

    pub fn library_get_genre(&self, genre: &str) -> AppResult<GenreDetail> {
        let tracks = self.library.tracks_by_genre(genre).map_err(|e| map_lib(e, "library"))?;
        Ok(GenreDetail { tracks })
    }

    pub fn library_list_folders(&self, _query: BrowseQuery) -> AppResult<Vec<FolderEntry>> {
        self.library
            .list_folders(None, None).map_err(|e| map_lib(e, "library"))
    }

    pub fn library_list_folder_tracks(&self, path: &str) -> AppResult<TracksResult> {
        let tracks = self.library.tracks_in_folder(path).map_err(|e| map_lib(e, "library"))?;
        Ok(TracksResult { tracks })
    }

    pub fn library_list_recent(&self, query: BrowseQuery) -> AppResult<Vec<Track>> {
        let limit = if query.limit == 0 { 100 } else { query.limit.min(2000) };
        let mut tracks = self.library.recent_tracks(limit.saturating_add(query.offset)).map_err(|e| map_lib(e, "library"))?;
        if query.offset > 0 {
            tracks = tracks.into_iter().skip(query.offset as usize).collect();
        }
        Ok(tracks)
    }

    pub fn library_list_favorites(&self, query: BrowseQuery) -> AppResult<Vec<Track>> {
        let limit = if query.limit == 0 { 100 } else { query.limit.min(2000) };
        self.library
            .favorite_tracks(limit, query.offset).map_err(|e| map_lib(e, "library"))
    }

    pub fn library_set_favorite(&self, track_id: &str, favorite: bool) -> AppResult<()> {
        self.library
            .set_favorite(track_id, favorite).map_err(|e| map_lib(e, "library"))
    }

    pub fn library_get_lyrics(&self, track_id: &str) -> AppResult<Option<LyricsDocument>> {
        self.library
            .get_lyrics(track_id).map_err(|e| map_lib(e, "library"))
    }

    pub fn library_get_artwork_raw(&self, track_id: &str) -> AppResult<Option<(String, Vec<u8>)>> {
        let lib = &self.library;
        let Some(art) = lib.track_artwork(track_id).map_err(|e| map_lib(e, "library"))? else { return Ok(None); };
        Ok(Some((art.cover_key, art.bytes)))
    }

    pub fn library_get_artwork(&self, track_id: &str) -> AppResult<Option<String>> {
        use base64::Engine;
        let lib = &self.library;
        let Some(art) = lib.track_artwork(track_id).map_err(|e| map_lib(e, "library"))? else { return Ok(None); };
        let _ = art.cover_key;
        let bytes = art.bytes;
        let mime = if art.mime.is_empty() {
            if bytes.starts_with(&[0x89, b'P', b'N', b'G']) { "image/png" }
            else if bytes.starts_with(&[0xff, 0xd8]) { "image/jpeg" }
            else if bytes.starts_with(b"RIFF") { "image/webp" } else { "image/jpeg" }
        } else { art.mime.as_str() };
        Ok(Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(&bytes))))
    }

    pub fn playlists_list(&self) -> AppResult<Vec<Playlist>> {
        self.library
            .list_playlists().map_err(|e| map_lib(e, "playlists"))
    }

    pub fn playlists_get(&self, id: &str) -> AppResult<PlaylistDetail> {
        let lib = &self.library;
        let playlist = lib.get_playlist(id).map_err(|e| map_lib(e, "playlists"))?.ok_or_else(|| AppError::not_found("歌单不存在"))?;
        let tracks = lib.playlist_tracks(id).map_err(|e| map_lib(e, "playlists"))?;
        Ok(PlaylistDetail { playlist, tracks })
    }

    pub fn playlists_create(&self, name: &str, description: Option<&str>) -> AppResult<Playlist> {
        if name.trim().is_empty() {
            return Err(AppError::invalid("歌单名称不能为空"));
        }
        self.library
            .create_playlist(name.trim(), description).map_err(|e| map_lib(e, "playlists"))
    }

    pub fn playlists_rename(&self, id: &str, name: &str) -> AppResult<Playlist> {
        if name.trim().is_empty() {
            return Err(AppError::invalid("歌单名称不能为空"));
        }
        let existing = self
            .library
            .get_playlist(id)
            .map_err(|e| map_lib(e, "playlists"))?
            .ok_or_else(|| AppError::not_found("歌单不存在"))?;
        self.library
            .update_playlist(id, name.trim(), existing.description.as_deref())
            .map_err(|e| map_lib(e, "playlists"))
    }

    pub fn playlists_delete(&self, id: &str) -> AppResult<()> {
        let current = {
            let lib = &self.library;
            let playlist = lib.get_playlist(id).map_err(|e| map_lib(e, "playlists"))?
                .ok_or_else(|| AppError::not_found("歌单不存在"))?;
            lib.delete_playlist(id).map_err(|e| map_lib(e, "playlists"))?;
            playlist
        };
        // A deletion is a durable sync fact. The millisecond timestamp exceeds
        // ordinary local revision counters, so this delete wins over the
        // snapshot that was visible when the user removed it.
        let revision = (current.revision.max(0) as u64).max(sonora_core::now_ms() as u64);
        let mut tombstones = self.load_tombstones();
        tombstones.insert(id.to_string(), sonora_sync::PlaylistTombstone {
            revision,
            deleted_at: sonora_core::now_ms(),
        });
        self.save_tombstones(&tombstones);
        Ok(())
    }

    pub fn playlists_add_tracks(&self, id: &str, track_ids: &[String]) -> AppResult<()> {
        let lib = &self.library;
        for tid in track_ids {
            let _ = lib.add_playlist_track(id, tid);
        }
        Ok(())
    }

    pub fn playlists_remove_tracks(&self, id: &str, track_ids: &[String]) -> AppResult<()> {
        let lib = &self.library;
        for tid in track_ids {
            lib.remove_playlist_track(id, tid).map_err(|e| map_lib(e, "playlists"))?;
        }
        Ok(())
    }

    pub fn playlists_move_track(&self, id: &str, from: usize, to: usize) -> AppResult<()> {
        self.library
            .move_playlist_track(id, from, to).map_err(|e| map_lib(e, "playlists"))?;
        Ok(())
    }

    pub fn get_provider(&self, id: &str) -> AppResult<ProviderConfig> {
        self.library
            .get_provider(id).map_err(|e| map_lib(e, "providers"))
    }

    /// List subdirectories for a saved provider without exposing raw credentials outside app-core.
    /// When `from_root` is true, ignores any previously chosen subfolder (`root_path` / `root_id`)
    /// so the user can freely pick or change the music directory after connecting.
    pub fn list_provider_dirs(&self, provider_id: &str, remote_key: &str, from_root: bool) -> AppResult<Vec<sonora_storage::RemoteEntry>> {
        let mut provider = self.get_provider(provider_id)?;
        if from_root {
            match provider.subtype {
                ProviderSubtype::WebdavNas | ProviderSubtype::WebdavCloud => {
                    provider.config.insert("root_path".into(), serde_json::Value::String("/".into()));
                }
                ProviderSubtype::Pan115 | ProviderSubtype::Quark | ProviderSubtype::Pan123 => {
                    provider.config.insert("root_id".into(), serde_json::Value::String("0".into()));
                }
                ProviderSubtype::GoogleDrive => {
                    provider.config.insert("root_id".into(), serde_json::Value::String("root".into()));
                }
                _ => {}
            }
        }
        let secrets = self.secrets(provider_id)?;
        let callback = self.secret_callback(provider_id);
        let entries = sonora_storage::list_entries_with_callback(&provider, &secrets, remote_key, Some(callback))
            .map_err(|e| AppError::new(e.code(), e.to_string()))?;
        if provider.enabled && provider.online_state != OnlineState::Online {
            let _ = self
                .library
                .update_provider_health(provider_id, OnlineState::Online, None);
        }
        Ok(entries.into_iter().filter(|e| e.is_dir).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers_update_merges_partial_secrets_without_wiping_existing_keys() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("secret-merge-{}", sonora_core::new_id()));
        std::fs::create_dir_all(&base).unwrap();
        let core = AppCore::open_for_test(&base, [7u8; 32]).unwrap();
        let initial = BTreeMap::from([
            ("client_secret".to_string(), "cs-1".to_string()),
            ("refresh_token".to_string(), "rt-1".to_string()),
            ("access_token".to_string(), "at-old".to_string()),
        ]);
        let created = core
            .providers_create(ProviderUpsert {
                id: None,
                category: ProviderCategory::Cloud,
                subtype: ProviderSubtype::GoogleDrive,
                display_name: "GDrive Test".into(),
                config: BTreeMap::new(),
                enabled: true,
                priority: 10,
                secrets: Some(SecretInput {
                    credential_ref: None,
                    values: initial,
                }),
            })
            .unwrap();
        let _ = core
            .providers_update(
                &created.id,
                ProviderUpsert {
                    id: Some(created.id.clone()),
                    category: ProviderCategory::Cloud,
                    subtype: ProviderSubtype::GoogleDrive,
                    display_name: "GDrive Updated".into(),
                    config: BTreeMap::new(),
                    enabled: true,
                    priority: 5,
                    secrets: Some(SecretInput {
                        credential_ref: None,
                        values: BTreeMap::from([("access_token".to_string(), "at-new".to_string())]),
                    }),
                },
            )
            .unwrap();
        let saved = core.secrets(&created.id).unwrap();
        assert_eq!(saved.get("client_secret").map(String::as_str), Some("cs-1"));
        assert_eq!(saved.get("refresh_token").map(String::as_str), Some("rt-1"));
        assert_eq!(saved.get("access_token").map(String::as_str), Some("at-new"));
        drop(core);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn playlists_rename_preserves_existing_description() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("playlist-rename-{}", sonora_core::new_id()));
        std::fs::create_dir_all(&base).unwrap();
        let core = AppCore::open_for_test(&base, [9u8; 32]).unwrap();
        let created = core
            .playlists_create("Morning Jazz", Some("Coffee and vinyl"))
            .unwrap();
        assert_eq!(created.description.as_deref(), Some("Coffee and vinyl"));

        let renamed = core.playlists_rename(&created.id, "Evening Jazz").unwrap();
        assert_eq!(renamed.name, "Evening Jazz");
        assert_eq!(renamed.description.as_deref(), Some("Coffee and vinyl"));
        drop(core);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn providers_update_preserves_online_state_when_only_folder_changes() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("provider-folder-update-{}", sonora_core::new_id()));
        std::fs::create_dir_all(&base).unwrap();
        let core = AppCore::open_for_test(&base, [5u8; 32]).unwrap();
        let mut cfg = BTreeMap::new();
        cfg.insert("auth_mode".into(), serde_json::Value::String("open_qr".into()));
        cfg.insert("client_id".into(), serde_json::Value::String("100197849".into()));
        cfg.insert("root_id".into(), serde_json::Value::String("0".into()));
        cfg.insert("root_path".into(), serde_json::Value::String("/".into()));
        let created = core
            .providers_create(ProviderUpsert {
                id: None,
                category: ProviderCategory::Cloud,
                subtype: ProviderSubtype::Pan115,
                display_name: "115 Test".into(),
                config: cfg.clone(),
                enabled: true,
                priority: 10,
                secrets: None,
            })
            .unwrap();
        let marked = core.providers_mark_online(&created.id).unwrap();
        assert_eq!(marked.online_state, OnlineState::Online);

        // Changing only root_id / root_path keeps Online state intact.
        let mut folder_cfg = cfg.clone();
        folder_cfg.insert("root_id".into(), serde_json::Value::String("123456".into()));
        folder_cfg.insert("root_path".into(), serde_json::Value::String("/Music".into()));
        let updated_folder = core
            .providers_update(
                &created.id,
                ProviderUpsert {
                    id: Some(created.id.clone()),
                    category: ProviderCategory::Cloud,
                    subtype: ProviderSubtype::Pan115,
                    display_name: "115 Test".into(),
                    config: folder_cfg.clone(),
                    enabled: true,
                    priority: 10,
                    secrets: None,
                },
            )
            .unwrap();
        assert_eq!(updated_folder.online_state, OnlineState::Online);

        // Changing connection parameter client_id resets health to Unknown.
        let mut conn_cfg = folder_cfg;
        conn_cfg.insert("client_id".into(), serde_json::Value::String("100197303".into()));
        let updated_conn = core
            .providers_update(
                &created.id,
                ProviderUpsert {
                    id: Some(created.id.clone()),
                    category: ProviderCategory::Cloud,
                    subtype: ProviderSubtype::Pan115,
                    display_name: "115 Test".into(),
                    config: conn_cfg,
                    enabled: true,
                    priority: 10,
                    secrets: None,
                },
            )
            .unwrap();
        assert_eq!(updated_conn.online_state, OnlineState::Unknown);
        drop(core);
        let _ = std::fs::remove_dir_all(base);
    }
}
