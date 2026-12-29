import {
  albumsFromTracks,
  artistsFromTracks,
  buildLyrics,
  createDemoData,
  defaultDemoSettings,
  genresFromTracks,
  type DemoData,
} from '../data/demo';
import {
  CLOUD_CHANNEL_LABEL,
  CLOUD_CHANNEL_ORDER,
  clamp,
  formatQuality,
} from './format';
import { paletteFor } from './covers';
import { normalizeHex } from './theme';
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
  CloudChannel,
  DriverDescriptor,
  DspSettings,
  FolderEntry,
  GenreSummary,
  ImportedFontInfo,
  LibraryListResult,
  LyricsDocument,
  LyricsWindowSettings,
  OnlineState,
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
  ToastEvent,
  Track,
  TrackDetail,
  TrackSource,
} from '../types';
import type { AuthBeginInput, AuthCompleteInput, ApiEvent, BeginResizeInput, BrowseQuery, ConnectionTestResult, DeepPartial, SonoraApi, TrackQuery } from './api';

const LS_SETTINGS = 'sonora.demo.settings.v2';
const AUDIO_CORE = 'Rust 原生内核 (Symphonia + cpal)';
const now = () => Date.now();

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

function clone<T>(value: T): T {
  return structuredClone(value);
}

function channelForSubtype(subtype: ProviderSubtype): CloudChannel | null {
  switch (subtype) {
    case 'pan115':
      return 'pan115';
    case 'quark':
      return 'quark';
    case 'tianyi':
      return 'tianyi';
    case 'pan123':
      return 'pan123';
    case 'mobile_cloud':
      return 'mobile_cloud';
    case 'google_drive':
      return 'google_drive';
    case 'webdav_cloud':
      return 'webdav';
    default:
      return null;
  }
}

function normalizeDemoSettings(raw: unknown): AppSettings {
  const base = defaultDemoSettings();
  if (!raw || typeof raw !== 'object') return base;
  const r = raw as Partial<AppSettings>;
  const appearance = { ...base.appearance, ...(r.appearance ?? {}) };
  const accentColor = normalizeHex(String(appearance.accent_color ?? '')) ?? base.appearance.accent_color;
  const lyrics = { ...base.lyrics_window, ...(r.lyrics_window ?? {}) };
  return {
    schema_version: 1,
    appearance: { ...appearance, accent_color: accentColor },
    lyrics_window: {
      ...lyrics,
      font_px: clamp(Number(lyrics.font_px) || 28, 14, 48),
      width: clamp(Number(lyrics.width) || 780, 320, 1800),
      height: clamp(Number(lyrics.height) || 150, 88, 520),
    },
    playback: { ...base.playback, ...(r.playback ?? {}) },
    sync: { ...base.sync, ...(r.sync ?? {}) },
    cache: { ...(base.cache ?? { cache_dir: null, clear_on_exit: false }), ...(r.cache ?? {}) },
  };
}

function isOnline(state: OnlineState): boolean {
  return state === 'online';
}

type Timer = ReturnType<typeof setInterval>;

interface ActiveScan {
  run: ScanRun;
  timer: Timer | null;
  step: number;
  totalSteps: number;
}

interface PendingScan {
  run: ScanRun;
  request: ScanRequest;
}

/**
 * Rich browser-only data adapter. It deliberately lives behind the same SonoraApi
 * surface as the Tauri IPC adapter so that the UI can be reviewed without a compiled
 * backend. It never opens files, sockets, NAS shares or cloud accounts.
 */
export class DemoAdapter implements SonoraApi {
  runtime = 'demo' as const;
  private readonly data: DemoData;
  private readonly listeners = new Map<ApiEvent, Set<(payload: unknown) => void>>();
  private readonly savedSecrets = new Map<string, Record<string, string>>();
  private player: PlaybackState;
  private queue: QueueItem[] = [];
  private readonly currentSources = new Map<string, string>();
  private lastTick = performance.now();
  private readonly playbackTimer: Timer;
  private scanRuns: ScanRun[] = [];
  private activeScan: ActiveScan | null = null;
  private pendingScans: PendingScan[] = [];
  private scanCounter = 0;
  private idCounter = 0;
  private sync: SyncState;
  private syncTimer: Timer | null = null;
  private lastPreview: RemotePreview | null = null;
  private readonly handleStorage = (event: StorageEvent) => this.onStorage(event);

  constructor() {
    this.data = createDemoData();
    let rawSaved: unknown = null;
    try {
      const text = window.localStorage.getItem(LS_SETTINGS);
      if (text) rawSaved = JSON.parse(text);
    } catch {
      rawSaved = null;
    }
    this.data.settings = normalizeDemoSettings(rawSaved);
    const firstTrack = this.data.tracks[0];
    const firstSource = this.defaultSourceFor(firstTrack);
    this.currentSources.set(firstTrack.id, firstSource.id);
    this.queue = this.data.tracks.map((track, index) => this.makeQueueItem(track, index));
    this.player = {
      status: 'playing',
      track_id: firstTrack.id,
      source_id: firstSource.id,
      title: firstTrack.title,
      artists: [...firstTrack.artists],
      duration_ms: firstTrack.duration_ms,
      position_ms: 42_000,
      buffering: false,
      volume: 0.78,
      muted: false,
      shuffle: false,
      repeat: 'off',
      queue_index: 0,
      error: null,
      chain: this.buildChain(firstTrack, firstSource),
      revision: 1,
    };
    this.sync = {
      settings: clone(this.data.settings.sync),
      has_passphrase: false,
      has_webdav_password: false,
      running: false,
      progress: 0,
      message: '尚未同步',
      last_result: null,
    };
    this.playbackTimer = setInterval(() => this.tick(), 200);
    if (typeof window !== 'undefined') {
      window.addEventListener('storage', this.handleStorage);
    }
  }

  // ── Events & small helpers ───────────────────────────────────────────────

  private emit<K extends ApiEvent>(event: K, payload: unknown): void {
    const entries = this.listeners.get(event);
    if (!entries) return;
    for (const listener of [...entries]) {
      try {
        listener(clone(payload));
      } catch (error) {
        console.error(`[sonora demo] listener for ${event} failed`, error);
      }
    }
  }

  async subscribe<K extends ApiEvent>(
    event: K,
    callback: (payload: K extends 'player:state' ? PlaybackState : K extends 'player:toast' ? ToastEvent : K extends 'scan:progress' ? ScanRun : K extends 'sync:progress' ? SyncProgress : K extends 'lyrics:state' ? LyricsWindowSettings : unknown) => void,
  ): Promise<() => void> {
    const set = this.listeners.get(event) ?? new Set<(payload: unknown) => void>();
    set.add(callback as (payload: unknown) => void);
    this.listeners.set(event, set);
    return () => {
      set.delete(callback as (payload: unknown) => void);
    };
  }

  private toast(kind: 'info' | 'success' | 'warning' | 'error', title: string, message: string): void {
    this.emit('player:toast', { kind, title, message } satisfies ToastEvent);
  }

  private nextId(prefix: string): string {
    this.idCounter += 1;
    return `${prefix}-${Date.now().toString(36)}-${this.idCounter}`;
  }

  private persistSettings(): void {
    try {
      window.localStorage.setItem(LS_SETTINGS, JSON.stringify(this.data.settings));
    } catch {
      // Private browsing can reject storage; the in-memory demo still works.
    }
  }

  private onStorage(event: StorageEvent): void {
    if (event.key !== LS_SETTINGS) return;
    try {
      const next = normalizeDemoSettings(event.newValue ? JSON.parse(event.newValue) : null);
      this.data.settings = next;
      this.sync.settings = clone(next.sync);
      this.refreshChainFromSettings();
      this.emit('lyrics:state', this.data.settings.lyrics_window);
      this.emit('player:state', this.player);
    } catch {
      // Ignore malformed storage updates.
    }
  }

  private emitLyricsState(): void {
    this.emit('lyrics:state', this.data.settings.lyrics_window);
  }

  private track(trackId: string): Track {
    const found = this.data.tracks.find((t) => t.id === trackId);
    if (!found) throw new Error(`找不到曲目 ${trackId}`);
    return found;
  }

  private defaultSourceFor(track: Track): TrackSource {
    const sources = this.data.sources[track.id] ?? [];
    if (sources.length === 0) throw new Error(`曲目 ${track.id} 没有可用的音源`);
    const chosenId = this.currentSources.get(track.id) ?? track.preferred_source_id;
    return sources.find((s) => s.id === chosenId) ?? sources.find((s) => s.online && s.is_preferred) ?? sources.find((s) => s.online) ?? sources[0];
  }

  private sourceFor(trackId: string, sourceId?: string | null): TrackSource {
    const track = this.track(trackId);
    const sources = this.data.sources[trackId] ?? [];
    const chosen = sources.find((s) => s.id === sourceId) ?? this.defaultSourceFor(track);
    if (!chosen) throw new Error('找不到指定的音源');
    return chosen;
  }

  private buildChain(track: Track, source: TrackSource): SignalChain {
    const playback = this.data.settings.playback;
    const gainMode = playback.replay_gain_mode === 'album' ? 'album' : 'track';
    const rawGain = gainMode === 'album' ? source.replay_gain_album_db : source.replay_gain_track_db;
    const rawPeak = gainMode === 'album' ? source.replay_gain_album_peak : source.replay_gain_track_peak;
    const applied = playback.replay_gain_enabled && rawGain != null ? Math.min(rawGain, -0.05) : null;
    const rate = source.sample_rate ?? 48000;
    const depth = source.bit_depth ?? 24;
    const channels = source.channels ?? 2;
    return {
      source_kind: source.category,
      source_label: `${source.provider_name} · ${source.codec ?? 'AUDIO'} ${depth}bit/${Math.round(rate / 1000)}kHz`,
      source_spec: source.remote_path,
      decoder: AUDIO_CORE,
      replay_gain_enabled: playback.replay_gain_enabled,
      replay_gain_mode: gainMode,
      replay_gain_db: rawGain,
      replay_gain_peak: rawPeak,
      replay_gain_applied_db: applied,
      output_device: '扬声器 · 系统默认输出（演示）',
      output_sample_rate: rate,
      output_bit_depth: depth,
      output_format: `${source.codec ?? 'PCM'} → f32 · ${channels}ch`,
      output_channels: channels,
      estimated_latency_ms: source.category === 'cloud' ? 86.4 : source.category === 'nas' ? 19.8 : 12.4,
      active_codec: source.codec,
      active_sample_rate: rate,
      active_bit_depth: depth,
    };
  }

  private refreshChainFromSettings(): void {
    if (!this.player.track_id) return;
    try {
      const track = this.track(this.player.track_id);
      const source = this.sourceFor(track.id, this.player.source_id);
      const chain = this.buildChain(track, source);
      if (JSON.stringify(chain) !== JSON.stringify(this.player.chain)) {
        this.player = { ...this.player, chain, revision: this.player.revision + 1 };
      }
    } catch {
      // Leave the existing chain if the queue/track changed underneath it.
    }
  }

  private makeQueueItem(track: Track, index: number, sourceId?: string | null): QueueItem {
    const source = this.sourceFor(track.id, sourceId ?? this.currentSources.get(track.id));
    return {
      index,
      track_id: track.id,
      source_id: source.id,
      title: track.title,
      artists: [...track.artists],
      duration_ms: track.duration_ms,
      source_label: source.provider_name,
    };
  }

  private reindexQueue(): void {
    this.queue = this.queue.map((item, index) => ({ ...item, index }));
    if (this.player.queue_index != null && this.player.queue_index < this.queue.length) {
      const nextIndex = this.queue.findIndex((item) => item.track_id === this.player.track_id);
      this.player = { ...this.player, queue_index: nextIndex < 0 ? null : nextIndex };
    }
  }

  private emitPlayer(): void {
    this.emit('player:state', this.player);
  }

  // ── Bootstrap & settings ─────────────────────────────────────────────────

  private channelStatuses(): ChannelStatus[] {
    return CLOUD_CHANNEL_ORDER.map((channel) => {
      const instances = this.data.providers.filter(
        (p) => p.category === 'cloud' && channelForSubtype(p.subtype) === channel,
      );
      return {
        channel,
        label: CLOUD_CHANNEL_LABEL[channel],
        online: instances.some((p) => p.enabled && isOnline(p.online_state)),
        configured: instances.length > 0,
        instance_count: instances.length,
      };
    });
  }

  private counts() {
    return {
      tracks: this.data.tracks.length,
      albums: new Set(this.data.tracks.map((t) => t.album ?? '未知专辑')).size,
      artists: new Set(this.data.tracks.flatMap((t) => t.artists)).size,
      playlists: this.data.playlists.length,
    };
  }

  async bootstrap(): Promise<AppBootstrap> {
    return {
      settings: clone(this.data.settings),
      providers: clone(this.data.providers),
      cloud_channels: this.channelStatuses(),
      library_counts: this.counts(),
      core_label: AUDIO_CORE,
      onboarding_note: '浏览器演示适配器：界面与交互使用内置示例库，不连接真实文件、NAS 或网盘。',
      audio_output: '扬声器 · 系统默认输出（演示）',
    };
  }

  async settingsGet(): Promise<AppSettings> {
    return clone(this.data.settings);
  }

  async settingsUpdate(patch: DeepPartial<AppSettings>): Promise<AppSettings> {
    const current = this.data.settings;
    const next: AppSettings = {
      schema_version: 1,
      appearance: { ...current.appearance, ...(patch.appearance ?? {}) } as AppSettings['appearance'],
      lyrics_window: {
        ...current.lyrics_window,
        ...(patch.lyrics_window ?? {}),
        font_px: clamp(Number(patch.lyrics_window?.font_px ?? current.lyrics_window.font_px), 14, 48),
        width: clamp(Number(patch.lyrics_window?.width ?? current.lyrics_window.width), 320, 1800),
        height: clamp(Number(patch.lyrics_window?.height ?? current.lyrics_window.height), 88, 520),
      },
      playback: { ...current.playback, ...(patch.playback ?? {}) },
      sync: { ...current.sync, ...(patch.sync ?? {}) },
      cache: {
        ...(current.cache ?? { cache_dir: null, clear_on_exit: false }),
        ...(patch.cache ?? {}),
      },
    };
    next.appearance.accent_color = normalizeHex(String(next.appearance.accent_color)) ?? '#2f7cf6';
    if (next.appearance.library_view !== 'grid') next.appearance.library_view = 'list';
    if (!['light', 'dark'].includes(next.appearance.theme)) next.appearance.theme = 'light';
    this.data.settings = next;
    this.persistSettings();
    this.refreshChainFromSettings();
    this.sync = { ...this.sync, settings: clone(next.sync) };
    if (patch.lyrics_window) this.emitLyricsState();
    if (patch.playback) this.emitPlayer();
    return clone(next);
  }

  // ── Providers ────────────────────────────────────────────────────────────

  async providersList(): Promise<ProviderConfig[]> {
    return clone(this.data.providers);
  }

  async providersDescribe(subtype?: ProviderSubtype): Promise<DriverDescriptor[]> {
    return clone(this.data.descriptors.filter((d) => !subtype || d.subtype === subtype));
  }

  private describe(subtype: ProviderSubtype): DriverDescriptor {
    const descriptor = this.data.descriptors.find((d) => d.subtype === subtype);
    if (!descriptor) throw new Error(`未知音源类型：${subtype}`);
    return descriptor;
  }

  private validateProvider(input: ProviderUpsert, existing?: ProviderConfig): void {
    const descriptor = this.describe(input.subtype);
    if (!input.display_name.trim()) throw new Error('请填写音源显示名称');
    for (const field of descriptor.fields) {
      if (!field.required) continue;
      const secretValue = input.secrets?.values?.[field.key];
      const existingSecret = field.secret && existing?.has_credentials && !input.secrets?.values;
      const value = field.secret ? secretValue || (existingSecret ? '••••••' : '') : input.config[field.key];
      if (value === undefined || value === null || String(value).trim() === '') {
        throw new Error(`请填写「${field.label}」`);
      }
    }
    if ((input.subtype === 'smb' || input.subtype === 'webdav_nas' || input.subtype === 'webdav_cloud') && input.config.url != null) {
      const url = String(input.config.url);
      if (url && !/^https?:\/\//i.test(url)) throw new Error('WebDAV 地址需要以 http:// 或 https:// 开头');
    }
  }

  async providersCreate(input: ProviderUpsert): Promise<ProviderConfig> {
    this.validateProvider(input);
    const descriptor = this.describe(input.subtype);
    const id = this.nextId('provider');
    const secretValues = Object.fromEntries(Object.entries(input.secrets?.values ?? {}).filter(([, v]) => v.trim() !== ''));
    if (Object.keys(secretValues).length > 0) this.savedSecrets.set(id, secretValues);
    const hasLocalAuth = input.category === 'local' || descriptor.auth_modes.includes('local');
    const config = { ...clone(input.config) };
    if (!config.auth_mode && !hasLocalAuth) config.auth_mode = descriptor.auth_modes[0] ?? 'password';
    const needsAuth = !hasLocalAuth && !descriptor.auth_modes.includes('password') && !descriptor.auth_modes.includes('basic');
    const hasCredentials = hasLocalAuth || Object.keys(secretValues).length > 0;
    const onlineState: OnlineState = !input.enabled ? 'disabled' : needsAuth && !hasCredentials ? 'auth_required' : hasCredentials ? 'unknown' : 'auth_required';
    const provider: ProviderConfig = {
      id,
      category: input.category,
      subtype: input.subtype,
      display_name: input.display_name.trim(),
      config,
      enabled: input.enabled,
      online_state: onlineState,
      last_check_at: null,
      last_error_code: onlineState === 'auth_required' ? 'auth_required' : null,
      priority: input.priority,
      has_credentials: hasCredentials,
      committed_scan_gen: 0,
    };
    this.data.providers.push(provider);
    return clone(provider);
  }

  async providersUpdate(id: string, input: ProviderUpsert): Promise<ProviderConfig> {
    const existing = this.data.providers.find((p) => p.id === id);
    if (!existing) throw new Error('音源不存在');
    this.validateProvider(input, existing);
    const descriptor = this.describe(input.subtype);
    const secretValues = Object.fromEntries(Object.entries(input.secrets?.values ?? {}).filter(([, v]) => v.trim() !== ''));
    let secretChanged = false;
    if (Object.keys(secretValues).length > 0) {
      this.savedSecrets.set(id, { ...(this.savedSecrets.get(id) ?? {}), ...secretValues });
      secretChanged = true;
    }
    const config = { ...clone(input.config) };
    const hasLocalAuth = input.category === 'local' || descriptor.auth_modes.includes('local');
    if (!config.auth_mode && !hasLocalAuth) config.auth_mode = (existing.config.auth_mode as string | undefined) ?? descriptor.auth_modes[0] ?? 'password';
    const hasCredentials = existing.has_credentials || hasLocalAuth || secretChanged;
    const onlineState: OnlineState = !input.enabled ? 'disabled' : existing.online_state === 'auth_required' && !secretChanged ? 'auth_required' : 'unknown';
    existing.category = input.category;
    existing.subtype = input.subtype;
    existing.display_name = input.display_name.trim();
    existing.config = config;
    existing.enabled = input.enabled;
    existing.priority = input.priority;
    existing.has_credentials = hasCredentials;
    existing.online_state = onlineState;
    existing.last_error_code = hasCredentials ? null : 'auth_required';
    return clone(existing);
  }

  async providersRemove(id: string): Promise<void> {
    const provider = this.data.providers.find((p) => p.id === id);
    if (!provider) return;
    if (provider.category === 'local') throw new Error('本地音乐为内置通道，可停用但不能删除');
    this.data.providers = this.data.providers.filter((p) => p.id !== id);
    this.savedSecrets.delete(id);
  }

  async providersSetEnabled(id: string, enabled: boolean): Promise<ProviderConfig> {
    const provider = this.data.providers.find((p) => p.id === id);
    if (!provider) throw new Error('音源不存在');
    provider.enabled = enabled;
    if (!enabled) {
      provider.online_state = 'disabled';
      provider.last_error_code = null;
    } else if (!provider.has_credentials) {
      provider.online_state = 'auth_required';
      provider.last_error_code = 'auth_required';
    } else {
      provider.online_state = provider.category === 'local' ? 'online' : 'unknown';
      provider.last_error_code = null;
    }
    return clone(provider);
  }

  async providersCheck(id: string): Promise<ProviderConfig> {
    const provider = this.data.providers.find((p) => p.id === id);
    if (!provider) throw new Error('音源不存在');
    await delay(360);
    provider.last_check_at = now();
    if (!provider.enabled) {
      provider.online_state = 'disabled';
      provider.last_error_code = null;
    } else if (!provider.has_credentials) {
      provider.online_state = 'auth_required';
      provider.last_error_code = 'auth_required';
    } else if (String(provider.config.host ?? '') === '0.0.0.0') {
      provider.online_state = 'offline';
      provider.last_error_code = 'unreachable';
    } else {
      provider.online_state = 'online';
      provider.last_error_code = null;
    }
    return clone(provider);
  }

  async providersCheckAll(): Promise<ProviderConfig[]> {
    const targets = this.data.providers.filter((p) => p.enabled);
    for (const provider of targets) {
      await delay(180);
      await this.providersCheck(provider.id);
    }
    this.data.providers.forEach((p) => {
      if (!p.enabled) p.online_state = 'disabled';
    });
    return clone(this.data.providers);
  }

  async providersSaveSecret(id: string, values: Record<string, string>): Promise<void> {
    const provider = this.data.providers.find((p) => p.id === id);
    if (!provider) throw new Error('音源不存在');
    const cleaned = Object.fromEntries(Object.entries(values).filter(([, value]) => value.trim() !== ''));
    if (Object.keys(cleaned).length === 0) throw new Error('请至少填写一项凭证');
    this.savedSecrets.set(id, { ...(this.savedSecrets.get(id) ?? {}), ...cleaned });
    provider.has_credentials = true;
    if (provider.enabled) {
      provider.online_state = 'unknown';
      provider.last_error_code = null;
    }
  }

  async providersAuthBegin(providerId: string, input: AuthBeginInput = {}): Promise<AuthBeginResult> {
    const provider = this.data.providers.find((p) => p.id === providerId);
    const subtype = input.subtype ?? provider?.subtype;
    if (!subtype) throw new Error('缺少音源类型');
    const descriptor = this.describe(subtype);
    const authMode = input.authMode ?? String(provider?.config.auth_mode ?? descriptor.auth_modes[0] ?? 'password');
    if (provider) {
      provider.config.auth_mode = authMode;
    }
    if (authMode === 'qr_login') {
      return {
        session_id: this.nextId('auth'),
        qr_payload: `sonora://demo-auth/${subtype}/${Date.now()}`,
        instruction: '这是演示授权：点击「我已完成授权」即可模拟扫码成功，不会连接真实服务。',
        state: 'pending',
        expires_in: 180,
      };
    }
    if (authMode === 'oauth') {
      return {
        session_id: this.nextId('auth'),
        auth_url: `https://example.invalid/oauth/authorize?client_id=sonora-demo&response_type=code&state=${encodeURIComponent(this.nextId('state'))}`,
        instruction: '演示授权地址仅作占位。点击「我已完成授权」模拟回调成功。',
        state: 'pending',
        expires_in: 300,
      };
    }
    return {
      session_id: null,
      instruction: authMode === 'cookie' ? '请填写 Cookie 会话凭证并保存。' : '请填写账号与密码后保存，再执行连通性检测。',
      state: 'manual',
    };
  }

  async providersAuthComplete(providerId: string, input: AuthCompleteInput = {}): Promise<AuthCompleteResult> {
    const provider = this.data.providers.find((p) => p.id === providerId);
    if (!provider) throw new Error('请先保存音源配置，再进行授权');
    await delay(450);
    if (this.savedSecrets.has(providerId)) {
      const token = `demo-token-${input.sessionId ?? Date.now()}`;
      this.savedSecrets.set(providerId, { ...(this.savedSecrets.get(providerId) ?? {}), access_token: token });
    } else {
      this.savedSecrets.set(providerId, { access_token: `demo-token-${input.sessionId ?? Date.now()}` });
    }
    provider.has_credentials = true;
    provider.online_state = provider.enabled ? 'online' : 'disabled';
    provider.last_check_at = now();
    provider.last_error_code = null;
    return { ok: true, provider: clone(provider), message: '授权成功 · 演示会话已建立' };
  }

  async providersAuthPoll(_providerId: string, _sessionId: string): Promise<AuthPollResult> {
    return { status: 'waiting', ok: false, provider: null, message: '演示模式下请点击「我已完成授权」模拟确认' };
  }

  async providersListDirs(_providerId: string, remoteKey?: string | null, _fromRoot = false): Promise<RemoteDirEntry[]> {
    const base = (remoteKey ?? '').replace(/^\/+|\/+$/g, '');
    if (base) return [];
    return [
      { remote_key: 'Music', remote_path: '/Music', name: 'Music', is_dir: true },
      { remote_key: 'FLAC', remote_path: '/FLAC', name: 'FLAC', is_dir: true },
      { remote_key: '演唱会', remote_path: '/演唱会', name: '演唱会', is_dir: true },
    ];
  }

  async systemPickFolder(_initialPath?: string | null): Promise<string | null> {
    return 'Z:\\Music';
  }

  async systemOpenUrl(url: string): Promise<void> {
    if (typeof window !== 'undefined' && /^https?:\/\//i.test(url)) {
      window.open(url, '_blank', 'noopener,noreferrer');
    }
  }

  async providersLogout(providerId: string): Promise<void> {
    const provider = this.data.providers.find((p) => p.id === providerId);
    if (!provider) throw new Error('音源不存在');
    this.savedSecrets.delete(providerId);
    provider.has_credentials = false;
    provider.online_state = provider.enabled ? 'auth_required' : 'disabled';
    provider.last_check_at = now();
    provider.last_error_code = provider.enabled ? 'auth_required' : null;
  }

  // ── Scanning ─────────────────────────────────────────────────────────────

  private newScanRun(request: ScanRequest): ScanRun {
    this.scanCounter += 1;
    const provider = this.data.providers.find((p) => p.id === request.provider_id);
    return {
      id: `scan-demo-${this.scanCounter}`,
      provider_id: request.provider_id,
      mode: request.mode,
      folder: request.folder,
      generation: (provider?.committed_scan_gen ?? 0) + 1,
      state: 'queued',
      listed: 0,
      changed: 0,
      skipped: 0,
      started_at: now(),
      finished_at: null,
      error_code: null,
      error_message: null,
    };
  }

  private validateScanRequest(request: ScanRequest): void {
    const provider = this.data.providers.find((p) => p.id === request.provider_id);
    if (!provider) throw new Error('请选择一个已配置的音源');
    if (!provider.enabled) throw new Error('该音源已停用，请先启用后再扫描');
    if (request.mode === 'folder' && !request.folder?.trim()) throw new Error('文件夹扫描需要填写目标目录');
  }

  async scanStart(request: ScanRequest): Promise<ScanRun> {
    this.validateScanRequest(request);
    const run = this.newScanRun(request);
    this.scanRuns.unshift(run);
    this.pendingScans.push({ run, request });
    this.pumpScanQueue();
    return clone(run);
  }

  async scanStartEnabled(): Promise<ScanRun[]> {
    const enabled = this.data.providers.filter((p) => p.enabled);
    if (enabled.length === 0) throw new Error('没有已启用的音源');
    const runs: ScanRun[] = [];
    for (const provider of enabled) {
      const request: ScanRequest = { provider_id: provider.id, mode: 'incremental', folder: null, reread_tags: false };
      const run = this.newScanRun(request);
      this.scanRuns.unshift(run);
      runs.push(run);
      this.pendingScans.push({ run, request });
    }
    this.pumpScanQueue();
    return clone(runs);
  }

  private pumpScanQueue(): void {
    if (this.activeScan || this.pendingScans.length === 0) return;
    const next = this.pendingScans.shift()!;
    const run = next.run;
    run.state = 'running';
    run.started_at = now();
    const active: ActiveScan = { run, timer: null, step: 0, totalSteps: 13 };
    this.activeScan = active;
    this.emit('scan:progress', run);
    active.timer = setInterval(() => {
      const current = this.activeScan;
      if (!current || current.run.id !== run.id) return;
      current.step += 1;
      const totalFiles = 326 + (run.provider_id.length % 5) * 37;
      const ratio = Math.min(1, current.step / current.totalSteps);
      run.listed = Math.round(totalFiles * ratio);
      run.changed = Math.round(run.listed * 0.12);
      run.skipped = Math.round(run.listed * 0.07);
      if (ratio >= 1) {
        run.state = 'completed';
        run.finished_at = now();
        if (current.timer) clearInterval(current.timer);
        this.activeScan = null;
        const provider = this.data.providers.find((p) => p.id === run.provider_id);
        if (provider) {
          provider.committed_scan_gen = run.generation;
          if (provider.enabled) provider.online_state = 'online';
        }
        this.emit('scan:progress', run);
        this.emit('library:changed', { provider_id: run.provider_id, scan_id: run.id });
        const providerName = provider?.display_name ?? '音源';
        this.toast('success', '扫描完成', `${providerName} · 发现 ${run.changed} 首变更曲目`);
        this.pumpScanQueue();
      } else {
        this.emit('scan:progress', run);
      }
    }, 170);
  }

  async scanCancel(scanId: string): Promise<ScanRun | void> {
    const pendingIndex = this.pendingScans.findIndex((item) => item.run.id === scanId);
    if (pendingIndex >= 0) {
      const [pending] = this.pendingScans.splice(pendingIndex, 1);
      pending.run.state = 'cancelled';
      pending.run.finished_at = now();
      this.emit('scan:progress', pending.run);
      return clone(pending.run);
    }
    if (this.activeScan && this.activeScan.run.id === scanId) {
      if (this.activeScan.timer) clearInterval(this.activeScan.timer);
      const run = this.activeScan.run;
      run.state = 'cancelled';
      run.finished_at = now();
      this.activeScan = null;
      this.emit('scan:progress', run);
      this.toast('info', '已取消扫描', '已保留本次扫描到的进度');
      this.pumpScanQueue();
      return clone(run);
    }
    const found = this.scanRuns.find((r) => r.id === scanId);
    return found ? clone(found) : undefined;
  }

  async scanGet(scanId: string): Promise<ScanRun> {
    const run = this.scanRuns.find((r) => r.id === scanId);
    if (!run) throw new Error('扫描记录不存在');
    return clone(run);
  }

  async scanList(providerId?: string | null): Promise<ScanRun[]> {
    return clone(this.scanRuns.filter((r) => !providerId || r.provider_id === providerId));
  }

  // ── Library ──────────────────────────────────────────────────────────────

  private trackHaystack(track: Track): string {
    const sources = this.data.sources[track.id] ?? [];
    const formats = sources
      .map((s) => `${s.codec ?? ''} ${s.bit_depth ?? ''}bit ${s.sample_rate ?? ''} ${s.bitrate ?? ''} ${s.provider_name}`)
      .join(' ');
    return [
      track.title,
      ...track.artists,
      track.album ?? '',
      track.album_artist ?? '',
      track.genre ?? '',
      String(track.year ?? ''),
      track.best_codec ?? '',
      formatQuality(track.best_codec, track.best_sample_rate, track.best_bit_depth, track.best_bitrate),
      formats,
    ]
      .join(' ')
      .toLowerCase();
  }

  async libraryQueryTracks(query: TrackQuery = {}): Promise<LibraryListResult> {
    const needle = query.search?.trim().toLowerCase() ?? '';
    const filter = query.filter ?? 'all';
    let list = [...this.data.tracks];
    if (needle) list = list.filter((t) => this.trackHaystack(t).includes(needle));
    switch (filter) {
      case 'hires':
        list = list.filter((t) => t.hires);
        break;
      case 'multi_source':
        list = list.filter((t) => t.multi_source);
        break;
      case 'favorites':
        list = list.filter((t) => t.favorite);
        break;
      case 'recent':
        list = list.filter((t) => t.last_played_at != null);
        break;
      default:
        break;
    }
    const sort = query.sort ?? 'title';
    const direction = query.descending ? -1 : 1;
    const original = new Map(this.data.tracks.map((t, i) => [t.id, i]));
    list.sort((a, b) => {
      switch (sort) {
        case 'artist':
          return a.artists.join('').localeCompare(b.artists.join(''), 'zh-CN') * direction;
        case 'album':
          return (a.album ?? '').localeCompare(b.album ?? '', 'zh-CN') * direction;
        case 'duration':
          return (a.duration_ms - b.duration_ms) * direction;
        case 'added':
          return ((original.get(a.id) ?? 0) - (original.get(b.id) ?? 0)) * direction;
        case 'last_played':
          return ((a.last_played_at ?? 0) - (b.last_played_at ?? 0)) * direction;
        case 'play_count':
          return (a.play_count - b.play_count) * direction;
        case 'title':
        default:
          return a.title.localeCompare(b.title, 'zh-CN') * direction;
      }
    });
    const offset = Math.max(0, query.offset ?? 0);
    const limit = Math.max(1, query.limit ?? 500);
    return { tracks: clone(list.slice(offset, offset + limit)), total: list.length };
  }

  async libraryGetTrack(trackId: string): Promise<TrackDetail> {
    const track = this.track(trackId);
    return { ...clone(track), sources: clone(this.data.sources[trackId] ?? []) };
  }

  async libraryListArtists(query: BrowseQuery = {}): Promise<ArtistSummary[]> {
    return clone(artistsFromTracks(this.data.tracks, query.search ?? undefined));
  }

  async libraryGetArtist(name: string): Promise<{ artist: ArtistSummary | null; albums: AlbumSummary[]; tracks: Track[] }> {
    const tracks = this.data.tracks.filter((t) => t.artists.some((a) => a.toLowerCase() === name.toLowerCase()));
    const artist = artistsFromTracks(this.data.tracks).find((a) => a.name.toLowerCase() === name.toLowerCase()) ?? null;
    return { artist, albums: albumsFromTracks(tracks), tracks: clone(tracks) };
  }

  async libraryListAlbums(query: BrowseQuery = {}): Promise<AlbumSummary[]> {
    return clone(albumsFromTracks(this.data.tracks, query.search ?? undefined));
  }

  async libraryGetAlbum(key: string): Promise<{ album: AlbumSummary | null; tracks: Track[] }> {
    const tracks = this.data.tracks.filter((t) => (t.album ?? '未知专辑') === key);
    if (tracks.length === 0) throw new Error('专辑不存在或尚未扫描');
    const album = albumsFromTracks(this.data.tracks).find((a) => a.key === key) ?? albumsFromTracks(tracks)[0] ?? null;
    return { album, tracks: clone(tracks) };
  }

  async libraryListGenres(query: BrowseQuery = {}): Promise<GenreSummary[]> {
    const needle = query.search?.trim().toLowerCase();
    return clone(genresFromTracks(this.data.tracks).filter((g) => !needle || g.genre.toLowerCase().includes(needle)));
  }

  async libraryGetGenre(genre: string): Promise<{ tracks: Track[] }> {
    return { tracks: clone(this.data.tracks.filter((t) => (t.genre ?? '未分类').toLowerCase() === genre.toLowerCase())) };
  }

  async libraryListFolders(query: BrowseQuery = {}): Promise<FolderEntry[]> {
    const needle = query.search?.trim().toLowerCase();
    return clone(this.data.folders.filter((f) => !needle || `${f.name} ${f.path}`.toLowerCase().includes(needle)));
  }

  async libraryListFolderTracks(path: string): Promise<{ tracks: Track[] }> {
    const ids = this.data.folderTracks[path] ?? [];
    return { tracks: clone(ids.map((id) => this.track(id))) };
  }

  async libraryListRecent(query: BrowseQuery = {}): Promise<Track[]> {
    const needle = query.search?.trim().toLowerCase();
    const tracks = this.data.tracks
      .filter((t) => t.last_played_at != null && (!needle || this.trackHaystack(t).includes(needle)))
      .sort((a, b) => (b.last_played_at ?? 0) - (a.last_played_at ?? 0));
    return clone(tracks.slice(0, query.limit ?? 100));
  }

  async libraryListFavorites(query: BrowseQuery = {}): Promise<Track[]> {
    const needle = query.search?.trim().toLowerCase();
    const tracks = this.data.tracks.filter((t) => t.favorite && (!needle || this.trackHaystack(t).includes(needle)));
    return clone(tracks.slice(0, query.limit ?? 100));
  }

  async librarySetFavorite(trackId: string, favorite: boolean): Promise<void> {
    const track = this.track(trackId);
    track.favorite = favorite;
    this.emit('library:changed', { kind: 'favorite', track_id: trackId });
  }

  async libraryGetLyrics(trackId: string): Promise<LyricsDocument | null> {
    if (!this.data.lyrics[trackId]) {
      const track = this.data.tracks.find((t) => t.id === trackId);
      if (!track) return null;
      this.data.lyrics[trackId] = buildLyrics(trackId, track.duration_ms, [track.title, '纯音乐，请用心聆听旋律']);
    }
    return clone(this.data.lyrics[trackId] ?? null);
  }

  async libraryGetArtwork(trackId: string, _maxDim?: number): Promise<string | null> {
    const track = this.data.tracks.find((t) => t.id === trackId);
    if (!track) return null;
    const palette = paletteFor(track.cover_key ?? track.id);
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop stop-color="${palette.colors[0]}"/><stop offset="1" stop-color="${palette.colors[2]}"/></linearGradient></defs><rect width="256" height="256" fill="url(#g)"/><circle cx="178" cy="78" r="44" fill="${palette.colors[3]}" fill-opacity=".82"/></svg>`;
    return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
  }

  // ── Playlists ────────────────────────────────────────────────────────────

  private refreshPlaylistCounts(): void {
    for (const playlist of this.data.playlists) {
      playlist.track_count = this.data.playlistTracks[playlist.id]?.length ?? 0;
    }
  }

  private requirePlaylist(id: string): Playlist {
    const playlist = this.data.playlists.find((p) => p.id === id);
    if (!playlist) throw new Error('歌单不存在');
    return playlist;
  }

  async playlistsList(): Promise<Playlist[]> {
    this.refreshPlaylistCounts();
    return clone([...this.data.playlists].sort((a, b) => b.updated_at - a.updated_at));
  }

  async playlistsGet(id: string): Promise<PlaylistDetail> {
    const playlist = this.requirePlaylist(id);
    this.refreshPlaylistCounts();
    const ids = this.data.playlistTracks[id] ?? [];
    const tracks: Track[] = [];
    for (const trackId of ids) {
      const found = this.data.tracks.find((t) => t.id === trackId);
      if (found) tracks.push(found);
    }
    return { playlist: clone(playlist), tracks: clone(tracks) };
  }

  async playlistsCreate(name: string, description?: string | null): Promise<Playlist> {
    const trimmed = name.trim();
    if (!trimmed) throw new Error('请输入歌单名称');
    if (trimmed.length > 48) throw new Error('歌单名称请控制在 48 个字符以内');
    const stamp = now();
    const playlist: Playlist = {
      id: this.nextId('playlist'),
      name: trimmed,
      description: description?.trim() || null,
      revision: 1,
      track_count: 0,
      created_at: stamp,
      updated_at: stamp,
    };
    this.data.playlists.unshift(playlist);
    this.data.playlistTracks[playlist.id] = [];
    return clone(playlist);
  }

  async playlistsRename(id: string, name: string): Promise<Playlist> {
    const playlist = this.requirePlaylist(id);
    const trimmed = name.trim();
    if (!trimmed) throw new Error('请输入歌单名称');
    playlist.name = trimmed;
    playlist.revision += 1;
    playlist.updated_at = now();
    return clone(playlist);
  }

  async playlistsDelete(id: string): Promise<void> {
    this.requirePlaylist(id);
    this.data.playlists = this.data.playlists.filter((p) => p.id !== id);
    delete this.data.playlistTracks[id];
  }

  async playlistsAddTracks(id: string, trackIds: string[]): Promise<void> {
    const playlist = this.requirePlaylist(id);
    const current = this.data.playlistTracks[id] ?? [];
    const validIds = trackIds.filter((trackId) => this.data.tracks.some((t) => t.id === trackId));
    if (validIds.length === 0) throw new Error('没有可添加的曲目');
    const existing = new Set(current);
    const added = validIds.filter((trackId) => !existing.has(trackId));
    if (added.length === 0) throw new Error(`「${playlist.name}」已经包含所选曲目`);
    current.push(...added);
    this.data.playlistTracks[id] = current;
    playlist.track_count = current.length;
    playlist.revision += 1;
    playlist.updated_at = now();
  }

  async playlistsRemoveTracks(id: string, trackIds: string[]): Promise<void> {
    const playlist = this.requirePlaylist(id);
    const remove = new Set(trackIds);
    const current = (this.data.playlistTracks[id] ?? []).filter((trackId) => !remove.has(trackId));
    this.data.playlistTracks[id] = current;
    playlist.track_count = current.length;
    playlist.revision += 1;
    playlist.updated_at = now();
  }

  async playlistsMoveTrack(id: string, fromIndex: number, toIndex: number): Promise<void> {
    const playlist = this.requirePlaylist(id);
    const current = this.data.playlistTracks[id] ?? [];
    if (fromIndex < 0 || fromIndex >= current.length || toIndex < 0 || toIndex >= current.length || fromIndex === toIndex) return;
    const [moved] = current.splice(fromIndex, 1);
    current.splice(toIndex, 0, moved);
    this.data.playlistTracks[id] = current;
    playlist.revision += 1;
    playlist.updated_at = now();
  }

  // ── Player & queue ───────────────────────────────────────────────────────

  private loadTrackAt(index: number, options: { autoplay?: boolean; sourceId?: string | null } = {}): PlaybackState {
    const item = this.queue[index];
    if (!item) throw new Error('队列中没有可播放的曲目');
    const track = this.track(item.track_id);
    const source = this.sourceFor(track.id, options.sourceId ?? this.currentSources.get(track.id) ?? item.source_id);
    this.currentSources.set(track.id, source.id);
    const previous = this.player;
    this.player = {
      ...previous,
      status: options.autoplay === false ? 'paused' : 'playing',
      track_id: track.id,
      source_id: source.id,
      title: track.title,
      artists: [...track.artists],
      duration_ms: track.duration_ms,
      position_ms: 0,
      buffering: false,
      queue_index: index,
      error: null,
      chain: this.buildChain(track, source),
      revision: previous.revision + 1,
    };
    this.queue = this.queue.map((q, i) => (i === index ? { ...q, source_id: source.id, source_label: source.provider_name } : q));
    this.lastTick = performance.now();
    return this.player;
  }

  private tick(): void {
    const current = performance.now();
    const delta = Math.min(1000, Math.max(0, current - this.lastTick));
    this.lastTick = current;
    if (this.player.status !== 'playing' || !this.player.track_id) return;
    const duration = this.player.duration_ms;
    if (duration <= 0) return;
    const nextPosition = this.player.position_ms + delta;
    if (nextPosition < duration) {
      this.player = { ...this.player, position_ms: Math.round(nextPosition), revision: this.player.revision + 1 };
      this.emitPlayer();
      return;
    }
    this.advanceAuto();
  }

  private nextIndex(step: 1 | -1, auto = false): number | null {
    const length = this.queue.length;
    if (length === 0) return null;
    const current = this.player.queue_index ?? this.queue.findIndex((q) => q.track_id === this.player.track_id);
    if (this.player.shuffle && length > 1) {
      let next = current;
      let guard = 0;
      while (next === current && guard < 12) {
        next = Math.floor(Math.random() * length);
        guard += 1;
      }
      return next;
    }
    if (step === 1) {
      if (current + 1 < length) return current + 1;
      if (auto && this.player.repeat === 'off') return null;
      return 0;
    }
    if (current > 0) return current - 1;
    return length - 1;
  }

  private advanceAuto(): void {
    if (!this.player.track_id) return;
    if (this.player.repeat === 'one') {
      const item = this.queue[this.player.queue_index ?? 0];
      if (item) {
        this.loadTrackAt(item.index);
        this.emitPlayer();
        return;
      }
    }
    const next = this.nextIndex(1, true);
    if (next == null) {
      this.player = { ...this.player, status: 'stopped', position_ms: this.player.duration_ms, revision: this.player.revision + 1 };
      this.emitPlayer();
      return;
    }
    this.loadTrackAt(next);
    this.emitPlayer();
  }

  async playerGetState(): Promise<PlaybackState> {
    return clone(this.player);
  }

  async playerPlay(trackId: string, sourceId?: string | null, queueTrackIds?: string[] | null): Promise<PlaybackState> {
    const track = this.track(trackId);
    let ids: string[];
    if (queueTrackIds && queueTrackIds.length > 0) {
      ids = queueTrackIds.filter((id, index, list) => list.indexOf(id) === index && this.data.tracks.some((t) => t.id === id));
      if (!ids.includes(trackId)) ids.unshift(trackId);
      this.queue = ids.map((id, index) => this.makeQueueItem(this.track(id), index, id === trackId ? sourceId : undefined));
    } else {
      let existing = this.queue.findIndex((item) => item.track_id === trackId);
      if (this.queue.length === 0 || existing < 0) {
        if (this.queue.length === 0) {
          this.queue = this.data.tracks.map((t, index) => this.makeQueueItem(t, index));
          existing = this.queue.findIndex((item) => item.track_id === trackId);
        } else {
          this.queue.push(this.makeQueueItem(track, this.queue.length, sourceId));
          existing = this.queue.length - 1;
        }
      }
      ids = [];
    }
    const index = this.queue.findIndex((item) => item.track_id === trackId);
    if (index < 0) throw new Error('曲目不在播放队列中');
    this.loadTrackAt(index, { autoplay: true, sourceId });
    this.emitPlayer();
    return clone(this.player);
  }

  async playerToggle(): Promise<PlaybackState> {
    if (this.player.status === 'playing') {
      this.player = { ...this.player, status: 'paused', revision: this.player.revision + 1 };
    } else if (this.player.status === 'paused' && this.player.track_id) {
      this.lastTick = performance.now();
      this.player = { ...this.player, status: 'playing', revision: this.player.revision + 1 };
    } else if (this.player.track_id) {
      this.lastTick = performance.now();
      this.player = { ...this.player, status: 'playing', position_ms: this.player.position_ms >= this.player.duration_ms ? 0 : this.player.position_ms, revision: this.player.revision + 1 };
    } else {
      if (this.queue.length === 0) {
        this.queue = this.data.tracks.map((t, index) => this.makeQueueItem(t, index));
      }
      this.loadTrackAt(0);
    }
    this.emitPlayer();
    return clone(this.player);
  }

  async playerPause(): Promise<PlaybackState> {
    if (this.player.status === 'playing') {
      this.player = { ...this.player, status: 'paused', revision: this.player.revision + 1 };
      this.emitPlayer();
    }
    return clone(this.player);
  }

  async playerResume(): Promise<PlaybackState> {
    if (this.player.status !== 'playing' && this.player.track_id) {
      this.lastTick = performance.now();
      this.player = { ...this.player, status: 'playing', revision: this.player.revision + 1 };
      this.emitPlayer();
    }
    return clone(this.player);
  }

  async playerStop(): Promise<PlaybackState> {
    this.player = { ...this.player, status: 'stopped', position_ms: 0, revision: this.player.revision + 1 };
    this.emitPlayer();
    return clone(this.player);
  }

  async playerSeekMs(positionMs: number): Promise<PlaybackState> {
    const duration = Math.max(0, this.player.duration_ms);
    const next = clamp(Math.round(positionMs), 0, duration);
    this.lastTick = performance.now();
    this.player = { ...this.player, position_ms: next, revision: this.player.revision + 1 };
    this.emitPlayer();
    return clone(this.player);
  }

  async playerNext(): Promise<PlaybackState> {
    const next = this.nextIndex(1, false);
    if (next != null) {
      this.loadTrackAt(next);
      this.emitPlayer();
    }
    return clone(this.player);
  }

  async playerPrevious(): Promise<PlaybackState> {
    if (this.player.position_ms > 3000) {
      return this.playerSeekMs(0);
    }
    const previous = this.nextIndex(-1, false);
    if (previous != null) {
      this.loadTrackAt(previous);
      this.emitPlayer();
    }
    return clone(this.player);
  }

  async playerSetVolume(volume: number): Promise<PlaybackState> {
    const next = Number.isFinite(volume) ? clamp(volume, 0, 1) : this.player.volume;
    this.player = { ...this.player, volume: next, revision: this.player.revision + 1 };
    this.emitPlayer();
    return clone(this.player);
  }

  async playerSetMuted(muted: boolean): Promise<PlaybackState> {
    this.player = { ...this.player, muted, revision: this.player.revision + 1 };
    this.emitPlayer();
    return clone(this.player);
  }

  async playerSetShuffle(shuffle: boolean): Promise<PlaybackState> {
    this.player = { ...this.player, shuffle, revision: this.player.revision + 1 };
    this.emitPlayer();
    return clone(this.player);
  }

  async playerSetRepeat(mode: RepeatMode): Promise<PlaybackState> {
    this.player = { ...this.player, repeat: mode, revision: this.player.revision + 1 };
    this.emitPlayer();
    return clone(this.player);
  }

  async queueGet(): Promise<QueueItem[]> {
    return clone(this.queue);
  }

  async queueRemove(index: number): Promise<QueueItem[]> {
    if (index < 0 || index >= this.queue.length) return clone(this.queue);
    const currentIndex = this.queue.findIndex((q) => q.track_id === this.player.track_id);
    const wasCurrent = index === currentIndex;
    const wasPlaying = this.player.status === 'playing';
    this.queue.splice(index, 1);
    this.reindexQueue();
    if (this.queue.length === 0) {
      this.player = {
        ...this.player,
        status: 'stopped',
        track_id: null,
        source_id: null,
        title: null,
        artists: [],
        duration_ms: 0,
        position_ms: 0,
        queue_index: null,
        error: null,
        revision: this.player.revision + 1,
      };
      this.emitPlayer();
    } else if (wasCurrent) {
      const nextIndex = Math.min(index, this.queue.length - 1);
      this.loadTrackAt(nextIndex, { autoplay: wasPlaying });
      this.emitPlayer();
    } else {
      this.reindexQueue();
      this.player = { ...this.player, revision: this.player.revision + 1 };
      this.emitPlayer();
    }
    return clone(this.queue);
  }

  async queueMove(fromIndex: number, toIndex: number): Promise<QueueItem[]> {
    if (
      fromIndex < 0 ||
      fromIndex >= this.queue.length ||
      toIndex < 0 ||
      toIndex >= this.queue.length ||
      fromIndex === toIndex
    ) {
      return clone(this.queue);
    }
    const [moved] = this.queue.splice(fromIndex, 1);
    this.queue.splice(toIndex, 0, moved);
    this.reindexQueue();
    this.emitPlayer();
    return clone(this.queue);
  }

  async queueJump(index: number): Promise<PlaybackState> {
    if (index < 0 || index >= this.queue.length) throw new Error('队列索引超出范围');
    this.loadTrackAt(index, { autoplay: true });
    this.emitPlayer();
    return clone(this.player);
  }

  private queueItemsFor(trackIds: string[]): QueueItem[] {
    return trackIds
      .filter((id) => this.data.tracks.some((t) => t.id === id))
      .map((id, index) => this.makeQueueItem(this.track(id), index));
  }

  async queueAddNext(trackIds: string[]): Promise<QueueItem[]> {
    const items = this.queueItemsFor(trackIds);
    if (items.length === 0) return clone(this.queue);
    const currentIndex = this.queue.findIndex((q) => q.track_id === this.player.track_id);
    const insertAt = currentIndex < 0 ? 0 : currentIndex + 1;
    this.queue.splice(insertAt, 0, ...items);
    this.reindexQueue();
    this.emitPlayer();
    return clone(this.queue);
  }

  async queueAddEnd(trackIds: string[]): Promise<QueueItem[]> {
    const items = this.queueItemsFor(trackIds);
    if (items.length === 0) return clone(this.queue);
    this.queue.push(...items);
    this.reindexQueue();
    this.player = { ...this.player, revision: this.player.revision + 1 };
    this.emitPlayer();
    return clone(this.queue);
  }

  async queueClear(): Promise<QueueItem[]> {
    this.queue = [];
    this.player = {
      ...this.player,
      status: 'stopped',
      track_id: null,
      source_id: null,
      title: null,
      artists: [],
      duration_ms: 0,
      position_ms: 0,
      queue_index: null,
      error: null,
      revision: this.player.revision + 1,
    };
    this.emitPlayer();
    return [];
  }

  async playerGetSources(trackId: string): Promise<SourceSelection[]> {
    const track = this.track(trackId);
    const sources = this.data.sources[trackId] ?? [];
    const activeId = this.player.track_id === trackId ? this.player.source_id : this.currentSources.get(trackId) ?? track.preferred_source_id;
    return clone(
      sources.map((source) => ({
        source_id: source.id,
        provider_id: source.provider_id,
        provider_name: source.provider_name,
        category: source.category,
        subtype: source.subtype,
        online: source.online,
        preferred: source.id === track.preferred_source_id || source.id === activeId,
        reason: source.id === activeId ? '正在使用' : source.is_preferred ? source.preferred_reason ?? '默认音源' : '备选音源',
      })),
    );
  }

  async playerSwitchSource(trackId: string, sourceId: string): Promise<PlaybackState> {
    const track = this.track(trackId);
    const source = this.sourceFor(trackId, sourceId);
    if (!source.online) throw new Error('所选音源当前离线');
    this.currentSources.set(trackId, source.id);
    this.queue = this.queue.map((item) =>
      item.track_id === trackId ? { ...item, source_id: source.id, source_label: source.provider_name } : item,
    );
    if (this.player.track_id === trackId) {
      this.player = {
        ...this.player,
        source_id: source.id,
        chain: this.buildChain(track, source),
        revision: this.player.revision + 1,
      };
      this.emitPlayer();
    }
    return clone(this.player);
  }

  async playerSetPreferredSource(trackId: string, sourceId: string): Promise<void> {
    const track = this.track(trackId);
    const source = this.sourceFor(trackId, sourceId);
    const sources = this.data.sources[trackId] ?? [];
    for (const item of sources) {
      item.is_preferred = item.id === source.id;
      if (item.id === source.id) item.preferred_reason = '已设为默认';
    }
    track.preferred_source_id = source.id;
    this.currentSources.set(trackId, source.id);
    this.emit('library:changed', { kind: 'preferred_source', track_id: trackId });
  }

  async playerGetSignalChain(trackId?: string | null): Promise<SignalChain> {
    if (!trackId || trackId === this.player.track_id) return clone(this.player.chain);
    const track = this.track(trackId);
    const source = this.defaultSourceFor(track);
    return clone(this.buildChain(track, source));
  }

  async immersiveSetActive(_active: boolean): Promise<void> {
    // The immersive surface is a frontend overlay; no window mode changes are simulated.
  }

  // ── Desktop lyrics window state ──────────────────────────────────────────

  private patchLyricsWindow(patch: Partial<LyricsWindowSettings>): LyricsWindowSettings {
    const current = this.data.settings.lyrics_window;
    const next: LyricsWindowSettings = {
      ...current,
      ...patch,
      font_px: clamp(Number(patch.font_px ?? current.font_px), 14, 48),
      width: clamp(Number(patch.width ?? current.width), 320, 1800),
      height: clamp(Number(patch.height ?? current.height), 88, 520),
    };
    this.data.settings.lyrics_window = next;
    this.persistSettings();
    this.emitLyricsState();
    return clone(next);
  }

  async lyricsWindowSetEnabled(enabled: boolean): Promise<LyricsWindowSettings> {
    return this.patchLyricsWindow({ enabled });
  }

  async lyricsWindowGetState(): Promise<LyricsWindowSettings> {
    return clone(this.data.settings.lyrics_window);
  }

  async lyricsWindowSetStyle(style: string): Promise<LyricsWindowSettings> {
    return this.patchLyricsWindow({ style });
  }

  async lyricsWindowSetLines(lines: string): Promise<LyricsWindowSettings> {
    return this.patchLyricsWindow({ lines: lines === 'single' ? 'single' : 'double' });
  }

  async lyricsWindowAdjustFont(delta: number): Promise<LyricsWindowSettings> {
    const current = this.data.settings.lyrics_window.font_px;
    return this.patchLyricsWindow({ font_px: clamp(Math.round((current + delta) * 10) / 10, 14, 48) });
  }

  async lyricsWindowSetLocked(locked: boolean): Promise<LyricsWindowSettings> {
    return this.patchLyricsWindow({ locked });
  }

  async lyricsWindowBeginResize(input: BeginResizeInput): Promise<LyricsWindowSettings> {
    const patch: Partial<LyricsWindowSettings> = {};
    if (typeof input.width === 'number') patch.width = input.width;
    if (typeof input.height === 'number') patch.height = input.height;
    if (typeof input.fontPx === 'number') patch.font_px = input.fontPx;
    if (Object.keys(patch).length === 0) {
      return clone(this.data.settings.lyrics_window);
    }
    return this.patchLyricsWindow(patch);
  }

  async lyricsWindowUnlock(): Promise<LyricsWindowSettings> {
    return this.patchLyricsWindow({ locked: false });
  }

  // ── Sync ─────────────────────────────────────────────────────────────────

  private syncSnapshot(): SyncState {
    return clone(this.sync);
  }

  async syncGetState(): Promise<SyncState> {
    return this.syncSnapshot();
  }

  async syncUpdateConfig(config: SyncSettings): Promise<SyncState> {
    const next: SyncSettings = {
      ...this.data.settings.sync,
      ...config,
      root_path: config.root_path.trim() || 'sonora',
      url: config.url.trim(),
      username: config.username.trim(),
      last_error: null,
    };
    this.data.settings.sync = next;
    this.persistSettings();
    this.sync = {
      ...this.sync,
      settings: clone(next),
      running: false,
      message: '同步配置已保存（演示模式）',
    };
    return this.syncSnapshot();
  }

  async syncSetPassphrase(passphrase: string): Promise<void> {
    if (passphrase.trim().length < 8) throw new Error('同步口令至少需要 8 个字符');
    this.sync.has_passphrase = true;
    this.sync.message = '同步口令已设置（演示模式不会保存口令内容）';
  }

  async syncSetWebdavPassword(password: string): Promise<void> {
    if (!password.trim()) throw new Error('请填写 WebDAV 访问密码或应用专用密码');
    this.sync.has_webdav_password = true;
    this.sync.message = 'WebDAV 密码已保存到凭据保险库（演示模式不会保存密码内容）';
  }

  async syncTestConnection(config: SyncSettings, password?: string | null): Promise<ConnectionTestResult> {
    await delay(520);
    if (!/^https?:\/\/[^\s]+$/i.test(config.url.trim())) {
      return { ok: false, message: '请填写有效的 WebDAV 地址（http:// 或 https://）' };
    }
    if (!config.username.trim()) {
      return { ok: false, message: '请填写 WebDAV 用户名' };
    }
    if (!this.sync.has_passphrase) {
      return { ok: false, message: '请先设置同步口令，再测试连接' };
    }
    if (!this.sync.has_webdav_password && !password?.trim()) {
      return { ok: false, message: '请先保存 WebDAV 访问密码，再测试连接' };
    }
    return { ok: true, message: '连接成功 · 演示响应 52 ms · WebDAV 属性读取正常（未访问真实网络）' };
  }

  async syncRun(): Promise<SyncProgress | void> {
    if (this.sync.running) throw new Error('同步任务正在进行中');
    const config = this.sync.settings;
    if (!/^https?:\/\/[^\s]+$/i.test(config.url.trim())) throw new Error('请先填写并保存 WebDAV 地址');
    if (!this.sync.has_passphrase) throw new Error('请先设置同步口令');
    if (!this.sync.has_webdav_password) throw new Error('请先保存 WebDAV 访问密码');
    this.sync.running = true;
    this.sync.progress = 0;
    this.sync.message = '正在准备同步…';
    const steps = [
      [12, '读取远端清单'],
      [28, '比较本地与远端版本'],
      [46, '上传设置与用户状态'],
      [64, '写入曲库快照'],
      [82, '校验远端摘要'],
      [100, '同步完成'],
    ] as const;
    let index = 0;
    const finish = (final?: SyncProgress) => {
      if (this.syncTimer) clearInterval(this.syncTimer);
      this.syncTimer = null;
      this.sync.running = false;
      if (final) this.emit('sync:progress', final);
    };
    return new Promise<SyncProgress>((resolve) => {
      let cancelled = false;
      this.syncTimer = setInterval(() => {
        if (!this.sync.running) {
          cancelled = true;
          if (this.syncTimer) clearInterval(this.syncTimer);
          this.syncTimer = null;
          resolve({ state: 'cancelled', percent: this.sync.progress, message: '同步已取消', done: true });
          return;
        }
        const [percent, message] = steps[Math.min(index, steps.length - 1)];
        this.sync.progress = percent;
        this.sync.message = message;
        const progress: SyncProgress = { state: 'running', phase: message, percent, current: index + 1, total: steps.length, message, done: false };
        this.emit('sync:progress', progress);
        index += 1;
        if (index >= steps.length) {
          const stamp = now();
          this.data.settings.sync = {
            ...this.data.settings.sync,
            last_sync_at: stamp,
            remote_etag: `"demo-etag-${stamp.toString(36)}"`,
            last_error: null,
          };
          this.persistSettings();
          this.sync.settings = clone(this.data.settings.sync);
          const result = '同步完成 · 设置与快照已写入本地演示状态（未访问真实 WebDAV）';
          this.sync.message = result;
          this.sync.last_result = result;
          this.sync.progress = 100;
          finish({ state: 'completed', phase: '同步完成', percent: 100, current: steps.length, total: steps.length, message: result, done: true });
          this.toast('success', '同步完成', result);
          resolve({ state: 'completed', phase: '同步完成', percent: 100, current: steps.length, total: steps.length, message: result, done: true });
        }
      }, 290);
      void cancelled;
    });
  }

  async syncCancel(): Promise<void> {
    if (!this.sync.running) return;
    if (this.syncTimer) clearInterval(this.syncTimer);
    this.syncTimer = null;
    this.sync.running = false;
    this.sync.message = '同步已取消';
    this.emit('sync:progress', { state: 'cancelled', percent: this.sync.progress, message: '同步已取消', done: true });
  }

  async syncPreviewRemote(): Promise<RemotePreview> {
    await delay(520);
    if (!this.sync.settings.url.trim() || !this.sync.has_passphrase || !this.sync.has_webdav_password) {
      throw new Error('请先保存 WebDAV 地址、访问密码并设置同步口令');
    }
    const preview: RemotePreview = {
      preview_id: this.nextId('preview'),
      downloads: 2,
      uploads: 3,
      conflicts: 1,
      items: [
        { kind: 'download', label: '设置与外观', detail: '远端版本较新，可拉取到本机' },
        { kind: 'download', label: '最近播放记录', detail: '12 条记录可合并' },
        { kind: 'upload', label: '歌单「深夜公路」', detail: '本机版本较新，将上传' },
        { kind: 'upload', label: '我的收藏', detail: '7 首收藏曲目将同步' },
        { kind: 'upload', label: '曲库快照', detail: '16 首曲目元数据将上传' },
        { kind: 'conflict', label: '歌单「无损试音精选」', detail: '两端同时有变更，默认保留较新的本机版本' },
      ],
      message: '远端预览已完成（演示数据）',
    };
    this.lastPreview = preview;
    return clone(preview);
  }

  async syncApplyRemote(previewId?: string | null): Promise<ConnectionTestResult> {
    await delay(560);
    if (!previewId && !this.lastPreview?.preview_id) {
      return { ok: false, message: '请先获取远端预览，再应用变更' };
    }
    this.data.settings.sync = { ...this.data.settings.sync, last_sync_at: now(), last_error: null };
    this.persistSettings();
    this.sync.settings = clone(this.data.settings.sync);
    this.sync.message = '已应用远端变更（演示）';
    this.sync.last_result = '已应用远端变更（演示）';
    return { ok: true, message: '已应用远端预览：2 项下载、3 项上传、1 项冲突按策略解决（演示）' };
  }

  async dspPreset(preset: string): Promise<DspSettings> {
    return {
      enabled: preset !== 'flat',
      preset,
      preamp_db: 0,
      bands_db: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
      spatial_width: preset === 'dolby_cinema' ? 1.45 : preset === 'dolby_concert' ? 1.3 : 1.0,
      bass_boost: preset === 'deep_bass' ? 4 : preset === 'dolby_cinema' ? 2.5 : 0,
      clarity: preset === 'vocal_clarity' ? 3 : 0,
      imported_name: null,
      imported_filters: [],
    };
  }

  async dspParseProfile(name: string, _content: string): Promise<DspSettings> {
    return {
      enabled: true,
      preset: 'imported',
      preamp_db: 0,
      bands_db: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
      spatial_width: 1.0,
      bass_boost: 0,
      clarity: 0,
      imported_name: name,
      imported_filters: [],
    };
  }

  async fontsList(): Promise<ImportedFontInfo[]> {
    return [];
  }

  async fontsImport(name: string, _dataBase64: string): Promise<ImportedFontInfo> {
    return { name, path: `demo://${name}` };
  }

  async fontsReadBase64(_path: string): Promise<string> {
    return '';
  }

  async audioListOutputDevices(): Promise<string[]> {
    return ['系统默认输出（演示）', 'Speakers (Realtek High Definition Audio)', 'Headphones (USB DAC Demo)'];
  }

  async cacheGetStatus(): Promise<CacheStatus> {
    const cur = this.data.settings.cache?.cache_dir ?? null;
    return {
      effective_dir: cur ?? 'D:\\Linxi\\data\\cache',
      default_dir: 'D:\\Linxi\\data\\cache',
      custom_dir: cur,
      clear_on_exit: Boolean(this.data.settings.cache?.clear_on_exit),
      total_bytes: 18 * 1024 * 1024,
      thumb_bytes: 6 * 1024 * 1024,
      webview_bytes: 12 * 1024 * 1024,
      file_count: 142,
      restart_required_for_webview: false,
    };
  }

  async cacheClear(): Promise<CacheClearResult> {
    return {
      freed_bytes: 18 * 1024 * 1024,
      removed_files: 142,
      skipped_locked: 0,
      remaining_bytes: 0,
    };
  }

  async cacheOpenDir(): Promise<void> {
    // No-op in browser demo.
  }

  async windowHideToTray(): Promise<void> {
    // No-op in browser demo.
  }

  async windowMinimize(): Promise<void> {
    // No-op in browser demo.
  }

  async windowToggleMaximize(): Promise<boolean> {
    return false;
  }

  async windowClose(): Promise<void> {
    // No-op in browser demo.
  }

  async windowStartDragging(): Promise<void> {
    // No-op in browser demo.
  }
}
