//! LRC parser supporting multiple timestamps per line, `[offset:]`, and
//! enhanced-LRC `<mm:ss.xx>` per-word timestamps.

use sonora_core::{LyricWord, LyricsDocument, LyricsLine};

/// Parse LRC or plain lyrics. A positive `[offset:N]` shifts timestamps
/// earlier by `N` milliseconds (the LRC convention).
pub fn parse_lrc(raw: &str, track_id: &str, origin: &str) -> LyricsDocument {
    let clean = raw.strip_prefix('\u{FEFF}').unwrap_or(raw);
    let offset_ms = parse_offset(clean);
    let mut lines: Vec<LyricsLine> = Vec::new();
    let mut saw_timestamp = false;

    for raw_line in clean.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        let mut rest = line.trim_start();
        let mut stamps: Vec<i64> = Vec::new();
        loop {
            if !rest.starts_with('[') {
                break;
            }
            let Some(end) = rest.find(']') else {
                break;
            };
            let inside = &rest[1..end];
            if let Some(ts) = parse_timestamp(inside) {
                stamps.push(ts);
                rest = rest[end + 1..].trim_start();
            } else {
                break;
            }
        }

        if stamps.is_empty() {
            // Ignore bracketed metadata tags such as [ti:...], [ar:...].
            if is_metadata_line(rest) {
                continue;
            }
            let text = rest.trim().to_string();
            if !text.is_empty() {
                let (main, translation) = match split_inline_bilingual(&text) {
                    Some((a, b)) => (a, Some(b)),
                    None => (text, None),
                };
                lines.push(LyricsLine {
                    time_ms: 0,
                    text: main,
                    translation,
                    words: Vec::new(),
                });
            }
            continue;
        }

        saw_timestamp = true;
        let body = rest.trim_end();
        let parsed_words = parse_word_timestamps(body, offset_ms);
        let (text, words) = match parsed_words {
            Some((text, words)) => (text, words),
            None => (body.trim().to_string(), Vec::new()),
        };
        let (main_text, translation, base_words) = match split_inline_bilingual(&text) {
            Some((a, b)) => {
                let trimmed_words = truncate_words_to_text(words, &a);
                (a, Some(b), trimmed_words)
            }
            None => (text, None, words),
        };
        for stamp in stamps {
            let time_ms = (stamp - offset_ms).max(0);
            let adjusted_words = base_words
                .iter()
                .map(|word| LyricWord {
                    time_ms: (word.time_ms - offset_ms).max(0),
                    text: word.text.clone(),
                })
                .collect();
            lines.push(LyricsLine {
                time_ms,
                text: main_text.clone(),
                translation: translation.clone(),
                words: adjusted_words,
            });
        }
    }

    if saw_timestamp {
        lines.sort_by_key(|line| line.time_ms);
        lines = merge_bilingual_lines(lines);
    }

    LyricsDocument {
        track_id: track_id.to_string(),
        origin: origin.to_string(),
        synced: saw_timestamp,
        lines,
        raw: clean.to_string(),
    }
}

fn is_han(c: char) -> bool {
    matches!(
        c as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF
    )
}

fn is_kana(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x31F0..=0x31FF)
}

fn is_hangul(c: char) -> bool {
    matches!(c as u32, 0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x3130..=0x318F)
}

fn is_foreign_letter(c: char) -> bool {
    is_kana(c)
        || is_hangul(c)
        || (c.is_ascii_alphabetic())
        || matches!(c as u32, 0x00C0..=0x024F | 0x0370..=0x03FF | 0x0400..=0x04FF)
}

fn is_cjk_opening_punct(c: char) -> bool {
    matches!(c, '「' | '『' | '（' | '《' | '“' | '【')
}

struct ScriptStats {
    han: usize,
    kana: usize,
    hangul: usize,
    foreign: usize,
    words: usize,
}

fn analyze_script(s: &str) -> ScriptStats {
    let mut han = 0;
    let mut kana = 0;
    let mut hangul = 0;
    let mut foreign = 0;
    for c in s.chars() {
        if is_han(c) {
            han += 1;
        } else if is_kana(c) {
            kana += 1;
            foreign += 1;
        } else if is_hangul(c) {
            hangul += 1;
            foreign += 1;
        } else if is_foreign_letter(c) {
            foreign += 1;
        }
    }
    let words = s.split_whitespace().filter(|w| w.chars().any(is_foreign_letter)).count();
    ScriptStats {
        han,
        kana,
        hangul,
        foreign,
        words,
    }
}

fn is_chinese_like(stats: &ScriptStats) -> bool {
    stats.han >= 2 && stats.kana == 0 && stats.hangul == 0 && stats.foreign < stats.han
}

fn is_foreign_original(stats: &ScriptStats) -> bool {
    stats.kana > 0 || stats.hangul > 0 || (stats.foreign >= 4 && stats.han < stats.foreign)
}

fn normalize_pair(a: &str, b: &str) -> (String, String) {
    let sa = analyze_script(a);
    let sb = analyze_script(b);
    if is_chinese_like(&sa) && sa.foreign == 0 && is_foreign_original(&sb) {
        (b.to_string(), a.to_string())
    } else {
        (a.to_string(), b.to_string())
    }
}

fn split_inline_bilingual(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Explicit bilingual delimiters.
    for sep in [" // ", " / ", " ｜ ", " | ", "\t"] {
        if let Some((left, right)) = trimmed.split_once(sep) {
            let l = left.trim();
            let r = right.trim();
            if !l.is_empty() && !r.is_empty() {
                let sl = analyze_script(l);
                let sr = analyze_script(r);
                let foreign_zh = is_foreign_original(&sl) && sr.han >= 2 && sr.kana == 0 && sr.hangul == 0;
                let zh_foreign = sl.han >= 2 && sl.kana == 0 && sl.hangul == 0 && is_foreign_original(&sr) && sr.foreign >= 4;
                if foreign_zh || zh_foreign {
                    return Some(normalize_pair(l, r));
                }
            }
        }
    }

    // 2. Two or more consecutive ASCII spaces separating foreign original and Chinese translation.
    if let Some(pos) = trimmed.find("  ") {
        let l = trimmed[..pos].trim();
        let r = trimmed[pos..].trim();
        if !l.is_empty() && !r.is_empty() {
            let sl = analyze_script(l);
            let sr = analyze_script(r);
            let foreign_zh = is_foreign_original(&sl) && sr.han >= 2 && sr.kana == 0 && sr.hangul == 0;
            let zh_foreign = sl.han >= 2 && sl.kana == 0 && sl.hangul == 0 && is_foreign_original(&sr) && sr.foreign >= 4;
            if foreign_zh || zh_foreign {
                return Some(normalize_pair(l, r));
            }
        }
    }

    // 3. Single-space boundary fallback: e.g. "It took five seconds to fall in love 可我顷刻间便坠入了爱河".
    // Prefix must have zero Han chars and >= 2 foreign words (or >= 8 foreign letters).
    // Suffix must start with Han (or CJK opening punctuation), contain >= 2 Han chars, and zero Kana/Hangul.
    let bytes = trimmed.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if *b != b' ' {
            continue;
        }
        let l = trimmed[..i].trim();
        let r = trimmed[i + 1..].trim();
        if l.is_empty() || r.is_empty() {
            continue;
        }
        let Some(first_r) = r.chars().next() else {
            continue;
        };
        if !is_han(first_r) && !is_cjk_opening_punct(first_r) {
            continue;
        }
        let sl = analyze_script(l);
        if sl.han != 0 {
            continue;
        }
        if sl.words < 2 && sl.foreign < 8 {
            continue;
        }
        let sr = analyze_script(r);
        if sr.han >= 2 && sr.kana == 0 && sr.hangul == 0 {
            return Some((l.to_string(), r.to_string()));
        }
    }

    None
}

fn truncate_words_to_text(words: Vec<LyricWord>, main_text: &str) -> Vec<LyricWord> {
    if words.is_empty() {
        return words;
    }
    let target_len = main_text.chars().count();
    let mut kept = Vec::new();
    let mut used = 0usize;
    for mut word in words {
        if used >= target_len {
            break;
        }
        let wlen = word.text.chars().count();
        if used + wlen <= target_len {
            used += wlen;
            kept.push(word);
        } else {
            let take = target_len - used;
            let trimmed: String = word.text.chars().take(take).collect();
            let trimmed_end = trimmed.trim_end().to_string();
            if !trimmed_end.is_empty() {
                word.text = trimmed_end;
                kept.push(word);
            }
            break;
        }
    }
    kept
}

fn merge_bilingual_lines(lines: Vec<LyricsLine>) -> Vec<LyricsLine> {
    let mut out: Vec<LyricsLine> = Vec::with_capacity(lines.len());
    let mut i = 0;
    while i < lines.len() {
        let mut group_end = i + 1;
        while group_end < lines.len() {
            let prev_ts = lines[i].time_ms;
            let cur_ts = lines[group_end].time_ms;
            let within = (cur_ts - prev_ts).abs() <= 15;
            if !within {
                break;
            }
            if lines[i].translation.is_some() || lines[group_end].translation.is_some() {
                break;
            }
            if lines[group_end].text.trim().is_empty() || lines[i].text.trim().is_empty() {
                break;
            }
            // Exact timestamp allows standard NetEase/QQ/KuGou bilingual pairs;
            // slight offset (<=15ms) requires contrasting scripts (foreign + Han).
            let exact = cur_ts == prev_ts;
            let sa = analyze_script(&lines[i].text);
            let sb = analyze_script(&lines[group_end].text);
            let contrasting = (is_foreign_original(&sa) && is_chinese_like(&sb))
                || (is_chinese_like(&sa) && is_foreign_original(&sb));
            if exact || contrasting {
                group_end += 1;
            } else {
                break;
            }
        }

        if group_end == i + 1 {
            out.push(lines[i].clone());
            i += 1;
            continue;
        }

        let group = &lines[i..group_end];
        let time_ms = group[0].time_ms;

        // Deduplicate identical texts while preserving order.
        let mut unique: Vec<&LyricsLine> = Vec::new();
        for item in group {
            let t = item.text.trim();
            if t.is_empty() || unique.iter().any(|u| u.text.trim() == t) {
                continue;
            }
            unique.push(item);
        }

        if unique.len() == 1 {
            out.push(unique[0].clone());
        } else if unique.len() == 2 {
            let a = unique[0];
            let b = unique[1];
            let sa = analyze_script(&a.text);
            let sb = analyze_script(&b.text);
            let swap = is_chinese_like(&sa) && sa.foreign == 0 && is_foreign_original(&sb);
            let (primary, trans) = if swap { (b, a) } else { (a, b) };
            out.push(LyricsLine {
                time_ms,
                text: primary.text.clone(),
                translation: Some(trans.text.clone()),
                words: primary.words.clone(),
            });
        } else {
            // 3+ lines at same timestamp (e.g. Japanese + Romaji + Chinese):
            // prefer foreign original (Kana/Hangul/first non-Chinese) on top and
            // Chinese translation (Han with zero Kana/Hangul) underneath.
            let zh_idx = unique.iter().position(|l| {
                let s = analyze_script(&l.text);
                is_chinese_like(&s) && s.foreign == 0
            });
            let orig_idx = unique
                .iter()
                .position(|l| {
                    let s = analyze_script(&l.text);
                    s.kana > 0 || s.hangul > 0
                })
                .or_else(|| (0..unique.len()).find(|&idx| Some(idx) != zh_idx))
                .unwrap_or(0);
            let primary = unique[orig_idx];
            let trans_text = match zh_idx {
                Some(idx) if idx != orig_idx => unique[idx].text.clone(),
                _ => {
                    let rest: Vec<&str> = unique
                        .iter()
                        .enumerate()
                        .filter(|(idx, _)| *idx != orig_idx)
                        .map(|(_, l)| l.text.trim())
                        .collect();
                    rest.join(" / ")
                }
            };
            out.push(LyricsLine {
                time_ms,
                text: primary.text.clone(),
                translation: Some(trans_text),
                words: primary.words.clone(),
            });
        }
        i = group_end;
    }
    out
}

fn parse_offset(raw: &str) -> i64 {
    for line in raw.lines() {
        let trimmed = line.trim();
        let Some(inside) = trimmed
            .strip_prefix('[')
            .and_then(|s| s.split_once(']'))
            .map(|(a, _)| a)
        else {
            continue;
        };
        let Some((key, value)) = inside.split_once(':') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case("offset") {
            if let Ok(parsed) = value.trim().parse::<i64>() {
                return parsed;
            }
        }
    }
    0
}

fn is_metadata_line(rest: &str) -> bool {
    let trimmed = rest.trim();
    if !trimmed.starts_with('[') {
        return false;
    }
    let Some(end) = trimmed.find(']') else {
        return false;
    };
    let inside = &trimmed[1..end];
    let Some((key, _)) = inside.split_once(':') else {
        return false;
    };
    !key.is_empty() && key.chars().all(|c| c.is_ascii_alphabetic())
}

/// Parse `mm:ss`, `mm:ss.xx`, `mm:ss.xxx`, `hh:mm:ss.xx`, or colon-fraction
/// Chinese LRC timestamps like `mm:ss:xx` / `mm:ss:xxx`.
pub fn parse_timestamp(raw: &str) -> Option<i64> {
    let trimmed = raw.trim();
    let (main, fraction) = match trimmed.split_once('.') {
        Some((main, fraction)) => (main, fraction),
        None => (trimmed, ""),
    };
    let parts: Vec<&str> = main.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    if parts
        .iter()
        .any(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    // Disambiguate dotless `[a:b:c]`:
    // - 3-digit `c` (e.g. `00:12:340`) is always milliseconds.
    // - 2-digit `c` with `c >= 60` (e.g. `00:12:85`) is always centiseconds.
    // - Standard `hh:mm:ss.xx` (with dot) stays `hh:mm:ss.xx`.
    let colon_frac = fraction.is_empty()
        && parts.len() == 3
        && (parts[2].len() == 3
            || (parts[2].len() == 2 && parts[2].parse::<i64>().unwrap_or(0) >= 60));
    let effective_fraction = if colon_frac { parts[2] } else { fraction };
    let millis = if effective_fraction.is_empty() {
        0
    } else {
        if !effective_fraction.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let digits: String = effective_fraction.chars().take(3).collect();
        let mut value: i64 = digits.parse().ok()?;
        for _ in digits.len()..3 {
            value *= 10;
        }
        value
    };
    let (hours, minutes, seconds) = if parts.len() == 3 && !colon_frac {
        (
            parts[0].parse::<i64>().ok()?,
            parts[1].parse::<i64>().ok()?,
            parts[2].parse::<i64>().ok()?,
        )
    } else {
        (
            0,
            parts[0].parse::<i64>().ok()?,
            parts[1].parse::<i64>().ok()?,
        )
    };
    if minutes >= 60 && parts.len() == 3 && !colon_frac {
        return None;
    }
    if seconds >= 60 {
        return None;
    }
    Some(((hours * 60 + minutes) * 60 + seconds) * 1000 + millis)
}

/// Parse enhanced-LRC `<mm:ss.xx>` markers. Returns `None` when the line has
/// no word timestamps. Word timestamps here are unadjusted by `[offset:]`.
fn parse_word_timestamps(body: &str, _offset_ms: i64) -> Option<(String, Vec<LyricWord>)> {
    let mut words: Vec<LyricWord> = Vec::new();
    let mut has_tag = false;
    let mut current: Option<LyricWord> = None;
    let mut pending = String::new();
    let mut i = 0;
    let bytes = body.as_bytes();
    while i < body.len() {
        if bytes[i] == b'<' {
            if let Some(rel_end) = body[i + 1..].find('>') {
                let end = i + 1 + rel_end;
                if let Some(ts) = parse_timestamp(&body[i + 1..end]) {
                    has_tag = true;
                    if let Some(word) = current.take() {
                        words.push(word);
                    } else if !pending.is_empty() {
                        // Text before the first word marker has no separate stamp.
                        words.push(LyricWord {
                            time_ms: ts,
                            text: std::mem::take(&mut pending),
                        });
                    }
                    current = Some(LyricWord {
                        time_ms: ts,
                        text: String::new(),
                    });
                    i = end + 1;
                    continue;
                }
            }
        }
        let ch = body[i..].chars().next()?;
        if let Some(word) = current.as_mut() {
            word.text.push(ch);
        } else {
            pending.push(ch);
        }
        i += ch.len_utf8();
    }
    if let Some(word) = current.take() {
        words.push(word);
    }
    if !has_tag {
        return None;
    }
    // Trim surrounding whitespace of the concatenated line while preserving
    // spaces that separate words inside.
    let mut text: String = words.iter().map(|w| w.text.as_str()).collect();
    let trimmed = text.trim();
    if trimmed.len() != text.len() {
        text = trimmed.to_string();
    }
    Some((text, words))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_timestamps_offsets_and_words() {
        let raw = "[ti:Demo]\n[offset:500]\n[00:01.00]Hello\n[00:02.50][00:03.500]Chorus\n[00:04.20]<00:04.20>Word <00:04.70>two\n";
        let doc = parse_lrc(raw, "t1", "embedded");
        assert!(doc.synced);
        assert_eq!(doc.lines.len(), 4);
        assert_eq!(doc.lines[0].time_ms, 500);
        assert_eq!(doc.lines[1].time_ms, 2000);
        assert_eq!(doc.lines[2].time_ms, 3000);
        assert_eq!(doc.lines[3].text, "Word two");
        assert_eq!(doc.lines[3].words.len(), 2);
        assert_eq!(doc.lines[3].words[0].time_ms, 3700);
        assert_eq!(doc.lines[3].words[1].time_ms, 4200);
    }

    #[test]
    fn parses_plain_lyrics() {
        let doc = parse_lrc("line one\nline two", "t2", "sidecar");
        assert!(!doc.synced);
        assert_eq!(doc.lines.len(), 2);
        assert_eq!(doc.lines[0].time_ms, 0);
        assert_eq!(doc.lines[0].translation, None);
    }

    #[test]
    fn merges_same_timestamp_bilingual_lines() {
        let raw = "[00:05.00]It took five seconds to fall in love\n[00:05.00]可我顷刻间便坠入了爱河\n[00:10.00]你好世界\n[00:10.00]こんにちは世界\n[00:15.00]사랑해\n[00:15.01]我爱你\n";
        let doc = parse_lrc(raw, "t3", "sidecar");
        assert_eq!(doc.lines.len(), 3);
        assert_eq!(doc.lines[0].text, "It took five seconds to fall in love");
        assert_eq!(doc.lines[0].translation.as_deref(), Some("可我顷刻间便坠入了爱河"));
        // Chinese-first pair swaps foreign original to top.
        assert_eq!(doc.lines[1].text, "こんにちは世界");
        assert_eq!(doc.lines[1].translation.as_deref(), Some("你好世界"));
        // Slight offset (10ms) with contrasting scripts merges cleanly.
        assert_eq!(doc.lines[2].text, "사랑해");
        assert_eq!(doc.lines[2].translation.as_deref(), Some("我爱你"));
    }

    #[test]
    fn splits_inline_bilingual_with_separator_and_space() {
        let raw = "[00:01.00]It took five seconds to fall in love 可我顷刻间便坠入了爱河\n[00:04.00]Hello world / 你好世界\n[00:07.00]君の名は  你的名字\n";
        let doc = parse_lrc(raw, "t4", "embedded");
        assert_eq!(doc.lines.len(), 3);
        assert_eq!(doc.lines[0].text, "It took five seconds to fall in love");
        assert_eq!(doc.lines[0].translation.as_deref(), Some("可我顷刻间便坠入了爱河"));
        assert_eq!(doc.lines[1].text, "Hello world");
        assert_eq!(doc.lines[1].translation.as_deref(), Some("你好世界"));
        assert_eq!(doc.lines[2].text, "君の名は");
        assert_eq!(doc.lines[2].translation.as_deref(), Some("你的名字"));
    }

    #[test]
    fn does_not_split_chinese_line_with_english_word() {
        let raw = "[00:01.00]我只想说 Hello 世界\n[00:03.00]Baby 今晚月色真美\n";
        let doc = parse_lrc(raw, "t5", "embedded");
        assert_eq!(doc.lines.len(), 2);
        assert_eq!(doc.lines[0].text, "我只想说 Hello 世界");
        assert_eq!(doc.lines[0].translation, None);
        assert_eq!(doc.lines[1].text, "Baby 今晚月色真美");
        assert_eq!(doc.lines[1].translation, None);
    }

    #[test]
    fn parses_colon_millisecond_timestamps() {
        assert_eq!(parse_timestamp("00:12:85"), Some(12_850));
        assert_eq!(parse_timestamp("00:12:340"), Some(12_340));
        assert_eq!(parse_timestamp("01:02:03.45"), Some(3_723_450));
    }

    #[test]
    fn parse_lrc_strips_leading_utf8_bom() {
        let with_offset = parse_lrc(
            "\u{FEFF}[offset:500]\n[ti:BOM Song]\n[00:01.00]Hello\n",
            "bom1",
            "sidecar",
        );
        assert!(with_offset.synced);
        assert_eq!(with_offset.lines.len(), 1);
        assert_eq!(with_offset.lines[0].time_ms, 500);
        assert_eq!(with_offset.lines[0].text, "Hello");

        let direct = parse_lrc("\u{FEFF}[00:01.20]First line\n", "bom2", "sidecar");
        assert!(direct.synced);
        assert_eq!(direct.lines.len(), 1);
        assert_eq!(direct.lines[0].time_ms, 1200);
        assert_eq!(direct.lines[0].text, "First line");
    }
}
