//! Application orchestration shared by the Tauri shell and headless tests.
pub mod catalog;
pub mod playback;
pub mod scanning;
pub mod sync_service;
pub mod settings;

pub use settings::{normalize_color, SettingsStore, SettingsStoreError};
use sonora_core::AppSettings;
use sonora_library::Library;
use sonora_storage::CredentialVault;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use zeroize::Zeroizing;

/// A stable, serialisable error boundary for every Tauri command.
#[derive(Debug, Clone, serde::Serialize, thiserror::Error)]
#[error("{code}: {message}")]
pub struct AppError {
    pub code: String,
    pub message: String,
}

impl AppError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self { code: code.into(), message: message.into() }
    }
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new("invalid_input", message)
    }
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new("not_found", message)
    }
    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::new("unavailable", message)
    }
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new("internal", message)
    }
}

impl From<std::io::Error> for AppError {
    fn from(value: std::io::Error) -> Self {
        Self::new("io", value.to_string())
    }
}

impl From<serde_json::Error> for AppError {
    fn from(value: serde_json::Error) -> Self {
        Self::new("serialization", value.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;

/// Process-wide services used by both the Tauri command layer and headless tests.
pub struct AppCore {
    pub(crate) tombstones_path: PathBuf,
    pub(crate) preferred_meta_path: PathBuf,
    pub(crate) settings: SettingsStore,
    pub(crate) library: Library,
    pub(crate) vault: Arc<Mutex<CredentialVault>>,
    pub(crate) sync_passphrase: Mutex<Option<Zeroizing<String>>>,
    pub(crate) sync_runtime: Mutex<sync_service::SyncRuntime>,
    pub(crate) scans: Mutex<std::collections::HashMap<String, Arc<AtomicBool>>>,
    pub(crate) scrape_batch_cancel: Arc<AtomicBool>,
    pub(crate) playback: Mutex<crate::playback::PlaybackService>,
    pub(crate) state_notify: (Mutex<u64>, Condvar),
}

impl AppCore {
    pub fn open(data_dir: impl AsRef<Path>) -> AppResult<Arc<Self>> {
        let data_dir = data_dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&data_dir)?;
        let artwork_dir = data_dir.join("artwork");
        std::fs::create_dir_all(&artwork_dir)?;
        let library = Library::open_with_artwork(data_dir.join("library.sqlite"), artwork_dir)
            .map_err(|e| AppError::new("library_open", e.to_string()))?;
        let vault = CredentialVault::open(data_dir.join("credentials.vault"))
            .map_err(|e| AppError::new("vault_open", e.to_string()))?;
        let settings = SettingsStore::open(&data_dir);
        let mut playback = crate::playback::PlaybackService::new();
        playback.apply_settings(&settings.get());
        Ok(Arc::new(Self {
            tombstones_path: data_dir.join("sync_tombstones.json"),
            preferred_meta_path: data_dir.join("sync_preferred_sources.json"),
            settings,
            library,
            vault: Arc::new(Mutex::new(vault)),
            sync_passphrase: Mutex::new(None),
            sync_runtime: Mutex::new(Default::default()),
            scans: Mutex::new(std::collections::HashMap::new()),
            scrape_batch_cancel: Arc::new(AtomicBool::new(false)),
            playback: Mutex::new(playback),
            state_notify: (Mutex::new(0), Condvar::new()),
        }))
    }

    /// Headless constructor for tests. Uses an injected key and never touches the OS keyring.
    pub fn open_for_test(data_dir: impl AsRef<Path>, key: [u8; 32]) -> AppResult<Arc<Self>> {
        let data_dir = data_dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&data_dir)?;
        let artwork_dir = data_dir.join("artwork");
        std::fs::create_dir_all(&artwork_dir)?;
        let library = Library::open_with_artwork(data_dir.join("library.sqlite"), artwork_dir)
            .map_err(|e| AppError::new("library_open", e.to_string()))?;
        let vault = CredentialVault::open_with_key(data_dir.join("credentials.vault"), key)
            .map_err(|e| AppError::new("vault_open", e.to_string()))?;
        let settings = SettingsStore::open(&data_dir);
        let mut playback = crate::playback::PlaybackService::new();
        playback.apply_settings(&settings.get());
        // Always use the virtual sink in headless test constructors so CI
        // runners without audio hardware never crash inside WASAPI/cpal.
        playback.set_virtual_engine();
        Ok(Arc::new(Self {
            tombstones_path: data_dir.join("sync_tombstones.json"),
            preferred_meta_path: data_dir.join("sync_preferred_sources.json"),
            settings,
            library,
            vault: Arc::new(Mutex::new(vault)),
            sync_passphrase: Mutex::new(None),
            sync_runtime: Mutex::new(Default::default()),
            scans: Mutex::new(std::collections::HashMap::new()),
            scrape_batch_cancel: Arc::new(AtomicBool::new(false)),
            playback: Mutex::new(playback),
            state_notify: (Mutex::new(0), Condvar::new()),
        }))
    }

    /// Wake the Tauri state pump immediately after any playback/queue mutation.
    pub fn notify_playback_changed(&self) {
        let (lock, cvar) = &self.state_notify;
        if let Ok(mut seq) = lock.lock() {
            *seq = seq.wrapping_add(1);
            cvar.notify_all();
        }
    }

    /// Block until `notify_playback_changed()` advances past `last_seq` or `timeout` elapses.
    pub fn wait_playback_change(&self, last_seq: u64, timeout: Duration) -> u64 {
        let (lock, cvar) = &self.state_notify;
        let Ok(guard) = lock.lock() else {
            std::thread::sleep(timeout);
            return last_seq;
        };
        if *guard != last_seq {
            return *guard;
        }
        match cvar.wait_timeout(guard, timeout) {
            Ok((g, _)) => *g,
            Err(poisoned) => *poisoned.into_inner().0,
        }
    }

    pub(crate) fn output_summary(&self) -> Option<String> {
        if let Ok(mut p) = self.playback.lock() {
            p.output_summary()
        } else {
            None
        }
    }

    pub(crate) fn on_settings_changed(&self, settings: &AppSettings) {
        let rebuild_active = if let Ok(mut p) = self.playback.lock() {
            let needs_reopen = p.apply_settings_and_check_device(settings);
            if needs_reopen {
                p.take_active_for_device_switch()
            } else {
                None
            }
        } else {
            None
        };
        if let Some(active) = rebuild_active {
            let _ = self.rebuild_after_queue_edit(Some(active));
        }
    }
}
