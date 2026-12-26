use crate::error::{LibraryError, Result};
use crate::rows::{track_from_row, TRACK_SELECT};
use crate::Library;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use sonora_core::{new_id, now_ms, Playlist, Track};

impl Library {
    pub fn create_playlist(&self, name: &str, description: Option<&str>) -> Result<Playlist> {
        let name = validated_playlist_name(name)?;
        let mut conn = self.lock_conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let id = new_id();
        let now = now_ms();
        tx.execute(
            "INSERT INTO playlists (id, name, description, revision, created_at, updated_at) VALUES (?1, ?2, ?3, 0, ?4, ?4)",
            params![id, name, normalized_description(description), now],
        )?;
        let playlist = playlist_by_id(&tx, &id)?;
        tx.commit()?;
        Ok(playlist)
    }

    /// Return a playlist by id, or `None` when it does not exist.
    pub fn get_playlist(&self, id: &str) -> Result<Option<Playlist>> {
        let conn = self.lock_read_conn();
        playlist_by_id_optional(&conn, id)
    }

    pub fn list_playlists(&self) -> Result<Vec<Playlist>> {
        let conn = self.lock_read_conn();
        let mut stmt = conn.prepare(
            "SELECT p.id, p.name, p.description, p.revision, (SELECT COUNT(*) FROM playlist_tracks pt WHERE pt.playlist_id = p.id) AS track_count, p.created_at, p.updated_at FROM playlists p ORDER BY p.updated_at DESC, p.name COLLATE NOCASE, p.id",
        )?;
        let mapped = stmt.query_map([], playlist_from_row)?;
        let mut out = Vec::new();
        for row in mapped {
            out.push(row?);
        }
        Ok(out)
    }

    /// Rename/re-describe a playlist. Every metadata or membership mutation
    /// increments `revision` and `updated_at`.
    pub fn update_playlist(
        &self,
        id: &str,
        name: &str,
        description: Option<&str>,
    ) -> Result<Playlist> {
        let name = validated_playlist_name(name)?;
        let mut conn = self.lock_conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let changed = tx.execute(
            "UPDATE playlists SET name = ?2, description = ?3, revision = revision + 1, updated_at = ?4 WHERE id = ?1",
            params![id, name, normalized_description(description), now_ms()],
        )?;
        if changed == 0 {
            return Err(LibraryError::NotFound(format!("playlist {id}")));
        }
        let playlist = playlist_by_id(&tx, id)?;
        tx.commit()?;
        Ok(playlist)
    }

    pub fn delete_playlist(&self, id: &str) -> Result<()> {
        let conn = self.lock_conn();
        let changed = conn.execute("DELETE FROM playlists WHERE id = ?1", [id])?;
        if changed == 0 {
            return Err(LibraryError::NotFound(format!("playlist {id}")));
        }
        Ok(())
    }

    /// Append a track. Adding a track already in the playlist is an idempotent
    /// no-op (revision is not bumped).
    pub fn add_playlist_track(&self, playlist_id: &str, track_id: &str) -> Result<Playlist> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        playlist_by_id(&tx, playlist_id)?;
        ensure_track(&tx, track_id)?;
        let exists: i64 = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2)",
            params![playlist_id, track_id],
            |row| row.get(0),
        )?;
        if exists == 0 {
            let next: i64 = tx.query_row(
                "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_tracks WHERE playlist_id = ?1",
                [playlist_id],
                |row| row.get(0),
            )?;
            let now = now_ms();
            tx.execute(
                "INSERT INTO playlist_tracks (playlist_id, track_id, position, added_at) VALUES (?1, ?2, ?3, ?4)",
                params![playlist_id, track_id, next, now],
            )?;
            bump_revision(&tx, playlist_id, now)?;
        }
        let playlist = playlist_by_id(&tx, playlist_id)?;
        tx.commit()?;
        Ok(playlist)
    }

    /// Insert at a 0-based position, shifting later entries right. Positions
    /// beyond the end append. Adding an existing track is an idempotent no-op.
    pub fn insert_playlist_track(
        &self,
        playlist_id: &str,
        track_id: &str,
        position: usize,
    ) -> Result<Playlist> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        playlist_by_id(&tx, playlist_id)?;
        ensure_track(&tx, track_id)?;
        let exists: i64 = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2)",
            params![playlist_id, track_id],
            |row| row.get(0),
        )?;
        if exists == 0 {
            let count: i64 = tx.query_row(
                "SELECT COUNT(*) FROM playlist_tracks WHERE playlist_id = ?1",
                [playlist_id],
                |row| row.get(0),
            )?;
            let at = (position as i64).clamp(0, count);
            tx.execute(
                "UPDATE playlist_tracks SET position = position + 1 WHERE playlist_id = ?1 AND position >= ?2",
                params![playlist_id, at],
            )?;
            let now = now_ms();
            tx.execute(
                "INSERT INTO playlist_tracks (playlist_id, track_id, position, added_at) VALUES (?1, ?2, ?3, ?4)",
                params![playlist_id, track_id, at, now],
            )?;
            bump_revision(&tx, playlist_id, now)?;
        }
        let playlist = playlist_by_id(&tx, playlist_id)?;
        tx.commit()?;
        Ok(playlist)
    }

    /// Remove a track by id and compact positions. Removing an absent track
    /// is an idempotent no-op.
    pub fn remove_playlist_track(&self, playlist_id: &str, track_id: &str) -> Result<Playlist> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        playlist_by_id(&tx, playlist_id)?;
        let changed = tx.execute(
            "DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2",
            params![playlist_id, track_id],
        )?;
        if changed > 0 {
            compact_positions(&tx, playlist_id)?;
            bump_revision(&tx, playlist_id, now_ms())?;
        }
        let playlist = playlist_by_id(&tx, playlist_id)?;
        tx.commit()?;
        Ok(playlist)
    }

    /// Move the entry at `from_index` to `to_index` (both 0-based and within
    /// current bounds), preserving the relative order of all other entries.
    pub fn move_playlist_track(
        &self,
        playlist_id: &str,
        from_index: usize,
        to_index: usize,
    ) -> Result<Playlist> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        playlist_by_id(&tx, playlist_id)?;
        let mut ids: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT track_id FROM playlist_tracks WHERE playlist_id = ?1 ORDER BY position, added_at, track_id",
            )?;
            let mapped = stmt.query_map([playlist_id], |row| row.get::<_, String>(0))?;
            let mut out = Vec::new();
            for row in mapped {
                out.push(row?);
            }
            out
        };
        if from_index >= ids.len() || to_index >= ids.len() {
            return Err(LibraryError::InvalidInput(format!(
                "playlist move index out of range: from {from_index}, to {to_index}, len {}",
                ids.len()
            )));
        }
        if from_index != to_index {
            let moved = ids.remove(from_index);
            ids.insert(to_index, moved);
            for (index, track_id) in ids.iter().enumerate() {
                tx.execute(
                    "UPDATE playlist_tracks SET position = ?3 WHERE playlist_id = ?1 AND track_id = ?2",
                    params![playlist_id, track_id, index as i64],
                )?;
            }
            bump_revision(&tx, playlist_id, now_ms())?;
        }
        let playlist = playlist_by_id(&tx, playlist_id)?;
        tx.commit()?;
        Ok(playlist)
    }

    /// Ordered logical tracks of a playlist.
    pub fn playlist_tracks(&self, playlist_id: &str) -> Result<Vec<Track>> {
        let conn = self.lock_read_conn();
        playlist_by_id(&conn, playlist_id)?;
        let sql = format!(
            "{TRACK_SELECT} JOIN playlist_tracks pt ON pt.track_id = t.id WHERE pt.playlist_id = ?1 ORDER BY pt.position, pt.added_at, t.id"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mapped = stmt.query_map([playlist_id], track_from_row)?;
        let mut out = Vec::new();
        for row in mapped {
            out.push(row?);
        }
        Ok(out)
    }

    /// Apply playlists won by the cross-device sync merge while preserving the
    /// stable playlist IDs and revision numbers. Missing local tracks are
    /// skipped (the logical track may not exist on this device); the playlist
    /// itself is still materialised. This is a full membership replacement,
    /// unlike the incremental `add/remove/move` editing API.
    pub fn apply_synced_playlists(
        &self,
        live: &[SyncedPlaylist],
        deleted_ids: &[String],
    ) -> Result<usize> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for id in deleted_ids {
            tx.execute("DELETE FROM playlists WHERE id = ?1", [id])?;
        }
        let mut applied = 0usize;
        for playlist in live {
            let name = validated_playlist_name(&playlist.name)?;
            let revision = playlist.revision.min(i64::MAX as u64) as i64;
            let existing = playlist_by_id_optional(&tx, &playlist.id)?;
            if let Some(current) = &existing {
                // Local edits can arrive after the snapshot used to build the
                // sync payload. Never overwrite a strictly newer local record.
                if current.revision > revision { continue; }
            }
            let now = now_ms();
            let created = if playlist.created_at > 0 { playlist.created_at } else { now };
            let updated = if playlist.updated_at > 0 { playlist.updated_at.max(created) } else { now };
            let description = normalized_description(playlist.description.as_deref());
            if existing.is_some() {
                tx.execute(
                    "UPDATE playlists SET name = ?2, description = ?3, revision = ?4, created_at = ?5, updated_at = ?6 WHERE id = ?1",
                    params![playlist.id, name, description, revision, created, updated],
                )?;
            } else {
                tx.execute(
                    "INSERT INTO playlists (id, name, description, revision, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![playlist.id, name, description, revision, created, updated],
                )?;
            }
            tx.execute("DELETE FROM playlist_tracks WHERE playlist_id = ?1", [&playlist.id])?;
            let mut seen = std::collections::HashSet::new();
            let mut position = 0i64;
            for track_id in &playlist.track_ids {
                if !seen.insert(track_id.as_str()) { continue; }
                let exists: i64 = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM tracks WHERE id = ?1)",
                    [track_id],
                    |row| row.get(0),
                )?;
                if exists == 0 { continue; }
                tx.execute(
                    "INSERT INTO playlist_tracks (playlist_id, track_id, position, added_at) VALUES (?1, ?2, ?3, ?4)",
                    params![playlist.id, track_id, position, now],
                )?;
                position += 1;
            }
            applied += 1;
        }
        tx.commit()?;
        Ok(applied)
    }
}

/// Revision-preserving playlist record passed from application sync logic.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SyncedPlaylist {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub track_ids: Vec<String>,
    pub revision: u64,
    pub created_at: i64,
    pub updated_at: i64,
}

fn playlist_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Playlist> {
    Ok(Playlist {
        id: row.get(0)?,
        name: row.get(1)?,
        description: row.get(2)?,
        revision: row.get(3)?,
        track_count: row.get(4)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    })
}

fn playlist_by_id(conn: &Connection, id: &str) -> Result<Playlist> {
    playlist_by_id_optional(conn, id)?
        .ok_or_else(|| LibraryError::NotFound(format!("playlist {id}")))
}

fn playlist_by_id_optional(conn: &Connection, id: &str) -> Result<Option<Playlist>> {
    let playlist = conn
        .query_row(
            "SELECT p.id, p.name, p.description, p.revision, (SELECT COUNT(*) FROM playlist_tracks pt WHERE pt.playlist_id = p.id) AS track_count, p.created_at, p.updated_at FROM playlists p WHERE p.id = ?1",
            [id],
            playlist_from_row,
        )
        .optional()?;
    Ok(playlist)
}

fn validated_playlist_name(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        Err(LibraryError::InvalidInput(
            "playlist name is empty".to_string(),
        ))
    } else {
        Ok(trimmed.to_string())
    }
}

fn normalized_description(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn ensure_track(conn: &Connection, track_id: &str) -> Result<()> {
    let exists: i64 = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM tracks WHERE id = ?1)",
        [track_id],
        |row| row.get(0),
    )?;
    if exists == 0 {
        Err(LibraryError::NotFound(format!("track {track_id}")))
    } else {
        Ok(())
    }
}

fn bump_revision(conn: &Connection, playlist_id: &str, now: i64) -> Result<()> {
    conn.execute(
        "UPDATE playlists SET revision = revision + 1, updated_at = ?2 WHERE id = ?1",
        params![playlist_id, now],
    )?;
    Ok(())
}

fn compact_positions(conn: &Connection, playlist_id: &str) -> Result<()> {
    let ids: Vec<String> = {
        let mut stmt = conn.prepare(
            "SELECT track_id FROM playlist_tracks WHERE playlist_id = ?1 ORDER BY position, added_at, track_id",
        )?;
        let mapped = stmt.query_map([playlist_id], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in mapped {
            out.push(row?);
        }
        out
    };
    for (index, track_id) in ids.iter().enumerate() {
        conn.execute(
            "UPDATE playlist_tracks SET position = ?3 WHERE playlist_id = ?1 AND track_id = ?2",
            params![playlist_id, track_id, index as i64],
        )?;
    }
    Ok(())
}
