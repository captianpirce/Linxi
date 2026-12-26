//! Embedded audio metadata reader built on lofty. No network or provider
//! client metadata is consulted here.

use crate::error::Result;
use lofty::file::{FileType, TaggedFileExt};
use lofty::picture::{MimeType, PictureType};
use lofty::prelude::*;
use lofty::probe::Probe;
use lofty::tag::{ItemKey, ItemValue, Tag};
use sonora_core::MediaMetadata;
use std::collections::HashSet;
use std::io::{BufReader, Read, Seek};
use std::path::{Path, PathBuf};

/// Read embedded tags, technical audio properties, embedded cover and lyrics
/// from a local file. `title` falls back to the filename stem; missing tags
/// simply stay empty/`None`.
pub fn read_media_metadata(path: &Path) -> Result<MediaMetadata> {
    let tagged = lofty::read_from_path(path)?;
    Ok(metadata_from_tagged(tagged, path))
}

/// Read the same embedded metadata from any seekable byte source. This is used
/// for user-owned NAS/cloud files opened through the storage layer; it never
/// performs online metadata lookups.
pub fn read_media_metadata_from_reader<R: Read + Seek>(
    reader: R,
    path_hint: &Path,
) -> Result<MediaMetadata> {
    let buffered = BufReader::new(reader);
    // Probe from content; the original filename is only used for codec naming.
    let tagged = Probe::new(buffered).guess_file_type()?.read()?;
    Ok(metadata_from_tagged(tagged, path_hint))
}

fn metadata_from_tagged(tagged: lofty::file::TaggedFile, path: &Path) -> MediaMetadata {
    let props = tagged.properties();
    let file_type = tagged.file_type();
    let tags = ordered_tags(&tagged);

    let mut meta = MediaMetadata {
        title: find_text(&tags, |key| key == &ItemKey::TrackTitle)
            .or_else(|| find_text(&tags, |key| unknown_ci(key, &["TITLE"])))
            .map(|s| repair_mojibake(&s))
            .unwrap_or_default(),
        ..Default::default()
    };
    if meta.title.trim().is_empty() {
        meta.title = path
            .file_stem()
            .map(|s| s.to_string_lossy().trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Unknown".to_string());
    }

    let mut raw_artists: Vec<String> = Vec::new();
    for tag in &tags {
        for key in [ItemKey::TrackArtist, ItemKey::TrackArtists] {
            raw_artists.extend(tag.get_strings(&key).map(repair_mojibake));
        }
    }
    meta.artists = split_artists(&raw_artists);

    let find_album = || {
        find_text(&tags, |key| key == &ItemKey::AlbumTitle)
            .or_else(|| find_text(&tags, |key| unknown_ci(key, &["ALBUM"])))
    };
    meta.album = find_album()
        .map(|s| repair_mojibake(&s))
        .filter(|s| !s.trim().is_empty());
    meta.album_artist = find_text(&tags, |key| key == &ItemKey::AlbumArtist)
        .map(|s| repair_mojibake(&s))
        .filter(|s| !s.trim().is_empty());
    meta.genre = find_text(&tags, |key| key == &ItemKey::Genre)
        .or_else(|| find_text(&tags, |key| unknown_ci(key, &["GENRE"])))
        .map(|s| repair_mojibake(&s))
        .filter(|s| !s.trim().is_empty());

    meta.year = tags
        .iter()
        .find_map(|tag| tag.year())
        .or_else(|| {
            find_text(&tags, |key| key == &ItemKey::Year)
                .and_then(|value| parse_leading_u32(&value))
        })
        .and_then(|year| i32::try_from(year).ok());
    meta.disc_no = tags.iter().find_map(|tag| tag.disk()).or_else(|| {
        find_text(&tags, |key| key == &ItemKey::DiscNumber)
            .and_then(|value| parse_leading_u32(&value))
    });
    meta.track_no = tags.iter().find_map(|tag| tag.track()).or_else(|| {
        find_text(&tags, |key| key == &ItemKey::TrackNumber)
            .and_then(|value| parse_leading_u32(&value))
    });

    meta.duration_ms = props.duration().as_millis().min(i64::MAX as u128) as i64;
    meta.sample_rate = props.sample_rate();
    meta.bit_depth = props.bit_depth().map(u32::from);
    meta.bitrate = props.audio_bitrate().or_else(|| props.overall_bitrate());
    meta.channels = props.channels().map(u32::from);
    meta.codec = Some(codec_name(file_type, path));
    meta.container = Some(container_name(file_type));

    meta.replay_gain_track_db = find_gain(&tags, GainKind::TrackGain);
    meta.replay_gain_track_peak = find_gain(&tags, GainKind::TrackPeak);
    meta.replay_gain_album_db = find_gain(&tags, GainKind::AlbumGain);
    meta.replay_gain_album_peak = find_gain(&tags, GainKind::AlbumPeak);

    if let Some(picture) = select_picture(&tags) {
        let bytes = picture.data();
        if !bytes.is_empty() {
            meta.has_embedded_cover = true;
            meta.cover_mime = Some(
                picture
                    .mime_type()
                    .map(|mime| mime.as_str().to_string())
                    .unwrap_or_else(|| sniff_mime(bytes).to_string()),
            );
            meta.cover_bytes = Some(bytes.to_vec());
        }
    }

    if let Some(lyrics) = find_text(&tags, is_lyrics_key)
        .map(|s| repair_mojibake(&s))
        .filter(|s| !s.trim().is_empty())
    {
        meta.has_embedded_lrc = true;
        meta.lyrics = Some(lyrics);
    }

    meta
}

fn ordered_tags(tagged: &lofty::file::TaggedFile) -> Vec<&Tag> {
    let mut tags: Vec<&Tag> = Vec::new();
    if let Some(primary) = tagged.primary_tag() {
        tags.push(primary);
    }
    for tag in tagged.tags() {
        if !tags
            .iter()
            .any(|existing| existing.tag_type() == tag.tag_type())
        {
            tags.push(tag);
        }
    }
    tags
}

fn find_text<F>(tags: &[&Tag], mut matches: F) -> Option<String>
where
    F: FnMut(&ItemKey) -> bool,
{
    for tag in tags {
        for item in tag.items() {
            if matches(item.key()) {
                if let Some(text) = item.value().text() {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        return Some(trimmed.to_string());
                    }
                }
            }
        }
    }
    None
}

fn unknown_ci(key: &ItemKey, names: &[&str]) -> bool {
    match key {
        ItemKey::Unknown(name) => names
            .iter()
            .any(|expected| name.eq_ignore_ascii_case(expected)),
        _ => false,
    }
}

fn is_lyrics_key(key: &ItemKey) -> bool {
    *key == ItemKey::Lyrics
        || unknown_ci(
            key,
            &[
                "LYRICS",
                "LYRIC",
                "SYNCEDLYRICS",
                "SYNCED LYRICS",
                "UNSYNCEDLYRICS",
                "UNSYNCED LYRICS",
                "LRC",
            ],
        )
}

#[derive(Debug, Clone, Copy)]
enum GainKind {
    TrackGain,
    TrackPeak,
    AlbumGain,
    AlbumPeak,
}

impl GainKind {
    fn matches(self, key: &ItemKey) -> bool {
        match self {
            Self::TrackGain => {
                *key == ItemKey::ReplayGainTrackGain
                    || unknown_ci(
                        key,
                        &["REPLAYGAIN_TRACK_GAIN", "TXXX:REPLAYGAIN_TRACK_GAIN"],
                    )
            }
            Self::TrackPeak => {
                *key == ItemKey::ReplayGainTrackPeak
                    || unknown_ci(
                        key,
                        &["REPLAYGAIN_TRACK_PEAK", "TXXX:REPLAYGAIN_TRACK_PEAK"],
                    )
            }
            Self::AlbumGain => {
                *key == ItemKey::ReplayGainAlbumGain
                    || unknown_ci(
                        key,
                        &["REPLAYGAIN_ALBUM_GAIN", "TXXX:REPLAYGAIN_ALBUM_GAIN"],
                    )
            }
            Self::AlbumPeak => {
                *key == ItemKey::ReplayGainAlbumPeak
                    || unknown_ci(
                        key,
                        &["REPLAYGAIN_ALBUM_PEAK", "TXXX:REPLAYGAIN_ALBUM_PEAK"],
                    )
            }
        }
    }
}

fn find_gain(tags: &[&Tag], kind: GainKind) -> Option<f64> {
    for tag in tags {
        for item in tag.items() {
            if kind.matches(item.key()) {
                let Some(text) = item.value().text() else {
                    continue;
                };
                if let Some(value) = parse_gain_value(text) {
                    return Some(value);
                }
            }
        }
    }
    None
}

fn parse_gain_value(raw: &str) -> Option<f64> {
    let mut value = raw.trim();
    if value.len() >= 2 && value[value.len() - 2..].eq_ignore_ascii_case("db") {
        value = value[..value.len() - 2].trim_end();
    }
    let parsed = value.parse::<f64>().ok()?;
    parsed.is_finite().then_some(parsed)
}

fn select_picture<'a>(tags: &[&'a Tag]) -> Option<&'a lofty::picture::Picture> {
    for tag in tags {
        if let Some(front) = tag.pictures().iter().find(|picture| {
            picture.pic_type() == PictureType::CoverFront && !picture.data().is_empty()
        }) {
            return Some(front);
        }
    }
    for tag in tags {
        if let Some(any) = tag
            .pictures()
            .iter()
            .find(|picture| !picture.data().is_empty())
        {
            return Some(any);
        }
    }
    None
}

fn sniff_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if bytes.starts_with(b"BM") {
        "image/bmp"
    } else if bytes.starts_with(&[0x49, 0x49, 0x2A, 0x00])
        || bytes.starts_with(&[0x4D, 0x4D, 0x00, 0x2A])
    {
        "image/tiff"
    } else {
        "application/octet-stream"
    }
}

fn codec_name(file_type: FileType, _path: &Path) -> String {
    match file_type {
        FileType::Aac => "aac",
        FileType::Aiff => "pcm_aiff",
        FileType::Ape => "ape",
        FileType::Flac => "flac",
        FileType::Mpeg => "mp3",
        FileType::Mp4 => "mp4",
        FileType::Mpc => "musepack",
        FileType::Opus => "opus",
        FileType::Vorbis => "vorbis",
        FileType::Speex => "speex",
        FileType::Wav => "pcm_wav",
        FileType::WavPack => "wavpack",
        FileType::Custom(name) => name,
        _ => "unknown",
    }
    .to_string()
}

fn container_name(file_type: FileType) -> String {
    match file_type {
        FileType::Aac => "aac",
        FileType::Aiff => "aiff",
        FileType::Ape => "ape",
        FileType::Flac => "flac",
        FileType::Mpeg => "mp3",
        FileType::Mp4 => "mp4",
        FileType::Mpc => "mpc",
        FileType::Opus => "opus",
        FileType::Vorbis => "ogg",
        FileType::Speex => "speex",
        FileType::Wav => "wav",
        FileType::WavPack => "wv",
        FileType::Custom(name) => name,
        _ => "unknown",
    }
    .to_string()
}

fn parse_leading_u32(raw: &str) -> Option<u32> {
    let digits: String = raw
        .trim()
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse::<u32>().ok()
}

/// Split artist tag values on unambiguous delimiters. Both multi-value tags
/// (already separate strings) and joined values such as `林墨 / 苏晚` are
/// supported, while unspaced slashes in names such as `AC/DC` are preserved.
pub fn split_artists(values: &[String]) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for value in values {
        for part in split_artist_value(value) {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let key = trimmed.to_lowercase();
            if seen.insert(key) {
                result.push(trimmed.to_string());
            }
        }
    }
    result
}

fn split_artist_value(raw: &str) -> Vec<String> {
    let mut chunks: Vec<String> = Vec::new();
    for null_part in raw.split('\0') {
        for part in null_part.split(['、', '；', ';']) {
            for slash_part in part.split(" / ").flat_map(|p| p.split(" ／ ")) {
                for amp_part in slash_part.split(" & ") {
                    chunks.extend(split_ascii_features(amp_part));
                }
            }
        }
    }
    chunks
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn split_ascii_features(value: &str) -> Vec<String> {
    const SEPARATORS: [&str; 5] = [" featuring ", " feat. ", " feat ", " ft. ", " ft "];
    let lower = value.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let mut matched: Option<usize> = None;
        for separator in SEPARATORS {
            if bytes[i..].starts_with(separator.as_bytes()) {
                matched = Some(separator.len());
                break;
            }
        }
        if let Some(len) = matched {
            if i > start {
                out.push(value[start..i].trim().to_string());
            }
            i += len;
            start = i;
        } else {
            i += 1;
        }
    }
    if start < value.len() {
        out.push(value[start..].trim().to_string());
    }
    out.retain(|s| !s.is_empty());
    if out.is_empty() {
        out.push(value.trim().to_string());
    }
    out
}

/// Locate a same-directory `.lrc` sidecar using a case-insensitive filename
/// comparison against the audio stem.
pub fn find_sidecar_lrc(audio_path: &Path) -> Option<PathBuf> {
    let parent = audio_path.parent()?;
    let stem = audio_path.file_stem()?.to_string_lossy().to_lowercase();
    let wanted = format!("{stem}.lrc");
    let entries = std::fs::read_dir(parent).ok()?;
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().to_lowercase() == wanted {
            let candidate = entry.path();
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Read a UTF-8/UTF-16 sidecar LRC. Returns `None` when missing or blank.
pub fn read_sidecar_lrc(audio_path: &Path) -> Option<String> {
    let sidecar = find_sidecar_lrc(audio_path)?;
    let bytes = std::fs::read(sidecar).ok()?;
    let text = decode_text(&bytes);
    let trimmed = text.trim_start_matches('\u{feff}').to_string();
    if trimmed.trim().is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

pub fn decode_text(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_be_bytes(*pair))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if let Ok(utf8) = std::str::from_utf8(bytes) {
        return repair_mojibake(utf8);
    }
    let (gbk, _, gbk_errors) = encoding_rs::GB18030.decode(bytes);
    if !gbk_errors {
        return gbk.into_owned();
    }
    let (sjis, _, sjis_errors) = encoding_rs::SHIFT_JIS.decode(bytes);
    if !sjis_errors {
        return sjis.into_owned();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// Map a character back to its original Windows-1252 / ISO-8859-1 byte if possible.
fn char_to_cp1252_byte(c: char) -> Option<u8> {
    if c <= '\u{00FF}' {
        return Some(c as u8);
    }
    match c {
        '€' => Some(0x80),
        '‚' => Some(0x82),
        'ƒ' => Some(0x83),
        '„' => Some(0x84),
        '…' => Some(0x85),
        '†' => Some(0x86),
        '‡' => Some(0x87),
        'ˆ' => Some(0x88),
        '‰' => Some(0x89),
        'Š' => Some(0x8A),
        '‹' => Some(0x8B),
        'Œ' => Some(0x8C),
        'Ž' => Some(0x8E),
        '‘' => Some(0x91),
        '’' => Some(0x92),
        '“' => Some(0x93),
        '”' => Some(0x94),
        '•' => Some(0x95),
        '–' => Some(0x96),
        '—' => Some(0x97),
        '˜' => Some(0x98),
        '™' => Some(0x99),
        'š' => Some(0x9A),
        '›' => Some(0x9B),
        'œ' => Some(0x9C),
        'ž' => Some(0x9E),
        'Ÿ' => Some(0x9F),
        _ => None,
    }
}

fn score_cjk_candidate(decoded: &str, is_sjis: bool, high_pairs: usize) -> Option<i32> {
    let mut cjk = 0i32;
    let mut kana = 0i32;
    let mut cjk_punct = 0i32;
    let mut halfwidth_kana = 0i32;
    let mut rare_or_private = 0i32;

    for c in decoded.chars() {
        if c == '\u{FFFD}' {
            return None;
        }
        let code = c as u32;
        if (code < 0x20 && c != '\t' && c != '\n' && c != '\r') || (0x80..=0x9F).contains(&code) {
            return None;
        }
        match code {
            0x4E00..=0x9FFF | 0x3400..=0x4DBF => cjk += 1,
            0x3040..=0x30FF => kana += 1,
            0x3000..=0x303F | 0xFF00..=0xFF60 | 0xFFA0..=0xFFEF => cjk_punct += 1,
            0xFF61..=0xFF9F => halfwidth_kana += 1,
            0xE000..=0xF8FF | 0x2500..=0x259F => rare_or_private += 1,
            _ => {}
        }
    }

    if cjk + kana < 1 {
        return None;
    }

    let score = if is_sjis {
        kana * 5 + cjk * 2 + cjk_punct - halfwidth_kana * 3 - rare_or_private * 3
    } else {
        let mut s = cjk * 3 + cjk_punct - halfwidth_kana * 4 - rare_or_private * 3;
        if high_pairs >= 2 && kana == 0 {
            s += 2;
        }
        s
    };

    if score >= 3 {
        Some(score)
    } else {
        None
    }
}

fn repair_cp1252_segment(segment: &str, bytes: &[u8]) -> String {
    let high_bytes = bytes.iter().filter(|&&b| b >= 0x80).count();
    if high_bytes < 2 {
        return segment.to_string();
    }
    let high_pairs = bytes.windows(2).filter(|w| w[0] >= 0x80 && w[1] >= 0x80).count();
    let non_accent_high = bytes.iter().filter(|&&b| (0x80..=0xBF).contains(&b)).count();
    // Guard genuine Western European accented names (e.g. Beyoncé, Björk, Café, Mötley).
    if high_pairs < 1 && non_accent_high < 2 {
        return segment.to_string();
    }

    let gbk_best = {
        let (decoded, _, had_errors) = encoding_rs::GB18030.decode(bytes);
        if had_errors {
            None
        } else {
            score_cjk_candidate(&decoded, false, high_pairs).map(|score| (score, decoded.into_owned()))
        }
    };
    let sjis_best = {
        let (decoded, _, had_errors) = encoding_rs::SHIFT_JIS.decode(bytes);
        if had_errors {
            None
        } else {
            score_cjk_candidate(&decoded, true, high_pairs).map(|score| (score, decoded.into_owned()))
        }
    };

    match (gbk_best, sjis_best) {
        (Some((gs, g)), Some((ss, s))) => {
            if ss > gs {
                s
            } else {
                g
            }
        }
        (Some((_, g)), None) => g,
        (None, Some((_, s))) => s,
        (None, None) => segment.to_string(),
    }
}

/// Repair legacy ID3v1/ID3v2.3 GBK/GB18030 or Shift-JIS tags that were
/// mis-decoded as ISO-8859-1 / Windows-1252. Safe on already-valid CJK and
/// Western European accented names.
pub fn repair_mojibake(input: &str) -> String {
    if input.is_ascii() {
        return input.to_string();
    }
    // Fast-path skip when no character is in Latin-1/CP1252 high range.
    let mut might_have_mojibake = false;
    for c in input.chars() {
        if !c.is_ascii() && char_to_cp1252_byte(c).is_some() {
            might_have_mojibake = true;
            break;
        }
    }
    if !might_have_mojibake {
        return input.to_string();
    }

    let mut out = String::with_capacity(input.len());
    let mut seg_str = String::new();
    let mut seg_bytes = Vec::new();

    for c in input.chars() {
        if let Some(b) = char_to_cp1252_byte(c) {
            seg_str.push(c);
            seg_bytes.push(b);
        } else {
            if !seg_str.is_empty() {
                out.push_str(&repair_cp1252_segment(&seg_str, &seg_bytes));
                seg_str.clear();
                seg_bytes.clear();
            }
            out.push(c);
        }
    }
    if !seg_str.is_empty() {
        out.push_str(&repair_cp1252_segment(&seg_str, &seg_bytes));
    }
    out
}

#[allow(dead_code)]
fn _mime_is_known(mime: &MimeType) -> bool {
    !matches!(mime, MimeType::Unknown(_))
}

#[allow(dead_code)]
fn _item_is_text(value: &ItemValue) -> bool {
    matches!(value, ItemValue::Text(_))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_latin1_mojibake(text: &str, encoding: &'static encoding_rs::Encoding) -> String {
        let (encoded, _, had_errors) = encoding.encode(text);
        assert!(!had_errors);
        encoded.iter().map(|&b| b as char).collect()
    }

    #[test]
    fn repairs_gbk_mojibake_artist_names() {
        let koji = to_latin1_mojibake("近藤浩治", encoding_rs::GB18030);
        assert_eq!(repair_mojibake(&koji), "近藤浩治");

        let chen = to_latin1_mojibake("陈洁丽", encoding_rs::GB18030);
        assert_eq!(repair_mojibake(&chen), "陈洁丽");

        let akie = format!("Akie{}", to_latin1_mojibake("秋绘", encoding_rs::GB18030));
        assert_eq!(repair_mojibake(&akie), "Akie秋绘");

        let duo = format!(
            "Akie{}/{}",
            to_latin1_mojibake("秋绘", encoding_rs::GB18030),
            to_latin1_mojibake("夏璃夜", encoding_rs::GB18030)
        );
        assert_eq!(repair_mojibake(&duo), "Akie秋绘/夏璃夜");

        // Exact Latin-1 strings observed in user screenshot.
        assert_eq!(repair_mojibake("³Â½àÀö"), "陈洁丽");
        assert_eq!(repair_mojibake("AkieÇï»æ"), "Akie秋绘");
        assert_eq!(repair_mojibake("½üÌÙºÆÖÎ"), "近藤浩治");
    }

    #[test]
    fn repairs_mixed_valid_cjk_and_mojibake() {
        let mixed = format!(
            "目黑将司 / {}",
            to_latin1_mojibake("目黒将司", encoding_rs::GB18030)
        );
        assert_eq!(repair_mojibake(&mixed), "目黑将司 / 目黒将司");
    }

    #[test]
    fn repairs_shift_jis_mojibake_with_kana() {
        let sjis = to_latin1_mojibake("浜崎あゆみ", encoding_rs::SHIFT_JIS);
        assert_eq!(repair_mojibake(&sjis), "浜崎あゆみ");
    }

    #[test]
    fn preserves_western_accented_and_clean_cjk_names() {
        let untouched = [
            "Beyoncé",
            "Björk",
            "Café del Mar",
            "Céline Dion",
            "Mötley Crüe",
            "Tiësto",
            "Sigur Rós",
            "Naïve",
            "Röyksopp",
            "Zoë",
            "Chloé",
            "浜崎あゆみ",
            "Akie秋绘",
            "AC/DC",
        ];
        for name in untouched {
            assert_eq!(repair_mojibake(name), name, "should not alter {name}");
        }
    }

    #[test]
    fn decodes_gbk_sidecar_lrc() {
        let (bytes, _, _) = encoding_rs::GB18030.encode("[00:01.00]星轨夜曲");
        assert_eq!(decode_text(&bytes), "[00:01.00]星轨夜曲");
    }

    #[test]
    fn write_audio_tags_respects_missing_only_and_overwrite() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp");
        std::fs::create_dir_all(&root).unwrap();
        let wav_path = root.join(format!("tag_wb_{}.wav", uuid::Uuid::new_v4()));
        // Minimal valid 1-frame stereo 44.1kHz 16-bit PCM WAV file
        let mut wav = Vec::with_capacity(48);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(40u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&(16u32).to_le_bytes());
        wav.extend_from_slice(&(1u16).to_le_bytes()); // PCM
        wav.extend_from_slice(&(2u16).to_le_bytes()); // stereo
        wav.extend_from_slice(&(44_100u32).to_le_bytes());
        wav.extend_from_slice(&(176_400u32).to_le_bytes());
        wav.extend_from_slice(&(4u16).to_le_bytes());
        wav.extend_from_slice(&(16u16).to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(4u32).to_le_bytes());
        wav.extend_from_slice(&[0u8; 4]);
        std::fs::write(&wav_path, &wav).unwrap();

        // First write (missing-only) populates title, artist, album, year, lyrics
        let applied1 = write_audio_tags(
            &wav_path,
            &TagWriteBack {
                title: Some("晴天".into()),
                artists: Some(vec!["周杰伦".into()]),
                album: Some("叶惠美".into()),
                year: Some(2003),
                lyrics: Some("[00:01.00]故事的小黄花".into()),
                overwrite: false,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(applied1.contains(&"title".to_string()));
        assert!(applied1.contains(&"album".to_string()));

        // Second write with overwrite=false must NOT replace existing album
        let applied2 = write_audio_tags(
            &wav_path,
            &TagWriteBack {
                album: Some("错误专辑".into()),
                genre: Some("Pop".into()),
                overwrite: false,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!applied2.contains(&"album".to_string()));
        assert!(applied2.contains(&"genre".to_string()));
        let meta2 = read_media_metadata(&wav_path).unwrap();
        assert_eq!(meta2.album.as_deref(), Some("叶惠美"));
        assert_eq!(meta2.genre.as_deref(), Some("Pop"));

        // Third write with overwrite=true replaces album
        let applied3 = write_audio_tags(
            &wav_path,
            &TagWriteBack {
                album: Some("叶惠美 (重制版)".into()),
                overwrite: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(applied3.contains(&"album".to_string()));
        let meta3 = read_media_metadata(&wav_path).unwrap();
        assert_eq!(meta3.album.as_deref(), Some("叶惠美 (重制版)"));

        let _ = std::fs::remove_file(&wav_path);
    }

    #[test]
    fn write_audio_tags_respects_custom_unsynced_lyrics_key_in_missing_only_mode() {
        use lofty::config::WriteOptions;
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp");
        std::fs::create_dir_all(&root).unwrap();
        let flac_path = root.join(format!("tag_wb_lrc_{}.flac", uuid::Uuid::new_v4()));
        // Minimal valid 46-byte FLAC file: "fLaC" + STREAMINFO (last=0) + empty PADDING (last=1)
        let mut flac = Vec::with_capacity(46);
        flac.extend_from_slice(b"fLaC");
        flac.extend_from_slice(&[0x00, 0x00, 0x00, 0x22]); // last=0, type=0 (STREAMINFO), len=34
        flac.extend_from_slice(&4096u16.to_be_bytes()); // min block size
        flac.extend_from_slice(&4096u16.to_be_bytes()); // max block size
        flac.extend_from_slice(&[0, 0, 0, 0, 0, 0]); // min/max frame size
        // Packed 64-bit: sample_rate(20) | (channels-1)(3) | (bps-1)(5) | total_samples(36)
        let packed: u64 = (44_100u64 << 44) | (1u64 << 41) | (15u64 << 36) | 44_100u64;
        flac.extend_from_slice(&packed.to_be_bytes());
        flac.extend_from_slice(&[0u8; 16]); // MD5
        flac.extend_from_slice(&[0x81, 0x00, 0x00, 0x00]); // last=1, type=1 (PADDING), len=0
        std::fs::write(&flac_path, &flac).unwrap();

        {
            let mut tagged = Probe::open(&flac_path).unwrap().read().unwrap();
            let tag_type = tagged.primary_tag_type();
            if tagged.tag(tag_type).is_none() {
                tagged.insert_tag(Tag::new(tag_type));
            }
            let tag = tagged.tag_mut(tag_type).unwrap();
            tag.insert_unchecked(lofty::tag::TagItem::new(
                ItemKey::Unknown("UNSYNCEDLYRICS".into()),
                ItemValue::Text("[00:01.00]Old".into()),
            ));
            tagged.save_to_path(&flac_path, WriteOptions::default()).unwrap();
        }
        assert_eq!(
            read_media_metadata(&flac_path).unwrap().lyrics.as_deref(),
            Some("[00:01.00]Old")
        );

        let applied_missing = write_audio_tags(
            &flac_path,
            &TagWriteBack {
                lyrics: Some("[00:01.00]New".into()),
                overwrite: false,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(
            !applied_missing.contains(&"lyrics".to_string()),
            "missing-only mode must honor existing UNSYNCEDLYRICS"
        );
        assert_eq!(
            read_media_metadata(&flac_path).unwrap().lyrics.as_deref(),
            Some("[00:01.00]Old")
        );

        let applied_overwrite = write_audio_tags(
            &flac_path,
            &TagWriteBack {
                lyrics: Some("[00:01.00]New".into()),
                overwrite: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(applied_overwrite.contains(&"lyrics".to_string()));
        assert_eq!(
            read_media_metadata(&flac_path).unwrap().lyrics.as_deref(),
            Some("[00:01.00]New")
        );

        let _ = std::fs::remove_file(&flac_path);
    }

    #[test]
    fn write_audio_tags_handles_paddingless_streaminfo_only_flac_without_corrupting_audio() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp");
        std::fs::create_dir_all(&root).unwrap();
        let flac_path = root.join(format!("tag_wb_nopad_{}.flac", uuid::Uuid::new_v4()));
        // Minimal valid 42-byte FLAC: "fLaC" + STREAMINFO (last=1, type=0, len=34) + audio bytes
        let mut flac = Vec::new();
        flac.extend_from_slice(b"fLaC");
        flac.extend_from_slice(&[0x80, 0x00, 0x00, 0x22]); // last=1, type=0 (STREAMINFO), len=34
        flac.extend_from_slice(&4096u16.to_be_bytes());
        flac.extend_from_slice(&4096u16.to_be_bytes());
        flac.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let packed: u64 = (44_100u64 << 44) | (1u64 << 41) | (15u64 << 36) | 44_100u64;
        flac.extend_from_slice(&packed.to_be_bytes());
        flac.extend_from_slice(&[0u8; 16]);
        let payload = b"AUDIO_FRAME_PAYLOAD_1234567890";
        flac.extend_from_slice(payload);
        std::fs::write(&flac_path, &flac).unwrap();

        let written = write_audio_tags(
            &flac_path,
            &TagWriteBack {
                title: Some("星轨".into()),
                artists: Some(vec!["聆汐".into()]),
                lyrics: Some("[00:01.00]无填充测试".into()),
                overwrite: false,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(written.contains(&"title".to_string()));
        assert!(written.contains(&"artist".to_string()));
        assert!(written.contains(&"lyrics".to_string()));

        let meta = read_media_metadata(&flac_path).unwrap();
        assert_eq!(meta.title, "星轨");
        assert_eq!(meta.artists, vec!["聆汐".to_string()]);
        assert_eq!(meta.lyrics.as_deref(), Some("[00:01.00]无填充测试"));
        let bytes = std::fs::read(&flac_path).unwrap();
        assert!(
            bytes.ends_with(payload),
            "audio frame bytes must remain intact after writing tags"
        );

        let _ = std::fs::remove_file(&flac_path);
    }

    #[test]
    fn write_audio_tags_handles_flac_ending_in_seektable_without_padding() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp");
        std::fs::create_dir_all(&root).unwrap();
        let flac_path = root.join(format!("tag_wb_seek_{}.flac", uuid::Uuid::new_v4()));
        // FLAC: STREAMINFO (last=0) + SEEKTABLE (last=1, type=3, len=18) + audio bytes
        let mut flac = Vec::new();
        flac.extend_from_slice(b"fLaC");
        flac.extend_from_slice(&[0x00, 0x00, 0x00, 0x22]); // last=0, type=0 (STREAMINFO), len=34
        flac.extend_from_slice(&4096u16.to_be_bytes());
        flac.extend_from_slice(&4096u16.to_be_bytes());
        flac.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let packed: u64 = (44_100u64 << 44) | (1u64 << 41) | (15u64 << 36) | 44_100u64;
        flac.extend_from_slice(&packed.to_be_bytes());
        flac.extend_from_slice(&[0u8; 16]);
        flac.extend_from_slice(&[0x83, 0x00, 0x00, 0x12]); // last=1, type=3 (SEEKTABLE), len=18
        flac.extend_from_slice(&[0u8; 18]);
        let payload = b"AUDIO_FRAME_PAYLOAD_SEEK";
        flac.extend_from_slice(payload);
        std::fs::write(&flac_path, &flac).unwrap();

        let written = write_audio_tags(
            &flac_path,
            &TagWriteBack {
                title: Some("寻迹".into()),
                album: Some("夜航".into()),
                overwrite: false,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(written.contains(&"title".to_string()));
        assert!(written.contains(&"album".to_string()));

        let meta = read_media_metadata(&flac_path).unwrap();
        assert_eq!(meta.title, "寻迹");
        assert_eq!(meta.album.as_deref(), Some("夜航"));
        let bytes = std::fs::read(&flac_path).unwrap();
        assert!(
            bytes.ends_with(payload),
            "audio frame bytes must remain intact after writing tags"
        );

        let _ = std::fs::remove_file(&flac_path);
    }

    #[test]
    fn write_audio_tags_overwrites_plural_artists_date_pictures_and_track_numbers() {
        use lofty::config::WriteOptions;
        use lofty::picture::Picture;

        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test_tmp");
        std::fs::create_dir_all(&root).unwrap();
        let flac_path = root.join(format!("tag_wb_full_{}.flac", uuid::Uuid::new_v4()));
        // Minimal valid FLAC: STREAMINFO (last=0) + PADDING (last=1)
        let mut flac = Vec::with_capacity(46);
        flac.extend_from_slice(b"fLaC");
        flac.extend_from_slice(&[0x00, 0x00, 0x00, 0x22]);
        flac.extend_from_slice(&4096u16.to_be_bytes());
        flac.extend_from_slice(&4096u16.to_be_bytes());
        flac.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let packed: u64 = (44_100u64 << 44) | (1u64 << 41) | (15u64 << 36) | 44_100u64;
        flac.extend_from_slice(&packed.to_be_bytes());
        flac.extend_from_slice(&[0u8; 16]);
        flac.extend_from_slice(&[0x81, 0x00, 0x00, 0x00]);
        std::fs::write(&flac_path, &flac).unwrap();

        let old_pic = vec![0xFFu8, 0xD8, 0xFF, 0xE0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13];
        let new_pic = vec![0x89u8, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
        {
            let mut tagged = Probe::open(&flac_path).unwrap().read().unwrap();
            let tag_type = tagged.primary_tag_type();
            if tagged.tag(tag_type).is_none() {
                tagged.insert_tag(Tag::new(tag_type));
            }
            let tag = tagged.tag_mut(tag_type).unwrap();
            tag.set_title("旧标题".into());
            tag.set_artist("旧歌手".into());
            tag.insert_text(ItemKey::TrackArtists, "遗留多歌手".into());
            tag.set_album("旧专辑".into());
            tag.insert_text(ItemKey::RecordingDate, "1999-05-01".into());
            tag.set_track(1);
            tag.set_disk(1);
            tag.insert_text(ItemKey::Lyrics, "[00:01.00]旧歌词".into());
            let mut p = Picture::new_unchecked(PictureType::Other, Some(MimeType::Jpeg), None, old_pic);
            p.set_pic_type(PictureType::Other);
            tag.push_picture(p);
            tagged.save_to_path(&flac_path, WriteOptions::default()).unwrap();
        }

        let written = write_audio_tags(
            &flac_path,
            &TagWriteBack {
                title: Some("新标题".into()),
                artists: Some(vec!["新歌手A".into(), "新歌手B".into()]),
                album: Some("新专辑".into()),
                album_artist: Some("新专辑歌手".into()),
                genre: Some("Rock".into()),
                year: Some(2025),
                track_no: Some(7),
                disc_no: Some(2),
                lyrics: Some("[00:02.00]新歌词".into()),
                cover: Some(("image/png".into(), new_pic.clone())),
                overwrite: true,
            },
        )
        .unwrap();
        for expected in ["title", "artist", "album", "album_artist", "genre", "year", "track_no", "disc_no", "lyrics", "cover"] {
            assert!(written.contains(&expected.to_string()), "missing field {expected}");
        }

        let meta = read_media_metadata(&flac_path).unwrap();
        assert_eq!(meta.title, "新标题");
        assert_eq!(meta.artists, vec!["新歌手A".to_string(), "新歌手B".to_string()]);
        assert_eq!(meta.album.as_deref(), Some("新专辑"));
        assert_eq!(meta.album_artist.as_deref(), Some("新专辑歌手"));
        assert_eq!(meta.genre.as_deref(), Some("Rock"));
        assert_eq!(meta.year, Some(2025));
        assert_eq!(meta.track_no, Some(7));
        assert_eq!(meta.disc_no, Some(2));
        assert_eq!(meta.lyrics.as_deref(), Some("[00:02.00]新歌词"));
        assert_eq!(meta.cover_bytes.as_deref(), Some(new_pic.as_slice()));

        let _ = std::fs::remove_file(&flac_path);
    }
}

/// Optional metadata fields to write back to an audio file via pure-Rust `lofty`.
/// Only called on explicit user opt-in for Local or filesystem-mounted NAS files;
/// WebDAV and Cloud sources are strictly read-only.
#[derive(Debug, Clone, Default)]
pub struct TagWriteBack {
    pub title: Option<String>,
    pub artists: Option<Vec<String>>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    pub lyrics: Option<String>,
    pub cover: Option<(String, Vec<u8>)>,
    pub overwrite: bool,
}

fn mime_from_str(mime: &str) -> MimeType {
    match mime.trim().to_ascii_lowercase().as_str() {
        "image/png" => MimeType::Png,
        "image/webp" => MimeType::Unknown("image/webp".to_string()),
        "image/gif" => MimeType::Gif,
        "image/bmp" => MimeType::Bmp,
        _ => MimeType::Jpeg,
    }
}

/// Ensures a FLAC file's metadata block chain terminates with a `PADDING`
/// block (`block_type == 1, is_last == true`) before calling `lofty::save_to_path`.
///
/// Upstream `lofty 0.22.4` (`src/flac/write.rs`) indexes `file_bytes` by the last
/// block's relative offset or length when no trailing `PADDING` block exists,
/// which panics or silently corrupts audio frames / leaves `STREAMINFO.last = 1`.
fn ensure_flac_end_padding(path: &Path) -> Result<()> {
    use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};

    let mut file = std::fs::File::open(path)?;
    let file_len = file.metadata()?.len();
    if file_len < 42 {
        return Ok(());
    }

    let mut lead = [0u8; 4];
    file.read_exact(&mut lead)?;
    let flac_start = if &lead[0..3] == b"ID3" {
        if file_len < 10 {
            return Ok(());
        }
        file.seek(SeekFrom::Start(0))?;
        let mut h = [0u8; 10];
        file.read_exact(&mut h)?;
        let syncsafe = (((h[6] & 0x7F) as u64) << 21)
            | (((h[7] & 0x7F) as u64) << 14)
            | (((h[8] & 0x7F) as u64) << 7)
            | ((h[9] & 0x7F) as u64);
        let footer = if (h[5] & 0x10) != 0 { 10 } else { 0 };
        let start = 10u64.saturating_add(syncsafe).saturating_add(footer);
        if start.saturating_add(4) > file_len {
            return Ok(());
        }
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut lead)?;
        start
    } else {
        0
    };

    if &lead != b"fLaC" {
        return Ok(());
    }

    let mut pos = flac_start + 4;
    let (last_header_offset, last_first_byte, insert_offset) = loop {
        if pos.saturating_add(4) > file_len {
            return Ok(());
        }
        let mut hdr = [0u8; 4];
        file.read_exact(&mut hdr)?;
        let is_last = (hdr[0] & 0x80) != 0;
        let block_type = hdr[0] & 0x7F;
        let block_len = ((hdr[1] as u64) << 16) | ((hdr[2] as u64) << 8) | (hdr[3] as u64);
        if block_type == 127 || pos.saturating_add(4).saturating_add(block_len) > file_len {
            return Ok(());
        }
        let next_pos = pos + 4 + block_len;
        if is_last {
            if block_type == 1 {
                return Ok(());
            }
            break (pos, hdr[0], next_pos);
        }
        file.seek(SeekFrom::Start(next_pos))?;
        pos = next_pos;
    };

    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy())
        .unwrap_or_else(|| std::borrow::Cow::Borrowed("audio"));
    let tmp_path = parent.join(format!(
        ".{file_name}.linxi-pad-{}.tmp",
        uuid::Uuid::new_v4()
    ));

    let copy_result = (|| -> Result<()> {
        file.seek(SeekFrom::Start(0))?;
        let mut reader = BufReader::new(&mut file);
        let tmp_file = std::fs::File::create(&tmp_path)?;
        let mut writer = BufWriter::new(tmp_file);

        std::io::copy(&mut (&mut reader).take(last_header_offset), &mut writer)?;
        let mut orig_byte = [0u8; 1];
        reader.read_exact(&mut orig_byte)?;
        writer.write_all(&[last_first_byte & 0x7F])?;
        std::io::copy(
            &mut (&mut reader).take(insert_offset - last_header_offset - 1),
            &mut writer,
        )?;
        writer.write_all(&[0x81, 0x00, 0x00, 0x00])?;
        std::io::copy(&mut reader, &mut writer)?;
        writer.flush()?;
        Ok(())
    })();

    drop(file);
    if let Err(err) = copy_result {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err.into());
    }
    Ok(())
}

fn remove_matching_keys<F>(tag: &mut Tag, mut matches: F)
where
    F: FnMut(&ItemKey) -> bool,
{
    let keys: Vec<ItemKey> = tag
        .items()
        .filter(|item| matches(item.key()))
        .map(|item| item.key().clone())
        .collect();
    for k in keys {
        tag.remove_key(&k);
    }
}

fn clear_all_pictures(tag: &mut Tag) {
    while !tag.pictures().is_empty() {
        tag.remove_picture(0);
    }
}

fn strip_written_fields_from_secondary_tag(tag: &mut Tag, written: &[String]) {
    for field in written {
        match field.as_str() {
            "title" => remove_matching_keys(tag, |k| *k == ItemKey::TrackTitle || unknown_ci(k, &["TITLE"])),
            "artist" => remove_matching_keys(tag, |k| *k == ItemKey::TrackArtist || *k == ItemKey::TrackArtists),
            "album" => remove_matching_keys(tag, |k| *k == ItemKey::AlbumTitle || unknown_ci(k, &["ALBUM"])),
            "album_artist" => tag.remove_key(&ItemKey::AlbumArtist),
            "genre" => remove_matching_keys(tag, |k| *k == ItemKey::Genre || unknown_ci(k, &["GENRE"])),
            "year" => remove_matching_keys(tag, |k| *k == ItemKey::Year || *k == ItemKey::RecordingDate),
            "track_no" => tag.remove_key(&ItemKey::TrackNumber),
            "disc_no" => tag.remove_key(&ItemKey::DiscNumber),
            "lyrics" => remove_matching_keys(tag, is_lyrics_key),
            "cover" => clear_all_pictures(tag),
            _ => {}
        }
    }
}

/// Safely write metadata tags into an existing local/SMB-mounted audio file
/// using pure-Rust `lofty`. Returns the list of fields actually written.
pub fn write_audio_tags(path: &Path, update: &TagWriteBack) -> Result<Vec<String>> {
    use lofty::config::WriteOptions;
    use lofty::picture::Picture;
    use lofty::tag::Accessor;

    let mut tagged = Probe::open(path)?.read()?;
    let has_existing_lyrics = find_text(&ordered_tags(&tagged), is_lyrics_key).is_some();
    let tag_type = tagged.primary_tag_type();
    if tagged.tag(tag_type).is_none() {
        tagged.insert_tag(Tag::new(tag_type));
    }
    let Some(tag) = tagged.tag_mut(tag_type) else {
        return Ok(Vec::new());
    };

    let mut written = Vec::new();
    let is_empty = |v: Option<&str>| v.map(str::trim).unwrap_or("").is_empty();

    if let Some(title) = update.title.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if update.overwrite || is_empty(tag.title().as_deref()) {
            if update.overwrite {
                remove_matching_keys(tag, |k| *k == ItemKey::TrackTitle || unknown_ci(k, &["TITLE"]));
            }
            tag.set_title(title.to_string());
            written.push("title".to_string());
        }
    }
    if let Some(artists) = update.artists.as_ref().filter(|v| !v.is_empty()) {
        let joined = artists
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" / ");
        if !joined.is_empty() && (update.overwrite || is_empty(tag.artist().as_deref())) {
            if update.overwrite {
                remove_matching_keys(tag, |k| *k == ItemKey::TrackArtist || *k == ItemKey::TrackArtists);
            }
            tag.set_artist(joined);
            written.push("artist".to_string());
        }
    }
    if let Some(album) = update.album.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if update.overwrite || is_empty(tag.album().as_deref()) {
            if update.overwrite {
                remove_matching_keys(tag, |k| *k == ItemKey::AlbumTitle || unknown_ci(k, &["ALBUM"]));
            }
            tag.set_album(album.to_string());
            written.push("album".to_string());
        }
    }
    if let Some(aa) = update
        .album_artist
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if update.overwrite || is_empty(tag.get_string(&ItemKey::AlbumArtist)) {
            tag.remove_key(&ItemKey::AlbumArtist);
            tag.insert_text(ItemKey::AlbumArtist, aa.to_string());
            written.push("album_artist".to_string());
        }
    }
    if let Some(genre) = update.genre.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if update.overwrite || is_empty(tag.genre().as_deref()) {
            if update.overwrite {
                remove_matching_keys(tag, |k| *k == ItemKey::Genre || unknown_ci(k, &["GENRE"]));
            }
            tag.set_genre(genre.to_string());
            written.push("genre".to_string());
        }
    }
    if let Some(year) = update.year.filter(|y| (1000..=9999).contains(y)) {
        if update.overwrite || tag.year().is_none() {
            if update.overwrite {
                remove_matching_keys(tag, |k| *k == ItemKey::Year || *k == ItemKey::RecordingDate);
            }
            tag.set_year(year as u32);
            written.push("year".to_string());
        }
    }
    if let Some(track_no) = update.track_no.filter(|&n| n > 0) {
        if update.overwrite || tag.track().is_none() {
            tag.remove_key(&ItemKey::TrackNumber);
            tag.set_track(track_no);
            written.push("track_no".to_string());
        }
    }
    if let Some(disc_no) = update.disc_no.filter(|&n| n > 0) {
        if update.overwrite || tag.disk().is_none() {
            tag.remove_key(&ItemKey::DiscNumber);
            tag.set_disk(disc_no);
            written.push("disc_no".to_string());
        }
    }
    if let Some(lyrics) = update.lyrics.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if update.overwrite || !has_existing_lyrics {
            if update.overwrite {
                remove_matching_keys(tag, is_lyrics_key);
            } else {
                tag.remove_key(&ItemKey::Lyrics);
            }
            tag.insert_text(ItemKey::Lyrics, lyrics.to_string());
            written.push("lyrics".to_string());
        }
    }
    if let Some((mime, bytes)) = update.cover.as_ref().filter(|(_, b)| b.len() >= 16) {
        if update.overwrite || tag.pictures().is_empty() {
            let mut pic = Picture::new_unchecked(
                PictureType::CoverFront,
                Some(mime_from_str(mime)),
                None,
                bytes.clone(),
            );
            pic.set_pic_type(PictureType::CoverFront);
            if update.overwrite {
                clear_all_pictures(tag);
            }
            tag.push_picture(pic);
            written.push("cover".to_string());
        }
    }

    if !written.is_empty() {
        if update.overwrite {
            let other_types: Vec<_> = tagged
                .tags()
                .iter()
                .map(|t| t.tag_type())
                .filter(|&tt| tt != tag_type)
                .collect();
            for tt in other_types {
                if let Some(other) = tagged.tag_mut(tt) {
                    strip_written_fields_from_secondary_tag(other, &written);
                }
            }
        }
        ensure_flac_end_padding(path)?;
        tagged.save_to_path(path, WriteOptions::default())?;
    }
    Ok(written)
}
