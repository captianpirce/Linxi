//! Native window behaviour for the independent desktop-lyrics overlay.
//! The overlay itself never owns playback state; only this controller moves
//! windows and toggles OS-level click-through.
use serde::{Deserialize, Serialize};
use sonora_core::LyricsWindowSettings;
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder, Window};
use tauri_runtime::ResizeDirection;

pub const LYRICS_LABEL: &str = "desktop-lyrics";
pub const UNLOCK_LABEL: &str = "lyrics-unlock";
const UNLOCK_W: f64 = 112.0;
const UNLOCK_H: f64 = 36.0;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WindowFlags {
    pub immersive: bool,
    pub enabled: bool,
    pub locked: bool,
}

pub struct WindowRuntime {
    flags: Mutex<WindowFlags>,
    webview_data_dir: Option<PathBuf>,
}

impl WindowRuntime {
    pub fn new(settings: &LyricsWindowSettings, webview_data_dir: Option<PathBuf>) -> Self {
        Self {
            flags: Mutex::new(WindowFlags {
                immersive: false,
                enabled: settings.enabled,
                locked: settings.locked,
            }),
            webview_data_dir,
        }
    }

    fn replace(&self, immersive: Option<bool>, enabled: Option<bool>, locked: Option<bool>) -> WindowFlags {
        let mut f = self.flags.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(v) = immersive {
            f.immersive = v;
        }
        if let Some(v) = enabled {
            f.enabled = v;
        }
        if let Some(v) = locked {
            f.locked = v;
        }
        f.clone()
    }
}

fn lyrics_window(app: &AppHandle) -> Result<Window, String> {
    app.get_window(LYRICS_LABEL).ok_or_else(|| "desktop-lyrics window is not registered".into())
}

fn unlock_window(app: &AppHandle) -> Result<Window, String> {
    app.get_window(UNLOCK_LABEL).ok_or_else(|| "lyrics-unlock window is not registered".into())
}

/// Restore and constrain overlay geometry using physical pixels, avoiding any
/// dependency on a particular scale factor while dragging between monitors.
pub fn place_lyrics_window(app: &AppHandle, settings: &LyricsWindowSettings) -> Result<(), String> {
    let win = lyrics_window(app)?;
    let width = settings.width.clamp(320.0, 1800.0);
    let height = settings.height.clamp(88.0, 520.0);
    win.set_size(tauri::LogicalSize::new(width, height)).map_err(|e| e.to_string())?;
    if let (Some(x), Some(y)) = (settings.x, settings.y) {
        win.set_position(tauri::LogicalPosition::new(x, y)).map_err(|e| e.to_string())?;
    }
    constrain(&win)?;
    Ok(())
}

fn monitor_bounds(win: &Window) -> Option<(PhysicalPosition<i32>, PhysicalSize<u32>)> {
    let monitor = win.current_monitor().ok().flatten()?;
    Some((*monitor.position(), *monitor.size()))
}

fn constrain(win: &Window) -> Result<(), String> {
    if let Some((origin, screen)) = monitor_bounds(win) {
        let pos = win.outer_position().map_err(|e| e.to_string())?;
        let size = win.outer_size().map_err(|e| e.to_string())?;
        // Keep at least a meaningful part of the window visible on the active monitor.
        let min_visible_x = 80i32;
        let min_visible_y = 32i32;
        let max_x = origin.x + screen.width as i32 - min_visible_x;
        let max_y = origin.y + screen.height as i32 - min_visible_y;
        let min_x = origin.x - size.width as i32 + min_visible_x;
        let min_y = origin.y;
        let hi_x = max_x.max(min_x);
        let hi_y = max_y.max(min_y);
        let x = pos.x.clamp(min_x, hi_x);
        let y = pos.y.clamp(min_y, hi_y);
        if x != pos.x || y != pos.y {
            win.set_position(PhysicalPosition::new(x, y)).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn place_unlock_capsule(app: &AppHandle) -> Result<(), String> {
    let parent = lyrics_window(app)?;
    let capsule = unlock_window(app)?;
    let scale = parent.scale_factor().map_err(|e| e.to_string())?;
    let pos = parent.outer_position().map_err(|e| e.to_string())?;
    let size = parent.outer_size().map_err(|e| e.to_string())?;
    let w = UNLOCK_W * scale;
    let h = UNLOCK_H * scale;
    let mut x = pos.x + size.width as i32 - w as i32 - (10.0 * scale) as i32;
    let mut y = pos.y + size.height as i32 - h as i32 - (8.0 * scale) as i32;
    if let Some((origin, screen)) = monitor_bounds(&parent) {
        let lo_x = origin.x + 4;
        let hi_x = (origin.x + screen.width as i32 - w as i32 - 4).max(lo_x);
        let lo_y = origin.y + 4;
        let hi_y = (origin.y + screen.height as i32 - h as i32 - 4).max(lo_y);
        x = x.clamp(lo_x, hi_x);
        y = y.clamp(lo_y, hi_y);
    }
    capsule.set_position(PhysicalPosition::new(x, y)).map_err(|e| e.to_string())?;
    Ok(())
}

fn ensure_lyrics_window(app: &AppHandle, data_dir: Option<&PathBuf>) -> Result<Window, String> {
    if let Some(win) = app.get_window(LYRICS_LABEL) {
        return Ok(win);
    }
    let mut builder = WebviewWindowBuilder::new(app, LYRICS_LABEL, WebviewUrl::App("index.html#/lyrics".into()))
        .title("聆汐 桌面歌词")
        .inner_size(780.0, 150.0)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(false)
        .visible(false)
        .resizable(true)
        .focused(false)
        .additional_browser_args("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Translate --disable-background-networking --disable-component-update --disable-domain-reliability");
    if let Some(dir) = data_dir {
        builder = builder.data_directory(dir.clone());
    }
    let _wv = builder.build().map_err(|e| e.to_string())?;
    lyrics_window(app)
}

fn ensure_unlock_window(app: &AppHandle, data_dir: Option<&PathBuf>) -> Result<Window, String> {
    if let Some(win) = app.get_window(UNLOCK_LABEL) {
        return Ok(win);
    }
    let mut builder = WebviewWindowBuilder::new(app, UNLOCK_LABEL, WebviewUrl::App("index.html#/lyrics-unlock".into()))
        .title("聆汐 解锁歌词")
        .inner_size(UNLOCK_W, UNLOCK_H)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(false)
        .visible(false)
        .resizable(false)
        .focused(false)
        .additional_browser_args("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Translate --disable-background-networking --disable-component-update --disable-domain-reliability");
    if let Some(dir) = data_dir {
        builder = builder.data_directory(dir.clone());
    }
    let _wv = builder.build().map_err(|e| e.to_string())?;
    unlock_window(app)
}

fn apply(
    app: &AppHandle,
    runtime: &WindowRuntime,
    flags: &WindowFlags,
    settings: &LyricsWindowSettings,
    reposition: bool,
) -> Result<(), String> {
    // Reclaim WebView2 memory (~164 MB across both overlay renderers) when disabled.
    if !flags.enabled {
        if let Some(unlock) = app.get_window(UNLOCK_LABEL) {
            let _ = unlock.close();
        }
        if let Some(lyrics) = app.get_window(LYRICS_LABEL) {
            let _ = lyrics.set_ignore_cursor_events(false);
            let _ = lyrics.close();
        }
        return Ok(());
    }
    if flags.immersive {
        if let Some(lyrics) = app.get_window(LYRICS_LABEL) {
            let _ = lyrics.set_ignore_cursor_events(false);
            let _ = lyrics.hide();
        }
        if let Some(unlock) = app.get_window(UNLOCK_LABEL) {
            let _ = unlock.close();
        }
        return Ok(());
    }
    let lyrics = ensure_lyrics_window(app, runtime.webview_data_dir.as_ref())?;
    if reposition {
        place_lyrics_window(app, settings)?;
    }
    lyrics.show().map_err(|e| e.to_string())?;
    lyrics
        .set_ignore_cursor_events(flags.locked)
        .map_err(|e| e.to_string())?;
    if flags.locked {
        let unlock = ensure_unlock_window(app, runtime.webview_data_dir.as_ref())?;
        place_unlock_capsule(app)?;
        unlock.show().map_err(|e| e.to_string())?;
    } else if let Some(unlock) = app.get_window(UNLOCK_LABEL) {
        let _ = unlock.close();
    }
    Ok(())
}

pub fn sync_from_settings(app: &AppHandle, runtime: &WindowRuntime, settings: &LyricsWindowSettings, reposition: bool) -> Result<(), String> {
    let flags = runtime.replace(None, Some(settings.enabled), Some(settings.locked));
    apply(app, runtime, &flags, settings, reposition)
}

pub fn set_enabled(app: &AppHandle, runtime: &WindowRuntime, settings: &LyricsWindowSettings, enabled: bool) -> Result<(), String> {
    let flags = runtime.replace(None, Some(enabled), None);
    apply(app, runtime, &flags, settings, true)
}

pub fn set_locked(app: &AppHandle, runtime: &WindowRuntime, settings: &LyricsWindowSettings, locked: bool) -> Result<(), String> {
    let flags = runtime.replace(None, None, Some(locked));
    apply(app, runtime, &flags, settings, false)
}

pub fn set_immersive(app: &AppHandle, runtime: &WindowRuntime, settings: &LyricsWindowSettings, active: bool) -> Result<(), String> {
    let flags = runtime.replace(Some(active), None, None);
    apply(app, runtime, &flags, settings, false)
}

pub fn begin_resize(app: &AppHandle, direction: &str) -> Result<(), String> {
    let win = lyrics_window(app)?;
    let dir = match direction {
        "west" | "left" => ResizeDirection::West,
        "east" | "right" => ResizeDirection::East,
        "south" | "bottom" => ResizeDirection::South,
        "southwest" | "bottom_left" | "bottom-left" => ResizeDirection::SouthWest,
        "southeast" | "bottom_right" | "bottom-right" => ResizeDirection::SouthEast,
        other => return Err(format!("unsupported lyrics resize direction: {other}")),
    };
    win.start_resize_dragging(dir).map_err(|e| e.to_string())
}

pub fn emit_settings(app: &AppHandle, settings: &LyricsWindowSettings) {
    let _ = app.emit("lyrics:state", settings);
}

pub fn close_all_overlays(app: &AppHandle) {
    if let Some(unlock) = app.get_window(UNLOCK_LABEL) {
        let _ = unlock.close();
    }
    if let Some(lyrics) = app.get_window(LYRICS_LABEL) {
        let _ = lyrics.set_ignore_cursor_events(false);
        let _ = lyrics.close();
    }
}
