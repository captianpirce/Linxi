use crate::{window, CmdResult, RuntimeState};
use sonora_app::AppError;
use sonora_core::{AppSettings, LyricsWindowSettings};
use tauri::{AppHandle, State};

async fn update_lyrics<F>(
    app: &AppHandle,
    state: &RuntimeState,
    mutate: F,
) -> CmdResult<LyricsWindowSettings>
where
    F: FnOnce(&mut LyricsWindowSettings) + Send + 'static,
{
    let core = state.core.clone();
    let windows = state.windows.clone();
    let next = tauri::async_runtime::spawn_blocking(move || -> CmdResult<AppSettings> {
        let mut current = core.settings_get()?.lyrics_window.clone();
        mutate(&mut current);
        core.settings_update(serde_json::json!({"lyrics_window": current}))
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    let _ = window::sync_from_settings(app, &windows, &next.lyrics_window, false);
    window::emit_settings(app, &next.lyrics_window);
    Ok(next.lyrics_window)
}

#[tauri::command]
pub async fn lyrics_window_set_enabled(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    enabled: bool,
) -> CmdResult<LyricsWindowSettings> {
    let core = state.core.clone();
    let windows = state.windows.clone();
    let next = tauri::async_runtime::spawn_blocking(move || {
        core.settings_update(serde_json::json!({"lyrics_window":{"enabled": enabled}}))
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    let _ = window::set_enabled(&app, &windows, &next.lyrics_window, enabled);
    window::emit_settings(&app, &next.lyrics_window);
    Ok(next.lyrics_window)
}

#[tauri::command]
pub async fn lyrics_window_get_state(
    state: State<'_, RuntimeState>,
) -> CmdResult<LyricsWindowSettings> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || Ok(core.settings_get()?.lyrics_window))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn lyrics_window_set_style(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    style: String,
) -> CmdResult<LyricsWindowSettings> {
    if !["glass", "aurora", "pure", "neon", "vinyl", "island", "gradient"]
        .contains(&style.as_str())
    {
        return Err(AppError::invalid("未知的桌面歌词风格"));
    }
    update_lyrics(&app, &state, move |l| l.style = style).await
}

#[tauri::command]
pub async fn lyrics_window_set_lines(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    lines: String,
) -> CmdResult<LyricsWindowSettings> {
    if !["single", "double"].contains(&lines.as_str()) {
        return Err(AppError::invalid("歌词行数只能是 single 或 double"));
    }
    update_lyrics(&app, &state, move |l| l.lines = lines).await
}

#[tauri::command]
pub async fn lyrics_window_adjust_font(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    delta: f64,
) -> CmdResult<LyricsWindowSettings> {
    update_lyrics(&app, &state, move |l| {
        l.font_px = (l.font_px as f64 + delta).clamp(14.0, 48.0) as f32
    })
    .await
}

#[tauri::command]
pub async fn lyrics_window_set_locked(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    locked: bool,
) -> CmdResult<LyricsWindowSettings> {
    let core = state.core.clone();
    let windows = state.windows.clone();
    let next = tauri::async_runtime::spawn_blocking(move || {
        core.settings_update(serde_json::json!({"lyrics_window":{"locked": locked}}))
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    let _ = window::set_locked(&app, &windows, &next.lyrics_window, locked);
    window::emit_settings(&app, &next.lyrics_window);
    Ok(next.lyrics_window)
}

#[tauri::command]
pub async fn lyrics_window_begin_resize(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    direction: String,
) -> CmdResult<LyricsWindowSettings> {
    let core = state.core.clone();
    let settings =
        tauri::async_runtime::spawn_blocking(move || Ok::<_, AppError>(core.settings_get()?.lyrics_window))
            .await
            .map_err(|e| AppError::internal(e.to_string()))??;
    window::begin_resize(&app, &direction).map_err(|e| AppError::new("window_resize", e))?;
    Ok(settings)
}

#[tauri::command]
pub async fn lyrics_window_unlock(
    app: AppHandle,
    state: State<'_, RuntimeState>,
) -> CmdResult<LyricsWindowSettings> {
    let core = state.core.clone();
    let windows = state.windows.clone();
    let next = tauri::async_runtime::spawn_blocking(move || {
        core.settings_update(serde_json::json!({"lyrics_window":{"locked": false}}))
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))??;
    let _ = window::set_locked(&app, &windows, &next.lyrics_window, false);
    window::emit_settings(&app, &next.lyrics_window);
    Ok(next.lyrics_window)
}

#[tauri::command]
pub async fn immersive_set_active(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    active: bool,
) -> CmdResult<()> {
    let core = state.core.clone();
    let windows = state.windows.clone();
    let settings =
        tauri::async_runtime::spawn_blocking(move || Ok::<_, AppError>(core.settings_get()?.lyrics_window))
            .await
            .map_err(|e| AppError::internal(e.to_string()))??;
    window::set_immersive(&app, &windows, &settings, active)
        .map_err(|e| AppError::new("window_immersive", e))
}
