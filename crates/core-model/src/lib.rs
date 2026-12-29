//! Shared, serialisable domain contracts. No platform, database or network code lives here.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Read, Seek};
use std::time::{SystemTime, UNIX_EPOCH};

pub const APP_NAME: &str = "Linxi";
pub const AUDIO_CORE_LABEL: &str = "Rust 原生内核 (Symphonia + cpal)";
pub const CLOUD_CHANNELS: [CloudChannel; 7] = [
    CloudChannel::Pan115,
    CloudChannel::Quark,
    CloudChannel::Tianyi,
    CloudChannel::Pan123,
    CloudChannel::MobileCloud,
    CloudChannel::GoogleDrive,
    CloudChannel::Webdav,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderCategory {
    Local,
    Nas,
    Cloud,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderSubtype {
    Local,
    Smb,
    SmbMounted,
    WebdavNas,
    Pan115,
    Quark,
    Tianyi,
    Pan123,
    MobileCloud,
    GoogleDrive,
    WebdavCloud,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudChannel {
    Pan115,
    Quark,
    Tianyi,
    Pan123,
    MobileCloud,
    GoogleDrive,
    Webdav,
}

impl CloudChannel {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pan115 => "115",
            Self::Quark => "夸克",
            Self::Tianyi => "天翼",
            Self::Pan123 => "123",
            Self::MobileCloud => "移动云盘",
            Self::GoogleDrive => "Google Drive",
            Self::Webdav => "WebDAV",
        }
    }
    pub fn subtype(self) -> ProviderSubtype {
        match self {
            Self::Pan115 => ProviderSubtype::Pan115,
            Self::Quark => ProviderSubtype::Quark,
            Self::Tianyi => ProviderSubtype::Tianyi,
            Self::Pan123 => ProviderSubtype::Pan123,
            Self::MobileCloud => ProviderSubtype::MobileCloud,
            Self::GoogleDrive => ProviderSubtype::GoogleDrive,
            Self::Webdav => ProviderSubtype::WebdavCloud,
        }
    }
}

impl ProviderCategory {
    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "本地文件",
            Self::Nas => "家庭 NAS",
            Self::Cloud => "网盘",
        }
    }
}

impl ProviderSubtype {
    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "本地文件",
            Self::Smb => "SMB",
            Self::SmbMounted => "SMB 挂载",
            Self::WebdavNas => "WebDAV",
            Self::Pan115 => "115",
            Self::Quark => "夸克",
            Self::Tianyi => "天翼",
            Self::Pan123 => "123",
            Self::MobileCloud => "移动云盘",
            Self::GoogleDrive => "Google Drive",
            Self::WebdavCloud => "WebDAV",
        }
    }
    pub fn category(self) -> ProviderCategory {
        match self {
            Self::Local => ProviderCategory::Local,
            Self::Smb | Self::SmbMounted | Self::WebdavNas => ProviderCategory::Nas,
            _ => ProviderCategory::Cloud,
        }
    }
    pub fn is_cloud(self) -> bool {
        self.category() == ProviderCategory::Cloud
    }
    pub fn as_cloud_channel(self) -> Option<CloudChannel> {
        match self {
            Self::Pan115 => Some(CloudChannel::Pan115),
            Self::Quark => Some(CloudChannel::Quark),
            Self::Tianyi => Some(CloudChannel::Tianyi),
            Self::Pan123 => Some(CloudChannel::Pan123),
            Self::MobileCloud => Some(CloudChannel::MobileCloud),
            Self::GoogleDrive => Some(CloudChannel::GoogleDrive),
            Self::WebdavCloud => Some(CloudChannel::Webdav),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    pub id: String,
    pub category: ProviderCategory,
    pub subtype: ProviderSubtype,
    pub display_name: String,
    /// Public configuration only. Never place passwords, cookies or tokens here.
    pub config: BTreeMap<String, serde_json::Value>,
    pub enabled: bool,
    pub online_state: OnlineState,
    pub last_check_at: Option<i64>,
    pub last_error_code: Option<String>,
    pub priority: i32,
    pub has_credentials: bool,
    pub committed_scan_gen: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnlineState {
    #[default]
    Unknown,
    Online,
    Offline,
    Degraded,
    AuthRequired,
    Disabled,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SecretInput {
    pub credential_ref: Option<String>,
    pub values: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderUpsert {
    pub id: Option<String>,
    pub category: ProviderCategory,
    pub subtype: ProviderSubtype,
    pub display_name: String,
    pub config: BTreeMap<String, serde_json::Value>,
    pub enabled: bool,
    pub priority: i32,
    pub secrets: Option<SecretInput>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanMode {
    Incremental,
    Folder,
    Full,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanRequest {
    pub provider_id: String,
    pub mode: ScanMode,
    pub folder: Option<String>,
    #[serde(default)]
    pub reread_tags: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanRun {
    pub id: String,
    pub provider_id: String,
    pub mode: ScanMode,
    pub folder: Option<String>,
    pub generation: i64,
    pub state: String,
    pub listed: u64,
    pub changed: u64,
    pub skipped: u64,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub duration_ms: i64,
    pub has_embedded_cover: bool,
    pub has_embedded_lrc: bool,
    pub has_sidecar_lrc: bool,
    pub favorite: bool,
    pub last_played_at: Option<i64>,
    pub play_count: i64,
    pub preferred_source_id: Option<String>,
    pub source_count: i64,
    pub best_codec: Option<String>,
    pub best_sample_rate: Option<i64>,
    pub best_bit_depth: Option<i64>,
    pub best_bitrate: Option<i64>,
    pub multi_source: bool,
    pub hires: bool,
    pub cover_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackDetail {
    #[serde(flatten)]
    pub track: Track,
    pub sources: Vec<TrackSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackSource {
    pub id: String,
    pub track_id: String,
    pub provider_id: String,
    pub provider_name: String,
    pub category: ProviderCategory,
    pub subtype: ProviderSubtype,
    pub remote_key: String,
    pub remote_path: String,
    pub file_size: i64,
    pub mtime_ms: Option<i64>,
    pub etag: Option<String>,
    pub codec: Option<String>,
    pub sample_rate: Option<i64>,
    pub bit_depth: Option<i64>,
    pub bitrate: Option<i64>,
    pub channels: Option<i64>,
    pub replay_gain_track_db: Option<f64>,
    pub replay_gain_track_peak: Option<f64>,
    pub replay_gain_album_db: Option<f64>,
    pub replay_gain_album_peak: Option<f64>,
    pub duration_ms: Option<i64>,
    pub has_embedded_cover: bool,
    pub has_embedded_lrc: bool,
    pub online: bool,
    pub is_preferred: bool,
    pub preferred_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub revision: i64,
    pub track_count: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TrackQuery {
    pub search: Option<String>,
    pub filter: TrackFilter,
    pub sort: TrackSort,
    pub descending: bool,
    pub limit: u32,
    pub offset: u32,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackFilter {
    #[default]
    All,
    HiRes,
    MultiSource,
    Favorites,
    Recent,
    Artist,
    Album,
    Genre,
    Folder,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackSort {
    #[default]
    Title,
    Artist,
    Album,
    Added,
    Duration,
    LastPlayed,
    PlayCount,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowseQuery {
    pub search: Option<String>,
    pub limit: u32,
    pub offset: u32,
}

impl Default for BrowseQuery {
    fn default() -> Self {
        Self { search: None, limit: 500, offset: 0 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtistSummary {
    pub id: String,
    pub name: String,
    pub track_count: i64,
    pub album_count: i64,
    #[serde(default)]
    pub cover_track_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlbumSummary {
    pub key: String,
    pub album: String,
    pub album_artist: Option<String>,
    pub year: Option<i32>,
    pub track_count: i64,
    pub cover_track_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenreSummary {
    pub genre: String,
    pub track_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub track_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricsLine {
    pub time_ms: i64,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
    pub words: Vec<LyricWord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricWord {
    pub time_ms: i64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricsDocument {
    pub track_id: String,
    pub origin: String,
    pub synced: bool,
    pub lines: Vec<LyricsLine>,
    pub raw: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MediaMetadata {
    pub title: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub genre: Option<String>,
    pub year: Option<i32>,
    pub disc_no: Option<u32>,
    pub track_no: Option<u32>,
    pub duration_ms: i64,
    pub codec: Option<String>,
    pub container: Option<String>,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u32>,
    pub bitrate: Option<u32>,
    pub channels: Option<u32>,
    pub replay_gain_track_db: Option<f64>,
    pub replay_gain_track_peak: Option<f64>,
    pub replay_gain_album_db: Option<f64>,
    pub replay_gain_album_peak: Option<f64>,
    pub has_embedded_cover: bool,
    pub has_embedded_lrc: bool,
    pub lyrics: Option<String>,
    pub cover_mime: Option<String>,
    pub cover_bytes: Option<Vec<u8>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParsedScanEntry {
    pub remote_key: String,
    pub remote_path: String,
    pub file_size: i64,
    pub mtime_ms: Option<i64>,
    pub etag: Option<String>,
    pub metadata: MediaMetadata,
    pub sidecar_lrc: Option<String>,
}

/// Blocking random-access audio source used by Symphonia on a dedicated decoder thread.
pub trait AudioSourceReader: Read + Seek + Send {
    fn byte_len(&self) -> u64;
    fn version(&self) -> Option<&str> {
        None
    }
}

/// A named track as handed to the playback coordinator.
#[derive(Debug, Clone)]
pub struct PlayableTrack {
    pub track_id: String,
    pub source_id: String,
    pub title: String,
    pub artists: Vec<String>,
    pub duration_ms: i64,
    pub gain_db: Option<f64>,
    pub gain_peak: Option<f64>,
    pub source_label: String,
    pub source_category: ProviderCategory,
    pub source_subtype: ProviderSubtype,
    pub codec: Option<String>,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u32>,
    pub bitrate: Option<u32>,
    pub channels: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackStatus {
    Stopped,
    Loading,
    Playing,
    Paused,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    Off,
    All,
    One,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueueItem {
    pub index: usize,
    pub track_id: String,
    pub source_id: Option<String>,
    pub title: String,
    pub artists: Vec<String>,
    pub duration_ms: i64,
    pub source_label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignalChain {
    pub source_kind: String,
    pub source_label: String,
    pub source_spec: String,
    pub decoder: String,
    pub replay_gain_enabled: bool,
    pub replay_gain_mode: String,
    pub replay_gain_db: Option<f64>,
    pub replay_gain_peak: Option<f64>,
    pub replay_gain_applied_db: Option<f64>,
    pub output_device: String,
    pub output_sample_rate: Option<u32>,
    pub output_bit_depth: Option<u32>,
    pub output_format: String,
    pub output_channels: Option<u16>,
    pub estimated_latency_ms: Option<f64>,
    pub active_codec: Option<String>,
    pub active_sample_rate: Option<u32>,
    pub active_bit_depth: Option<u32>,
}

impl Default for SignalChain {
    fn default() -> Self {
        Self {
            source_kind: "—".into(),
            source_label: "等待播放".into(),
            source_spec: "—".into(),
            decoder: AUDIO_CORE_LABEL.into(),
            replay_gain_enabled: false,
            replay_gain_mode: "track".into(),
            replay_gain_db: None,
            replay_gain_peak: None,
            replay_gain_applied_db: None,
            output_device: "未打开".into(),
            output_sample_rate: None,
            output_bit_depth: None,
            output_format: "—".into(),
            output_channels: None,
            estimated_latency_ms: None,
            active_codec: None,
            active_sample_rate: None,
            active_bit_depth: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybackState {
    pub status: PlaybackStatus,
    pub track_id: Option<String>,
    pub source_id: Option<String>,
    pub title: Option<String>,
    pub artists: Vec<String>,
    pub duration_ms: i64,
    pub position_ms: i64,
    pub buffering: bool,
    pub volume: f32,
    pub muted: bool,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub queue_index: Option<usize>,
    pub error: Option<String>,
    pub chain: SignalChain,
    pub revision: u64,
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            status: PlaybackStatus::Stopped,
            track_id: None,
            source_id: None,
            title: None,
            artists: Vec::new(),
            duration_ms: 0,
            position_ms: 0,
            buffering: false,
            volume: 0.82,
            muted: false,
            shuffle: false,
            repeat: RepeatMode::Off,
            queue_index: None,
            error: None,
            chain: SignalChain::default(),
            revision: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSettings {
    pub theme: String,
    pub accent_preset: String,
    pub accent_color: String,
    pub library_view: String,
    pub open_immersive: bool,
    /// Optional frosted-glass (`backdrop-filter`) theme layer. Defaults to `false`
    /// to avoid heavy per-frame blur compositing in WebView2.
    pub glass_effect: bool,
    /// Visual performance profile: `"eco"` | `"balanced"` | `"smooth"`.
    pub performance_mode: String,
    /// Optional animated radial-gradient blobs on the immersive lyrics page.
    pub cover_ambient: bool,
    /// Native WinUI 3 backdrop mode: `"solid"` | `"mica"` | `"acrylic"`.
    pub backdrop_mode: String,
    /// Custom lyrics font family name (system font or imported `.ttf/.otf`).
    pub lyrics_font_family: String,
    /// Optional absolute path to an imported lyrics font file under `<data_dir>/fonts/`.
    pub lyrics_font_path: Option<String>,
    /// Immersive lyrics font size in logical pixels.
    pub lyrics_font_size: f32,
    /// UI language code: `"zh-CN"` | `"en-US"` | `"ja-JP"`.
    pub ui_language: String,
    /// Custom target refresh rate (`15..=240`) when `performance_mode == "custom"`.
    pub custom_fps: u32,
    /// Immersive lyrics player visual style: `"aurora"` | `"vinyl"` | `"apple"` | `"poster"` | `"minimal"` | `"prism"`.
    pub immersive_style: String,
    /// Window close button behavior: `"exit"` | `"tray"`.
    pub close_behavior: String,
    /// Whether minimizing hides the main window to the system tray.
    pub minimize_to_tray: bool,
    /// Atmospheric theme skin: Starline (`"starline_night"` | `"starline_sakura"` | `"starline_dawn"` | `"starline_aurora"`) or Classic Backup (`"tide_prism"` | `"midnight_studio"` | `"sakura_melody"` | `"forest_acoustic"` | `"amber_vinyl"` | `"deep_tide"`).
    pub theme_skin: String,
    /// Tracks major visual design migrations (`2` = Starline MUSYNX-inspired theme).
    #[serde(default = "default_legacy_design_version")]
    pub design_version: u32,
}

fn default_legacy_design_version() -> u32 {
    0
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            accent_preset: "hyperblue".into(),
            accent_color: "#72d6ff".into(),
            library_view: "list".into(),
            open_immersive: false,
            glass_effect: false,
            performance_mode: "balanced".into(),
            cover_ambient: false,
            backdrop_mode: "mica".into(),
            lyrics_font_family: "Microsoft YaHei UI".into(),
            lyrics_font_path: None,
            lyrics_font_size: 24.0,
            ui_language: "zh-CN".into(),
            custom_fps: 120,
            immersive_style: "starline".into(),
            close_behavior: "exit".into(),
            minimize_to_tray: false,
            theme_skin: "starline_night".into(),
            design_version: 4,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LyricsWindowSettings {
    pub enabled: bool,
    pub style: String,
    pub lines: String,
    pub font_px: f32,
    pub locked: bool,
    pub width: f64,
    pub height: f64,
    pub x: Option<f64>,
    pub y: Option<f64>,
}

impl Default for LyricsWindowSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            style: "glass".into(),
            lines: "double".into(),
            font_px: 28.0,
            locked: false,
            width: 780.0,
            height: 150.0,
            x: None,
            y: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParametricFilter {
    pub freq_hz: f32,
    pub gain_db: f32,
    pub q: f32,
    /// `"pk"` (peaking) | `"lsc"` (low shelf) | `"hsc"` (high shelf).
    pub kind: String,
}

impl Default for ParametricFilter {
    fn default() -> Self {
        Self {
            freq_hz: 1000.0,
            gain_db: 0.0,
            q: 1.41,
            kind: "pk".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DspSettings {
    pub enabled: bool,
    pub preset: String,
    pub preamp_db: f32,
    /// 10-band graphic EQ gains (dB): 31, 62, 125, 250, 500, 1k, 2k, 4k, 8k, 16k Hz.
    pub bands_db: [f32; 10],
    /// Mid/Side stereo width multiplier (0.5 = narrower, 1.0 = neutral, 1.8 = wide spatial).
    pub spatial_width: f32,
    /// Low-shelf bass boost amount in dB (0.0..=12.0).
    pub bass_boost: f32,
    /// High-shelf vocal/air clarity amount in dB (0.0..=10.0).
    pub clarity: f32,
    /// Display name when loaded from a 3rd-party Equalizer APO / AutoEQ / JSON profile.
    pub imported_name: Option<String>,
    /// Arbitrary parametric filters parsed from a 3rd-party profile.
    pub imported_filters: Vec<ParametricFilter>,
}

impl Default for DspSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            preset: "flat".into(),
            preamp_db: 0.0,
            bands_db: [0.0; 10],
            spatial_width: 1.0,
            bass_boost: 0.0,
            clarity: 0.0,
            imported_name: None,
            imported_filters: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaybackSettings {
    pub lan_first: bool,
    pub replay_gain_enabled: bool,
    pub replay_gain_mode: String,
    pub virtual_spectrum: bool,
    pub dsp: DspSettings,
    #[serde(default)]
    pub output_device: Option<String>,
}

impl Default for PlaybackSettings {
    fn default() -> Self {
        Self {
            lan_first: true,
            replay_gain_enabled: true,
            replay_gain_mode: "track".into(),
            virtual_spectrum: true,
            dsp: DspSettings::default(),
            output_device: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncSettings {
    pub enabled: bool,
    pub url: String,
    pub username: String,
    pub root_path: String,
    pub sync_settings: bool,
    pub sync_user_state: bool,
    pub sync_library_snapshot: bool,
    pub sync_credentials: bool,
    pub last_sync_at: Option<i64>,
    pub remote_etag: Option<String>,
    pub last_error: Option<String>,
}

impl Default for SyncSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            url: String::new(),
            username: String::new(),
            root_path: "sonora".into(),
            sync_settings: true,
            sync_user_state: true,
            sync_library_snapshot: false,
            sync_credentials: false,
            last_sync_at: None,
            remote_etag: None,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScrapeMode {
    #[default]
    MissingOnly,
    ManualOnly,
    OverwriteSelected,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ScrapeFields {
    #[serde(default = "default_true")]
    pub title_artist: bool,
    pub cover: bool,
    pub lyrics: bool,
    pub genre_year: bool,
    pub album_meta: bool,
}
impl Default for ScrapeFields {
    fn default() -> Self {
        Self {
            title_artist: true,
            cover: true,
            lyrics: true,
            genre_year: true,
            album_meta: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ScrapeSources {
    pub qqmusic: bool,
    pub netease: bool,
    pub musicbrainz: bool,
    pub lrclib: bool,
    pub itunes: bool,
    pub acoustid: bool,
}
impl Default for ScrapeSources {
    fn default() -> Self {
        Self {
            qqmusic: true,
            netease: true,
            musicbrainz: true,
            lrclib: true,
            itunes: true,
            acoustid: false,
        }
    }
}

fn default_primary_source() -> String {
    "qqmusic".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ScraperConfig {
    pub enabled: bool,
    pub mode: ScrapeMode,
    pub fields: ScrapeFields,
    pub sources: ScrapeSources,
    #[serde(default = "default_primary_source")]
    pub primary_source: String,
    pub write_back_local: bool,
    pub write_back_nas: bool,
    pub acoustid_client_key: String,
    pub request_timeout_ms: u64,
}
impl Default for ScraperConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: ScrapeMode::MissingOnly,
            fields: ScrapeFields::default(),
            sources: ScrapeSources::default(),
            primary_source: default_primary_source(),
            write_back_local: false,
            write_back_nas: false,
            acoustid_client_key: String::new(),
            request_timeout_ms: 5000,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CacheSettings {
    /// Optional custom cache directory. `None` uses `<data_dir>/cache`.
    pub cache_dir: Option<String>,
    /// Automatically clear disposable cache files when exiting the app.
    pub clear_on_exit: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub schema_version: u32,
    pub appearance: AppearanceSettings,
    pub lyrics_window: LyricsWindowSettings,
    pub playback: PlaybackSettings,
    pub sync: SyncSettings,
    pub scraper: ScraperConfig,
    pub cache: CacheSettings,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppBootstrap {
    pub settings: AppSettings,
    pub providers: Vec<ProviderConfig>,
    pub cloud_channels: Vec<ChannelStatus>,
    pub library_counts: LibraryCounts,
    pub core_label: String,
    pub onboarding_note: String,
    pub audio_output: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelStatus {
    pub channel: CloudChannel,
    pub label: String,
    pub online: bool,
    pub configured: bool,
    pub instance_count: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryCounts {
    pub tracks: i64,
    pub albums: i64,
    pub artists: i64,
    pub playlists: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriverField {
    pub key: String,
    pub label: String,
    pub kind: String,
    pub required: bool,
    pub secret: bool,
    pub default_value: Option<String>,
    pub options: Vec<String>,
    pub help: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriverDescriptor {
    pub subtype: ProviderSubtype,
    pub display_name: String,
    pub category: ProviderCategory,
    pub openlist_reference: String,
    pub auth_modes: Vec<String>,
    pub fields: Vec<DriverField>,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceSelection {
    pub source_id: String,
    pub provider_id: String,
    pub provider_name: String,
    pub category: ProviderCategory,
    pub subtype: ProviderSubtype,
    pub online: bool,
    pub preferred: bool,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToastEvent {
    pub kind: String,
    pub title: String,
    pub message: String,
}

pub fn unix_ms(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn now_ms() -> i64 {
    unix_ms(SystemTime::now())
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub fn is_hires_codec(codec: Option<&str>) -> bool {
    let c = codec.unwrap_or_default().to_ascii_lowercase();
    c.contains("flac") || c.contains("alac") || c.contains("wav") || c.contains("pcm")
}
