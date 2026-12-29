mod artwork;
mod cache;
mod commands;
mod media_keys;
mod state_pump;
mod tray;
mod win_mem;
mod window;

use sonora_app::{AppCore, AppError};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tauri::{AppHandle, Manager, State};
use window::WindowRuntime;

pub(crate) type CmdResult<T> = Result<T, AppError>;

pub(crate) struct RuntimeState {
    pub(crate) core: Arc<AppCore>,
    pub(crate) data_dir: std::path::PathBuf,
    pub(crate) startup_cache_dir: std::path::PathBuf,
    pub(crate) cache_dir: RwLock<std::path::PathBuf>,
    pub(crate) cache_cleared_on_exit: AtomicBool,
    pub(crate) windows: Arc<WindowRuntime>,
    pub(crate) qr_sessions: Arc<Mutex<HashMap<String, commands::providers::QrSession>>>,
    pub(crate) main_suspended: AtomicBool,
}

impl RuntimeState {
    pub(crate) fn current_cache_dir(&self) -> std::path::PathBuf {
        self.cache_dir
            .read()
            .map(|p| p.clone())
            .unwrap_or_else(|e| e.into_inner().clone())
    }
}

pub(crate) fn update_main_suspended(app: &AppHandle, suspended: bool) {
    let state = app.state::<RuntimeState>();
    let prev = state.main_suspended.swap(suspended, Ordering::AcqRel);
    if prev != suspended {
        win_mem::set_main_webview_suspended(app, suspended);
    }
}

fn copy_dir_recursive_skip_cache(src: &std::path::Path, dst: &std::path::Path) {
    if std::fs::create_dir_all(dst).is_err() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(src) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_lossy = name.to_string_lossy();
        if name_lossy.eq_ignore_ascii_case("webview") || name_lossy.ends_with(".log") {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&name);
        if from.is_dir() {
            copy_dir_recursive_skip_cache(&from, &to);
        } else if from.is_file() && !to.exists() {
            let _ = std::fs::copy(&from, &to);
        }
    }
}

// Playback commands are implemented in playback_commands.rs to keep this shell readable.
include!("playback_commands.rs");

pub fn run() {
    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("linxi-art", |ctx, request, responder| {
            let app = ctx.app_handle().clone();
            let path = request.uri().path().to_string();
            let query = request.uri().query().map(str::to_string);
            tauri::async_runtime::spawn_blocking(move || {
                let state = app.state::<RuntimeState>();
                let resp = artwork::handle_artwork_protocol(
                    state.core.clone(),
                    state.current_cache_dir(),
                    &path,
                    query.as_deref(),
                );
                responder.respond(resp);
            });
        })
        .on_window_event(|win, event| {
            if win.label() != "main" {
                return;
            }
            match event {
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    let to_tray = win
                        .state::<RuntimeState>()
                        .core
                        .settings_get()
                        .map(|s| s.appearance.close_behavior == "tray")
                        .unwrap_or(false);
                    if to_tray {
                        api.prevent_close();
                        let _ = win.hide();
                        update_main_suspended(win.app_handle(), true);
                    } else {
                        tray::clean_exit(win.app_handle());
                    }
                }
                tauri::WindowEvent::Focused(true) => {
                    if !win.is_minimized().unwrap_or(false) && win.is_visible().unwrap_or(false) {
                        update_main_suspended(win.app_handle(), false);
                    }
                }
                tauri::WindowEvent::Resized(_) => {
                    if win.is_minimized().unwrap_or(false) {
                        let hide_on_min = win
                            .state::<RuntimeState>()
                            .core
                            .settings_get()
                            .map(|s| s.appearance.minimize_to_tray)
                            .unwrap_or(false);
                        if hide_on_min {
                            let _ = win.hide();
                        }
                        update_main_suspended(win.app_handle(), true);
                    } else if win.is_visible().unwrap_or(false) {
                        update_main_suspended(win.app_handle(), false);
                    }
                }
                _ => {}
            }
        })
        .setup(|app| {
            let custom_data_dir = std::env::var_os("SONORA_DATA_DIR")
                .filter(|p| !p.is_empty())
                .map(std::path::PathBuf::from);
            // Portable-first storage: next to the executable in `data/`.
            // SONORA_DATA_DIR still overrides for automated tests/advanced use,
            // and the old %APPDATA% location is only a fallback/migration source.
            let exe_data_dir = std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|parent| parent.join("data")));
            let data_dir = match custom_data_dir.clone().or(exe_data_dir) {
                Some(path) => path,
                None => app.path().app_data_dir().map_err(|e| {
                    std::io::Error::other(format!("resolve app data directory: {e}"))
                })?,
            };
            if !data_dir.join("library.sqlite").exists() && !data_dir.join("sonora.db").exists() {
                if let Ok(old_app_data) = app.path().app_data_dir() {
                    if old_app_data != data_dir
                        && (old_app_data.join("library.sqlite").exists()
                            || old_app_data.join("sonora.db").exists())
                    {
                        copy_dir_recursive_skip_cache(&old_app_data, &data_dir);
                    } else if let Some(legacy) =
                        old_app_data.parent().map(|p| p.join("app.sonora.player"))
                    {
                        if legacy.join("library.sqlite").exists()
                            || legacy.join("sonora.db").exists()
                        {
                            copy_dir_recursive_skip_cache(&legacy, &data_dir);
                        }
                    }
                }
            }
            let log_startup = |msg: &str| {
                let log_path = data_dir.join("startup.log");
                let _ = std::fs::create_dir_all(&data_dir);
                let _ = std::fs::write(&log_path, format!("{msg}\n"));
                eprintln!("{msg}");
            };
            let core = AppCore::open(&data_dir).map_err(|e| {
                let msg = format!("open Sonora data directory {}: {e}", data_dir.display());
                log_startup(&msg);
                std::io::Error::other(msg)
            })?;
            let settings = core.settings_get()?;
            let effective_cache = cache::effective_cache_dir(&data_dir, settings.cache.cache_dir.as_deref());
            let cache_dir = if std::fs::create_dir_all(&effective_cache).is_ok() {
                effective_cache
            } else {
                let fallback = cache::default_cache_dir(&data_dir);
                let _ = std::fs::create_dir_all(&fallback);
                fallback
            };
            // Keep WebView2 cache inside the configured cache directory.
            let active_wv = cache::active_webview_dir(&cache_dir);
            let _ = std::fs::create_dir_all(&active_wv);
            let webview_dir = Some(active_wv);
            let windows = Arc::new(WindowRuntime::new(
                &settings.lyrics_window,
                webview_dir.clone(),
            ));
            app.manage(RuntimeState {
                core: core.clone(),
                data_dir: data_dir.clone(),
                startup_cache_dir: cache_dir.clone(),
                cache_dir: RwLock::new(cache_dir),
                cache_cleared_on_exit: AtomicBool::new(false),
                windows: windows.clone(),
                qr_sessions: Arc::new(Mutex::new(HashMap::new())),
                main_suspended: AtomicBool::new(false),
            });

            if let Err(err) = build_main_window(app.handle(), webview_dir.as_deref()) {
                let msg = format!("create main window failed: {err}");
                log_startup(&msg);
                return Err(std::io::Error::other(msg).into());
            }
            if settings.lyrics_window.enabled {
                let handle = app.handle().clone();
                let win_rt = windows.clone();
                let lw_settings = settings.lyrics_window.clone();
                let lw_data_dir = data_dir.clone();
                let _ = std::thread::Builder::new()
                    .name("sonora-lyrics-boot".into())
                    .spawn(move || {
                        std::thread::sleep(Duration::from_millis(350));
                        if let Err(err) =
                            window::sync_from_settings(&handle, &win_rt, &lw_settings, true)
                        {
                            let log_path = lw_data_dir.join("startup.log");
                            let _ = std::fs::write(
                                &log_path,
                                format!("sonora overlay windows unavailable at startup: {err}\n"),
                            );
                        }
                    });
            }

            tray::build_tray(app);
            media_keys::spawn(app.handle().clone(), core.clone());
            state_pump::spawn(app.handle().clone(), core.clone())?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::settings::app_bootstrap,
            commands::settings::settings_get,
            commands::settings::settings_update,
            commands::settings::settings_preview,
            commands::settings::scraper_status,
            commands::settings::scraper_config_update,
            commands::settings::scraper_scrape_track,
            commands::settings::scraper_scrape_album,
            commands::settings::scraper_search_candidates,
            commands::settings::scraper_fetch_candidate_lyrics,
            commands::settings::scraper_apply_candidate,
            commands::settings::library_update_track_tags,
            commands::settings::scraper_scrape_tracks_batch,
            commands::settings::scraper_cancel_batch,
            commands::providers::providers_list,
            commands::providers::providers_describe,
            commands::providers::providers_create,
            commands::providers::providers_update,
            commands::providers::providers_remove,
            commands::providers::providers_set_enabled,
            commands::providers::providers_check,
            commands::providers::providers_check_all,
            commands::providers::providers_save_secret,
            commands::providers::providers_auth_begin,
            commands::providers::providers_auth_poll,
            commands::providers::providers_auth_complete,
            commands::providers::providers_logout,
            commands::providers::providers_list_dirs,
            commands::settings::system_pick_folder,
            commands::settings::system_open_url,
            commands::scan_sync::scan_start,
            commands::scan_sync::scan_start_enabled,
            commands::scan_sync::scan_cancel,
            commands::scan_sync::scan_get,
            commands::scan_sync::scan_list,
            commands::library::library_query_tracks,
            commands::library::library_get_track,
            commands::library::library_list_artists,
            commands::library::library_get_artist,
            commands::library::library_list_albums,
            commands::library::library_get_album,
            commands::library::library_list_genres,
            commands::library::library_get_genre,
            commands::library::library_list_folders,
            commands::library::library_list_folder_tracks,
            commands::library::library_list_recent,
            commands::library::library_list_favorites,
            commands::library::library_set_favorite,
            commands::library::library_get_lyrics,
            commands::library::library_get_artwork,
            commands::library::playlists_list,
            commands::library::playlists_get,
            commands::library::playlists_create,
            commands::library::playlists_rename,
            commands::library::playlists_delete,
            commands::library::playlists_add_tracks,
            commands::library::playlists_remove_tracks,
            commands::library::playlists_move_track,
            player_get_state,
            player_play,
            player_toggle,
            player_pause,
            player_resume,
            player_stop,
            player_seek_ms,
            player_next,
            player_previous,
            player_set_volume,
            player_set_muted,
            player_set_shuffle,
            player_set_repeat,
            queue_get,
            queue_remove,
            queue_move,
            queue_jump,
            queue_add_next,
            queue_add_end,
            queue_clear,
            player_get_sources,
            player_switch_source,
            player_set_preferred_source,
            player_get_signal_chain,
            commands::lyrics::lyrics_window_set_enabled,
            commands::lyrics::lyrics_window_get_state,
            commands::lyrics::lyrics_window_set_style,
            commands::lyrics::lyrics_window_set_lines,
            commands::lyrics::lyrics_window_adjust_font,
            commands::lyrics::lyrics_window_set_locked,
            commands::lyrics::lyrics_window_begin_resize,
            commands::lyrics::lyrics_window_unlock,
            commands::lyrics::immersive_set_active,
            commands::scan_sync::sync_get_state,
            commands::scan_sync::sync_update_config,
            commands::scan_sync::sync_test_connection,
            commands::scan_sync::sync_set_passphrase,
            commands::scan_sync::sync_set_webdav_password,
            commands::scan_sync::sync_run,
            commands::scan_sync::sync_cancel,
            commands::scan_sync::sync_preview_remote,
            commands::scan_sync::sync_apply_remote,
            commands::settings::dsp_preset,
            commands::settings::dsp_parse_profile,
            commands::settings::fonts_list,
            commands::settings::fonts_import,
            commands::settings::fonts_read_base64,
            commands::settings::audio_list_output_devices,
            commands::settings::cache_get_status,
            commands::settings::cache_clear,
            commands::settings::cache_open_dir,
            commands::settings::window_hide_to_tray,
            commands::settings::window_minimize,
            commands::settings::window_toggle_maximize,
            commands::settings::window_close,
            commands::settings::window_start_dragging,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Sonora")
        .run(|app_handle, event| {
            if matches!(event, tauri::RunEvent::Exit) {
                tray::run_exit_cache_cleanup(app_handle);
            }
        });
}

fn build_main_window(
    app: &AppHandle,
    data_dir: Option<&std::path::Path>,
) -> Result<(), Box<dyn std::error::Error>> {
    use tauri::{WebviewUrl, WebviewWindowBuilder};
    let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("聆汐 · Linxi")
        .inner_size(1440.0, 900.0)
        .min_inner_size(960.0, 640.0)
        .center()
        .decorations(false)
        .shadow(true)
        .resizable(true)
        .additional_browser_args("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Translate --disable-background-networking --disable-component-update --disable-domain-reliability");
    if let Some(dir) = data_dir {
        builder = builder.data_directory(dir.to_path_buf());
    }
    let main = builder.build()?;
    let _ = main.label();
    Ok(())
}
