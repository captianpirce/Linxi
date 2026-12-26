use crate::error::Result;
use crate::rows::{
    apply_preferred_override, load_preferred_override, load_stored_sources, quality_score,
};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use sonora_core::{is_hires_codec, new_id};
use std::path::{Path, PathBuf};

/// Canonical provider-root-relative path: forward slashes, no leading slash,
/// no duplicate separators, `.` removed and `..` resolved lexically.
pub fn normalize_remote_path(raw: &str) -> String {
    let replaced = raw.trim().replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for part in replaced.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

/// Stable canonical form for an opaque remote key. Backslashes become forward
/// slashes and redundant leading/trailing separators are removed; dots are
/// retained because keys may be opaque identifiers.
pub fn normalize_remote_key(raw: &str) -> String {
    let replaced = raw.trim().replace('\\', "/");
    let parts: Vec<&str> = replaced.split('/').filter(|p| !p.is_empty()).collect();
    parts.join("/")
}

/// True when `path` equals `scope` or is below it on a path-separator
/// boundary. `foo` never matches `foobar`.
pub fn path_in_scope(path: &str, scope: &str) -> bool {
    if scope.is_empty() {
        return true;
    }
    path == scope
        || (path.len() > scope.len()
            && path.starts_with(scope)
            && path.as_bytes().get(scope.len()) == Some(&b'/'))
}

pub(crate) fn parent_dir(path: &str) -> String {
    match path.rsplit_once('/') {
        Some((parent, _)) => parent.to_string(),
        None => String::new(),
    }
}

pub(crate) fn base_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub(crate) fn extension_for_mime(mime: &str) -> &'static str {
    match mime.to_ascii_lowercase().as_str() {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        "image/tiff" => "tiff",
        _ => "bin",
    }
}

pub(crate) fn artwork_file_path(dir: &Path, cover_key: &str, mime: &str) -> PathBuf {
    dir.join(format!("{cover_key}.{}", extension_for_mime(mime)))
}

/// Content-address and persist artwork bytes. The file in `artwork_dir` is
/// content-addressed and immutable, so writing it before the DB transaction
/// commits cannot leave a mismatched file behind.
pub(crate) fn store_artwork_bytes(
    conn: &Connection,
    artwork_dir: Option<&Path>,
    bytes: &[u8],
    mime: &str,
    now: i64,
) -> Result<Option<String>> {
    if bytes.is_empty() {
        return Ok(None);
    }
    let key = sha256_hex(bytes);
    let mime = if mime.trim().is_empty() {
        "application/octet-stream"
    } else {
        mime.trim()
    };
    if let Some(dir) = artwork_dir {
        std::fs::create_dir_all(dir)?;
        let target = artwork_file_path(dir, &key, mime);
        if !target.exists() {
            let tmp = dir.join(format!(".{key}.{}.tmp", new_id()));
            std::fs::write(&tmp, bytes)?;
            match std::fs::rename(&tmp, &target) {
                Ok(()) => {}
                Err(_) if target.exists() => {
                    let _ = std::fs::remove_file(&tmp);
                }
                Err(err) => {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(err.into());
                }
            }
        }
    }
    conn.execute(
        "INSERT INTO artwork (cover_key, mime, bytes, byte_size, created_at) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(cover_key) DO NOTHING",
        params![key, mime, bytes, bytes.len() as i64, now],
    )?;
    Ok(Some(key))
}

pub(crate) fn upsert_artist(conn: &Connection, name: &str, now: i64) -> Result<Option<String>> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(None);
    }
    let normalized = name.to_lowercase();
    if let Some(existing) = conn
        .query_row(
            "SELECT id FROM artists WHERE normalized_name = ?1",
            [&normalized],
            |row| row.get::<_, String>(0),
        )
        .optional()?
    {
        return Ok(Some(existing));
    }
    let id = new_id();
    conn.execute(
        "INSERT INTO artists (id, name, normalized_name, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
        params![id, name, normalized, now],
    )?;
    Ok(Some(id))
}

pub(crate) fn sync_track_artists(
    conn: &Connection,
    track_id: &str,
    artists: &[String],
    now: i64,
) -> Result<()> {
    conn.execute("DELETE FROM track_artists WHERE track_id = ?1", [track_id])?;
    let mut position = 0i64;
    let mut seen_ids: Vec<String> = Vec::new();
    for artist in artists {
        let Some(artist_id) = upsert_artist(conn, artist, now)? else {
            continue;
        };
        if seen_ids.contains(&artist_id) {
            continue;
        }
        seen_ids.push(artist_id.clone());
        conn.execute(
            "INSERT INTO track_artists (track_id, artist_id, position) VALUES (?1, ?2, ?3)",
            params![track_id, artist_id, position],
        )?;
        position += 1;
    }
    Ok(())
}

pub(crate) fn has_sidecar_lyrics(conn: &Connection, source_id: &str) -> Result<bool> {
    let exists: i64 = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM source_lyrics WHERE source_id = ?1 AND sidecar_lyrics IS NOT NULL AND trim(sidecar_lyrics) <> '')",
        [source_id],
        |row| row.get(0),
    )?;
    Ok(exists != 0)
}

/// Recompute all derived columns of a logical track from its surviving
/// sources. If no sources remain, the track is deleted (cascading playlist
/// membership and artist links).
pub(crate) fn refresh_track(conn: &Connection, track_id: &str, now: i64) -> Result<()> {
    let mut sources = load_stored_sources(conn, track_id)?;
    if sources.is_empty() {
        conn.execute("DELETE FROM tracks WHERE id = ?1", [track_id])?;
        return Ok(());
    }
    let preferred_override = load_preferred_override(conn, track_id)?;
    let chosen_idx =
        apply_preferred_override(&mut sources, preferred_override.as_deref()).unwrap_or(0);
    let chosen = sources[chosen_idx].clone();

    let best_quality_idx = sources
        .iter()
        .enumerate()
        .max_by_key(|(i, source)| (quality_score(source), std::cmp::Reverse(*i)))
        .map(|(i, _)| i)
        .unwrap_or(0);
    let source_count = sources.len() as i64;
    let best_codec = sources[best_quality_idx].source.codec.clone();
    let best_sample_rate = sources.iter().filter_map(|s| s.source.sample_rate).max();
    let best_bit_depth = sources.iter().filter_map(|s| s.source.bit_depth).max();
    let best_bitrate = sources.iter().filter_map(|s| s.source.bitrate).max();
    let hires = is_hires_codec(best_codec.as_deref())
        || best_sample_rate.unwrap_or(0) > 48_000
        || best_bit_depth.unwrap_or(0) > 16;
    let has_embedded_cover = sources.iter().any(|s| s.source.has_embedded_cover);
    let has_embedded_lrc = sources.iter().any(|s| s.source.has_embedded_lrc);
    let mut has_sidecar = false;
    for source in &sources {
        if has_sidecar_lyrics(conn, &source.source.id)? {
            has_sidecar = true;
            break;
        }
    }
    let existing_cover_key: Option<String> = conn
        .query_row("SELECT cover_key FROM tracks WHERE id = ?1", [track_id], |row| row.get(0))
        .optional()?
        .flatten();
    let source_cover_key = chosen
        .cover_key
        .clone()
        .or_else(|| sources.iter().find_map(|s| s.cover_key.clone()));
    let cover_key = match existing_cover_key {
        Some(k) if k.starts_with("scraped:") => Some(k),
        _ => source_cover_key,
    };
    let preferred_source_id = if chosen.source.is_preferred {
        Some(chosen.source.id.clone())
    } else {
        None
    };
    let identity_title = normalize_identity(&chosen.title);
    let identity_artists = identity_artists(&chosen.artists);
    let identity_album = normalize_identity(chosen.album.as_deref().unwrap_or(""));
    let artists_json = serde_json::to_string(&chosen.artists)?;

    conn.execute(
        "UPDATE tracks SET title = ?2, identity_title = ?3, identity_artists = ?4, identity_album = ?5, artists_json = ?6, album = ?7, album_artist = ?8, genre = ?9, year = ?10, disc_no = ?11, track_no = ?12, duration_ms = ?13, has_embedded_cover = ?14, has_embedded_lrc = ?15, has_sidecar_lrc = ?16, preferred_source_id = ?17, source_count = ?18, best_codec = ?19, best_sample_rate = ?20, best_bit_depth = ?21, best_bitrate = ?22, multi_source = ?23, hires = ?24, cover_key = ?25, updated_at = ?26 WHERE id = ?1",
        params![
            track_id,
            chosen.title,
            identity_title,
            identity_artists,
            identity_album,
            artists_json,
            chosen.album,
            chosen.album_artist,
            chosen.genre,
            chosen.year,
            chosen.disc_no.map(i64::from),
            chosen.track_no.map(i64::from),
            chosen.source.duration_ms.unwrap_or(0),
            has_embedded_cover as i64,
            has_embedded_lrc as i64,
            has_sidecar as i64,
            preferred_source_id,
            source_count,
            best_codec,
            best_sample_rate,
            best_bit_depth,
            best_bitrate,
            (source_count > 1) as i64,
            hires as i64,
            cover_key,
            now,
        ],
    )?;
    sync_track_artists(conn, track_id, &chosen.artists, now)?;
    Ok(())
}

pub(crate) fn cleanup_orphan_tracks(conn: &Connection) -> Result<u64> {
    let removed = conn.execute(
        "DELETE FROM tracks WHERE NOT EXISTS (SELECT 1 FROM track_sources ts WHERE ts.track_id = tracks.id)",
        [],
    )?;
    conn.execute(
        "DELETE FROM artists WHERE NOT EXISTS (SELECT 1 FROM track_artists ta WHERE ta.artist_id = artists.id)",
        [],
    )?;
    conn.execute(
        "DELETE FROM artwork WHERE NOT EXISTS (SELECT 1 FROM tracks t WHERE t.cover_key = artwork.cover_key) AND NOT EXISTS (SELECT 1 FROM track_sources ts WHERE ts.cover_key = artwork.cover_key)",
        [],
    )?;
    Ok(removed as u64)
}

pub(crate) fn normalize_identity(raw: &str) -> String {
    raw.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

pub(crate) fn identity_artists(artists: &[String]) -> String {
    let mut normalized: Vec<String> = artists
        .iter()
        .map(|artist| normalize_identity(artist))
        .filter(|artist| !artist.is_empty())
        .collect();
    normalized.sort();
    normalized.dedup();
    normalized.join("/")
}

/// Conservative duration tolerance for cross-source track attachment:
/// max(2.5 s, 2% of the longer duration), capped at 10 s. Unknown durations
/// never attach.
pub(crate) fn duration_within_tolerance(a: i64, b: i64) -> bool {
    if a <= 0 || b <= 0 {
        return false;
    }
    let longest = a.max(b);
    let tolerance = (longest / 50).clamp(2_500, 10_000);
    (a - b).abs() <= tolerance
}
