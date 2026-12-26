use crate::db::{
    cleanup_orphan_tracks, normalize_remote_key, normalize_remote_path, refresh_track, sha256_hex,
    store_artwork_bytes,
};
use crate::error::{LibraryError, Result};
use crate::model::{
    ImportSummary, LibrarySnapshot, SnapshotArtwork, SnapshotPlaylist, SnapshotPlaylistEntry,
    SnapshotSource, SnapshotTrack,
};
use crate::rows::{
    apply_preferred_override, load_preferred_override, load_stored_sources, load_track,
};
use crate::scan::{upsert_source_row, SourceWrite};
use crate::Library;
use base64::Engine as _;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use sonora_core::{now_ms, ProviderCategory, ProviderSubtype};
use std::collections::HashMap;

pub const SNAPSHOT_SCHEMA_VERSION: u32 = 1;

impl Library {
    /// Export a complete portable snapshot: public provider configs, logical
    /// tracks, sources (including RG/technical metadata and lyrics), artwork
    /// bytes, playlists and user state. Provider secrets are never included.
    pub fn export_snapshot(&self) -> Result<LibrarySnapshot> {
        let conn = self.lock_conn();
        let providers = crate::list_providers_conn(&conn, false)?;

        let mut artwork_stmt =
            conn.prepare("SELECT cover_key, mime, bytes FROM artwork ORDER BY cover_key")?;
        let artwork_rows = artwork_stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Vec<u8>>(2)?,
            ))
        })?;
        let mut artworks = Vec::new();
        for row in artwork_rows {
            let (cover_key, mime, bytes) = row?;
            artworks.push(SnapshotArtwork {
                cover_key,
                mime,
                bytes_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
            });
        }
        drop(artwork_stmt);

        type TrackSnapshotRow = (String, Option<i64>, Option<i64>, i64, i64);
        let track_rows: Vec<TrackSnapshotRow> = {
            let mut stmt = conn.prepare(
                "SELECT id, disc_no, track_no, added_at, updated_at FROM tracks ORDER BY added_at, id",
            )?;
            let mapped = stmt.query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })?;
            let mut out = Vec::new();
            for row in mapped {
                out.push(row?);
            }
            out
        };
        let mut tracks = Vec::new();
        for (track_id, disc_no, track_no, added_at, updated_at) in track_rows {
            let Some(track) = load_track(&conn, &track_id)? else {
                continue;
            };
            let mut stored_sources = load_stored_sources(&conn, &track_id)?;
            let preferred_override = load_preferred_override(&conn, &track_id)?;
            apply_preferred_override(&mut stored_sources, preferred_override.as_deref());
            let mut sources = Vec::new();
            for stored in stored_sources {
                let lyrics = source_lyrics(&conn, &stored.source.id)?;
                sources.push(SnapshotSource {
                    source: stored.source,
                    title: stored.title,
                    artists: stored.artists,
                    album: stored.album,
                    album_artist: stored.album_artist,
                    genre: stored.genre,
                    year: stored.year,
                    disc_no: stored.disc_no,
                    track_no: stored.track_no,
                    container: stored.container,
                    cover_key: stored.cover_key,
                    last_seen_gen: stored.last_seen_gen,
                    embedded_lyrics: lyrics.0,
                    sidecar_lyrics: lyrics.1,
                    provider_lyrics: lyrics.2,
                });
            }
            tracks.push(SnapshotTrack {
                track,
                disc_no: disc_no.and_then(|v| u32::try_from(v).ok()),
                track_no: track_no.and_then(|v| u32::try_from(v).ok()),
                added_at,
                updated_at,
                preferred_source_override: preferred_override,
                sources,
            });
        }

        let mut playlists = Vec::new();
        let playlist_rows: Vec<(String, String, Option<String>, i64, i64, i64)> = {
            let mut stmt = conn.prepare(
                "SELECT id, name, description, revision, created_at, updated_at FROM playlists ORDER BY created_at, id",
            )?;
            let mapped = stmt.query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            })?;
            let mut out = Vec::new();
            for row in mapped {
                out.push(row?);
            }
            out
        };
        for (id, name, description, revision, created_at, updated_at) in playlist_rows {
            let mut stmt = conn.prepare(
                "SELECT track_id, position, added_at FROM playlist_tracks WHERE playlist_id = ?1 ORDER BY position, added_at, track_id",
            )?;
            let mapped = stmt.query_map([&id], |row| {
                Ok(SnapshotPlaylistEntry {
                    track_id: row.get(0)?,
                    position: row.get(1)?,
                    added_at: row.get(2)?,
                })
            })?;
            let mut entries = Vec::new();
            for row in mapped {
                entries.push(row?);
            }
            playlists.push(SnapshotPlaylist {
                id,
                name,
                description,
                revision,
                created_at,
                updated_at,
                entries,
            });
        }

        Ok(LibrarySnapshot {
            schema_version: SNAPSHOT_SCHEMA_VERSION,
            exported_at: now_ms(),
            providers,
            tracks,
            playlists,
            artworks,
        })
    }

    pub fn export_snapshot_json(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(&self.export_snapshot()?)?)
    }

    pub fn import_snapshot_json(&self, json: &str, merge: bool) -> Result<ImportSummary> {
        let snapshot: LibrarySnapshot = serde_json::from_str(json)?;
        self.import_snapshot(&snapshot, merge)
    }

    /// Import a snapshot. With `merge = true`, local-only records are kept;
    /// existing favorites are OR-ed, play counts take the maximum, last-played
    /// takes the later timestamp, and a local playlist with a newer revision is
    /// not overwritten. With `merge = false`, library tables are replaced
    /// first. Artwork bytes are hash-validated and written to the configured
    /// artwork directory.
    pub fn import_snapshot(
        &self,
        snapshot: &LibrarySnapshot,
        merge: bool,
    ) -> Result<ImportSummary> {
        if snapshot.schema_version != SNAPSHOT_SCHEMA_VERSION {
            return Err(LibraryError::Unsupported(format!(
                "snapshot schema v{} is not supported (expected v{})",
                snapshot.schema_version, SNAPSHOT_SCHEMA_VERSION
            )));
        }
        let mut conn = self.lock_conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = now_ms();
        let artwork_dir = self.read_artwork_dir().clone();
        let mut summary = ImportSummary::default();

        if !merge {
            tx.execute_batch(
                "DELETE FROM playlist_tracks;
                 DELETE FROM playlists;
                 DELETE FROM source_lyrics;
                 DELETE FROM track_sources;
                 DELETE FROM track_artists;
                 DELETE FROM tracks;
                 DELETE FROM artists;
                 DELETE FROM artwork;
                 DELETE FROM scan_entries;
                 DELETE FROM scan_runs;
                 DELETE FROM provider_directories;
                 DELETE FROM providers;",
            )?;
        }

        for artwork in &snapshot.artworks {
            let bytes = base64::engine::general_purpose::STANDARD.decode(&artwork.bytes_base64)?;
            let computed = sha256_hex(&bytes);
            if computed != artwork.cover_key {
                return Err(LibraryError::InvalidInput(format!(
                    "snapshot artwork hash mismatch: declared {}, computed {}",
                    artwork.cover_key, computed
                )));
            }
            store_artwork_bytes(&tx, artwork_dir.as_deref(), &bytes, &artwork.mime, now)?;
            summary.artworks += 1;
        }

        for provider in &snapshot.providers {
            let config_json = serde_json::to_string(&provider.config)?;
            tx.execute(
                "INSERT INTO providers (id, category, subtype, display_name, config_json, enabled, online_state, last_check_at, last_error_code, priority, has_credentials, committed_scan_gen, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13) ON CONFLICT(id) DO UPDATE SET category = excluded.category, subtype = excluded.subtype, display_name = excluded.display_name, config_json = excluded.config_json, enabled = excluded.enabled, online_state = excluded.online_state, last_check_at = COALESCE(excluded.last_check_at, providers.last_check_at), last_error_code = excluded.last_error_code, priority = excluded.priority, has_credentials = excluded.has_credentials, committed_scan_gen = MAX(providers.committed_scan_gen, excluded.committed_scan_gen), updated_at = excluded.updated_at",
                params![
                    provider.id,
                    crate::model::category_str(provider.category),
                    crate::model::subtype_str(provider.subtype),
                    provider.display_name,
                    config_json,
                    provider.enabled as i64,
                    crate::model::online_str(provider.online_state),
                    provider.last_check_at,
                    provider.last_error_code,
                    provider.priority,
                    provider.has_credentials as i64,
                    provider.committed_scan_gen.max(0),
                    now,
                ],
            )?;
            summary.providers += 1;
        }

        // Validate every provider category/subtype pair is representable by the
        // core model (both enums are closed, so this also keeps the mapping
        // honest for forward-compatible snapshots).
        for provider in &snapshot.providers {
            let _category: ProviderCategory = provider.category;
            let _subtype: ProviderSubtype = provider.subtype;
        }

        let mut moved_from_tracks: Vec<String> = Vec::new();
        for snap_track in &snapshot.tracks {
            let track = &snap_track.track;
            if track.id.trim().is_empty() {
                return Err(LibraryError::InvalidInput(
                    "snapshot track id is empty".to_string(),
                ));
            }
            let existing_state: Option<(bool, Option<i64>, i64, i64)> = tx
                .query_row(
                    "SELECT favorite, last_played_at, play_count, added_at FROM tracks WHERE id = ?1",
                    [&track.id],
                    |row| {
                        Ok((
                            row.get::<_, i64>(0)? != 0,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                        ))
                    },
                )
                .optional()?;
            if existing_state.is_none() {
                tx.execute(
                    "INSERT INTO tracks (id, title, identity_title, identity_artists, identity_album, artists_json, duration_ms, added_at, updated_at) VALUES (?1, ?2, '', '', '', ?3, ?4, ?5, ?5)",
                    params![
                        track.id,
                        track.title,
                        serde_json::to_string(&track.artists)?,
                        track.duration_ms.max(0),
                        snap_track.added_at,
                    ],
                )?;
            }
            let mut imported_sources = 0u64;
            for snap_source in &snap_track.sources {
                let provider_id = &snap_source.source.provider_id;
                let provider_exists: i64 = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM providers WHERE id = ?1)",
                    [provider_id],
                    |row| row.get(0),
                )?;
                if provider_exists == 0 {
                    return Err(LibraryError::NotFound(format!(
                        "snapshot source references missing provider {provider_id}"
                    )));
                }
                let remote_key = normalize_remote_key(&snap_source.source.remote_key);
                let remote_path = normalize_remote_path(&snap_source.source.remote_path);
                let remote_key = if remote_key.is_empty() {
                    remote_path.clone()
                } else {
                    remote_key
                };
                let remote_path = if remote_path.is_empty() {
                    remote_key.clone()
                } else {
                    remote_path
                };
                if remote_key.is_empty() {
                    return Err(LibraryError::InvalidInput(
                        "snapshot source has empty remote key/path".to_string(),
                    ));
                }
                let existing: Option<(String, String)> = tx
                    .query_row(
                        "SELECT id, track_id FROM track_sources WHERE provider_id = ?1 AND remote_key = ?2",
                        params![provider_id, remote_key],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()?;
                let (source_id, old_track_id) = match existing {
                    Some((id, old_track)) => (id, Some(old_track)),
                    None => {
                        let id = if snap_source.source.id.trim().is_empty() {
                            sonora_core::new_id()
                        } else {
                            snap_source.source.id.clone()
                        };
                        let id_taken: i64 = tx.query_row(
                            "SELECT EXISTS(SELECT 1 FROM track_sources WHERE id = ?1)",
                            [&id],
                            |row| row.get(0),
                        )?;
                        let id = if id_taken != 0 {
                            sonora_core::new_id()
                        } else {
                            id
                        };
                        (id, None)
                    }
                };
                let title = if snap_source.title.trim().is_empty() {
                    track.title.clone()
                } else {
                    snap_source.title.clone()
                };
                let artists = crate::tags::split_artists(&snap_source.artists);
                let artists_json = serde_json::to_string(&artists)?;
                let cover_key = match &snap_source.cover_key {
                    Some(key) => {
                        let exists: i64 = tx.query_row(
                            "SELECT EXISTS(SELECT 1 FROM artwork WHERE cover_key = ?1)",
                            [key],
                            |row| row.get(0),
                        )?;
                        (exists != 0).then_some(key.as_str())
                    }
                    None => None,
                };
                let fp_raw = format!(
                    "{}|{}|{}",
                    snap_source.source.file_size,
                    snap_source
                        .source
                        .mtime_ms
                        .map(|v| v.to_string())
                        .unwrap_or_default(),
                    snap_source.source.etag.as_deref().unwrap_or("")
                );
                let fp = sha256_hex(fp_raw.as_bytes());
                upsert_source_row(
                    &tx,
                    SourceWrite {
                        source_id: &source_id,
                        track_id: &track.id,
                        provider_id,
                        remote_key: &remote_key,
                        remote_path: &remote_path,
                        file_size: snap_source.source.file_size,
                        mtime_ms: snap_source.source.mtime_ms,
                        etag: snap_source.source.etag.as_deref(),
                        title: &title,
                        artists_json: &artists_json,
                        album: snap_source.album.as_deref(),
                        album_artist: snap_source.album_artist.as_deref(),
                        genre: snap_source.genre.as_deref(),
                        year: snap_source.year,
                        disc_no: snap_source.disc_no,
                        track_no: snap_source.track_no,
                        container: snap_source.container.as_deref(),
                        codec: snap_source.source.codec.as_deref(),
                        sample_rate: snap_source.source.sample_rate,
                        bit_depth: snap_source.source.bit_depth,
                        bitrate: snap_source.source.bitrate,
                        channels: snap_source.source.channels,
                        replay_gain_track_db: snap_source.source.replay_gain_track_db,
                        replay_gain_track_peak: snap_source.source.replay_gain_track_peak,
                        replay_gain_album_db: snap_source.source.replay_gain_album_db,
                        replay_gain_album_peak: snap_source.source.replay_gain_album_peak,
                        duration_ms: snap_source.source.duration_ms,
                        has_embedded_cover: snap_source.source.has_embedded_cover,
                        has_embedded_lrc: snap_source.source.has_embedded_lrc,
                        cover_key,
                        last_seen_gen: snap_source.last_seen_gen,
                        fingerprint: &fp,
                        now,
                    },
                )?;
                if let Some(old) = old_track_id {
                    if old != track.id {
                        tx.execute(
                            "UPDATE track_sources SET track_id = ?2 WHERE id = ?1",
                            params![source_id, track.id],
                        )?;
                        moved_from_tracks.push(old);
                    }
                }
                tx.execute(
                    "INSERT INTO source_lyrics (source_id, embedded_lyrics, sidecar_lyrics, provider_lyrics, updated_at) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(source_id) DO UPDATE SET embedded_lyrics = excluded.embedded_lyrics, sidecar_lyrics = excluded.sidecar_lyrics, provider_lyrics = excluded.provider_lyrics, updated_at = excluded.updated_at",
                    params![
                        source_id,
                        snap_source.embedded_lyrics,
                        snap_source.sidecar_lyrics,
                        snap_source.provider_lyrics,
                        now,
                    ],
                )?;
                imported_sources += 1;
                summary.sources += 1;
            }
            if imported_sources > 0 {
                if let Some(override_id) = snap_track.preferred_source_override.as_deref() {
                    let override_exists: i64 = tx.query_row(
                        "SELECT EXISTS(SELECT 1 FROM track_sources WHERE id = ?1 AND track_id = ?2)",
                        params![override_id, track.id],
                        |row| row.get(0),
                    )?;
                    if override_exists != 0 {
                        tx.execute(
                            "UPDATE tracks SET preferred_source_override = ?2 WHERE id = ?1",
                            params![track.id, override_id],
                        )?;
                    }
                }
                refresh_track(&tx, &track.id, now)?;
                let (favorite, last_played_at, play_count, added_at) = match (merge, existing_state)
                {
                    (true, Some((old_fav, old_played, old_count, old_added))) => (
                        old_fav || track.favorite,
                        old_played.max(track.last_played_at),
                        old_count.max(track.play_count.max(0)),
                        old_added.min(snap_track.added_at),
                    ),
                    _ => (
                        track.favorite,
                        track.last_played_at,
                        track.play_count.max(0),
                        snap_track.added_at,
                    ),
                };
                tx.execute(
                    "UPDATE tracks SET favorite = ?2, last_played_at = ?3, play_count = ?4, added_at = ?5, updated_at = ?6 WHERE id = ?1",
                    params![track.id, favorite as i64, last_played_at, play_count, added_at, now.max(snap_track.updated_at)],
                )?;
                summary.tracks += 1;
            }
        }
        for old in moved_from_tracks {
            refresh_track(&tx, &old, now)?;
        }

        for playlist in &snapshot.playlists {
            let existing_revision: Option<i64> = tx
                .query_row(
                    "SELECT revision FROM playlists WHERE id = ?1",
                    [&playlist.id],
                    |row| row.get(0),
                )
                .optional()?;
            if merge && existing_revision.is_some_and(|rev| rev > playlist.revision) {
                continue;
            }
            if existing_revision.is_none() {
                tx.execute(
                    "INSERT INTO playlists (id, name, description, revision, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        playlist.id,
                        playlist.name,
                        playlist.description,
                        playlist.revision,
                        playlist.created_at,
                        playlist.updated_at,
                    ],
                )?;
            } else {
                tx.execute(
                    "UPDATE playlists SET name = ?2, description = ?3, revision = ?4, created_at = ?5, updated_at = ?6 WHERE id = ?1",
                    params![
                        playlist.id,
                        playlist.name,
                        playlist.description,
                        playlist.revision,
                        playlist.created_at,
                        playlist.updated_at,
                    ],
                )?;
            }
            tx.execute(
                "DELETE FROM playlist_tracks WHERE playlist_id = ?1",
                [&playlist.id],
            )?;
            let mut entries: Vec<&SnapshotPlaylistEntry> = playlist.entries.iter().collect();
            entries.sort_by_key(|entry| (entry.position, entry.added_at));
            for (position, entry) in entries.into_iter().enumerate() {
                let exists: i64 = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM tracks WHERE id = ?1)",
                    [&entry.track_id],
                    |row| row.get(0),
                )?;
                if exists == 0 {
                    continue;
                }
                tx.execute(
                    "INSERT INTO playlist_tracks (playlist_id, track_id, position, added_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(playlist_id, track_id) DO NOTHING",
                    params![playlist.id, entry.track_id, position as i64, entry.added_at],
                )?;
                summary.playlist_entries += 1;
            }
            summary.playlists += 1;
        }
        cleanup_orphan_tracks(&tx)?;
        tx.commit()?;
        Ok(summary)
    }
}

fn source_lyrics(
    conn: &Connection,
    source_id: &str,
) -> Result<(Option<String>, Option<String>, Option<String>)> {
    let row = conn
        .query_row(
            "SELECT embedded_lyrics, sidecar_lyrics, provider_lyrics FROM source_lyrics WHERE source_id = ?1",
            [source_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    Ok(row.unwrap_or((None, None, None)))
}

#[allow(dead_code)]
fn _keep_hashmap_import(_map: HashMap<String, String>) {}
