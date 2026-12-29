use crate::{update_main_suspended, window, RuntimeState};
use tauri::menu::MenuBuilder;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{App, AppHandle, Manager};

pub(crate) fn run_exit_cache_cleanup(app: &AppHandle) {
    let state = app.state::<RuntimeState>();
    if state.cache_cleared_on_exit.swap(true, std::sync::atomic::Ordering::AcqRel) {
        return;
    }
    let clear_on_exit = state
        .core
        .settings_get()
        .map(|s| s.cache.clear_on_exit)
        .unwrap_or(false);
    if clear_on_exit {
        let cur = state.current_cache_dir();
        let _ = crate::cache::clear_cache(&state.data_dir, &cur, &state.startup_cache_dir);
    }
}

pub(crate) fn clean_exit(app: &AppHandle) {
    let _ = app.state::<RuntimeState>().core.player_stop();
    window::close_all_overlays(app);
    let _ = app.remove_tray_by_id("linxi-tray");
    run_exit_cache_cleanup(app);
    app.exit(0);
}

pub(crate) fn build_tray(app: &App) {
    let Ok(menu) = MenuBuilder::new(app)
        .text("show", "显示聆汐 · Linxi")
        .separator()
        .text("toggle", "播放 / 暂停")
        .text("prev", "上一首")
        .text("next", "下一首")
        .separator()
        .text("lyrics", "桌面歌词 开 / 关")
        .separator()
        .text("quit", "退出聆汐")
        .build()
    else {
        return;
    };

    let mut tray = TrayIconBuilder::with_id("linxi-tray")
        .tooltip("聆汐 · Linxi")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app_handle, event| {
            let id = event.id.as_ref().to_string();
            match id.as_str() {
                "show" => {
                    if let Some(w) = app_handle.get_webview_window("main") {
                        let _ = w.show();
                        let _ = w.unminimize();
                        let _ = w.set_focus();
                        update_main_suspended(app_handle, false);
                    }
                }
                "toggle" | "prev" | "next" => {
                    let handle = app_handle.clone();
                    let core = app_handle.state::<RuntimeState>().core.clone();
                    tauri::async_runtime::spawn(async move {
                        let core_bg = core.clone();
                        let action = id.clone();
                        let res = tauri::async_runtime::spawn_blocking(move || match action.as_str() {
                            "toggle" => core_bg.player_toggle(),
                            "prev" => core_bg.player_previous(),
                            _ => core_bg.player_next(),
                        })
                        .await;
                        if let Ok(Ok(st)) = res {
                            crate::state_pump::emit_player_state(&handle, &st);
                        }
                    });
                }
                "lyrics" => {
                    let handle = app_handle.clone();
                    let rt = app_handle.state::<RuntimeState>();
                    let core = rt.core.clone();
                    let windows = rt.windows.clone();
                    tauri::async_runtime::spawn(async move {
                        let core_bg = core.clone();
                        if let Ok(Ok(next)) = tauri::async_runtime::spawn_blocking(move || {
                            let cur = core_bg.settings_get()?.lyrics_window.enabled;
                            core_bg.settings_update(serde_json::json!({"lyrics_window":{"enabled": !cur}}))
                        })
                        .await
                        {
                            let _ = window::set_enabled(
                                &handle,
                                &windows,
                                &next.lyrics_window,
                                next.lyrics_window.enabled,
                            );
                            window::emit_settings(&handle, &next.lyrics_window);
                        }
                    });
                }
                "quit" => {
                    clean_exit(app_handle);
                }
                _ => {}
            }
        })
        .on_tray_icon_event(|tray_icon, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app_handle = tray_icon.app_handle();
                if let Some(w) = app_handle.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.unminimize();
                    let _ = w.set_focus();
                    update_main_suspended(app_handle, false);
                }
            }
        });

    if let Some(icon) = app.default_window_icon().cloned() {
        tray = tray.icon(icon);
    }
    let _ = tray.build(app);
}
