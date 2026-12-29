import type { DeepPartial } from '../lib/api';
import type {
  AlbumSummary,
  AppBootstrap,
  AppSettings,
  ArtistSummary,
  AuthBeginResult,
  AuthCompleteResult,
  BatchScrapeProgress,
  ChannelStatus,
  CloudChannel,
  DriverDescriptor,
  FolderEntry,
  GenreSummary,
  LibraryCounts,
  LyricsDocument,
  LyricsWindowSettings,
  PlaybackState,
  Playlist,
  PlaylistDetail,
  ProviderConfig,
  ProviderSubtype,
  ProviderUpsert,
  QueueItem,
  RemotePreview,
  RepeatMode,
  Route,
  ScanRequest,
  ScanRun,
  SearchResults,
  SettingsSection,
  SignalChain,
  SourceSelection,
  SyncProgress,
  SyncSettings,
  SyncState,
  ToastEvent,
  Track,
  TrackSortField,
} from '../types';

import { defaultDemoSettings } from '../data/demo';
import { clamp } from '../lib/format';
import { normalizeHex } from '../lib/theme';

export interface ToastItem extends ToastEvent {
  id: string;
}

export interface PlaylistPickerState {
  trackIds: string[];
  label?: string;
}

export interface ProviderModalState {
  providerId?: string;
  subtype?: ProviderSubtype;
}

export interface ConfirmDialogState {
  title: string;
  message: string;
  confirmLabel?: string;
  danger?: boolean;
  onConfirm: () => Promise<void> | void;
}

export const defaultSettings = defaultDemoSettings();

export const EMPTY_CHAIN: SignalChain = {
  source_kind: '—',
  source_label: '等待播放',
  source_spec: '—',
  decoder: 'Rust 原生内核 (Symphonia + cpal)',
  replay_gain_enabled: true,
  replay_gain_mode: 'track',
  replay_gain_db: null,
  replay_gain_peak: null,
  replay_gain_applied_db: null,
  output_device: '未打开',
  output_sample_rate: null,
  output_bit_depth: null,
  output_format: '—',
  output_channels: null,
  estimated_latency_ms: null,
  active_codec: null,
  active_sample_rate: null,
  active_bit_depth: null,
};

export const EMPTY_PLAYER: PlaybackState = {
  status: 'stopped',
  track_id: null,
  source_id: null,
  title: null,
  artists: [],
  duration_ms: 0,
  position_ms: 0,
  buffering: false,
  volume: 0.78,
  muted: false,
  shuffle: false,
  repeat: 'off',
  queue_index: null,
  error: null,
  chain: EMPTY_CHAIN,
  revision: 0,
};

export const HOME_ROUTE: Route = { name: 'library' };

export function routeKey(route: Route): string {
  switch (route.name) {
    case 'album':
      return `album:${route.key}`;
    case 'artist':
      return `artist:${route.artist}`;
    case 'genre':
      return `genre:${route.genre}`;
    case 'folder':
      return `folder:${route.path}`;
    case 'playlist':
      return `playlist:${route.id}`;
    case 'search':
      return `search:${route.query}`;
    case 'settings':
      return `settings:${route.section ?? ''}`;
    default:
      return route.name;
  }
}

export function sameRoute(a: Route, b: Route): boolean {
  return routeKey(a) === routeKey(b);
}

export function routeKeyOf(route: Route): string {
  return routeKey(route);
}

export function mergeSettings(base: AppSettings, patch: DeepPartial<AppSettings>): AppSettings {
  const appearance = { ...base.appearance, ...(patch.appearance ?? {}) } as AppSettings['appearance'];
  const lyrics = { ...base.lyrics_window, ...(patch.lyrics_window ?? {}) } as LyricsWindowSettings;
  return {
    schema_version: 1,
    appearance: {
      ...appearance,
      accent_color: normalizeHex(String(appearance.accent_color ?? '')) ?? base.appearance.accent_color,
      library_view: appearance.library_view === 'grid' ? 'grid' : 'list',
      theme: appearance.theme === 'dark' ? 'dark' : 'light',
      custom_fps: clamp(Number(appearance.custom_fps) || 120, 15, 240),
    },
    lyrics_window: {
      ...lyrics,
      font_px: clamp(Number(lyrics.font_px) || base.lyrics_window.font_px, 14, 48),
      width: clamp(Number(lyrics.width) || base.lyrics_window.width, 320, 1800),
      height: clamp(Number(lyrics.height) || base.lyrics_window.height, 88, 520),
      lines: lyrics.lines === 'single' ? 'single' : 'double',
    },
    playback: {
      ...base.playback,
      ...(patch.playback ?? {}),
      dsp: patch.playback?.dsp
        ? ({ ...(base.playback.dsp ?? {}), ...patch.playback.dsp } as AppSettings['playback']['dsp'])
        : base.playback.dsp,
    },
    sync: { ...base.sync, ...(patch.sync ?? {}) },
    scraper: patch.scraper
      ? ({
          ...(base.scraper ?? {}),
          ...patch.scraper,
          fields: { ...(base.scraper?.fields ?? {}), ...(patch.scraper.fields ?? {}) },
          sources: { ...(base.scraper?.sources ?? {}), ...(patch.scraper.sources ?? {}) },
        } as AppSettings['scraper'])
      : base.scraper,
    cache: patch.cache
      ? {
          cache_dir:
            'cache_dir' in patch.cache
              ? (patch.cache.cache_dir ?? null)
              : (base.cache?.cache_dir ?? null),
          clear_on_exit: patch.cache.clear_on_exit ?? base.cache?.clear_on_exit ?? false,
        }
      : (base.cache ?? { cache_dir: null, clear_on_exit: false }),
  };
}

export function validPlayer(value: PlaybackState | null | undefined): value is PlaybackState {
  return Boolean(value && typeof value.status === 'string' && typeof value.revision === 'number' && Array.isArray(value.artists));
}

let routeSequence = 0;
let lyricsSequence = 0;
let toastSequence = 0;
let initPromise: Promise<void> | null = null;
let settingsSaveSeq = 0;
let settingsSaveTail: Promise<void> = Promise.resolve();
let libraryPageLoading = false;
export const LIBRARY_PAGE_SIZE = 300;

export interface StoreHelpers {
  notify: (kind: ToastEvent['kind'], title: string, message: string) => void;
  commitPlayer: (result: PlaybackState) => Promise<PlaybackState>;
  runPlayerAction: (label: string, action: () => Promise<PlaybackState>) => Promise<void>;
  syncLyricsState: (next: LyricsWindowSettings) => void;
  refreshAfterLibraryEvent: () => void;
}

export interface AppStore {
  ready: boolean;
  initializing: boolean;
  bootError: string | null;
  runtime: 'tauri' | 'demo';
  bootstrap: AppBootstrap | null;
  settings: AppSettings;
  providers: ProviderConfig[];
  descriptors: DriverDescriptor[];
  cloudChannels: ChannelStatus[];
  counts: LibraryCounts;

  tracks: Track[];
  trackTotal: number;
  trackHasMore: boolean;
  loadingMoreTracks: boolean;
  loading: boolean;
  albums: AlbumSummary[];
  artists: ArtistSummary[];
  genres: GenreSummary[];
  folders: FolderEntry[];
  playlists: Playlist[];
  albumDetail: { album: AlbumSummary | null; tracks: Track[] } | null;
  artistDetail: { artist: ArtistSummary | null; albums: AlbumSummary[]; tracks: Track[] } | null;
  genreDetail: { genre: string; tracks: Track[] } | null;
  folderDetail: { path: string; label: string; tracks: Track[] } | null;
  recentTracks: Track[];
  favoriteTracks: Track[];
  playlistDetail: PlaylistDetail | null;
  searchResults: SearchResults | null;

  route: Route;
  history: Route[];
  historyIndex: number;
  drawerOpen: boolean;
  searchInput: string;
  libraryFilter: 'all' | 'hires' | 'multi_source';
  librarySort: TrackSortField;
  libraryDesc: boolean;

  player: PlaybackState;
  queue: QueueItem[];
  playerSources: SourceSelection[];
  lyrics: LyricsDocument | null;
  lyricsLoading: boolean;
  lyricsWindow: LyricsWindowSettings;
  immersiveOpen: boolean;

  scanRun: ScanRun | null;
  scanning: boolean;
  sync: SyncState | null;
  syncPreview: RemotePreview | null;

  providerModal: ProviderModalState | null;
  folderPicker: { providerId: string } | null;
  playlistPicker: PlaylistPickerState | null;
  confirmDialog: ConfirmDialogState | null;
  toasts: ToastItem[];
  sleepTimerMode: 'off' | 'minutes' | 'track_end';
  sleepTimerEndsAt: number | null;
  sleepTimerRemainingSec: number;
  commandPaletteOpen: boolean;
  shortcutsModalOpen: boolean;
  trackInfoId: string | null;
  scrapeTrackId: string | null;
  batchScrapeProgress: BatchScrapeProgress | null;

  init: () => Promise<void>;
  pushToast: (kind: ToastEvent['kind'], title: string, message: string) => void;
  dismissToast: (id: string) => void;
  navigate: (route: Route, options?: { replace?: boolean }) => void;
  back: () => void;
  forward: () => void;
  setDrawerOpen: (open: boolean) => void;
  setSearchInput: (value: string) => void;
  submitSearch: () => void;
  clearSearch: () => void;
  gotoSection: (section: SettingsSection) => void;
  loadRouteData: (route: Route, silent?: boolean) => Promise<void>;
  loadMoreLibraryTracks: () => Promise<void>;
  refreshRouteData: () => Promise<void>;
  refreshPlaylists: () => Promise<Playlist[]>;
  refreshProviderData: () => Promise<void>;
  setLibraryFilter: (filter: 'all' | 'hires' | 'multi_source') => void;
  setLibrarySort: (sort: TrackSortField, descending?: boolean) => void;
  toggleLibrarySortDir: () => void;
  setLibraryView: (view: 'list' | 'grid') => Promise<void>;
  setTheme: (theme: 'light' | 'dark') => Promise<void>;
  setThemeSkin: (skinId: string) => Promise<void>;
  setAccentPreset: (presetId: string) => Promise<void>;
  setCustomAccent: (color: string) => Promise<void>;
  settingsUpdate: (patch: DeepPartial<AppSettings>) => Promise<void>;
  settingsPreview: (patch: DeepPartial<AppSettings>) => Promise<void>;
  updateLyricsWindow: (patch: Partial<LyricsWindowSettings>) => Promise<void>;
  toggleFavorite: (trackId: string, desired?: boolean) => Promise<void>;
  createPlaylist: (name: string, description?: string | null, open?: boolean) => Promise<Playlist>;
  renamePlaylist: (id: string, name: string) => Promise<void>;
  deletePlaylist: (id: string) => Promise<void>;
  addTracksToPlaylist: (playlistId: string, trackIds: string[]) => Promise<void>;
  removeTracksFromPlaylist: (playlistId: string, trackIds: string[]) => Promise<void>;
  movePlaylistTrack: (playlistId: string, fromIndex: number, toIndex: number, trackId?: string) => Promise<void>;

  playTrack: (trackId: string, contextIds?: string[]) => Promise<void>;
  togglePlay: () => Promise<void>;
  pausePlayback: () => Promise<void>;
  resumePlayback: () => Promise<void>;
  stopPlayback: () => Promise<void>;
  nextTrack: () => Promise<void>;
  previousTrack: () => Promise<void>;
  seekMs: (positionMs: number) => Promise<void>;
  seekBy: (deltaMs: number) => Promise<void>;
  setVolume: (volume: number) => Promise<void>;
  toggleMuted: () => Promise<void>;
  toggleShuffle: () => Promise<void>;
  cycleRepeat: () => Promise<void>;
  refreshQueue: () => Promise<void>;
  queueRemove: (index: number) => Promise<void>;
  queueMove: (fromIndex: number, toIndex: number) => Promise<void>;
  queueJump: (index: number) => Promise<void>;
  queueClear: () => Promise<void>;
  queueAddNext: (trackIds: string[]) => Promise<void>;
  queueAddEnd: (trackIds: string[]) => Promise<void>;
  refreshPlayerSources: (trackId?: string) => Promise<void>;
  switchSource: (trackId: string, sourceId: string, remember: boolean) => Promise<void>;
  refreshChain: (trackId?: string | null) => Promise<void>;
  setImmersive: (active: boolean) => Promise<void>;
  loadLyrics: (trackId?: string | null) => Promise<void>;

  startScan: (request: ScanRequest) => Promise<void>;
  cancelScan: () => Promise<void>;
  startScanEnabled: () => Promise<void>;
  refreshSyncState: () => Promise<void>;
  saveSyncConfig: (config: SyncSettings) => Promise<SyncState | null>;
  setSyncPassphrase: (passphrase: string) => Promise<boolean>;
  setSyncWebdavPassword: (password: string) => Promise<boolean>;
  testSyncConnection: (config: SyncSettings, password?: string | null) => Promise<{ ok: boolean; message: string }>;
  runSync: () => Promise<void>;
  cancelSync: () => Promise<void>;
  previewRemote: () => Promise<RemotePreview | null>;
  applyRemote: (previewId?: string | null) => Promise<void>;

  openProviderModal: (state: ProviderModalState) => void;
  closeProviderModal: () => void;
  openFolderPicker: (providerId: string) => void;
  closeFolderPicker: () => void;
  saveProvider: (id: string | null, input: ProviderUpsert) => Promise<ProviderConfig>;
  saveProviderSecret: (id: string, values: Record<string, string>) => Promise<void>;
  beginProviderAuth: (id: string, authMode: string, config?: Record<string, unknown>) => Promise<AuthBeginResult>;
  completeProviderAuth: (id: string, sessionId?: string | null, authUrl?: string | null, code?: string | null) => Promise<AuthCompleteResult>;
  logoutProvider: (id: string) => Promise<void>;
  toggleProviderEnabled: (id: string, enabled: boolean) => Promise<void>;
  checkProvider: (id: string) => Promise<void>;
  checkAllProviders: () => Promise<void>;
  removeProvider: (id: string) => Promise<void>;
  openPlaylistPicker: (state: PlaylistPickerState) => void;
  closePlaylistPicker: () => void;
  requestConfirm: (dialog: ConfirmDialogState) => void;
  closeConfirm: () => void;
  setSleepTimerMinutes: (minutes: number) => void;
  setSleepTimerTrackEnd: () => void;
  cancelSleepTimer: (silent?: boolean) => void;
  setCommandPaletteOpen: (open: boolean) => void;
  setShortcutsModalOpen: (open: boolean) => void;
  openTrackInfo: (trackId: string) => void;
  closeTrackInfo: () => void;
  openScrapeModal: (trackId: string) => void;
  closeScrapeModal: () => void;
  startBatchScrape: (trackIds: string[], writeBackFile?: boolean) => Promise<void>;
  cancelBatchScrape: () => Promise<void>;
}

let seekLockUntil = 0;
let seekLockTarget: number | null = null;
let sleepIntervalId: number | null = null;
let sleepBaseVolume: number | null = null;


export type StoreSet = (
  partial: Partial<AppStore> | ((state: AppStore) => Partial<AppStore>),
) => void;
export type StoreGet = () => AppStore;
