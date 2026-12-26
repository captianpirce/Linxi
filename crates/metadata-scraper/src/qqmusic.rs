//! Pure-Rust QQ Music metadata & bilingual lyrics client ported from
//! `xhongc/music-tag-web` (`applications/task/services/qm.py`).

use crate::scorer::{merge_bilingual_lrc, unescape_html};
use crate::ScrapeCandidate;
use base64::Engine;
use serde::Deserialize;
use std::time::Duration;

const QQ_SEARCH_URL: &str = "https://u.y.qq.com/cgi-bin/musicu.fcg";
const QQ_SOSO_SEARCH_URL: &str = "https://shc6.y.qq.com/soso/fcgi-bin/search_for_qq_cp";
const QQ_SMARTBOX_URL: &str = "https://c.y.qq.com/splcloud/fcgi-bin/smartbox_new.fcg";
const QQ_LYRIC_URL: &str = "https://c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg";
const QQ_UA: &str = "QQMusic/73222 CFNetwork/1406.0.3 Darwin/22.4.0";
const QQ_MOBILE_UA: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 16_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148";

pub fn hd_cover_url(album_mid: &str) -> Option<String> {
    let mid = album_mid.trim();
    if mid.is_empty() {
        return None;
    }
    Some(format!(
        "https://y.qq.com/music/photo_new/T002R800x800M000{mid}.jpg"
    ))
}

fn parse_year(raw: &str) -> Option<i32> {
    raw.trim()
        .get(0..4)?
        .parse::<i32>()
        .ok()
        .filter(|y| (1000..=9999).contains(y))
}

fn year_from_epoch_secs(secs: i64) -> Option<i32> {
    if secs <= 0 {
        return None;
    }
    let mut rem = secs / 86_400;
    let mut y = 1970i32;
    loop {
        let leap = (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0);
        let yd = if leap { 366 } else { 365 };
        if rem < yd {
            return (1970..=2100).contains(&y).then_some(y);
        }
        rem -= yd;
        y += 1;
        if y > 2100 {
            return None;
        }
    }
}

#[derive(Deserialize)]
struct SearchEnvelope {
    #[serde(rename = "music.search.SearchCgiService.DoSearchForQQMusicDesktop")]
    service: Option<SearchService>,
}

#[derive(Deserialize)]
struct SearchService {
    data: Option<SearchData>,
}

#[derive(Deserialize)]
struct SearchData {
    body: Option<SearchBody>,
}

#[derive(Deserialize)]
struct SearchBody {
    song: Option<SearchSongList>,
}

#[derive(Deserialize)]
struct SearchSongList {
    #[serde(default)]
    list: Option<Vec<QqSong>>,
}

#[derive(Deserialize)]
struct QqSong {
    #[serde(default)]
    mid: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    singer: Option<Vec<QqSinger>>,
    #[serde(default)]
    album: Option<QqAlbum>,
    #[serde(default)]
    time_public: Option<String>,
    #[serde(default)]
    interval: Option<i64>,
}

#[derive(Deserialize)]
struct QqSinger {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Default, Deserialize)]
struct QqAlbum {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    mid: Option<String>,
}

pub fn parse_search_json(json_str: &str) -> Vec<ScrapeCandidate> {
    let Ok(env) = serde_json::from_str::<SearchEnvelope>(json_str) else {
        return Vec::new();
    };
    let list = env
        .service
        .and_then(|s| s.data)
        .and_then(|d| d.body)
        .and_then(|b| b.song)
        .and_then(|s| s.list)
        .unwrap_or_default();
    list.into_iter()
        .filter_map(|item| {
            let mid = item.mid.unwrap_or_default();
            let title = unescape_html(&item.title.unwrap_or_default());
            if mid.trim().is_empty() || title.trim().is_empty() {
                return None;
            }
            let artists: Vec<String> = item
                .singer
                .unwrap_or_default()
                .into_iter()
                .filter_map(|s| s.name)
                .map(|n| unescape_html(&n).trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let album_artist = artists.first().cloned();
            let album_obj = item.album.unwrap_or_default();
            let album_title = unescape_html(&album_obj.title.unwrap_or_default());
            let album = (!album_title.trim().is_empty()).then(|| album_title.trim().to_string());
            let cover_url = hd_cover_url(album_obj.mid.as_deref().unwrap_or(""));
            let year = item.time_public.as_deref().and_then(parse_year);
            Some(ScrapeCandidate {
                source: "qqmusic".into(),
                song_id: mid,
                title: title.trim().to_string(),
                artists,
                album,
                album_artist,
                year,
                genre: None,
                duration_ms: item.interval.unwrap_or(0).max(0).saturating_mul(1000),
                cover_url,
                lyrics: None,
                lyrics_synced: false,
                score: 0,
            })
        })
        .collect()
}

#[derive(Deserialize)]
struct SosoEnvelope {
    data: Option<SosoData>,
}

#[derive(Deserialize)]
struct SosoData {
    song: Option<SosoSongList>,
}

#[derive(Deserialize)]
struct SosoSongList {
    #[serde(default)]
    list: Option<Vec<SosoSong>>,
}

#[derive(Deserialize)]
struct SosoSong {
    #[serde(default)]
    songmid: Option<String>,
    #[serde(default)]
    songname: Option<String>,
    #[serde(default)]
    singer: Option<Vec<QqSinger>>,
    #[serde(default)]
    albumname: Option<String>,
    #[serde(default)]
    albummid: Option<String>,
    #[serde(default)]
    interval: Option<i64>,
    #[serde(default)]
    pubtime: Option<i64>,
}

/// Parse QQ Music cookie-free `shc6.y.qq.com/soso/fcgi-bin/search_for_qq_cp` JSON.
pub fn parse_soso_search_json(json_str: &str) -> Vec<ScrapeCandidate> {
    let Ok(env) = serde_json::from_str::<SosoEnvelope>(json_str) else {
        return Vec::new();
    };
    let list = env
        .data
        .and_then(|d| d.song)
        .and_then(|s| s.list)
        .unwrap_or_default();
    list.into_iter()
        .filter_map(|item| {
            let mid = item.songmid.unwrap_or_default();
            let title = unescape_html(&item.songname.unwrap_or_default());
            if mid.trim().is_empty() || title.trim().is_empty() {
                return None;
            }
            let artists: Vec<String> = item
                .singer
                .unwrap_or_default()
                .into_iter()
                .filter_map(|s| s.name)
                .map(|n| unescape_html(&n).trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let album_artist = artists.first().cloned();
            let album_title = unescape_html(&item.albumname.unwrap_or_default());
            let album = (!album_title.trim().is_empty()).then(|| album_title.trim().to_string());
            let cover_url = hd_cover_url(item.albummid.as_deref().unwrap_or(""));
            let year = item.pubtime.and_then(year_from_epoch_secs);
            Some(ScrapeCandidate {
                source: "qqmusic".into(),
                song_id: mid.trim().to_string(),
                title: title.trim().to_string(),
                artists,
                album,
                album_artist,
                year,
                genre: None,
                duration_ms: item.interval.unwrap_or(0).max(0).saturating_mul(1000),
                cover_url,
                lyrics: None,
                lyrics_synced: false,
                score: 0,
            })
        })
        .collect()
}

#[derive(Deserialize)]
struct SmartboxEnvelope {
    data: Option<SmartboxData>,
}

#[derive(Deserialize)]
struct SmartboxData {
    song: Option<SmartboxSongSection>,
}

#[derive(Deserialize)]
struct SmartboxSongSection {
    #[serde(default)]
    itemlist: Option<Vec<SmartboxItem>>,
}

#[derive(Deserialize)]
struct SmartboxItem {
    #[serde(default)]
    mid: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    singer: Option<String>,
}

#[derive(Deserialize)]
struct SongDetailEnvelope {
    get_song_detail: Option<SongDetailService>,
}

#[derive(Deserialize)]
struct SongDetailService {
    #[serde(default)]
    code: Option<i64>,
    data: Option<SongDetailData>,
}

#[derive(Deserialize)]
struct SongDetailData {
    track_info: Option<QqSong>,
}

/// Parse QQ Music `smartbox_new.fcg` JSON into basic candidates (can be enriched
/// via `get_song_detail`).
pub fn parse_smartbox_json(json_str: &str) -> Vec<ScrapeCandidate> {
    let Ok(env) = serde_json::from_str::<SmartboxEnvelope>(json_str) else {
        return Vec::new();
    };
    let items = env
        .data
        .and_then(|d| d.song)
        .and_then(|s| s.itemlist)
        .unwrap_or_default();
    items
        .into_iter()
        .take(5)
        .filter_map(|item| {
            let mid = item.mid.unwrap_or_default();
            let title = unescape_html(&item.name.unwrap_or_default());
            if mid.trim().is_empty() || title.trim().is_empty() {
                return None;
            }
            let artists: Vec<String> = unescape_html(&item.singer.unwrap_or_default())
                .split(['/', ',', '、'])
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let album_artist = artists.first().cloned();
            Some(ScrapeCandidate {
                source: "qqmusic".into(),
                song_id: mid.trim().to_string(),
                title: title.trim().to_string(),
                artists,
                album: None,
                album_artist,
                year: None,
                genre: None,
                duration_ms: 0,
                cover_url: None,
                lyrics: None,
                lyrics_synced: false,
                score: 0,
            })
        })
        .collect()
}

/// Parse QQ Music `music.pf_song_detail_svr.get_song_detail` JSON.
pub fn parse_song_detail_json(json_str: &str) -> Option<ScrapeCandidate> {
    let env = serde_json::from_str::<SongDetailEnvelope>(json_str).ok()?;
    let svc = env.get_song_detail?;
    if svc.code.unwrap_or(-1) != 0 {
        return None;
    }
    let item = svc.data?.track_info?;
    let mid = item.mid.unwrap_or_default();
    let title = unescape_html(&item.title.unwrap_or_default());
    if mid.trim().is_empty() || title.trim().is_empty() {
        return None;
    }
    let artists: Vec<String> = item
        .singer
        .unwrap_or_default()
        .into_iter()
        .filter_map(|s| s.name)
        .map(|n| unescape_html(&n).trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let album_artist = artists.first().cloned();
    let album_obj = item.album.unwrap_or_default();
    let album_title = unescape_html(&album_obj.title.unwrap_or_default());
    let album = (!album_title.trim().is_empty()).then(|| album_title.trim().to_string());
    let cover_url = hd_cover_url(album_obj.mid.as_deref().unwrap_or(""));
    let year = item.time_public.as_deref().and_then(parse_year);
    Some(ScrapeCandidate {
        source: "qqmusic".into(),
        song_id: mid.trim().to_string(),
        title: title.trim().to_string(),
        artists,
        album,
        album_artist,
        year,
        genre: None,
        duration_ms: item.interval.unwrap_or(0).max(0).saturating_mul(1000),
        cover_url,
        lyrics: None,
        lyrics_synced: false,
        score: 0,
    })
}

fn search_soso(client: &reqwest::blocking::Client, keyword: &str) -> Vec<ScrapeCandidate> {
    let Ok(resp) = client
        .get(QQ_SOSO_SEARCH_URL)
        .query(&[
            ("w", keyword),
            ("p", "1"),
            ("n", "10"),
            ("format", "json"),
        ])
        .header("Referer", "https://y.qq.com/")
        .header("User-Agent", QQ_MOBILE_UA)
        .send()
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(text) = resp.text() else {
        return Vec::new();
    };
    parse_soso_search_json(&text)
}

fn fetch_song_detail(client: &reqwest::blocking::Client, song_mid: &str) -> Option<ScrapeCandidate> {
    let body = serde_json::json!({
        "get_song_detail": {
            "module": "music.pf_song_detail_svr",
            "method": "get_song_detail",
            "param": {
                "song_id": 0,
                "song_mid": song_mid,
                "song_type": 0
            }
        },
        "comm": {
            "g_tk": 0,
            "uin": "",
            "format": "json",
            "ct": 6,
            "cv": 80600,
            "platform": "wk_v17",
            "uid": ""
        }
    });
    let resp = client
        .post(QQ_SEARCH_URL)
        .header("Referer", "https://y.qq.com/")
        .header("Content-Type", "application/json;charset=utf-8")
        .header("User-Agent", QQ_UA)
        .json(&body)
        .send()
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let text = resp.text().ok()?;
    parse_song_detail_json(&text)
}

fn search_smartbox_fallback(
    client: &reqwest::blocking::Client,
    keyword: &str,
) -> Vec<ScrapeCandidate> {
    let Ok(resp) = client
        .get(QQ_SMARTBOX_URL)
        .query(&[("key", keyword), ("format", "json")])
        .header("Referer", "https://y.qq.com/")
        .header("User-Agent", QQ_UA)
        .send()
    else {
        return Vec::new();
    };
    if !resp.status().is_success() {
        return Vec::new();
    }
    let Ok(text) = resp.text() else {
        return Vec::new();
    };
    let mut basic = parse_smartbox_json(&text);
    for (idx, item) in basic.iter_mut().enumerate() {
        if idx >= 3 {
            break;
        }
        if let Some(detailed) = fetch_song_detail(client, &item.song_id) {
            *item = detailed;
        }
    }
    basic
}

pub fn search(
    title: &str,
    artists: &[String],
    timeout_ms: u64,
) -> Vec<ScrapeCandidate> {
    let keyword = if artists.is_empty() {
        title.trim().to_string()
    } else {
        format!("{} {}", title.trim(), artists.join(" "))
    };
    if keyword.trim().is_empty() {
        return Vec::new();
    }
    let client = match reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(timeout_ms.clamp(500, 30_000)))
        .build()
    {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };
    let primary = search_soso(&client, &keyword);
    if !primary.is_empty() {
        return primary;
    }
    search_smartbox_fallback(&client, &keyword)
}

#[derive(Deserialize)]
struct LyricResp {
    #[serde(default)]
    lyric: Option<String>,
    #[serde(default)]
    trans: Option<String>,
}

fn decode_b64_lyric(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(trimmed)
        .ok()?;
    let decoded = String::from_utf8(bytes).ok()?;
    let clean = unescape_html(&decoded);
    let t = clean.trim();
    (!t.is_empty()).then(|| t.to_string())
}

pub fn fetch_lyrics(song_mid: &str, timeout_ms: u64) -> Option<(String, bool)> {
    let mid = song_mid.trim();
    if mid.is_empty() {
        return None;
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(timeout_ms.clamp(500, 30_000)))
        .build()
        .ok()?;
    let req = client
        .get(QQ_LYRIC_URL)
        .query(&[
            ("g_tk", "5381"),
            ("format", "json"),
            ("inCharset", "utf-8"),
            ("outCharset", "utf-8"),
            ("notice", "0"),
            ("platform", "h5"),
            ("needNewCode", "1"),
            ("ct", "121"),
            ("cv", "0"),
            ("songmid", mid),
        ])
        .header("Referer", "https://y.qq.com/")
        .header("User-Agent", QQ_UA);
    let resp = req.send().ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let parsed: LyricResp = resp.json().ok()?;
    let orig = decode_b64_lyric(parsed.lyric.as_deref().unwrap_or(""))?;
    let trans = decode_b64_lyric(parsed.trans.as_deref().unwrap_or(""));
    let merged = merge_bilingual_lrc(&orig, trans.as_deref());
    let synced = crate::scorer::has_lrc_timestamp(&merged);
    Some((merged, synced))
}
