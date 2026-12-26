use crate::{artwork, CmdResult, RuntimeState};
use sonora_app::catalog::{
    AlbumDetail, ArtistDetail, GenreDetail, LibraryListResult, PlaylistDetail, TracksResult,
};
use sonora_app::AppError;
use sonora_core::{
    BrowseQuery, FolderEntry, LyricsDocument, Playlist, Track, TrackDetail, TrackQuery,
};
use tauri::State;

#[tauri::command]
pub async fn library_query_tracks(
    state: State<'_, RuntimeState>,
    query: TrackQuery,
) -> CmdResult<LibraryListResult> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.library_query_tracks(query))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn library_get_track(
    state: State<'_, RuntimeState>,
    track_id: String,
) -> CmdResult<TrackDetail> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.library_get_track(&track_id))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn library_list_artists(
    state: State<'_, RuntimeState>,
    query: Option<BrowseQuery>,
) -> CmdResult<Vec<sonora_core::ArtistSummary>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        core.library_list_artists(query.unwrap_or_default())
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn library_get_artist(
    state: State<'_, RuntimeState>,
    name: String,
) -> CmdResult<ArtistDetail> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.library_get_artist(&name))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn library_list_albums(
    state: State<'_, RuntimeState>,
    query: Option<BrowseQuery>,
) -> CmdResult<Vec<sonora_core::AlbumSummary>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.library_list_albums(query.unwrap_or_default()))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn library_get_album(
    state: State<'_, RuntimeState>,
    key: String,
) -> CmdResult<AlbumDetail> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.library_get_album(&key))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn library_list_genres(
    state: State<'_, RuntimeState>,
    query: Option<BrowseQuery>,
) -> CmdResult<Vec<sonora_core::GenreSummary>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.library_list_genres(query.unwrap_or_default()))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn library_get_genre(
    state: State<'_, RuntimeState>,
    genre: String,
) -> CmdResult<GenreDetail> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.library_get_genre(&genre))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn library_list_folders(
    state: State<'_, RuntimeState>,
    query: Option<BrowseQuery>,
) -> CmdResult<Vec<FolderEntry>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        core.library_list_folders(query.unwrap_or_default())
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn library_list_folder_tracks(
    state: State<'_, RuntimeState>,
    path: String,
) -> CmdResult<TracksResult> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.library_list_folder_tracks(&path))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn library_list_recent(
    state: State<'_, RuntimeState>,
    query: Option<BrowseQuery>,
) -> CmdResult<Vec<Track>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.library_list_recent(query.unwrap_or_default()))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn library_list_favorites(
    state: State<'_, RuntimeState>,
    query: Option<BrowseQuery>,
) -> CmdResult<Vec<Track>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        core.library_list_favorites(query.unwrap_or_default())
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn library_set_favorite(
    state: State<'_, RuntimeState>,
    track_id: String,
    favorite: bool,
) -> CmdResult<()> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.library_set_favorite(&track_id, favorite))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn library_get_lyrics(
    state: State<'_, RuntimeState>,
    track_id: String,
) -> CmdResult<Option<LyricsDocument>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.library_get_lyrics(&track_id))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn library_get_artwork(
    state: State<'_, RuntimeState>,
    track_id: String,
    max_dim: Option<u32>,
) -> CmdResult<Option<String>> {
    let core = state.core.clone();
    let data_dir = state.data_dir.clone();
    let dim = max_dim.unwrap_or(128).clamp(64, 640);
    tauri::async_runtime::spawn_blocking(move || {
        artwork::load_thumb_data_url(&core, &data_dir, &track_id, dim)
    })
    .await
    .map_err(|e| AppError::new("ARTWORK_TASK", e.to_string()))?
}

// ───────────────────────── playlists ─────────────────────────

#[tauri::command]
pub async fn playlists_list(state: State<'_, RuntimeState>) -> CmdResult<Vec<Playlist>> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.playlists_list())
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn playlists_get(
    state: State<'_, RuntimeState>,
    playlist_id: String,
) -> CmdResult<PlaylistDetail> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.playlists_get(&playlist_id))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn playlists_create(
    state: State<'_, RuntimeState>,
    name: String,
    description: Option<String>,
) -> CmdResult<Playlist> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        core.playlists_create(&name, description.as_deref())
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn playlists_rename(
    state: State<'_, RuntimeState>,
    playlist_id: String,
    name: String,
) -> CmdResult<Playlist> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.playlists_rename(&playlist_id, &name))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn playlists_delete(
    state: State<'_, RuntimeState>,
    playlist_id: String,
) -> CmdResult<()> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.playlists_delete(&playlist_id))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn playlists_add_tracks(
    state: State<'_, RuntimeState>,
    playlist_id: String,
    track_ids: Vec<String>,
) -> CmdResult<()> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.playlists_add_tracks(&playlist_id, &track_ids))
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn playlists_remove_tracks(
    state: State<'_, RuntimeState>,
    playlist_id: String,
    track_ids: Vec<String>,
) -> CmdResult<()> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        core.playlists_remove_tracks(&playlist_id, &track_ids)
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
}

#[tauri::command]
pub async fn playlists_move_track(
    state: State<'_, RuntimeState>,
    playlist_id: String,
    from_index: usize,
    to_index: usize,
) -> CmdResult<()> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        core.playlists_move_track(&playlist_id, from_index, to_index)
    })
    .await
    .map_err(|e| AppError::internal(e.to_string()))?
}
