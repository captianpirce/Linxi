// Included by lib.rs; shares RuntimeState and CmdResult.

#[tauri::command]
async fn player_get_state(state: State<'_, RuntimeState>) -> CmdResult<sonora_core::PlaybackState> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || Ok(core.playback_state()))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
async fn player_play(state: State<'_, RuntimeState>, track_id: Option<String>, source_id: Option<String>) -> CmdResult<sonora_core::PlaybackState> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.player_play(track_id, source_id))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
async fn player_toggle(state: State<'_, RuntimeState>) -> CmdResult<sonora_core::PlaybackState> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.player_toggle())
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
async fn player_pause(state: State<'_, RuntimeState>) -> CmdResult<sonora_core::PlaybackState> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.player_pause())
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
async fn player_resume(state: State<'_, RuntimeState>) -> CmdResult<sonora_core::PlaybackState> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.player_resume())
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
async fn player_stop(state: State<'_, RuntimeState>) -> CmdResult<sonora_core::PlaybackState> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.player_stop())
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
async fn player_seek_ms(state: State<'_, RuntimeState>, position_ms: i64) -> CmdResult<sonora_core::PlaybackState> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.player_seek_ms(position_ms))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
async fn player_next(state: State<'_, RuntimeState>) -> CmdResult<sonora_core::PlaybackState> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.player_next())
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
async fn player_previous(state: State<'_, RuntimeState>) -> CmdResult<sonora_core::PlaybackState> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.player_previous())
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
fn player_set_volume(state: State<'_, RuntimeState>, volume: f32) -> CmdResult<sonora_core::PlaybackState> { state.core.player_set_volume(volume) }
#[tauri::command]
fn player_set_muted(state: State<'_, RuntimeState>, muted: bool) -> CmdResult<sonora_core::PlaybackState> { state.core.player_set_muted(muted) }
#[tauri::command]
async fn player_set_shuffle(state: State<'_, RuntimeState>, shuffle: bool) -> CmdResult<sonora_core::PlaybackState> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.player_set_shuffle(shuffle))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
async fn player_set_repeat(state: State<'_, RuntimeState>, mode: sonora_core::RepeatMode) -> CmdResult<sonora_core::PlaybackState> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.player_set_repeat(mode))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
async fn queue_get(state: State<'_, RuntimeState>) -> CmdResult<Vec<sonora_core::QueueItem>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.queue_get())
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
async fn queue_remove(state: State<'_, RuntimeState>, index: usize) -> CmdResult<Vec<sonora_core::QueueItem>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.queue_remove(index))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
async fn queue_move(state: State<'_, RuntimeState>, from_index: usize, to_index: usize) -> CmdResult<Vec<sonora_core::QueueItem>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.queue_move(from_index, to_index))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
async fn queue_jump(state: State<'_, RuntimeState>, index: usize) -> CmdResult<sonora_core::PlaybackState> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.queue_jump(index))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
async fn queue_add_next(state: State<'_, RuntimeState>, track_ids: Vec<String>) -> CmdResult<Vec<sonora_core::QueueItem>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.queue_add_next(track_ids))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
async fn queue_add_end(state: State<'_, RuntimeState>, track_ids: Vec<String>) -> CmdResult<Vec<sonora_core::QueueItem>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.queue_add_end(track_ids))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
async fn queue_clear(state: State<'_, RuntimeState>) -> CmdResult<Vec<sonora_core::QueueItem>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.queue_clear())
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
async fn player_get_sources(state: State<'_, RuntimeState>, track_id: String) -> CmdResult<Vec<sonora_core::SourceSelection>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.player_get_sources(&track_id))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
async fn player_switch_source(state: State<'_, RuntimeState>, track_id: String, source_id: String) -> CmdResult<sonora_core::PlaybackState> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.player_switch_source(&track_id, &source_id))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
async fn player_set_preferred_source(state: State<'_, RuntimeState>, track_id: String, source_id: Option<String>) -> CmdResult<()> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.player_set_preferred_source(&track_id, source_id.as_deref()))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}
#[tauri::command]
fn player_get_signal_chain(state: State<'_, RuntimeState>, _track_id: Option<String>) -> CmdResult<sonora_core::SignalChain> { state.core.player_get_signal_chain() }
