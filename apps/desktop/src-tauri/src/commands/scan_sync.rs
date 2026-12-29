use crate::{CmdResult, RuntimeState};
use sonora_app::sync_service::{ConnectionTestResult, RemotePreview, SyncProgress, SyncStateView};
use sonora_app::{AppCore, AppError};
use sonora_core::{ScanRequest, ScanRun};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

fn emit_scan(app: &AppHandle, run: &ScanRun) {
    let _ = app.emit("scan:progress", run);
}

fn spawn_scan(
    app: AppHandle,
    core: Arc<AppCore>,
    cache_dir: std::path::PathBuf,
    run: ScanRun,
    request: ScanRequest,
) {
    let _ = app.emit("scan:progress", &run);
    std::thread::spawn(move || {
        let cancel: Arc<AtomicBool> = core
            .scan_cancel_token(&run.id)
            .unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
        let app_progress = app.clone();
        let base = run.clone();
        let mut progress_fn = |p: sonora_library::ScanProgress| {
            let mut r = base.clone();
            r.listed = p.listed;
            r.changed = p.changed;
            r.skipped = p.skipped;
            emit_scan(&app_progress, &r);
        };
        let result = core.execute_scan(&run.id, &request, &cancel, Some(&mut progress_fn));
        crate::artwork::invalidate_after_scan(&cache_dir, request.reread_tags);
        match core.scan_get(&run.id) {
            Ok(final_run) => emit_scan(&app, &final_run),
            Err(_) => {
                let mut failed = run.clone();
                failed.state = "failed".into();
                failed.error_code = Some("scan_failed".into());
                failed.error_message = result.err().map(|e| e.message);
                failed.finished_at = Some(sonora_core::now_ms());
                emit_scan(&app, &failed);
            }
        }
        let _ = app.emit("library:changed", ());
    });
}

#[tauri::command]
pub fn scan_start(
    app: AppHandle,
    state: State<'_, RuntimeState>,
    request: ScanRequest,
) -> CmdResult<ScanRun> {
    let run = state.core.begin_scan(request.clone())?;
    spawn_scan(app, state.core.clone(), state.current_cache_dir(), run.clone(), request);
    Ok(run)
}

#[tauri::command]
pub fn scan_start_enabled(
    app: AppHandle,
    state: State<'_, RuntimeState>,
) -> CmdResult<Vec<ScanRun>> {
    let providers = state.core.providers_list()?;
    let mut runs = Vec::new();
    for p in providers.into_iter().filter(|p| {
        p.enabled && sonora_storage::descriptor(p.subtype).capabilities.iter().any(|c| c == "list")
    }) {
        let req = ScanRequest {
            provider_id: p.id,
            mode: sonora_core::ScanMode::Incremental,
            folder: None,
            reread_tags: false,
        };
        match state.core.begin_scan(req.clone()) {
            Ok(run) => {
                runs.push(run.clone());
                spawn_scan(app.clone(), state.core.clone(), state.current_cache_dir(), run, req);
            }
            Err(_) => continue,
        }
    }
    Ok(runs)
}

#[tauri::command]
pub fn scan_cancel(state: State<'_, RuntimeState>, scan_id: String) -> CmdResult<ScanRun> {
    state.core.scan_cancel(&scan_id)
}

#[tauri::command]
pub fn scan_get(state: State<'_, RuntimeState>, scan_id: String) -> CmdResult<ScanRun> {
    state.core.scan_get(&scan_id)
}

#[tauri::command]
pub fn scan_list(
    state: State<'_, RuntimeState>,
    provider_id: Option<String>,
) -> CmdResult<Vec<ScanRun>> {
    state.core.scan_list(provider_id.as_deref())
}

// ───────────────────────── sync ─────────────────────────

#[tauri::command]
pub fn sync_get_state(state: State<'_, RuntimeState>) -> SyncStateView {
    state.core.sync_get_state()
}

#[tauri::command]
pub fn sync_update_config(
    state: State<'_, RuntimeState>,
    config: sonora_core::SyncSettings,
) -> CmdResult<SyncStateView> {
    state.core.sync_update_config(config)
}

#[tauri::command]
pub async fn sync_test_connection(
    state: State<'_, RuntimeState>,
    config: sonora_core::SyncSettings,
    password: Option<String>,
) -> CmdResult<ConnectionTestResult> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.sync_test_connection(&config, password))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub fn sync_set_passphrase(state: State<'_, RuntimeState>, passphrase: String) -> CmdResult<()> {
    state.core.sync_set_passphrase(&passphrase)
}

#[tauri::command]
pub fn sync_set_webdav_password(state: State<'_, RuntimeState>, password: String) -> CmdResult<()> {
    state.core.sync_set_webdav_password(&password)
}

#[tauri::command]
pub async fn sync_run(app: AppHandle, state: State<'_, RuntimeState>) -> CmdResult<SyncProgress> {
    let core = state.core.clone();
    let _ = app.emit(
        "sync:progress",
        serde_json::json!({"state":"syncing","phase":"merge","message":"正在同步","percent":10.0,"done":false,"error":null}),
    );
    let result = tauri::async_runtime::spawn_blocking(move || core.sync_run())
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
    match &result {
        Ok(p) => {
            if p.error.is_none() && p.state == "done" {
                let _ = app.emit("library:changed", ());
                if let Ok(settings) = state.core.settings_get() {
                    let _ = app.emit("appearance:state", &settings.appearance);
                    let _ = crate::window::sync_from_settings(&app, &state.windows, &settings.lyrics_window, false);
                    crate::window::emit_settings(&app, &settings.lyrics_window);
                }
            }
            let _ = app.emit("sync:progress", p);
        }
        Err(e) => {
            let _ = app.emit(
                "sync:progress",
                serde_json::json!({"state":"error","phase":"failed","message":e.message,"percent":0.0,"done":true,"error":e.message}),
            );
        }
    }
    result
}

#[tauri::command]
pub fn sync_cancel(state: State<'_, RuntimeState>) {
    state.core.sync_cancel();
}

#[tauri::command]
pub async fn sync_preview_remote(state: State<'_, RuntimeState>) -> CmdResult<RemotePreview> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.sync_preview_remote())
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn sync_apply_remote(
    app: AppHandle,
    state: State<'_, RuntimeState>,
) -> CmdResult<ConnectionTestResult> {
    let r = sync_run(app, state).await?;
    Ok(ConnectionTestResult {
        ok: r.error.is_none(),
        message: r.message,
    })
}
