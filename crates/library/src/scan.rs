use crate::db::{
    base_name, cleanup_orphan_tracks, duration_within_tolerance, has_sidecar_lyrics,
    identity_artists, normalize_identity, normalize_remote_key, normalize_remote_path, parent_dir,
    refresh_track, sha256_hex, store_artwork_bytes,
};
use crate::error::{LibraryError, Result};
use crate::model::{ScanOutcome, ScanProgress, StageOutcome};
use crate::rows::{scan_run_from_row, SCAN_RUN_COLUMNS};
use crate::tags::{read_media_metadata, read_sidecar_lrc, split_artists};
use crate::Library;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use sonora_core::{
    new_id, now_ms, ParsedScanEntry, ProviderConfig, ScanMode, ScanRequest, ScanRun,
};
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;
use walkdir::WalkDir;

/// Options for staging entries returned by a remote provider listing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RemoteStageOptions {
    /// Overwrite existing sources even when their size/mtime/etag fingerprint
    /// looks unchanged.
    pub force_update: bool,
}

#[derive(Debug, Clone)]
struct RunRecord {
    run: ScanRun,
    reread_tags: bool,
}

#[derive(Debug, Clone)]
struct ExistingSource {
    id: String,
    track_id: String,
    file_size: i64,
    mtime_ms: Option<i64>,
    etag: Option<String>,
    duration_ms: Option<i64>,
}

#[derive(Debug, Clone)]
struct StagedEntry {
    remote_key: String,
    remote_path: String,
    file_size: i64,
    mtime_ms: Option<i64>,
    etag: Option<String>,
    metadata_json: String,
    sidecar_lrc: Option<String>,
    action: String,
    fingerprint: Option<String>,
}

impl Library {
    /// Start a scan, allocating the next per-provider monotonic generation.
    /// Only `commit_scan` advances `providers.committed_scan_gen`.
    pub fn begin_scan(&self, request: &ScanRequest) -> Result<ScanRun> {
        let folder = request.folder.as_deref().map(normalize_remote_path);
        if request.mode == ScanMode::Folder && folder.is_none() {
            return Err(LibraryError::InvalidInput(
                "folder scan mode requires a folder scope".to_string(),
            ));
        }
        let mut conn = self.lock_conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let provider = crate::provider_by_id(&tx, &request.provider_id)?;
        let running: i64 = tx.query_row(
            "SELECT COUNT(*) FROM scan_runs WHERE provider_id = ?1 AND state = 'running'",
            [&request.provider_id],
            |row| row.get(0),
        )?;
        if running > 0 {
            return Err(LibraryError::InvalidState(format!(
                "provider {} already has a running scan",
                request.provider_id
            )));
        }
        let max_run_gen: i64 = tx.query_row(
            "SELECT COALESCE(MAX(generation), 0) FROM scan_runs WHERE provider_id = ?1",
            [&request.provider_id],
            |row| row.get(0),
        )?;
        let generation = provider.committed_scan_gen.max(max_run_gen) + 1;
        let id = new_id();
        let started_at = now_ms();
        tx.execute(
            "INSERT INTO scan_runs (id, provider_id, mode, folder, generation, reread_tags, state, listed, changed, skipped, started_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'running', 0, 0, 0, ?7)",
            params![
                id,
                request.provider_id,
                crate::model::scan_mode_str(request.mode),
                folder,
                generation,
                request.reread_tags as i64,
                started_at,
            ],
        )?;
        let run = load_run(&tx, &id)?.run;
        tx.commit()?;
        Ok(run)
    }

    /// Scan a local provider root with lofty. Unchanged files (same size and
    /// mtime) are only staged as touches unless `mode == Full` or
    /// `request.reread_tags`. Cancellation or any error leaves live data
    /// untouched. Deletions happen only on commit, below the committed
    /// generation and within the normalized folder scope.
    pub fn scan_local(
        &self,
        request: &ScanRequest,
        cancel: &AtomicBool,
        progress: Option<&mut dyn FnMut(ScanProgress)>,
    ) -> Result<ScanOutcome> {
        let run = self.begin_scan(request)?;
        self.scan_local_run(&run.id, request, cancel, progress)
    }

    /// Execute a run already reserved with [`Library::begin_scan`]. This is
    /// used by app-core when a scan is started from a UI action and executed
    /// on a worker thread. The run's recorded provider/mode/folder are the
    /// source of truth; `request.provider_id` must match.
    pub fn scan_local_run(
        &self,
        run_id: &str,
        request: &ScanRequest,
        cancel: &AtomicBool,
        mut progress: Option<&mut dyn FnMut(ScanProgress)>,
    ) -> Result<ScanOutcome> {
        let result = self.scan_local_step(run_id, request, cancel, &mut progress);
        match result {
            Ok(outcome) => Ok(outcome),
            Err(err) => {
                let _ = self.fail_scan(run_id, "scan_failed", &err.to_string());
                Err(err)
            }
        }
    }

    fn scan_local_step(
        &self,
        run_id: &str,
        request: &ScanRequest,
        cancel: &AtomicBool,
        progress: &mut Option<&mut dyn FnMut(ScanProgress)>,
    ) -> Result<ScanOutcome> {
        let (run, provider) = {
            let conn = self.lock_conn();
            let record = load_run(&conn, run_id)?;
            if record.run.provider_id != request.provider_id {
                return Err(LibraryError::InvalidInput(format!(
                    "scan run {run_id} belongs to provider {}, not {}",
                    record.run.provider_id, request.provider_id
                )));
            }
            let provider = crate::provider_by_id(&conn, &record.run.provider_id)?;
            (record, provider)
        };
        let root_raw = local_root(&provider).ok_or_else(|| {
            LibraryError::InvalidInput(format!(
                "provider {} has no local root_path/path/root config",
                provider.id
            ))
        })?;
        let root_normalized = {
            let trimmed = root_raw.trim().trim_matches('"').trim_matches('\'');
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
        };
        let root = PathBuf::from(root_normalized);
        if !root.is_dir() {
            return Err(LibraryError::InvalidInput(format!(
                "local provider root is not a directory: {}",
                root.display()
            )));
        }
        let requested_folder = request.folder.as_deref().map(normalize_remote_path);
        if requested_folder != run.run.folder {
            return Err(LibraryError::InvalidInput(format!(
                "folder scope for scan run {run_id} does not match the reserved run"
            )));
        }
        let (scan_root, prefix) = resolve_local_scope(&root, request.folder.as_deref())?;
        if !scan_root.is_dir() {
            return Err(LibraryError::InvalidInput(format!(
                "local scan folder is not a directory: {}",
                scan_root.display()
            )));
        }

        // List audio files first. This makes total known for progress and
        // avoids holding the database lock during directory traversal.
        let mut files: Vec<PathBuf> = Vec::new();
        for entry in WalkDir::new(&scan_root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                e.depth() == 0
                    || !e.file_type().is_dir()
                    || !is_ignored_system_dir(&e.file_name().to_string_lossy())
            })
        {
            if cancel.load(Ordering::SeqCst) {
                return self.cancel_scan(run_id);
            }
            let Ok(entry) = entry else {
                continue;
            };
            if entry.file_type().is_file() && is_supported_audio(entry.path()) {
                files.push(entry.into_path());
            }
        }
        files.sort();
        let total = files.len() as u64;
        let reread_all = run.reread_tags || run.run.mode == ScanMode::Full;

        let mut listed = 0u64;
        let mut changed = 0u64;
        let mut skipped = 0u64;

        for file in files {
            if cancel.load(Ordering::SeqCst) {
                return self.cancel_scan(run_id);
            }
            let rel = file.strip_prefix(&scan_root).map_err(|_| {
                LibraryError::InvalidState("walked file escaped scan root".to_string())
            })?;
            let rel_norm = normalize_remote_path(&rel.to_string_lossy());
            let remote_path = join_remote(&prefix, &rel_norm);
            if remote_path.is_empty() {
                continue;
            }
            let remote_key = remote_path.clone();
            let fs_meta = std::fs::metadata(&file)?;
            let file_size = fs_meta.len().min(i64::MAX as u64) as i64;
            let mtime_ms = fs_meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|duration| duration.as_millis().min(i64::MAX as u128) as i64);

            let existing = {
                let conn = self.lock_conn();
                existing_source(&conn, &run.run.provider_id, &remote_key)?
            };
            let unchanged = existing
                .as_ref()
                .map(|row| fingerprint_matches(row, file_size, mtime_ms, None))
                .unwrap_or(false);

            let action = if unchanged && !reread_all {
                let entry = ParsedScanEntry {
                    remote_key: remote_key.clone(),
                    remote_path: remote_path.clone(),
                    file_size,
                    mtime_ms,
                    etag: None,
                    metadata: Default::default(),
                    sidecar_lrc: None,
                };
                let conn = self.lock_conn();
                insert_staged(&conn, run_id, &entry, "touch")?;
                skipped += 1;
                "touch"
            } else {
                let metadata = read_media_metadata(&file)?;
                let sidecar_lrc = read_sidecar_lrc(&file);
                let entry = ParsedScanEntry {
                    remote_key: remote_key.clone(),
                    remote_path: remote_path.clone(),
                    file_size,
                    mtime_ms,
                    etag: None,
                    metadata,
                    sidecar_lrc,
                };
                let conn = self.lock_conn();
                insert_staged(&conn, run_id, &entry, "upsert")?;
                changed += 1;
                "upsert"
            };
            listed += 1;
            {
                let conn = self.lock_conn();
                update_run_counts(&conn, run_id, listed, changed, skipped)?;
            }
            if let Some(callback) = progress.as_deref_mut() {
                callback(ScanProgress {
                    run_id: run_id.to_string(),
                    provider_id: run.run.provider_id.clone(),
                    generation: run.run.generation,
                    listed,
                    changed,
                    skipped,
                    total: Some(total),
                    current_path: Some(match action {
                        "touch" => format!("{remote_path} (unchanged)"),
                        _ => remote_path,
                    }),
                });
            }
        }

        if cancel.load(Ordering::SeqCst) {
            return self.cancel_scan(run_id);
        }
        self.commit_scan(run_id)
    }

    /// Stage entries parsed by a remote provider. Entries whose stable
    /// provider key and fingerprint match an existing source become touches
    /// (no metadata overwrite) unless the scan is Full, reread_tags was set,
    /// or `force_update` is requested. Paths/keys are normalized before
    /// matching, so raw provider paths map to the same canonical source row.
    pub fn stage_parsed_entries(
        &self,
        run_id: &str,
        entries: &[ParsedScanEntry],
    ) -> Result<StageOutcome> {
        self.stage_parsed_entries_with_options(run_id, entries, RemoteStageOptions::default())
    }

    /// Cheap remote incremental probe: returns true only when a stored source
    /// exists, has probed duration (`duration_ms > 0`), and its size plus a
    /// comparable mtime/etag pair still match. Callers may then stage a
    /// metadata-less touch entry without downloading the audio.
    pub fn remote_source_unchanged(
        &self,
        provider_id: &str,
        remote_key: &str,
        file_size: i64,
        mtime_ms: Option<i64>,
        etag: Option<&str>,
    ) -> Result<bool> {
        let key = normalize_remote_key(remote_key);
        let conn = self.lock_conn();
        let Some(existing) = existing_source(&conn, provider_id, &key)? else {
            return Ok(false);
        };
        if existing.duration_ms.unwrap_or(0) <= 0 {
            return Ok(false);
        }
        Ok(fingerprint_matches(&existing, file_size.max(0), mtime_ms, etag))
    }

    /// Look up rich probed metadata (`duration_ms > 0`) from another provider
    /// that holds a file with the exact same `(basename_ci, file_size)`.
    pub fn find_peer_metadata_for_file(
        &self,
        exclude_provider_id: &str,
        file_name: &str,
        file_size: i64,
    ) -> Result<Option<(sonora_core::MediaMetadata, Option<String>)>> {
        let target_name = file_name.trim();
        if file_size <= 0 || target_name.is_empty() {
            return Ok(None);
        }
        let conn = self.lock_conn();
        let mut stmt = conn.prepare(
            "SELECT ts.remote_path, ts.title, ts.artists_json, ts.album, ts.album_artist, ts.genre, ts.year, ts.disc_no, ts.track_no, ts.container, ts.codec, ts.sample_rate, ts.bit_depth, ts.bitrate, ts.channels, ts.replay_gain_track_db, ts.replay_gain_track_peak, ts.replay_gain_album_db, ts.replay_gain_album_peak, ts.duration_ms, ts.has_embedded_cover, ts.has_embedded_lrc, sl.embedded_lyrics, sl.sidecar_lyrics FROM track_sources ts LEFT JOIN source_lyrics sl ON sl.source_id = ts.id WHERE ts.provider_id <> ?1 AND ts.file_size = ?2 AND COALESCE(ts.duration_ms, 0) > 0 ORDER BY ts.sample_rate DESC, ts.bit_depth DESC, ts.created_at ASC",
        )?;
        let mut rows = stmt.query(params![exclude_provider_id, file_size])?;
        while let Some(row) = rows.next()? {
            let remote_path: String = row.get(0)?;
            if !base_name(&remote_path).eq_ignore_ascii_case(target_name) {
                continue;
            }
            let title: String = row.get(1)?;
            let artists_json: String = row.get(2)?;
            let artists: Vec<String> = serde_json::from_str(&artists_json).unwrap_or_default();
            let embedded_lyrics: Option<String> = row.get(22)?;
            let sidecar_lyrics: Option<String> = row.get(23)?;
            let meta = sonora_core::MediaMetadata {
                title,
                artists,
                album: row.get(3)?,
                album_artist: row.get(4)?,
                genre: row.get(5)?,
                year: row.get(6)?,
                disc_no: row.get::<_, Option<i64>>(7)?.and_then(|v| u32::try_from(v).ok()),
                track_no: row.get::<_, Option<i64>>(8)?.and_then(|v| u32::try_from(v).ok()),
                container: row.get(9)?,
                codec: row.get(10)?,
                sample_rate: row.get::<_, Option<i64>>(11)?.and_then(|v| u32::try_from(v).ok()),
                bit_depth: row.get::<_, Option<i64>>(12)?.and_then(|v| u32::try_from(v).ok()),
                bitrate: row.get::<_, Option<i64>>(13)?.and_then(|v| u32::try_from(v).ok()),
                channels: row.get::<_, Option<i64>>(14)?.and_then(|v| u32::try_from(v).ok()),
                replay_gain_track_db: row.get(15)?,
                replay_gain_track_peak: row.get(16)?,
                replay_gain_album_db: row.get(17)?,
                replay_gain_album_peak: row.get(18)?,
                duration_ms: row.get::<_, Option<i64>>(19)?.unwrap_or(0).max(0),
                has_embedded_cover: row.get::<_, i64>(20)? != 0,
                has_embedded_lrc: row.get::<_, i64>(21)? != 0,
                lyrics: embedded_lyrics,
                cover_bytes: None,
                cover_mime: None,
            };
            return Ok(Some((meta, sidecar_lyrics)));
        }
        Ok(None)
    }

    pub fn stage_parsed_entries_with_options(
        &self,
        run_id: &str,
        entries: &[ParsedScanEntry],
        options: RemoteStageOptions,
    ) -> Result<StageOutcome> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let record = load_run(&tx, run_id)?;
        if record.run.state != "running" {
            return Err(LibraryError::InvalidState(format!(
                "scan run {run_id} is {}, not running",
                record.run.state
            )));
        }
        let _provider = crate::provider_by_id(&tx, &record.run.provider_id)?;
        let force = options.force_update || record.reread_tags || record.run.mode == ScanMode::Full;

        for raw_entry in entries {
            let key = normalize_remote_key(&raw_entry.remote_key);
            let path = normalize_remote_path(&raw_entry.remote_path);
            let remote_key = if key.is_empty() { path.clone() } else { key };
            let remote_path = if path.is_empty() {
                remote_key.clone()
            } else {
                path
            };
            if remote_key.is_empty() || remote_path.is_empty() {
                return Err(LibraryError::InvalidInput(
                    "staged entry requires a non-empty remote_key or remote_path".to_string(),
                ));
            }
            let mut metadata = raw_entry.metadata.clone();
            metadata.artists = split_artists(&metadata.artists);
            if metadata.title.trim().is_empty() {
                metadata.title = title_from_path(&remote_path);
            }
            metadata.duration_ms = metadata.duration_ms.max(0);
            let mut entry = raw_entry.clone();
            entry.remote_key = remote_key.clone();
            entry.remote_path = remote_path;
            entry.file_size = raw_entry.file_size.max(0);
            entry.metadata = metadata;
            entry.sidecar_lrc = normalize_lyrics(raw_entry.sidecar_lrc.clone());
            let existing = existing_source(&tx, &record.run.provider_id, &remote_key)?;
            let unchanged = existing
                .as_ref()
                .map(|row| {
                    row.duration_ms.unwrap_or(0) > 0
                        && fingerprint_matches(row, entry.file_size, entry.mtime_ms, entry.etag.as_deref())
                })
                .unwrap_or(false);
            let action = if unchanged && !force {
                "touch"
            } else {
                "upsert"
            };
            insert_staged(&tx, run_id, &entry, action)?;
        }

        let (listed, upserts, touches) = staged_counts(&tx, run_id)?;
        update_run_counts(&tx, run_id, listed, upserts, touches)?;
        tx.commit()?;
        Ok(StageOutcome {
            run_id: run_id.to_string(),
            staged: listed,
            upserts,
            touches,
        })
    }

    /// Atomically apply staged entries, mark sources touched, delete stale
    /// sources below this run's generation inside the scan scope, refresh
    /// logical tracks and advance the provider's committed generation.
    pub fn commit_scan(&self, run_id: &str) -> Result<ScanOutcome> {
        match self.commit_scan_inner(run_id) {
            Ok(outcome) => Ok(outcome),
            Err(err) => {
                let _ = self.fail_scan(run_id, "commit_failed", &err.to_string());
                Err(err)
            }
        }
    }

    fn commit_scan_inner(&self, run_id: &str) -> Result<ScanOutcome> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let record = load_run(&tx, run_id)?;
        if record.run.state != "running" {
            return Err(LibraryError::InvalidState(format!(
                "scan run {run_id} is {}, not running",
                record.run.state
            )));
        }
        let run = record.run.clone();
        let provider = crate::provider_by_id(&tx, &run.provider_id)?;
        let staged = load_staged_entries(&tx, run_id)?;
        let now = now_ms();
        let generation = run.generation;
        let scope = run.folder.clone();
        let mut added = 0u64;
        let mut updated = 0u64;
        let mut touched = 0u64;
        let mut affected_tracks: HashSet<String> = HashSet::new();
        let mut touched_tracks: HashSet<String> = HashSet::new();
        let artwork_dir = self.read_artwork_dir().clone();

        for entry in &staged {
            match entry.action.as_str() {
                "touch" => {
                    let existing = existing_source(&tx, &run.provider_id, &entry.remote_key)?
                        .ok_or_else(|| {
                            LibraryError::InvalidState(format!(
                                "touch staged for missing source {} / {}",
                                run.provider_id, entry.remote_key
                            ))
                        })?;
                    tx.execute(
                        "UPDATE track_sources SET remote_path = ?3, file_size = ?4, mtime_ms = ?5, etag = ?6, last_seen_gen = ?7, online = 1, fingerprint = ?8, updated_at = ?9 WHERE provider_id = ?1 AND remote_key = ?2",
                        params![
                            run.provider_id,
                            entry.remote_key,
                            entry.remote_path,
                            entry.file_size,
                            entry.mtime_ms,
                            entry.etag,
                            generation,
                            entry.fingerprint.clone().unwrap_or_else(|| fingerprint_value(entry.file_size, entry.mtime_ms, entry.etag.as_deref())),
                            now,
                        ],
                    )?;
                    touched_tracks.insert(existing.track_id.clone());
                    affected_tracks.insert(existing.track_id);
                    touched += 1;
                }
                "upsert" => {
                    let mut metadata: sonora_core::MediaMetadata =
                        serde_json::from_str(&entry.metadata_json)?;
                    metadata.artists = split_artists(&metadata.artists);
                    if metadata.title.trim().is_empty() {
                        metadata.title = title_from_path(&entry.remote_path);
                    }
                    metadata.duration_ms = metadata.duration_ms.max(0);
                    let artists_json = serde_json::to_string(&metadata.artists)?;
                    let title = metadata.title.trim().to_string();
                    let identity_title = normalize_identity(&title);
                    let identity_artists_value = identity_artists(&metadata.artists);
                    let identity_album =
                        normalize_identity(metadata.album.as_deref().unwrap_or(""));
                    let cover_key = match (&metadata.cover_bytes, metadata.has_embedded_cover) {
                        (Some(bytes), _) if !bytes.is_empty() => store_artwork_bytes(
                            &tx,
                            artwork_dir.as_deref(),
                            bytes,
                            metadata
                                .cover_mime
                                .as_deref()
                                .unwrap_or("application/octet-stream"),
                            now,
                        )?,
                        _ => None,
                    };
                    let embedded_lyrics = normalize_lyrics(metadata.lyrics.clone());
                    let sidecar_lyrics = normalize_lyrics(entry.sidecar_lrc.clone());
                    let fp = entry.fingerprint.clone().unwrap_or_else(|| {
                        fingerprint_value(entry.file_size, entry.mtime_ms, entry.etag.as_deref())
                    });
                    let existing = existing_source(&tx, &run.provider_id, &entry.remote_key)?;
                    let mut old_track_id: Option<String> = None;
                    let (source_id, track_id, is_new_source) = match existing {
                        Some(existing) => {
                            let target_track_id = if metadata.duration_ms > 0 {
                                match find_logical_track(
                                    &tx,
                                    &identity_title,
                                    &identity_artists_value,
                                    &identity_album,
                                    metadata.duration_ms,
                                )? {
                                    Some(matched_id) if matched_id != existing.track_id => {
                                        merge_track_user_state(&tx, &existing.track_id, &matched_id)?;
                                        old_track_id = Some(existing.track_id.clone());
                                        matched_id
                                    }
                                    _ => existing.track_id,
                                }
                            } else {
                                existing.track_id
                            };
                            (existing.id, target_track_id, false)
                        }
                        None => {
                            let matched_track = find_logical_track(
                                &tx,
                                &identity_title,
                                &identity_artists_value,
                                &identity_album,
                                metadata.duration_ms,
                            )?;
                            let track_id = match matched_track {
                                Some(id) => id,
                                None => {
                                    let id = new_id();
                                    tx.execute(
                                        "INSERT INTO tracks (id, title, identity_title, identity_artists, identity_album, artists_json, duration_ms, added_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
                                        params![
                                            id,
                                            title,
                                            identity_title,
                                            identity_artists_value,
                                            identity_album,
                                            artists_json,
                                            metadata.duration_ms,
                                            now,
                                        ],
                                    )?;
                                    id
                                }
                            };
                            (new_id(), track_id, true)
                        }
                    };
                    let cover_key = match cover_key {
                        Some(k) => Some(k),
                        None if metadata.has_embedded_cover => tx
                            .query_row(
                                "SELECT cover_key FROM track_sources WHERE track_id = ?1 AND cover_key IS NOT NULL LIMIT 1",
                                [&track_id],
                                |row| row.get::<_, String>(0),
                            )
                            .optional()?
                            .or_else(|| {
                                tx.query_row(
                                    "SELECT cover_key FROM tracks WHERE id = ?1 AND cover_key IS NOT NULL AND cover_key NOT LIKE 'scraped:%'",
                                    [&track_id],
                                    |row| row.get::<_, String>(0),
                                )
                                .optional()
                                .ok()
                                .flatten()
                            }),
                        None => None,
                    };
                    let duration_ms = Some(metadata.duration_ms);
                    upsert_source_row(
                        &tx,
                        SourceWrite {
                            source_id: &source_id,
                            track_id: &track_id,
                            provider_id: &run.provider_id,
                            remote_key: &entry.remote_key,
                            remote_path: &entry.remote_path,
                            file_size: entry.file_size,
                            mtime_ms: entry.mtime_ms,
                            etag: entry.etag.as_deref(),
                            title: &title,
                            artists_json: &artists_json,
                            album: metadata.album.as_deref(),
                            album_artist: metadata.album_artist.as_deref(),
                            genre: metadata.genre.as_deref(),
                            year: metadata.year,
                            disc_no: metadata.disc_no,
                            track_no: metadata.track_no,
                            container: metadata.container.as_deref(),
                            codec: metadata.codec.as_deref(),
                            sample_rate: metadata.sample_rate.map(i64::from),
                            bit_depth: metadata.bit_depth.map(i64::from),
                            bitrate: metadata.bitrate.map(i64::from),
                            channels: metadata.channels.map(i64::from),
                            replay_gain_track_db: metadata.replay_gain_track_db,
                            replay_gain_track_peak: metadata.replay_gain_track_peak,
                            replay_gain_album_db: metadata.replay_gain_album_db,
                            replay_gain_album_peak: metadata.replay_gain_album_peak,
                            duration_ms,
                            has_embedded_cover: metadata.has_embedded_cover,
                            has_embedded_lrc: metadata.has_embedded_lrc,
                            cover_key: cover_key.as_deref(),
                            last_seen_gen: generation,
                            fingerprint: &fp,
                            now,
                        },
                    )?;
                    tx.execute(
                        "INSERT INTO source_lyrics (source_id, embedded_lyrics, sidecar_lyrics, provider_lyrics, updated_at) VALUES (?1, ?2, ?3, NULL, ?4) ON CONFLICT(source_id) DO UPDATE SET embedded_lyrics = excluded.embedded_lyrics, sidecar_lyrics = excluded.sidecar_lyrics, updated_at = excluded.updated_at",
                        params![source_id, embedded_lyrics, sidecar_lyrics, now],
                    )?;
                    if let Some(old_id) = old_track_id {
                        refresh_track(&tx, &old_id, now)?;
                        affected_tracks.insert(old_id);
                    }
                    refresh_track(&tx, &track_id, now)?;
                    affected_tracks.insert(track_id.clone());
                    if is_new_source {
                        added += 1;
                    } else {
                        updated += 1;
                    }
                }
                other => {
                    return Err(LibraryError::InvalidState(format!(
                        "unknown staged action: {other}"
                    )));
                }
            }
        }
        for track_id in &touched_tracks {
            refresh_track(&tx, track_id, now)?;
        }

        // Delete only sources that were not seen by this committed run, and
        // only inside the run's scope. Folder scope uses a separator boundary.
        let has_scope = scope.is_some() as i64;
        let scope_text = scope.as_deref().unwrap_or("");
        let stale_filter = "(?3 = 0 OR ?4 = '' OR remote_path = ?4 OR substr(remote_path, 1, length(?4) + 1) = ?4 || '/')";
        let mut stale_stmt = tx.prepare(&format!(
            "SELECT DISTINCT track_id FROM track_sources WHERE provider_id = ?1 AND last_seen_gen < ?2 AND {stale_filter}"
        ))?;
        let stale_tracks: Vec<String> = stale_stmt
            .query_map(
                params![run.provider_id, generation, has_scope, scope_text],
                |row| row.get(0),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stale_stmt);
        let removed = tx.execute(
            &format!(
                "DELETE FROM track_sources WHERE provider_id = ?1 AND last_seen_gen < ?2 AND {stale_filter}"
            ),
            params![run.provider_id, generation, has_scope, scope_text],
        )? as u64;
        for track_id in stale_tracks {
            refresh_track(&tx, &track_id, now)?;
            affected_tracks.insert(track_id);
        }
        cleanup_orphan_tracks(&tx)?;

        // Rebuild the directory cache for this scan scope in the same commit.
        let mut dirs: BTreeSet<String> = BTreeSet::new();
        for entry in &staged {
            let mut parent = parent_dir(&entry.remote_path);
            while !parent.is_empty() {
                dirs.insert(parent.clone());
                parent = parent_dir(&parent);
            }
        }
        for dir in &dirs {
            tx.execute(
                "INSERT INTO provider_directories (provider_id, remote_key, remote_path, parent_path, name, last_seen_gen, updated_at) VALUES (?1, ?2, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(provider_id, remote_key) DO UPDATE SET remote_path = excluded.remote_path, parent_path = excluded.parent_path, name = excluded.name, last_seen_gen = excluded.last_seen_gen, updated_at = excluded.updated_at",
                params![
                    run.provider_id,
                    dir,
                    parent_dir(dir),
                    base_name(dir),
                    generation,
                    now,
                ],
            )?;
        }
        tx.execute(
            &format!(
                "DELETE FROM provider_directories WHERE provider_id = ?1 AND last_seen_gen < ?2 AND {stale_filter}"
            ),
            params![run.provider_id, generation, has_scope, scope_text],
        )?;

        let listed = staged.len() as u64;
        let changed = added + updated;
        let final_state = if provider.enabled {
            "online"
        } else {
            "disabled"
        };
        tx.execute(
            "UPDATE providers SET committed_scan_gen = ?2, online_state = ?3, last_check_at = ?4, last_error_code = NULL, updated_at = ?4 WHERE id = ?1",
            params![run.provider_id, generation, final_state, now],
        )?;
        tx.execute(
            "UPDATE scan_runs SET state = 'committed', listed = ?2, changed = ?3, skipped = ?4, finished_at = ?5, error_code = NULL, error_message = NULL WHERE id = ?1",
            params![run_id, listed, changed, touched, now],
        )?;
        tx.execute("DELETE FROM scan_entries WHERE run_id = ?1", [run_id])?;
        tx.commit()?;

        Ok(ScanOutcome {
            run_id: run_id.to_string(),
            provider_id: run.provider_id,
            generation,
            state: "committed".to_string(),
            listed,
            changed,
            skipped: touched,
            removed,
            added,
            updated,
            touched,
            committed: true,
        })
    }

    /// Mark a running scan failed without applying staged data or deleting any
    /// live source. Idempotent for already failed/cancelled runs.
    pub fn fail_scan(
        &self,
        run_id: &str,
        error_code: &str,
        error_message: &str,
    ) -> Result<ScanOutcome> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let record = load_run(&tx, run_id)?;
        match record.run.state.as_str() {
            "committed" => {
                return Err(LibraryError::InvalidState(format!(
                    "scan run {run_id} is already committed"
                )))
            }
            "failed" | "cancelled" | "interrupted" => {
                let outcome = uncommitted_outcome(&record.run, None);
                drop(tx);
                return Ok(outcome);
            }
            _ => {}
        }
        let now = now_ms();
        tx.execute(
            "UPDATE scan_runs SET state = 'failed', finished_at = ?2, error_code = ?3, error_message = ?4 WHERE id = ?1 AND state = 'running'",
            params![run_id, now, error_code, error_message],
        )?;
        tx.execute("DELETE FROM scan_entries WHERE run_id = ?1", [run_id])?;
        let updated = load_run(&tx, run_id)?;
        let outcome = uncommitted_outcome(&updated.run, None);
        tx.commit()?;
        Ok(outcome)
    }

    /// Cancel a running scan. Staged entries are discarded and live library
    /// data is untouched. Idempotent for already cancelled runs.
    pub fn cancel_scan(&self, run_id: &str) -> Result<ScanOutcome> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let record = load_run(&tx, run_id)?;
        match record.run.state.as_str() {
            "committed" => {
                return Err(LibraryError::InvalidState(format!(
                    "scan run {run_id} is already committed"
                )))
            }
            "cancelled" => {
                let outcome = uncommitted_outcome(&record.run, None);
                drop(tx);
                return Ok(outcome);
            }
            "failed" | "interrupted" => {
                let outcome = uncommitted_outcome(&record.run, None);
                drop(tx);
                return Ok(outcome);
            }
            _ => {}
        }
        let now = now_ms();
        tx.execute(
            "UPDATE scan_runs SET state = 'cancelled', finished_at = ?2, error_code = 'cancelled', error_message = 'Scan cancelled' WHERE id = ?1 AND state = 'running'",
            params![run_id, now],
        )?;
        tx.execute("DELETE FROM scan_entries WHERE run_id = ?1", [run_id])?;
        let updated = load_run(&tx, run_id)?;
        let outcome = uncommitted_outcome(&updated.run, None);
        tx.commit()?;
        Ok(outcome)
    }
}

fn uncommitted_outcome(run: &ScanRun, _state: Option<&str>) -> ScanOutcome {
    ScanOutcome {
        run_id: run.id.clone(),
        provider_id: run.provider_id.clone(),
        generation: run.generation,
        state: run.state.clone(),
        listed: run.listed,
        changed: 0,
        skipped: 0,
        removed: 0,
        added: 0,
        updated: 0,
        touched: 0,
        committed: false,
    }
}

fn load_run(conn: &Connection, run_id: &str) -> Result<RunRecord> {
    let sql = format!("SELECT {SCAN_RUN_COLUMNS}, reread_tags FROM scan_runs WHERE id = ?1");
    let record = conn
        .query_row(&sql, [run_id], |row| {
            let run = scan_run_from_row(row)?;
            let reread_tags: i64 = row.get(13)?;
            Ok(RunRecord {
                run,
                reread_tags: reread_tags != 0,
            })
        })
        .optional()?
        .ok_or_else(|| LibraryError::NotFound(format!("scan run {run_id}")))?;
    Ok(record)
}

fn local_root(provider: &ProviderConfig) -> Option<&str> {
    ["root_path", "path", "root", "local_path"]
        .iter()
        .find_map(|key| provider.config.get(*key).and_then(|value| value.as_str()))
        .filter(|value| !value.trim().is_empty())
}

fn resolve_local_scope(root: &Path, folder: Option<&str>) -> Result<(PathBuf, String)> {
    let Some(folder_raw) = folder else {
        return Ok((root.to_path_buf(), String::new()));
    };
    let raw_path = Path::new(folder_raw);
    if raw_path.is_absolute() {
        let root_canon = root.canonicalize()?;
        let folder_canon = raw_path.canonicalize().map_err(|err| {
            LibraryError::InvalidInput(format!(
                "folder scope does not exist: {} ({err})",
                raw_path.display()
            ))
        })?;
        let rel = folder_canon.strip_prefix(&root_canon).map_err(|_| {
            LibraryError::InvalidInput(format!(
                "folder {} is outside provider root {}",
                folder_canon.display(),
                root_canon.display()
            ))
        })?;
        let prefix = normalize_remote_path(&rel.to_string_lossy());
        Ok((folder_canon, prefix))
    } else {
        let prefix = normalize_remote_path(folder_raw);
        let native_rel = prefix.replace('/', std::path::MAIN_SEPARATOR_STR);
        Ok((root.join(native_rel), prefix))
    }
}

fn join_remote(prefix: &str, rel: &str) -> String {
    if prefix.is_empty() {
        rel.to_string()
    } else if rel.is_empty() {
        prefix.to_string()
    } else {
        format!("{prefix}/{rel}")
    }
}

fn is_supported_audio(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp3"
            | "flac"
            | "m4a"
            | "m4b"
            | "mp4"
            | "aac"
            | "ogg"
            | "oga"
            | "opus"
            | "wav"
            | "wave"
            | "aif"
            | "aiff"
            | "aifc"
            | "ape"
            | "wv"
            | "mpc"
            | "mp2"
            | "mp1"
            | "spx"
    )
}

fn existing_source(
    conn: &Connection,
    provider_id: &str,
    remote_key: &str,
) -> Result<Option<ExistingSource>> {
    let row = conn
        .query_row(
            "SELECT id, track_id, file_size, mtime_ms, etag, duration_ms FROM track_sources WHERE provider_id = ?1 AND remote_key = ?2",
            params![provider_id, remote_key],
            |row| {
                Ok(ExistingSource {
                    id: row.get(0)?,
                    track_id: row.get(1)?,
                    file_size: row.get(2)?,
                    mtime_ms: row.get(3)?,
                    etag: row.get(4)?,
                    duration_ms: row.get(5)?,
                })
            },
        )
        .optional()?;
    Ok(row)
}

fn merge_track_user_state(tx: &Connection, from_track_id: &str, to_track_id: &str) -> Result<()> {
    if from_track_id == to_track_id {
        return Ok(());
    }
    let Some((fav, plays, last_played)): Option<(i64, i64, Option<i64>)> = tx
        .query_row(
            "SELECT favorite, play_count, last_played_at FROM tracks WHERE id = ?1",
            [from_track_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?
    else {
        return Ok(());
    };
    tx.execute(
        "UPDATE tracks SET favorite = MAX(favorite, ?2), play_count = play_count + ?3, last_played_at = CASE WHEN last_played_at IS NULL THEN ?4 WHEN ?4 IS NULL THEN last_played_at ELSE MAX(last_played_at, ?4) END WHERE id = ?1",
        params![to_track_id, fav, plays, last_played],
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO playlist_tracks (playlist_id, track_id, position, added_at) SELECT playlist_id, ?2, position, added_at FROM playlist_tracks WHERE track_id = ?1",
        params![from_track_id, to_track_id],
    )?;
    tx.execute(
        "DELETE FROM playlist_tracks WHERE track_id = ?1",
        [from_track_id],
    )?;
    Ok(())
}

/// Automatically reconcile unprobed sources (`duration_ms <= 0`, e.g. from an
/// earlier listing-only scan) against rich peer sources on other providers
/// matching exact `(basename_ci, file_size)`. Copies metadata/cover/lyrics,
/// merges duplicate logical tracks, preserves user state, and removes orphans.
pub(crate) fn reconcile_unprobed_peer_sources(conn: &mut Connection) -> Result<usize> {
    let has_unprobed: i64 = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM track_sources WHERE COALESCE(duration_ms, 0) <= 0 AND file_size > 0)",
        [],
        |row| row.get(0),
    )?;
    if has_unprobed == 0 {
        return Ok(0);
    }

    struct PeerRow {
        track_id: String,
        provider_id: String,
        title: String,
        artists_json: String,
        album: Option<String>,
        album_artist: Option<String>,
        genre: Option<String>,
        year: Option<i32>,
        disc_no: Option<i64>,
        track_no: Option<i64>,
        container: Option<String>,
        codec: Option<String>,
        sample_rate: Option<i64>,
        bit_depth: Option<i64>,
        bitrate: Option<i64>,
        channels: Option<i64>,
        replay_gain_track_db: Option<f64>,
        replay_gain_track_peak: Option<f64>,
        replay_gain_album_db: Option<f64>,
        replay_gain_album_peak: Option<f64>,
        duration_ms: i64,
        has_embedded_cover: i64,
        has_embedded_lrc: i64,
        cover_key: Option<String>,
        embedded_lyrics: Option<String>,
        sidecar_lyrics: Option<String>,
    }

    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut peers: std::collections::HashMap<(String, i64), Vec<PeerRow>> =
        std::collections::HashMap::new();
    {
        let mut stmt = tx.prepare(
            "SELECT ts.track_id, ts.provider_id, ts.remote_path, ts.file_size, ts.title, ts.artists_json, ts.album, ts.album_artist, ts.genre, ts.year, ts.disc_no, ts.track_no, ts.container, ts.codec, ts.sample_rate, ts.bit_depth, ts.bitrate, ts.channels, ts.replay_gain_track_db, ts.replay_gain_track_peak, ts.replay_gain_album_db, ts.replay_gain_album_peak, ts.duration_ms, ts.has_embedded_cover, ts.has_embedded_lrc, ts.cover_key, sl.embedded_lyrics, sl.sidecar_lyrics FROM track_sources ts LEFT JOIN source_lyrics sl ON sl.source_id = ts.id WHERE COALESCE(ts.duration_ms, 0) > 0 AND ts.file_size > 0 ORDER BY ts.sample_rate DESC, ts.bit_depth DESC, ts.created_at ASC",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let remote_path: String = row.get(2)?;
            let file_size: i64 = row.get(3)?;
            let key = (base_name(&remote_path).to_lowercase(), file_size);
            peers.entry(key).or_default().push(PeerRow {
                track_id: row.get(0)?,
                provider_id: row.get(1)?,
                title: row.get(4)?,
                artists_json: row.get(5)?,
                album: row.get(6)?,
                album_artist: row.get(7)?,
                genre: row.get(8)?,
                year: row.get(9)?,
                disc_no: row.get(10)?,
                track_no: row.get(11)?,
                container: row.get(12)?,
                codec: row.get(13)?,
                sample_rate: row.get(14)?,
                bit_depth: row.get(15)?,
                bitrate: row.get(16)?,
                channels: row.get(17)?,
                replay_gain_track_db: row.get(18)?,
                replay_gain_track_peak: row.get(19)?,
                replay_gain_album_db: row.get(20)?,
                replay_gain_album_peak: row.get(21)?,
                duration_ms: row.get::<_, Option<i64>>(22)?.unwrap_or(0),
                has_embedded_cover: row.get(23)?,
                has_embedded_lrc: row.get(24)?,
                cover_key: row.get(25)?,
                embedded_lyrics: row.get(26)?,
                sidecar_lyrics: row.get(27)?,
            });
        }
    }

    let unprobed: Vec<(String, String, String, String, i64)> = {
        let mut stmt = tx.prepare(
            "SELECT id, track_id, provider_id, remote_path, file_size FROM track_sources WHERE COALESCE(duration_ms, 0) <= 0 AND file_size > 0",
        )?;
        let items = stmt
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        items
    };

    let now = now_ms();
    let mut reconciled = 0usize;
    let mut affected_tracks: HashSet<String> = HashSet::new();

    for (source_id, source_track_id, provider_id, remote_path, file_size) in unprobed {
        let key = (base_name(&remote_path).to_lowercase(), file_size);
        let Some(peer) = peers
            .get(&key)
            .and_then(|list| list.iter().find(|p| p.provider_id != provider_id))
        else {
            continue;
        };
        tx.execute(
            "UPDATE track_sources SET track_id = ?2, title = ?3, artists_json = ?4, album = ?5, album_artist = ?6, genre = ?7, year = ?8, disc_no = ?9, track_no = ?10, container = ?11, codec = ?12, sample_rate = ?13, bit_depth = ?14, bitrate = ?15, channels = ?16, replay_gain_track_db = ?17, replay_gain_track_peak = ?18, replay_gain_album_db = ?19, replay_gain_album_peak = ?20, duration_ms = ?21, has_embedded_cover = ?22, has_embedded_lrc = ?23, cover_key = ?24, updated_at = ?25 WHERE id = ?1",
            params![
                source_id,
                peer.track_id,
                peer.title,
                peer.artists_json,
                peer.album,
                peer.album_artist,
                peer.genre,
                peer.year,
                peer.disc_no,
                peer.track_no,
                peer.container,
                peer.codec,
                peer.sample_rate,
                peer.bit_depth,
                peer.bitrate,
                peer.channels,
                peer.replay_gain_track_db,
                peer.replay_gain_track_peak,
                peer.replay_gain_album_db,
                peer.replay_gain_album_peak,
                peer.duration_ms,
                peer.has_embedded_cover,
                peer.has_embedded_lrc,
                peer.cover_key,
                now,
            ],
        )?;
        if peer.embedded_lyrics.is_some() || peer.sidecar_lyrics.is_some() {
            tx.execute(
                "INSERT INTO source_lyrics (source_id, embedded_lyrics, sidecar_lyrics, provider_lyrics, updated_at) VALUES (?1, ?2, ?3, NULL, ?4) ON CONFLICT(source_id) DO UPDATE SET embedded_lyrics = COALESCE(NULLIF(source_lyrics.embedded_lyrics, ''), excluded.embedded_lyrics), sidecar_lyrics = COALESCE(NULLIF(source_lyrics.sidecar_lyrics, ''), excluded.sidecar_lyrics), updated_at = excluded.updated_at",
                params![source_id, peer.embedded_lyrics, peer.sidecar_lyrics, now],
            )?;
        }
        if source_track_id != peer.track_id {
            merge_track_user_state(&tx, &source_track_id, &peer.track_id)?;
            affected_tracks.insert(source_track_id);
        }
        affected_tracks.insert(peer.track_id.clone());
        reconciled += 1;
    }

    if reconciled > 0 {
        for tid in affected_tracks {
            refresh_track(&tx, &tid, now)?;
        }
        cleanup_orphan_tracks(&tx)?;
    }
    tx.commit()?;
    Ok(reconciled)
}

/// Conservative fingerprint comparison: size must match; any comparable
/// mtime/etag pair must match; at least one pair must be comparable.
fn fingerprint_matches(
    existing: &ExistingSource,
    file_size: i64,
    mtime_ms: Option<i64>,
    etag: Option<&str>,
) -> bool {
    if existing.file_size != file_size {
        return false;
    }
    let mtime_cmp = match (existing.mtime_ms, mtime_ms) {
        (Some(a), Some(b)) => Some(a == b),
        _ => None,
    };
    let etag_cmp = match (existing.etag.as_deref(), etag) {
        (Some(a), Some(b)) if !a.is_empty() && !b.is_empty() => Some(a == b),
        _ => None,
    };
    !matches!(
        (mtime_cmp, etag_cmp),
        (Some(false), _) | (_, Some(false)) | (None, None)
    )
}

fn fingerprint_value(file_size: i64, mtime_ms: Option<i64>, etag: Option<&str>) -> String {
    let raw = format!(
        "{}|{}|{}",
        file_size,
        mtime_ms.map(|v| v.to_string()).unwrap_or_default(),
        etag.unwrap_or("")
    );
    sha256_hex(raw.as_bytes())
}

fn insert_staged(
    conn: &Connection,
    run_id: &str,
    entry: &ParsedScanEntry,
    action: &str,
) -> Result<()> {
    let (metadata_json, sidecar_lrc) = if action == "touch" {
        ("{}".to_string(), None)
    } else {
        (
            serde_json::to_string(&entry.metadata)?,
            normalize_lyrics(entry.sidecar_lrc.clone()),
        )
    };
    let fingerprint = fingerprint_value(entry.file_size, entry.mtime_ms, entry.etag.as_deref());
    conn.execute(
        "INSERT INTO scan_entries (run_id, remote_key, remote_path, file_size, mtime_ms, etag, metadata_json, sidecar_lrc, action, content_fingerprint) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) ON CONFLICT(run_id, remote_key) DO UPDATE SET remote_path = excluded.remote_path, file_size = excluded.file_size, mtime_ms = excluded.mtime_ms, etag = excluded.etag, metadata_json = excluded.metadata_json, sidecar_lrc = excluded.sidecar_lrc, action = excluded.action, content_fingerprint = excluded.content_fingerprint",
        params![
            run_id,
            entry.remote_key,
            entry.remote_path,
            entry.file_size,
            entry.mtime_ms,
            entry.etag,
            metadata_json,
            sidecar_lrc,
            action,
            fingerprint,
        ],
    )?;
    Ok(())
}

fn staged_counts(conn: &Connection, run_id: &str) -> Result<(u64, u64, u64)> {
    let total: i64 = conn.query_row(
        "SELECT COUNT(*) FROM scan_entries WHERE run_id = ?1",
        [run_id],
        |row| row.get(0),
    )?;
    let upserts: i64 = conn.query_row(
        "SELECT COUNT(*) FROM scan_entries WHERE run_id = ?1 AND action = 'upsert'",
        [run_id],
        |row| row.get(0),
    )?;
    let touches: i64 = conn.query_row(
        "SELECT COUNT(*) FROM scan_entries WHERE run_id = ?1 AND action = 'touch'",
        [run_id],
        |row| row.get(0),
    )?;
    Ok((total as u64, upserts as u64, touches as u64))
}

fn update_run_counts(
    conn: &Connection,
    run_id: &str,
    listed: u64,
    changed: u64,
    skipped: u64,
) -> Result<()> {
    conn.execute(
        "UPDATE scan_runs SET listed = ?2, changed = ?3, skipped = ?4 WHERE id = ?1",
        params![run_id, listed as i64, changed as i64, skipped as i64],
    )?;
    Ok(())
}

fn load_staged_entries(conn: &Connection, run_id: &str) -> Result<Vec<StagedEntry>> {
    let mut stmt = conn.prepare(
        "SELECT remote_key, remote_path, file_size, mtime_ms, etag, metadata_json, sidecar_lrc, action, content_fingerprint FROM scan_entries WHERE run_id = ?1 ORDER BY action DESC, remote_key",
    )?;
    let mapped = stmt.query_map([run_id], |row| {
        Ok(StagedEntry {
            remote_key: row.get(0)?,
            remote_path: row.get(1)?,
            file_size: row.get(2)?,
            mtime_ms: row.get(3)?,
            etag: row.get(4)?,
            metadata_json: row.get(5)?,
            sidecar_lrc: row.get(6)?,
            action: row.get(7)?,
            fingerprint: row.get(8)?,
        })
    })?;
    let mut entries = Vec::new();
    for row in mapped {
        entries.push(row?);
    }
    Ok(entries)
}

fn find_logical_track(
    conn: &Connection,
    identity_title: &str,
    identity_artists_value: &str,
    identity_album: &str,
    duration_ms: i64,
) -> Result<Option<String>> {
    let mut stmt = conn.prepare(
        "SELECT t.id, t.duration_ms FROM tracks t WHERE t.identity_title = ?1 AND t.identity_artists = ?2 AND t.identity_album = ?3 ORDER BY t.added_at, t.id",
    )?;
    let mapped = stmt.query_map(
        params![identity_title, identity_artists_value, identity_album],
        |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
    )?;
    let mut candidates = Vec::new();
    for row in mapped {
        candidates.push(row?);
    }
    for (track_id, existing_duration) in candidates {
        if duration_within_tolerance(existing_duration, duration_ms) {
            return Ok(Some(track_id));
        }
    }
    Ok(None)
}

pub(crate) struct SourceWrite<'a> {
    pub(crate) source_id: &'a str,
    pub(crate) track_id: &'a str,
    pub(crate) provider_id: &'a str,
    pub(crate) remote_key: &'a str,
    pub(crate) remote_path: &'a str,
    pub(crate) file_size: i64,
    pub(crate) mtime_ms: Option<i64>,
    pub(crate) etag: Option<&'a str>,
    pub(crate) title: &'a str,
    pub(crate) artists_json: &'a str,
    pub(crate) album: Option<&'a str>,
    pub(crate) album_artist: Option<&'a str>,
    pub(crate) genre: Option<&'a str>,
    pub(crate) year: Option<i32>,
    pub(crate) disc_no: Option<u32>,
    pub(crate) track_no: Option<u32>,
    pub(crate) container: Option<&'a str>,
    pub(crate) codec: Option<&'a str>,
    pub(crate) sample_rate: Option<i64>,
    pub(crate) bit_depth: Option<i64>,
    pub(crate) bitrate: Option<i64>,
    pub(crate) channels: Option<i64>,
    pub(crate) replay_gain_track_db: Option<f64>,
    pub(crate) replay_gain_track_peak: Option<f64>,
    pub(crate) replay_gain_album_db: Option<f64>,
    pub(crate) replay_gain_album_peak: Option<f64>,
    pub(crate) duration_ms: Option<i64>,
    pub(crate) has_embedded_cover: bool,
    pub(crate) has_embedded_lrc: bool,
    pub(crate) cover_key: Option<&'a str>,
    pub(crate) last_seen_gen: i64,
    pub(crate) fingerprint: &'a str,
    pub(crate) now: i64,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn upsert_source_row(conn: &Connection, w: SourceWrite<'_>) -> Result<()> {
    conn.execute(
        "INSERT INTO track_sources (id, track_id, provider_id, remote_key, remote_path, file_size, mtime_ms, etag, title, artists_json, album, album_artist, genre, year, disc_no, track_no, container, codec, sample_rate, bit_depth, bitrate, channels, replay_gain_track_db, replay_gain_track_peak, replay_gain_album_db, replay_gain_album_peak, duration_ms, has_embedded_cover, has_embedded_lrc, cover_key, online, last_seen_gen, fingerprint, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, 1, ?31, ?32, ?33, ?33) ON CONFLICT(provider_id, remote_key) DO UPDATE SET track_id = excluded.track_id, remote_path = excluded.remote_path, file_size = excluded.file_size, mtime_ms = excluded.mtime_ms, etag = excluded.etag, title = excluded.title, artists_json = excluded.artists_json, album = excluded.album, album_artist = excluded.album_artist, genre = excluded.genre, year = excluded.year, disc_no = excluded.disc_no, track_no = excluded.track_no, container = excluded.container, codec = excluded.codec, sample_rate = excluded.sample_rate, bit_depth = excluded.bit_depth, bitrate = excluded.bitrate, channels = excluded.channels, replay_gain_track_db = excluded.replay_gain_track_db, replay_gain_track_peak = excluded.replay_gain_track_peak, replay_gain_album_db = excluded.replay_gain_album_db, replay_gain_album_peak = excluded.replay_gain_album_peak, duration_ms = excluded.duration_ms, has_embedded_cover = excluded.has_embedded_cover, has_embedded_lrc = excluded.has_embedded_lrc, cover_key = excluded.cover_key, online = 1, last_seen_gen = excluded.last_seen_gen, fingerprint = excluded.fingerprint, updated_at = excluded.updated_at",
        params![
            w.source_id,
            w.track_id,
            w.provider_id,
            w.remote_key,
            w.remote_path,
            w.file_size,
            w.mtime_ms,
            w.etag,
            w.title,
            w.artists_json,
            w.album,
            w.album_artist,
            w.genre,
            w.year,
            w.disc_no.map(i64::from),
            w.track_no.map(i64::from),
            w.container,
            w.codec,
            w.sample_rate,
            w.bit_depth,
            w.bitrate,
            w.channels,
            w.replay_gain_track_db,
            w.replay_gain_track_peak,
            w.replay_gain_album_db,
            w.replay_gain_album_peak,
            w.duration_ms,
            w.has_embedded_cover as i64,
            w.has_embedded_lrc as i64,
            w.cover_key,
            w.last_seen_gen,
            w.fingerprint,
            w.now,
        ],
    )?;
    Ok(())
}

fn normalize_lyrics(value: Option<String>) -> Option<String> {
    value.and_then(|raw| {
        let trimmed = raw.trim_start_matches('\u{feff}');
        if trimmed.trim().is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

fn title_from_path(path: &str) -> String {
    let name = base_name(path);
    let stem = match name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => stem,
        _ => name.as_str(),
    };
    let trimmed = stem.trim();
    if trimmed.is_empty() {
        "Unknown".to_string()
    } else {
        trimmed.to_string()
    }
}

fn is_ignored_system_dir(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "system volume information"
            | "$recycle.bin"
            | "#recycle"
            | "@eadir"
            | ".trash"
            | ".trash-1000"
            | ".spotlight-v100"
            | ".fseventsd"
    )
}

#[allow(dead_code)]
fn _has_sidecar(conn: &Connection, source_id: &str) -> Result<bool> {
    has_sidecar_lyrics(conn, source_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sonora_core::{ProviderCategory, ProviderSubtype, ProviderUpsert};

    #[test]
    fn scan_local_ignores_nas_and_os_system_recycle_dirs() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test_tmp")
            .join(format!("scan-sysdir-{}", new_id()));
        std::fs::create_dir_all(base.join("#recycle")).unwrap();
        std::fs::create_dir_all(base.join("@eaDir")).unwrap();
        std::fs::write(base.join("#recycle/corrupt.wav"), b"not audio").unwrap();
        std::fs::write(base.join("@eaDir/corrupt.wav"), b"not audio").unwrap();

        let mut wav = Vec::with_capacity(48);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(40u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&(16u32).to_le_bytes());
        wav.extend_from_slice(&(1u16).to_le_bytes());
        wav.extend_from_slice(&(2u16).to_le_bytes());
        wav.extend_from_slice(&(44_100u32).to_le_bytes());
        wav.extend_from_slice(&(176_400u32).to_le_bytes());
        wav.extend_from_slice(&(4u16).to_le_bytes());
        wav.extend_from_slice(&(16u16).to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(4u32).to_le_bytes());
        wav.extend_from_slice(&[0u8; 4]);
        std::fs::write(base.join("good.wav"), &wav).unwrap();

        let lib = Library::open(base.join("lib.sqlite")).unwrap();
        let provider = lib
            .create_provider(&ProviderUpsert {
                id: None,
                category: ProviderCategory::Local,
                subtype: ProviderSubtype::Local,
                display_name: "Local Fixture".into(),
                config: std::collections::BTreeMap::from([(
                    "path".into(),
                    serde_json::Value::String(base.to_string_lossy().into_owned()),
                )]),
                enabled: true,
                priority: 1,
                secrets: None,
            })
            .unwrap();
        let req = ScanRequest {
            provider_id: provider.id,
            mode: ScanMode::Incremental,
            folder: None,
            reread_tags: false,
        };
        let cancel = AtomicBool::new(false);
        let outcome = lib.scan_local(&req, &cancel, None).unwrap();
        assert_eq!(outcome.state, "committed");
        assert_eq!(outcome.added, 1);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn reconcile_unprobed_peer_sources_merges_duplicates_and_copies_metadata() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test_tmp")
            .join(format!("reconcile-peer-{}", new_id()));
        std::fs::create_dir_all(&base).unwrap();
        let db_path = base.join("lib.sqlite");
        {
            let lib = Library::open(&db_path).unwrap();
            let nas = lib
                .create_provider(&ProviderUpsert {
                    id: None,
                    category: ProviderCategory::Nas,
                    subtype: ProviderSubtype::WebdavNas,
                    display_name: "NAS".into(),
                    config: Default::default(),
                    enabled: true,
                    priority: 20,
                    secrets: None,
                })
                .unwrap();
            let pan115 = lib
                .create_provider(&ProviderUpsert {
                    id: None,
                    category: ProviderCategory::Cloud,
                    subtype: ProviderSubtype::Pan115,
                    display_name: "115".into(),
                    config: Default::default(),
                    enabled: true,
                    priority: 10,
                    secrets: None,
                })
                .unwrap();

            let nas_run = lib
                .begin_scan(&ScanRequest {
                    provider_id: nas.id.clone(),
                    mode: ScanMode::Incremental,
                    folder: None,
                    reread_tags: false,
                })
                .unwrap();
            lib.stage_parsed_entries(
                &nas_run.id,
                &[ParsedScanEntry {
                    remote_key: "/QQ音乐/G_E_M_ 邓紫棋 - 11.flac".into(),
                    remote_path: "/QQ音乐/G_E_M_ 邓紫棋 - 11.flac".into(),
                    file_size: 34_000_000,
                    mtime_ms: Some(1_000),
                    etag: None,
                    metadata: sonora_core::MediaMetadata {
                        title: "11".into(),
                        artists: vec!["G.E.M.邓紫棋".into()],
                        album: Some("T.I.M.E.".into()),
                        duration_ms: 228_000,
                        codec: Some("flac".into()),
                        sample_rate: Some(48_000),
                        bit_depth: Some(24),
                        channels: Some(2),
                        has_embedded_cover: true,
                        cover_bytes: Some(vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4]),
                        cover_mime: Some("image/jpeg".into()),
                        has_embedded_lrc: true,
                        lyrics: Some("[00:01.00]Hello".into()),
                        ..Default::default()
                    },
                    sidecar_lrc: None,
                }],
            )
            .unwrap();
            lib.commit_scan(&nas_run.id).unwrap();

            let p115_run = lib
                .begin_scan(&ScanRequest {
                    provider_id: pan115.id.clone(),
                    mode: ScanMode::Incremental,
                    folder: None,
                    reread_tags: false,
                })
                .unwrap();
            lib.stage_parsed_entries(
                &p115_run.id,
                &[ParsedScanEntry {
                    remote_key: "pick-11".into(),
                    remote_path: "/国内音乐/G_E_M_ 邓紫棋 - 11.flac".into(),
                    file_size: 34_000_000,
                    mtime_ms: Some(2_000),
                    etag: None,
                    metadata: sonora_core::MediaMetadata {
                        title: "11".into(),
                        artists: vec!["G_E_M_ 邓紫棋".into()],
                        album: None,
                        duration_ms: 0,
                        codec: Some("flac".into()),
                        ..Default::default()
                    },
                    sidecar_lrc: None,
                }],
            )
            .unwrap();
            lib.commit_scan(&p115_run.id).unwrap();

            let before = lib.list_tracks(&sonora_core::TrackQuery::default()).unwrap();
            assert_eq!(before.len(), 2);
        }

        // Reopening runs reconcile_unprobed_peer_sources automatically.
        let lib = Library::open(&db_path).unwrap();
        let after = lib.list_tracks(&sonora_core::TrackQuery::default()).unwrap();
        assert_eq!(after.len(), 1);
        let t = &after[0];
        assert_eq!(t.source_count, 2);
        assert!(t.multi_source);
        assert_eq!(t.duration_ms, 228_000);
        assert_eq!(t.title, "11");
        assert_eq!(t.album.as_deref(), Some("T.I.M.E."));
        assert!(t.cover_key.is_some());

        let detail = lib.get_track(&t.id).unwrap().unwrap();
        assert_eq!(detail.sources.len(), 2);
        for s in &detail.sources {
            assert_eq!(s.duration_ms, Some(228_000));
            assert_eq!(s.sample_rate, Some(48_000));
            assert_eq!(s.bit_depth, Some(24));
        }

        let artists = lib.list_artists(&sonora_core::BrowseQuery::default()).unwrap();
        assert_eq!(artists.len(), 1);
        assert_eq!(artists[0].name, "G.E.M.邓紫棋");

        drop(lib);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn find_peer_metadata_for_file_reuses_peer_and_merges_on_commit() {
        let lib = Library::open_in_memory().unwrap();
        let nas = lib
            .create_provider(&ProviderUpsert {
                id: None,
                category: ProviderCategory::Nas,
                subtype: ProviderSubtype::WebdavNas,
                display_name: "NAS".into(),
                config: Default::default(),
                enabled: true,
                priority: 20,
                secrets: None,
            })
            .unwrap();
        let pan115 = lib
            .create_provider(&ProviderUpsert {
                id: None,
                category: ProviderCategory::Cloud,
                subtype: ProviderSubtype::Pan115,
                display_name: "115".into(),
                config: Default::default(),
                enabled: true,
                priority: 10,
                secrets: None,
            })
            .unwrap();
        let nas_run = lib
            .begin_scan(&ScanRequest {
                provider_id: nas.id.clone(),
                mode: ScanMode::Incremental,
                folder: None,
                reread_tags: false,
            })
            .unwrap();
        lib.stage_parsed_entries(
            &nas_run.id,
            &[ParsedScanEntry {
                remote_key: "/QQ音乐/刘德华 - 17岁.flac".into(),
                remote_path: "/QQ音乐/刘德华 - 17岁.flac".into(),
                file_size: 28_000_000,
                mtime_ms: Some(1_000),
                etag: None,
                metadata: sonora_core::MediaMetadata {
                    title: "17岁".into(),
                    artists: vec!["刘德华".into()],
                    album: Some("我们的刘德华".into()),
                    duration_ms: 242_000,
                    codec: Some("flac".into()),
                    sample_rate: Some(44_100),
                    bit_depth: Some(16),
                    channels: Some(2),
                    has_embedded_cover: true,
                    cover_bytes: Some(vec![0xFF, 0xD8, 0xFF, 0xE0, 5, 6, 7, 8]),
                    cover_mime: Some("image/jpeg".into()),
                    ..Default::default()
                },
                sidecar_lrc: None,
            }],
        )
        .unwrap();
        lib.commit_scan(&nas_run.id).unwrap();

        let (peer_meta, peer_lrc) = lib
            .find_peer_metadata_for_file(&pan115.id, "刘德华 - 17岁.flac", 28_000_000)
            .unwrap()
            .expect("peer metadata found");
        assert_eq!(peer_meta.duration_ms, 242_000);
        assert_eq!(peer_meta.album.as_deref(), Some("我们的刘德华"));

        let p115_run = lib
            .begin_scan(&ScanRequest {
                provider_id: pan115.id.clone(),
                mode: ScanMode::Incremental,
                folder: None,
                reread_tags: false,
            })
            .unwrap();
        lib.stage_parsed_entries(
            &p115_run.id,
            &[ParsedScanEntry {
                remote_key: "pick-17".into(),
                remote_path: "/国内音乐/刘德华 - 17岁.flac".into(),
                file_size: 28_000_000,
                mtime_ms: Some(2_000),
                etag: None,
                metadata: peer_meta,
                sidecar_lrc: peer_lrc,
            }],
        )
        .unwrap();
        lib.commit_scan(&p115_run.id).unwrap();

        let tracks = lib.list_tracks(&sonora_core::TrackQuery::default()).unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].source_count, 2);
        assert!(tracks[0].multi_source);
        assert!(tracks[0].cover_key.is_some());
    }
}
