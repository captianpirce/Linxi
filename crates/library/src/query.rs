use crate::db::{base_name, normalize_identity, parent_dir};
use crate::error::{LibraryError, Result};
use crate::lrc::parse_lrc;
use crate::model::TrackFilterScope;
use crate::rows::{
    apply_preferred_override, load_preferred_override, load_stored_sources, load_track,
    track_from_row, TRACK_SELECT,
};
use crate::Library;
use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, TransactionBehavior};
use sonora_core::{
    now_ms, AlbumSummary, ArtistSummary, BrowseQuery, FolderEntry, GenreSummary, LibraryCounts,
    LyricsDocument, Track, TrackDetail, TrackFilter, TrackQuery, TrackSort, TrackSource,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

impl Library {
    pub fn list_tracks(&self, query: &TrackQuery) -> Result<Vec<Track>> {
        self.query_tracks_scoped(query, None)
    }

    pub fn query_tracks(&self, query: &TrackQuery) -> Result<Vec<Track>> {
        self.list_tracks(query)
    }

    /// Query logical tracks. `scope` supplies the target value for the
    /// artist/album/genre/folder filters; it is applied even when
    /// `query.filter` is `All`. A limit of 0 means no limit.
    pub fn query_tracks_scoped(
        &self,
        query: &TrackQuery,
        scope: Option<&TrackFilterScope>,
    ) -> Result<Vec<Track>> {
        let conn = self.lock_read_conn();
        let mut values: Vec<Value> = Vec::new();
        let where_sql = build_track_where(query, scope, &mut values);
        let order_sql = track_order_sql(query.sort);
        let direction = if query.descending { "DESC" } else { "ASC" };
        let limit = if query.limit == 0 {
            -1i64
        } else {
            i64::from(query.limit)
        };
        let sql = format!(
            "{TRACK_SELECT} {where_sql} ORDER BY {order_sql} {direction}, t.id ASC LIMIT ? OFFSET ?"
        );
        values.push(Value::Integer(limit));
        values.push(Value::Integer(i64::from(query.offset)));
        let mut stmt = conn.prepare(&sql)?;
        let mapped = stmt.query_map(params_from_iter(values.iter()), track_from_row)?;
        let mut out = Vec::new();
        for row in mapped {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn count_tracks(
        &self,
        query: &TrackQuery,
        scope: Option<&TrackFilterScope>,
    ) -> Result<i64> {
        let conn = self.lock_read_conn();
        let mut values: Vec<Value> = Vec::new();
        let where_sql = build_track_where(query, scope, &mut values);
        let sql = format!("SELECT COUNT(*) FROM tracks t {where_sql}");
        let count: i64 = conn.query_row(&sql, params_from_iter(values.iter()), |row| row.get(0))?;
        Ok(count)
    }

    pub fn get_track(&self, id: &str) -> Result<Option<TrackDetail>> {
        let conn = self.lock_read_conn();
        let Some(track) = load_track(&conn, id)? else {
            return Ok(None);
        };
        let mut sources = load_stored_sources(&conn, id)?;
        let preferred_override = load_preferred_override(&conn, id)?;
        apply_preferred_override(&mut sources, preferred_override.as_deref());
        Ok(Some(TrackDetail {
            track,
            sources: sources.into_iter().map(|s| s.source).collect(),
        }))
    }

    pub fn sources_for_track(&self, track_id: &str) -> Result<Vec<TrackSource>> {
        let conn = self.lock_read_conn();
        let mut sources = load_stored_sources(&conn, track_id)?;
        let preferred_override = load_preferred_override(&conn, track_id)?;
        apply_preferred_override(&mut sources, preferred_override.as_deref());
        Ok(sources.into_iter().map(|s| s.source).collect())
    }

    /// Look up a playback source by its stable source id. `None` when absent.
    pub fn get_source(&self, source_id: &str) -> Result<Option<TrackSource>> {
        let track_id: Option<String> = {
            let conn = self.lock_read_conn();
            conn.query_row(
                "SELECT track_id FROM track_sources WHERE id = ?1",
                [source_id],
                |row| row.get(0),
            )
            .optional()?
        };
        let Some(track_id) = track_id else {
            return Ok(None);
        };
        Ok(self
            .sources_for_track(&track_id)?
            .into_iter()
            .find(|source| source.id == source_id))
    }

    pub fn tracks_by_artist(&self, artist: &str) -> Result<Vec<Track>> {
        let query = TrackQuery {
            filter: TrackFilter::Artist,
            ..TrackQuery::default()
        };
        self.query_tracks_scoped(&query, Some(&TrackFilterScope::Artist(artist.to_string())))
    }

    /// Persist or clear (`None`) the user's remembered physical source for a
    /// logical track. The override is used while that source remains online;
    /// if it goes offline the computed preferred source takes over until it
    /// returns.
    pub fn set_preferred_source(&self, track_id: &str, source_id: Option<&str>) -> Result<()> {
        let conn = self.lock_conn();
        let track_exists: i64 = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM tracks WHERE id = ?1)",
            [track_id],
            |row| row.get(0),
        )?;
        if track_exists == 0 {
            return Err(LibraryError::NotFound(format!("track {track_id}")));
        }
        if let Some(source_id) = source_id {
            let owner: Option<String> = conn
                .query_row(
                    "SELECT track_id FROM track_sources WHERE id = ?1",
                    [source_id],
                    |row| row.get(0),
                )
                .optional()?;
            match owner {
                Some(owner) if owner == track_id => {}
                _ => {
                    return Err(LibraryError::InvalidInput(format!(
                        "source {source_id} does not belong to track {track_id}"
                    )))
                }
            }
        }
        conn.execute(
            "UPDATE tracks SET preferred_source_override = ?2 WHERE id = ?1",
            params![track_id, source_id],
        )?;
        crate::db::refresh_track(&conn, track_id, now_ms())?;
        Ok(())
    }

    /// Explicit per-track source override only. Unlike `Track.preferred_source_id`
    /// this never returns an automatic LAN/quality fallback choice, which makes
    /// it suitable as the portable user preference for sync.
    pub fn preferred_source_override(&self, track_id: &str) -> Result<Option<String>> {
        let conn = self.lock_read_conn();
        let row: Option<Option<String>> = conn
            .query_row(
                "SELECT preferred_source_override FROM tracks WHERE id = ?1",
                [track_id],
                |row| row.get(0),
            )
            .optional()?;
        match row {
            Some(value) => Ok(value),
            None => Err(LibraryError::NotFound(format!("track {track_id}"))),
        }
    }

    pub fn tracks_by_album(&self, album: &str) -> Result<Vec<Track>> {
        let query = TrackQuery {
            filter: TrackFilter::Album,
            ..TrackQuery::default()
        };
        self.query_tracks_scoped(&query, Some(&TrackFilterScope::Album(album.to_string())))
    }

    pub fn tracks_by_genre(&self, genre: &str) -> Result<Vec<Track>> {
        let query = TrackQuery {
            filter: TrackFilter::Genre,
            ..TrackQuery::default()
        };
        self.query_tracks_scoped(&query, Some(&TrackFilterScope::Genre(genre.to_string())))
    }

    pub fn tracks_in_folder(&self, folder: &str) -> Result<Vec<Track>> {
        let query = TrackQuery {
            filter: TrackFilter::Folder,
            ..TrackQuery::default()
        };
        self.query_tracks_scoped(&query, Some(&TrackFilterScope::Folder(folder.to_string())))
    }

    pub fn recent_tracks(&self, limit: u32) -> Result<Vec<Track>> {
        let query = TrackQuery {
            filter: TrackFilter::Recent,
            sort: TrackSort::LastPlayed,
            descending: true,
            limit,
            ..TrackQuery::default()
        };
        self.query_tracks_scoped(&query, None)
    }

    pub fn favorite_tracks(&self, limit: u32, offset: u32) -> Result<Vec<Track>> {
        let query = TrackQuery {
            filter: TrackFilter::Favorites,
            sort: TrackSort::Added,
            descending: true,
            limit,
            offset,
            ..TrackQuery::default()
        };
        self.query_tracks_scoped(&query, None)
    }

    /// Set the favorite flag. Returns `NotFound` for an unknown track.
    pub fn set_favorite(&self, track_id: &str, favorite: bool) -> Result<()> {
        let conn = self.lock_conn();
        let changed = conn.execute(
            "UPDATE tracks SET favorite = ?2, updated_at = ?3 WHERE id = ?1",
            params![track_id, favorite as i64, now_ms()],
        )?;
        if changed == 0 {
            return Err(LibraryError::NotFound(format!("track {track_id}")));
        }
        Ok(())
    }

    /// Record one play at the current time. The app should call this once per
    /// playback start, not on every resume.
    pub fn record_play(&self, track_id: &str) -> Result<()> {
        self.record_play_at(track_id, now_ms())
    }

    /// Materialise already-merged play statistics without incrementing them.
    /// `None` leaves that component untouched. Used by cross-device sync, where
    /// play counts are component-wise maxima rather than deltas.
    pub fn set_play_stats(
        &self,
        track_id: &str,
        last_played_at: Option<i64>,
        play_count: Option<i64>,
    ) -> Result<()> {
        let play_count = play_count.map(|value| value.max(0));
        let conn = self.lock_conn();
        let changed = conn.execute(
            "UPDATE tracks SET last_played_at = COALESCE(?2, last_played_at), play_count = COALESCE(?3, play_count), updated_at = ?4 WHERE id = ?1",
            params![track_id, last_played_at, play_count, now_ms()],
        )?;
        if changed == 0 {
            return Err(LibraryError::NotFound(format!("track {track_id}")));
        }
        Ok(())
    }

    /// Record one play at an explicit timestamp (milliseconds since epoch).
    pub fn record_play_at(&self, track_id: &str, played_at_ms: i64) -> Result<()> {
        let conn = self.lock_conn();
        let changed = conn.execute(
            "UPDATE tracks SET play_count = play_count + 1, last_played_at = ?2, updated_at = ?3 WHERE id = ?1",
            params![track_id, played_at_ms, now_ms()],
        )?;
        if changed == 0 {
            return Err(LibraryError::NotFound(format!("track {track_id}")));
        }
        Ok(())
    }

    pub fn library_counts(&self) -> Result<LibraryCounts> {
        let conn = self.lock_read_conn();
        let tracks: i64 = conn.query_row("SELECT COUNT(*) FROM tracks", [], |row| row.get(0))?;
        let albums: i64 = conn.query_row(
            "SELECT COUNT(*) FROM (SELECT DISTINCT identity_album, COALESCE(album_artist, '') FROM tracks WHERE album IS NOT NULL AND trim(album) <> '')",
            [],
            |row| row.get(0),
        )?;
        let artists: i64 = conn.query_row("SELECT COUNT(*) FROM artists", [], |row| row.get(0))?;
        let playlists: i64 =
            conn.query_row("SELECT COUNT(*) FROM playlists", [], |row| row.get(0))?;
        Ok(LibraryCounts {
            tracks,
            albums,
            artists,
            playlists,
        })
    }

    pub fn list_artists(&self, query: &BrowseQuery) -> Result<Vec<ArtistSummary>> {
        let conn = self.lock_read_conn();
        let mut values: Vec<Value> = Vec::new();
        let mut where_sql = String::new();
        if let Some(search) = nonempty_search(query.search.as_deref()) {
            where_sql = "WHERE a.name LIKE ? ESCAPE '\\'".to_string();
            values.push(Value::Text(like_pattern(&search)));
        }
        let limit = if query.limit == 0 {
            -1i64
        } else {
            i64::from(query.limit)
        };
        values.push(Value::Integer(limit));
        values.push(Value::Integer(i64::from(query.offset)));
        let sql = format!(
            "SELECT a.id, a.name, COUNT(DISTINCT t.id) AS track_count, COUNT(DISTINCT CASE WHEN t.album IS NOT NULL AND trim(t.album) <> '' THEN t.identity_album || char(31) || COALESCE(t.album_artist, '') END) AS album_count, COALESCE(MIN(CASE WHEN t.has_embedded_cover = 1 THEN t.id END), MIN(t.id)) AS cover_track_id FROM artists a JOIN track_artists ta ON ta.artist_id = a.id JOIN tracks t ON t.id = ta.track_id {where_sql} GROUP BY a.id, a.name ORDER BY a.name COLLATE NOCASE, a.id LIMIT ? OFFSET ?"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mapped = stmt.query_map(params_from_iter(values.iter()), |row| {
            Ok(ArtistSummary {
                id: row.get(0)?,
                name: row.get(1)?,
                track_count: row.get(2)?,
                album_count: row.get(3)?,
                cover_track_id: row.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for row in mapped {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_albums(&self, query: &BrowseQuery) -> Result<Vec<AlbumSummary>> {
        let conn = self.lock_read_conn();
        let mut values: Vec<Value> = Vec::new();
        let mut where_sql = "WHERE t.album IS NOT NULL AND trim(t.album) <> ''".to_string();
        if let Some(search) = nonempty_search(query.search.as_deref()) {
            where_sql.push_str(
                " AND (t.album LIKE ? ESCAPE '\\' OR COALESCE(t.album_artist, '') LIKE ? ESCAPE '\\')",
            );
            let pattern = like_pattern(&search);
            values.push(Value::Text(pattern.clone()));
            values.push(Value::Text(pattern));
        }
        let limit = if query.limit == 0 {
            -1i64
        } else {
            i64::from(query.limit)
        };
        values.push(Value::Integer(limit));
        values.push(Value::Integer(i64::from(query.offset)));
        let sql = format!(
            "SELECT t.identity_album, MAX(t.album) AS album, COALESCE(t.album_artist, '') AS album_artist, MAX(t.year) AS year, COUNT(*) AS track_count, (SELECT t2.id FROM tracks t2 WHERE t2.identity_album = t.identity_album AND COALESCE(t2.album_artist, '') = COALESCE(t.album_artist, '') AND t2.cover_key IS NOT NULL ORDER BY t2.added_at, t2.id LIMIT 1) AS cover_track_id FROM tracks t {where_sql} GROUP BY t.identity_album, COALESCE(t.album_artist, '') ORDER BY album COLLATE NOCASE, album_artist COLLATE NOCASE LIMIT ? OFFSET ?"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mapped = stmt.query_map(params_from_iter(values.iter()), |row| {
            let identity_album: String = row.get(0)?;
            let album: String = row.get(1)?;
            let album_artist: String = row.get(2)?;
            let key = format!("{}|{}", identity_album, normalize_identity(&album_artist));
            Ok(AlbumSummary {
                key,
                album,
                album_artist: (!album_artist.is_empty()).then_some(album_artist),
                year: row.get(3)?,
                track_count: row.get(4)?,
                cover_track_id: row.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for row in mapped {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_genres(&self, query: &BrowseQuery) -> Result<Vec<GenreSummary>> {
        let conn = self.lock_read_conn();
        let mut values: Vec<Value> = Vec::new();
        let mut where_sql = "WHERE t.genre IS NOT NULL AND trim(t.genre) <> ''".to_string();
        if let Some(search) = nonempty_search(query.search.as_deref()) {
            where_sql.push_str(" AND t.genre LIKE ? ESCAPE '\\'");
            values.push(Value::Text(like_pattern(&search)));
        }
        let limit = if query.limit == 0 {
            -1i64
        } else {
            i64::from(query.limit)
        };
        values.push(Value::Integer(limit));
        values.push(Value::Integer(i64::from(query.offset)));
        let sql = format!(
            "SELECT MAX(t.genre) AS genre, COUNT(*) AS track_count FROM tracks t {where_sql} GROUP BY t.genre COLLATE NOCASE ORDER BY genre COLLATE NOCASE LIMIT ? OFFSET ?"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mapped = stmt.query_map(params_from_iter(values.iter()), |row| {
            Ok(GenreSummary {
                genre: row.get(0)?,
                track_count: row.get(1)?,
            })
        })?;
        let mut out = Vec::new();
        for row in mapped {
            out.push(row?);
        }
        Ok(out)
    }

    /// Immediate child directories of `parent` (provider-root-relative),
    /// with recursive distinct track counts. `parent = None`/empty lists the
    /// provider root's child directories. `provider_id = None` merges all
    /// providers by path.
    pub fn list_folders(
        &self,
        provider_id: Option<&str>,
        parent: Option<&str>,
    ) -> Result<Vec<FolderEntry>> {
        let (dirs, _files) = self.collect_folder_entries(provider_id, parent)?;
        Ok(dirs)
    }

    /// Directory entries plus direct audio-file entries for a folder browser.
    pub fn browse_folder(
        &self,
        provider_id: Option<&str>,
        parent: Option<&str>,
    ) -> Result<Vec<FolderEntry>> {
        let (dirs, files) = self.collect_folder_entries(provider_id, parent)?;
        let mut out = dirs;
        out.extend(files);
        Ok(out)
    }

    fn collect_folder_entries(
        &self,
        provider_id: Option<&str>,
        parent: Option<&str>,
    ) -> Result<(Vec<FolderEntry>, Vec<FolderEntry>)> {
        let parent_norm = crate::db::normalize_remote_path(parent.unwrap_or(""));
        let conn = self.lock_read_conn();
        let mut source_stmt = conn.prepare(
            "SELECT provider_id, remote_path, track_id FROM track_sources WHERE (?1 IS NULL OR provider_id = ?1)",
        )?;
        let source_rows = source_stmt.query_map([provider_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut sources: Vec<(String, String, String)> = Vec::new();
        for row in source_rows {
            sources.push(row?);
        }
        drop(source_stmt);

        let mut all_dirs: BTreeSet<String> = BTreeSet::new();
        let mut dir_tracks: HashMap<String, HashSet<String>> = HashMap::new();
        let mut file_tracks: BTreeMap<String, HashSet<String>> = BTreeMap::new();
        for (_provider, path, track_id) in &sources {
            let mut dir = parent_dir(path);
            while !dir.is_empty() {
                all_dirs.insert(dir.clone());
                dir = parent_dir(&dir);
            }
            let mut child = parent_dir(path);
            while !child.is_empty() {
                if parent_dir(&child) == parent_norm {
                    dir_tracks
                        .entry(child.clone())
                        .or_default()
                        .insert(track_id.clone());
                }
                child = parent_dir(&child);
            }
            if parent_dir(path) == parent_norm {
                file_tracks
                    .entry(path.clone())
                    .or_default()
                    .insert(track_id.clone());
            }
        }
        let mut dir_stmt = conn.prepare(
            "SELECT remote_path FROM provider_directories WHERE (?1 IS NULL OR provider_id = ?1)",
        )?;
        let dir_rows = dir_stmt.query_map([provider_id], |row| row.get::<_, String>(0))?;
        for row in dir_rows {
            let path = row?;
            if !path.is_empty() {
                all_dirs.insert(path);
            }
        }
        drop(dir_stmt);

        let mut dirs: Vec<FolderEntry> = all_dirs
            .into_iter()
            .filter(|dir| parent_dir(dir) == parent_norm)
            .map(|dir| {
                let count = dir_tracks
                    .get(&dir)
                    .map(|set| set.len() as i64)
                    .unwrap_or(0);
                FolderEntry {
                    name: base_name(&dir),
                    path: dir,
                    is_dir: true,
                    track_count: count,
                }
            })
            .collect();
        dirs.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.path.cmp(&b.path))
        });

        let mut files: Vec<FolderEntry> = file_tracks
            .into_iter()
            .map(|(path, tracks)| FolderEntry {
                name: base_name(&path),
                path,
                is_dir: false,
                track_count: tracks.len() as i64,
            })
            .collect();
        files.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.path.cmp(&b.path))
        });
        Ok((dirs, files))
    }

    /// Return the best available lyrics for a track: preferred source first,
    /// embedded lyrics before same-directory sidecar LRC before provider
    /// lyrics. Returns `None` when no source has lyrics.
    pub fn get_lyrics(&self, track_id: &str) -> Result<Option<LyricsDocument>> {
        let conn = self.lock_read_conn();
        let has_scraped_table: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='scraped_lyrics')",
                [],
                |row| row.get::<_, i64>(0),
            )
            .unwrap_or(0)
            != 0;
        let has_override_col = if has_scraped_table {
            conn.prepare("PRAGMA table_info(scraped_lyrics)")
                .ok()
                .and_then(|mut stmt| {
                    stmt.query_map([], |row| row.get::<_, String>(1))
                        .ok()
                        .map(|rows| rows.filter_map(|r| r.ok()).any(|c| c == "override_existing"))
                })
                .unwrap_or(false)
        } else {
            false
        };
        if has_scraped_table && has_override_col {
            let overridden: Option<String> = conn
                .query_row(
                    "SELECT lyrics FROM scraped_lyrics WHERE track_id = ?1 AND override_existing = 1",
                    [track_id],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(raw) = overridden.filter(|value| !value.trim().is_empty()) {
                return Ok(Some(parse_lrc(&raw, track_id, "scraped")));
            }
        }
        let mut sources = load_stored_sources(&conn, track_id)?;
        let preferred_override = load_preferred_override(&conn, track_id)?;
        let Some(chosen_idx) =
            apply_preferred_override(&mut sources, preferred_override.as_deref())
        else {
            if has_scraped_table {
                let cached: Option<String> = conn
                    .query_row("SELECT lyrics FROM scraped_lyrics WHERE track_id = ?1", [track_id], |row| row.get(0))
                    .optional()?;
                if let Some(raw) = cached.filter(|value| !value.trim().is_empty()) {
                    return Ok(Some(parse_lrc(&raw, track_id, "scraped")));
                }
            }
            return Ok(None);
        };
        let mut order: Vec<usize> = Vec::with_capacity(sources.len());
        order.push(chosen_idx);
        for index in 0..sources.len() {
            if index != chosen_idx {
                order.push(index);
            }
        }
        for index in order {
            let source_id = &sources[index].source.id;
            let row: Option<(Option<String>, Option<String>, Option<String>)> = conn
                .query_row(
                    "SELECT embedded_lyrics, sidecar_lyrics, provider_lyrics FROM source_lyrics WHERE source_id = ?1",
                    [source_id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?;
            let Some((embedded, sidecar, provider)) = row else {
                continue;
            };
            for (origin, value) in [
                ("embedded", embedded),
                ("sidecar", sidecar),
                ("provider", provider),
            ] {
                if let Some(raw) = value {
                    if !raw.trim().is_empty() {
                        return Ok(Some(parse_lrc(&raw, track_id, origin)));
                    }
                }
            }
        }
        if has_scraped_table {
            let cached: Option<String> = conn
                .query_row("SELECT lyrics FROM scraped_lyrics WHERE track_id = ?1", [track_id], |row| row.get(0))
                .optional()?;
            if let Some(raw) = cached.filter(|value| !value.trim().is_empty()) {
                return Ok(Some(parse_lrc(&raw, track_id, "scraped")));
            }
        }
        Ok(None)
    }

    /// Store provider-fetched lyrics for a source (for example a cloud lyric
    /// endpoint). This is the only lyrics input not sourced from local tags or
    /// sidecars.
    pub fn set_source_provider_lyrics(&self, source_id: &str, lyrics: Option<&str>) -> Result<()> {
        let conn = self.lock_conn();
        let exists: i64 = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM track_sources WHERE id = ?1)",
            [source_id],
            |row| row.get(0),
        )?;
        if exists == 0 {
            return Err(LibraryError::NotFound(format!("source {source_id}")));
        }
        let lyrics = lyrics.filter(|value| !value.trim().is_empty());
        conn.execute(
            "INSERT INTO source_lyrics (source_id, provider_lyrics, updated_at) VALUES (?1, ?2, ?3) ON CONFLICT(source_id) DO UPDATE SET provider_lyrics = excluded.provider_lyrics, updated_at = excluded.updated_at",
            params![source_id, lyrics, now_ms()],
        )?;
        // Keep the logical track's has_sidecar_lrc flag unaffected; provider
        // lyrics do not change embedded/sidecar flags.
        Ok(())
    }

    /// Write manually scraped data to the local SQLite cache only. Remote
    /// source files are never opened or modified by this path.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_scraped_metadata(
        &self,
        track_id: &str,
        album: Option<&str>,
        album_artist: Option<&str>,
        genre: Option<&str>,
        year: Option<i32>,
        lyrics: Option<&str>,
        cover: Option<(&str, &[u8])>,
    ) -> Result<Vec<String>> {
        self.apply_scraped_metadata_with_options(
            track_id,
            album,
            album_artist,
            genre,
            year,
            lyrics,
            cover,
            false,
        )
    }

    /// Extended local-only metadata writer allowing scraped lyrics to override
    /// embedded/sidecar lyrics when the user explicitly selects overwrite mode.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_scraped_metadata_with_options(
        &self,
        track_id: &str,
        album: Option<&str>,
        album_artist: Option<&str>,
        genre: Option<&str>,
        year: Option<i32>,
        lyrics: Option<&str>,
        cover: Option<(&str, &[u8])>,
        overwrite_lyrics: bool,
    ) -> Result<Vec<String>> {
        self.update_track_metadata(
            track_id,
            &crate::model::TrackTagUpdate {
                album: album.map(str::to_string),
                album_artist: album_artist.map(str::to_string),
                genre: genre.map(str::to_string),
                year,
                lyrics: lyrics.map(str::to_string),
                cover: cover.map(|(m, b)| (m.to_string(), b.to_vec())),
                overwrite_lyrics,
                allow_clear: false,
                ..Default::default()
            },
        )
    }

    /// Persist full-field tag edits/scrapes across BOTH `tracks` and
    /// `track_sources` inside a single immediate transaction so subsequent
    /// `refresh_track` calls never revert overwritten tags.
    pub fn update_track_metadata(
        &self,
        track_id: &str,
        update: &crate::model::TrackTagUpdate,
    ) -> Result<Vec<String>> {
        use sha2::{Digest as _, Sha256};

        let mut conn = self.lock_conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let exists: i64 = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM tracks WHERE id = ?1)",
            [track_id],
            |r| r.get(0),
        )?;
        if exists == 0 {
            return Err(LibraryError::NotFound(format!("track {track_id}")));
        }

        let mut applied = Vec::new();
        let now = now_ms();

        if let Some(value) = update.title.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
            let identity = normalize_identity(value);
            tx.execute(
                "UPDATE tracks SET title = ?1, identity_title = ?2, updated_at = ?3 WHERE id = ?4",
                params![value, identity, now, track_id],
            )?;
            tx.execute(
                "UPDATE track_sources SET title = ?1, updated_at = ?2 WHERE track_id = ?3",
                params![value, now, track_id],
            )?;
            applied.push("title".to_string());
        }

        if let Some(raw_artists) = update.artists.as_ref() {
            let cleaned = crate::tags::split_artists(raw_artists);
            if !cleaned.is_empty() {
                let id_artists = crate::db::identity_artists(&cleaned);
                let artists_json = serde_json::to_string(&cleaned)?;
                tx.execute(
                    "UPDATE tracks SET artists_json = ?1, identity_artists = ?2, updated_at = ?3 WHERE id = ?4",
                    params![artists_json, id_artists, now, track_id],
                )?;
                tx.execute(
                    "UPDATE track_sources SET artists_json = ?1, updated_at = ?2 WHERE track_id = ?3",
                    params![artists_json, now, track_id],
                )?;
                crate::db::sync_track_artists(&tx, track_id, &cleaned, now)?;
                tx.execute(
                    "DELETE FROM artists WHERE NOT EXISTS (SELECT 1 FROM track_artists ta WHERE ta.artist_id = artists.id)",
                    [],
                )?;
                applied.push("artist".to_string());
            }
        }

        if let Some(raw_album) = update.album.as_deref() {
            let value = raw_album.trim();
            if !value.is_empty() {
                let identity = normalize_identity(value);
                tx.execute(
                    "UPDATE tracks SET album = ?1, identity_album = ?2, updated_at = ?3 WHERE id = ?4",
                    params![value, identity, now, track_id],
                )?;
                tx.execute(
                    "UPDATE track_sources SET album = ?1, updated_at = ?2 WHERE track_id = ?3",
                    params![value, now, track_id],
                )?;
                applied.push("album".to_string());
            } else if update.allow_clear {
                tx.execute(
                    "UPDATE tracks SET album = NULL, identity_album = '', updated_at = ?1 WHERE id = ?2",
                    params![now, track_id],
                )?;
                tx.execute(
                    "UPDATE track_sources SET album = NULL, updated_at = ?1 WHERE track_id = ?2",
                    params![now, track_id],
                )?;
                applied.push("album".to_string());
            }
        }

        if let Some(raw_aa) = update.album_artist.as_deref() {
            let value = raw_aa.trim();
            if !value.is_empty() {
                tx.execute(
                    "UPDATE tracks SET album_artist = ?1, updated_at = ?2 WHERE id = ?3",
                    params![value, now, track_id],
                )?;
                tx.execute(
                    "UPDATE track_sources SET album_artist = ?1, updated_at = ?2 WHERE track_id = ?3",
                    params![value, now, track_id],
                )?;
                applied.push("album_artist".to_string());
            } else if update.allow_clear {
                tx.execute(
                    "UPDATE tracks SET album_artist = NULL, updated_at = ?1 WHERE id = ?2",
                    params![now, track_id],
                )?;
                tx.execute(
                    "UPDATE track_sources SET album_artist = NULL, updated_at = ?1 WHERE track_id = ?2",
                    params![now, track_id],
                )?;
                applied.push("album_artist".to_string());
            }
        }

        if let Some(raw_genre) = update.genre.as_deref() {
            let value = raw_genre.trim();
            if !value.is_empty() {
                tx.execute(
                    "UPDATE tracks SET genre = ?1, updated_at = ?2 WHERE id = ?3",
                    params![value, now, track_id],
                )?;
                tx.execute(
                    "UPDATE track_sources SET genre = ?1, updated_at = ?2 WHERE track_id = ?3",
                    params![value, now, track_id],
                )?;
                applied.push("genre".to_string());
            } else if update.allow_clear {
                tx.execute(
                    "UPDATE tracks SET genre = NULL, updated_at = ?1 WHERE id = ?2",
                    params![now, track_id],
                )?;
                tx.execute(
                    "UPDATE track_sources SET genre = NULL, updated_at = ?1 WHERE track_id = ?2",
                    params![now, track_id],
                )?;
                applied.push("genre".to_string());
            }
        }

        if let Some(year) = update.year {
            if (1000..=9999).contains(&year) {
                tx.execute(
                    "UPDATE tracks SET year = ?1, updated_at = ?2 WHERE id = ?3",
                    params![year, now, track_id],
                )?;
                tx.execute(
                    "UPDATE track_sources SET year = ?1, updated_at = ?2 WHERE track_id = ?3",
                    params![year, now, track_id],
                )?;
                applied.push("year".to_string());
            } else if update.allow_clear && year == 0 {
                tx.execute(
                    "UPDATE tracks SET year = NULL, updated_at = ?1 WHERE id = ?2",
                    params![now, track_id],
                )?;
                tx.execute(
                    "UPDATE track_sources SET year = NULL, updated_at = ?1 WHERE track_id = ?2",
                    params![now, track_id],
                )?;
                applied.push("year".to_string());
            }
        }

        if let Some(disc_no) = update.disc_no {
            if disc_no > 0 {
                let v = i64::from(disc_no);
                tx.execute(
                    "UPDATE tracks SET disc_no = ?1, updated_at = ?2 WHERE id = ?3",
                    params![v, now, track_id],
                )?;
                tx.execute(
                    "UPDATE track_sources SET disc_no = ?1, updated_at = ?2 WHERE track_id = ?3",
                    params![v, now, track_id],
                )?;
                applied.push("disc_no".to_string());
            } else if update.allow_clear {
                tx.execute(
                    "UPDATE tracks SET disc_no = NULL, updated_at = ?1 WHERE id = ?2",
                    params![now, track_id],
                )?;
                tx.execute(
                    "UPDATE track_sources SET disc_no = NULL, updated_at = ?1 WHERE track_id = ?2",
                    params![now, track_id],
                )?;
                applied.push("disc_no".to_string());
            }
        }

        if let Some(track_no) = update.track_no {
            if track_no > 0 {
                let v = i64::from(track_no);
                tx.execute(
                    "UPDATE tracks SET track_no = ?1, updated_at = ?2 WHERE id = ?3",
                    params![v, now, track_id],
                )?;
                tx.execute(
                    "UPDATE track_sources SET track_no = ?1, updated_at = ?2 WHERE track_id = ?3",
                    params![v, now, track_id],
                )?;
                applied.push("track_no".to_string());
            } else if update.allow_clear {
                tx.execute(
                    "UPDATE tracks SET track_no = NULL, updated_at = ?1 WHERE id = ?2",
                    params![now, track_id],
                )?;
                tx.execute(
                    "UPDATE track_sources SET track_no = NULL, updated_at = ?1 WHERE track_id = ?2",
                    params![now, track_id],
                )?;
                applied.push("track_no".to_string());
            }
        }

        if let Some(raw) = update.lyrics.as_deref() {
            if !raw.trim().is_empty() {
                ensure_scraped_lyrics_table(&tx)?;
                let flag = i64::from(update.overwrite_lyrics);
                tx.execute(
                    "INSERT INTO scraped_lyrics(track_id, lyrics, override_existing, updated_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(track_id) DO UPDATE SET lyrics = excluded.lyrics, override_existing = excluded.override_existing, updated_at = excluded.updated_at",
                    params![track_id, raw, flag, now],
                )?;
                applied.push("lyrics".to_string());
            } else if update.allow_clear {
                let has_scraped: bool = tx
                    .query_row(
                        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='scraped_lyrics')",
                        [],
                        |r| r.get::<_, i64>(0),
                    )
                    .unwrap_or(0)
                    != 0;
                if has_scraped {
                    let removed = tx.execute(
                        "DELETE FROM scraped_lyrics WHERE track_id = ?1",
                        [track_id],
                    )?;
                    if removed > 0 {
                        applied.push("lyrics".to_string());
                    }
                }
            }
        }

        if let Some((mime, bytes)) = update.cover.as_ref().filter(|(_, b)| b.len() >= 16) {
            let key = format!("scraped:{:x}", Sha256::digest(bytes));
            tx.execute(
                "INSERT INTO artwork(cover_key, mime, bytes, byte_size, created_at) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(cover_key) DO UPDATE SET mime = excluded.mime, bytes = excluded.bytes, byte_size = excluded.byte_size",
                params![key, mime, bytes, bytes.len() as i64, now],
            )?;
            tx.execute(
                "UPDATE tracks SET cover_key = ?1, updated_at = ?2 WHERE id = ?3",
                params![key, now, track_id],
            )?;
            applied.push("cover".to_string());
        }

        tx.commit()?;
        Ok(applied)
    }

    /// Update stored file size / mtime / embedded flags after writing tags back
    /// to a local or mounted NAS audio file so the next incremental scan stays
    /// consistent.
    pub fn sync_source_file_stats(
        &self,
        source_id: &str,
        file_size: i64,
        mtime_ms: Option<i64>,
        embedded_cover: Option<bool>,
        embedded_lyrics: Option<&str>,
    ) -> Result<()> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let track_id: Option<String> = tx
            .query_row(
                "SELECT track_id FROM track_sources WHERE id = ?1",
                [source_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(track_id) = track_id else {
            return Ok(());
        };
        let now = now_ms();
        tx.execute(
            "UPDATE track_sources SET file_size = ?1, mtime_ms = COALESCE(?2, mtime_ms), updated_at = ?3 WHERE id = ?4",
            params![file_size, mtime_ms, now, source_id],
        )?;
        if let Some(has_cover) = embedded_cover {
            let v = i64::from(has_cover);
            tx.execute(
                "UPDATE track_sources SET has_embedded_cover = ?1 WHERE id = ?2",
                params![v, source_id],
            )?;
            if has_cover {
                tx.execute(
                    "UPDATE tracks SET has_embedded_cover = 1, updated_at = ?1 WHERE id = ?2",
                    params![now, track_id],
                )?;
            }
        }
        if let Some(lrc) = embedded_lyrics.map(str::trim).filter(|s| !s.is_empty()) {
            tx.execute(
                "UPDATE track_sources SET has_embedded_lrc = 1 WHERE id = ?1",
                params![source_id],
            )?;
            tx.execute(
                "INSERT INTO source_lyrics (source_id, embedded_lyrics, updated_at) VALUES (?1, ?2, ?3) ON CONFLICT(source_id) DO UPDATE SET embedded_lyrics = excluded.embedded_lyrics, updated_at = excluded.updated_at",
                params![source_id, lrc, now],
            )?;
            tx.execute(
                "UPDATE tracks SET has_embedded_lrc = 1, updated_at = ?1 WHERE id = ?2",
                params![now, track_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

fn ensure_scraped_lyrics_table(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS scraped_lyrics (track_id TEXT PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE, lyrics TEXT NOT NULL, override_existing INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL)",
    )?;
    let has_col = conn
        .prepare("PRAGMA table_info(scraped_lyrics)")?
        .query_map([], |row| row.get::<_, String>(1))?
        .filter_map(|r| r.ok())
        .any(|c| c == "override_existing");
    if !has_col {
        conn.execute(
            "ALTER TABLE scraped_lyrics ADD COLUMN override_existing INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    Ok(())
}

fn nonempty_search(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn escape_like(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 4);
    for ch in raw.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            other => out.push(other),
        }
    }
    out
}

fn like_pattern(raw: &str) -> String {
    format!("%{}%", escape_like(raw))
}

fn build_track_where(
    query: &TrackQuery,
    scope: Option<&TrackFilterScope>,
    values: &mut Vec<Value>,
) -> String {
    let mut clauses: Vec<String> = Vec::new();
    if let Some(search) = nonempty_search(query.search.as_deref()) {
        let pattern = like_pattern(&search);
        clauses.push(
            "(t.title LIKE ? ESCAPE '\\' OR t.artists_json LIKE ? ESCAPE '\\' OR COALESCE(t.album, '') LIKE ? ESCAPE '\\' OR COALESCE(t.genre, '') LIKE ? ESCAPE '\\' OR COALESCE(t.best_codec, '') LIKE ? ESCAPE '\\' OR EXISTS (SELECT 1 FROM track_sources ts WHERE ts.track_id = t.id AND (COALESCE(ts.codec, '') LIKE ? ESCAPE '\\' OR COALESCE(ts.container, '') LIKE ? ESCAPE '\\' OR ts.remote_path LIKE ? ESCAPE '\\')))".to_string(),
        );
        for _ in 0..8 {
            values.push(Value::Text(pattern.clone()));
        }
    }
    match query.filter {
        TrackFilter::All => {}
        TrackFilter::HiRes => clauses.push("t.hires = 1".to_string()),
        TrackFilter::MultiSource => clauses.push("t.multi_source = 1".to_string()),
        TrackFilter::Favorites => clauses.push("t.favorite = 1".to_string()),
        TrackFilter::Recent => clauses.push("t.last_played_at IS NOT NULL".to_string()),
        TrackFilter::Artist | TrackFilter::Album | TrackFilter::Genre | TrackFilter::Folder => {}
    }
    if let Some(scope) = scope {
        match scope {
            TrackFilterScope::Artist(name) => {
                let normalized = name.trim().to_lowercase();
                clauses.push(
                    "EXISTS (SELECT 1 FROM track_artists ta JOIN artists a ON a.id = ta.artist_id WHERE ta.track_id = t.id AND a.normalized_name = ?)".to_string(),
                );
                values.push(Value::Text(normalized));
            }
            TrackFilterScope::Album(album) => {
                clauses.push("t.identity_album = ?".to_string());
                values.push(Value::Text(normalize_identity(album)));
            }
            TrackFilterScope::Genre(genre) => {
                clauses.push("t.genre = ? COLLATE NOCASE".to_string());
                values.push(Value::Text(genre.trim().to_string()));
            }
            TrackFilterScope::Folder(folder) => {
                let normalized = crate::db::normalize_remote_path(folder);
                if !normalized.is_empty() {
                    clauses.push(
                        "EXISTS (SELECT 1 FROM track_sources ts WHERE ts.track_id = t.id AND (ts.remote_path = ? OR substr(ts.remote_path, 1, length(?) + 1) = ? || '/'))".to_string(),
                    );
                    values.push(Value::Text(normalized.clone()));
                    values.push(Value::Text(normalized.clone()));
                    values.push(Value::Text(normalized));
                }
            }
        }
    }
    if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    }
}

fn track_order_sql(sort: TrackSort) -> &'static str {
    match sort {
        TrackSort::Title => "t.title COLLATE NOCASE",
        TrackSort::Artist => "(SELECT a.name FROM track_artists ta JOIN artists a ON a.id = ta.artist_id WHERE ta.track_id = t.id ORDER BY ta.position LIMIT 1) COLLATE NOCASE",
        TrackSort::Album => "COALESCE(t.album, '') COLLATE NOCASE",
        TrackSort::Added => "t.added_at",
        TrackSort::Duration => "t.duration_ms",
        TrackSort::LastPlayed => "COALESCE(t.last_played_at, 0)",
        TrackSort::PlayCount => "t.play_count",
    }
}

#[allow(dead_code)]
fn _keep_connection_import(_conn: &Connection) {}
