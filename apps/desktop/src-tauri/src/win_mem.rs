#[cfg(target_os = "windows")]
mod imp {
    use tauri::{AppHandle, Emitter, Manager};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use webview2_com::TrySuspendCompletedHandler;
    use windows_core::Interface;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn SetProcessWorkingSetSize(h_process: isize, min_ws: usize, max_ws: usize) -> i32;
    }

    pub fn trim_process_working_set() {
        unsafe {
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }

    pub fn set_main_webview_suspended(app: &AppHandle, suspend: bool) {
        let Some(main) = app.get_webview_window("main") else {
            return;
        };
        let _ = app.emit_to("main", "window:visibility", serde_json::json!({ "hidden": suspend }));
        if suspend {
            let _ = main.with_webview(|wv| unsafe {
                if let Ok(core) = wv.controller().CoreWebView2() {
                    if let Ok(wv19) = core.cast::<ICoreWebView2_19>() {
                        let _ = wv19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
                    }
                }
            });
            let handle = app.clone();
            let _ = std::thread::Builder::new()
                .name("linxi-win-suspend".into())
                .spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(180));
                    let Some(w) = handle.get_webview_window("main") else {
                        return;
                    };
                    let still_hidden =
                        !w.is_visible().unwrap_or(true) || w.is_minimized().unwrap_or(false);
                    if !still_hidden {
                        return;
                    }
                    let _ = w.with_webview(|wv| unsafe {
                        if let Ok(core) = wv.controller().CoreWebView2() {
                            if let Ok(wv3) = core.cast::<ICoreWebView2_3>() {
                                let handler =
                                    TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(())));
                                let _ = wv3.TrySuspend(&handler);
                            }
                        }
                    });
                    trim_process_working_set();
                });
        } else {
            let _ = main.with_webview(|wv| unsafe {
                if let Ok(core) = wv.controller().CoreWebView2() {
                    if let Ok(wv3) = core.cast::<ICoreWebView2_3>() {
                        let _ = wv3.Resume();
                    }
                    if let Ok(wv19) = core.cast::<ICoreWebView2_19>() {
                        let _ = wv19
                            .SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
                    }
                }
            });
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use tauri::{AppHandle, Emitter};
    pub fn set_main_webview_suspended(app: &AppHandle, suspend: bool) {
        let _ = app.emit_to("main", "window:visibility", serde_json::json!({ "hidden": suspend }));
    }
}

pub(crate) use imp::set_main_webview_suspended;
