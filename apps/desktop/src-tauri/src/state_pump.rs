use crate::window;
use sonora_app::AppCore;
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

pub(crate) fn emit_player_state(app: &AppHandle, state: &sonora_core::PlaybackState) {
    let main_hidden = app
        .get_webview_window("main")
        .map(|w| !w.is_visible().unwrap_or(true) || w.is_minimized().unwrap_or(false))
        .unwrap_or(false);
    if main_hidden {
        if app.get_window(window::LYRICS_LABEL).is_some() {
            let _ = app.emit_to(window::LYRICS_LABEL, "player:state", state);
        }
    } else {
        let _ = app.emit("player:state", state);
    }
}

fn format_tray_tooltip(state: &sonora_core::PlaybackState) -> String {
    match (
        &state.title,
        matches!(
            state.status,
            sonora_core::PlaybackStatus::Playing | sonora_core::PlaybackStatus::Paused
        ),
    ) {
        (Some(title), true) if !title.trim().is_empty() => {
            let artist = state.artists.join(" / ");
            if artist.trim().is_empty() {
                format!("聆汐 · Linxi — {title}")
            } else {
                format!("聆汐 · Linxi — {title} · {artist}")
            }
        }
        _ => "聆汐 · Linxi".to_string(),
    }
}

pub(crate) fn spawn(pump_app: AppHandle, pump_core: Arc<AppCore>) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("sonora-state-pump".into())
        .spawn(move || {
            let mut last_key: Option<(u64, i64, sonora_core::PlaybackStatus, bool)> = None;
            let mut last_json = String::new();
            let mut last_tooltip = String::new();
            let mut was_main_hidden = false;
            let mut seq = 0u64;
            loop {
                let main_hidden = pump_app
                    .get_webview_window("main")
                    .map(|w| !w.is_visible().unwrap_or(true) || w.is_minimized().unwrap_or(false))
                    .unwrap_or(false);
                let lyrics_enabled = pump_core
                    .settings_get()
                    .map(|s| s.lyrics_window.enabled)
                    .unwrap_or(false);

                // Case 1: main hidden & desktop lyrics OFF -> keep playback state machine
                // (auto-advance, failover, play history) and tray tooltip alive with zero
                // WebView IPC wakeups.
                if main_hidden && !lyrics_enabled {
                    was_main_hidden = true;
                    let state = pump_core.playback_state();
                    let tooltip = format_tray_tooltip(&state);
                    if tooltip != last_tooltip {
                        if let Some(tray) = pump_app.tray_by_id("linxi-tray") {
                            let _ = tray.set_tooltip(Some(tooltip.as_str()));
                        }
                        last_tooltip = tooltip;
                    }
                    let wait_ms = if state.status == sonora_core::PlaybackStatus::Playing {
                        800
                    } else {
                        2500
                    };
                    seq = pump_core.wait_playback_change(seq, Duration::from_millis(wait_ms));
                    for toast in pump_core.take_toasts() {
                        let _ = pump_app.emit("player:toast", &toast);
                    }
                    continue;
                }

                // Case 2: main hidden & desktop lyrics ON -> keep full-speed desktop lyrics via targeted emit_to!
                let just_restored = was_main_hidden && !main_hidden;
                was_main_hidden = main_hidden;

                let state = pump_core.playback_state();
                let wait_ms = if main_hidden {
                    if state.status == sonora_core::PlaybackStatus::Playing {
                        350
                    } else {
                        2000
                    }
                } else if state.status == sonora_core::PlaybackStatus::Playing {
                    400
                } else {
                    2000
                };
                if !just_restored {
                    seq = pump_core.wait_playback_change(seq, Duration::from_millis(wait_ms));
                }
                let state = pump_core.playback_state();
                for toast in pump_core.take_toasts() {
                    let _ = pump_app.emit("player:toast", &toast);
                }
                let key = (state.revision, state.position_ms, state.status, state.muted);
                let tooltip = format_tray_tooltip(&state);
                if tooltip != last_tooltip {
                    if let Some(tray) = pump_app.tray_by_id("linxi-tray") {
                        let _ = tray.set_tooltip(Some(tooltip.as_str()));
                    }
                    last_tooltip = tooltip;
                }
                if !just_restored && last_key == Some(key) {
                    continue;
                }
                let json = serde_json::to_string(&state).unwrap_or_default();
                if just_restored || json != last_json {
                    if main_hidden {
                        // Zero IPC wakeups to minimized main window; desktop lyrics stay silky smooth.
                        let _ = pump_app.emit_to(window::LYRICS_LABEL, "player:state", &state);
                    } else if just_restored {
                        let _ = pump_app.emit_to("main", "player:state", &state);
                        if lyrics_enabled {
                            let _ = pump_app.emit_to(window::LYRICS_LABEL, "player:state", &state);
                        }
                    } else {
                        let _ = pump_app.emit("player:state", &state);
                    }
                    last_json = json;
                }
                last_key = Some(key);
            }
        })?;
    Ok(())
}
