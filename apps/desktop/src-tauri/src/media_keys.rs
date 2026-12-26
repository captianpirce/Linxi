#[cfg(target_os = "windows")]
mod imp {
    use sonora_app::AppCore;
    use std::sync::Arc;
    use tauri::AppHandle;

    const WM_HOTKEY: u32 = 0x0312;
    const VK_MEDIA_NEXT_TRACK: u32 = 0xB0;
    const VK_MEDIA_PREV_TRACK: u32 = 0xB1;
    const VK_MEDIA_STOP: u32 = 0xB2;
    const VK_MEDIA_PLAY_PAUSE: u32 = 0xB3;
    const MOD_NOREPEAT: u32 = 0x4000;

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: isize,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        pt: Point,
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterHotKey(hwnd: isize, id: i32, fs_modifiers: u32, vk: u32) -> i32;
        fn UnregisterHotKey(hwnd: isize, id: i32) -> i32;
        fn GetMessageW(lp_msg: *mut Msg, hwnd: isize, min: u32, max: u32) -> i32;
    }

    pub fn spawn(app: AppHandle, core: Arc<AppCore>) {
        let _ = std::thread::Builder::new()
            .name("linxi-media-keys".into())
            .spawn(move || unsafe {
                let ids = [
                    (1, VK_MEDIA_PLAY_PAUSE),
                    (2, VK_MEDIA_NEXT_TRACK),
                    (3, VK_MEDIA_PREV_TRACK),
                    (4, VK_MEDIA_STOP),
                ];
                let mut registered = Vec::new();
                for (id, vk) in ids {
                    if RegisterHotKey(0, id, MOD_NOREPEAT, vk) != 0 {
                        registered.push(id);
                    }
                }
                if registered.is_empty() {
                    return;
                }
                let mut msg = Msg {
                    hwnd: 0,
                    message: 0,
                    wparam: 0,
                    lparam: 0,
                    time: 0,
                    pt: Point { x: 0, y: 0 },
                };
                while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                    if msg.message == WM_HOTKEY {
                        match msg.wparam {
                            1 => {
                                let _ = core.player_toggle();
                            }
                            2 => {
                                let _ = core.player_next();
                            }
                            3 => {
                                let _ = core.player_previous();
                            }
                            4 => {
                                let _ = core.player_stop();
                            }
                            _ => continue,
                        }
                        let state = core.playback_state();
                        crate::state_pump::emit_player_state(&app, &state);
                    }
                }
                for id in registered {
                    let _ = UnregisterHotKey(0, id);
                }
            });
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use sonora_app::AppCore;
    use std::sync::Arc;
    use tauri::AppHandle;
    pub fn spawn(_app: AppHandle, _core: Arc<AppCore>) {}
}

pub(crate) use imp::spawn;
