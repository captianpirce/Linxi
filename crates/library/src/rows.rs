use crate::error::Result;
use crate::model::{category_from_str, online_from_str, scan_mode_from_str, subtype_from_str};
use rusqlite::{Connection, OptionalExtension, Row};
use serde_json::Value;
use sonora_core::{ProviderConfig, ScanRun, Track, TrackSource};
use std::collections::BTreeMap;

pub(crate) const PROVIDER_COLUMNS: &str = "id, category, subtype, display_name, config_json, enabled, online_state, last_check_at, last_error_code, priority, has_credentials, committed_scan_gen";

pub(crate) fn provider_from_row(row: &Row<'_>) -> rusqlite::Result<ProviderConfig> {
    let category: String = row.get(1)?;
    let subtype: String = row.get(2)?;
    let config_json: String = row.get(4)?;
    let enabled: i64 = row.get(5)?;
    let online_state: String = row.get(6)?;
    let config: BTreeMap<String, Value> = serde_json::from_str(&config_json).unwrap_or_default();
    Ok(ProviderConfig {
        id: row.get(0)?,
        category: category_from_str(&category),
        subtype: subtype_from_str(&subtype),
        display_name: row.get(3)?,
        config,
        enabled: enabled != 0,
        online_state: online_from_str(&online_state),
        last_check_at: row.get(7)?,
        last_error_code: row.get(8)?,
        priority: row.get(9)?,
        has_credentials: row.get::<_, i64>(10)? != 0,
        committed_scan_gen: row.get(11)?,
    })
}

pub(crate) const SCAN_RUN_COLUMNS: &str = "id, provider_id, mode, folder, generation, state, listed, changed, skipped, started_at, finished_at, error_code, error_message";

pub(crate) fn scan_run_from_row(row: &Row<'_>) -> rusqlite::Result<ScanRun> {
    let mode: String = row.get(2)?;
    Ok(ScanRun {
        id: row.get(0)?,
        provider_id: row.get(1)?,
        mode: scan_mode_from_str(&mode),
        folder: row.get(3)?,
        generation: row.get(4)?,
        state: row.get(5)?,
        listed: row.get::<_, i64>(6)? as u64,
        changed: row.get::<_, i64>(7)? as u64,
        skipped: row.get::<_, i64>(8)? as u64,
        started_at: row.get(9)?,
        finished_at: row.get(10)?,
        error_code: row.get(11)?,
        error_message: row.get(12)?,
    })
}

pub(crate) const TRACK_SELECT: &str = "SELECT t.id, t.title, t.artists_json, t.album, t.album_artist, t.genre, t.year, t.duration_ms, t.has_embedded_cover, t.has_embedded_lrc, t.has_sidecar_lrc, t.favorite, t.last_played_at, t.play_count, t.preferred_source_id, t.source_count, t.best_codec, t.best_sample_rate, t.best_bit_depth, t.best_bitrate, t.multi_source, t.hires, t.cover_key FROM tracks t";

pub(crate) fn track_from_row(row: &Row<'_>) -> rusqlite::Result<Track> {
    let artists_json: String = row.get(2)?;
    let artists: Vec<String> = serde_json::from_str(&artists_json).unwrap_or_default();
    Ok(Track {
        id: row.get(0)?,
        title: row.get(1)?,
        artists,
        album: row.get(3)?,
        album_artist: row.get(4)?,
        genre: row.get(5)?,
        year: row.get(6)?,
        duration_ms: row.get(7)?,
        has_embedded_cover: row.get::<_, i64>(8)? != 0,
        has_embedded_lrc: row.get::<_, i64>(9)? != 0,
        has_sidecar_lrc: row.get::<_, i64>(10)? != 0,
        favorite: row.get::<_, i64>(11)? != 0,
        last_played_at: row.get(12)?,
        play_count: row.get(13)?,
        preferred_source_id: row.get(14)?,
        source_count: row.get(15)?,
        best_codec: row.get(16)?,
        best_sample_rate: row.get(17)?,
        best_bit_depth: row.get(18)?,
        best_bitrate: row.get(19)?,
        multi_source: row.get::<_, i64>(20)? != 0,
        hires: row.get::<_, i64>(21)? != 0,
        cover_key: row.get(22)?,
    })
}

pub(crate) fn load_track(conn: &Connection, track_id: &str) -> Result<Option<Track>> {
    let sql = format!("{TRACK_SELECT} WHERE t.id = ?1");
    conn.query_row(&sql, [track_id], track_from_row)
        .optional_ext()
}

trait OptionalExt<T> {
    fn optional_ext(self) -> Result<Option<T>>;
}

impl<T> OptionalExt<T> for rusqlite::Result<T> {
    fn optional_ext(self) -> Result<Option<T>> {
        match self {
            Ok(value) => Ok(Some(value)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(err) => Err(err.into()),
        }
    }
}

/// Source row plus the private metadata needed for aggregation, snapshots and
/// source-level queries. `source.is_preferred`/`preferred_reason` are filled
/// by [`mark_preferred`].
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(crate) struct StoredSource {
    pub source: TrackSource,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub disc_no: Option<u32>,
    pub track_no: Option<u32>,
    pub container: Option<String>,
    pub cover_key: Option<String>,
    pub last_seen_gen: i64,
    pub fingerprint: String,
    pub priority: i64,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

const STORED_SOURCE_SELECT: &str = "SELECT ts.id, ts.track_id, ts.provider_id, p.display_name, p.category, p.subtype, ts.remote_key, ts.remote_path, ts.file_size, ts.mtime_ms, ts.etag, ts.codec, ts.sample_rate, ts.bit_depth, ts.bitrate, ts.channels, ts.replay_gain_track_db, ts.replay_gain_track_peak, ts.replay_gain_album_db, ts.replay_gain_album_peak, ts.duration_ms, ts.has_embedded_cover, ts.has_embedded_lrc, ts.online, p.priority, p.enabled, ts.title, ts.artists_json, ts.album, ts.album_artist, ts.genre, ts.year, ts.disc_no, ts.track_no, ts.container, ts.cover_key, ts.last_seen_gen, ts.fingerprint, ts.created_at, ts.updated_at FROM track_sources ts JOIN providers p ON p.id = ts.provider_id";

fn stored_source_from_row(row: &Row<'_>) -> rusqlite::Result<StoredSource> {
    let category: String = row.get(4)?;
    let subtype: String = row.get(5)?;
    let online_db: i64 = row.get(23)?;
    let priority: i64 = row.get(24)?;
    let enabled_db: i64 = row.get(25)?;
    let artists_json: String = row.get(27)?;
    let enabled = enabled_db != 0;
    let source = TrackSource {
        id: row.get(0)?,
        track_id: row.get(1)?,
        provider_id: row.get(2)?,
        provider_name: row.get(3)?,
        category: category_from_str(&category),
        subtype: subtype_from_str(&subtype),
        remote_key: row.get(6)?,
        remote_path: row.get(7)?,
        file_size: row.get(8)?,
        mtime_ms: row.get(9)?,
        etag: row.get(10)?,
        codec: row.get(11)?,
        sample_rate: row.get(12)?,
        bit_depth: row.get(13)?,
        bitrate: row.get(14)?,
        channels: row.get(15)?,
        replay_gain_track_db: row.get(16)?,
        replay_gain_track_peak: row.get(17)?,
        replay_gain_album_db: row.get(18)?,
        replay_gain_album_peak: row.get(19)?,
        duration_ms: row.get(20)?,
        has_embedded_cover: row.get::<_, i64>(21)? != 0,
        has_embedded_lrc: row.get::<_, i64>(22)? != 0,
        online: online_db != 0 && enabled,
        is_preferred: false,
        preferred_reason: None,
    };
    Ok(StoredSource {
        source,
        priority,
        enabled,
        title: row.get(26)?,
        artists: serde_json::from_str(&artists_json).unwrap_or_default(),
        album: row.get(28)?,
        album_artist: row.get(29)?,
        genre: row.get(30)?,
        year: row.get(31)?,
        disc_no: row
            .get::<_, Option<i64>>(32)?
            .and_then(|v| u32::try_from(v).ok()),
        track_no: row
            .get::<_, Option<i64>>(33)?
            .and_then(|v| u32::try_from(v).ok()),
        container: row.get(34)?,
        cover_key: row.get(35)?,
        last_seen_gen: row.get(36)?,
        fingerprint: row.get(37)?,
        created_at: row.get(38)?,
        updated_at: row.get(39)?,
    })
}

pub(crate) fn load_stored_sources(conn: &Connection, track_id: &str) -> Result<Vec<StoredSource>> {
    let sql =
        format!("{STORED_SOURCE_SELECT} WHERE ts.track_id = ?1 ORDER BY ts.created_at, ts.id");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([track_id], stored_source_from_row)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}

pub(crate) fn quality_score(source: &StoredSource) -> i64 {
    let sample_rate = source.source.sample_rate.unwrap_or(0).max(0);
    let bit_depth = source.source.bit_depth.unwrap_or(16).max(16);
    let bitrate = source.source.bitrate.unwrap_or(0).max(0);
    sample_rate
        .saturating_mul(bit_depth)
        .saturating_mul(100)
        .saturating_add(bitrate)
}

fn rank(source: &StoredSource, online_only: bool) -> Option<(i64, i64)> {
    if online_only && !source.source.online {
        return None;
    }
    Some((source.priority, quality_score(source)))
}

/// Mark the best online source as preferred and return the index whose
/// metadata should back the logical track. When every source is offline, the
/// best offline source is used only as a metadata fallback (nothing is marked
/// preferred).
pub(crate) fn mark_preferred(sources: &mut [StoredSource]) -> Option<usize> {
    let best_online = sources
        .iter()
        .enumerate()
        .filter_map(|(i, source)| rank(source, true).map(|r| (i, r)))
        .max_by(|(ia, ra), (ib, rb)| ra.cmp(rb).then_with(|| ib.cmp(ia)))
        .map(|(i, _)| i);
    let metadata_idx = best_online.or_else(|| {
        sources
            .iter()
            .enumerate()
            .filter_map(|(i, source)| rank(source, false).map(|r| (i, r)))
            .max_by(|(ia, ra), (ib, rb)| ra.cmp(rb).then_with(|| ib.cmp(ia)))
            .map(|(i, _)| i)
    });
    for (i, source) in sources.iter_mut().enumerate() {
        let preferred = Some(i) == best_online;
        source.source.is_preferred = preferred;
        source.source.preferred_reason = if preferred {
            Some(format!(
                "provider priority {} · {} · {} Hz",
                source.priority,
                source.source.codec.as_deref().unwrap_or("unknown codec"),
                source.source.sample_rate.unwrap_or(0)
            ))
        } else {
            None
        };
    }
    metadata_idx
}

pub(crate) fn load_preferred_override(conn: &Connection, track_id: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT preferred_source_override FROM tracks WHERE id = ?1",
            [track_id],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()?
        .flatten())
}

/// Apply the user's remembered source choice when that source is still
/// online. Otherwise fall back to the computed preferred source.
pub(crate) fn apply_preferred_override(
    sources: &mut [StoredSource],
    override_id: Option<&str>,
) -> Option<usize> {
    let fallback = mark_preferred(sources);
    let Some(override_id) = override_id else {
        return fallback;
    };
    let Some(chosen) = sources
        .iter()
        .position(|source| source.source.id == override_id && source.source.online)
    else {
        return fallback;
    };
    for (index, source) in sources.iter_mut().enumerate() {
        let preferred = index == chosen;
        source.source.is_preferred = preferred;
        source.source.preferred_reason = preferred.then(|| "用户选择的默认音源".to_string());
    }
    Some(chosen)
}
