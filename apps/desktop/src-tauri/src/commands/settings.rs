use crate::{tray, update_main_suspended, window, CmdResult, RuntimeState};
use sonora_app::AppError;
use sonora_core::{AppBootstrap, AppSettings};
use tauri::{AppHandle, Emitter, Manager, State};

#[derive(serde::Serialize)]
pub struct ImportedFontInfo {
    name: String,
    path: String,
}

fn sanitize_font_filename(name: &str) -> Result<String, AppError> {
    let fname = std::path::Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::new("INVALID_FONT", "无效的字体文件名"))?;
    let ext = std::path::Path::new(&fname)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext != "ttf" && ext != "otf" {
        return Err(AppError::new("INVALID_FONT", "仅支持导入 .ttf 或 .otf 字体文件"));
    }
    Ok(fname)
}

#[tauri::command]
pub fn dsp_preset(preset: String) -> CmdResult<sonora_core::DspSettings> {
    Ok(sonora_audio_engine::dsp::preset_settings(&preset))
}

#[tauri::command]
pub fn dsp_parse_profile(name: String, content: String) -> CmdResult<sonora_core::DspSettings> {
    sonora_audio_engine::dsp::parse_third_party_profile(&name, &content)
        .map_err(|e| AppError::new("DSP_PARSE", e))
}

#[tauri::command]
pub fn fonts_list(state: State<'_, RuntimeState>) -> CmdResult<Vec<ImportedFontInfo>> {
    let dir = state.data_dir.join("fonts");
    let mut items = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for entry in rd.flatten() {
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if ext != "ttf" && ext != "otf" {
                continue;
            }
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("Custom Font")
                .to_string();
            items.push(ImportedFontInfo {
                name,
                path: path.to_string_lossy().to_string(),
            });
        }
    }
    items.sort_by_key(|a| a.name.to_lowercase());
    Ok(items)
}

#[tauri::command]
pub fn fonts_import(
    state: State<'_, RuntimeState>,
    name: String,
    data_base64: String,
) -> CmdResult<ImportedFontInfo> {
    use base64::Engine;
    let fname = sanitize_font_filename(&name)?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data_base64.trim())
        .map_err(|e| AppError::new("FONT_DECODE", format!("字体数据解码失败：{e}")))?;
    if bytes.is_empty() || bytes.len() > 64 * 1024 * 1024 {
        return Err(AppError::new("INVALID_FONT", "字体文件大小无效（上限 64 MB）"));
    }
    let dir = state.data_dir.join("fonts");
    std::fs::create_dir_all(&dir).map_err(|e| AppError::new("IO", e.to_string()))?;
    let dest = dir.join(&fname);
    std::fs::write(&dest, &bytes).map_err(|e| AppError::new("IO", format!("保存字体失败：{e}")))?;
    let stem = dest
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Custom Font")
        .to_string();
    Ok(ImportedFontInfo {
        name: stem,
        path: dest.to_string_lossy().to_string(),
    })
}

#[tauri::command]
pub fn fonts_read_base64(state: State<'_, RuntimeState>, path: String) -> CmdResult<String> {
    use base64::Engine;
    let fonts_dir = state.data_dir.join("fonts");
    let canon_dir = std::fs::canonicalize(&fonts_dir)
        .map_err(|_| AppError::new("NOT_FOUND", "字体目录不存在"))?;
    let canon_path = std::fs::canonicalize(&path)
        .map_err(|_| AppError::new("NOT_FOUND", "字体文件不存在"))?;
    if !canon_path.starts_with(&canon_dir) {
        return Err(AppError::new("FORBIDDEN", "仅允许读取应用字体目录内的文件"));
    }
    let ext = canon_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext != "ttf" && ext != "otf" {
        return Err(AppError::new("INVALID_FONT", "仅支持 .ttf 或 .otf 字体"));
    }
    let bytes = std::fs::read(&canon_path).map_err(|e| AppError::new("IO", e.to_string()))?;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

#[tauri::command]
pub fn app_bootstrap(state: State<'_, RuntimeState>) -> CmdResult<AppBootstrap> {
    state.core.bootstrap()
}

#[tauri::command]
pub fn settings_get(state: State<'_, RuntimeState>) -> CmdResult<AppSettings> {
    state.core.settings_get()
}

#[tauri::command]
pub async fn settings_update(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    mut patch: serde_json::Value,
) -> CmdResult<AppSettings> {
    let mut next_cache_dir_override: Option<std::path::PathBuf> = None;
    if let Some(cache_obj) = patch.get_mut("cache").and_then(|v| v.as_object_mut()) {
        if let Some(raw_dir) = cache_obj.get("cache_dir") {
            if raw_dir.is_null() {
                next_cache_dir_override = Some(crate::cache::default_cache_dir(&state.data_dir));
            } else if let Some(s) = raw_dir.as_str() {
                let trimmed = s.trim();
                if trimmed.is_empty() {
                    cache_obj.insert("cache_dir".into(), serde_json::Value::Null);
                    next_cache_dir_override = Some(crate::cache::default_cache_dir(&state.data_dir));
                } else {
                    let validated = crate::cache::validate_custom_cache_dir(trimmed)?;
                    cache_obj.insert(
                        "cache_dir".into(),
                        serde_json::Value::String(validated.to_string_lossy().into_owned()),
                    );
                    next_cache_dir_override = Some(validated);
                }
            }
        }
    }
    let reposition = patch
        .get("lyrics_window")
        .and_then(|v| v.as_object())
        .is_some_and(|obj| ["width", "height", "x", "y"].iter().any(|k| obj.contains_key(*k)));
    let touches_lyrics = patch.get("lyrics_window").is_some();
    let core = state.core.clone();
    let windows = state.windows.clone();
    let next = tauri::async_runtime::spawn_blocking(move || core.settings_update(patch))
        .await
        .map_err(|e| AppError::internal(e.to_string()))??;
    if let Some(new_dir) = next_cache_dir_override {
        if let Ok(mut guard) = state.cache_dir.write() {
            *guard = new_dir;
        }
    }
    if touches_lyrics {
        let _ = window::sync_from_settings(&app, &windows, &next.lyrics_window, reposition);
        window::emit_settings(&app, &next.lyrics_window);
    }
    let _ = app.emit("appearance:state", &next.appearance);
    Ok(next)
}

/// High-frequency slider preview: validates and applies DSP/window state in
/// memory only. `settings_update` remains the sole disk persistence path.
#[tauri::command]
pub async fn settings_preview(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    patch: serde_json::Value,
) -> CmdResult<AppSettings> {
    let touches_lyrics = patch.get("lyrics_window").is_some();
    let core = state.core.clone();
    let windows = state.windows.clone();
    let next = tauri::async_runtime::spawn_blocking(move || core.settings_preview(patch))
        .await
        .map_err(|e| AppError::internal(e.to_string()))??;
    if touches_lyrics {
        let _ = window::sync_from_settings(&app, &windows, &next.lyrics_window, false);
        window::emit_settings(&app, &next.lyrics_window);
    }
    let _ = app.emit("appearance:state", &next.appearance);
    Ok(next)
}

#[tauri::command]
pub fn scraper_status(state: State<'_, RuntimeState>) -> serde_json::Value {
    state.core.scraper_status()
}

#[tauri::command]
pub async fn scraper_config_update(
    state: State<'_, RuntimeState>,
    config: sonora_core::ScraperConfig,
) -> CmdResult<AppSettings> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.scraper_config_update(config))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn scraper_scrape_track(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    track_id: String,
    manual: Option<bool>,
) -> CmdResult<sonora_metadata_scraper::ScrapeOutcome> {
    let core = state.core.clone();
    let cache_dir = state.current_cache_dir();
    let tid = track_id.clone();
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        let out = core.scrape_track(&tid, manual.unwrap_or(true))?;
        if out.status == "ok" {
            crate::artwork::invalidate_track_thumbs(&cache_dir, &tid);
        }
        Ok::<_, AppError>(out)
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    if outcome.status == "ok" {
        let _ = app.emit("library:changed", ());
    }
    Ok(outcome)
}

#[tauri::command]
pub async fn scraper_scrape_album(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    album: String,
    manual: Option<bool>,
) -> CmdResult<Vec<sonora_metadata_scraper::ScrapeOutcome>> {
    let core = state.core.clone();
    let cache_dir = state.current_cache_dir();
    let (updated_ids, outcomes) = tauri::async_runtime::spawn_blocking(move || {
        let (ids, outs) = core.scrape_album_with_ids(&album, manual.unwrap_or(true))?;
        for tid in &ids {
            crate::artwork::invalidate_track_thumbs(&cache_dir, tid);
        }
        Ok::<_, AppError>((ids, outs))
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    if !updated_ids.is_empty() {
        let _ = app.emit("library:changed", ());
    }
    Ok(outcomes)
}

#[tauri::command]
pub async fn scraper_search_candidates(
    state: State<'_, RuntimeState>,
    track_id: String,
    custom_title: Option<String>,
    custom_artist: Option<String>,
    source: Option<String>,
) -> CmdResult<Vec<sonora_metadata_scraper::ScrapeCandidate>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        core.scrape_search_candidates(
            &track_id,
            custom_title.as_deref(),
            custom_artist.as_deref(),
            source.as_deref(),
        )
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn scraper_fetch_candidate_lyrics(
    state: State<'_, RuntimeState>,
    source: String,
    song_id: String,
) -> CmdResult<Option<String>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        core.scrape_fetch_candidate_lyrics(&source, &song_id)
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn scraper_apply_candidate(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    track_id: String,
    candidate: sonora_metadata_scraper::ScrapeCandidate,
    fields: sonora_core::ScrapeFields,
    overwrite: bool,
    write_back_file: bool,
) -> CmdResult<sonora_app::settings::ScrapeApplyResult> {
    let core = state.core.clone();
    let cache_dir = state.current_cache_dir();
    let tid = track_id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        let out = core.scrape_apply_candidate(&tid, candidate, fields, overwrite, write_back_file)?;
        if out.applied_db.iter().any(|f| f == "cover") {
            crate::artwork::invalidate_track_thumbs(&cache_dir, &tid);
        }
        let ps = core.playback_state();
        let refreshed_player = (ps.track_id.as_deref() == Some(&tid)).then_some(ps);
        Ok::<_, AppError>((out, refreshed_player))
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    let _ = app.emit("library:changed", ());
    if let Some(ps) = res.1 {
        let _ = app.emit("player:state", &ps);
    }
    Ok(res.0)
}

#[tauri::command]
pub async fn library_update_track_tags(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    track_id: String,
    input: sonora_app::settings::ManualTrackTagsInput,
) -> CmdResult<sonora_app::settings::ScrapeApplyResult> {
    let core = state.core.clone();
    let cache_dir = state.current_cache_dir();
    let tid = track_id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        let out = core.library_update_track_tags(&tid, input)?;
        if out.applied_db.iter().any(|f| f == "cover") {
            crate::artwork::invalidate_track_thumbs(&cache_dir, &tid);
        }
        let ps = core.playback_state();
        let refreshed_player = (ps.track_id.as_deref() == Some(&tid)).then_some(ps);
        Ok::<_, AppError>((out, refreshed_player))
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    let _ = app.emit("library:changed", ());
    if let Some(ps) = res.1 {
        let _ = app.emit("player:state", &ps);
    }
    Ok(res.0)
}

#[tauri::command]
pub async fn scraper_scrape_tracks_batch(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    track_ids: Vec<String>,
    write_back_file: Option<bool>,
) -> CmdResult<sonora_app::settings::BatchScrapeSummary> {
    let core = state.core.clone();
    let cache_dir = state.current_cache_dir();
    let app_ev = app.clone();
    let wb = write_back_file.unwrap_or(false);
    let summary = tauri::async_runtime::spawn_blocking(move || {
        core.scrape_tracks_batch(&track_ids, wb, |progress, updated_tid| {
            if let Some(tid) = updated_tid {
                crate::artwork::invalidate_track_thumbs(&cache_dir, tid);
            }
            let _ = app_ev.emit("scraper:progress", progress);
        })
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    let _ = app.emit("library:changed", ());
    Ok(summary)
}

#[tauri::command]
pub fn scraper_cancel_batch(state: State<'_, RuntimeState>) {
    state.core.cancel_scrape_batch();
}

#[tauri::command]
pub async fn audio_list_output_devices(state: State<'_, RuntimeState>) -> CmdResult<Vec<String>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || Ok(core.audio_list_output_devices()))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn cache_get_status(state: State<'_, RuntimeState>) -> CmdResult<crate::cache::CacheStatus> {
    let data_dir = state.data_dir.clone();
    let cache_dir = state.current_cache_dir();
    let startup_cache_dir = state.startup_cache_dir.clone();
    let cache_cfg = state.core.settings_get()?.cache;
    tauri::async_runtime::spawn_blocking(move || {
        Ok(crate::cache::get_status(
            &data_dir,
            &cache_dir,
            &startup_cache_dir,
            cache_cfg.cache_dir,
            cache_cfg.clear_on_exit,
        ))
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn cache_clear(state: State<'_, RuntimeState>) -> CmdResult<crate::cache::CacheClearResult> {
    let data_dir = state.data_dir.clone();
    let cache_dir = state.current_cache_dir();
    let startup_cache_dir = state.startup_cache_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Ok(crate::cache::clear_cache(&data_dir, &cache_dir, &startup_cache_dir))
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub fn cache_open_dir(state: State<'_, RuntimeState>) -> CmdResult<()> {
    let dir = state.current_cache_dir();
    let _ = std::fs::create_dir_all(&dir);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("explorer.exe")
            .arg(&dir)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| AppError::new("open_dir_failed", e.to_string()))?;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = dir;
        Err(AppError::new("unsupported", "当前系统暂不支持直接打开缓存目录"))
    }
}

#[tauri::command]
pub async fn system_pick_folder(initial_path: Option<String>) -> CmdResult<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || -> CmdResult<Option<String>> {
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let script = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName System.Windows.Forms
$dlg = New-Object System.Windows.Forms.FolderBrowserDialog
$dlg.Description = '选择音乐文件夹（支持本地磁盘、已映射 NAS 盘符或网络共享）'
$dlg.ShowNewFolderButton = $false
if ($env:SONORA_INIT_DIR -and (Test-Path -LiteralPath $env:SONORA_INIT_DIR)) {
  $dlg.SelectedPath = $env:SONORA_INIT_DIR
}
if ($dlg.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {
  [Console]::Out.Write($dlg.SelectedPath)
}
"#;
            let mut cmd = std::process::Command::new("powershell.exe");
            cmd.args(["-NoProfile", "-STA", "-Command", script])
                .creation_flags(CREATE_NO_WINDOW);
            if let Some(init) = initial_path.filter(|s| !s.trim().is_empty()) {
                cmd.env("SONORA_INIT_DIR", init.trim());
            }
            let output = cmd
                .output()
                .map_err(|e| AppError::new("dialog_failed", e.to_string()))?;
            let picked = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if picked.is_empty() {
                Ok(None)
            } else {
                Ok(Some(picked))
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = initial_path;
            Err(AppError::new(
                "unsupported",
                "当前系统暂不支持原生文件夹选择器，请手动输入路径",
            ))
        }
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub fn system_open_url(url: String) -> CmdResult<()> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_control()) {
        return Err(AppError::invalid("无效的链接"));
    }
    let is_sound_settings = trimmed == "ms-settings:sound";
    if !(is_sound_settings || trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err(AppError::invalid("仅允许打开 http://、https:// 或系统声音设置链接"));
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if is_sound_settings {
            std::process::Command::new("explorer.exe")
                .arg(trimmed)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| AppError::new("open_url_failed", e.to_string()))?;
        } else {
            std::process::Command::new("rundll32.exe")
                .args(["url.dll,FileProtocolHandler", trimmed])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| AppError::new("open_url_failed", e.to_string()))?;
        }
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err(AppError::new("unsupported", "当前系统暂不支持自动打开浏览器"))
    }
}

#[tauri::command]
pub async fn window_hide_to_tray(app: AppHandle) -> CmdResult<()> {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
        update_main_suspended(&app, true);
    }
    Ok(())
}

#[tauri::command]
pub async fn window_minimize(app: AppHandle, state: State<'_, RuntimeState>) -> CmdResult<()> {
    if let Some(w) = app.get_webview_window("main") {
        let core = state.core.clone();
        let hide_on_min = tauri::async_runtime::spawn_blocking(move || {
            core.settings_get()
                .map(|s| s.appearance.minimize_to_tray)
                .unwrap_or(false)
        })
        .await
        .unwrap_or(false);
        if hide_on_min {
            let _ = w.hide();
        } else {
            let _ = w.minimize();
        }
        update_main_suspended(&app, true);
    }
    Ok(())
}

#[tauri::command]
pub async fn window_toggle_maximize(app: AppHandle) -> CmdResult<bool> {
    if let Some(w) = app.get_webview_window("main") {
        if w.is_maximized().unwrap_or(false) {
            let _ = w.unmaximize();
            return Ok(false);
        }
        let _ = w.maximize();
        return Ok(true);
    }
    Ok(false)
}

#[tauri::command]
pub async fn window_close(app: AppHandle, state: State<'_, RuntimeState>) -> CmdResult<()> {
    if let Some(w) = app.get_webview_window("main") {
        let core = state.core.clone();
        let to_tray = tauri::async_runtime::spawn_blocking(move || {
            core.settings_get()
                .map(|s| s.appearance.close_behavior == "tray")
                .unwrap_or(false)
        })
        .await
        .unwrap_or(false);
        if to_tray {
            let _ = w.hide();
            update_main_suspended(&app, true);
        } else {
            tray::clean_exit(&app);
        }
    } else {
        tray::clean_exit(&app);
    }
    Ok(())
}

#[tauri::command]
pub async fn window_start_dragging(app: AppHandle) -> CmdResult<()> {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.start_dragging();
    }
    Ok(())
}
