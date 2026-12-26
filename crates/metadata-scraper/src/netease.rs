//! Pure-Rust NetEase Cloud Music `linuxapi` client ported from
//! `xhongc/music-tag-web` (`applications/task/services/music_resource.py` and
//! `applications/utils/encrypt.py`).

use crate::scorer::merge_bilingual_lrc;
use crate::ScrapeCandidate;
use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::Aes128;
use serde::Deserialize;
use std::time::Duration;

const LINUX_KEY: &[u8; 16] = b"rFgB&h#%2?^eDg:Q";
const LINUX_FORWARD_URL: &str = "https://music.163.com/api/linux/forward";
const CLOUDSEARCH_PC_URL: &str = "https://music.163.com/api/cloudsearch/pc";
const SONG_LYRIC_URL: &str = "https://music.163.com/api/song/lyric";
const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

/// Encrypt JSON payload with NetEase `linuxapi` AES-128-ECB + PKCS#7, returning
/// uppercase hex string (`eparams`).
pub fn linux_encrypt_hex(plain: &str) -> String {
    let data = plain.as_bytes();
    let pad = 16 - (data.len() % 16);
    let mut buf = Vec::with_capacity(data.len() + pad);
    buf.extend_from_slice(data);
    buf.resize(data.len() + pad, pad as u8);

    let cipher = Aes128::new(GenericArray::from_slice(LINUX_KEY));
    let mut out = String::with_capacity(buf.len() * 2);
    for chunk in buf.as_chunks_mut::<16>().0 {
        cipher.encrypt_block(GenericArray::from_mut_slice(chunk));
        for b in chunk.iter() {
            out.push_str(&format!("{b:02X}"));
        }
    }
    out
}

fn form_post<T: serde::de::DeserializeOwned>(
    url: &str,
    form: &[(&str, String)],
    timeout_ms: u64,
) -> Option<T> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(timeout_ms.clamp(500, 30_000)))
        .build()
        .ok()?;
    let resp = client
        .post(url)
        .header("Referer", "https://music.163.com/")
        .header("User-Agent", UA)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .form(form)
        .send()
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<T>().ok()
}

fn linux_post<T: serde::de::DeserializeOwned>(
    target_url: &str,
    params: serde_json::Value,
    timeout_ms: u64,
) -> Option<T> {
    let payload = serde_json::json!({
        "method": "POST",
        "url": target_url,
        "params": params,
    });
    let eparams = linux_encrypt_hex(&payload.to_string());
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_millis(timeout_ms.clamp(500, 30_000)))
        .build()
        .ok()?;
    let resp = client
        .post(LINUX_FORWARD_URL)
        .header("Referer", "https://music.163.com/")
        .header("User-Agent", UA)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(format!("eparams={eparams}"))
        .send()
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    resp.json::<T>().ok()
}

#[derive(Deserialize)]
struct SearchResp {
    result: Option<SearchResult>,
}

#[derive(Deserialize)]
struct SearchResult {
    #[serde(default)]
    songs: Option<Vec<NeSong>>,
}

#[derive(Deserialize)]
struct NeSong {
    id: i64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    ar: Option<Vec<NeArtist>>,
    #[serde(default)]
    al: Option<NeAlbum>,
    #[serde(default, rename = "publishTime")]
    publish_time: Option<i64>,
    #[serde(default)]
    dt: Option<i64>,
}

#[derive(Deserialize)]
struct NeArtist {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Default, Deserialize)]
struct NeAlbum {
    #[serde(default)]
    name: Option<String>,
    #[serde(default, rename = "picUrl")]
    pic_url: Option<String>,
}

fn year_from_epoch_ms(ms: i64) -> Option<i32> {
    if ms <= 0 {
        return None;
    }
    // Lightweight Gregorian year approximation (accurate for 1970..=2100).
    let days = ms / 86_400_000;
    let mut y = 1970i32;
    let mut rem = days;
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

fn hd_cover_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let https = if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("https://{rest}")
    } else {
        trimmed.to_string()
    };
    if https.contains('?') {
        Some(https)
    } else {
        Some(format!("{https}?param=800y800"))
    }
}

pub fn parse_search_json(json_str: &str) -> Vec<ScrapeCandidate> {
    let Ok(resp) = serde_json::from_str::<SearchResp>(json_str) else {
        return Vec::new();
    };
    parse_search_resp(resp)
}

fn parse_search_resp(resp: SearchResp) -> Vec<ScrapeCandidate> {
    resp.result
        .and_then(|r| r.songs)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|s| {
            let name = s.name.unwrap_or_default();
            if s.id <= 0 || name.trim().is_empty() {
                return None;
            }
            let artists: Vec<String> = s
                .ar
                .unwrap_or_default()
                .into_iter()
                .filter_map(|a| a.name)
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty())
                .collect();
            let album_artist = artists.first().cloned();
            let al = s.al.unwrap_or_default();
            let album_name = al.name.unwrap_or_default();
            let album = (!album_name.trim().is_empty()).then(|| album_name.trim().to_string());
            Some(ScrapeCandidate {
                source: "netease".into(),
                song_id: s.id.to_string(),
                title: name.trim().to_string(),
                artists,
                album,
                album_artist,
                year: year_from_epoch_ms(s.publish_time.unwrap_or(0)),
                genre: None,
                duration_ms: s.dt.unwrap_or(0).max(0),
                cover_url: hd_cover_url(al.pic_url.as_deref().unwrap_or("")),
                lyrics: None,
                lyrics_synced: false,
                score: 0,
            })
        })
        .collect()
}

pub fn search(title: &str, artists: &[String], timeout_ms: u64) -> Vec<ScrapeCandidate> {
    let keyword = if artists.is_empty() {
        title.trim().to_string()
    } else {
        format!("{} {}", title.trim(), artists.join(" "))
    };
    if keyword.trim().is_empty() {
        return Vec::new();
    }
    let primary = form_post::<SearchResp>(
        CLOUDSEARCH_PC_URL,
        &[
            ("s", keyword.clone()),
            ("type", "1".into()),
            ("limit", "10".into()),
            ("offset", "0".into()),
        ],
        timeout_ms,
    )
    .map(parse_search_resp)
    .unwrap_or_default();
    if !primary.is_empty() {
        return primary;
    }
    let Some(resp) = linux_post::<SearchResp>(
        CLOUDSEARCH_PC_URL,
        serde_json::json!({
            "s": keyword,
            "type": 1,
            "limit": 10,
            "offset": 0
        }),
        timeout_ms,
    ) else {
        return Vec::new();
    };
    parse_search_resp(resp)
}

#[derive(Deserialize)]
struct LyricResp {
    lrc: Option<LyricPart>,
    tlyric: Option<LyricPart>,
}

#[derive(Deserialize)]
struct LyricPart {
    #[serde(default)]
    lyric: Option<String>,
}

pub fn fetch_lyrics(song_id: &str, timeout_ms: u64) -> Option<(String, bool)> {
    let id: i64 = song_id.trim().parse().ok()?;
    let resp: LyricResp = form_post(
        SONG_LYRIC_URL,
        &[
            ("id", id.to_string()),
            ("lv", "-1".into()),
            ("kv", "-1".into()),
            ("tv", "-1".into()),
        ],
        timeout_ms,
    )
    .or_else(|| {
        linux_post(
            SONG_LYRIC_URL,
            serde_json::json!({
                "id": id,
                "lv": -1,
                "kv": -1,
                "tv": -1
            }),
            timeout_ms,
        )
    })?;
    let orig = resp
        .lrc
        .and_then(|l| l.lyric)
        .filter(|s| !s.trim().is_empty())?;
    let trans = resp
        .tlyric
        .and_then(|l| l.lyric)
        .filter(|s| !s.trim().is_empty());
    let merged = merge_bilingual_lrc(&orig, trans.as_deref());
    let synced = crate::scorer::has_lrc_timestamp(&merged);
    Some((merged, synced))
}
