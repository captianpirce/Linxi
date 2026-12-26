import './index.css';
import { lazy, Suspense, useEffect, useState } from 'react';
import { AlertTriangle, FolderDown, LoaderCircle, RefreshCw } from 'lucide-react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { useAppStore, routeKeyOf } from './store/useAppStore';
import { Sidebar, MobileSidebarDrawer } from './components/Sidebar';
import { TopBar } from './components/TopBar';
import { LibraryView } from './components/LibraryView';
import {
  AlbumDetailView,
  AlbumsView,
  ArtistDetailView,
  ArtistsView,
  FavoritesView,
  FolderDetailView,
  FoldersView,
  GenreDetailView,
  GenresView,
  RecentView,
  SearchView,
} from './components/CollectionViews';
import { PlaylistDetailView, PlaylistsView } from './components/PlaylistViews';
import { PlayerDock } from './components/PlayerDock';
import { AddToPlaylistModal, BatchScrapePill, ConfirmDialog, ToastStack } from './components/Overlays';
import { StarlineBackdrop } from './components/StarlineBackdrop';
import { trimArtworkCache } from './components/Cover';
import { api } from './lib/api';
import { useI18n } from './lib/i18n';
import type { Route } from './types';

const SettingsView = lazy(() => import('./components/SettingsView').then((m) => ({ default: m.SettingsView })));
const ImmersiveLyrics = lazy(() => import('./components/ImmersiveLyrics').then((m) => ({ default: m.ImmersiveLyrics })));
const ProviderModal = lazy(() => import('./components/ProviderModal').then((m) => ({ default: m.ProviderModal })));
const FolderPickerModal = lazy(() => import('./components/FolderPickerModal').then((m) => ({ default: m.FolderPickerModal })));
const CommandPalette = lazy(() => import('./components/CommandPalette').then((m) => ({ default: m.CommandPalette })));
const ShortcutsModal = lazy(() => import('./components/ShortcutsModal').then((m) => ({ default: m.ShortcutsModal })));
const TrackInfoModal = lazy(() => import('./components/TrackInfoModal').then((m) => ({ default: m.TrackInfoModal })));
const ScrapeModal = lazy(() => import('./components/ScrapeModal').then((m) => ({ default: m.ScrapeModal })));

function renderRoute(route: Route) {
  switch (route.name) {
    case 'library':
      return <LibraryView />;
    case 'folders':
      return <FoldersView />;
    case 'folder':
      return <FolderDetailView path={route.path} label={route.label} />;
    case 'albums':
      return <AlbumsView />;
    case 'album':
      return <AlbumDetailView albumKey={route.key} />;
    case 'genres':
      return <GenresView />;
    case 'genre':
      return <GenreDetailView genre={route.genre} />;
    case 'artists':
      return <ArtistsView />;
    case 'artist':
      return <ArtistDetailView artistName={route.artist} />;
    case 'recent':
      return <RecentView />;
    case 'favorites':
      return <FavoritesView />;
    case 'playlists':
      return <PlaylistsView />;
    case 'playlist':
      return <PlaylistDetailView playlistId={route.id} />;
    case 'search':
      return <SearchView query={route.query} />;
    case 'settings':
      return (
        <Suspense fallback={<div className="boot-status" style={{ padding: 32 }}><LoaderCircle size={16} className="animate-spin" /></div>}>
          <SettingsView />
        </Suspense>
      );
    default:
      return <LibraryView />;
  }
}

function isTypingTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return true;
  if (target.isContentEditable) return true;
  return Boolean(target.closest('input, textarea, select, [contenteditable="true"], [role="textbox"], [role="slider"], [role="combobox"]'));
}

function isInteractiveTarget(target: EventTarget | null): boolean {
  if (isTypingTarget(target)) return true;
  if (!(target instanceof HTMLElement)) return false;
  return Boolean(target.closest('button, a[href], [role="button"], [role="menuitem"], [role="tab"], [role="switch"], [role="checkbox"], [role="radio"]'));
}

function hasBlockingOverlayOpen(): boolean {
  return Boolean(
    document.querySelector(
      '[role="dialog"][aria-modal="true"]:not(.immersive), [role="alertdialog"], [role="menu"], .sonora-modal-layer, .imm-style-popover, .imm-source-pop, .track-context-menu',
    ),
  );
}

function BootScreen() {
  const { tx } = useI18n();
  return (
    <div className="boot-screen">
      <div className="boot-glow" aria-hidden="true" />
      <div className="boot-brand">
        <span className="boot-logo" aria-hidden="true">
          <svg viewBox="0 0 64 64" fill="none">
            <rect width="64" height="64" rx="18" fill="url(#bootGrad)" />
            <defs>
              <linearGradient id="bootGrad" x1="6" y1="6" x2="58" y2="58" gradientUnits="userSpaceOnUse">
                <stop stopColor="var(--starline-a, #72d6ff)" />
                <stop offset="1" stopColor="var(--starline-b, #a98bff)" />
              </linearGradient>
            </defs>
            <path d="M32 13 L35.8 28.2 L51 32 L35.8 35.8 L32 51 L28.2 35.8 L13 32 L28.2 28.2 Z" fill="#07101f" opacity="0.92" />
            <circle cx="32" cy="32" r="3.4" fill="white" />
          </svg>
        </span>
        <div>
          <h1>聆汐 · Linxi</h1>
          <p>{tx('聆汐 · 多源无损音乐', 'Linxi · Multi-Source Lossless Music', 'Linxi · マルチソースロスレス音楽')}</p>
        </div>
      </div>
      <div className="boot-progress"><span /></div>
      <p className="boot-status"><LoaderCircle size={14} className="animate-spin" /> {tx('正在整理你的音乐库…', 'Preparing your music library…', 'ミュージックライブラリを準備中…')}</p>
    </div>
  );
}

export default function App() {
  const { tx } = useI18n();
  const init = useAppStore((state) => state.init);
  const ready = useAppStore((state) => state.ready);
  const initializing = useAppStore((state) => state.initializing);
  const bootError = useAppStore((state) => state.bootError);
  const route = useAppStore((state) => state.route);
  const runtime = useAppStore((state) => state.runtime);
  const [draggingFiles, setDraggingFiles] = useState(false);

  useEffect(() => {
    void init();
  }, [init]);

  // Native file/folder drag-and-drop import into local library (tauri runtime).
  useEffect(() => {
    if (runtime !== 'tauri') return undefined;
    let alive = true;
    let unlisten: (() => void) | null = null;
    const AUDIO_EXT_RE = /\.(flac|mp3|wav|m4a|m4b|alac|aac|ogg|oga|opus|wma|ape|aiff?|wv|dsf)$/i;
    void getCurrentWindow()
      .onDragDropEvent((event) => {
        if (!alive) return;
        const type = event.payload.type;
        if (type === 'enter' || type === 'over') {
          setDraggingFiles(true);
        } else if (type === 'leave') {
          setDraggingFiles(false);
        } else if (type === 'drop') {
          setDraggingFiles(false);
          const rawPaths = event.payload.paths ?? [];
          if (rawPaths.length === 0) return;
          const norm = (p: string) => p.replace(/[\\/]+$/, '').toLowerCase();
          const seen = new Set<string>();
          const folderPaths: string[] = [];
          for (const item of rawPaths) {
            const folderPath = AUDIO_EXT_RE.test(item)
              ? item.replace(/[\\/][^\\/]+$/, '')
              : item;
            if (!folderPath) continue;
            const key = norm(folderPath);
            if (!seen.has(key)) {
              seen.add(key);
              folderPaths.push(folderPath);
            }
          }
          if (folderPaths.length === 0) return;
          const state = useAppStore.getState();
          void (async () => {
            try {
              const targetIds: string[] = [];
              for (const folderPath of folderPaths) {
                const existing = useAppStore
                  .getState()
                  .providers.find(
                    (p) => p.category === 'local' && norm(String(p.config.path ?? '')) === norm(folderPath),
                  );
                const target =
                  existing ??
                  (await state.saveProvider(null, {
                    category: 'local',
                    subtype: 'local',
                    display_name: folderPath.split(/[\\/]/).filter(Boolean).pop() || '本地拖入目录',
                    config: { path: folderPath },
                    enabled: true,
                    priority: 100,
                  }));
                targetIds.push(target.id);
              }
              state.pushToast(
                'info',
                tx(`正在导入 ${folderPaths.length} 个拖入目录`, `Importing ${folderPaths.length} dropped folder(s)`, `${folderPaths.length} 件のフォルダを取込中`),
                folderPaths[0],
              );
              for (const id of targetIds) {
                await state.startScan({
                  provider_id: id,
                  mode: 'incremental',
                  folder: null,
                  reread_tags: false,
                });
              }
            } catch (err) {
              state.pushToast('error', tx('导入目录失败', 'Import folder failed', 'フォルダ取込に失敗しました'), err instanceof Error ? err.message : String(err));
            }
          })();
        }
      })
      .then((off) => {
        if (alive) unlisten = off;
        else off();
      })
      .catch(() => {});
    return () => {
      alive = false;
      unlisten?.();
    };
  }, [runtime]);

  // Freeze CSS animations/transitions and trim cover cache when minimized or hidden.
  useEffect(() => {
    const applyHidden = (hidden: boolean) => {
      document.documentElement.dataset.hidden = hidden ? 'true' : 'false';
      window.dispatchEvent(new CustomEvent('linxi:visibility', { detail: { hidden } }));
      if (hidden) trimArtworkCache(12);
    };
    const syncHidden = () => applyHidden(document.hidden);
    syncHidden();
    document.addEventListener('visibilitychange', syncHidden);

    let alive = true;
    let offVis: (() => void) | null = null;
    if (runtime === 'tauri') {
      void api
        .subscribe('window:visibility', (payload: unknown) => {
          if (!alive) return;
          const hidden = Boolean((payload as { hidden?: boolean } | null)?.hidden);
          applyHidden(hidden);
        })
        .then((unsub) => {
          if (alive) offVis = unsub;
          else unsub();
        })
        .catch(() => {});
    }
    return () => {
      alive = false;
      document.removeEventListener('visibilitychange', syncHidden);
      offVis?.();
    };
  }, [runtime]);

  const scrollKey = route.name === 'settings' ? 'settings' : routeKeyOf(route);
  useEffect(() => {
    const scroller = document.getElementById('app-content');
    if (scroller) scroller.scrollTo({ top: 0, behavior: 'auto' });
    else window.scrollTo({ top: 0, behavior: 'auto' });
  }, [scrollKey]);

  // Global shortcuts: Space, ArrowLeft/Right, Shift+ArrowLeft/Right, ArrowUp/Down, M, F, Escape, L (plus ⌘/Ctrl+K search)
  // and mouse side buttons (3/4) for history navigation.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const state = useAppStore.getState();
      if (!state.ready) return;
      const key = event.key;

      if ((event.ctrlKey || event.metaKey) && !event.altKey && key.toLowerCase() === 'k') {
        event.preventDefault();
        state.setCommandPaletteOpen(!state.commandPaletteOpen);
        return;
      }

      if (hasBlockingOverlayOpen()) return;
      if (isInteractiveTarget(event.target)) return;
      if (event.ctrlKey || event.metaKey || event.altKey) return;

      if (key === '?') {
        event.preventDefault();
        state.setShortcutsModalOpen(true);
        return;
      }

      if (event.shiftKey && key === 'ArrowLeft') {
        event.preventDefault();
        void state.previousTrack();
        return;
      }
      if (event.shiftKey && key === 'ArrowRight') {
        event.preventDefault();
        void state.nextTrack();
        return;
      }
      if (event.shiftKey) return;

      if (key === ' ' || event.code === 'Space') {
        event.preventDefault();
        if (!event.repeat) void state.togglePlay();
        return;
      }
      if (key === 'ArrowLeft') {
        event.preventDefault();
        if (state.player.track_id && state.player.duration_ms > 0) void state.seekBy(-5000);
        return;
      }
      if (key === 'ArrowRight') {
        event.preventDefault();
        if (state.player.track_id && state.player.duration_ms > 0) void state.seekBy(5000);
        return;
      }
      if (key === 'ArrowUp') {
        event.preventDefault();
        if (state.player.muted) void state.toggleMuted();
        void state.setVolume(Math.min(1, state.player.volume + 0.05));
        return;
      }
      if (key === 'ArrowDown') {
        event.preventDefault();
        void state.setVolume(Math.max(0, state.player.volume - 0.05));
        return;
      }
      if (key === 'Escape') {
        if (state.immersiveOpen) {
          event.preventDefault();
          void state.setImmersive(false);
        }
        return;
      }
      const lower = key.toLowerCase();
      if (lower === 'm') {
        event.preventDefault();
        if (!event.repeat) void state.toggleMuted();
        return;
      }
      if (lower === 'f') {
        if (state.immersiveOpen || state.player.track_id) {
          event.preventDefault();
          if (!event.repeat) void state.setImmersive(!state.immersiveOpen);
        }
        return;
      }
      if (lower === 'l') {
        event.preventDefault();
        if (!event.repeat) {
          const next = !state.lyricsWindow.enabled;
          void state.updateLyricsWindow({ enabled: next });
          if (state.runtime === 'demo' && next) {
            state.pushToast('info', '桌面歌词已开启', '浏览器演示可在 设置 → 桌面歌词 中预览 7 种样式');
          }
        }
      }
    };
    const onMouseUp = (event: MouseEvent) => {
      if (event.button === 3) {
        event.preventDefault();
        useAppStore.getState().back();
      } else if (event.button === 4) {
        event.preventDefault();
        useAppStore.getState().forward();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    window.addEventListener('mouseup', onMouseUp);
    return () => {
      window.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('mouseup', onMouseUp);
    };
  }, []);

  if (!ready && (initializing || !bootError)) return <BootScreen />;

  return (
    <div className="app-shell">
      <StarlineBackdrop />
      <Sidebar />
      <MobileSidebarDrawer />
      <div className="app-main">
        <TopBar />
        <main className="app-content" id="app-content" aria-label={tx('聆汐 · Linxi 主内容', 'Linxi main content', 'Linxi メインコンテンツ')}>
          {bootError && (
            <div className="boot-error-banner" role="alert">
              <span className="boot-error-icon"><AlertTriangle size={18} /></span>
              <div className="min-w-0 flex-1">
                <strong>{tx('无法完成后端初始化', 'Backend initialization failed', 'バックエンドの初期化に失敗しました')}</strong>
                <p>{bootError}</p>
              </div>
              <button type="button" className="sonora-btn is-soft is-sm" onClick={() => window.location.reload()}>
                <RefreshCw size={14} /> {tx('重试连接', 'Retry', '再試行')}
              </button>
            </div>
          )}
          <div key={scrollKey} className="view-enter">
            {renderRoute(route)}
          </div>
          {runtime === 'demo' && (
            <p className="demo-footnote">{tx('浏览器演示适配器 · 当前界面使用内置示例曲库与模拟播放，不会访问真实文件、网络或音频设备', 'Browser demo adapter · Using built-in sample tracks and simulated playback.', 'ブラウザデモモード · 内蔵サンプル楽曲とシミュレーション再生を使用中。')}</p>
          )}
        </main>
      </div>
      <PlayerDock />
      <Suspense fallback={null}>
        <ImmersiveLyrics />
        <ProviderModal />
        <FolderPickerModal />
        <CommandPalette />
        <ShortcutsModal />
        <TrackInfoModal />
        <ScrapeModal />
      </Suspense>
      <AddToPlaylistModal />
      <ConfirmDialog />
      <BatchScrapePill />
      <ToastStack />
      {draggingFiles && (
        <div className="drop-overlay" aria-live="polite">
          <div className="drop-overlay-card">
            <FolderDown size={36} />
            <strong>{tx('松开即可导入本地音乐目录', 'Drop to import local music folder', 'ドロップしてローカル音楽フォルダを取り込む')}</strong>
            <span>{tx('自动添加音源并启动增量扫描', 'Automatically adds the source and starts an incremental scan', '音源を自動追加して増分スキャンを開始します')}</span>
          </div>
        </div>
      )}
    </div>
  );
}
