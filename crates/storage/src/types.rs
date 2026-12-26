//! Serialisable values shared by scanning, playback and health checks.

use serde::{Deserialize, Serialize};
use sonora_core::ProviderSubtype;

/// One item returned by a directory listing.
///
/// `remote_key` is deliberately opaque. Path-oriented drivers use a slash
/// path, while object-store-like drivers use an ID or a sealed blob containing
/// the metadata required to resolve a download later. Callers persist this key
/// and pass it back to `list_entries` (for directories) or `open_reader` (for
/// files). `remote_path` is a human-readable display path, not a lookup key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteEntry {
    pub remote_key: String,
    pub remote_path: String,
    pub name: String,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub modified_ms: Option<i64>,
    pub etag: Option<String>,
    pub content_type: Option<String>,
    /// Original provider object ID when it differs from `remote_key` (115).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_file_id: Option<String>,
}

impl RemoteEntry {
    pub(crate) fn directory(
        remote_key: String,
        remote_path: String,
        name: String,
        modified_ms: Option<i64>,
    ) -> Self {
        Self {
            remote_key,
            remote_path,
            name,
            is_dir: true,
            size: None,
            modified_ms,
            etag: None,
            content_type: None,
            provider_file_id: None,
        }
    }
}

/// Result of a successful connectivity/authentication probe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionReport {
    pub subtype: ProviderSubtype,
    pub online: bool,
    pub checked_at_ms: i64,
    pub latency_ms: u64,
    /// Short, non-secret description of what was verified.
    pub detail: String,
}

/// Join a display path and a child name without doubling separators.
pub(crate) fn join_display(parent: &str, name: &str) -> String {
    let parent = parent.trim().trim_matches('/');
    if parent.is_empty() {
        format!("/{name}")
    } else {
        format!("/{parent}/{name}")
    }
}

/// Normalise a slash-separated relative key and reject traversal.
pub(crate) fn normalize_relative_key(input: &str) -> Result<String, String> {
    let mut parts = Vec::new();
    let slash_normalized = input.replace('\\', "/");
    for raw in slash_normalized.split('/') {
        let part = raw.trim();
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err("path traversal is not allowed".into());
        }
        if part.contains('\0') || part.contains(':') {
            return Err("path segment contains an unsupported character".into());
        }
        parts.push(part);
    }
    Ok(parts.join("/"))
}

/// Decode the small set of HTML entities that cloud file names commonly use.
pub(crate) fn decode_basic_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        rest = &rest[pos..];
        let Some(end) = rest.find(';') else {
            out.push_str(rest);
            return out;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" | "#39" => Some('\''),
            "nbsp" => Some(' '),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => {
                entity[1..].parse::<u32>().ok().and_then(char::from_u32)
            }
            _ => None,
        };
        if let Some(ch) = decoded {
            out.push(ch);
            rest = &rest[end + 1..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// Parse `YYYY-MM-DDTHH:MM:SS[.fraction]Z` (Google Drive timestamps).
pub(crate) fn parse_utc_rfc3339_ms(input: &str) -> Option<i64> {
    let bytes = input.as_bytes();
    if bytes.len() < 20 || bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' {
        return None;
    }
    let year: i64 = input.get(0..4)?.parse().ok()?;
    let month: i64 = input.get(5..7)?.parse().ok()?;
    let day: i64 = input.get(8..10)?.parse().ok()?;
    let hour: i64 = input.get(11..13)?.parse().ok()?;
    let minute: i64 = input.get(14..16)?.parse().ok()?;
    let second: i64 = input.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let mut offset_seconds = 0i64;
    let mut millis = 0i64;
    let mut tail = &input[19..];
    if let Some(fraction) = tail.strip_prefix('.') {
        let digits = fraction.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 {
            return None;
        }
        for index in 0..3 {
            let digit = fraction
                .as_bytes()
                .get(index)
                .filter(|_| index < digits)
                .map(|byte| (byte - b'0') as i64)
                .unwrap_or(0);
            millis = millis * 10 + digit;
        }
        tail = &fraction[digits..];
    }
    if tail.is_empty() || tail == "Z" || tail == "z" {
        // UTC.
    } else if tail.len() == 6 && (tail.starts_with('+') || tail.starts_with('-')) {
        let sign = if tail.starts_with('-') { -1 } else { 1 };
        let oh: i64 = tail.get(1..3)?.parse().ok()?;
        let om: i64 = tail.get(4..6)?.parse().ok()?;
        offset_seconds = sign * (oh * 3600 + om * 60);
    } else {
        return None;
    }
    // Howard Hinnant's civil-date algorithm, returning days since Unix epoch.
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second - offset_seconds;
    Some(seconds * 1000 + millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_keys_and_rejects_traversal() {
        assert_eq!(
            normalize_relative_key("/Music/./Album//01.flac").unwrap(),
            "Music/Album/01.flac"
        );
        assert!(normalize_relative_key("../secret").is_err());
        assert!(normalize_relative_key("C:/secret").is_err());
    }

    #[test]
    fn decodes_cloud_file_names() {
        assert_eq!(
            decode_basic_html("A &amp; B &#x4e2d;.flac"),
            "A & B 中.flac"
        );
        assert_eq!(decode_basic_html("1 &lt; 2"), "1 < 2");
    }

    #[test]
    fn parses_google_timestamps() {
        assert_eq!(parse_utc_rfc3339_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_utc_rfc3339_ms("2024-02-29T12:34:56.789Z"),
            Some(1_709_210_096_789)
        );
    }
}
