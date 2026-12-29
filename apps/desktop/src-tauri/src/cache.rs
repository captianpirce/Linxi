use serde::Serialize;
use sonora_app::AppError;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const WEBVIEW_CACHE_SUBDIRS: &[&str] = &[
    "EBWebView/Default/Cache",
    "EBWebView/Default/Code Cache",
    "EBWebView/Default/GPUCache",
    "EBWebView/Default/DawnCache",
    "EBWebView/Default/DawnGraphiteCache",
    "EBWebView/Default/DawnWebGPUCache",
    "EBWebView/Default/Service Worker/CacheStorage",
    "EBWebView/GrShaderCache",
    "EBWebView/ShaderCache",
    "EBWebView/GraphiteDawnCache",
    "EBWebView/Crashpad/reports",
    "Default/Cache",
    "Default/Code Cache",
    "Default/GPUCache",
];

#[derive(Debug, Clone, Serialize)]
pub struct CacheStatus {
    pub effective_dir: String,
    pub default_dir: String,
    pub custom_dir: Option<String>,
    pub clear_on_exit: bool,
    pub total_bytes: u64,
    pub thumb_bytes: u64,
    pub webview_bytes: u64,
    pub file_count: u64,
    pub restart_required_for_webview: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CacheClearResult {
    pub freed_bytes: u64,
    pub removed_files: u64,
    pub skipped_locked: u64,
    pub remaining_bytes: u64,
}

pub(crate) fn default_cache_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("cache")
}

pub(crate) fn effective_cache_dir(data_dir: &Path, configured: Option<&str>) -> PathBuf {
    if let Some(raw) = configured.map(str::trim).filter(|s| !s.is_empty()) {
        let candidate = PathBuf::from(raw);
        if candidate.is_absolute() {
            return candidate;
        }
    }
    default_cache_dir(data_dir)
}

pub(crate) fn active_thumbs_dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join("artwork_thumbs")
}

pub(crate) fn active_webview_dir(cache_dir: &Path) -> PathBuf {
    cache_dir.join("webview")
}

pub(crate) fn validate_custom_cache_dir(raw: &str) -> Result<PathBuf, AppError> {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'').trim();
    if trimmed.is_empty() {
        return Err(AppError::invalid("缓存目录不能为空"));
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err(AppError::invalid("缓存目录必须是绝对路径"));
    }
    if path.exists() && !path.is_dir() {
        return Err(AppError::invalid("指定的缓存路径已存在且不是文件夹"));
    }
    std::fs::create_dir_all(&path)
        .map_err(|e| AppError::new("CACHE_DIR_INVALID", format!("无法创建缓存目录：{e}")))?;
    Ok(path)
}

fn push_unique(seen: &mut BTreeSet<String>, out: &mut Vec<PathBuf>, path: PathBuf) {
    let key = path.to_string_lossy().to_ascii_lowercase();
    if seen.insert(key) {
        out.push(path);
    }
}

fn collect_targets(data_dir: &Path, cache_dir: &Path, startup_cache_dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut seen_thumbs = BTreeSet::new();
    let mut seen_wv = BTreeSet::new();
    let mut thumb_dirs = Vec::new();
    let mut webview_dirs = Vec::new();

    for root in [cache_dir, startup_cache_dir] {
        push_unique(&mut seen_thumbs, &mut thumb_dirs, active_thumbs_dir(root));
        let wv_root = active_webview_dir(root);
        for rel in WEBVIEW_CACHE_SUBDIRS {
            push_unique(&mut seen_wv, &mut webview_dirs, wv_root.join(rel));
        }
    }

    // Include legacy cache directories directly under `data_dir` so upgrading
    // users see and can reclaim old thumbnail/WebView2 cache files safely.
    push_unique(&mut seen_thumbs, &mut thumb_dirs, data_dir.join("artwork_thumbs"));
    let legacy_wv = data_dir.join("webview");
    for rel in WEBVIEW_CACHE_SUBDIRS {
        push_unique(&mut seen_wv, &mut webview_dirs, legacy_wv.join(rel));
    }

    (thumb_dirs, webview_dirs)
}

fn dir_stats(path: &Path) -> (u64, u64) {
    if !path.is_dir() {
        return (0, 0);
    }
    let mut bytes = 0u64;
    let mut files = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(entry.path());
            } else if ft.is_file() {
                if let Ok(meta) = entry.metadata() {
                    bytes = bytes.saturating_add(meta.len());
                    files = files.saturating_add(1);
                }
            }
        }
    }
    (bytes, files)
}

fn clear_dir_contents(path: &Path) -> (u64, u64, u64) {
    if !path.is_dir() {
        return (0, 0, 0);
    }
    let mut freed = 0u64;
    let mut removed = 0u64;
    let mut skipped = 0u64;
    let mut dirs_postorder = Vec::new();
    let mut stack = vec![path.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() {
                dirs_postorder.push(p.clone());
                stack.push(p);
            } else if ft.is_file() {
                let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
                match std::fs::remove_file(&p) {
                    Ok(()) => {
                        freed = freed.saturating_add(len);
                        removed = removed.saturating_add(1);
                    }
                    Err(_) => {
                        skipped = skipped.saturating_add(1);
                    }
                }
            }
        }
    }

    for dir in dirs_postorder.into_iter().rev() {
        let _ = std::fs::remove_dir(&dir);
    }

    (freed, removed, skipped)
}

pub(crate) fn get_status(
    data_dir: &Path,
    cache_dir: &Path,
    startup_cache_dir: &Path,
    custom_dir: Option<String>,
    clear_on_exit: bool,
) -> CacheStatus {
    let (thumb_dirs, webview_dirs) = collect_targets(data_dir, cache_dir, startup_cache_dir);
    let mut thumb_bytes = 0u64;
    let mut webview_bytes = 0u64;
    let mut file_count = 0u64;

    for dir in &thumb_dirs {
        let (b, f) = dir_stats(dir);
        thumb_bytes = thumb_bytes.saturating_add(b);
        file_count = file_count.saturating_add(f);
    }
    for dir in &webview_dirs {
        let (b, f) = dir_stats(dir);
        webview_bytes = webview_bytes.saturating_add(b);
        file_count = file_count.saturating_add(f);
    }

    let restart_required_for_webview = !cache_dir
        .to_string_lossy()
        .eq_ignore_ascii_case(&startup_cache_dir.to_string_lossy());

    CacheStatus {
        effective_dir: cache_dir.to_string_lossy().into_owned(),
        default_dir: default_cache_dir(data_dir).to_string_lossy().into_owned(),
        custom_dir,
        clear_on_exit,
        total_bytes: thumb_bytes.saturating_add(webview_bytes),
        thumb_bytes,
        webview_bytes,
        file_count,
        restart_required_for_webview,
    }
}

pub(crate) fn clear_cache(
    data_dir: &Path,
    cache_dir: &Path,
    startup_cache_dir: &Path,
) -> CacheClearResult {
    let (thumb_dirs, webview_dirs) = collect_targets(data_dir, cache_dir, startup_cache_dir);
    let mut freed_bytes = 0u64;
    let mut removed_files = 0u64;
    let mut skipped_locked = 0u64;

    for dir in thumb_dirs.iter().chain(webview_dirs.iter()) {
        let (f, r, s) = clear_dir_contents(dir);
        freed_bytes = freed_bytes.saturating_add(f);
        removed_files = removed_files.saturating_add(r);
        skipped_locked = skipped_locked.saturating_add(s);
    }

    let mut remaining_bytes = 0u64;
    for dir in thumb_dirs.iter().chain(webview_dirs.iter()) {
        let (b, _) = dir_stats(dir);
        remaining_bytes = remaining_bytes.saturating_add(b);
    }

    CacheClearResult {
        freed_bytes,
        removed_files,
        skipped_locked,
        remaining_bytes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(label: &str) -> PathBuf {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../target/test_tmp")
            .join(format!("cache-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        base
    }

    #[test]
    fn clear_cache_cleans_only_disposable_dirs_and_protects_user_data() {
        let root = temp_root("protect");
        let data_dir = root.join("data");
        std::fs::create_dir_all(data_dir.join("fonts")).unwrap();
        std::fs::create_dir_all(data_dir.join("artwork")).unwrap();
        std::fs::write(data_dir.join("library.sqlite"), b"db").unwrap();
        std::fs::write(data_dir.join("credentials.vault"), b"vault").unwrap();
        std::fs::write(data_dir.join("settings.json"), b"{}").unwrap();
        std::fs::write(data_dir.join("fonts/custom.ttf"), b"font").unwrap();
        std::fs::write(data_dir.join("artwork/abc.jpg"), b"art").unwrap();

        // Even if the user accidentally points cache_dir at data_dir itself,
        // user databases/vault/settings/fonts/artwork must never be touched.
        std::fs::create_dir_all(active_thumbs_dir(&data_dir)).unwrap();
        std::fs::write(active_thumbs_dir(&data_dir).join("t1_128.jpg"), vec![1u8; 100]).unwrap();
        let wv_cache = active_webview_dir(&data_dir).join("EBWebView/Default/Cache");
        std::fs::create_dir_all(&wv_cache).unwrap();
        std::fs::write(wv_cache.join("data_0"), vec![2u8; 200]).unwrap();

        // Legacy cache under data_dir is also cleared.
        std::fs::create_dir_all(data_dir.join("artwork_thumbs")).unwrap();
        std::fs::write(data_dir.join("artwork_thumbs/t2_128.jpg"), vec![3u8; 50]).unwrap();

        let status = get_status(&data_dir, &data_dir, &data_dir, None, false);
        assert_eq!(status.thumb_bytes, 150);
        assert_eq!(status.webview_bytes, 200);
        assert_eq!(status.total_bytes, 350);

        let cleared = clear_cache(&data_dir, &data_dir, &data_dir);
        assert_eq!(cleared.freed_bytes, 350);
        assert_eq!(cleared.removed_files, 3);
        assert_eq!(cleared.remaining_bytes, 0);

        assert!(data_dir.join("library.sqlite").exists());
        assert!(data_dir.join("credentials.vault").exists());
        assert!(data_dir.join("settings.json").exists());
        assert!(data_dir.join("fonts/custom.ttf").exists());
        assert!(data_dir.join("artwork/abc.jpg").exists());

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn custom_cache_dir_validation_and_separate_cleanup() {
        let root = temp_root("custom");
        let data_dir = root.join("data");
        let custom_dir = root.join("my_cache");
        let file_path = root.join("not_a_dir.txt");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::write(&file_path, b"x").unwrap();

        assert!(validate_custom_cache_dir("relative/path").is_err());
        assert!(validate_custom_cache_dir(file_path.to_str().unwrap()).is_err());
        let ok = validate_custom_cache_dir(custom_dir.to_str().unwrap()).unwrap();
        assert!(ok.is_dir());

        std::fs::create_dir_all(active_thumbs_dir(&custom_dir)).unwrap();
        std::fs::write(active_thumbs_dir(&custom_dir).join("a_128.jpg"), vec![9u8; 64]).unwrap();

        let status = get_status(
            &data_dir,
            &custom_dir,
            &default_cache_dir(&data_dir),
            Some(custom_dir.to_string_lossy().into_owned()),
            true,
        );
        assert!(status.restart_required_for_webview);
        assert_eq!(status.thumb_bytes, 64);

        let cleared = clear_cache(&data_dir, &custom_dir, &default_cache_dir(&data_dir));
        assert_eq!(cleared.freed_bytes, 64);
        assert_eq!(cleared.removed_files, 1);

        let _ = std::fs::remove_dir_all(root);
    }
}
