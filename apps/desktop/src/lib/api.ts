import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type {
  AlbumSummary,
  AppBootstrap,
  AppSettings,
  ArtistSummary,
  AuthBeginResult,
  AuthCompleteResult,
  AuthPollResult,
  CacheClearResult,
  CacheStatus,
  ChannelStatus,
  DriverDescriptor,
  DspSettings,
  FolderEntry,
  GenreSummary,
  ImportedFontInfo,
  LibraryListResult,
  LyricsDocument,
  LyricsWindowSettings,
  PlaybackState,
  Playlist,
  PlaylistDetail,
  ProviderConfig,
  ProviderSubtype,
  ProviderUpsert,
  QueueItem,
  RemoteDirEntry,
  RemotePreview,
  RepeatMode,
  ScanRequest,
  ScanRun,
  SignalChain,
  SourceSelection,
  SyncProgress,
  SyncSettings,
  SyncState,
  Track,
  TrackDetail,
  ToastEvent,
} from '../types';
import { defaultDemoSettings } from '../data/demo';
import { clamp, humanizeError } from './format';
import { normalizeHex } from './theme';

export type DeepPartial<T> = {
  [K in keyof T]?: T[K] extends object ? DeepPartial<T[K]> : T[K];
};

export interface TrackQuery {
  search?: string | null;
  filter?: string;
  sort?: string;
  descending?: boolean;
  limit?: number;
  offset?: number;
}

export interface BrowseQuery {
  search?: string | null;
  limit?: number;
  offset?: number;
}

export interface AuthBeginInput {
  authMode?: string;
  subtype?: ProviderSubtype;
  config?: Record<string, unknown>;
}

export interface AuthCompleteInput {
  sessionId?: string | null;
  authUrl?: string | null;
  code?: string | null;
  callbackUrl?: string | null;
}

export interface BeginResizeInput {
  direction: 'left' | 'right' | 'bottom' | 'bottom-left' | 'bottom-right' | string;
  width?: number;
  height?: number;
  fontPx?: number;
}

export interface ConnectionTestResult {
  ok: boolean;
  message: string;
}

export type ApiEvent = 'player:state' | 'player:toast' | 'library:changed' | 'scan:progress' | 'sync:progress' | 'lyrics:state' | 'appearance:state' | 'window:visibility' | 'scraper:progress';

export interface SonoraApi {
  runtime: 'tauri' | 'demo';
  bootstrap(): Promise<AppBootstrap>;
  settingsGet(): Promise<AppSettings>;
  settingsUpdate(patch: DeepPartial<AppSettings>): Promise<AppSettings>;

  providersList(): Promise<ProviderConfig[]>;
  providersDescribe(subtype?: ProviderSubtype): Promise<DriverDescriptor[]>;
  providersCreate(input: ProviderUpsert): Promise<ProviderConfig>;
  providersUpdate(id: string, input: ProviderUpsert): Promise<ProviderConfig>;
  providersRemove(id: string): Promise<void>;
  providersSetEnabled(id: string, enabled: boolean): Promise<ProviderConfig>;
  providersCheck(id: string): Promise<ProviderConfig>;
  providersCheckAll(): Promise<ProviderConfig[]>;
  providersSaveSecret(id: string, values: Record<string, string>): Promise<void>;
  providersAuthBegin(providerId: string, input?: AuthBeginInput): Promise<AuthBeginResult>;
  providersAuthPoll(providerId: string, sessionId: string): Promise<AuthPollResult>;
  providersAuthComplete(providerId: string, input?: AuthCompleteInput): Promise<AuthCompleteResult>;
  providersListDirs(providerId: string, remoteKey?: string | null, fromRoot?: boolean): Promise<RemoteDirEntry[]>;
  providersLogout(providerId: string): Promise<void>;
  systemPickFolder(initialPath?: string | null): Promise<string | null>;
  systemOpenUrl(url: string): Promise<void>;

  scanStart(request: ScanRequest): Promise<ScanRun>;
  scanCancel(scanId: string): Promise<ScanRun | void>;
  scanGet(scanId: string): Promise<ScanRun>;
  scanList(providerId?: string | null): Promise<ScanRun[]>;
  scanStartEnabled(): Promise<ScanRun[]>;

  libraryQueryTracks(query: TrackQuery): Promise<LibraryListResult>;
  libraryGetTrack(trackId: string): Promise<TrackDetail>;
  libraryListArtists(query?: BrowseQuery): Promise<ArtistSummary[]>;
  libraryGetArtist(name: string): Promise<{ artist: ArtistSummary | null; albums: AlbumSummary[]; tracks: Track[] }>;
  libraryListAlbums(query?: BrowseQuery): Promise<AlbumSummary[]>;
  libraryGetAlbum(key: string): Promise<{ album: AlbumSummary | null; tracks: Track[] }>;
  libraryListGenres(query?: BrowseQuery): Promise<GenreSummary[]>;
  libraryGetGenre(genre: string): Promise<{ tracks: Track[] }>;
  libraryListFolders(query?: BrowseQuery): Promise<FolderEntry[]>;
  libraryListFolderTracks(path: string): Promise<{ tracks: Track[] }>;
  libraryListRecent(query?: BrowseQuery): Promise<Track[]>;
  libraryListFavorites(query?: BrowseQuery): Promise<Track[]>;
  librarySetFavorite(trackId: string, favorite: boolean): Promise<void>;
  libraryGetLyrics(trackId: string): Promise<LyricsDocument | null>;
  libraryGetArtwork(trackId: string, maxDim?: number): Promise<string | null>;

  playlistsList(): Promise<Playlist[]>;
  playlistsGet(id: string): Promise<PlaylistDetail>;
  playlistsCreate(name: string, description?: string | null): Promise<Playlist>;
  playlistsRename(id: string, name: string): Promise<Playlist>;
  playlistsDelete(id: string): Promise<void>;
  playlistsAddTracks(id: string, trackIds: string[]): Promise<void>;
  playlistsRemoveTracks(id: string, trackIds: string[]): Promise<void>;
  playlistsMoveTrack(id: string, fromIndex: number, toIndex: number, trackId?: string): Promise<void>;

  playerGetState(): Promise<PlaybackState>;
  playerPlay(trackId: string, sourceId?: string | null, queueTrackIds?: string[] | null): Promise<PlaybackState>;
  playerToggle(): Promise<PlaybackState>;
  playerPause(): Promise<PlaybackState>;
  playerResume(): Promise<PlaybackState>;
  playerStop(): Promise<PlaybackState>;
  playerSeekMs(positionMs: number): Promise<PlaybackState>;
  playerNext(): Promise<PlaybackState>;
  playerPrevious(): Promise<PlaybackState>;
  playerSetVolume(volume: number): Promise<PlaybackState>;
  playerSetMuted(muted: boolean): Promise<PlaybackState>;
  playerSetShuffle(shuffle: boolean): Promise<PlaybackState>;
  playerSetRepeat(mode: RepeatMode): Promise<PlaybackState>;
  queueGet(): Promise<QueueItem[]>;
  queueRemove(index: number): Promise<QueueItem[]>;
  queueMove(fromIndex: number, toIndex: number): Promise<QueueItem[]>;
  queueJump(index: number): Promise<PlaybackState>;
  queueAddNext(trackIds: string[]): Promise<QueueItem[]>;
  queueAddEnd(trackIds: string[]): Promise<QueueItem[]>;
  queueClear(): Promise<QueueItem[]>;
  playerGetSources(trackId: string): Promise<SourceSelection[]>;
  playerSwitchSource(trackId: string, sourceId: string): Promise<PlaybackState>;
  playerSetPreferredSource(trackId: string, sourceId: string): Promise<void>;
  playerGetSignalChain(trackId?: string | null): Promise<SignalChain>;
  immersiveSetActive(active: boolean): Promise<void>;

  lyricsWindowSetEnabled(enabled: boolean): Promise<LyricsWindowSettings | void>;
  lyricsWindowGetState(): Promise<LyricsWindowSettings>;
  lyricsWindowSetStyle(style: string): Promise<LyricsWindowSettings | void>;
  lyricsWindowSetLines(lines: 'single' | 'double' | string): Promise<LyricsWindowSettings | void>;
  lyricsWindowAdjustFont(delta: number): Promise<LyricsWindowSettings | void>;
  lyricsWindowSetLocked(locked: boolean): Promise<LyricsWindowSettings | void>;
  lyricsWindowBeginResize(input: BeginResizeInput): Promise<LyricsWindowSettings | void>;
  lyricsWindowUnlock(): Promise<LyricsWindowSettings | void>;

  syncGetState(): Promise<SyncState>;
  syncUpdateConfig(config: SyncSettings): Promise<SyncState>;
  syncTestConnection(config: SyncSettings, password?: string | null): Promise<ConnectionTestResult>;
  syncSetPassphrase(passphrase: string): Promise<void>;
  syncSetWebdavPassword(password: string): Promise<void>;
  syncRun(): Promise<SyncProgress | void>;
  syncCancel(): Promise<void>;
  syncPreviewRemote(): Promise<RemotePreview>;
  syncApplyRemote(previewId?: string | null): Promise<ConnectionTestResult>;

  dspPreset(preset: string): Promise<DspSettings>;
  dspParseProfile(name: string, content: string): Promise<DspSettings>;
  fontsList(): Promise<ImportedFontInfo[]>;
  fontsImport(name: string, dataBase64: string): Promise<ImportedFontInfo>;
  fontsReadBase64(path: string): Promise<string>;
  audioListOutputDevices(): Promise<string[]>;
  cacheGetStatus(): Promise<CacheStatus>;
  cacheClear(): Promise<CacheClearResult>;
  cacheOpenDir(): Promise<void>;
  windowHideToTray(): Promise<void>;
  windowMinimize(): Promise<void>;
  windowToggleMaximize(): Promise<boolean>;
  windowClose(): Promise<void>;
  windowStartDragging(): Promise<void>;

  subscribe<K extends ApiEvent>(
    event: K,
    callback: (payload: K extends 'player:state' ? PlaybackState : K extends 'player:toast' ? ToastEvent : K extends 'scan:progress' ? ScanRun : K extends 'sync:progress' ? SyncProgress : K extends 'lyrics:state' ? LyricsWindowSettings : unknown) => void,
  ): Promise<() => void>;
}

export const isTauriRuntime = (): boolean =>
  typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

function isRecord(value: unknown): value is Record<string, unknown> {
  return Boolean(value) && typeof value === 'object' && !Array.isArray(value);
}

function snakeKey(key: string): string {
  return key.replace(/[A-Z]/g, (m) => `_${m.toLowerCase()}`);
}

function camelKey(key: string): string {
  return key.replace(/_([a-z])/g, (_, c: string) => c.toUpperCase());
}

/** Sends both camelCase and snake_case spellings; Tauri ignores the key it does not declare. */
function withAliases(args: Record<string, unknown>, extra: Record<string, unknown> = {}): Record<string, unknown> {
  const out: Record<string, unknown> = { ...args, ...extra };
  for (const [key, value] of Object.entries(args)) {
    const snake = snakeKey(key);
    const camel = camelKey(key);
    if (!(snake in out)) out[snake] = value;
    if (!(camel in out)) out[camel] = value;
  }
  return out;
}

function unwrap(raw: unknown): unknown {
  if (isRecord(raw)) {
    if (raw.ok === false) {
      const error = raw.error;
      if (isRecord(error)) throw new Error(String(error.message ?? error.code ?? '操作失败'));
      throw new Error(String(raw.message ?? error ?? '操作失败'));
    }
    const keys = Object.keys(raw);
    const envelopeKeys = keys.every((k) => ['ok', 'data', 'result', 'code', 'message', 'error'].includes(k));
    if (envelopeKeys && raw.ok === true && 'data' in raw) return raw.data;
    if (envelopeKeys && raw.ok === true && 'result' in raw) return raw.result;
    if (envelopeKeys && 'data' in raw && keys.length <= 4) return raw.data;
    if (envelopeKeys && 'result' in raw) return raw.result;
  }
  return raw;
}

function asRecord(raw: unknown): Record<string, unknown> {
  const value = unwrap(raw);
  return isRecord(value) ? value : {};
}

function asArray<T>(raw: unknown, keys: string[] = ['items', 'data']): T[] {
  const value = unwrap(raw);
  if (Array.isArray(value)) return value as T[];
  if (isRecord(value)) {
    for (const key of keys) {
      if (Array.isArray(value[key])) return value[key] as T[];
    }
  }
  return [];
}

function normalizeSettings(raw: unknown): AppSettings {
  const value = unwrap(raw);
  const source = isRecord(value) && isRecord(value.settings) ? value.settings : value;
  const base = defaultDemoSettings();
  if (!isRecord(source)) return base;
  const appearance = isRecord(source.appearance) ? source.appearance : {};
  const lyrics = isRecord(source.lyrics_window) ? source.lyrics_window : {};
  const playback = isRecord(source.playback) ? source.playback : {};
  const sync = isRecord(source.sync) ? source.sync : {};
  return {
    schema_version: 1,
    appearance: {
      ...base.appearance,
      ...(appearance as Partial<AppSettings['appearance']>),
      accent_color: normalizeHex(String(appearance.accent_color ?? base.appearance.accent_color)) ?? base.appearance.accent_color,
    },
    lyrics_window: {
      ...base.lyrics_window,
      ...(lyrics as Partial<LyricsWindowSettings>),
      font_px: clamp(Number(lyrics.font_px ?? base.lyrics_window.font_px), 14, 48),
      width: clamp(Number(lyrics.width ?? base.lyrics_window.width), 320, 1800),
      height: clamp(Number(lyrics.height ?? base.lyrics_window.height), 88, 520),
    },
    playback: { ...base.playback, ...(playback as Partial<AppSettings['playback']>) },
    sync: { ...base.sync, ...(sync as Partial<SyncSettings>) },
  };
}

function normalizeLyricsState(raw: unknown): LyricsWindowSettings {
  const value = unwrap(raw);
  let candidate: unknown = value;
  if (isRecord(value)) {
    if (isRecord(value.settings)) candidate = value.settings;
    else if (isRecord(value.lyrics_window)) candidate = value.lyrics_window;
    else if (isRecord(value.state)) candidate = isRecord(value.state.settings) ? value.state.settings : value.state;
  }
  const base = defaultDemoSettings().lyrics_window;
  if (!isRecord(candidate)) return base;
  return {
    ...base,
    ...(candidate as Partial<LyricsWindowSettings>),
    font_px: clamp(Number(candidate.font_px ?? base.font_px), 14, 48),
    width: clamp(Number(candidate.width ?? base.width), 320, 1800),
    height: clamp(Number(candidate.height ?? base.height), 88, 520),
  };
}

function optionalLyricsState(raw: unknown): LyricsWindowSettings | void {
  const value = unwrap(raw);
  if (value == null) return undefined;
  if (isRecord(value) && Object.keys(value).length === 0) return undefined;
  return normalizeLyricsState(value);
}

function normalizeTrackList(raw: unknown): LibraryListResult {
  const value = unwrap(raw);
  if (Array.isArray(value)) return { tracks: value as Track[], total: value.length };
  if (isRecord(value)) {
    const tracks = Array.isArray(value.tracks) ? (value.tracks as Track[]) : Array.isArray(value.items) ? (value.items as Track[]) : [];
    const total = Number(value.total ?? value.total_count ?? tracks.length);
    return { tracks, total: Number.isFinite(total) ? total : tracks.length };
  }
  return { tracks: [], total: 0 };
}

function normalizePlayback(raw: unknown): PlaybackState {
  const value = asRecord(raw);
  const candidate = isRecord(value.state) ? value.state : isRecord(value.player) ? value.player : value;
  return candidate as unknown as PlaybackState;
}

function normalizeSyncState(raw: unknown): SyncState {
  const value = asRecord(raw);
  const settings = normalizeSettings({ sync: isRecord(value.settings) ? value.settings : value.config ?? value }).sync;
  return {
    settings,
    has_passphrase: Boolean(value.has_passphrase ?? value.passphrase_set ?? value.hasPassphrase),
    ...(typeof value.has_webdav_password === 'boolean' || typeof value.hasWebdavPassword === 'boolean'
      ? { has_webdav_password: Boolean(value.has_webdav_password ?? value.hasWebdavPassword) }
      : {}),
    running: Boolean(value.running),
    progress: Number(value.progress ?? 0),
    message: String(value.message ?? value.last_result ?? ''),
    last_result: value.last_result == null ? null : String(value.last_result),
  };
}

function normalizeRemotePreview(raw: unknown): RemotePreview {
  const value = unwrap(raw);
  if (isRecord(value) && isRecord(value.preview)) {
    return normalizeRemotePreview(value.preview);
  }
  if (!isRecord(value)) {
    return { preview_id: null, downloads: 0, uploads: 0, conflicts: 0, items: [] };
  }
  const items = Array.isArray(value.items) ? (value.items as RemotePreview['items']) : [];
  return {
    preview_id: value.preview_id == null ? value.id == null ? null : String(value.id) : String(value.preview_id),
    downloads: Number(value.downloads ?? 0),
    uploads: Number(value.uploads ?? 0),
    conflicts: Number(value.conflicts ?? 0),
    items,
    message: value.message == null ? null : String(value.message),
  };
}

function normalizeResult(raw: unknown): ConnectionTestResult {
  const value = unwrap(raw);
  if (typeof value === 'boolean') return { ok: value, message: value ? '连接成功' : '连接失败' };
  if (isRecord(value)) {
    const ok = Boolean(value.ok ?? value.success ?? true);
    return { ok, message: String(value.message ?? (ok ? '操作完成' : '操作失败')) };
  }
  return { ok: true, message: '操作完成' };
}

class TauriAdapter implements SonoraApi {
  runtime = 'tauri' as const;

  private async call<T>(command: string, args: Record<string, unknown> = {}, extra: Record<string, unknown> = {}): Promise<T> {
    try {
      const raw = await invoke(command, withAliases(args, extra));
      return unwrap(raw) as T;
    } catch (error) {
      throw new Error(humanizeError(error));
    }
  }

  async bootstrap(): Promise<AppBootstrap> {
    const raw = asRecord(await this.call('app_bootstrap'));
    const settings = normalizeSettings(raw);
    const providers = Array.isArray(raw.providers) ? (raw.providers as ProviderConfig[]) : [];
    const cloud_channels = Array.isArray(raw.cloud_channels) ? (raw.cloud_channels as ChannelStatus[]) : [];
    const library_counts = isRecord(raw.library_counts) ? (raw.library_counts as unknown as AppBootstrap['library_counts']) : { tracks: 0, albums: 0, artists: 0, playlists: 0 };
    return {
      settings,
      providers,
      cloud_channels,
      library_counts,
      core_label: String(raw.core_label ?? 'Rust 原生内核 (Symphonia + cpal)'),
      onboarding_note: String(raw.onboarding_note ?? ''),
      audio_output: raw.audio_output == null ? null : String(raw.audio_output),
    };
  }

  async settingsGet(): Promise<AppSettings> {
    return normalizeSettings(await this.call('settings_get'));
  }

  async settingsUpdate(patch: DeepPartial<AppSettings>): Promise<AppSettings> {
    return normalizeSettings(await this.call('settings_update', { patch }, { settings: patch }));
  }

  async providersList(): Promise<ProviderConfig[]> {
    return asArray<ProviderConfig>(await this.call('providers_list'), ['providers', 'items']);
  }

  async providersDescribe(subtype?: ProviderSubtype): Promise<DriverDescriptor[]> {
    const raw = await this.call('providers_describe', { subtype: subtype ?? null });
    if (isRecord(raw) && !Array.isArray(unwrap(raw))) {
      const value = unwrap(raw) as Record<string, unknown>;
      if (Array.isArray(value.descriptors)) return value.descriptors as DriverDescriptor[];
      if (Array.isArray(value.drivers)) return value.drivers as DriverDescriptor[];
    }
    return asArray<DriverDescriptor>(raw, ['descriptors', 'drivers', 'items']);
  }

  async providersCreate(input: ProviderUpsert): Promise<ProviderConfig> {
    return (await this.call('providers_create', { input }, { provider: input, request: input })) as ProviderConfig;
  }

  async providersUpdate(id: string, input: ProviderUpsert): Promise<ProviderConfig> {
    return (await this.call('providers_update', { id, input }, { providerId: id, provider: input, request: input })) as ProviderConfig;
  }

  async providersRemove(id: string): Promise<void> {
    await this.call('providers_remove', { id }, { providerId: id });
  }

  async providersSetEnabled(id: string, enabled: boolean): Promise<ProviderConfig> {
    return (await this.call('providers_set_enabled', { id, enabled }, { providerId: id })) as ProviderConfig;
  }

  async providersCheck(id: string): Promise<ProviderConfig> {
    return (await this.call('providers_check', { id }, { providerId: id })) as ProviderConfig;
  }

  async providersCheckAll(): Promise<ProviderConfig[]> {
    return asArray<ProviderConfig>(await this.call('providers_check_all'), ['providers', 'items']);
  }

  async providersSaveSecret(id: string, values: Record<string, string>): Promise<void> {
    await this.call('providers_save_secret', { providerId: id, values, secrets: { values } }, { id });
  }

  async providersAuthBegin(providerId: string, input: AuthBeginInput = {}): Promise<AuthBeginResult> {
    return (await this.call(
      'providers_auth_begin',
      { providerId, authMode: input.authMode ?? null, subtype: input.subtype ?? null, config: input.config ?? null },
      { id: providerId },
    )) as AuthBeginResult;
  }

  async providersAuthPoll(providerId: string, sessionId: string): Promise<AuthPollResult> {
    return (await this.call(
      'providers_auth_poll',
      { providerId, sessionId },
      { id: providerId },
    )) as AuthPollResult;
  }

  async providersAuthComplete(providerId: string, input: AuthCompleteInput = {}): Promise<AuthCompleteResult> {
    return (await this.call(
      'providers_auth_complete',
      { providerId, sessionId: input.sessionId ?? null, authUrl: input.authUrl ?? null, code: input.code ?? null, callbackUrl: input.callbackUrl ?? null },
      { id: providerId },
    )) as AuthCompleteResult;
  }

  async providersListDirs(providerId: string, remoteKey?: string | null, fromRoot = false): Promise<RemoteDirEntry[]> {
    return asArray<RemoteDirEntry>(
      await this.call(
        'providers_list_dirs',
        { providerId, remoteKey: remoteKey ?? null, fromRoot },
        { id: providerId },
      ),
      ['entries', 'items'],
    );
  }

  async providersLogout(providerId: string): Promise<void> {
    await this.call('providers_logout', { providerId }, { id: providerId });
  }

  async systemPickFolder(initialPath?: string | null): Promise<string | null> {
    const value = await this.call<string | null>('system_pick_folder', { initialPath: initialPath ?? null });
    return typeof value === 'string' && value.trim() ? value : null;
  }

  async systemOpenUrl(url: string): Promise<void> {
    await this.call('system_open_url', { url });
  }

  async scanStart(request: ScanRequest): Promise<ScanRun> {
    return (await this.call(
      'scan_start',
      { request },
      {
        providerId: request.provider_id,
        mode: request.mode,
        folder: request.folder,
        rereadTags: request.reread_tags,
      },
    )) as ScanRun;
  }

  async scanCancel(scanId: string): Promise<ScanRun | void> {
    return (await this.call('scan_cancel', { scanId }, { id: scanId })) as ScanRun | void;
  }

  async scanGet(scanId: string): Promise<ScanRun> {
    return (await this.call('scan_get', { scanId }, { id: scanId })) as ScanRun;
  }

  async scanList(providerId?: string | null): Promise<ScanRun[]> {
    return asArray<ScanRun>(await this.call('scan_list', { providerId: providerId ?? null }, { id: providerId ?? null }), ['runs', 'scans', 'items']);
  }

  async scanStartEnabled(): Promise<ScanRun[]> {
    return asArray<ScanRun>(await this.call('scan_start_enabled'), ['runs', 'scans', 'items']);
  }

  async libraryQueryTracks(query: TrackQuery): Promise<LibraryListResult> {
    return normalizeTrackList(await this.call('library_query_tracks', { query }, { ...query }));
  }

  async libraryGetTrack(trackId: string): Promise<TrackDetail> {
    const raw = await this.call('library_get_track', { trackId }, { id: trackId });
    const value = asRecord(raw);
    return (isRecord(value.track) ? { ...value.track, sources: value.sources ?? [] } : value) as unknown as TrackDetail;
  }

  async libraryListArtists(query: BrowseQuery = {}): Promise<ArtistSummary[]> {
    return asArray<ArtistSummary>(await this.call('library_list_artists', { query }, { ...query }), ['artists', 'items']);
  }

  async libraryGetArtist(name: string): Promise<{ artist: ArtistSummary | null; albums: AlbumSummary[]; tracks: Track[] }> {
    const value = asRecord(await this.call('library_get_artist', { name }, { artist: name }));
    const tracks = Array.isArray(value.tracks) ? (value.tracks as Track[]) : Array.isArray(value) ? (value as Track[]) : [];
    return {
      artist: isRecord(value.artist) ? (value.artist as unknown as ArtistSummary) : null,
      albums: Array.isArray(value.albums) ? (value.albums as AlbumSummary[]) : [],
      tracks,
    };
  }

  async libraryListAlbums(query: BrowseQuery = {}): Promise<AlbumSummary[]> {
    return asArray<AlbumSummary>(await this.call('library_list_albums', { query }, { ...query }), ['albums', 'items']);
  }

  async libraryGetAlbum(key: string): Promise<{ album: AlbumSummary | null; tracks: Track[] }> {
    const value = asRecord(await this.call('library_get_album', { key }, { albumKey: key, album: key }));
    const tracks = Array.isArray(value.tracks) ? (value.tracks as Track[]) : Array.isArray(value) ? (value as Track[]) : [];
    return { album: isRecord(value.album) ? (value.album as unknown as AlbumSummary) : null, tracks };
  }

  async libraryListGenres(query: BrowseQuery = {}): Promise<GenreSummary[]> {
    return asArray<GenreSummary>(await this.call('library_list_genres', { query }, { ...query }), ['genres', 'items']);
  }

  async libraryGetGenre(genre: string): Promise<{ tracks: Track[] }> {
    const value = asRecord(await this.call('library_get_genre', { genre }));
    return { tracks: Array.isArray(value.tracks) ? (value.tracks as Track[]) : Array.isArray(value) ? (value as Track[]) : [] };
  }

  async libraryListFolders(query: BrowseQuery = {}): Promise<FolderEntry[]> {
    return asArray<FolderEntry>(await this.call('library_list_folders', { query }, { ...query }), ['folders', 'items']);
  }

  async libraryListFolderTracks(path: string): Promise<{ tracks: Track[] }> {
    const value = asRecord(await this.call('library_list_folder_tracks', { path }, { folder: path }));
    return { tracks: Array.isArray(value.tracks) ? (value.tracks as Track[]) : Array.isArray(value) ? (value as Track[]) : [] };
  }

  async libraryListRecent(query: BrowseQuery = {}): Promise<Track[]> {
    const value = await this.call('library_list_recent', { query }, { ...query });
    if (Array.isArray(value)) return value as Track[];
    return normalizeTrackList(value).tracks;
  }

  async libraryListFavorites(query: BrowseQuery = {}): Promise<Track[]> {
    const value = await this.call('library_list_favorites', { query }, { ...query });
    if (Array.isArray(value)) return value as Track[];
    return normalizeTrackList(value).tracks;
  }

  async librarySetFavorite(trackId: string, favorite: boolean): Promise<void> {
    await this.call('library_set_favorite', { trackId, favorite }, { id: trackId });
  }

  async libraryGetLyrics(trackId: string): Promise<LyricsDocument | null> {
    const raw = unwrap(await this.call('library_get_lyrics', { trackId }, { id: trackId }));
    if (!isRecord(raw)) return null;
    const lyrics = isRecord(raw.lyrics) ? raw.lyrics : raw;
    if (!Array.isArray(lyrics.lines)) return null;
    return lyrics as unknown as LyricsDocument;
  }

  async libraryGetArtwork(trackId: string, maxDim?: number): Promise<string | null> {
    const raw = await this.call('library_get_artwork', { trackId, maxDim: maxDim ?? 128 }, { id: trackId });
    if (typeof raw === 'string') return raw.startsWith('data:') || raw.startsWith('blob:') || raw.startsWith('http') ? raw : `data:image/jpeg;base64,${raw}`;
    if (isRecord(raw)) {
      for (const key of ['data_url', 'dataUrl', 'url', 'base64']) {
        const value = raw[key];
        if (typeof value === 'string' && value) return key === 'base64' ? `data:image/jpeg;base64,${value}` : value;
      }
    }
    return null;
  }

  async playlistsList(): Promise<Playlist[]> {
    return asArray<Playlist>(await this.call('playlists_list'), ['playlists', 'items']);
  }

  async playlistsGet(id: string): Promise<PlaylistDetail> {
    const value = asRecord(await this.call('playlists_get', { playlistId: id }, { id }));
    const playlist = isRecord(value.playlist) ? (value.playlist as unknown as Playlist) : (value as unknown as Playlist);
    const tracks = Array.isArray(value.tracks) ? (value.tracks as Track[]) : [];
    return { playlist, tracks };
  }

  async playlistsCreate(name: string, description?: string | null): Promise<Playlist> {
    return (await this.call('playlists_create', { name, description: description ?? null })) as Playlist;
  }

  async playlistsRename(id: string, name: string): Promise<Playlist> {
    return (await this.call('playlists_rename', { playlistId: id, name }, { id })) as Playlist;
  }

  async playlistsDelete(id: string): Promise<void> {
    await this.call('playlists_delete', { playlistId: id }, { id });
  }

  async playlistsAddTracks(id: string, trackIds: string[]): Promise<void> {
    await this.call('playlists_add_tracks', { playlistId: id, trackIds, trackId: trackIds[0] ?? null }, { id });
  }

  async playlistsRemoveTracks(id: string, trackIds: string[]): Promise<void> {
    await this.call('playlists_remove_tracks', { playlistId: id, trackIds, trackId: trackIds[0] ?? null }, { id });
  }

  async playlistsMoveTrack(id: string, fromIndex: number, toIndex: number, trackId?: string): Promise<void> {
    await this.call('playlists_move_track', { playlistId: id, fromIndex, toIndex, trackId: trackId ?? null }, { id });
  }

  async playerGetState(): Promise<PlaybackState> {
    return normalizePlayback(await this.call('player_get_state'));
  }

  async playerPlay(trackId: string, sourceId?: string | null, queueTrackIds?: string[] | null): Promise<PlaybackState> {
    if (queueTrackIds && queueTrackIds.length > 0) {
      try {
        await this.call('queue_clear');
        await this.call('queue_add_end', { trackIds: queueTrackIds, trackId: queueTrackIds[0] ?? null });
      } catch {
        // Playback can still proceed if the backend chooses its own queue.
      }
    }
    return normalizePlayback(await this.call('player_play', { trackId, sourceId: sourceId ?? null }, { id: trackId }));
  }

  async playerToggle(): Promise<PlaybackState> {
    return normalizePlayback(await this.call('player_toggle'));
  }

  async playerPause(): Promise<PlaybackState> {
    return normalizePlayback(await this.call('player_pause'));
  }

  async playerResume(): Promise<PlaybackState> {
    return normalizePlayback(await this.call('player_resume'));
  }

  async playerStop(): Promise<PlaybackState> {
    return normalizePlayback(await this.call('player_stop'));
  }

  async playerSeekMs(positionMs: number): Promise<PlaybackState> {
    return normalizePlayback(await this.call('player_seek_ms', { positionMs }, { position: positionMs }));
  }

  async playerNext(): Promise<PlaybackState> {
    return normalizePlayback(await this.call('player_next'));
  }

  async playerPrevious(): Promise<PlaybackState> {
    return normalizePlayback(await this.call('player_previous'));
  }

  async playerSetVolume(volume: number): Promise<PlaybackState> {
    return normalizePlayback(await this.call('player_set_volume', { volume }));
  }

  async playerSetMuted(muted: boolean): Promise<PlaybackState> {
    return normalizePlayback(await this.call('player_set_muted', { muted }));
  }

  async playerSetShuffle(shuffle: boolean): Promise<PlaybackState> {
    return normalizePlayback(await this.call('player_set_shuffle', { shuffle }));
  }

  async playerSetRepeat(mode: RepeatMode): Promise<PlaybackState> {
    return normalizePlayback(await this.call('player_set_repeat', { mode }));
  }

  async queueGet(): Promise<QueueItem[]> {
    return asArray<QueueItem>(await this.call('queue_get'), ['queue', 'items']);
  }

  private async queueResult(command: string, args: Record<string, unknown>): Promise<QueueItem[]> {
    const raw = await this.call(command, args);
    // Several commands return the player snapshot; queue_get is the source of truth.
    if (Array.isArray(raw)) return raw as QueueItem[];
    return this.queueGet();
  }

  async queueRemove(index: number): Promise<QueueItem[]> {
    return this.queueResult('queue_remove', { index });
  }

  async queueMove(fromIndex: number, toIndex: number): Promise<QueueItem[]> {
    return this.queueResult('queue_move', { fromIndex, toIndex });
  }

  async queueJump(index: number): Promise<PlaybackState> {
    return normalizePlayback(await this.call('queue_jump', { index }));
  }

  async queueAddNext(trackIds: string[]): Promise<QueueItem[]> {
    return this.queueResult('queue_add_next', { trackIds, trackId: trackIds[0] ?? null });
  }

  async queueAddEnd(trackIds: string[]): Promise<QueueItem[]> {
    return this.queueResult('queue_add_end', { trackIds, trackId: trackIds[0] ?? null });
  }

  async queueClear(): Promise<QueueItem[]> {
    return this.queueResult('queue_clear', {});
  }

  async playerGetSources(trackId: string): Promise<SourceSelection[]> {
    return asArray<SourceSelection>(await this.call('player_get_sources', { trackId }, { id: trackId }), ['sources', 'items']);
  }

  async playerSwitchSource(trackId: string, sourceId: string): Promise<PlaybackState> {
    return normalizePlayback(await this.call('player_switch_source', { trackId, sourceId }));
  }

  async playerSetPreferredSource(trackId: string, sourceId: string): Promise<void> {
    await this.call('player_set_preferred_source', { trackId, sourceId });
  }

  async playerGetSignalChain(trackId?: string | null): Promise<SignalChain> {
    const value = asRecord(await this.call('player_get_signal_chain', { trackId: trackId ?? null }, { id: trackId ?? null }));
    return (isRecord(value.chain) ? value.chain : value) as unknown as SignalChain;
  }

  async immersiveSetActive(active: boolean): Promise<void> {
    await this.call('immersive_set_active', { active });
  }

  async lyricsWindowSetEnabled(enabled: boolean): Promise<LyricsWindowSettings | void> {
    return optionalLyricsState(await this.call('lyrics_window_set_enabled', { enabled }));
  }

  async lyricsWindowGetState(): Promise<LyricsWindowSettings> {
    return normalizeLyricsState(await this.call('lyrics_window_get_state'));
  }

  async lyricsWindowSetStyle(style: string): Promise<LyricsWindowSettings | void> {
    return optionalLyricsState(await this.call('lyrics_window_set_style', { style }));
  }

  async lyricsWindowSetLines(lines: string): Promise<LyricsWindowSettings | void> {
    return optionalLyricsState(await this.call('lyrics_window_set_lines', { lines }));
  }

  async lyricsWindowAdjustFont(delta: number): Promise<LyricsWindowSettings | void> {
    return optionalLyricsState(await this.call('lyrics_window_adjust_font', { delta }));
  }

  async lyricsWindowSetLocked(locked: boolean): Promise<LyricsWindowSettings | void> {
    return optionalLyricsState(await this.call('lyrics_window_set_locked', { locked }));
  }

  async lyricsWindowBeginResize(input: BeginResizeInput): Promise<LyricsWindowSettings | void> {
    return optionalLyricsState(await this.call('lyrics_window_begin_resize', { ...input }));
  }

  async lyricsWindowUnlock(): Promise<LyricsWindowSettings | void> {
    return optionalLyricsState(await this.call('lyrics_window_unlock'));
  }

  async syncGetState(): Promise<SyncState> {
    return normalizeSyncState(await this.call('sync_get_state'));
  }

  async syncUpdateConfig(config: SyncSettings): Promise<SyncState> {
    return normalizeSyncState(await this.call('sync_update_config', { config }, { settings: config }));
  }

  async syncTestConnection(config: SyncSettings, password?: string | null): Promise<ConnectionTestResult> {
    return normalizeResult(await this.call('sync_test_connection', { config, password: password ?? null }, { settings: config }));
  }

  async syncSetPassphrase(passphrase: string): Promise<void> {
    await this.call('sync_set_passphrase', { passphrase });
  }

  async syncSetWebdavPassword(password: string): Promise<void> {
    await this.call('sync_set_webdav_password', { password });
  }

  async syncRun(): Promise<SyncProgress | void> {
    return (await this.call('sync_run')) as SyncProgress | void;
  }

  async syncCancel(): Promise<void> {
    await this.call('sync_cancel');
  }

  async syncPreviewRemote(): Promise<RemotePreview> {
    return normalizeRemotePreview(await this.call('sync_preview_remote'));
  }

  async syncApplyRemote(previewId?: string | null): Promise<ConnectionTestResult> {
    return normalizeResult(await this.call('sync_apply_remote', { previewId: previewId ?? null }));
  }

  async dspPreset(preset: string): Promise<DspSettings> {
    return (await this.call('dsp_preset', { preset })) as DspSettings;
  }

  async dspParseProfile(name: string, content: string): Promise<DspSettings> {
    return (await this.call('dsp_parse_profile', { name, content })) as DspSettings;
  }

  async fontsList(): Promise<ImportedFontInfo[]> {
    return ((await this.call('fonts_list')) as ImportedFontInfo[]) ?? [];
  }

  async fontsImport(name: string, dataBase64: string): Promise<ImportedFontInfo> {
    return (await this.call('fonts_import', { name, dataBase64 })) as ImportedFontInfo;
  }

  async fontsReadBase64(path: string): Promise<string> {
    return ((await this.call('fonts_read_base64', { path })) as string) ?? '';
  }

  async audioListOutputDevices(): Promise<string[]> {
    const res = await this.call<string[]>('audio_list_output_devices');
    return Array.isArray(res) ? res : [];
  }

  async cacheGetStatus(): Promise<CacheStatus> {
    return (await this.call('cache_get_status')) as CacheStatus;
  }

  async cacheClear(): Promise<CacheClearResult> {
    return (await this.call('cache_clear')) as CacheClearResult;
  }

  async cacheOpenDir(): Promise<void> {
    await this.call('cache_open_dir');
  }

  async windowHideToTray(): Promise<void> {
    await this.call('window_hide_to_tray');
  }

  async windowMinimize(): Promise<void> {
    await this.call('window_minimize');
  }

  async windowToggleMaximize(): Promise<boolean> {
    return Boolean(await this.call<boolean>('window_toggle_maximize'));
  }

  async windowClose(): Promise<void> {
    await this.call('window_close');
  }

  async windowStartDragging(): Promise<void> {
    await this.call('window_start_dragging');
  }

  async subscribe<K extends ApiEvent>(
    event: K,
    callback: (payload: K extends 'player:state' ? PlaybackState : K extends 'player:toast' ? ToastEvent : K extends 'scan:progress' ? ScanRun : K extends 'sync:progress' ? SyncProgress : K extends 'lyrics:state' ? LyricsWindowSettings : unknown) => void,
  ): Promise<() => void> {
    const handle = (message: { payload: unknown }) => {
      let payload: unknown = message.payload;
      if (isRecord(payload) && 'payload' in payload && Object.keys(payload).length === 1) payload = payload.payload;
      if (event === 'player:state') payload = normalizePlayback(payload);
      if (event === 'lyrics:state') payload = normalizeLyricsState(payload);
      (callback as (value: unknown) => void)(payload);
    };
    if (event === 'lyrics:state') {
      // Current backend emits `lyrics:settings`; keep `lyrics:state` as an alias.
      const unlistenPrimary = await listen<unknown>('lyrics:state', handle);
      const unlistenBackend = await listen<unknown>('lyrics:settings', handle);
      return () => {
        unlistenPrimary();
        unlistenBackend();
      };
    }
    return listen<unknown>(event, handle);
  }
}

let singleton: SonoraApi | null = null;

function createLazyDemoApi(): SonoraApi {
  let instancePromise: Promise<SonoraApi> | null = null;
  const load = (): Promise<SonoraApi> => {
    if (!instancePromise) {
      instancePromise = import('./demoApi').then((mod) => new mod.DemoAdapter());
    }
    return instancePromise;
  };
  return new Proxy({ runtime: 'demo' as const } as SonoraApi, {
    get(_target, prop) {
      if (prop === 'runtime') return 'demo';
      if (prop === 'then') return undefined;
      return (...args: unknown[]) =>
        load().then((adapter) => {
          const fn = (adapter as unknown as Record<PropertyKey, unknown>)[prop];
          if (typeof fn === 'function') {
            return (fn as (...a: unknown[]) => unknown).apply(adapter, args);
          }
          return fn;
        });
    },
  });
}

export function getApi(): SonoraApi {
  if (!singleton) {
    singleton = isTauriRuntime() ? new TauriAdapter() : createLazyDemoApi();
  }
  return singleton;
}

export const api: SonoraApi = getApi();
