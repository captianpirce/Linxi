use serde_json::Value;
use sonora_core::{AppSettings, ScrapeMode};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

#[derive(Debug, thiserror::Error)]
pub enum SettingsStoreError {
    #[error("settings lock poisoned")]
    Poisoned,
    #[error("settings I/O: {0}")]
    Io(#[from] io::Error),
    #[error("settings JSON: {0}")]
    Serialize(#[from] serde_json::Error),
}

/// JSON-backed preferences. Secrets are deliberately absent from this structure.
pub struct SettingsStore {
    path: PathBuf,
    current: RwLock<AppSettings>,
    /// Serialises all disk writes. The RwLock protects in-memory readers while
    /// this gate guarantees one complete write-and-rename transaction at a time.
    write_gate: Mutex<()>,
    last_scrape_status: Mutex<Value>,
}

impl SettingsStore {
    pub fn open(data_dir: &Path) -> Self {
        let path = data_dir.join("settings.json");
        let existed = path.exists();
        let mut current: AppSettings = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let needs_v4_upgrade = existed && current.appearance.design_version < 4;
        if needs_v4_upgrade {
            match current.appearance.theme_skin.as_str() {
                "starline_dawn" | "tide_prism" | "forest_acoustic" | "antigravity_prism" => {
                    current.appearance.theme_skin = "antigravity_prism".into();
                    current.appearance.theme = "light".into();
                    current.appearance.accent_color = "#3d6bff".into();
                }
                "starline_sakura" | "sakura_melody" | "sakura_orbit" => {
                    current.appearance.theme_skin = "sakura_orbit".into();
                    current.appearance.theme = "dark".into();
                    current.appearance.accent_color = "#ff87c2".into();
                }
                "starline_aurora" | "deep_tide" | "abyss_biolum" => {
                    current.appearance.theme_skin = "abyss_biolum".into();
                    current.appearance.theme = "dark".into();
                    current.appearance.accent_color = "#4de2ce".into();
                }
                "amber_vinyl" | "ink_scroll" => {
                    current.appearance.theme_skin = "ink_scroll".into();
                    current.appearance.theme = "dark".into();
                    current.appearance.accent_color = "#e6b96a".into();
                }
                "mono_architect" => {
                    current.appearance.theme = "light".into();
                    current.appearance.accent_color = "#c84630".into();
                }
                _ => {
                    current.appearance.theme_skin = "starline_night".into();
                    current.appearance.theme = "dark".into();
                    current.appearance.accent_color = "#72d6ff".into();
                }
            }
            if matches!(
                current.appearance.immersive_style.as_str(),
                "aurora" | "apple" | "poster"
            ) {
                current.appearance.immersive_style = "starline".into();
            }
            current.appearance.design_version = 4;
        }
        let store = Self {
            path,
            current: RwLock::new(current.clone()),
            write_gate: Mutex::new(()),
            last_scrape_status: Mutex::new(Value::Null),
        };
        if needs_v4_upgrade {
            let _ = store.persist(&current);
        }
        store
    }

    pub fn get(&self) -> AppSettings {
        self.current.read().map(|v| v.clone()).unwrap_or_default()
    }

    pub fn update(&self, patch: Value) -> Result<AppSettings, SettingsStoreError> {
        let _gate = self.write_gate.lock().map_err(|_| SettingsStoreError::Poisoned)?;
        let mut guard = self
            .current
            .write()
            .map_err(|_| SettingsStoreError::Poisoned)?;
        let next = validated_merge(&guard, patch)?;
        self.persist(&next)?;
        *guard = next.clone();
        Ok(next)
    }

    pub fn set(&self, next: AppSettings) -> Result<AppSettings, SettingsStoreError> {
        let _gate = self.write_gate.lock().map_err(|_| SettingsStoreError::Poisoned)?;
        let mut guard = self
            .current
            .write()
            .map_err(|_| SettingsStoreError::Poisoned)?;
        self.persist(&next)?;
        *guard = next.clone();
        Ok(next)
    }

    pub fn reload_from_disk(&self) -> Result<AppSettings, SettingsStoreError> {
        let _gate = self.write_gate.lock().map_err(|_| SettingsStoreError::Poisoned)?;
        let text = fs::read_to_string(&self.path)?;
        let next: AppSettings = serde_json::from_str(&text)?;
        let mut guard = self
            .current
            .write()
            .map_err(|_| SettingsStoreError::Poisoned)?;
        *guard = next.clone();
        Ok(next)
    }

    /// Merge and validate a settings patch without touching memory or disk.
    /// Used by high-frequency sliders for live DSP/window preview.
    pub fn preview(&self, patch: Value) -> Result<AppSettings, SettingsStoreError> {
        let current = self.current.read().map_err(|_| SettingsStoreError::Poisoned)?;
        validated_merge(&current, patch)
    }

    fn persist(&self, value: &AppSettings) -> Result<(), SettingsStoreError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let bytes = serde_json::to_vec_pretty(value)?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, bytes)?;
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }
}

fn validated_merge(current: &AppSettings, patch: Value) -> Result<AppSettings, SettingsStoreError> {
    let mut merged = serde_json::to_value(current).map_err(SettingsStoreError::Serialize)?;
    merge_value(&mut merged, patch);
    let mut next: AppSettings = serde_json::from_value(merged)?;
    next.schema_version = 1;
    next.appearance.accent_color = normalize_color(&next.appearance.accent_color);
    next.appearance.custom_fps = next.appearance.custom_fps.clamp(15, 240);
    next.lyrics_window.font_px = next.lyrics_window.font_px.clamp(14.0, 48.0);
    next.lyrics_window.width = next.lyrics_window.width.clamp(320.0, 1800.0);
    next.lyrics_window.height = next.lyrics_window.height.clamp(88.0, 520.0);
    Ok(next)
}

impl crate::AppCore {
    /// Apply a slider draft to live DSP/window state only. No file write occurs;
    /// the next persisted settings_update becomes the authoritative snapshot.
    pub fn settings_preview(&self, patch: Value) -> crate::AppResult<AppSettings> {
        let next = self
            .settings
            .preview(patch)
            .map_err(|error| crate::AppError::new("settings", error.to_string()))?;
        self.on_settings_changed(&next);
        Ok(next)
    }

    pub fn scraper_status(&self) -> Value {
        self.settings.last_scrape_status.lock().map(|v| v.clone()).unwrap_or(Value::Null)
    }

    /// Explicit opt-in manual scraper entry for one logical track. It reads
    /// metadata from the local library only and writes only to local SQLite.
    pub fn scrape_track(&self, track_id: &str, manual: bool) -> crate::AppResult<sonora_metadata_scraper::ScrapeOutcome> {
        let (outcome, _applied_db, _applied_file) = self.scrape_track_inner(track_id, manual, false)?;
        Ok(outcome)
    }

    fn scrape_track_inner(
        &self,
        track_id: &str,
        manual: bool,
        write_back_file: bool,
    ) -> crate::AppResult<(sonora_metadata_scraper::ScrapeOutcome, Vec<String>, Vec<String>)> {
        let config = self.settings_get()?.scraper;
        let track = {
            let lib = &self.library;
            lib.get_track(track_id).map_err(|e| crate::AppError::internal(e.to_string()))?
                .ok_or_else(|| crate::AppError::new("not_found", format!("track {track_id}")))?
        };
        let query = sonora_metadata_scraper::ScrapeQuery {
            title: track.track.title.clone(),
            artists: track.track.artists.clone(),
            album: track.track.album.clone(),
            duration_ms: track.track.duration_ms,
            fingerprint: None,
        };
        let outcome = sonora_metadata_scraper::propose(&config, &query, manual);
        let mut applied = Vec::new();
        let mut applied_file = Vec::new();
        if let Some(meta) = &outcome.metadata {
            let overwrite = config.mode != ScrapeMode::MissingOnly;
            let t = &track.track;
            let missing = |value: &Option<String>| value.as_deref().map(str::trim).unwrap_or("").is_empty();
            let title = (config.fields.title_artist && (overwrite || t.title.trim().is_empty()))
                .then_some(meta.title.as_deref())
                .flatten()
                .filter(|s| !s.trim().is_empty());
            let artists = (config.fields.title_artist && (overwrite || t.artists.is_empty()) && !meta.artists.is_empty())
                .then_some(meta.artists.clone());
            let album = (config.fields.album_meta && (overwrite || missing(&t.album))).then_some(meta.album.as_deref()).flatten();
            let album_artist = (config.fields.album_meta && (overwrite || missing(&t.album_artist))).then_some(meta.album_artist.as_deref()).flatten();
            let genre = (config.fields.genre_year && (overwrite || missing(&t.genre))).then_some(meta.genre.as_deref()).flatten();
            let year = (config.fields.genre_year && (overwrite || t.year.is_none())).then_some(meta.year).flatten();
            let existing_lyrics = {
                let lib = &self.library;
                lib.get_lyrics(track_id).map_err(|e| crate::AppError::internal(e.to_string()))?
            };
            let lyrics = (config.fields.lyrics && meta.lyrics.is_some() && (overwrite || existing_lyrics.is_none())).then_some(meta.lyrics.as_deref()).flatten();
            // Download cover at most ONCE and reuse bytes for both SQLite and optional file write-back.
            let should_fetch_cover = config.fields.cover && meta.cover_url.is_some() && (overwrite || t.cover_key.is_none() || (write_back_file && (config.write_back_local || config.write_back_nas)));
            let cover_owned = if should_fetch_cover {
                meta.cover_url.as_deref().and_then(|url| sonora_metadata_scraper::download_cover(url, config.request_timeout_ms))
            } else {
                None
            };
            let db_cover = if overwrite || t.cover_key.is_none() {
                cover_owned.clone()
            } else {
                None
            };
            let lib = &self.library;
            applied = lib
                .update_track_metadata(
                    track_id,
                    &sonora_library::TrackTagUpdate {
                        title: title.map(str::to_string),
                        artists: artists.clone(),
                        album: album.map(str::to_string),
                        album_artist: album_artist.map(str::to_string),
                        genre: genre.map(str::to_string),
                        year,
                        lyrics: lyrics.map(str::to_string),
                        cover: db_cover,
                        overwrite_lyrics: overwrite,
                        allow_clear: false,
                        ..Default::default()
                    },
                )
                .map_err(|e| crate::AppError::internal(e.to_string()))?;
            if !applied.is_empty() {
                self.refresh_playing_track_metadata(track_id);
            }
            if write_back_file && (config.write_back_local || config.write_back_nas) {
                let wb = sonora_library::tags::TagWriteBack {
                    title: title.map(str::to_string),
                    artists,
                    album: album.map(str::to_string),
                    album_artist: album_artist.map(str::to_string),
                    genre: genre.map(str::to_string),
                    year,
                    track_no: None,
                    disc_no: None,
                    lyrics: lyrics.map(str::to_string),
                    cover: cover_owned,
                    overwrite,
                };
                let (fw, _, _) = self.write_back_track_tags(track_id, &config, &wb);
                applied_file = fw;
            }
        }
        let mut status = serde_json::to_value(&outcome).unwrap_or(Value::Null);
        if let Some(obj) = status.as_object_mut() {
            obj.insert("track_id".into(), Value::String(track_id.to_string()));
            obj.insert("applied".into(), serde_json::json!(applied));
            obj.insert("applied_file".into(), serde_json::json!(applied_file));
            obj.insert("local_only".into(), Value::Bool(applied_file.is_empty()));
        }
        if let Ok(mut last) = self.settings.last_scrape_status.lock() { *last = status; }
        Ok((outcome, applied, applied_file))
    }

    /// Apply the same explicit manual scrape to every loaded logical track
    /// tagged with this exact album name (never touching remote originals).
    pub fn scrape_album(&self, album: &str, manual: bool) -> crate::AppResult<Vec<sonora_metadata_scraper::ScrapeOutcome>> {
        let (_ids, outcomes) = self.scrape_album_with_ids(album, manual)?;
        Ok(outcomes)
    }

    pub fn scrape_album_with_ids(
        &self,
        album: &str,
        manual: bool,
    ) -> crate::AppResult<(Vec<String>, Vec<sonora_metadata_scraper::ScrapeOutcome>)> {
        let mut ids = Vec::new();
        {
            let lib = &self.library;
            let tracks = lib.query_tracks(&sonora_core::TrackQuery {
                search: Some(album.to_string()), filter: sonora_core::TrackFilter::All,
                sort: sonora_core::TrackSort::Title, descending: false, limit: 0, offset: 0,
            }).map_err(|e| crate::AppError::internal(e.to_string()))?;
            for t in tracks.into_iter().filter(|t| t.album.as_deref() == Some(album)) { ids.push(t.id); }
        }
        let mut updated_ids = Vec::new();
        let mut outcomes = Vec::with_capacity(ids.len());
        for id in ids {
            let (out, applied_db, _applied_file) = self.scrape_track_inner(&id, manual, false)?;
            if !applied_db.is_empty() {
                updated_ids.push(id);
            }
            outcomes.push(out);
        }
        Ok((updated_ids, outcomes))
    }

    pub fn scraper_config_update(&self, config: sonora_core::ScraperConfig) -> crate::AppResult<AppSettings> {
        let value = serde_json::to_value(config).map_err(|e| crate::AppError::internal(e.to_string()))?;
        self.settings_update(serde_json::json!({ "scraper": value }))
    }

    pub fn cancel_scrape_batch(&self) {
        self.scrape_batch_cancel
            .store(true, std::sync::atomic::Ordering::Release);
    }

    pub fn scrape_search_candidates(
        &self,
        track_id: &str,
        custom_title: Option<&str>,
        custom_artist: Option<&str>,
        source: Option<&str>,
    ) -> crate::AppResult<Vec<sonora_metadata_scraper::ScrapeCandidate>> {
        let config = self.settings_get()?.scraper;
        let detail = self
            .library
            .get_track(track_id)
            .map_err(|e| crate::AppError::internal(e.to_string()))?
            .ok_or_else(|| crate::AppError::not_found(format!("track {track_id}")))?;
        let title = custom_title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&detail.track.title)
            .to_string();
        let artists = match custom_artist.map(str::trim).filter(|s| !s.is_empty()) {
            Some(raw) => raw
                .split([',', '，', '/', '、'])
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
            None => detail.track.artists.clone(),
        };
        let query = sonora_metadata_scraper::ScrapeQuery {
            title,
            artists,
            album: detail.track.album.clone(),
            duration_ms: detail.track.duration_ms,
            fingerprint: None,
        };
        sonora_metadata_scraper::search_candidates(&config, &query, source)
            .map_err(|msg| crate::AppError::new("scraper_disabled", msg))
    }

    pub fn scrape_fetch_candidate_lyrics(
        &self,
        source: &str,
        song_id: &str,
    ) -> crate::AppResult<Option<String>> {
        let config = self.settings_get()?.scraper;
        Ok(sonora_metadata_scraper::fetch_candidate_lyrics(&config, source, song_id).map(|(lrc, _)| lrc))
    }

    fn write_back_track_tags(
        &self,
        track_id: &str,
        config: &sonora_core::ScraperConfig,
        update: &sonora_library::tags::TagWriteBack,
    ) -> (Vec<String>, Option<String>, Option<String>) {
        let Ok(Some(detail)) = self.library.get_track(track_id) else {
            return (Vec::new(), Some("track_not_found".into()), None);
        };
        let mut written = Vec::new();
        let mut skipped_reason: Option<String> = None;
        let mut last_error: Option<String> = None;

        for src in &detail.sources {
            let allowed = match (src.category, src.subtype) {
                (sonora_core::ProviderCategory::Local, _) => {
                    if config.write_back_local {
                        true
                    } else {
                        skipped_reason.get_or_insert_with(|| "未开启本地文件标签写回开关".into());
                        false
                    }
                }
                (
                    sonora_core::ProviderCategory::Nas,
                    sonora_core::ProviderSubtype::Smb | sonora_core::ProviderSubtype::SmbMounted,
                ) => {
                    if config.write_back_nas {
                        true
                    } else {
                        skipped_reason.get_or_insert_with(|| "未开启 NAS 文件标签写回开关".into());
                        false
                    }
                }
                _ => {
                    // WebDAV and all 7 Cloud Drives are strictly read-only.
                    skipped_reason.get_or_insert_with(|| "网盘与 WebDAV 音源强制只读，仅写入本地曲库".into());
                    false
                }
            };
            if !allowed {
                continue;
            }
            if Path::new(&src.remote_key)
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            {
                skipped_reason.get_or_insert_with(|| "路径包含非法跳转，已拒绝写回".into());
                continue;
            }
            let Ok(provider) = self.library.get_provider(&src.provider_id) else {
                continue;
            };
            let root_raw = ["root_path", "path", "mount_path", "root", "local_path"]
                .iter()
                .find_map(|k| provider.config.get(*k).and_then(Value::as_str))
                .map(str::trim)
                .unwrap_or("");
            let root_str = normalize_local_root(root_raw);
            let resolved_target = if root_str.is_empty() {
                let candidate = PathBuf::from(&src.remote_path);
                if !candidate.is_absolute() || !candidate.is_file() {
                    skipped_reason.get_or_insert_with(|| "未找到可访问的本地/挂载文件路径".into());
                    continue;
                }
                candidate
            } else {
                let root = PathBuf::from(&root_str);
                let rel = src.remote_key.trim_start_matches(['/', '\\']);
                let direct = PathBuf::from(&src.remote_path);
                let target = if direct.is_absolute() && direct.is_file() {
                    direct
                } else {
                    root.join(rel)
                };
                match (fs::canonicalize(&root), fs::canonicalize(&target)) {
                    (Ok(canon_root), Ok(canon_target)) => {
                        if !canon_target.starts_with(&canon_root) {
                            skipped_reason.get_or_insert_with(|| "路径越界，已拒绝写回".into());
                            continue;
                        }
                        canon_target
                    }
                    _ => {
                        // Windows SMB / UNC mounts sometimes fail canonicalize().
                        if !target.is_file() {
                            skipped_reason.get_or_insert_with(|| "目标音频文件当前不可访问".into());
                            continue;
                        }
                        let has_parent = target
                            .components()
                            .any(|c| matches!(c, std::path::Component::ParentDir));
                        if has_parent || !target.starts_with(&root) {
                            skipped_reason.get_or_insert_with(|| "路径越界，已拒绝写回".into());
                            continue;
                        }
                        target
                    }
                }
            };

            match sonora_library::tags::write_audio_tags(&resolved_target, update) {
                Ok(fields) => {
                    if !fields.is_empty() {
                        if let Ok(meta) = fs::metadata(&resolved_target) {
                            let file_size = meta.len().min(i64::MAX as u64) as i64;
                            let mtime_ms = meta
                                .modified()
                                .ok()
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map(|d| d.as_millis().min(i64::MAX as u128) as i64);
                            let embedded_cover = fields.iter().any(|f| f == "cover").then_some(true);
                            let embedded_lyrics = if fields.iter().any(|f| f == "lyrics") {
                                update.lyrics.as_deref()
                            } else {
                                None
                            };
                            let _ = self.library.sync_source_file_stats(
                                &src.id,
                                file_size,
                                mtime_ms,
                                embedded_cover,
                                embedded_lyrics,
                            );
                        }
                    }
                    for f in fields {
                        if !written.contains(&f) {
                            written.push(f);
                        }
                    }
                }
                Err(e) => {
                    let msg = e.to_string();
                    let is_locked = matches!(
                        &e,
                        sonora_library::LibraryError::Io(io_err)
                            if matches!(io_err.raw_os_error(), Some(32) | Some(33))
                    ) || msg.contains("os error 32")
                        || msg.contains("os error 33")
                        || msg.to_ascii_lowercase().contains("used by another process");
                    last_error = Some(if is_locked {
                        "音频文件正被播放或其它程序占用，请先暂停或切换其他曲目后再写回文件标签".into()
                    } else {
                        msg
                    });
                }
            }
        }
        let none_written = written.is_empty();
        (written, if none_written { skipped_reason } else { None }, last_error)
    }

    pub fn scrape_apply_candidate(
        &self,
        track_id: &str,
        candidate: sonora_metadata_scraper::ScrapeCandidate,
        fields: sonora_core::ScrapeFields,
        overwrite: bool,
        write_back_file: bool,
    ) -> crate::AppResult<ScrapeApplyResult> {
        let config = self.settings_get()?.scraper;
        let detail = self
            .library
            .get_track(track_id)
            .map_err(|e| crate::AppError::internal(e.to_string()))?
            .ok_or_else(|| crate::AppError::not_found(format!("track {track_id}")))?;
        let t = &detail.track;
        let missing = |v: &Option<String>| v.as_deref().map(str::trim).unwrap_or("").is_empty();

        let title = (fields.title_artist && (overwrite || t.title.trim().is_empty()))
            .then_some(candidate.title.trim())
            .filter(|s| !s.is_empty());
        let artists = (fields.title_artist && (overwrite || t.artists.is_empty()) && !candidate.artists.is_empty())
            .then_some(candidate.artists.clone());
        let album = (fields.album_meta && (overwrite || missing(&t.album)))
            .then_some(candidate.album.as_deref())
            .flatten();
        let album_artist = (fields.album_meta && (overwrite || missing(&t.album_artist)))
            .then_some(candidate.album_artist.as_deref())
            .flatten();
        let genre = (fields.genre_year && (overwrite || missing(&t.genre)))
            .then_some(candidate.genre.as_deref())
            .flatten();
        let year = (fields.genre_year && (overwrite || t.year.is_none()))
            .then_some(candidate.year)
            .flatten();

        let existing_lyrics = self
            .library
            .get_lyrics(track_id)
            .map_err(|e| crate::AppError::internal(e.to_string()))?;
        let lyrics_owned = if fields.lyrics && (overwrite || existing_lyrics.is_none()) {
            if candidate.lyrics.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                candidate.lyrics.clone()
            } else if config.enabled && !candidate.song_id.trim().is_empty() {
                sonora_metadata_scraper::fetch_candidate_lyrics(
                    &config,
                    &candidate.source,
                    &candidate.song_id,
                )
                .map(|(lrc, _)| lrc)
            } else {
                None
            }
        } else {
            None
        };

        let cover_owned = if fields.cover && (overwrite || t.cover_key.is_none()) {
            candidate
                .cover_url
                .as_deref()
                .and_then(|u| sonora_metadata_scraper::download_cover(u, config.request_timeout_ms))
        } else {
            None
        };

        let applied_db = self
            .library
            .update_track_metadata(
                track_id,
                &sonora_library::TrackTagUpdate {
                    title: title.map(str::to_string),
                    artists: artists.clone(),
                    album: album.map(str::to_string),
                    album_artist: album_artist.map(str::to_string),
                    genre: genre.map(str::to_string),
                    year,
                    lyrics: lyrics_owned.clone(),
                    cover: cover_owned.clone(),
                    overwrite_lyrics: overwrite,
                    allow_clear: false,
                    ..Default::default()
                },
            )
            .map_err(|e| crate::AppError::internal(e.to_string()))?;

        if !applied_db.is_empty() {
            self.refresh_playing_track_metadata(track_id);
        }

        let (applied_file, file_write_skipped_reason, file_write_error) = if write_back_file {
            let wb = sonora_library::tags::TagWriteBack {
                title: title.map(str::to_string),
                artists,
                album: album.map(str::to_string),
                album_artist: album_artist.map(str::to_string),
                genre: genre.map(str::to_string),
                year,
                track_no: None,
                disc_no: None,
                lyrics: lyrics_owned,
                cover: cover_owned,
                overwrite,
            };
            self.write_back_track_tags(track_id, &config, &wb)
        } else {
            (Vec::new(), None, None)
        };

        Ok(ScrapeApplyResult {
            track_id: track_id.to_string(),
            applied_db,
            applied_file,
            file_write_skipped_reason,
            file_write_error,
        })
    }

    /// Manually edit and overwrite track metadata in SQLite (works even when
    /// online scraper is OFF, zero network requests). Optional file write-back
    /// still strictly honors `write_back_local` / `write_back_nas` and keeps
    /// WebDAV / all 7 Cloud Drives strictly read-only.
    pub fn library_update_track_tags(
        &self,
        track_id: &str,
        input: ManualTrackTagsInput,
    ) -> crate::AppResult<ScrapeApplyResult> {
        let mut cover_owned = decode_cover_input(input.cover_base64.as_deref(), input.cover_mime.as_deref())?;
        if cover_owned.is_none() {
            if let Some(url) = input.cover_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                let timeout_ms = self.settings.get().scraper.request_timeout_ms;
                cover_owned = sonora_metadata_scraper::download_cover(url, timeout_ms);
            }
        }
        let applied_db = self
            .library
            .update_track_metadata(
                track_id,
                &sonora_library::TrackTagUpdate {
                    title: input.title.clone(),
                    artists: input.artists.clone(),
                    album: input.album.clone(),
                    album_artist: input.album_artist.clone(),
                    genre: input.genre.clone(),
                    year: input.year,
                    disc_no: input.disc_no,
                    track_no: input.track_no,
                    lyrics: input.lyrics.clone(),
                    cover: cover_owned.clone(),
                    overwrite_lyrics: true,
                    allow_clear: true,
                },
            )
            .map_err(|e| crate::AppError::internal(e.to_string()))?;

        if !applied_db.is_empty() {
            self.refresh_playing_track_metadata(track_id);
        }

        let (applied_file, file_write_skipped_reason, file_write_error) = if input.write_back_file {
            let config = self.settings_get()?.scraper;
            let wb = sonora_library::tags::TagWriteBack {
                title: input.title,
                artists: input.artists,
                album: input.album,
                album_artist: input.album_artist,
                genre: input.genre,
                year: input.year,
                track_no: input.track_no,
                disc_no: input.disc_no,
                lyrics: input.lyrics,
                cover: cover_owned,
                overwrite: true,
            };
            self.write_back_track_tags(track_id, &config, &wb)
        } else {
            (Vec::new(), None, None)
        };

        Ok(ScrapeApplyResult {
            track_id: track_id.to_string(),
            applied_db,
            applied_file,
            file_write_skipped_reason,
            file_write_error,
        })
    }

    pub fn scrape_tracks_batch(
        &self,
        track_ids: &[String],
        write_back_file: bool,
        mut on_progress: impl FnMut(&BatchScrapeProgress, Option<&str>),
    ) -> crate::AppResult<BatchScrapeSummary> {
        use std::sync::atomic::Ordering;
        self.scrape_batch_cancel.store(false, Ordering::Release);
        let config = self.settings_get()?.scraper;
        let total = track_ids.len();
        let mut summary = BatchScrapeSummary {
            total,
            ..Default::default()
        };
        if !config.enabled {
            return Err(crate::AppError::new(
                "scraper_disabled",
                "元数据刮削默认关闭，请先在设置中启用",
            ));
        }

        for (idx, tid) in track_ids.iter().enumerate() {
            if self.scrape_batch_cancel.load(Ordering::Acquire) {
                summary.cancelled = true;
                on_progress(
                    &BatchScrapeProgress {
                        done: idx,
                        total,
                        succeeded: summary.succeeded,
                        skipped: summary.skipped,
                        failed: summary.failed,
                        current_title: String::new(),
                        finished: true,
                        cancelled: true,
                    },
                    None,
                );
                return Ok(summary);
            }
            let title = self
                .library
                .get_track(tid)
                .ok()
                .flatten()
                .map(|d| d.track.title)
                .unwrap_or_default();
            let mut updated_tid: Option<&str> = None;
            match self.scrape_track_inner(tid, true, write_back_file) {
                Ok((out, applied_db, applied_file)) if out.status == "ok" => {
                    summary.succeeded += 1;
                    if !applied_db.is_empty() {
                        updated_tid = Some(tid.as_str());
                    }
                    if write_back_file && (config.write_back_local || config.write_back_nas) {
                        if applied_file.is_empty() {
                            summary.file_skipped += 1;
                        } else {
                            summary.file_written += 1;
                        }
                    }
                }
                Ok(_) => summary.skipped += 1,
                Err(_) => summary.failed += 1,
            }
            on_progress(
                &BatchScrapeProgress {
                    done: idx + 1,
                    total,
                    succeeded: summary.succeeded,
                    skipped: summary.skipped,
                    failed: summary.failed,
                    current_title: title,
                    finished: idx + 1 == total,
                    cancelled: false,
                },
                updated_tid,
            );
        }
        Ok(summary)
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ManualTrackTagsInput {
    pub title: Option<String>,
    pub artists: Option<Vec<String>>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub disc_no: Option<u32>,
    pub track_no: Option<u32>,
    pub lyrics: Option<String>,
    pub cover_base64: Option<String>,
    pub cover_mime: Option<String>,
    pub cover_url: Option<String>,
    pub write_back_file: bool,
}

fn normalize_local_root(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'');
    if let Some(rest) = trimmed
        .strip_prefix("smb://")
        .or_else(|| trimmed.strip_prefix("SMB://"))
    {
        let without_auth = rest.find('@').map(|at| &rest[at + 1..]).unwrap_or(rest);
        let cleaned = without_auth.trim_matches('/');
        if cfg!(target_os = "windows") {
            format!(r"\\{}", cleaned.replace('/', r"\"))
        } else {
            format!("//{cleaned}")
        }
    } else {
        trimmed.to_string()
    }
}

fn sniff_cover_mime(bytes: &[u8], hint: Option<&str>) -> String {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png".into()
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg".into()
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp".into()
    } else if bytes.starts_with(b"GIF8") {
        "image/gif".into()
    } else {
        match hint.map(|h| h.trim().to_ascii_lowercase()).as_deref() {
            Some("image/png") => "image/png".into(),
            Some("image/webp") => "image/webp".into(),
            Some("image/gif") => "image/gif".into(),
            _ => "image/jpeg".into(),
        }
    }
}

fn decode_cover_input(
    raw_b64: Option<&str>,
    mime_hint: Option<&str>,
) -> crate::AppResult<Option<(String, Vec<u8>)>> {
    use base64::Engine;
    let Some(raw) = raw_b64.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let (data_part, data_mime) = if let Some(rest) = raw.strip_prefix("data:") {
        if let Some((header, body)) = rest.split_once(";base64,") {
            (body.trim(), Some(header.trim()))
        } else {
            return Err(crate::AppError::invalid("封面 Base64 格式无效"));
        }
    } else {
        (raw, None)
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data_part)
        .map_err(|e| crate::AppError::invalid(format!("封面解码失败：{e}")))?;
    if bytes.len() < 16 || bytes.len() > 8 * 1024 * 1024 {
        return Err(crate::AppError::invalid("封面图片大小无效（须在 16B 至 8MB 之间）"));
    }
    let mime = sniff_cover_mime(&bytes, data_mime.or(mime_hint));
    Ok(Some((mime, bytes)))
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ScrapeApplyResult {
    pub track_id: String,
    pub applied_db: Vec<String>,
    pub applied_file: Vec<String>,
    pub file_write_skipped_reason: Option<String>,
    pub file_write_error: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct BatchScrapeProgress {
    pub done: usize,
    pub total: usize,
    pub succeeded: usize,
    pub skipped: usize,
    pub failed: usize,
    pub current_title: String,
    pub finished: bool,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct BatchScrapeSummary {
    pub total: usize,
    pub succeeded: usize,
    pub skipped: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub file_written: usize,
    pub file_skipped: usize,
}

pub fn normalize_color(input: &str) -> String {
    let s = input.trim();
    if s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit()) {
        return s.to_ascii_lowercase();
    }
    "#2f7cf6".into()
}

fn is_nullable_setting_key(key: &str) -> bool {
    matches!(
        key,
        "lyrics_font_path"
            | "output_device"
            | "cache_dir"
            | "imported_name"
            | "x"
            | "y"
            | "last_sync_at"
            | "remote_etag"
            | "last_error"
    )
}

/// RFC 7396-style recursive merge for JSON object patches. Arrays replace.
/// Explicit `null` clears known nullable (`Option<T>`) settings fields.
pub fn merge_value(base: &mut Value, patch: Value) {
    match (base, patch) {
        (Value::Object(dst), Value::Object(src)) => {
            for (k, v) in src {
                if v.is_null() {
                    if is_nullable_setting_key(&k) {
                        dst.insert(k, Value::Null);
                    }
                    continue;
                }
                match dst.get_mut(&k) {
                    Some(existing) if existing.is_object() && v.is_object() => merge_value(existing, v),
                    _ => {
                        dst.insert(k, v);
                    }
                }
            }
        }
        (dst, src) => *dst = src,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use sonora_core::new_id;

    fn test_dir() -> PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-tmp");
        let dir = root.join(format!("settings-{}", new_id()));
        fs::create_dir_all(&dir).expect("create workspace-local test directory");
        dir
    }

    #[test]
    fn partial_patch_preserves_other_fields_and_writes_json() {
        let dir = test_dir();
        let store = SettingsStore::open(&dir);
        let next = store
            .update(json!({"appearance":{"theme":"dark","accent_color":"#ff6900"},"playback":{"lan_first":false}}))
            .unwrap();
        assert_eq!(next.appearance.theme, "dark");
        assert_eq!(next.appearance.accent_color, "#ff6900");
        assert!(!next.playback.lan_first);
        assert!(next.playback.replay_gain_enabled);
        let reopened = SettingsStore::open(&dir);
        assert_eq!(reopened.get().appearance.theme, "dark");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn color_normalization_and_font_clamp() {
        let dir = test_dir();
        let store = SettingsStore::open(&dir);
        let next = store.update(json!({"appearance":{"accent_color":"red;background:url(x)"},"lyrics_window":{"font_px":999}})).unwrap();
        assert_eq!(next.appearance.accent_color, "#2f7cf6");
        assert_eq!(next.lyrics_window.font_px, 48.0);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn clearing_nullable_settings_fields_persists_none() {
        let dir = test_dir();
        let store = SettingsStore::open(&dir);
        let set_res = store
            .update(json!({
                "appearance": { "lyrics_font_path": "C:/fonts/custom.ttf" },
                "playback": {
                    "output_device": "USB DAC",
                    "dsp": { "imported_name": "My APO Profile" }
                }
            }))
            .unwrap();
        assert_eq!(
            set_res.appearance.lyrics_font_path.as_deref(),
            Some("C:/fonts/custom.ttf")
        );
        assert_eq!(set_res.playback.output_device.as_deref(), Some("USB DAC"));
        assert_eq!(
            set_res.playback.dsp.imported_name.as_deref(),
            Some("My APO Profile")
        );

        let cleared = store
            .update(json!({
                "appearance": { "lyrics_font_path": null },
                "playback": {
                    "output_device": null,
                    "dsp": { "imported_name": null }
                }
            }))
            .unwrap();
        assert_eq!(cleared.appearance.lyrics_font_path, None);
        assert_eq!(cleared.playback.output_device, None);
        assert_eq!(cleared.playback.dsp.imported_name, None);

        let reopened = SettingsStore::open(&dir).get();
        assert_eq!(reopened.appearance.lyrics_font_path, None);
        assert_eq!(reopened.playback.output_device, None);
        assert_eq!(reopened.playback.dsp.imported_name, None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn cache_settings_persist_and_reset_nullable_dir() {
        let dir = test_dir();
        let store = SettingsStore::open(&dir);
        assert_eq!(store.get().cache.cache_dir, None);
        assert!(!store.get().cache.clear_on_exit);

        let updated = store
            .update(json!({
                "cache": {
                    "cache_dir": "D:/LinxiCache",
                    "clear_on_exit": true
                }
            }))
            .unwrap();
        assert_eq!(updated.cache.cache_dir.as_deref(), Some("D:/LinxiCache"));
        assert!(updated.cache.clear_on_exit);

        let reset = store
            .update(json!({ "cache": { "cache_dir": null } }))
            .unwrap();
        assert_eq!(reset.cache.cache_dir, None);
        assert!(reset.cache.clear_on_exit);

        let reopened = SettingsStore::open(&dir).get();
        assert_eq!(reopened.cache.cache_dir, None);
        assert!(reopened.cache.clear_on_exit);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn normalize_local_root_handles_smb_uri() {
        let normalized = normalize_local_root("\"smb://user:pass@192.168.1.5/Music/\"");
        if cfg!(target_os = "windows") {
            assert_eq!(normalized, r"\\192.168.1.5\Music");
        } else {
            assert_eq!(normalized, "//192.168.1.5/Music");
        }
    }

    #[test]
    fn decode_cover_input_accepts_data_url_and_sniffs_mime() {
        use base64::Engine;
        let png = vec![0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
        let b64 = format!(
            "data:image/jpeg;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(&png)
        );
        let (mime, bytes) = decode_cover_input(Some(&b64), None).unwrap().unwrap();
        assert_eq!(mime, "image/png");
        assert_eq!(bytes, png);
    }
}
