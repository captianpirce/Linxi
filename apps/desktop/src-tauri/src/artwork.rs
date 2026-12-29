use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use sonora_app::{AppCore, AppError};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn sanitize_track_id(track_id: &str) -> String {
    track_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(96)
        .collect()
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Load a cached JPEG thumbnail for `track_id` or generate & atomically cache it.
/// Returns `Ok(None)` when the track has no embedded cover art.
pub fn load_or_build_thumb_jpeg(
    core: &AppCore,
    cache_dir: &Path,
    track_id: &str,
    max_dim: u32,
) -> Result<Option<Vec<u8>>, AppError> {
    let dim = max_dim.clamp(64, 640);
    let safe_id = sanitize_track_id(track_id);
    if safe_id.is_empty() {
        return Ok(None);
    }

    let thumbs_dir = crate::cache::active_thumbs_dir(cache_dir);
    let cache_path = thumbs_dir.join(format!("{safe_id}_{dim}.jpg"));
    let none_path = thumbs_dir.join(format!("{safe_id}.none"));

    if cache_path.is_file() {
        if let Ok(bytes) = std::fs::read(&cache_path) {
            if !bytes.is_empty() {
                return Ok(Some(bytes));
            }
        }
    }
    if none_path.is_file() {
        return Ok(None);
    }

    let Some((_cover_key, raw)) = core.library_get_artwork_raw(track_id)? else {
        let _ = std::fs::create_dir_all(&thumbs_dir);
        let _ = std::fs::write(&none_path, b"");
        return Ok(None);
    };

    let img = match image::load_from_memory(&raw) {
        Ok(i) => i,
        Err(_) => return Ok(Some(raw)),
    };
    let resized = img.resize(dim, dim, FilterType::Triangle);
    let rgb = resized.to_rgb8();
    let mut out = Vec::new();
    let mut enc = JpegEncoder::new_with_quality(&mut out, 80);
    if enc
        .encode(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .is_err()
    {
        return Ok(None);
    }

    let _ = std::fs::create_dir_all(&thumbs_dir);
    static TMP_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = TMP_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_path = thumbs_dir.join(format!("{safe_id}_{dim}.{}.{seq}.tmp", std::process::id()));
    if std::fs::write(&tmp_path, &out).is_ok() && std::fs::rename(&tmp_path, &cache_path).is_err() {
        let _ = std::fs::remove_file(&tmp_path);
    }

    Ok(Some(out))
}

/// Base64 data URL helper retained for backward-compatible IPC command callers.
pub fn load_thumb_data_url(
    core: &AppCore,
    data_dir: &Path,
    track_id: &str,
    max_dim: u32,
) -> Result<Option<String>, AppError> {
    let Some(bytes) = load_or_build_thumb_jpeg(core, data_dir, track_id, max_dim)? else {
        return Ok(None);
    };
    Ok(Some(format!(
        "data:image/jpeg;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )))
}

/// Remove cached thumbnails and `.none` marker for `track_id` so freshly
/// scraped artwork appears immediately on the next `linxi-art://` request.
pub fn invalidate_track_thumbs(cache_dir: &Path, track_id: &str) {
    let safe_id = sanitize_track_id(track_id);
    if safe_id.is_empty() {
        return;
    }
    let thumbs_dir = crate::cache::active_thumbs_dir(cache_dir);
    let _ = std::fs::remove_file(thumbs_dir.join(format!("{safe_id}.none")));
    let prefix = format!("{safe_id}_");
    if let Ok(rd) = std::fs::read_dir(&thumbs_dir) {
        for entry in rd.flatten() {
            let name = entry.file_name();
            let name_s = name.to_string_lossy();
            if name_s.starts_with(&prefix) && name_s.ends_with(".jpg") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// Remove stale `.none` negative-cache markers after scanning (and optionally
/// all cached `.jpg` thumbnails when `reread_tags` was requested) so newly
/// embedded covers appear on the next `linxi-art://` request.
pub fn invalidate_after_scan(cache_dir: &Path, clear_all_thumbs: bool) {
    let thumbs_dir = crate::cache::active_thumbs_dir(cache_dir);
    if let Ok(rd) = std::fs::read_dir(&thumbs_dir) {
        for entry in rd.flatten() {
            let name = entry.file_name();
            let name_s = name.to_string_lossy();
            if name_s.ends_with(".none") || (clear_all_thumbs && name_s.ends_with(".jpg")) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

fn sniff_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else {
        "image/jpeg"
    }
}

/// Serve `linxi-art://localhost/track/<id>?dim=<64..640>` directly as binary image
/// so WebView2's native image cache avoids Base64 inflation and JS heap retention.
pub fn handle_artwork_protocol(
    core: Arc<AppCore>,
    cache_dir: PathBuf,
    uri_path: &str,
    query: Option<&str>,
) -> tauri::http::Response<Vec<u8>> {
    let not_found = |ttl: u32| {
        tauri::http::Response::builder()
            .status(404)
            .header("Access-Control-Allow-Origin", "*")
            .header("Cache-Control", format!("public, max-age={ttl}"))
            .body(Vec::new())
            .unwrap()
    };

    let Some(raw_id) = uri_path.strip_prefix("/track/") else {
        return not_found(60);
    };
    let track_id = percent_decode(raw_id.trim_end_matches('/'));
    if track_id.is_empty() {
        return not_found(60);
    }
    let dim = query
        .and_then(|q| {
            q.split('&').find_map(|pair| {
                let (k, v) = pair.split_once('=')?;
                if k == "dim" {
                    v.parse::<u32>().ok()
                } else {
                    None
                }
            })
        })
        .unwrap_or(128)
        .clamp(64, 640);

    match load_or_build_thumb_jpeg(&core, &cache_dir, &track_id, dim) {
        Ok(Some(bytes)) => tauri::http::Response::builder()
            .status(200)
            .header("Content-Type", sniff_image_mime(&bytes))
            .header("Access-Control-Allow-Origin", "*")
            .header("Cache-Control", "public, max-age=31536000, immutable")
            .body(bytes)
            .unwrap(),
        _ => not_found(60),
    }
}
