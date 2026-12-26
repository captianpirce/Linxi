//! Opt-in, manually controlled metadata enrichment.
//!
//! Priority: QQ Music (default #1) -> NetEase Cloud Music (#2) -> overseas
//! sources (LRCLIB / iTunes / MusicBrainz / AcoustID). No function here writes
//! audio files or contacts a provider unless `ScraperConfig::enabled` is true.

pub mod netease;
pub mod qqmusic;
pub mod scorer;

use serde::{Deserialize, Serialize};
use sonora_core::{ScrapeMode, ScraperConfig};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScrapeQuery {
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub duration_ms: i64,
    /// Chromaprint fingerprint supplied by a caller that has already computed one.
    pub fingerprint: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ScrapeCandidate {
    pub source: String,
    pub song_id: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub duration_ms: i64,
    pub cover_url: Option<String>,
    pub lyrics: Option<String>,
    pub lyrics_synced: bool,
    pub score: i32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProposedMetadata {
    pub title: Option<String>,
    pub artists: Vec<String>,
    pub cover_url: Option<String>,
    pub lyrics: Option<String>,
    pub lyrics_synced: bool,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub sources: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScrapeOutcome {
    pub status: String,
    pub message: String,
    pub metadata: Option<ProposedMetadata>,
}

fn get_json<T: serde::de::DeserializeOwned>(
    url: &str,
    query: &[(&str, String)],
    timeout_ms: u64,
) -> Option<T> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(timeout_ms.clamp(500, 30_000)))
        .user_agent("Linxi/0.1.0 (local desktop music player; manual metadata lookup)")
        .build()
        .ok()?;
    let response = client.get(url).query(query).send().ok()?;
    if !response.status().is_success() {
        return None;
    }
    response.json::<T>().ok()
}

fn upgrade_cover_url(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if let Some(rest) = trimmed.strip_prefix("https://") {
        return Some(format!("https://{rest}"));
    }
    if trimmed.starts_with("http://y.qq.com/")
        || trimmed.starts_with("http://y.gtimg.cn/")
        || trimmed.starts_with("http://p1.music.126.net/")
        || trimmed.starts_with("http://p2.music.126.net/")
        || trimmed.starts_with("http://p3.music.126.net/")
        || trimmed.starts_with("http://p4.music.126.net/")
    {
        return Some(trimmed.replacen("http://", "https://", 1));
    }
    None
}

fn try_fetch_cover(client: &reqwest::blocking::Client, url: &str) -> Option<(String, Vec<u8>)> {
    let mut req = client.get(url);
    if url.contains("y.qq.com") || url.contains("y.gtimg.cn") {
        req = req.header("Referer", "https://y.qq.com/");
    } else if url.contains("music.126.net") {
        req = req.header("Referer", "https://music.163.com/");
    }
    let response = req.send().ok()?;
    if !response.status().is_success() || response.content_length().unwrap_or(0) > 8 * 1024 * 1024 {
        return None;
    }
    let mime = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)?
        .to_str()
        .ok()?
        .split(';')
        .next()?
        .trim()
        .to_ascii_lowercase();
    let normalized_mime = match mime.as_str() {
        "image/jpeg" | "image/jpg" => "image/jpeg",
        "image/png" => "image/png",
        "image/webp" => "image/webp",
        _ => return None,
    };
    let bytes = response.bytes().ok()?;
    if bytes.is_empty() || bytes.len() > 8 * 1024 * 1024 {
        return None;
    }
    Some((normalized_mime.to_string(), bytes.to_vec()))
}

/// Download a proposed cover into memory with a hard 8 MiB ceiling. For QQ
/// Music covers, automatically falls back from 800x800 -> 500x500 -> 300x300.
pub fn download_cover(url: &str, timeout_ms: u64) -> Option<(String, Vec<u8>)> {
    let primary = upgrade_cover_url(url)?;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(timeout_ms.clamp(500, 30_000)))
        .user_agent("Linxi/0.1.0 (local desktop music player; manual metadata lookup)")
        .build()
        .ok()?;
    if let Some(res) = try_fetch_cover(&client, &primary) {
        return Some(res);
    }
    if primary.contains("T002R800x800M000") {
        for size in ["T002R500x500M000", "T002R300x300M000"] {
            let fallback = primary.replace("T002R800x800M000", size);
            if let Some(res) = try_fetch_cover(&client, &fallback) {
                return Some(res);
            }
        }
    }
    None
}

/// Per-source minimum request interval. Each source has its own clock so a
/// slow provider never delays an unrelated provider.
pub struct RateLimitedClient {
    next_allowed: Mutex<HashMap<&'static str, Instant>>,
    intervals: HashMap<&'static str, Duration>,
}

impl RateLimitedClient {
    pub fn new() -> Self {
        Self {
            next_allowed: Mutex::new(HashMap::new()),
            intervals: HashMap::from([
                ("qqmusic", Duration::from_millis(450)),
                ("netease", Duration::from_millis(500)),
                ("lrclib", Duration::from_millis(400)),
                ("itunes", Duration::from_millis(500)),
                ("musicbrainz", Duration::from_millis(1100)),
                ("acoustid", Duration::from_millis(1200)),
            ]),
        }
    }

    pub fn acquire(&self, source: &'static str) {
        let interval = self
            .intervals
            .get(source)
            .copied()
            .unwrap_or(Duration::from_secs(1));
        let now = Instant::now();
        let wait = {
            let mut next = self.next_allowed.lock().unwrap_or_else(|e| e.into_inner());
            let at = next.get(source).copied().unwrap_or(now);
            next.insert(source, at.max(now) + interval);
            at.saturating_duration_since(now)
        };
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
    }
}

impl Default for RateLimitedClient {
    fn default() -> Self {
        Self::new()
    }
}

fn shared_rate_limiter() -> &'static RateLimitedClient {
    static LIMITER: OnceLock<RateLimitedClient> = OnceLock::new();
    LIMITER.get_or_init(RateLimitedClient::new)
}

#[derive(Deserialize)]
struct LrclibItem {
    #[serde(default)]
    synced_lyrics: Option<String>,
    #[serde(default)]
    plain_lyrics: Option<String>,
    #[serde(default)]
    instrumental: bool,
}

fn lrclib(query: &ScrapeQuery, timeout: u64) -> Option<(String, bool)> {
    let artist = query.artists.join(" ");
    let mut params = vec![("track_name", query.title.clone()), ("artist_name", artist)];
    if let Some(album) = &query.album {
        if !album.is_empty() {
            params.push(("album_name", album.clone()));
        }
    }
    let items: Vec<LrclibItem> = get_json("https://lrclib.net/api/search", &params, timeout)?;
    let item = items
        .into_iter()
        .find(|item| !item.instrumental && (item.synced_lyrics.is_some() || item.plain_lyrics.is_some()))?;
    if let Some(text) = item.synced_lyrics.filter(|s| !s.trim().is_empty()) {
        return Some((text, true));
    }
    item.plain_lyrics
        .filter(|s| !s.trim().is_empty())
        .map(|text| (text, false))
}

#[derive(Deserialize)]
struct ItunesResponse {
    #[serde(default)]
    results: Vec<ItunesItem>,
}

#[derive(Deserialize)]
#[allow(non_snake_case)]
struct ItunesItem {
    #[serde(default)]
    trackId: Option<i64>,
    #[serde(default)]
    trackName: Option<String>,
    #[serde(default)]
    artworkUrl600: Option<String>,
    #[serde(default)]
    artworkUrl100: Option<String>,
    #[serde(default)]
    primaryGenreName: Option<String>,
    #[serde(default)]
    releaseDate: Option<String>,
    #[serde(default)]
    collectionName: Option<String>,
    #[serde(default)]
    artistName: Option<String>,
    #[serde(default)]
    trackTimeMillis: Option<i64>,
}

fn parse_year(raw: &str) -> Option<i32> {
    let head = raw.trim().get(0..4)?;
    head.parse::<i32>()
        .ok()
        .filter(|year| (1000..=9999).contains(year))
}

fn itunes_candidates(query: &ScrapeQuery, timeout: u64) -> Vec<ScrapeCandidate> {
    let term = format!("{} {}", query.title, query.artists.join(" "));
    let Some(response) = get_json::<ItunesResponse>(
        "https://itunes.apple.com/search",
        &[
            ("term", term),
            ("media", "music".into()),
            ("entity", "song".into()),
            ("limit", "6".into()),
        ],
        timeout,
    ) else {
        return Vec::new();
    };
    response
        .results
        .into_iter()
        .filter_map(|item| {
            let title = item.trackName?.trim().to_string();
            if title.is_empty() {
                return None;
            }
            let artist_name = item.artistName.unwrap_or_default();
            let artists: Vec<String> = artist_name
                .split([',', '&'])
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            Some(ScrapeCandidate {
                source: "itunes".into(),
                song_id: item.trackId.map(|i| i.to_string()).unwrap_or_default(),
                title,
                artists,
                album: item.collectionName,
                album_artist: None,
                year: item.releaseDate.as_deref().and_then(parse_year),
                genre: item.primaryGenreName,
                duration_ms: item.trackTimeMillis.unwrap_or(0).max(0),
                cover_url: item.artworkUrl600.or(item.artworkUrl100),
                lyrics: None,
                lyrics_synced: false,
                score: 0,
            })
        })
        .collect()
}

#[derive(Deserialize)]
struct MbResponse {
    #[serde(default)]
    recordings: Vec<MbRecording>,
}

#[derive(Deserialize)]
struct MbRecording {
    #[serde(default)]
    releases: Vec<MbRelease>,
}

#[derive(Deserialize)]
struct MbRelease {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    date: Option<String>,
}

fn musicbrainz(query: &ScrapeQuery, timeout: u64) -> Option<(Option<String>, Option<i32>)> {
    let lucene = format!(
        "recording:\"{}\" AND artist:\"{}\"",
        query.title.replace('"', ""),
        query.artists.join(" ").replace('"', "")
    );
    let response: MbResponse = get_json(
        "https://musicbrainz.org/ws/2/recording",
        &[("query", lucene), ("fmt", "json".into()), ("limit", "5".into())],
        timeout,
    )?;
    let release = response.recordings.into_iter().flat_map(|r| r.releases).next()?;
    let year = release.date.and_then(|date| parse_year(&date));
    Some((release.title.filter(|s| !s.trim().is_empty()), year))
}

#[derive(Deserialize)]
struct AcoustIdResponse {
    #[serde(default)]
    status: String,
    #[serde(default)]
    results: Vec<AcoustIdResult>,
}

#[derive(Deserialize)]
struct AcoustIdResult {
    #[serde(default)]
    recordings: Vec<AcoustIdRecording>,
}

#[derive(Deserialize)]
struct AcoustIdRecording {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    releasegroups: Vec<AcoustIdRelease>,
}

#[derive(Deserialize)]
struct AcoustIdRelease {
    #[serde(default)]
    title: Option<String>,
}

/// AcoustID requires a real Chromaprint fingerprint; when none is supplied the
/// source is skipped rather than sending fabricated data.
pub fn acoustid_lookup(
    fingerprint: &str,
    duration_seconds: u32,
    client_key: &str,
) -> Option<(Option<String>, Option<String>)> {
    if fingerprint.trim().is_empty() || client_key.trim().is_empty() || duration_seconds == 0 {
        return None;
    }
    let response: AcoustIdResponse = get_json(
        "https://api.acoustid.org/v2/lookup",
        &[
            ("client", client_key.to_string()),
            ("meta", "recordings+releasegroups".into()),
            ("duration", duration_seconds.to_string()),
            ("fingerprint", fingerprint.to_string()),
        ],
        5000,
    )?;
    if response.status != "ok" {
        return None;
    }
    let recording = response.results.into_iter().flat_map(|r| r.recordings).next()?;
    let album = recording
        .releasegroups
        .into_iter()
        .next()
        .and_then(|r| r.title);
    Some((recording.title, album))
}

/// Search ranked metadata candidates across enabled sources. Returns an error
/// if scraping is disabled (`config.enabled == false`).
pub fn search_candidates(
    config: &ScraperConfig,
    query: &ScrapeQuery,
    source_filter: Option<&str>,
) -> Result<Vec<ScrapeCandidate>, String> {
    if !config.enabled {
        return Err("元数据刮削默认关闭，请先在设置中启用".into());
    }
    if query.title.trim().is_empty() {
        return Ok(Vec::new());
    }
    let limiter = shared_rate_limiter();
    let filter = source_filter.unwrap_or("all").trim().to_ascii_lowercase();
    let want_qq = matches!(filter.as_str(), "all" | "" | "qqmusic")
        && (filter == "qqmusic" || config.sources.qqmusic);
    let want_ne = matches!(filter.as_str(), "all" | "" | "netease")
        && (filter == "netease" || config.sources.netease);
    let want_itunes = matches!(filter.as_str(), "all" | "" | "overseas" | "itunes")
        && (filter == "itunes" || filter == "overseas" || config.sources.itunes);

    let mut all = Vec::new();
    if want_qq {
        limiter.acquire("qqmusic");
        all.extend(qqmusic::search(
            &query.title,
            &query.artists,
            config.request_timeout_ms,
        ));
    }
    if want_ne {
        limiter.acquire("netease");
        all.extend(netease::search(
            &query.title,
            &query.artists,
            config.request_timeout_ms,
        ));
    }
    if want_itunes {
        limiter.acquire("itunes");
        all.extend(itunes_candidates(query, config.request_timeout_ms));
    }

    let primary = config.primary_source.trim().to_ascii_lowercase();
    for cand in &mut all {
        cand.score = scorer::score_candidate(query, cand, &primary);
    }
    all.sort_by_key(|a| std::cmp::Reverse(a.score));
    Ok(all)
}

/// Fetch lyrics for a specific candidate (`qqmusic` or `netease`). Strictly
/// gated by `config.enabled`.
pub fn fetch_candidate_lyrics(
    config: &ScraperConfig,
    source: &str,
    song_id: &str,
) -> Option<(String, bool)> {
    if !config.enabled {
        return None;
    }
    match source {
        "qqmusic" => qqmusic::fetch_lyrics(song_id, config.request_timeout_ms),
        "netease" => netease::fetch_lyrics(song_id, config.request_timeout_ms),
        _ => None,
    }
}

fn source_order(primary: &str) -> Vec<&'static str> {
    match primary.trim().to_ascii_lowercase().as_str() {
        "netease" => vec!["netease", "qqmusic", "overseas"],
        "overseas" => vec!["overseas", "qqmusic", "netease"],
        _ => vec!["qqmusic", "netease", "overseas"],
    }
}

/// Fetch proposed metadata automatically for a single track (QQ Music first by
/// default). Individual provider failures are skipped without affecting others;
/// no request is made while the feature is disabled.
pub fn propose(config: &ScraperConfig, query: &ScrapeQuery, manual: bool) -> ScrapeOutcome {
    if !config.enabled {
        return ScrapeOutcome {
            status: "disabled".into(),
            message: "元数据刮削默认关闭，未发起网络请求".into(),
            metadata: None,
        };
    }
    if config.mode == ScrapeMode::ManualOnly && !manual {
        return ScrapeOutcome {
            status: "skipped".into(),
            message: "仅手动触发模式未执行".into(),
            metadata: None,
        };
    }
    if query.title.trim().is_empty() {
        return ScrapeOutcome {
            status: "skipped".into(),
            message: "缺少可用于搜索的标题".into(),
            metadata: None,
        };
    }

    let limiter = shared_rate_limiter();
    let mut out = ProposedMetadata::default();
    let primary = config.primary_source.trim().to_ascii_lowercase();

    let needs_ta = config.fields.title_artist;
    let needs_cover = config.fields.cover;
    let needs_lyrics = config.fields.lyrics;
    let needs_album = config.fields.album_meta;
    let needs_gy = config.fields.genre_year;

    let all_satisfied = |m: &ProposedMetadata| {
        (!needs_ta || (m.title.is_some() && !m.artists.is_empty()))
            && (!needs_cover || m.cover_url.is_some())
            && (!needs_lyrics || m.lyrics.is_some())
            && (!needs_album || m.album.is_some())
            && (!needs_gy || m.year.is_some())
    };

    for group in source_order(&primary) {
        if all_satisfied(&out) && !out.sources.is_empty() {
            break;
        }
        match group {
            "qqmusic" if config.sources.qqmusic => {
                limiter.acquire("qqmusic");
                let mut list = qqmusic::search(
                    &query.title,
                    &query.artists,
                    config.request_timeout_ms,
                );
                for c in &mut list {
                    c.score = scorer::score_candidate(query, c, &primary);
                }
                list.sort_by_key(|a| std::cmp::Reverse(a.score));
                if let Some(best) = list.into_iter().next().filter(|c| c.score >= 30) {
                    let mut used = false;
                    if needs_ta && out.title.is_none() && !best.title.trim().is_empty() {
                        out.title = Some(best.title.trim().to_string());
                        used = true;
                    }
                    if needs_ta && out.artists.is_empty() && !best.artists.is_empty() {
                        out.artists = best.artists.clone();
                        used = true;
                    }
                    if needs_cover && out.cover_url.is_none() && best.cover_url.is_some() {
                        out.cover_url = best.cover_url.clone();
                        used = true;
                    }
                    if needs_album && out.album.is_none() && best.album.is_some() {
                        out.album = best.album.clone();
                        used = true;
                    }
                    if needs_album && out.album_artist.is_none() && best.album_artist.is_some() {
                        out.album_artist = best.album_artist.clone();
                        used = true;
                    }
                    if needs_gy && out.year.is_none() && best.year.is_some() {
                        out.year = best.year;
                        used = true;
                    }
                    if needs_lyrics && out.lyrics.is_none() {
                        limiter.acquire("qqmusic");
                        if let Some((lrc, synced)) = qqmusic::fetch_lyrics(
                            &best.song_id,
                            config.request_timeout_ms,
                        ) {
                            out.lyrics = Some(lrc);
                            out.lyrics_synced = synced;
                            used = true;
                        }
                    }
                    if used && !out.sources.iter().any(|s| s == "qqmusic") {
                        out.sources.push("qqmusic".into());
                    }
                }
            }
            "netease" if config.sources.netease => {
                limiter.acquire("netease");
                let mut list = netease::search(&query.title, &query.artists, config.request_timeout_ms);
                for c in &mut list {
                    c.score = scorer::score_candidate(query, c, &primary);
                }
                list.sort_by_key(|a| std::cmp::Reverse(a.score));
                if let Some(best) = list.into_iter().next().filter(|c| c.score >= 30) {
                    let mut used = false;
                    if needs_ta && out.title.is_none() && !best.title.trim().is_empty() {
                        out.title = Some(best.title.trim().to_string());
                        used = true;
                    }
                    if needs_ta && out.artists.is_empty() && !best.artists.is_empty() {
                        out.artists = best.artists.clone();
                        used = true;
                    }
                    if needs_cover && out.cover_url.is_none() && best.cover_url.is_some() {
                        out.cover_url = best.cover_url.clone();
                        used = true;
                    }
                    if needs_album && out.album.is_none() && best.album.is_some() {
                        out.album = best.album.clone();
                        used = true;
                    }
                    if needs_album && out.album_artist.is_none() && best.album_artist.is_some() {
                        out.album_artist = best.album_artist.clone();
                        used = true;
                    }
                    if needs_gy && out.year.is_none() && best.year.is_some() {
                        out.year = best.year;
                        used = true;
                    }
                    if needs_lyrics && out.lyrics.is_none() {
                        limiter.acquire("netease");
                        if let Some((lrc, synced)) =
                            netease::fetch_lyrics(&best.song_id, config.request_timeout_ms)
                        {
                            out.lyrics = Some(lrc);
                            out.lyrics_synced = synced;
                            used = true;
                        }
                    }
                    if used && !out.sources.iter().any(|s| s == "netease") {
                        out.sources.push("netease".into());
                    }
                }
            }
            "overseas" => {
                if needs_lyrics && out.lyrics.is_none() && config.sources.lrclib {
                    limiter.acquire("lrclib");
                    if let Some((text, synced)) = lrclib(query, config.request_timeout_ms) {
                        out.lyrics = Some(text);
                        out.lyrics_synced = synced;
                        out.sources.push("lrclib".into());
                    }
                }
                if config.sources.itunes
                    && ((needs_ta && (out.title.is_none() || out.artists.is_empty()))
                        || (needs_cover && out.cover_url.is_none())
                        || (needs_gy && (out.genre.is_none() || out.year.is_none()))
                        || (needs_album && out.album.is_none()))
                {
                    limiter.acquire("itunes");
                    let mut list = itunes_candidates(query, config.request_timeout_ms);
                    for c in &mut list {
                        c.score = scorer::score_candidate(query, c, &primary);
                    }
                    list.sort_by_key(|a| std::cmp::Reverse(a.score));
                    if let Some(best) = list.into_iter().next().filter(|c| c.score >= 25) {
                        let mut used = false;
                        if needs_ta && out.title.is_none() && !best.title.trim().is_empty() {
                            out.title = Some(best.title.trim().to_string());
                            used = true;
                        }
                        if needs_ta && out.artists.is_empty() && !best.artists.is_empty() {
                            out.artists = best.artists.clone();
                            used = true;
                        }
                        if needs_cover && out.cover_url.is_none() && best.cover_url.is_some() {
                            out.cover_url = best.cover_url;
                            used = true;
                        }
                        if needs_gy && out.genre.is_none() && best.genre.is_some() {
                            out.genre = best.genre;
                            used = true;
                        }
                        if needs_gy && out.year.is_none() && best.year.is_some() {
                            out.year = best.year;
                            used = true;
                        }
                        if needs_album && out.album.is_none() && best.album.is_some() {
                            out.album = best.album;
                            used = true;
                        }
                        if used && !out.sources.iter().any(|s| s == "itunes") {
                            out.sources.push("itunes".into());
                        }
                    }
                }
                if config.sources.musicbrainz
                    && ((needs_album && out.album.is_none()) || (needs_gy && out.year.is_none()))
                {
                    limiter.acquire("musicbrainz");
                    if let Some((album, year)) = musicbrainz(query, config.request_timeout_ms) {
                        let mut used = false;
                        if needs_album && out.album.is_none() && album.is_some() {
                            out.album = album;
                            used = true;
                        }
                        if needs_gy && out.year.is_none() && year.is_some() {
                            out.year = year;
                            used = true;
                        }
                        if used && !out.sources.iter().any(|s| s == "musicbrainz") {
                            out.sources.push("musicbrainz".into());
                        }
                    }
                }
                if config.sources.acoustid && needs_album && out.album.is_none() {
                    if let Some(fp) = &query.fingerprint {
                        limiter.acquire("acoustid");
                        let seconds = (query.duration_ms.max(0) / 1000).min(u32::MAX as i64) as u32;
                        if let Some((_, Some(album))) =
                            acoustid_lookup(fp, seconds, &config.acoustid_client_key)
                        {
                            if !album.trim().is_empty() && out.album.is_none() {
                                out.album = Some(album);
                                if !out.sources.iter().any(|s| s == "acoustid") {
                                    out.sources.push("acoustid".into());
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    if out.sources.is_empty() {
        ScrapeOutcome {
            status: "no_match".into(),
            message: "所选数据源未返回高匹配度结果".into(),
            metadata: None,
        }
    } else {
        ScrapeOutcome {
            status: "ok".into(),
            message: format!("已从 {} 获取候选元数据", out.sources.join(", ")),
            metadata: Some(out),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_strictly_disabled() {
        let cfg = ScraperConfig::default();
        assert!(!cfg.enabled, "metadata scraper must default to disabled");
        assert_eq!(cfg.primary_source, "qqmusic");
        assert!(!cfg.write_back_local);
        assert!(!cfg.write_back_nas);
        let outcome = propose(
            &cfg,
            &ScrapeQuery {
                title: "Test".into(),
                ..Default::default()
            },
            true,
        );
        assert_eq!(outcome.status, "disabled");
        assert!(outcome.metadata.is_none());
        assert!(search_candidates(&cfg, &ScrapeQuery { title: "Test".into(), ..Default::default() }, None).is_err());
    }

    #[test]
    fn upgrade_cover_url_upgrades_qq_and_netease_http_hosts() {
        assert_eq!(
            upgrade_cover_url("http://y.gtimg.cn/music/photo_new/T002R800x800M000abc.jpg").as_deref(),
            Some("https://y.gtimg.cn/music/photo_new/T002R800x800M000abc.jpg")
        );
        assert_eq!(
            upgrade_cover_url("http://y.qq.com/music/photo_new/abc.jpg").as_deref(),
            Some("https://y.qq.com/music/photo_new/abc.jpg")
        );
        assert_eq!(
            upgrade_cover_url("http://p2.music.126.net/abc/def.jpg").as_deref(),
            Some("https://p2.music.126.net/abc/def.jpg")
        );
        assert_eq!(
            upgrade_cover_url("https://example.com/cover.jpg").as_deref(),
            Some("https://example.com/cover.jpg")
        );
        assert_eq!(upgrade_cover_url("http://example.com/cover.jpg"), None);
    }

    #[test]
    fn qqmusic_and_netease_scoring_prefers_exact_artist_and_duration() {
        let q = ScrapeQuery {
            title: "晴天 (Hi-Res)".into(),
            artists: vec!["周杰伦".into()],
            album: Some("叶惠美".into()),
            duration_ms: 269_000,
            fingerprint: None,
        };
        let exact_qq = ScrapeCandidate {
            source: "qqmusic".into(),
            song_id: "0039MnYb0qxYhV".into(),
            title: "晴天".into(),
            artists: vec!["周杰伦".into()],
            album: Some("叶惠美".into()),
            duration_ms: 269_500,
            ..Default::default()
        };
        let wrong_artist = ScrapeCandidate {
            source: "netease".into(),
            song_id: "999".into(),
            title: "晴天 (伴奏)".into(),
            artists: vec!["某翻唱歌手".into()],
            album: Some("翻唱集".into()),
            duration_ms: 240_000,
            ..Default::default()
        };
        let s1 = scorer::score_candidate(&q, &exact_qq, "qqmusic");
        let s2 = scorer::score_candidate(&q, &wrong_artist, "qqmusic");
        assert!(s1 >= 100, "exact QQ match should score high, got {s1}");
        assert!(s1 > s2 + 50, "exact match ({s1}) should far beat wrong artist ({s2})");
    }

    #[test]
    fn merge_bilingual_lrc_aligns_matching_timestamps() {
        let orig = "[00:01.00]Hello world\n[00:05.20]Good night";
        let trans = "[00:01.05]你好世界\n[00:05.20]晚安";
        let merged = scorer::merge_bilingual_lrc(orig, Some(trans));
        assert!(merged.contains("[00:01.00]Hello world\n[00:01.00]你好世界"));
        assert!(merged.contains("[00:05.20]Good night\n[00:05.20]晚安"));
    }

    #[test]
    fn netease_linuxapi_aes_ecb_outputs_valid_uppercase_hex() {
        let hex = netease::linux_encrypt_hex(r#"{"method":"POST","url":"https://music.163.com/api/cloudsearch/pc","params":{}}"#);
        assert!(!hex.is_empty());
        assert_eq!(hex.len() % 32, 0, "AES-128-ECB output must be 16-byte block aligned");
        assert!(hex.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase()));
    }

    #[test]
    fn qqmusic_json_parser_extracts_hd_cover_year_and_duration() {
        let sample = r#"{
            "music.search.SearchCgiService.DoSearchForQQMusicDesktop": {
                "data": {
                    "body": {
                        "song": {
                            "list": [{
                                "mid": "0039MnYb0qxYhV",
                                "title": "晴天",
                                "singer": [{"name": "周杰伦"}],
                                "album": {"title": "叶惠美", "mid": "000MkMni19ClKG"},
                                "time_public": "2003-07-31",
                                "interval": 269
                            }]
                        }
                    }
                }
            }
        }"#;
        let items = qqmusic::parse_search_json(sample);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].source, "qqmusic");
        assert_eq!(items[0].year, Some(2003));
        assert_eq!(items[0].duration_ms, 269_000);
        assert_eq!(
            items[0].cover_url.as_deref(),
            Some("https://y.qq.com/music/photo_new/T002R800x800M000000MkMni19ClKG.jpg")
        );
    }

    #[test]
    fn qqmusic_json_parser_tolerates_explicit_null_fields() {
        let sample = r#"{
            "music.search.SearchCgiService.DoSearchForQQMusicDesktop": {
                "data": {
                    "body": {
                        "song": {
                            "list": [
                                {
                                    "mid": "001NullOk",
                                    "title": "Test Null",
                                    "singer": [{"name": null}, {"name": "Artist A"}],
                                    "album": null,
                                    "time_public": null,
                                    "interval": null
                                },
                                {
                                    "mid": null,
                                    "title": "Should Skip"
                                }
                            ]
                        }
                    }
                }
            }
        }"#;
        let items = qqmusic::parse_search_json(sample);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].song_id, "001NullOk");
        assert_eq!(items[0].artists, vec!["Artist A"]);
        assert_eq!(items[0].album, None);
        assert_eq!(items[0].year, None);
        assert_eq!(items[0].duration_ms, 0);
    }

    #[test]
    fn netease_json_parser_tolerates_explicit_null_fields() {
        let sample = r#"{
            "result": {
                "songs": [
                    {
                        "id": 42,
                        "name": "Night Song",
                        "ar": [{"name": null}, {"name": "NE Artist"}],
                        "al": {"name": "Night Album", "picUrl": null},
                        "publishTime": null,
                        "dt": null
                    },
                    {
                        "id": 43,
                        "name": null,
                        "al": null
                    }
                ]
            }
        }"#;
        let items = netease::parse_search_json(sample);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].song_id, "42");
        assert_eq!(items[0].artists, vec!["NE Artist"]);
        assert_eq!(items[0].album.as_deref(), Some("Night Album"));
        assert_eq!(items[0].cover_url, None);
        assert_eq!(items[0].year, None);
        assert_eq!(items[0].duration_ms, 0);
    }

    #[test]
    fn qqmusic_soso_parser_extracts_candidates_and_tolerates_nulls() {
        let sample = r#"{
            "code": 0,
            "data": {
                "song": {
                    "list": [
                        {
                            "songmid": "0039MnYb0qxYhV",
                            "songname": "晴天",
                            "singer": [{"name": "周杰伦"}, {"name": null}],
                            "albumname": "叶惠美",
                            "albummid": "000MkMni19ClKG",
                            "interval": 269,
                            "pubtime": 1059580800
                        },
                        {
                            "songmid": "001NullSoso",
                            "songname": "Null Fields Song",
                            "singer": null,
                            "albumname": null,
                            "albummid": null,
                            "interval": null,
                            "pubtime": null
                        },
                        {
                            "songmid": null,
                            "songname": "Skip Me"
                        }
                    ]
                }
            }
        }"#;
        let items = qqmusic::parse_soso_search_json(sample);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].source, "qqmusic");
        assert_eq!(items[0].song_id, "0039MnYb0qxYhV");
        assert_eq!(items[0].title, "晴天");
        assert_eq!(items[0].artists, vec!["周杰伦"]);
        assert_eq!(items[0].album.as_deref(), Some("叶惠美"));
        assert_eq!(items[0].year, Some(2003));
        assert_eq!(items[0].duration_ms, 269_000);
        assert_eq!(
            items[0].cover_url.as_deref(),
            Some("https://y.qq.com/music/photo_new/T002R800x800M000000MkMni19ClKG.jpg")
        );
        assert_eq!(items[1].song_id, "001NullSoso");
        assert!(items[1].artists.is_empty());
        assert_eq!(items[1].album, None);
        assert_eq!(items[1].cover_url, None);
        assert_eq!(items[1].year, None);
        assert_eq!(items[1].duration_ms, 0);
    }

    #[test]
    fn qqmusic_smartbox_and_detail_parsers_extract_metadata() {
        let smartbox = r#"{
            "code": 0,
            "data": {
                "song": {
                    "itemlist": [
                        {"mid": "003WFMXk4O5ywc", "name": "夜に駆ける", "singer": "YOASOBI"},
                        {"mid": null, "name": "Skip", "singer": "Nobody"}
                    ]
                }
            }
        }"#;
        let sb_items = qqmusic::parse_smartbox_json(smartbox);
        assert_eq!(sb_items.len(), 1);
        assert_eq!(sb_items[0].song_id, "003WFMXk4O5ywc");
        assert_eq!(sb_items[0].title, "夜に駆ける");
        assert_eq!(sb_items[0].artists, vec!["YOASOBI"]);

        let detail = r#"{
            "get_song_detail": {
                "code": 0,
                "data": {
                    "track_info": {
                        "mid": "003WFMXk4O5ywc",
                        "title": "夜に駆ける",
                        "singer": [{"name": "YOASOBI"}],
                        "album": {"title": "夜に駆ける", "mid": "002k2G8Z0j3wcO"},
                        "time_public": "2019-12-15",
                        "interval": 261
                    }
                }
            }
        }"#;
        let parsed = qqmusic::parse_song_detail_json(detail).expect("detail should parse");
        assert_eq!(parsed.source, "qqmusic");
        assert_eq!(parsed.song_id, "003WFMXk4O5ywc");
        assert_eq!(parsed.album.as_deref(), Some("夜に駆ける"));
        assert_eq!(parsed.year, Some(2019));
        assert_eq!(parsed.duration_ms, 261_000);
        assert_eq!(
            parsed.cover_url.as_deref(),
            Some("https://y.qq.com/music/photo_new/T002R800x800M000002k2G8Z0j3wcO.jpg")
        );
    }

    #[test]
    fn unescape_html_handles_invalid_entity_before_valid_entities() {
        let input = "Bad &#notnum; and bare &# plus &#39;ok&#39; &amp; &#x21;";
        let out = scorer::unescape_html(input);
        assert_eq!(out, "Bad &#notnum; and bare &# plus 'ok' & !");
    }

    #[test]
    fn qqmusic_parsers_unescape_html_entities_in_title_artist_and_album() {
        let soso = r#"{
            "data": {
                "song": {
                    "list": [{
                        "songmid": "001ABC",
                        "songname": "Rock &amp; Roll&#39;s Night",
                        "singer": [{"name": "A &amp; B"}],
                        "albumname": "Best&#39;s &amp; Hits",
                        "albummid": "002ALB",
                        "interval": 200,
                        "pubtime": 1700000000
                    }]
                }
            }
        }"#;
        let soso_items = qqmusic::parse_soso_search_json(soso);
        assert_eq!(soso_items.len(), 1);
        assert_eq!(soso_items[0].title, "Rock & Roll's Night");
        assert_eq!(soso_items[0].artists, vec!["A & B"]);
        assert_eq!(soso_items[0].album.as_deref(), Some("Best's & Hits"));

        let desktop = r#"{
            "music.search.SearchCgiService.DoSearchForQQMusicDesktop": {
                "data": {
                    "body": {
                        "song": {
                            "list": [{
                                "mid": "001DEF",
                                "title": "You &amp; I",
                                "singer": [{"name": "Tom&#39;s Band"}],
                                "album": {"title": "Live &amp; Loud", "mid": "002XYZ"},
                                "time_public": "2022-05-01",
                                "interval": 180
                            }]
                        }
                    }
                }
            }
        }"#;
        let desktop_items = qqmusic::parse_search_json(desktop);
        assert_eq!(desktop_items.len(), 1);
        assert_eq!(desktop_items[0].title, "You & I");
        assert_eq!(desktop_items[0].artists, vec!["Tom's Band"]);
        assert_eq!(desktop_items[0].album.as_deref(), Some("Live & Loud"));
    }
}
