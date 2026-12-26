use crate::{AppCore, AppError, AppResult};
use sonora_core::{MediaMetadata, ParsedScanEntry, ProviderConfig, ProviderSubtype, ScanMode, ScanRequest, ScanRun};
use sonora_library::{Library, ScanOutcome, ScanProgress};
use sonora_storage::RemoteEntry;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn scan_err(e: impl std::fmt::Display) -> AppError {
    AppError::new("scan", e.to_string())
}

fn native_local(provider: &ProviderConfig) -> bool {
    provider.category == sonora_core::ProviderCategory::Local || provider.subtype == ProviderSubtype::SmbMounted
}

/// Extensions that the parser/decoder stack can inspect. A file with an
/// unexpected extension is still discovered by full listing but not sent to
/// metadata probing; the player never guesses metadata from filenames online.
fn is_ignored_system_dir(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "system volume information"
            | "$recycle.bin"
            | "#recycle"
            | "@eadir"
            | ".trash"
            | ".trash-1000"
            | ".spotlight-v100"
            | ".fseventsd"
    )
}

fn is_audio_name(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "flac" | "m4a" | "m4b" | "mp4" | "aac" | "wav" | "wave" | "mp3" | "ogg" | "oga" | "opus" | "aif" | "aiff" | "ape" | "wv")
}

fn trimmed(path: &str) -> &str {
    path.trim().trim_matches('/')
}

/// Decide whether a remote directory may contain files in the requested folder.
fn directory_relevant(path: &str, target: &str) -> bool {
    if target.is_empty() {
        return true;
    }
    let p = trimmed(path);
    if p.is_empty() || p == target {
        return true;
    }
    // ancestor of target, or descendant of target; never a sibling with a shared text prefix
    target.strip_prefix(p).map(|rest| rest.starts_with('/')).unwrap_or(false)
        || p.strip_prefix(target).map(|rest| rest.starts_with('/')).unwrap_or(false)
}

fn file_relevant(path: &str, target: &str) -> bool {
    if target.is_empty() {
        return true;
    }
    let p = trimmed(path);
    p == target || p.strip_prefix(target).map(|rest| rest.starts_with('/')).unwrap_or(false)
}

fn is_generic_music_dir(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "music"
            | "音乐"
            | "songs"
            | "歌曲"
            | "downloads"
            | "下载"
            | "qq音乐"
            | "网易云音乐"
            | "cloudmusic"
            | "audio"
            | "flac"
            | "lossless"
            | "无损"
            | "无损音乐"
    )
}

fn strip_leading_track_no(stem: &str) -> (Option<u32>, &str) {
    let trimmed = stem.trim();
    let digit_len = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digit_len == 0 || digit_len > 3 || digit_len >= trimmed.len() {
        return (None, trimmed);
    }
    let rest = &trimmed[digit_len..];
    for sep in [" - ", ". ", ".", "、", " "] {
        if let Some(after) = rest.strip_prefix(sep) {
            let after = after.trim();
            if !after.is_empty() {
                if let Ok(num) = trimmed[..digit_len].parse::<u32>() {
                    if num > 0 {
                        return (Some(num), after);
                    }
                }
            }
        }
    }
    (None, trimmed)
}

/// Pure-local metadata guess derived solely from a remote entry's filename,
/// extension, and parent folder (zero network requests). Used for listing-first
/// 115 indexing and graceful rate-limit fallback; real duration & specs are
/// probed accurately when playback begins.
fn metadata_from_remote_entry(entry: &RemoteEntry) -> MediaMetadata {
    let (stem, ext) = entry
        .name
        .rsplit_once('.')
        .map(|(s, e)| (s.trim(), e.to_ascii_lowercase()))
        .unwrap_or((entry.name.trim(), String::new()));
    let (track_no, body) = strip_leading_track_no(stem);
    let (artists, title) = if let Some((left, right)) = body.split_once(" - ") {
        let left = left.trim();
        let right = right.trim();
        if !left.is_empty() && !right.is_empty() {
            (sonora_library::split_artists(&[left.to_string()]), right.to_string())
        } else {
            (Vec::new(), body.to_string())
        }
    } else {
        (Vec::new(), body.to_string())
    };
    let album = entry
        .remote_path
        .rsplit_once('/')
        .and_then(|(dir, _)| dir.rsplit('/').next())
        .map(str::trim)
        .filter(|name| !name.is_empty() && !is_generic_music_dir(name))
        .map(str::to_string);
    let codec = match ext.as_str() {
        "flac" => Some("flac"),
        "mp3" => Some("mp3"),
        "m4a" | "m4b" | "mp4" => Some("mp4"),
        "aac" => Some("aac"),
        "wav" | "wave" => Some("pcm_wav"),
        "ogg" | "oga" => Some("vorbis"),
        "opus" => Some("opus"),
        "aif" | "aiff" => Some("pcm_aiff"),
        "ape" => Some("ape"),
        "wv" => Some("wavpack"),
        _ => None,
    }
    .map(str::to_string);
    let container = if ext.is_empty() { None } else { Some(ext) };

    MediaMetadata {
        title: if title.is_empty() { stem.to_string() } else { title },
        artists,
        album,
        track_no,
        duration_ms: 0,
        codec,
        container,
        ..Default::default()
    }
}

struct RemoteScan<'a, 'p> {
    lib: &'a Library,
    provider: ProviderConfig,
    secrets: Arc<std::sync::Mutex<BTreeMap<String, String>>>,
    secret_cb: sonora_storage::SecretUpdateCallback,
    run_id: &'a str,
    generation: i64,
    target: String,
    incremental_skip: bool,
    reread_tags: bool,
    cancel: &'a AtomicBool,
    progress: Option<&'p mut dyn FnMut(ScanProgress)>,
    visited_dirs: BTreeSet<String>,
    batch: Vec<ParsedScanEntry>,
    listed: u64,
    changed: u64,
    skipped: u64,
    consecutive_rate_limits: u32,
}

impl<'a, 'p> RemoteScan<'a, 'p> {
    fn report(&mut self, current: &str) {
        if let Some(cb) = self.progress.as_deref_mut() {
            cb(ScanProgress {
                run_id: self.run_id.to_string(),
                provider_id: self.provider.id.clone(),
                generation: self.generation,
                listed: self.listed,
                changed: self.changed,
                skipped: self.skipped,
                total: None,
                current_path: Some(current.to_string()),
            });
        }
    }

    fn flush(&mut self) -> AppResult<()> {
        if self.batch.is_empty() {
            return Ok(());
        }
        let entries = std::mem::take(&mut self.batch);
        self.lib.stage_parsed_entries(self.run_id, &entries).map_err(scan_err)?;
        Ok(())
    }

    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    fn sleep_cancellable(&self, total_ms: u64) -> bool {
        let mut remaining = total_ms;
        while remaining > 0 {
            if self.cancelled() {
                return true;
            }
            let slice = remaining.min(200);
            std::thread::sleep(std::time::Duration::from_millis(slice));
            remaining -= slice;
        }
        self.cancelled()
    }

    fn current_secrets(&self) -> BTreeMap<String, String> {
        self.secrets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn read_sidecar(&self, entry: &RemoteEntry) -> Option<String> {
        let secrets = self.current_secrets();
        let reader = sonora_storage::open_reader_with_callback(
            &self.provider,
            &secrets,
            &entry.remote_key,
            &entry.remote_path,
            entry.size,
            Some(self.secret_cb.clone()),
        )
        .ok()?;
        // Lyrics sidecars are user files; cap pathological inputs at 4 MiB and
        // tolerate UTF-16 LE/BE as well as UTF-8 with BOM.
        let mut bytes = Vec::new();
        reader.take(4 * 1024 * 1024).read_to_end(&mut bytes).ok()?;
        let text = sonora_library::tags::decode_text(&bytes);
        let text = text.trim_start_matches('\u{feff}').to_string();
        if text.trim().is_empty() { None } else { Some(text) }
    }

    fn walk(&mut self, dir_key: &str, _dir_path: &str, depth: usize) -> AppResult<()> {
        if depth > 64 {
            return Err(AppError::new("remote_scan_depth", "远端目录层级超过 64"));
        }
        if self.cancelled() {
            return Ok(());
        }
        if !self.visited_dirs.insert(dir_key.to_string()) {
            return Ok(());
        }
        let secrets = self.current_secrets();
        let entries = sonora_storage::list_entries_with_callback(
            &self.provider,
            &secrets,
            dir_key,
            Some(self.secret_cb.clone()),
        )
        .map_err(|e| AppError::new(e.code(), e.to_string()))?;

        // Index user-owned .lrc sidecar entries lazily; download only when its
        // matching audio file is actually parsed.
        let mut lrc_entries: BTreeMap<String, RemoteEntry> = BTreeMap::new();
        for entry in entries.iter().filter(|e| !e.is_dir) {
            let lower = entry.name.to_ascii_lowercase();
            if let Some(stem) = lower.strip_suffix(".lrc") {
                lrc_entries.insert(stem.to_string(), entry.clone());
            }
        }

        for entry in entries {
            if self.cancelled() {
                return Ok(());
            }
            if entry.is_dir {
                if entry.name == "."
                    || entry.name == ".."
                    || entry.remote_key == dir_key
                    || is_ignored_system_dir(&entry.name)
                {
                    continue;
                }
                if directory_relevant(&entry.remote_path, &self.target) {
                    self.walk(&entry.remote_key, &entry.remote_path, depth + 1)?;
                }
                continue;
            }
            if !is_audio_name(&entry.name) || !file_relevant(&entry.remote_path, &self.target) {
                continue;
            }
            self.listed += 1;
            self.report(&entry.remote_path);
            let path_hint = Path::new(&entry.name);
            let stem = entry.name.rsplit_once('.').map(|(s, _)| s.to_ascii_lowercase()).unwrap_or_default();
            let has_sidecar = lrc_entries.contains_key(&stem);
            let file_size = entry.size.unwrap_or(0).min(i64::MAX as u64) as i64;
            if self.incremental_skip && !has_sidecar {
                let unchanged = self.lib.remote_source_unchanged(
                    &self.provider.id,
                    &entry.remote_key,
                    file_size,
                    entry.modified_ms,
                    entry.etag.as_deref(),
                ).unwrap_or(false);
                if unchanged {
                    self.skipped += 1;
                    self.batch.push(ParsedScanEntry {
                        remote_key: entry.remote_key,
                        remote_path: entry.remote_path,
                        file_size,
                        mtime_ms: entry.modified_ms,
                        etag: entry.etag,
                        metadata: MediaMetadata::default(),
                        sidecar_lrc: None,
                    });
                    if self.batch.len() >= 24 { self.flush()?; }
                    continue;
                }
            }
            // Cross-provider peer metadata reuse: when another provider already
            // holds the exact same (filename, file_size) with probed metadata,
            // reuse it immediately (0 ms, zero extra remote reads) so both
            // sources merge into a single multi-source logical track.
            if !self.reread_tags && file_size > 0 {
                if let Ok(Some((peer_meta, peer_lrc))) =
                    self.lib
                        .find_peer_metadata_for_file(&self.provider.id, &entry.name, file_size)
                {
                    self.batch.push(ParsedScanEntry {
                        remote_key: entry.remote_key,
                        remote_path: entry.remote_path.clone(),
                        file_size,
                        mtime_ms: entry.modified_ms,
                        etag: entry.etag,
                        metadata: peer_meta,
                        sidecar_lrc: peer_lrc,
                    });
                    self.changed += 1;
                    if self.batch.len() >= 24 {
                        self.flush()?;
                    }
                    continue;
                }
            }
            // Rate-limit guard for unique 115 files: if several consecutive
            // downurl/range requests were rate-limited, fall back to filename
            // metadata so the scan finishes cleanly and can be upgraded later.
            if self.provider.subtype == ProviderSubtype::Pan115
                && self.consecutive_rate_limits >= 3
                && !self.reread_tags
            {
                let metadata = metadata_from_remote_entry(&entry);
                self.batch.push(ParsedScanEntry {
                    remote_key: entry.remote_key,
                    remote_path: entry.remote_path.clone(),
                    file_size,
                    mtime_ms: entry.modified_ms,
                    etag: entry.etag,
                    metadata,
                    sidecar_lrc: None,
                });
                self.changed += 1;
                if self.batch.len() >= 24 {
                    self.flush()?;
                }
                continue;
            }
            const FILE_RATE_BACKOFF_MS: &[u64] = &[3_000, 6_000];
            let mut opened = Err(sonora_storage::StorageError::protocol("scan_init", "uninitialized"));
            for backoff_ms in FILE_RATE_BACKOFF_MS
                .iter()
                .copied()
                .map(Some)
                .chain(std::iter::once(None))
            {
                let secrets = self.current_secrets();
                match sonora_storage::open_reader_with_callback(
                    &self.provider,
                    &secrets,
                    &entry.remote_key,
                    &entry.remote_path,
                    entry.size,
                    Some(self.secret_cb.clone()),
                ) {
                    Ok(r) => {
                        opened = Ok(r);
                        break;
                    }
                    Err(err)
                        if backoff_ms.is_some()
                            && (err.code().contains("rate") || err.code() == "http_status_429") =>
                    {
                        if self.sleep_cancellable(backoff_ms.unwrap_or(0)) {
                            return Ok(());
                        }
                        opened = Err(err);
                    }
                    Err(err) => {
                        opened = Err(err);
                        break;
                    }
                }
            }
            let (metadata, sidecar_lrc) = match opened {
                Ok(reader) => {
                    self.consecutive_rate_limits = 0;
                    match sonora_library::read_media_metadata_from_reader(reader, path_hint) {
                        Ok(meta) => {
                            let lrc = lrc_entries.get(&stem).and_then(|e| self.read_sidecar(e));
                            (meta, lrc)
                        }
                        Err(_) => (metadata_from_remote_entry(&entry), None),
                    }
                }
                Err(err) => {
                    if err.auth_required() || err.code().contains("auth") {
                        return Err(AppError::new(err.code(), err.to_string()));
                    }
                    if err.code().contains("rate") || err.code() == "http_status_429" {
                        self.consecutive_rate_limits += 1;
                    }
                    // Fall back to filename metadata instead of dropping tracks or aborting scan.
                    (metadata_from_remote_entry(&entry), None)
                }
            };
            self.batch.push(ParsedScanEntry {
                remote_key: entry.remote_key,
                remote_path: entry.remote_path.clone(),
                file_size,
                mtime_ms: entry.modified_ms,
                etag: entry.etag,
                metadata,
                sidecar_lrc,
            });
            self.changed += 1;
            if self.batch.len() >= 24 {
                self.flush()?;
            }
        }
        Ok(())
    }
}

impl AppCore {
    /// Reserve a generation and return immediately. No code is scanned yet.
    pub fn begin_scan(&self, request: ScanRequest) -> AppResult<ScanRun> {
        if request.mode == ScanMode::Folder && request.folder.as_deref().unwrap_or("").trim().is_empty() {
            return Err(AppError::invalid("指定目录扫描需要选择子目录"));
        }
        let provider = self.get_provider(&request.provider_id)?;
        if !provider.enabled {
            return Err(AppError::new("provider_disabled", "该存储通道已停用"));
        }
        let descriptor = sonora_storage::descriptor(provider.subtype);
        if !descriptor.capabilities.iter().any(|c| c == "list") {
            return Err(AppError::new("driver_scan_unsupported", "该通道当前没有经过验证的列表读取能力"));
        }
        let lib = &self.library;
        let run = lib.begin_scan(&request).map_err(scan_err)?;
        self.scans.lock().map_err(|_| AppError::internal("scan lock poisoned"))?
            .insert(run.id.clone(), Arc::new(AtomicBool::new(false)));
        Ok(run)
    }

    /// Blocking worker for a run previously reserved by `begin_scan`.
    pub fn execute_scan(
        &self,
        run_id: &str,
        request: &ScanRequest,
        cancel: &AtomicBool,
        progress: Option<&mut dyn FnMut(ScanProgress)>,
    ) -> AppResult<ScanOutcome> {
        let provider = self.get_provider(&request.provider_id)?;
        let lib = self.library.clone();
        let result = if native_local(&provider) {
            lib.scan_local_run(run_id, request, cancel, progress).map_err(scan_err)
        } else {
            let run = lib.get_scan_run(run_id).map_err(scan_err)?.ok_or_else(|| AppError::not_found("扫描任务不存在"))?;
            let secrets = Arc::new(std::sync::Mutex::new(self.secrets(&provider.id)?));
            let vault_cb = self.secret_callback(&provider.id);
            let secrets_for_cb = secrets.clone();
            let secret_cb: sonora_storage::SecretUpdateCallback = Arc::new(move |updates| {
                if let Ok(mut guard) = secrets_for_cb.lock() {
                    for (k, v) in &updates {
                        if !v.trim().is_empty() {
                            guard.insert(k.clone(), v.clone());
                        }
                    }
                }
                vault_cb(updates);
            });
            let target = trimmed(request.folder.as_deref().unwrap_or("")).to_string();
            let mut scanner = RemoteScan {
                lib: &lib,
                provider: provider.clone(),
                secrets,
                secret_cb,
                run_id,
                generation: run.generation,
                target,
                incremental_skip: request.mode == ScanMode::Incremental && !request.reread_tags,
                reread_tags: request.reread_tags,
                cancel,
                progress,
                visited_dirs: BTreeSet::new(),
                batch: Vec::new(),
                listed: 0,
                changed: 0,
                skipped: 0,
                consecutive_rate_limits: 0,
            };
            match scanner.walk("", "/", 0).and_then(|_| {
                if scanner.cancelled() {
                    return lib.cancel_scan(run_id).map_err(scan_err);
                }
                scanner.flush()?;
                lib.commit_scan(run_id).map_err(scan_err)
            }) {
                Ok(outcome) => Ok(outcome),
                Err(err) => {
                    let _ = lib.fail_scan(run_id, &err.code, &err.message);
                    Err(err)
                }
            }
        };
        let _ = self.scans.lock().map(|mut m| { m.remove(run_id); });
        result
    }

    pub fn scan_cancel(&self, run_id: &str) -> AppResult<ScanRun> {
        let token = self.scans.lock().map_err(|_| AppError::internal("scan lock poisoned"))?
            .get(run_id).cloned();
        if let Some(token) = token {
            token.store(true, Ordering::SeqCst);
        } else {
            let _ = self.library.cancel_scan(run_id);
        }
        self.scan_get(run_id)
    }

    pub fn scan_get(&self, run_id: &str) -> AppResult<ScanRun> {
        self.library
            .get_scan_run(run_id).map_err(scan_err)?
            .ok_or_else(|| AppError::not_found("扫描任务不存在"))
    }

    pub fn scan_list(&self, provider_id: Option<&str>) -> AppResult<Vec<ScanRun>> {
        self.library
            .list_scan_runs(provider_id).map_err(scan_err)
    }

    pub fn scan_cancel_token(&self, run_id: &str) -> Option<Arc<AtomicBool>> {
        self.scans.lock().ok()?.get(run_id).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sonora_core::{ProviderCategory, ProviderUpsert, TrackQuery};
    use std::io::Write;
    use std::net::{TcpListener, TcpStream};
    use std::time::Duration;

    #[test]
    fn metadata_from_remote_entry_parses_artist_title_track_no_and_album() {
        let entry = RemoteEntry {
            remote_key: "pick1".into(),
            remote_path: "/音乐/叶惠美/01 - 周杰伦 - 晴天.flac".into(),
            name: "01 - 周杰伦 - 晴天.flac".into(),
            is_dir: false,
            size: Some(30_000_000),
            modified_ms: None,
            etag: None,
            content_type: None,
            provider_file_id: None,
        };
        let meta = metadata_from_remote_entry(&entry);
        assert_eq!(meta.track_no, Some(1));
        assert_eq!(meta.artists, vec!["周杰伦".to_string()]);
        assert_eq!(meta.title, "晴天");
        assert_eq!(meta.album.as_deref(), Some("叶惠美"));
        assert_eq!(meta.codec.as_deref(), Some("flac"));
        assert_eq!(meta.duration_ms, 0);

        let generic = RemoteEntry {
            remote_key: "pick2".into(),
            remote_path: "/音乐/夜曲.mp3".into(),
            name: "夜曲.mp3".into(),
            is_dir: false,
            size: Some(5_000_000),
            modified_ms: None,
            etag: None,
            content_type: None,
            provider_file_id: None,
        };
        let meta2 = metadata_from_remote_entry(&generic);
        assert_eq!(meta2.title, "夜曲");
        assert!(meta2.artists.is_empty());
        assert_eq!(meta2.album, None);
        assert_eq!(meta2.codec.as_deref(), Some("mp3"));
    }

    #[test]
    fn folder_relevance_respects_path_boundaries() {
        assert!(directory_relevant("/Music", "Music/Album"));
        assert!(directory_relevant("Music/Album", "Music"));
        assert!(directory_relevant("Music", "Music"));
        assert!(!directory_relevant("Music2", "Music"));
        assert!(file_relevant("Music/Album/a.flac", "Music"));
        assert!(!file_relevant("Music2/a.flac", "Music"));
        assert!(is_audio_name("A.FLAC"));
        assert!(!is_audio_name("cover.jpg"));
    }

    fn wav(rate: u32, frames: usize, hz: f32) -> Vec<u8> {
        let data_len = (frames * 4) as u32;
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF"); out.extend_from_slice(&(36 + data_len).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt "); out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes()); out.extend_from_slice(&(rate * 4).to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes()); out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data"); out.extend_from_slice(&data_len.to_le_bytes());
        for i in 0..frames {
            let v = ((i as f32 * hz * std::f32::consts::TAU / rate as f32).sin() * 9000.0) as i16;
            out.extend_from_slice(&v.to_le_bytes()); out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    fn header_end(bytes: &[u8]) -> Option<usize> {
        bytes.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4)
    }

    fn handle_fixture(
        stream: &mut TcpStream,
        wav_data: &[u8],
        lrc_data: &[u8],
        log: &std::sync::Mutex<Vec<(String, String)>>,
    ) {
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let mut raw = Vec::new();
        let mut block = [0u8; 2048];
        loop {
            let n = match stream.read(&mut block) { Ok(0) | Err(_) => break, Ok(n) => n };
            raw.extend_from_slice(&block[..n]);
            if let Some(end) = header_end(&raw) {
                let head = String::from_utf8_lossy(&raw[..end]).to_ascii_lowercase();
                let content_len = head.lines().find_map(|l| l.strip_prefix("content-length:")).and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0);
                if content_len > 0 {
                    if raw.len() >= end + content_len { break; }
                } else if head.contains("transfer-encoding: chunked") {
                    // Consume the terminating zero chunk before closing; leaving
                    // unread request bytes can turn close() into a reset on Windows.
                    if raw[end..].windows(5).any(|w| w == b"0\r\n\r\n") { break; }
                } else {
                    break;
                }
            }
        }
        let Some(end) = header_end(&raw) else { return; };
        let text = String::from_utf8_lossy(&raw[..end]);
        let mut lines = text.lines();
        let first = lines.next().unwrap_or_default();
        let mut first_parts = first.split_whitespace();
        let method = first_parts.next().unwrap_or_default().to_ascii_uppercase();
        let target = first_parts.next().unwrap_or("/");
        let path = target.split('?').next().unwrap_or("/");
        log.lock().unwrap().push((method.clone(), path.to_string()));
        let mut range: Option<(usize, usize)> = None;
        let mut headers = BTreeMap::new();
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                let key = k.trim().to_ascii_lowercase();
                let value = v.trim().to_string();
                if key == "range" {
                    if let Some(spec) = value.strip_prefix("bytes=") {
                        if let Some((a, b)) = spec.split_once('-') {
                            let start = a.parse::<usize>().unwrap_or(0);
                            let end = b.parse::<usize>().unwrap_or(usize::MAX);
                            range = Some((start, end));
                        }
                    }
                }
                headers.insert(key, value);
            }
        }
        let root_prop = r#"<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:">
<d:response><d:href>/dav/library/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/dav/library/Music/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype><d:getlastmodified>Wed, 21 Oct 2015 07:28:00 GMT</d:getlastmodified></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
</d:multistatus>"#;
        let music_xml = format!(r#"<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:">
<d:response><d:href>/dav/library/Music/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/dav/library/Music/song.wav</d:href><d:propstat><d:prop><d:resourcetype/><d:getcontentlength>{}</d:getcontentlength><d:getetag>"v1"</d:getetag><d:getcontenttype>audio/wav</d:getcontenttype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/dav/library/Music/song.lrc</d:href><d:propstat><d:prop><d:resourcetype/><d:getcontentlength>{}</d:getcontentlength><d:getetag>"v1"</d:getetag></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/dav/library/Music/plain.wav</d:href><d:propstat><d:prop><d:resourcetype/><d:getcontentlength>{}</d:getcontentlength><d:getetag>"plain-v1"</d:getetag><d:getcontenttype>audio/wav</d:getcontenttype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
<d:response><d:href>/dav/library/Music/cover.jpg</d:href><d:propstat><d:prop><d:resourcetype/><d:getcontentlength>3</d:getcontentlength></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>
</d:multistatus>"#, wav_data.len(), lrc_data.len(), wav_data.len());
        let wav_path = "/dav/library/Music/song.wav";
        let lrc_path = "/dav/library/Music/song.lrc";
        let plain_path = "/dav/library/Music/plain.wav";
        type MockResp<'a> = (u16, &'a str, &'a str, Vec<u8>, Vec<(&'a str, String)>);
        let (status, reason, content_type, body, extra): MockResp<'_> = match (method.as_str(), path) {
            ("PROPFIND", "/dav/library") | ("PROPFIND", "/dav/library/") => (207, "Multi-Status", "application/xml; charset=utf-8", root_prop.as_bytes().to_vec(), vec![]),
            ("PROPFIND", "/dav/library/Music/") | ("PROPFIND", "/dav/library/Music") => (207, "Multi-Status", "application/xml; charset=utf-8", music_xml.into_bytes(), vec![]),
            ("HEAD", p) if p == wav_path || p == lrc_path || p == plain_path => {
                let (data, mime, etag) = if p == lrc_path { (lrc_data, "text/plain", "\"v1\"") } else if p == plain_path { (wav_data, "audio/wav", "\"plain-v1\"") } else { (wav_data, "audio/wav", "\"v1\"") };
                (200, "OK", mime, Vec::new(), vec![("Content-Length", data.len().to_string()), ("ETag", etag.into()), ("Accept-Ranges", "bytes".into())])
            }
            ("GET", p) if p == wav_path || p == lrc_path || p == plain_path => {
                let (data, mime, etag) = if p == lrc_path { (lrc_data, "text/plain", "\"v1\"") } else if p == plain_path { (wav_data, "audio/wav", "\"plain-v1\"") } else { (wav_data, "audio/wav", "\"v1\"") };
                if let Some((start, end_req)) = range {
                    let end = end_req.min(data.len().saturating_sub(1));
                    let slice = if start <= end { data[start..=end].to_vec() } else { Vec::new() };
                    (206, "Partial Content", mime, slice, vec![("Content-Range", format!("bytes {}-{}/{}", start, end, data.len())), ("ETag", etag.into()), ("Accept-Ranges", "bytes".into())])
                } else {
                    (200, "OK", mime, data.to_vec(), vec![("ETag", etag.into()), ("Accept-Ranges", "bytes".into())])
                }
            }
            _ => (404, "Not Found", "text/plain", b"not found".to_vec(), vec![]),
        };
        let actual_len = if method == "HEAD" { extra.iter().find(|(k, _)| *k == "Content-Length").and_then(|(_, v)| v.parse::<usize>().ok()).unwrap_or(0) } else { body.len() };
        let mut response = format!("HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n", status, reason, content_type, actual_len);
        for (k, v) in extra {
            if k != "Content-Length" { response.push_str(&format!("{}: {}\r\n", k, v)); }
        }
        response.push_str("\r\n");
        let _ = stream.write_all(response.as_bytes());
        if method != "HEAD" { let _ = stream.write_all(&body); }
        let _ = headers.get("authorization");
        let _ = stream.flush();
    }

    #[test]
    fn webdav_remote_scan_stages_audio_sidecar_and_commits() {
        let wav_data = wav(8000, 8000, 440.0);
        let lrc_data = "[00:00.00]遥测歌词\n[00:00.50]第二行".as_bytes().to_vec();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false)); let stop_server = stop.clone();
        let request_log: Arc<std::sync::Mutex<Vec<(String, String)>>> = Arc::new(std::sync::Mutex::new(Vec::new()));
        let request_log_server = request_log.clone();
        let wav_server = Arc::new(wav_data);
        let lrc_server = Arc::new(lrc_data);
        let server = std::thread::spawn(move || {
            while !stop_server.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let wav = wav_server.clone();
                        let lrc = lrc_server.clone();
                        let log = request_log_server.clone();
                        std::thread::spawn(move || handle_fixture(&mut stream, wav.as_slice(), lrc.as_slice(), &log));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(2)),
                    Err(_) => break,
                }
            }
        });
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/test-tmp").join(format!("remote-scan-{}", sonora_core::new_id()));
        std::fs::create_dir_all(&base).unwrap();
        let core = AppCore::open_for_test(&base, [9u8; 32]).unwrap();
        let mut config = BTreeMap::new();
        config.insert("base_url".into(), serde_json::Value::String(format!("http://{addr}/dav")));
        config.insert("root_path".into(), serde_json::Value::String("/library".into()));
        config.insert("username".into(), serde_json::Value::String("alice".into()));
        let mut secrets = BTreeMap::new(); secrets.insert("password".into(), "secret".into());
        let provider = core.providers_create(ProviderUpsert {
            id: None, category: ProviderCategory::Cloud, subtype: ProviderSubtype::WebdavCloud,
            display_name: "Test WebDAV".into(), config, enabled: true, priority: 10,
            secrets: Some(sonora_core::SecretInput { credential_ref: None, values: secrets }),
        }).unwrap();
        let request = ScanRequest { provider_id: provider.id.clone(), mode: ScanMode::Incremental, folder: None, reread_tags: false };
        let run = core.begin_scan(request.clone()).unwrap();
        let token = AtomicBool::new(false);
        let outcome = core.execute_scan(&run.id, &request, &token, None).unwrap();
        assert_eq!(outcome.state, "committed");
        assert_eq!(outcome.added, 2, "both audio files should be indexed; image is ignored");
        let tracks = core.library_query_tracks(TrackQuery::default()).unwrap().tracks;
        assert_eq!(tracks.len(), 2);
        let song = tracks.iter().find(|t| t.title == "song").unwrap();
        assert_eq!(song.duration_ms, 1000);
        assert_eq!(song.source_count, 1);
        assert!(song.has_sidecar_lrc);
        let lyrics = core.library_get_lyrics(&song.id).unwrap().unwrap();
        assert!(lyrics.lines.iter().any(|l| l.text.contains("遥测歌词")));
        assert!(tracks.iter().any(|t| t.title == "plain" && !t.has_sidecar_lrc));

        // Incremental pass: the no-sidecar audio fingerprint matches, so only
        // directory listings should be needed for it. The sidecar track is
        // deliberately re-read to observe lyric edits.
        request_log.lock().unwrap().clear();
        let run2 = core.begin_scan(ScanRequest { provider_id: provider.id.clone(), mode: ScanMode::Incremental, folder: None, reread_tags: false }).unwrap();
        let second = core.execute_scan(&run2.id, &request, &token, None).unwrap();
        assert_eq!(second.state, "committed");
        assert_eq!(second.touched, 2);
        let requests = request_log.lock().unwrap().clone();
        assert!(!requests.iter().any(|(method, path)| (method == "GET" || method == "HEAD") && path.ends_with("/plain.wav")), "unchanged no-sidecar audio should not be downloaded on incremental scan: {requests:?}");
        assert!(requests.iter().any(|(method, path)| method == "GET" && path.ends_with("/song.wav")), "sidecar-bearing track is reparsed to see lyric changes");
        stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(addr);
        let _ = server.join();
        drop(core);
        let _ = std::fs::remove_dir_all(base);
    }
}
