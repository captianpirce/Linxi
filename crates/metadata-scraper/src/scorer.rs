//! Matching scorer and bilingual LRC timestamp merger ported from
//! `xhongc/music-tag-web` (`smart_tag_resource.py` / `utils.py`) and enhanced
//! with duration closeness and noise-tag stripping.

use crate::{ScrapeCandidate, ScrapeQuery};
use std::collections::{BTreeMap, HashSet};

/// Convert full-width ASCII (`！`..`～`, `　`) to half-width ASCII.
fn fold_fullwidth(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let code = ch as u32;
        if (0xFF01..=0xFF5E).contains(&code) {
            if let Some(c) = char::from_u32(code - 0xFEE0) {
                out.push(c);
                continue;
            }
        } else if ch == '\u{3000}' {
            out.push(' ');
            continue;
        }
        out.push(ch);
    }
    out
}

/// Strip noisy release qualifiers like `(Live)`, `[Hi-Res]`, `（伴奏）`.
fn strip_noise_brackets(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut depth = 0i32;
    for ch in input.chars() {
        if matches!(ch, '(' | '[' | '{' | '（' | '【' | '「') {
            depth += 1;
            continue;
        }
        if matches!(ch, ')' | ']' | '}' | '）' | '】' | '」') {
            if depth > 0 {
                depth -= 1;
            }
            continue;
        }
        if depth == 0 {
            out.push(ch);
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        input.to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn normalize_text(input: &str) -> String {
    let folded = fold_fullwidth(input);
    let stripped = strip_noise_brackets(&folded);
    stripped
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn token_overlap_ratio(a: &str, b: &str) -> f32 {
    let fold_a = fold_fullwidth(a).to_lowercase();
    let fold_b = fold_fullwidth(b).to_lowercase();
    let set_a: HashSet<char> = fold_a.chars().filter(|c| c.is_alphanumeric()).collect();
    let set_b: HashSet<char> = fold_b.chars().filter(|c| c.is_alphanumeric()).collect();
    if set_a.is_empty() || set_b.is_empty() {
        return 0.0;
    }
    let common = set_a.intersection(&set_b).count() as f32;
    let denom = set_a.len().min(set_b.len()) as f32;
    common / denom
}

fn artist_tokens(artists: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for raw in artists {
        for part in raw.split([',', '，', '/', '、', '&', ';', '；']) {
            let n = normalize_text(part);
            if !n.is_empty() && !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

/// Compute a 0..=105 match score (clamped to `-40..=110` internally before returning).
pub fn score_candidate(query: &ScrapeQuery, cand: &ScrapeCandidate, primary_source: &str) -> i32 {
    let mut score = 0i32;

    // 1. Title match
    let q_title = normalize_text(&query.title);
    let c_title = normalize_text(&cand.title);
    if !q_title.is_empty() && !c_title.is_empty() {
        if q_title == c_title {
            score += 40;
        } else if c_title.contains(&q_title) || q_title.contains(&c_title) {
            score += 22;
        } else {
            let ratio = token_overlap_ratio(&query.title, &cand.title);
            if ratio >= 0.7 {
                score += 12;
            } else if ratio < 0.35 {
                score -= 20;
            }
        }
    }

    // 2. Artist match
    let q_artists = artist_tokens(&query.artists);
    let c_artists = artist_tokens(&cand.artists);
    if !q_artists.is_empty() && !c_artists.is_empty() {
        let exact_hits = q_artists
            .iter()
            .filter(|qa| c_artists.iter().any(|ca| ca == *qa))
            .count();
        let sub_hits = q_artists
            .iter()
            .filter(|qa| {
                c_artists
                    .iter()
                    .any(|ca| ca.contains(qa.as_str()) || qa.contains(ca.as_str()))
            })
            .count();
        if exact_hits > 0 {
            score += 30;
        } else if sub_hits > 0 {
            score += 15;
        } else {
            score -= 25;
        }
    }

    // 3. Album match
    if let (Some(qa), Some(ca)) = (&query.album, &cand.album) {
        let nq = normalize_text(qa);
        let nc = normalize_text(ca);
        if !nq.is_empty() && !nc.is_empty() {
            if nq == nc {
                score += 15;
            } else if nc.contains(&nq) || nq.contains(&nc) {
                score += 8;
            }
        }
    }

    // 4. Duration closeness (prevents matching short previews / DJ remixes)
    if query.duration_ms > 0 && cand.duration_ms > 0 {
        let diff_ms = (query.duration_ms - cand.duration_ms).abs();
        if diff_ms <= 3_000 {
            score += 15;
        } else if diff_ms <= 8_000 {
            score += 8;
        } else if diff_ms > 20_000 {
            score -= 15;
        }
    }

    // 5. Primary source tie-breaker (QQ Music preferred by default)
    if cand.source == primary_source {
        score += 5;
    }

    score.clamp(-40, 105)
}

/// Unescape common HTML entities returned by QQ Music lyric API.
pub fn unescape_html(input: &str) -> String {
    let mut out = input
        .replace("&apos;", "'")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#10;", "\n")
        .replace("&#13;", "")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ");
    // Handle numeric decimal/hex entities like &#38; or &#x27; without aborting on bare/invalid "&#".
    let mut cursor = 0usize;
    while let Some(rel) = out[cursor..].find("&#") {
        let start = cursor + rel;
        let rest = &out[start + 2..];
        let Some(semi) = rest.find(';') else {
            cursor = start + 2;
            continue;
        };
        if semi == 0 || semi > 8 {
            cursor = start + 2;
            continue;
        }
        let code_str = &rest[..semi];
        let parsed = if let Some(hex) = code_str.strip_prefix(['x', 'X']) {
            u32::from_str_radix(hex, 16).ok()
        } else {
            code_str.parse::<u32>().ok()
        };
        if let Some(ch) = parsed.and_then(char::from_u32) {
            let replacement = ch.to_string();
            let rep_len = replacement.len();
            out.replace_range(start..start + 2 + semi + 1, &replacement);
            cursor = start + rep_len;
        } else {
            cursor = start + 2;
        }
    }
    out.replace("&amp;", "&")
}

/// Parse one or more leading `[mm:ss.xx]`, `[mm:ss:xx]`, or `[mm:ss]`
/// timestamp tags into `(total_ms, raw_stamp)` pairs plus the remaining lyric text.
fn parse_lrc_timestamps(line: &str) -> Option<(Vec<(i64, String)>, String)> {
    let mut rest = line.trim();
    let mut stamps = Vec::new();
    while rest.starts_with('[') {
        let Some(close) = rest.find(']') else {
            break;
        };
        let tag = &rest[1..close];
        let Some((min_s, sec_s)) = tag.split_once(':') else {
            break;
        };
        let Ok(mins) = min_s.trim().parse::<i64>() else {
            break;
        };
        if mins < 0 {
            break;
        }
        let parsed_sec = if let Some((s, f)) = sec_s.split_once('.') {
            let Ok(sw) = s.trim().parse::<i64>() else {
                break;
            };
            let digits: String = f.chars().take(3).collect();
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                break;
            }
            let val: i64 = digits.parse().ok().unwrap_or(0);
            let ms = match digits.len() {
                1 => val * 100,
                2 => val * 10,
                3 => val,
                _ => 0,
            };
            (sw, ms)
        } else if let Some((s, f)) = sec_s.split_once(':') {
            let Ok(sw) = s.trim().parse::<i64>() else {
                break;
            };
            let digits: String = f.chars().take(3).collect();
            if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                break;
            }
            let val: i64 = digits.parse().ok().unwrap_or(0);
            let ms = match digits.len() {
                1 => val * 100,
                2 => val * 10,
                3 => val,
                _ => 0,
            };
            (sw, ms)
        } else {
            let Ok(sw) = sec_s.trim().parse::<i64>() else {
                break;
            };
            (sw, 0)
        };
        if !(0..60).contains(&parsed_sec.0) {
            break;
        }
        let total_ms = mins * 60_000 + parsed_sec.0 * 1_000 + parsed_sec.1;
        stamps.push((total_ms, rest[..=close].to_string()));
        rest = rest[close + 1..].trim_start();
    }
    if stamps.is_empty() {
        None
    } else {
        Some((stamps, rest.trim().to_string()))
    }
}

/// Returns `true` if `text` contains at least one valid LRC timestamp tag.
pub fn has_lrc_timestamp(text: &str) -> bool {
    text.trim_start_matches('\u{feff}')
        .lines()
        .any(|line| parse_lrc_timestamps(line).is_some())
}

/// Merge original LRC lyrics and an optional translated LRC track into
/// same-timestamp bilingual lines compatible with `sonora-library::lrc`.
pub fn merge_bilingual_lrc(original: &str, translation: Option<&str>) -> String {
    let orig_clean = original
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let Some(trans_raw) = translation
        .map(|s| s.trim_start_matches('\u{feff}').trim())
        .filter(|s| !s.is_empty())
    else {
        return orig_clean.trim().to_string();
    };
    let trans_clean = trans_raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut trans_map: BTreeMap<i64, String> = BTreeMap::new();
    for line in trans_clean.lines() {
        if let Some((stamps, text)) = parse_lrc_timestamps(line) {
            let t = text.trim();
            if !t.is_empty() && t != "//" {
                for (ms, _stamp) in stamps {
                    trans_map.insert(ms, t.to_string());
                }
            }
        }
    }
    if trans_map.is_empty() {
        return orig_clean.trim().to_string();
    }

    let mut out = Vec::new();
    for line in orig_clean.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((stamps, text)) = parse_lrc_timestamps(trimmed) {
            for (ms, stamp) in stamps {
                out.push(format!("{stamp}{text}"));
                if text.is_empty() {
                    continue;
                }
                // Match exact timestamp first, then pick the closest line within ±200ms.
                let matched = trans_map.get(&ms).cloned().or_else(|| {
                    trans_map
                        .range((ms - 200)..=(ms + 200))
                        .min_by_key(|(&k, _)| (k - ms).abs())
                        .map(|(_, v)| v.clone())
                });
                if let Some(tr) = matched {
                    if tr != text {
                        out.push(format!("{stamp}{tr}"));
                    }
                }
            }
        } else {
            out.push(trimmed.to_string());
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_bilingual_lrc_handles_multi_timestamp_lines_and_picks_closest_translation() {
        let orig = "[00:10.00][01:00.00]Hello";
        let trans = "[00:09.82]TooFar\n[00:10.05]你好\n[01:00.00]你好";
        let merged = merge_bilingual_lrc(orig, Some(trans));
        assert_eq!(
            merged,
            "[00:10.00]Hello\n[00:10.00]你好\n[01:00.00]Hello\n[01:00.00]你好"
        );
    }

    #[test]
    fn merge_bilingual_lrc_strips_bom_and_handles_colon_centiseconds() {
        let orig = "\u{feff}[00:05:50]Line";
        let trans = "\u{feff}[00:05.50]译文";
        assert_eq!(merge_bilingual_lrc(orig, Some(trans)), "[00:05:50]Line\n[00:05:50]译文");
        assert!(has_lrc_timestamp(orig));
        assert!(!has_lrc_timestamp("[Verse 1]\nPlain text"));
    }
}
