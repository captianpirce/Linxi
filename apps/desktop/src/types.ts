// Domain contracts mirrored from crates/core-model. Field names intentionally stay in
// snake_case because that is how the Rust commands serialise them over IPC.

export type ThemeMode = 'light' | 'dark';

export type AccentPreset =
  | 'hyperblue'
  | 'xiaomi_orange'
  | 'emerald'
  | 'twilight_purple'
  | 'sakura_pink'
  | 'minimal_ink';

export type LibraryView = 'list' | 'grid';
export type LibraryFilter = 'all' | 'hires' | 'multi_source';

export type ProviderCategory = 'local' | 'nas' | 'cloud';

export type ProviderSubtype =
  | 'local'
  | 'smb'
  | 'smb_mounted'
  | 'webdav_nas'
  | 'pan115'
  | 'quark'
  | 'tianyi'
  | 'pan123'
  | 'mobile_cloud'
  | 'google_drive'
  | 'webdav_cloud';

export type CloudChannel =
  | 'pan115'
  | 'quark'
  | 'tianyi'
  | 'pan123'
  | 'mobile_cloud'
  | 'google_drive'
  | 'webdav';

export type OnlineState =
  | 'unknown'
  | 'online'
  | 'offline'
  | 'degraded'
  | 'auth_required'
  | 'disabled';

export interface ProviderConfig {
  id: string;
  category: ProviderCategory;
  subtype: ProviderSubtype;
  display_name: string;
  config: Record<string, unknown>;
  enabled: boolean;
  online_state: OnlineState;
  last_check_at: number | null;
  last_error_code: string | null;
  priority: number;
  has_credentials: boolean;
  committed_scan_gen: number;
}

export interface SecretInput {
  credential_ref?: string | null;
  values: Record<string, string>;
}

export interface ProviderUpsert {
  id?: string | null;
  category: ProviderCategory;
  subtype: ProviderSubtype;
  display_name: string;
  config: Record<string, unknown>;
  enabled: boolean;
  priority: number;
  secrets?: SecretInput | null;
}

export interface DriverField {
  key: string;
  label: string;
  kind: string;
  required: boolean;
  secret: boolean;
  default_value: string | null;
  options: string[];
  help: string;
}

export interface DriverDescriptor {
  subtype: ProviderSubtype;
  display_name: string;
  category: ProviderCategory;
  openlist_reference: string;
  auth_modes: string[];
  fields: DriverField[];
  capabilities: string[];
}

export interface ChannelStatus {
  channel: CloudChannel;
  label: string;
  online: boolean;
  configured: boolean;
  instance_count: number;
}

export interface LibraryCounts {
  tracks: number;
  albums: number;
  artists: number;
  playlists: number;
}

export type PerformanceMode = 'eco' | 'balanced' | 'smooth' | 'custom';
export type ImmersiveStyle =
  | 'starline'
  | 'constellation'
  | 'editorial'
  | 'vinyl'
  | 'prism'
  | 'minimal';
export type ThemeSkin =
  | 'starline_night'
  | 'antigravity_prism'
  | 'ink_scroll'
  | 'sakura_orbit'
  | 'abyss_biolum'
  | 'mono_architect'
  | 'amber_vinyl'
  | 'jade_mist';
export type TrackSortField =
  | 'title'
  | 'added'
  | 'artist'
  | 'album'
  | 'duration'
  | 'last_played'
  | 'play_count';

export interface AppearanceSettings {
  theme: ThemeMode | string;
  accent_preset: string;
  accent_color: string;
  library_view: LibraryView | string;
  open_immersive: boolean;
  glass_effect?: boolean;
  performance_mode?: PerformanceMode | string;
  cover_ambient?: boolean;
  lyrics_font_family?: string;
  lyrics_font_path?: string | null;
  lyrics_font_size?: number;
  ui_language?: string;
  custom_fps?: number;
  immersive_style?: ImmersiveStyle | string;
  close_behavior?: 'exit' | 'tray' | string;
  minimize_to_tray?: boolean;
  theme_skin?: ThemeSkin | string;
  design_version?: number;
}

export interface ParametricFilter {
  freq_hz: number;
  gain_db: number;
  q: number;
  kind: string;
}

export interface DspSettings {
  enabled: boolean;
  preset: string;
  preamp_db: number;
  bands_db: number[];
  spatial_width: number;
  bass_boost: number;
  clarity: number;
  imported_name: string | null;
  imported_filters: ParametricFilter[];
}

export interface ImportedFontInfo {
  name: string;
  path: string;
}

export type LyricsWindowStyle =
  | 'glass'
  | 'aurora'
  | 'pure'
  | 'neon'
  | 'vinyl'
  | 'island'
  | 'gradient';

export interface LyricsWindowSettings {
  enabled: boolean;
  style: LyricsWindowStyle | string;
  lines: 'single' | 'double' | string;
  font_px: number;
  locked: boolean;
  width: number;
  height: number;
  x: number | null;
  y: number | null;
}

export interface PlaybackSettings {
  lan_first: boolean;
  replay_gain_enabled: boolean;
  replay_gain_mode: 'track' | 'album' | string;
  virtual_spectrum: boolean;
  dsp?: DspSettings;
  output_device?: string | null;
}

export interface SyncSettings {
  enabled: boolean;
  url: string;
  username: string;
  root_path: string;
  sync_settings: boolean;
  sync_user_state: boolean;
  sync_library_snapshot: boolean;
  sync_credentials: boolean;
  last_sync_at: number | null;
  remote_etag: string | null;
  last_error: string | null;
}

export interface CacheSettings {
  cache_dir: string | null;
  clear_on_exit: boolean;
}

export interface CacheStatus {
  effective_dir: string;
  default_dir: string;
  custom_dir: string | null;
  clear_on_exit: boolean;
  total_bytes: number;
  thumb_bytes: number;
  webview_bytes: number;
  file_count: number;
  restart_required_for_webview: boolean;
}

export interface CacheClearResult {
  freed_bytes: number;
  removed_files: number;
  skipped_locked: number;
  remaining_bytes: number;
}

export interface AppSettings {
  schema_version: number;
  appearance: AppearanceSettings;
  lyrics_window: LyricsWindowSettings;
  playback: PlaybackSettings;
  sync: SyncSettings;
  scraper?: ScraperConfig;
  cache?: CacheSettings;
}

export type ScrapeMode = 'missing_only' | 'manual_only' | 'overwrite_selected';
export interface ScrapeFields {
  title_artist?: boolean;
  cover: boolean;
  lyrics: boolean;
  genre_year: boolean;
  album_meta: boolean;
}
export interface ManualTrackTagsInput {
  title?: string | null;
  artists?: string[] | null;
  album?: string | null;
  album_artist?: string | null;
  genre?: string | null;
  year?: number | null;
  disc_no?: number | null;
  track_no?: number | null;
  lyrics?: string | null;
  cover_base64?: string | null;
  cover_mime?: string | null;
  cover_url?: string | null;
  write_back_file: boolean;
}
export interface ScrapeSources {
  qqmusic?: boolean;
  netease?: boolean;
  musicbrainz: boolean;
  lrclib: boolean;
  itunes: boolean;
  acoustid: boolean;
}
export interface ScraperConfig {
  enabled: boolean;
  mode: ScrapeMode | string;
  fields: ScrapeFields;
  sources: ScrapeSources;
  primary_source?: string;
  write_back_local?: boolean;
  write_back_nas?: boolean;
  acoustid_client_key: string;
  request_timeout_ms: number;
}
export interface ScrapeCandidate {
  source: string;
  song_id: string;
  title: string;
  artists: string[];
  album: string | null;
  album_artist: string | null;
  year: number | null;
  genre: string | null;
  duration_ms: number;
  cover_url: string | null;
  lyrics: string | null;
  lyrics_synced: boolean;
  score: number;
}
export interface ScrapeApplyResult {
  track_id: string;
  applied_db: string[];
  applied_file: string[];
  file_write_skipped_reason: string | null;
  file_write_error: string | null;
}
export interface BatchScrapeProgress {
  done: number;
  total: number;
  succeeded: number;
  skipped: number;
  failed: number;
  current_title: string;
  finished: boolean;
  cancelled: boolean;
}
export interface BatchScrapeSummary {
  total: number;
  succeeded: number;
  skipped: number;
  failed: number;
  cancelled: boolean;
  file_written: number;
  file_skipped: number;
}

export interface AppBootstrap {
  settings: AppSettings;
  providers: ProviderConfig[];
  cloud_channels: ChannelStatus[];
  library_counts: LibraryCounts;
  core_label: string;
  onboarding_note: string;
  audio_output: string | null;
}

export interface Track {
  id: string;
  title: string;
  artists: string[];
  album: string | null;
  album_artist: string | null;
  genre: string | null;
  year: number | null;
  duration_ms: number;
  has_embedded_cover: boolean;
  has_embedded_lrc: boolean;
  has_sidecar_lrc: boolean;
  favorite: boolean;
  last_played_at: number | null;
  play_count: number;
  preferred_source_id: string | null;
  source_count: number;
  best_codec: string | null;
  best_sample_rate: number | null;
  best_bit_depth: number | null;
  best_bitrate: number | null;
  multi_source: boolean;
  hires: boolean;
  cover_key: string | null;
}

export interface TrackSource {
  id: string;
  track_id: string;
  provider_id: string;
  provider_name: string;
  category: ProviderCategory;
  subtype: ProviderSubtype;
  remote_key: string;
  remote_path: string;
  file_size: number;
  mtime_ms: number | null;
  etag: string | null;
  codec: string | null;
  sample_rate: number | null;
  bit_depth: number | null;
  bitrate: number | null;
  channels: number | null;
  replay_gain_track_db: number | null;
  replay_gain_track_peak: number | null;
  replay_gain_album_db: number | null;
  replay_gain_album_peak: number | null;
  duration_ms: number | null;
  has_embedded_cover: boolean;
  has_embedded_lrc: boolean;
  online: boolean;
  is_preferred: boolean;
  preferred_reason: string | null;
}

export interface TrackDetail extends Track {
  sources: TrackSource[];
}

export interface Playlist {
  id: string;
  name: string;
  description: string | null;
  revision: number;
  track_count: number;
  created_at: number;
  updated_at: number;
}

export interface ArtistSummary {
  id: string;
  name: string;
  track_count: number;
  album_count: number;
  cover_track_id?: string | null;
}

export interface AlbumSummary {
  key: string;
  album: string;
  album_artist: string | null;
  year: number | null;
  track_count: number;
  cover_track_id: string | null;
}

export interface GenreSummary {
  genre: string;
  track_count: number;
}

export interface FolderEntry {
  name: string;
  path: string;
  is_dir: boolean;
  track_count: number;
}

export interface LyricWord {
  time_ms: number;
  text: string;
}

export interface LyricsLine {
  time_ms: number;
  text: string;
  translation?: string | null;
  words: LyricWord[];
}

export interface LyricsDocument {
  track_id: string;
  origin: string;
  synced: boolean;
  lines: LyricsLine[];
  raw: string;
}

export interface ScanRequest {
  provider_id: string;
  mode: 'incremental' | 'folder' | 'full';
  folder: string | null;
  reread_tags: boolean;
}

export interface ScanRun {
  id: string;
  provider_id: string;
  mode: string;
  folder: string | null;
  generation: number;
  state: string;
  listed: number;
  changed: number;
  skipped: number;
  started_at: number;
  finished_at: number | null;
  error_code: string | null;
  error_message: string | null;
}

export interface SignalChain {
  source_kind: string;
  source_label: string;
  source_spec: string;
  decoder: string;
  replay_gain_enabled: boolean;
  replay_gain_mode: string;
  replay_gain_db: number | null;
  replay_gain_peak: number | null;
  replay_gain_applied_db: number | null;
  output_device: string;
  output_sample_rate: number | null;
  output_bit_depth: number | null;
  output_format: string;
  output_channels: number | null;
  estimated_latency_ms: number | null;
  active_codec: string | null;
  active_sample_rate: number | null;
  active_bit_depth: number | null;
}

export type PlaybackStatus = 'stopped' | 'loading' | 'playing' | 'paused' | 'error';
export type RepeatMode = 'off' | 'all' | 'one';

export interface PlaybackState {
  status: PlaybackStatus;
  track_id: string | null;
  source_id: string | null;
  title: string | null;
  artists: string[];
  duration_ms: number;
  position_ms: number;
  buffering: boolean;
  volume: number;
  muted: boolean;
  shuffle: boolean;
  repeat: RepeatMode;
  queue_index: number | null;
  error: string | null;
  chain: SignalChain;
  revision: number;
}

export interface QueueItem {
  index: number;
  track_id: string;
  source_id: string | null;
  title: string;
  artists: string[];
  duration_ms: number;
  source_label: string | null;
}

export interface SourceSelection {
  source_id: string;
  provider_id: string;
  provider_name: string;
  category: ProviderCategory;
  subtype: ProviderSubtype;
  online: boolean;
  preferred: boolean;
  reason: string;
}

export interface ToastEvent {
  kind: 'info' | 'success' | 'warning' | 'error' | string;
  title: string;
  message: string;
}

export interface AuthBeginResult {
  session_id?: string | null;
  auth_url?: string | null;
  qr_payload?: string | null;
  qr_image?: string | null;
  instruction?: string | null;
  state?: string | null;
  expires_in?: number | null;
}

export interface AuthPollResult {
  status: 'waiting' | 'scanned' | 'confirmed' | 'expired' | 'cancelled' | string;
  ok: boolean;
  provider?: ProviderConfig | null;
  message?: string | null;
}

export interface RemoteDirEntry {
  remote_key: string;
  remote_path: string;
  name: string;
  is_dir: boolean;
  size?: number | null;
  modified_ms?: number | null;
}

export interface AuthCompleteResult {
  ok?: boolean;
  provider?: ProviderConfig | null;
  message?: string | null;
}

export interface SyncState {
  settings: SyncSettings;
  has_passphrase: boolean;
  has_webdav_password?: boolean;
  running: boolean;
  progress: number;
  message: string;
  last_result: string | null;
}

export interface SyncProgress {
  state?: string;
  phase?: string;
  message?: string;
  current?: number;
  total?: number;
  percent?: number;
  done?: boolean;
  error?: string | null;
}

export interface RemotePreviewItem {
  kind: 'download' | 'upload' | 'conflict' | string;
  label: string;
  detail?: string;
}

export interface RemotePreview {
  preview_id?: string | null;
  downloads: number;
  uploads: number;
  conflicts: number;
  items: RemotePreviewItem[];
  message?: string | null;
}

export interface PlaylistDetail {
  playlist: Playlist;
  tracks: Track[];
}

export interface LibraryListResult {
  tracks: Track[];
  total: number;
}

export interface SearchResults {
  query: string;
  tracks: Track[];
  albums: AlbumSummary[];
  artists: ArtistSummary[];
}

export type Route =
  | { name: 'library' }
  | { name: 'folders' }
  | { name: 'folder'; path: string; label: string }
  | { name: 'albums' }
  | { name: 'album'; key: string }
  | { name: 'genres' }
  | { name: 'genre'; genre: string }
  | { name: 'artists' }
  | { name: 'artist'; artist: string }
  | { name: 'recent' }
  | { name: 'favorites' }
  | { name: 'playlists' }
  | { name: 'playlist'; id: string }
  | { name: 'search'; query: string }
  | { name: 'settings'; section?: SettingsSection };

export type SettingsSection =
  | 'appearance'
  | 'lyrics'
  | 'dsp'
  | 'scraper'
  | 'providers'
  | 'scan-sync'
  | 'playback';

export type PopoverId = 'theme' | 'source' | 'chain' | 'queue' | null;
