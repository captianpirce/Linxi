use serde::{Deserialize, Serialize};
use sonora_core::{
    OnlineState, ProviderCategory, ProviderConfig, ProviderSubtype, ScanMode, Track, TrackSource,
};
use std::path::PathBuf;

/// Metadata update payload for both online scraping and manual tag editing.
/// Fields set to `None` are left untouched; when `allow_clear` is true, empty
/// optional text strings clear nullable fields and `Some(0)` clears numeric
/// fields (`year`, `disc_no`, `track_no`).
#[derive(Debug, Clone, Default)]
pub struct TrackTagUpdate {
    pub title: Option<String>,
    pub artists: Option<Vec<String>>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub disc_no: Option<u32>,
    pub track_no: Option<u32>,
    pub lyrics: Option<String>,
    pub cover: Option<(String, Vec<u8>)>,
    pub overwrite_lyrics: bool,
    pub allow_clear: bool,
}

/// A scoped filter for [`crate::Library::query_tracks_scoped`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackFilterScope {
    Artist(String),
    Album(String),
    Genre(String),
    Folder(String),
}

/// Progress callback payload. `total` is known for local scans after listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanProgress {
    pub run_id: String,
    pub provider_id: String,
    pub generation: i64,
    pub listed: u64,
    pub changed: u64,
    pub skipped: u64,
    pub total: Option<u64>,
    pub current_path: Option<String>,
}

/// Result of a completed, cancelled, or failed scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanOutcome {
    pub run_id: String,
    pub provider_id: String,
    pub generation: i64,
    pub state: String,
    pub listed: u64,
    pub changed: u64,
    pub skipped: u64,
    pub removed: u64,
    pub added: u64,
    pub updated: u64,
    pub touched: u64,
    pub committed: bool,
}

/// Result of staging parsed entries for a remote scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageOutcome {
    pub run_id: String,
    pub staged: u64,
    pub upserts: u64,
    pub touches: u64,
}

/// Artwork bytes loaded from SQLite, optionally backed by a hashed file in
/// the configured artwork directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artwork {
    pub cover_key: String,
    pub mime: String,
    pub bytes: Vec<u8>,
    pub path: Option<PathBuf>,
}

/// Directory metadata accepted by [`crate::Library::set_provider_directories`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderDirectoryInput {
    pub remote_key: String,
    pub remote_path: String,
    pub parent_path: String,
    pub name: String,
}

/// Stored directory row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderDirectory {
    pub provider_id: String,
    pub remote_key: String,
    pub remote_path: String,
    pub parent_path: String,
    pub name: String,
    pub last_seen_gen: i64,
    pub updated_at: i64,
}

/// Source metadata included in a portable library snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotSource {
    #[serde(flatten)]
    pub source: TrackSource,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub disc_no: Option<u32>,
    pub track_no: Option<u32>,
    pub container: Option<String>,
    pub cover_key: Option<String>,
    pub last_seen_gen: i64,
    pub embedded_lyrics: Option<String>,
    pub sidecar_lyrics: Option<String>,
    pub provider_lyrics: Option<String>,
}

/// Logical track plus its per-source metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotTrack {
    #[serde(flatten)]
    pub track: Track,
    pub disc_no: Option<u32>,
    pub track_no: Option<u32>,
    pub added_at: i64,
    pub updated_at: i64,
    #[serde(default)]
    pub preferred_source_override: Option<String>,
    pub sources: Vec<SnapshotSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotPlaylistEntry {
    pub track_id: String,
    pub position: i64,
    pub added_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotPlaylist {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub revision: i64,
    pub created_at: i64,
    pub updated_at: i64,
    pub entries: Vec<SnapshotPlaylistEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotArtwork {
    pub cover_key: String,
    pub mime: String,
    /// Standard base64 (with padding) of the original artwork bytes.
    pub bytes_base64: String,
}

/// Portable, JSON-serialisable library snapshot. Provider secrets are never
/// included: only public provider configuration and `has_credentials`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibrarySnapshot {
    pub schema_version: u32,
    pub exported_at: i64,
    pub providers: Vec<ProviderConfig>,
    pub tracks: Vec<SnapshotTrack>,
    pub playlists: Vec<SnapshotPlaylist>,
    pub artworks: Vec<SnapshotArtwork>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportSummary {
    pub providers: u64,
    pub tracks: u64,
    pub sources: u64,
    pub playlists: u64,
    pub playlist_entries: u64,
    pub artworks: u64,
}

pub(crate) fn category_str(category: ProviderCategory) -> &'static str {
    match category {
        ProviderCategory::Local => "local",
        ProviderCategory::Nas => "nas",
        ProviderCategory::Cloud => "cloud",
    }
}

pub(crate) fn category_from_str(value: &str) -> ProviderCategory {
    match value {
        "nas" => ProviderCategory::Nas,
        "cloud" => ProviderCategory::Cloud,
        _ => ProviderCategory::Local,
    }
}

pub(crate) fn subtype_str(subtype: ProviderSubtype) -> &'static str {
    match subtype {
        ProviderSubtype::Local => "local",
        ProviderSubtype::Smb => "smb",
        ProviderSubtype::SmbMounted => "smb_mounted",
        ProviderSubtype::WebdavNas => "webdav_nas",
        ProviderSubtype::Pan115 => "pan115",
        ProviderSubtype::Quark => "quark",
        ProviderSubtype::Tianyi => "tianyi",
        ProviderSubtype::Pan123 => "pan123",
        ProviderSubtype::MobileCloud => "mobile_cloud",
        ProviderSubtype::GoogleDrive => "google_drive",
        ProviderSubtype::WebdavCloud => "webdav_cloud",
    }
}

pub(crate) fn subtype_from_str(value: &str) -> ProviderSubtype {
    match value {
        "smb" => ProviderSubtype::Smb,
        "smb_mounted" => ProviderSubtype::SmbMounted,
        "webdav_nas" => ProviderSubtype::WebdavNas,
        "pan115" => ProviderSubtype::Pan115,
        "quark" => ProviderSubtype::Quark,
        "tianyi" => ProviderSubtype::Tianyi,
        "pan123" => ProviderSubtype::Pan123,
        "mobile_cloud" => ProviderSubtype::MobileCloud,
        "google_drive" => ProviderSubtype::GoogleDrive,
        "webdav_cloud" => ProviderSubtype::WebdavCloud,
        _ => ProviderSubtype::Local,
    }
}

pub(crate) fn online_str(state: OnlineState) -> &'static str {
    match state {
        OnlineState::Unknown => "unknown",
        OnlineState::Online => "online",
        OnlineState::Offline => "offline",
        OnlineState::Degraded => "degraded",
        OnlineState::AuthRequired => "auth_required",
        OnlineState::Disabled => "disabled",
    }
}

pub(crate) fn online_from_str(value: &str) -> OnlineState {
    match value {
        "online" => OnlineState::Online,
        "offline" => OnlineState::Offline,
        "degraded" => OnlineState::Degraded,
        "auth_required" => OnlineState::AuthRequired,
        "disabled" => OnlineState::Disabled,
        _ => OnlineState::Unknown,
    }
}

pub(crate) fn scan_mode_str(mode: ScanMode) -> &'static str {
    match mode {
        ScanMode::Incremental => "incremental",
        ScanMode::Folder => "folder",
        ScanMode::Full => "full",
    }
}

pub(crate) fn scan_mode_from_str(value: &str) -> ScanMode {
    match value {
        "folder" => ScanMode::Folder,
        "full" => ScanMode::Full,
        _ => ScanMode::Incremental,
    }
}
