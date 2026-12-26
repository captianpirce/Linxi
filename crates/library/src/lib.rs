//! Sonora's local music library: SQLite persistence, lofty tagging, staged
//! scans, logical-track aggregation, lyrics, playlists and snapshots.
//!
//! All blocking calls take `&self`; the SQLite connection is protected by a
//! mutex and poison is recovered rather than propagated as a panic.

mod db;
mod error;
mod lrc;
mod model;
mod playlists;
mod query;
mod rows;
mod scan;
mod snapshot;
pub mod tags;

pub use db::{normalize_remote_key, normalize_remote_path, path_in_scope};
pub use error::{LibraryError, Result};
pub use lrc::{parse_lrc, parse_timestamp};
pub use playlists::SyncedPlaylist;
pub use model::{
    Artwork, ImportSummary, LibrarySnapshot, ProviderDirectory, ProviderDirectoryInput,
    ScanOutcome, ScanProgress, SnapshotArtwork, SnapshotPlaylist, SnapshotPlaylistEntry,
    SnapshotSource, SnapshotTrack, StageOutcome, TrackFilterScope, TrackTagUpdate,
};
pub use scan::RemoteStageOptions;
pub use snapshot::SNAPSHOT_SCHEMA_VERSION;
pub use tags::{
    find_sidecar_lrc, read_media_metadata, read_media_metadata_from_reader, read_sidecar_lrc,
    repair_mojibake, split_artists,
};

use crate::db::{artwork_file_path, cleanup_orphan_tracks, refresh_track};
use crate::model::{category_str, online_str, scan_mode_str, subtype_str};
use crate::rows::{provider_from_row, scan_run_from_row, PROVIDER_COLUMNS, SCAN_RUN_COLUMNS};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior};
use sonora_core::{
    new_id, now_ms, OnlineState, ProviderConfig, ProviderUpsert, ScanRequest, ScanRun,
};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::Duration;

/// Current SQLite schema version.
pub const SCHEMA_VERSION: u32 = 1;

const MIGRATION_V1: &str = include_str!("../migrations/0001_init.sql");

pub(crate) struct ReadPool {
    conns: Vec<Mutex<Connection>>,
    next: AtomicUsize,
}

impl ReadPool {
    fn open(path: &Path, size: usize) -> Vec<Mutex<Connection>> {
        let mut out = Vec::with_capacity(size);
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        for _ in 0..size {
            if let Ok(conn) = Connection::open_with_flags(path, flags) {
                let _ = conn.busy_timeout(Duration::from_secs(5));
                let _ = conn.execute_batch("PRAGMA query_only = ON; PRAGMA temp_store = MEMORY;");
                out.push(Mutex::new(conn));
            }
        }
        out
    }

    fn lock(&self) -> Option<MutexGuard<'_, Connection>> {
        if self.conns.is_empty() {
            return None;
        }
        let start = self.next.fetch_add(1, Ordering::Relaxed);
        for offset in 0..self.conns.len() {
            let idx = (start + offset) % self.conns.len();
            if let Ok(guard) = self.conns[idx].try_lock() {
                return Some(guard);
            }
        }
        let idx = start % self.conns.len();
        Some(
            self.conns[idx]
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    }
}

pub(crate) struct Inner {
    pub(crate) conn: Mutex<Connection>,
    pub(crate) read_pool: Option<ReadPool>,
    pub(crate) artwork_dir: RwLock<Option<PathBuf>>,
}

/// Thread-safe, cloneable handle to the library database.
#[derive(Clone)]
pub struct Library {
    pub(crate) inner: Arc<Inner>,
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Library").finish_non_exhaustive()
    }
}

impl Library {
    /// Open (or create) a SQLite library file. Parent directories are created.
    /// WAL, foreign keys and a busy timeout are enabled before migration.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let mut conn = Connection::open(path)?;
        configure_connection(&conn)?;
        migrate(&mut conn)?;
        recover_interrupted_runs(&conn)?;
        let _ = repair_existing_mojibake(&mut conn)?;
        let _ = scan::reconcile_unprobed_peer_sources(&mut conn)?;
        let readers = ReadPool::open(path, 3);
        let read_pool = if readers.is_empty() {
            None
        } else {
            Some(ReadPool {
                conns: readers,
                next: AtomicUsize::new(0),
            })
        };
        Ok(Self {
            inner: Arc::new(Inner {
                conn: Mutex::new(conn),
                read_pool,
                artwork_dir: RwLock::new(None),
            }),
        })
    }

    /// Open a database and write content-addressed cover files to
    /// `artwork_dir`. Artwork bytes are always stored in SQLite as well.
    pub fn open_with_artwork(
        path: impl AsRef<Path>,
        artwork_dir: impl AsRef<Path>,
    ) -> Result<Self> {
        let library = Self::open(path)?;
        std::fs::create_dir_all(artwork_dir.as_ref())?;
        library.set_artwork_dir(Some(artwork_dir.as_ref().to_path_buf()));
        Ok(library)
    }

    /// Open an in-memory database (useful for tests and ephemeral sessions).
    pub fn open_in_memory() -> Result<Self> {
        let mut conn = Connection::open_in_memory()?;
        configure_connection(&conn)?;
        migrate(&mut conn)?;
        recover_interrupted_runs(&conn)?;
        Ok(Self {
            inner: Arc::new(Inner {
                conn: Mutex::new(conn),
                read_pool: None,
                artwork_dir: RwLock::new(None),
            }),
        })
    }

    /// Configure or disable the hashed artwork directory.
    pub fn set_artwork_dir(&self, directory: Option<PathBuf>) {
        let mut guard = self.write_artwork_dir();
        *guard = directory;
    }

    pub fn artwork_dir(&self) -> Option<PathBuf> {
        self.read_artwork_dir().clone()
    }

    pub(crate) fn lock_conn(&self) -> MutexGuard<'_, Connection> {
        self.inner
            .conn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Acquire a read-only WAL connection from the pool when available, so
    /// UI queries, lyrics, covers & search never block behind scan writes.
    pub(crate) fn lock_read_conn(&self) -> MutexGuard<'_, Connection> {
        if let Some(pool) = &self.inner.read_pool {
            if let Some(guard) = pool.lock() {
                return guard;
            }
        }
        self.lock_conn()
    }

    pub(crate) fn read_artwork_dir(&self) -> std::sync::RwLockReadGuard<'_, Option<PathBuf>> {
        self.inner
            .artwork_dir
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn write_artwork_dir(&self) -> std::sync::RwLockWriteGuard<'_, Option<PathBuf>> {
        self.inner
            .artwork_dir
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    // ---------------------------------------------------------------------
    // Providers
    // ---------------------------------------------------------------------

    pub fn list_providers(&self) -> Result<Vec<ProviderConfig>> {
        let conn = self.lock_read_conn();
        list_providers_conn(&conn, false)
    }

    /// Providers with `enabled = 1`, ordered by descending priority.
    pub fn list_enabled_providers(&self) -> Result<Vec<ProviderConfig>> {
        let conn = self.lock_read_conn();
        list_providers_conn(&conn, true)
    }

    pub fn get_provider(&self, id: &str) -> Result<ProviderConfig> {
        let conn = self.lock_read_conn();
        provider_by_id(&conn, id)
    }

    pub fn create_provider(&self, input: &ProviderUpsert) -> Result<ProviderConfig> {
        let name = validated_display_name(&input.display_name)?;
        let mut conn = self.lock_conn();
        let tx = conn.transaction()?;
        let id = match &input.id {
            Some(id) if !id.trim().is_empty() => id.clone(),
            _ => new_id(),
        };
        if provider_exists(&tx, &id)? {
            return Err(LibraryError::InvalidInput(format!(
                "provider id already exists: {id}"
            )));
        }
        let now = now_ms();
        let config_json = serde_json::to_string(&input.config)?;
        let has_credentials = input
            .secrets
            .as_ref()
            .map(|secrets| secrets.credential_ref.is_some() || !secrets.values.is_empty())
            .unwrap_or(false);
        let online_state = if input.enabled {
            OnlineState::Unknown
        } else {
            OnlineState::Disabled
        };
        tx.execute(
            "INSERT INTO providers (id, category, subtype, display_name, config_json, enabled, online_state, last_check_at, last_error_code, priority, has_credentials, committed_scan_gen, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, NULL, ?8, ?9, 0, ?10, ?10)",
            params![
                id,
                category_str(input.category),
                subtype_str(input.subtype),
                name,
                config_json,
                input.enabled as i64,
                online_str(online_state),
                input.priority,
                has_credentials as i64,
                now,
            ],
        )?;
        let provider = provider_by_id(&tx, &id)?;
        tx.commit()?;
        Ok(provider)
    }

    /// Update a provider's public configuration. `input.id`, when present,
    /// must match `id`. Secrets are represented only by `has_credentials`;
    /// secret values are never persisted here.
    pub fn update_provider(&self, id: &str, input: &ProviderUpsert) -> Result<ProviderConfig> {
        if let Some(input_id) = &input.id {
            if input_id != id {
                return Err(LibraryError::InvalidInput(
                    "provider id in body does not match path id".to_string(),
                ));
            }
        }
        let name = validated_display_name(&input.display_name)?;
        let mut conn = self.lock_conn();
        let tx = conn.transaction()?;
        let existing = provider_by_id(&tx, id)?;
        let now = now_ms();
        let config_json = serde_json::to_string(&input.config)?;
        let has_credentials = match &input.secrets {
            Some(secrets) => secrets.credential_ref.is_some() || !secrets.values.is_empty(),
            None => existing.has_credentials,
        };
        let online_state = if !input.enabled {
            OnlineState::Disabled
        } else if existing.online_state == OnlineState::Disabled {
            OnlineState::Unknown
        } else {
            existing.online_state
        };
        tx.execute(
            "UPDATE providers SET category = ?2, subtype = ?3, display_name = ?4, config_json = ?5, enabled = ?6, online_state = ?7, priority = ?8, has_credentials = ?9, updated_at = ?10 WHERE id = ?1",
            params![
                id,
                category_str(input.category),
                subtype_str(input.subtype),
                name,
                config_json,
                input.enabled as i64,
                online_str(online_state),
                input.priority,
                has_credentials as i64,
                now,
            ],
        )?;
        if !input.enabled {
            tx.execute(
                "UPDATE track_sources SET online = 0 WHERE provider_id = ?1",
                [id],
            )?;
            refresh_tracks_for_provider(&tx, id, now)?;
        }
        let provider = provider_by_id(&tx, id)?;
        tx.commit()?;
        Ok(provider)
    }

    /// Delete a provider and its sources; refresh surviving multi-source
    /// tracks so counts/metadata stay accurate, and remove tracks left
    /// without any source (including their playlist entries).
    pub fn delete_provider(&self, id: &str) -> Result<()> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction()?;
        let affected_tracks: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT DISTINCT track_id FROM track_sources WHERE provider_id = ?1",
            )?;
            let rows = stmt
                .query_map([id], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        };
        let changed = tx.execute("DELETE FROM providers WHERE id = ?1", [id])?;
        if changed == 0 {
            return Err(LibraryError::NotFound(format!("provider {id}")));
        }
        let now = now_ms();
        for tid in affected_tracks {
            refresh_track(&tx, &tid, now)?;
        }
        cleanup_orphan_tracks(&tx)?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_provider_enabled(&self, id: &str, enabled: bool) -> Result<ProviderConfig> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction()?;
        let existing = provider_by_id(&tx, id)?;
        let now = now_ms();
        let state = if enabled {
            if existing.online_state == OnlineState::Disabled {
                OnlineState::Unknown
            } else {
                existing.online_state
            }
        } else {
            OnlineState::Disabled
        };
        tx.execute(
            "UPDATE providers SET enabled = ?2, online_state = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, enabled as i64, online_str(state), now],
        )?;
        if !enabled {
            tx.execute(
                "UPDATE track_sources SET online = 0 WHERE provider_id = ?1",
                [id],
            )?;
            refresh_tracks_for_provider(&tx, id, now)?;
        }
        let provider = provider_by_id(&tx, id)?;
        tx.commit()?;
        Ok(provider)
    }

    /// Update health and last-check metadata. `Online` marks the provider's
    /// sources online; `Offline`/`AuthRequired`/`Disabled` mark them offline
    /// and recompute preferred sources; `Degraded`/`Unknown` keep flags.
    pub fn update_provider_health(
        &self,
        id: &str,
        state: OnlineState,
        error_code: Option<&str>,
    ) -> Result<ProviderConfig> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction()?;
        let existing = provider_by_id(&tx, id)?;
        let effective = if !existing.enabled {
            OnlineState::Disabled
        } else {
            state
        };
        let now = now_ms();
        let error_code = if effective == OnlineState::Online {
            None
        } else {
            error_code
                .map(str::to_string)
                .or(existing.last_error_code.clone())
        };
        tx.execute(
            "UPDATE providers SET online_state = ?2, last_check_at = ?3, last_error_code = ?4, updated_at = ?3 WHERE id = ?1",
            params![id, online_str(effective), now, error_code],
        )?;
        match effective {
            OnlineState::Online => {
                tx.execute(
                    "UPDATE track_sources SET online = 1 WHERE provider_id = ?1",
                    [id],
                )?;
                refresh_tracks_for_provider(&tx, id, now)?;
            }
            OnlineState::Offline | OnlineState::AuthRequired | OnlineState::Disabled => {
                tx.execute(
                    "UPDATE track_sources SET online = 0 WHERE provider_id = ?1",
                    [id],
                )?;
                refresh_tracks_for_provider(&tx, id, now)?;
            }
            OnlineState::Degraded | OnlineState::Unknown => {}
        }
        let provider = provider_by_id(&tx, id)?;
        tx.commit()?;
        Ok(provider)
    }

    /// Advance or confirm the committed generation monotonically. Normal scans
    /// update this through `commit_scan`; this method is for controlled
    /// imports/recovery and rejects any regression below the current value.
    pub fn set_provider_generation(&self, id: &str, generation: i64) -> Result<ProviderConfig> {
        if generation < 0 {
            return Err(LibraryError::InvalidInput(
                "generation must be non-negative".to_string(),
            ));
        }
        let conn = self.lock_conn();
        let existing = provider_by_id(&conn, id)?;
        if generation < existing.committed_scan_gen {
            return Err(LibraryError::InvalidInput(format!(
                "generation regression: {} < {}",
                generation, existing.committed_scan_gen
            )));
        }
        conn.execute(
            "UPDATE providers SET committed_scan_gen = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, generation, now_ms()],
        )?;
        provider_by_id(&conn, id)
    }

    pub fn get_scan_run(&self, id: &str) -> Result<Option<ScanRun>> {
        let conn = self.lock_read_conn();
        let sql = format!("SELECT {SCAN_RUN_COLUMNS} FROM scan_runs WHERE id = ?1");
        Ok(conn.query_row(&sql, [id], scan_run_from_row).optional()?)
    }

    /// List scan runs newest-first, optionally filtered by provider.
    pub fn list_scan_runs(&self, provider_id: Option<&str>) -> Result<Vec<ScanRun>> {
        let conn = self.lock_read_conn();
        let sql = format!(
            "SELECT {SCAN_RUN_COLUMNS} FROM scan_runs WHERE (?1 IS NULL OR provider_id = ?1) ORDER BY started_at DESC, generation DESC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mapped = stmt.query_map([provider_id], scan_run_from_row)?;
        let mut runs = Vec::new();
        for run in mapped {
            runs.push(run?);
        }
        Ok(runs)
    }

    pub fn list_provider_directories(&self, provider_id: &str) -> Result<Vec<ProviderDirectory>> {
        let conn = self.lock_read_conn();
        let mut stmt = conn.prepare(
            "SELECT provider_id, remote_key, remote_path, parent_path, name, last_seen_gen, updated_at FROM provider_directories WHERE provider_id = ?1 ORDER BY remote_path",
        )?;
        let mapped = stmt.query_map([provider_id], |row| {
            Ok(ProviderDirectory {
                provider_id: row.get(0)?,
                remote_key: row.get(1)?,
                remote_path: row.get(2)?,
                parent_path: row.get(3)?,
                name: row.get(4)?,
                last_seen_gen: row.get(5)?,
                updated_at: row.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for row in mapped {
            out.push(row?);
        }
        Ok(out)
    }

    /// Replace the cached directory listing for a remote provider at its
    /// current committed generation.
    pub fn set_provider_directories(
        &self,
        provider_id: &str,
        directories: &[ProviderDirectoryInput],
    ) -> Result<()> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction()?;
        let provider = provider_by_id(&tx, provider_id)?;
        let now = now_ms();
        tx.execute(
            "DELETE FROM provider_directories WHERE provider_id = ?1",
            [provider_id],
        )?;
        for directory in directories {
            let remote_path = normalize_remote_path(&directory.remote_path);
            let remote_key = normalize_remote_key(&directory.remote_key);
            let parent_path = normalize_remote_path(&directory.parent_path);
            let name = if directory.name.trim().is_empty() {
                db::base_name(&remote_path)
            } else {
                directory.name.trim().to_string()
            };
            tx.execute(
                "INSERT INTO provider_directories (provider_id, remote_key, remote_path, parent_path, name, last_seen_gen, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![provider_id, remote_key, remote_path, parent_path, name, provider.committed_scan_gen, now],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    // ---------------------------------------------------------------------
    // Artwork
    // ---------------------------------------------------------------------

    pub fn artwork_bytes(&self, cover_key: &str) -> Result<Option<Artwork>> {
        let conn = self.lock_read_conn();
        let row = conn
            .query_row(
                "SELECT cover_key, mime, bytes FROM artwork WHERE cover_key = ?1",
                [cover_key],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Vec<u8>>(2)?,
                    ))
                },
            )
            .optional()?;
        drop(conn);
        let Some((cover_key, mime, bytes)) = row else {
            return Ok(None);
        };
        let path = self
            .read_artwork_dir()
            .as_ref()
            .map(|dir| artwork_file_path(dir, &cover_key, &mime))
            .filter(|path| path.is_file());
        Ok(Some(Artwork {
            cover_key,
            mime,
            bytes,
            path,
        }))
    }

    /// Return the hashed on-disk artwork path when an artwork directory is
    /// configured and the file exists. Use `artwork_bytes` for the bytes.
    pub fn artwork_path(&self, cover_key: &str) -> Option<PathBuf> {
        let dir = self.read_artwork_dir().clone()?;
        let conn = self.lock_conn();
        let mime: Option<String> = conn
            .query_row(
                "SELECT mime FROM artwork WHERE cover_key = ?1",
                [cover_key],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten();
        let path = artwork_file_path(&dir, cover_key, mime.as_deref()?);
        path.is_file().then_some(path)
    }

    pub fn track_artwork(&self, track_id: &str) -> Result<Option<Artwork>> {
        let cover_key: Option<Option<String>> = {
            let conn = self.lock_read_conn();
            conn.query_row(
                "SELECT cover_key FROM tracks WHERE id = ?1",
                [track_id],
                |row| row.get(0),
            )
            .optional()?
        };
        match cover_key.flatten() {
            Some(key) => self.artwork_bytes(&key),
            None => Ok(None),
        }
    }

    /// Repair any legacy GBK/Shift-JIS mojibake already stored in SQLite
    /// metadata/lyrics rows and merge duplicate repaired artists.
    pub fn repair_mojibake_records(&self) -> Result<usize> {
        let mut conn = self.lock_conn();
        repair_existing_mojibake(&mut conn)
    }
}

fn repair_opt_mojibake(value: Option<String>) -> (Option<String>, bool) {
    match value {
        Some(raw) => {
            let fixed = tags::repair_mojibake(&raw);
            let changed = fixed != raw;
            (Some(fixed), changed)
        }
        None => (None, false),
    }
}

fn repair_existing_mojibake(conn: &mut Connection) -> Result<usize> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let now = now_ms();
    type MojibakeUpdate = (
        String,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let mut updates: Vec<MojibakeUpdate> = Vec::new();
    {
        let mut stmt = tx.prepare(
            "SELECT id, track_id, title, artists_json, album, album_artist, genre FROM track_sources",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
            ))
        })?;
        for row in rows {
            let (id, track_id, title, artists_json, album, album_artist, genre) = row?;
            let fixed_title = tags::repair_mojibake(&title);
            let mut changed = fixed_title != title;

            let parsed_artists: Vec<String> =
                serde_json::from_str(&artists_json).unwrap_or_default();
            let repaired_raw: Vec<String> = parsed_artists
                .iter()
                .map(|a| {
                    let f = tags::repair_mojibake(a);
                    if f != *a {
                        changed = true;
                    }
                    f
                })
                .collect();
            let fixed_artists = tags::split_artists(&repaired_raw);
            let fixed_artists_json = if changed || fixed_artists != parsed_artists {
                let json = serde_json::to_string(&fixed_artists)?;
                if json != artists_json {
                    changed = true;
                }
                json
            } else {
                artists_json
            };

            let (fixed_album, c_album) = repair_opt_mojibake(album);
            let (fixed_album_artist, c_aa) = repair_opt_mojibake(album_artist);
            let (fixed_genre, c_genre) = repair_opt_mojibake(genre);
            if c_album || c_aa || c_genre {
                changed = true;
            }
            if changed {
                updates.push((
                    id,
                    track_id,
                    fixed_title,
                    fixed_artists_json,
                    fixed_album,
                    fixed_album_artist,
                    fixed_genre,
                ));
            }
        }
    }

    let mut affected_tracks: BTreeSet<String> = BTreeSet::new();
    for (id, track_id, title, artists_json, album, album_artist, genre) in &updates {
        tx.execute(
            "UPDATE track_sources SET title = ?2, artists_json = ?3, album = ?4, album_artist = ?5, genre = ?6, updated_at = ?7 WHERE id = ?1",
            params![id, title, artists_json, album, album_artist, genre, now],
        )?;
        affected_tracks.insert(track_id.clone());
    }

    let mut lyric_updates: Vec<(String, Option<String>, Option<String>)> = Vec::new();
    {
        let mut stmt =
            tx.prepare("SELECT source_id, embedded_lyrics, sidecar_lyrics FROM source_lyrics")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?;
        for row in rows {
            let (source_id, embedded, sidecar) = row?;
            let (fixed_emb, c_emb) = repair_opt_mojibake(embedded);
            let (fixed_side, c_side) = repair_opt_mojibake(sidecar);
            if c_emb || c_side {
                lyric_updates.push((source_id, fixed_emb, fixed_side));
            }
        }
    }
    for (source_id, embedded, sidecar) in &lyric_updates {
        tx.execute(
            "UPDATE source_lyrics SET embedded_lyrics = ?2, sidecar_lyrics = ?3, updated_at = ?4 WHERE source_id = ?1",
            params![source_id, embedded, sidecar, now],
        )?;
    }

    for track_id in &affected_tracks {
        refresh_track(&tx, track_id, now)?;
    }
    if !affected_tracks.is_empty() {
        tx.execute(
            "DELETE FROM artists WHERE NOT EXISTS (SELECT 1 FROM track_artists ta WHERE ta.artist_id = artists.id)",
            [],
        )?;
    }
    let repaired_count = updates.len() + lyric_updates.len();
    tx.commit()?;
    Ok(repaired_count)
}

fn configure_connection(conn: &Connection) -> Result<()> {
    conn.busy_timeout(Duration::from_secs(10))?;
    conn.execute_batch(
        "PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;",
    )?;
    Ok(())
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let version: u32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version > SCHEMA_VERSION {
        return Err(LibraryError::Unsupported(format!(
            "database schema v{version} is newer than supported v{SCHEMA_VERSION}"
        )));
    }
    if version == 0 {
        let tx = conn.transaction()?;
        tx.execute_batch(MIGRATION_V1)?;
        tx.execute(
            "INSERT INTO schema_migrations (version, applied_at) VALUES (?1, ?2)",
            params![SCHEMA_VERSION, now_ms()],
        )?;
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        tx.commit()?;
    } else if version == SCHEMA_VERSION {
        // Forward-compatible repair for databases created by early v1 builds
        // during development: both columns are additive and nullable/defaulted.
        ensure_column(conn, "tracks", "preferred_source_override", "TEXT")?;
        ensure_column(
            conn,
            "scan_runs",
            "reread_tags",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
    }
    Ok(())
}

fn ensure_column(conn: &Connection, table: &str, column: &str, definition: &str) -> Result<()> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let columns: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if !columns.iter().any(|name| name == column) {
        conn.execute_batch(&format!(
            "ALTER TABLE {table} ADD COLUMN {column} {definition}"
        ))?;
    }
    Ok(())
}

fn recover_interrupted_runs(conn: &Connection) -> Result<()> {
    let now = now_ms();
    conn.execute(
        "UPDATE scan_runs SET state = 'interrupted', finished_at = ?1, error_code = 'interrupted', error_message = 'Process exited while scan was running' WHERE state = 'running'",
        [now],
    )?;
    conn.execute(
        "DELETE FROM scan_entries WHERE run_id IN (SELECT id FROM scan_runs WHERE state != 'running')",
        [],
    )?;
    Ok(())
}

fn validated_display_name(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        Err(LibraryError::InvalidInput(
            "provider display_name is empty".to_string(),
        ))
    } else {
        Ok(trimmed.to_string())
    }
}

fn provider_exists(conn: &Connection, id: &str) -> Result<bool> {
    let exists: i64 = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM providers WHERE id = ?1)",
        [id],
        |row| row.get(0),
    )?;
    Ok(exists != 0)
}

pub(crate) fn provider_by_id(conn: &Connection, id: &str) -> Result<ProviderConfig> {
    let sql = format!("SELECT {PROVIDER_COLUMNS} FROM providers WHERE id = ?1");
    conn.query_row(&sql, [id], provider_from_row)
        .optional()?
        .ok_or_else(|| LibraryError::NotFound(format!("provider {id}")))
}

fn list_providers_conn(conn: &Connection, enabled_only: bool) -> Result<Vec<ProviderConfig>> {
    let sql = format!(
        "SELECT {PROVIDER_COLUMNS} FROM providers WHERE (?1 = 0 OR enabled = 1) ORDER BY priority DESC, created_at, id"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mapped = stmt.query_map([enabled_only as i64], provider_from_row)?;
    let mut providers = Vec::new();
    for provider in mapped {
        providers.push(provider?);
    }
    Ok(providers)
}

pub(crate) fn refresh_tracks_for_provider(
    conn: &Connection,
    provider_id: &str,
    now: i64,
) -> Result<()> {
    let mut stmt = conn
        .prepare("SELECT DISTINCT ts.track_id FROM track_sources ts WHERE ts.provider_id = ?1")?;
    let mapped = stmt.query_map([provider_id], |row| row.get::<_, String>(0))?;
    let mut ids = Vec::new();
    for row in mapped {
        ids.push(row?);
    }
    drop(stmt);
    for track_id in ids {
        refresh_track(conn, &track_id, now)?;
    }
    cleanup_orphan_tracks(conn)?;
    Ok(())
}

/// Read the internal SQLite connection for tests and sibling modules without
/// exposing it publicly. Not part of the supported public API.
#[doc(hidden)]
pub fn __debug_inspect<R>(library: &Library, f: impl FnOnce(&Connection) -> R) -> R {
    let conn = library.lock_conn();
    f(&conn)
}

// Keep scan-mode/subtype mapping helpers referenced so the string mapping is
// exercised from one place.
#[allow(dead_code)]
fn _scan_request_marker(_request: &ScanRequest, _tx: &Transaction<'_>) -> &'static str {
    scan_mode_str(_request.mode)
}

#[cfg(test)]
mod mojibake_db_tests {
    use super::*;
    use sonora_core::{ProviderCategory, ProviderSubtype};

    #[test]
    fn startup_repair_fixes_mojibake_and_merges_duplicate_artists() {
        let lib = Library::open_in_memory().unwrap();
        let provider = lib
            .create_provider(&ProviderUpsert {
                id: None,
                category: ProviderCategory::Local,
                subtype: ProviderSubtype::Local,
                display_name: "Local".into(),
                config: Default::default(),
                enabled: true,
                priority: 10,
                secrets: None,
            })
            .unwrap();
        let now = now_ms();
        __debug_inspect(&lib, |conn| {
            conn.execute(
                "INSERT INTO artists (id, name, normalized_name, created_at, updated_at) VALUES ('a_clean', 'Akie秋绘', 'akie秋绘', ?1, ?1)",
                [now],
            ).unwrap();
            conn.execute(
                "INSERT INTO artists (id, name, normalized_name, created_at, updated_at) VALUES ('a_garbled', 'AkieÇï»æ', 'akieçï»æ', ?1, ?1)",
                [now],
            ).unwrap();
            conn.execute(
                "INSERT INTO tracks (id, title, identity_title, identity_artists, identity_album, artists_json, duration_ms, source_count, added_at, updated_at) VALUES ('t1', 'Song1', 'song1', 'akie秋绘', '', '[\"Akie秋绘\"]', 180000, 1, ?1, ?1)",
                [now],
            ).unwrap();
            conn.execute(
                "INSERT INTO track_artists (track_id, artist_id, position) VALUES ('t1', 'a_clean', 0)",
                [],
            ).unwrap();
            conn.execute(
                "INSERT INTO track_sources (id, track_id, provider_id, remote_key, remote_path, file_size, title, artists_json, duration_ms, online, last_seen_gen, created_at, updated_at) VALUES ('s1', 't1', ?1, '1.mp3', '1.mp3', 100, 'Song1', '[\"Akie秋绘\"]', 180000, 1, 1, ?2, ?2)",
                params![provider.id, now],
            ).unwrap();

            conn.execute(
                "INSERT INTO tracks (id, title, identity_title, identity_artists, identity_album, artists_json, duration_ms, source_count, added_at, updated_at) VALUES ('t2', 'Song2', 'song2', 'akieçï»æ', '', '[\"AkieÇï»æ\"]', 200000, 1, ?1, ?1)",
                [now],
            ).unwrap();
            conn.execute(
                "INSERT INTO track_artists (track_id, artist_id, position) VALUES ('t2', 'a_garbled', 0)",
                [],
            ).unwrap();
            conn.execute(
                "INSERT INTO track_sources (id, track_id, provider_id, remote_key, remote_path, file_size, title, artists_json, duration_ms, online, last_seen_gen, created_at, updated_at) VALUES ('s2', 't2', ?1, '2.mp3', '2.mp3', 100, 'Song2', '[\"AkieÇï»æ\"]', 200000, 1, 1, ?2, ?2)",
                params![provider.id, now],
            ).unwrap();

            conn.execute(
                "INSERT INTO tracks (id, title, identity_title, identity_artists, identity_album, artists_json, duration_ms, source_count, added_at, updated_at) VALUES ('t3', '³Â½àÀö', 't3', '³Â½àÀö', '', '[\"³Â½àÀö\"]', 210000, 1, ?1, ?1)",
                [now],
            ).unwrap();
            conn.execute(
                "INSERT INTO track_sources (id, track_id, provider_id, remote_key, remote_path, file_size, title, artists_json, duration_ms, online, last_seen_gen, created_at, updated_at) VALUES ('s3', 't3', ?1, '3.mp3', '3.mp3', 100, '³Â½àÀö', '[\"³Â½àÀö\"]', 210000, 1, 1, ?2, ?2)",
                params![provider.id, now],
            ).unwrap();
        });

        let repaired = lib.repair_mojibake_records().unwrap();
        assert_eq!(repaired, 2);

        let artists: Vec<String> = __debug_inspect(&lib, |conn| {
            let mut stmt = conn
                .prepare("SELECT name FROM artists ORDER BY name")
                .unwrap();
            stmt.query_map([], |row| row.get(0))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap()
        });
        assert_eq!(artists, vec!["Akie秋绘".to_string(), "陈洁丽".to_string()]);

        let t3_title: String = __debug_inspect(&lib, |conn| {
            conn.query_row("SELECT title FROM tracks WHERE id = 't3'", [], |r| r.get(0))
                .unwrap()
        });
        assert_eq!(t3_title, "陈洁丽");

        // Second pass must be idempotent.
        assert_eq!(lib.repair_mojibake_records().unwrap(), 0);
    }

    #[test]
    fn wal_read_pool_serves_reads_while_write_lock_is_held() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-tmp")
            .join(format!("wal-pool-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("library.sqlite");
        let lib = Library::open(&db_path).unwrap();
        assert!(lib.inner.read_pool.is_some(), "file DB should initialize WAL read pool");

        // Hold the write connection mutex across a background read.
        let write_guard = lib.lock_conn();
        let lib_reader = lib.clone();
        let handle = std::thread::spawn(move || {
            let counts = lib_reader.library_counts().unwrap();
            counts.tracks
        });
        let tracks = handle.join().expect("WAL read must not deadlock behind write lock");
        assert_eq!(tracks, 0);
        drop(write_guard);
        drop(lib);
        let _ = std::fs::remove_dir_all(dir);
    }
}
