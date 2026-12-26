import { useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import {
  Disc3,
  ListMusic,
  Mic2,
  MicVocal,
  Moon,
  Palette,
  Play,
  RefreshCw,
  Search,
  Settings2,
  Sun,
  Timer,
  X,
} from 'lucide-react';
import { api } from '../lib/api';
import { useAppStore } from '../store/useAppStore';
import { useI18n } from '../lib/i18n';
import { THEME_SKINS } from '../lib/theme';
import { cx } from '../lib/format';
import type { AlbumSummary, ArtistSummary, Track } from '../types';

interface PaletteItem {
  id: string;
  group: string;
  title: string;
  subtitle?: string;
  icon: React.ReactNode;
  run: () => void;
}

export function CommandPalette() {
  const { lang, tx } = useI18n();
  const open = useAppStore((s) => s.commandPaletteOpen);
  const setOpen = useAppStore((s) => s.setCommandPaletteOpen);
  const playlists = useAppStore((s) => s.playlists);
  const navigate = useAppStore((s) => s.navigate);
  const playTrack = useAppStore((s) => s.playTrack);
  const setImmersive = useAppStore((s) => s.setImmersive);
  const immersiveOpen = useAppStore((s) => s.immersiveOpen);
  const lyricsWindow = useAppStore((s) => s.lyricsWindow);
  const updateLyricsWindow = useAppStore((s) => s.updateLyricsWindow);
  const setTheme = useAppStore((s) => s.setTheme);
  const setThemeSkin = useAppStore((s) => s.setThemeSkin);
  const theme = useAppStore((s) => (s.settings.appearance.theme === 'light' ? 'light' : 'dark'));
  const startScanEnabled = useAppStore((s) => s.startScanEnabled);
  const setSleepTimerMinutes = useAppStore((s) => s.setSleepTimerMinutes);
  const setSleepTimerTrackEnd = useAppStore((s) => s.setSleepTimerTrackEnd);
  const setShortcutsModalOpen = useAppStore((s) => s.setShortcutsModalOpen);

  const [query, setQuery] = useState('');
  const [tracks, setTracks] = useState<Track[]>([]);
  const [albums, setAlbums] = useState<AlbumSummary[]>([]);
  const [artists, setArtists] = useState<ArtistSummary[]>([]);
  const [activeIdx, setActiveIdx] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) {
      setQuery('');
      setTracks([]);
      setAlbums([]);
      setArtists([]);
      setActiveIdx(0);
      return;
    }
    const raf = window.requestAnimationFrame(() => inputRef.current?.focus());
    return () => window.cancelAnimationFrame(raf);
  }, [open]);

  useEffect(() => {
    if (!open) return undefined;
    const trimmed = query.trim();
    if (!trimmed) {
      setTracks([]);
      setAlbums([]);
      setArtists([]);
      return undefined;
    }
    let alive = true;
    const timer = window.setTimeout(() => {
      const browse = { search: trimmed, limit: 6, offset: 0 };
      void Promise.all([
        api.libraryQueryTracks({ search: trimmed, filter: 'all', sort: 'title', descending: false, limit: 6, offset: 0 }).catch(() => ({ tracks: [] as Track[], total: 0 })),
        api.libraryListAlbums(browse).catch(() => [] as AlbumSummary[]),
        api.libraryListArtists(browse).catch(() => [] as ArtistSummary[]),
      ]).then(([tRes, aRes, arRes]) => {
        if (!alive) return;
        setTracks(tRes.tracks);
        setAlbums(aRes);
        setArtists(arRes);
      });
    }, 140);
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, [open, query]);

  const items = useMemo<PaletteItem[]>(() => {
    const out: PaletteItem[] = [];
    const q = query.trim().toLowerCase();
    const close = () => setOpen(false);

    if (tracks.length > 0) {
      const ids = tracks.map((t) => t.id);
      for (const tr of tracks) {
        out.push({
          id: `track:${tr.id}`,
          group: tx('曲目', 'Tracks', '曲'),
          title: tr.title,
          subtitle: `${tr.artists.join(' / ') || tx('未知歌手', 'Unknown', '不明')}${tr.album ? ` · ${tr.album}` : ''}`,
          icon: <Play size={15} />,
          run: () => { void playTrack(tr.id, ids); close(); },
        });
      }
    }
    for (const al of albums) {
      out.push({
        id: `album:${al.key}`,
        group: tx('专辑', 'Albums', 'アルバム'),
        title: al.album,
        subtitle: `${al.album_artist ?? tx('未知歌手', 'Unknown', '不明')} · ${al.track_count} ${tx('首', 'tracks', '曲')}`,
        icon: <Disc3 size={15} />,
        run: () => { navigate({ name: 'album', key: al.key }); close(); },
      });
    }
    for (const ar of artists) {
      out.push({
        id: `artist:${ar.id}`,
        group: tx('歌手', 'Artists', 'アーティスト'),
        title: ar.name,
        subtitle: `${ar.album_count} ${tx('张专辑', 'albums', 'アルバム')} · ${ar.track_count} ${tx('首', 'tracks', '曲')}`,
        icon: <Mic2 size={15} />,
        run: () => { navigate({ name: 'artist', artist: ar.name }); close(); },
      });
    }
    const matchingPlaylists = q
      ? playlists.filter((pl) => pl.name.toLowerCase().includes(q))
      : playlists.slice(0, 4);
    for (const pl of matchingPlaylists) {
      out.push({
        id: `pl:${pl.id}`,
        group: tx('歌单', 'Playlists', 'プレイリスト'),
        title: pl.name,
        subtitle: `${pl.track_count} ${tx('首曲目', 'tracks', '曲')}`,
        icon: <ListMusic size={15} />,
        run: () => { navigate({ name: 'playlist', id: pl.id }); close(); },
      });
    }

    const actions: PaletteItem[] = [
      {
        id: 'act:immersive',
        group: tx('快捷操作', 'Quick Actions', 'クイック操作'),
        title: immersiveOpen ? tx('退出沉浸歌词', 'Exit Immersive Lyrics', '没入歌詞を閉じる') : tx('打开沉浸歌词', 'Open Immersive Lyrics', '没入歌詞を開く'),
        subtitle: 'F',
        icon: <MicVocal size={15} />,
        run: () => { void setImmersive(!immersiveOpen); close(); },
      },
      {
        id: 'act:desktop-lyrics',
        group: tx('快捷操作', 'Quick Actions', 'クイック操作'),
        title: lyricsWindow.enabled ? tx('关闭桌面歌词', 'Hide Desktop Lyrics', 'デスクトップ歌詞を隠す') : tx('开启桌面歌词', 'Show Desktop Lyrics', 'デスクトップ歌詞を表示'),
        subtitle: 'L',
        icon: <MicVocal size={15} />,
        run: () => { void updateLyricsWindow({ enabled: !lyricsWindow.enabled }); close(); },
      },
      {
        id: 'act:theme-mode',
        group: tx('快捷操作', 'Quick Actions', 'クイック操作'),
        title: theme === 'dark' ? tx('切换为浅色模式', 'Switch to Light Mode', 'ライトモードへ切替') : tx('切换为深色模式', 'Switch to Dark Mode', 'ダークモードへ切替'),
        icon: theme === 'dark' ? <Sun size={15} /> : <Moon size={15} />,
        run: () => { void setTheme(theme === 'dark' ? 'light' : 'dark'); close(); },
      },
      {
        id: 'act:scan',
        group: tx('快捷操作', 'Quick Actions', 'クイック操作'),
        title: tx('立即增量扫描全部音源', 'Scan All Enabled Sources', '有効な音源を差分スキャン'),
        icon: <RefreshCw size={15} />,
        run: () => {
          void startScanEnabled();
          close();
        },
      },
      {
        id: 'act:sleep-30',
        group: tx('快捷操作', 'Quick Actions', 'クイック操作'),
        title: tx('睡眠定时：30 分钟后暂停', 'Sleep Timer: 30 minutes', 'スリープタイマー：30分'),
        icon: <Timer size={15} />,
        run: () => { setSleepTimerMinutes(30); close(); },
      },
      {
        id: 'act:sleep-track',
        group: tx('快捷操作', 'Quick Actions', 'クイック操作'),
        title: tx('睡眠定时：播完当前曲目', 'Sleep Timer: After current track', 'スリープタイマー：曲終了後'),
        icon: <Timer size={15} />,
        run: () => { setSleepTimerTrackEnd(); close(); },
      },
      {
        id: 'act:shortcuts',
        group: tx('快捷操作', 'Quick Actions', 'クイック操作'),
        title: tx('查看快捷键一览', 'Keyboard Shortcuts', 'ショートカット一覧'),
        subtitle: '?',
        icon: <Settings2 size={15} />,
        run: () => { close(); setShortcutsModalOpen(true); },
      },
      {
        id: 'act:settings-providers',
        group: tx('快捷操作', 'Quick Actions', 'クイック操作'),
        title: tx('设置：音源与网盘', 'Settings: Sources & Cloud', '設定：音源とクラウド'),
        icon: <Settings2 size={15} />,
        run: () => { navigate({ name: 'settings', section: 'providers' }); close(); },
      },
      {
        id: 'act:settings-dsp',
        group: tx('快捷操作', 'Quick Actions', 'クイック操作'),
        title: tx('设置：调音与音效 (EQ)', 'Settings: EQ & Spatial DSP', '設定：イコライザー・音響'),
        icon: <Settings2 size={15} />,
        run: () => { navigate({ name: 'settings', section: 'dsp' }); close(); },
      },
    ];

    for (const skin of THEME_SKINS) {
      const label = lang === 'en-US' ? skin.label.en : lang === 'ja-JP' ? skin.label.ja : skin.label.zh;
      actions.push({
        id: `theme:${skin.id}`,
        group: tx('切换主题世界', 'Switch World Theme', 'テーマ切替'),
        title: `${skin.badge} ${label}`,
        subtitle: skin.mode === 'dark' ? tx('深色', 'Dark', 'ダーク') : tx('浅色', 'Light', 'ライト'),
        icon: <Palette size={15} />,
        run: () => { void setThemeSkin(skin.id); close(); },
      });
    }

    const filteredActions = q
      ? actions.filter((a) => `${a.title} ${a.subtitle ?? ''} ${a.group}`.toLowerCase().includes(q))
      : actions;
    out.push(...filteredActions);
    return out;
  }, [tracks, albums, artists, playlists, query, lang, immersiveOpen, lyricsWindow.enabled, theme, playTrack, navigate, setImmersive, updateLyricsWindow, setTheme, setThemeSkin, startScanEnabled, setSleepTimerMinutes, setSleepTimerTrackEnd, setShortcutsModalOpen, setOpen, tx]);

  useEffect(() => {
    setActiveIdx(0);
  }, [query, items.length]);

  useEffect(() => {
    if (!open) return;
    const node = listRef.current?.querySelector<HTMLButtonElement>(`[data-cp-idx="${activeIdx}"]`);
    node?.scrollIntoView({ block: 'nearest' });
  }, [activeIdx, open]);

  if (!open) return null;

  return createPortal(
    <div className="sonora-modal-layer" onMouseDown={(e) => { if (e.target === e.currentTarget) setOpen(false); }}>
      <div className="command-palette" role="dialog" aria-modal="true" aria-label={tx('命令面板与快速跳转', 'Command Palette', 'コマンドパレット')}>
        <div className="command-palette-input-row">
          <Search size={18} className="opacity-60 shrink-0" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === 'Escape') {
                e.preventDefault();
                e.stopPropagation();
                setOpen(false);
              } else if (e.key === 'ArrowDown') {
                e.preventDefault();
                setActiveIdx((i) => Math.min(Math.max(0, items.length - 1), i + 1));
              } else if (e.key === 'ArrowUp') {
                e.preventDefault();
                setActiveIdx((i) => Math.max(0, i - 1));
              } else if (e.key === 'Enter' && items[activeIdx]) {
                e.preventDefault();
                items[activeIdx].run();
              }
            }}
            placeholder={tx('搜索曲目、专辑、歌手、主题或操作…', 'Search tracks, albums, artists, themes or actions…', '曲・アルバム・テーマ・操作を検索…')}
            autoComplete="off"
            spellCheck={false}
          />
          <button type="button" className="sonora-icon-btn is-soft" onClick={() => setOpen(false)} aria-label={tx('关闭', 'Close', '閉じる')}>
            <X size={16} />
          </button>
        </div>
        <div className="command-palette-list" ref={listRef}>
          {items.length === 0 ? (
            <p className="command-palette-empty">{tx('没有匹配的结果', 'No matching results', '該当する結果がありません')}</p>
          ) : (
            items.map((item, idx) => {
              const showGroup = idx === 0 || items[idx - 1].group !== item.group;
              return (
                <div key={item.id}>
                  {showGroup && <p className="command-palette-group">{item.group}</p>}
                  <button
                    type="button"
                    data-cp-idx={idx}
                    className={cx('command-palette-item', idx === activeIdx && 'is-active')}
                    onMouseEnter={() => setActiveIdx(idx)}
                    onClick={item.run}
                  >
                    <span className="command-palette-item-icon">{item.icon}</span>
                    <span className="min-w-0 flex-1 text-left">
                      <strong className="block truncate">{item.title}</strong>
                      {item.subtitle && <small className="block truncate">{item.subtitle}</small>}
                    </span>
                  </button>
                </div>
              );
            })
          )}
        </div>
        <div className="command-palette-foot">
          <span><kbd>↑</kbd><kbd>↓</kbd> {tx('选择', 'Navigate', '移動')}</span>
          <span><kbd>↵</kbd> {tx('执行', 'Run', '実行')}</span>
          <span><kbd>Esc</kbd> {tx('关闭', 'Close', '閉じる')}</span>
        </div>
      </div>
    </div>,
    document.body,
  );
}
