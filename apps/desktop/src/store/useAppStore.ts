import { create } from 'zustand';
import { invoke } from '@tauri-apps/api/core';
import { api } from '../lib/api';
import { applyTheme } from '../lib/theme';
import { clamp, humanizeError } from '../lib/format';
import { invalidateCoverCache } from '../components/Cover';
import { invalidateCoverPalette } from '../lib/coverColor';
import type { BatchScrapeProgress, BatchScrapeSummary, DriverDescriptor, LyricsWindowSettings, PlaybackState, QueueItem, Route, ToastEvent } from '../types';
import type { AppStore, StoreHelpers } from './storeTypes';
import {
  EMPTY_PLAYER,
  HOME_ROUTE,
  defaultSettings,
  mergeSettings,
  routeKey,
  sameRoute,
  validPlayer,
} from './storeTypes';
import { createLibrarySlice } from './librarySlice';
import { clearSeekLock, createPlayerSlice, getSeekLock } from './playerSlice';
import { createSettingsSlice, setLastConfirmedSettings } from './settingsSlice';
import { createProviderSyncSlice } from './providerSyncSlice';

export type {
  AppStore,
  ConfirmDialogState,
  PlaylistPickerState,
  ProviderModalState,
  ToastItem,
} from './storeTypes';
export { EMPTY_PLAYER, routeKeyOf, sameRoute } from './storeTypes';

let initPromise: Promise<void> | null = null;
let toastSequence = 0;

export const useAppStore = create<AppStore>()((set, get) => {
  const notify = (kind: ToastEvent['kind'], title: string, message: string): void => {
    toastSequence += 1;
    const id = `toast-${Date.now()}-${toastSequence}`;
    set((state) => ({ toasts: [...state.toasts.slice(-3), { id, kind, title, message }] }));
    window.setTimeout(() => {
      const stillThere = get().toasts.some((toast) => toast.id === id);
      if (stillThere) set((state) => ({ toasts: state.toasts.filter((toast) => toast.id !== id) }));
    }, 4600);
  };

  const applySeekLock = (payload: PlaybackState, previousTrack: string | null, fromEvent: boolean): PlaybackState => {
    const { seekLockUntil, seekLockTarget, seekLockMinRevision } = getSeekLock();
    if (seekLockTarget != null && Date.now() < seekLockUntil && payload.track_id === previousTrack) {
      if (!fromEvent) {
        return { ...payload, position_ms: seekLockTarget };
      }
      if (payload.revision <= seekLockMinRevision || Math.abs(payload.position_ms - seekLockTarget) > 2000) {
        return { ...payload, position_ms: seekLockTarget };
      }
      clearSeekLock();
    }
    return payload;
  };

  const commitPlayer = async (result: PlaybackState): Promise<PlaybackState> => {
    let next = result;
    if (!validPlayer(next)) next = await api.playerGetState();
    if (validPlayer(next)) {
      const guarded = applySeekLock(next, get().player.track_id, false);
      set({ player: guarded });
      return guarded;
    }
    throw new Error('后端返回了无法识别的播放状态');
  };

  const runPlayerAction = async (
    label: string,
    action: () => Promise<PlaybackState>,
  ): Promise<void> => {
    try {
      await commitPlayer(await action());
    } catch (error) {
      notify('error', `${label}失败`, humanizeError(error));
    }
  };

  const syncLyricsState = (next: LyricsWindowSettings): void => {
    set((state) => ({
      lyricsWindow: next,
      settings: { ...state.settings, lyrics_window: next },
    }));
  };

  const refreshAfterLibraryEvent = (): void => {
    void get().refreshProviderData().catch(() => undefined);
    void get().refreshPlaylists().catch(() => undefined);
    if (get().route.name !== 'settings') void get().refreshRouteData();
    const curTrackId = get().player.track_id;
    if (curTrackId) void get().loadLyrics(curTrackId);
  };

  const helpers: StoreHelpers = {
    notify,
    commitPlayer,
    runPlayerAction,
    syncLyricsState,
    refreshAfterLibraryEvent,
  };

  const store: AppStore = {
    ready: false,
    initializing: false,
    bootError: null,
    runtime: api.runtime,
    bootstrap: null,
    settings: defaultSettings,
    providers: [],
    descriptors: [],
    cloudChannels: [],
    counts: { tracks: 0, albums: 0, artists: 0, playlists: 0 },
    tracks: [],
    trackTotal: 0,
    trackHasMore: false,
    loadingMoreTracks: false,
    loading: false,
    albums: [],
    artists: [],
    genres: [],
    folders: [],
    playlists: [],
    albumDetail: null,
    artistDetail: null,
    genreDetail: null,
    folderDetail: null,
    recentTracks: [],
    favoriteTracks: [],
    playlistDetail: null,
    searchResults: null,
    route: HOME_ROUTE,
    history: [HOME_ROUTE],
    historyIndex: 0,
    drawerOpen: false,
    searchInput: '',
    libraryFilter: 'all',
    librarySort: 'title',
    libraryDesc: false,
    player: EMPTY_PLAYER,
    queue: [],
    playerSources: [],
    lyrics: null,
    lyricsLoading: false,
    lyricsWindow: defaultSettings.lyrics_window,
    immersiveOpen: false,
    scanRun: null,
    scanning: false,
    sync: null,
    syncPreview: null,
    providerModal: null,
    folderPicker: null,
    playlistPicker: null,
    confirmDialog: null,
    toasts: [],
    sleepTimerMode: 'off',
    sleepTimerEndsAt: null,
    sleepTimerRemainingSec: 0,
    commandPaletteOpen: false,
    shortcutsModalOpen: false,
    trackInfoId: null,
    scrapeTrackId: null,
    batchScrapeProgress: null,

    init: async () => {
      if (initPromise) return initPromise;
      initPromise = (async () => {
        set({ initializing: true, bootError: null });
        try {
          applyTheme(defaultSettings.appearance.theme, defaultSettings.appearance.accent_preset, defaultSettings.appearance.accent_color, defaultSettings.appearance);
          // Event subscriptions come first so no bootstrap-time toast is missed.
          const subscriptions: Array<Promise<unknown>> = [
            api.subscribe('player:state', (payload) => {
              if (!validPlayer(payload)) return;
              const current = get().player;
              const previousTrack = current.track_id;
              if (
                payload.track_id === previousTrack &&
                payload.revision < current.revision &&
                current.revision - payload.revision < 1000
              ) {
                return;
              }
              const next = applySeekLock(payload, previousTrack, true);
              set({ player: next });
              if (next.track_id !== previousTrack) {
                clearSeekLock();
                void get().loadLyrics(next.track_id);
                if (previousTrack != null && get().sleepTimerMode === 'track_end') {
                  get().cancelSleepTimer(true);
                  void get().pausePlayback();
                  notify('info', '睡眠定时已触发', '当前曲目播放完毕，已自动暂停播放');
                }
              }
            }),
            api.subscribe('player:toast', (payload) => {
              if (payload && typeof payload === 'object') {
                notify(payload.kind ?? 'info', payload.title ?? '聆汐 · Linxi', payload.message ?? '');
              }
            }),
            api.subscribe('library:changed', () => {
              refreshAfterLibraryEvent();
            }),
            api.subscribe('scan:progress', (run) => {
              if (!run || typeof run.id !== 'string') return;
              const active = ['running', 'queued', 'pending'].includes(run.state);
              set({ scanRun: run, scanning: active });
              if (!active) {
                void get().refreshProviderData().catch(() => undefined);
                void get().refreshRouteData();
              }
            }),
            api.subscribe('sync:progress', (progress) => {
              const current = get().sync;
              const percent = clamp(Number(progress.percent ?? (progress.total ? ((progress.current ?? 0) / progress.total) * 100 : current?.progress ?? 0)), 0, 100);
              const done = Boolean(progress.done || progress.state === 'completed' || progress.state === 'failed' || progress.state === 'cancelled');
              if (current) {
                set({ sync: { ...current, running: !done, progress: percent, message: progress.message ?? current.message } });
              }
              if (done) void get().refreshSyncState().catch(() => undefined);
            }),
            api.subscribe('lyrics:state', (payload) => {
              if (payload && typeof payload === 'object' && 'style' in payload) syncLyricsState(payload);
            }),
            api.subscribe('scraper:progress', (payload) => {
              if (payload && typeof payload === 'object' && 'total' in payload) {
                set({ batchScrapeProgress: payload as BatchScrapeProgress });
              }
            }),
          ];
          await Promise.allSettled(subscriptions);

          const [boot, descriptors, player, initialQueue] = await Promise.all([
            api.bootstrap(),
            api.providersDescribe().catch(() => [] as DriverDescriptor[]),
            api.playerGetState().catch(() => EMPTY_PLAYER),
            api.queueGet().catch(() => [] as QueueItem[]),
          ]);
          const hydratedPlayer = validPlayer(player) ? player : EMPTY_PLAYER;
          set({
            bootstrap: boot,
            settings: boot.settings,
            lyricsWindow: boot.settings.lyrics_window,
            providers: boot.providers,
            cloudChannels: boot.cloud_channels,
            counts: boot.library_counts,
            descriptors,
            player: hydratedPlayer,
            queue: initialQueue,
            sync: {
              settings: boot.settings.sync,
              has_passphrase: false,
              running: false,
              progress: 0,
              message: '',
              last_result: null,
            },
          });
          if (hydratedPlayer.track_id) {
            void get().loadLyrics(hydratedPlayer.track_id);
          }
          setLastConfirmedSettings(mergeSettings(boot.settings, {}));
          applyTheme(boot.settings.appearance.theme, boot.settings.appearance.accent_preset, boot.settings.appearance.accent_color, boot.settings.appearance);
          await get().refreshSyncState().catch(() => undefined);
          await Promise.all([get().refreshPlaylists(), get().loadRouteData(get().route)]);
          set({ ready: true, initializing: false });
        } catch (error) {
          const message = humanizeError(error);
          set({ bootError: message, initializing: false, ready: true });
          notify('error', '初始化未完成', message);
        }
      })();
      return initPromise;
    },

    pushToast: (kind, title, message) => notify(kind, title, message),
    dismissToast: (id) => set((state) => ({ toasts: state.toasts.filter((toast) => toast.id !== id) })),

    navigate: (route, options) => {
      const state = get();
      if (sameRoute(state.route, route)) return;
      let history: Route[];
      let historyIndex: number;
      if (options?.replace) {
        history = [...state.history.slice(0, state.historyIndex + 1)];
        history[state.historyIndex] = route;
        historyIndex = state.historyIndex;
      } else {
        history = [...state.history.slice(0, state.historyIndex + 1), route].slice(-60);
        historyIndex = history.length - 1;
      }
      set({ route, history, historyIndex, drawerOpen: false });
      void get().loadRouteData(route);
    },

    back: () => {
      const { history, historyIndex } = get();
      if (historyIndex <= 0) return;
      const nextIndex = historyIndex - 1;
      set({ historyIndex: nextIndex, route: history[nextIndex] });
      void get().loadRouteData(history[nextIndex]);
    },

    forward: () => {
      const { history, historyIndex } = get();
      if (historyIndex >= history.length - 1) return;
      const nextIndex = historyIndex + 1;
      set({ historyIndex: nextIndex, route: history[nextIndex] });
      void get().loadRouteData(history[nextIndex]);
    },

    setDrawerOpen: (open) => set({ drawerOpen: open }),
    setSearchInput: (value) => set({ searchInput: value }),
    submitSearch: () => {
      const query = get().searchInput.trim();
      if (!query) return;
      get().navigate({ name: 'search', query });
    },
    clearSearch: () => set({ searchInput: '' }),
    gotoSection: (section) => {
      const route: Route = { name: 'settings', section };
      const state = get();
      if (state.route.name === 'settings') {
        set({ route, searchInput: state.searchInput });
      } else {
        get().navigate(route);
      }
    },

    ...createLibrarySlice(set, get, helpers),
    ...createPlayerSlice(set, get, helpers),
    ...createSettingsSlice(set, get, helpers),
    ...createProviderSyncSlice(set, get, helpers),
    openPlaylistPicker: (state) => set({ playlistPicker: state }),
    closePlaylistPicker: () => set({ playlistPicker: null }),
    requestConfirm: (dialog) => set({ confirmDialog: dialog }),
    closeConfirm: () => set({ confirmDialog: null }),
    setCommandPaletteOpen: (open) => set({ commandPaletteOpen: open }),
    setShortcutsModalOpen: (open) => set({ shortcutsModalOpen: open }),
    openTrackInfo: (trackId) => set({ trackInfoId: trackId }),
    closeTrackInfo: () => set({ trackInfoId: null }),
    openScrapeModal: (trackId) => set({ scrapeTrackId: trackId }),
    closeScrapeModal: () => set({ scrapeTrackId: null }),
    startBatchScrape: async (trackIds, writeBackFile = false) => {
      if (trackIds.length === 0) return;
      if (api.runtime !== 'tauri') {
        notify('info', '浏览器演示模式', '批量刮削仅在桌面版可用');
        return;
      }
      const cfg = get().settings.scraper;
      if (!cfg?.enabled) {
        notify('info', '请先启用元数据刮削', '请在 设置 → 元数据刮削 中开启总开关后再执行批量刮削');
        return;
      }
      set({
        batchScrapeProgress: {
          done: 0,
          total: trackIds.length,
          succeeded: 0,
          skipped: 0,
          failed: 0,
          current_title: '',
          finished: false,
          cancelled: false,
        },
      });
      try {
        const summary = await invoke<BatchScrapeSummary>('scraper_scrape_tracks_batch', {
          trackIds,
          writeBackFile,
        });
        for (const tid of trackIds) {
          invalidateCoverCache(tid);
          invalidateCoverPalette(tid);
        }
        notify(
          summary.cancelled ? 'info' : 'success',
          summary.cancelled ? '批量刮削已取消' : '批量刮削完成',
          `成功 ${summary.succeeded} · 跳过 ${summary.skipped} · 失败 ${summary.failed}${writeBackFile ? ` · 写回文件 ${summary.file_written}` : ''}`,
        );
        await get().refreshRouteData();
        const curTid = get().player.track_id;
        if (curTid && trackIds.includes(curTid)) {
          void get().loadLyrics(curTid);
        }
      } catch (err) {
        notify('error', '批量刮削失败', humanizeError(err));
      } finally {
        window.setTimeout(() => {
          set((s) => (s.batchScrapeProgress?.finished ? { batchScrapeProgress: null } : {}));
        }, 3500);
      }
    },
    cancelBatchScrape: async () => {
      if (api.runtime !== 'tauri') return;
      try {
        await invoke('scraper_cancel_batch');
      } catch {
        // ignore cancel errors
      }
    },
  };

  return store;
});
