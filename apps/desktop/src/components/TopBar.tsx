import { useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  Check,
  Copy,
  HardDrive,
  LoaderCircle,
  Menu,
  Minimize2,
  Minus,
  Moon,
  Palette,
  RefreshCw,
  Settings2,
  Square,
  Sun,
  X,
} from 'lucide-react';
import { useAppStore } from '../store/useAppStore';
import { useI18n, type UiStrings } from '../lib/i18n';
import type { AlbumSummary, Route } from '../types';
import { ACCENT_PRESETS, THEME_SKINS, accentPresetText, getThemeSkinDef, normalizeHex } from '../lib/theme';
import { api } from '../lib/api';
import { cx } from '../lib/format';

function albumTitleFromKey(key: string): string {
  const unitSep = key.indexOf('\u001f');
  if (unitSep >= 0) {
    return key.slice(unitSep + 1) || key;
  }
  const pipe = key.indexOf('|');
  if (pipe >= 0) {
    return key.slice(0, pipe) || key;
  }
  return key;
}

function titleForRoute(
  route: Route,
  t: UiStrings,
  playlistName?: string,
  albumDetail?: { album: AlbumSummary | null } | null,
): { title: string; subtitle: string } {
  switch (route.name) {
    case 'library':
      return { title: t.pageLibrary, subtitle: t.pageLibrarySub };
    case 'folders':
      return { title: t.pageFolders, subtitle: t.pageFoldersSub };
    case 'folder':
      return { title: route.label, subtitle: t.pageFolders };
    case 'albums':
      return { title: t.pageAlbums, subtitle: t.pageAlbumsSub };
    case 'album': {
      const parsedTitle = albumTitleFromKey(route.key);
      const summary = albumDetail?.album;
      const matches =
        summary != null &&
        (summary.key === route.key ||
          summary.album === parsedTitle ||
          summary.album.toLowerCase() === parsedTitle.toLowerCase());
      return {
        title: matches ? summary.album : parsedTitle,
        subtitle: (matches && summary.album_artist) || t.pageAlbums,
      };
    }
    case 'genres':
      return { title: t.pageGenres, subtitle: t.pageGenresSub };
    case 'genre':
      return { title: route.genre, subtitle: t.pageGenres };
    case 'artists':
      return { title: t.pageArtists, subtitle: t.pageArtistsSub };
    case 'artist':
      return { title: route.artist, subtitle: t.pageArtists };
    case 'recent':
      return { title: t.pageRecent, subtitle: t.pageRecentSub };
    case 'favorites':
      return { title: t.pageFavorites, subtitle: t.pageFavoritesSub };
    case 'playlists':
      return { title: t.pagePlaylists, subtitle: t.pagePlaylistsSub };
    case 'playlist':
      return { title: playlistName ?? t.pagePlaylists, subtitle: t.navMine };
    case 'search':
      return { title: t.pageSearch, subtitle: `“${route.query}”` };
    case 'settings':
      return { title: t.pageSettings, subtitle: t.pageSettingsSub };
    default:
      return { title: '聆汐 · Linxi', subtitle: '' };
  }
}

export function TopBar() {
  const { lang, t, tx } = useI18n();
  const route = useAppStore((state) => state.route);
  const historyIndex = useAppStore((state) => state.historyIndex);
  const historyLength = useAppStore((state) => state.history.length);
  const back = useAppStore((state) => state.back);
  const forward = useAppStore((state) => state.forward);
  const navigate = useAppStore((state) => state.navigate);
  const setDrawerOpen = useAppStore((state) => state.setDrawerOpen);
  const providers = useAppStore((state) => state.providers);
  const cloudChannels = useAppStore((state) => state.cloudChannels);
  const scanning = useAppStore((state) => state.scanning);
  const scanRun = useAppStore((state) => state.scanRun);
  const startScanEnabled = useAppStore((state) => state.startScanEnabled);
  const cancelScan = useAppStore((state) => state.cancelScan);
  const settings = useAppStore((state) => state.settings);
  const setTheme = useAppStore((state) => state.setTheme);
  const setThemeSkin = useAppStore((state) => state.setThemeSkin);
  const setAccentPreset = useAppStore((state) => state.setAccentPreset);
  const setCustomAccent = useAppStore((state) => state.setCustomAccent);
  const settingsUpdate = useAppStore((state) => state.settingsUpdate);
  const playlists = useAppStore((state) => state.playlists);
  const albumDetail = useAppStore((state) => state.albumDetail);
  const runtime = useAppStore((state) => state.runtime);
  const [themeOpen, setThemeOpen] = useState(false);
  const [maximized, setMaximized] = useState(false);
  const themeRef = useRef<HTMLDivElement>(null);

  const theme = settings.appearance.theme === 'dark' ? 'dark' : 'light';
  const currentSkin = settings.appearance.theme_skin ?? (theme === 'dark' ? 'starline_night' : 'antigravity_prism');
  const accentColor = normalizeHex(settings.appearance.accent_color) ?? getThemeSkinDef(currentSkin, theme).defaultAccent;
  const playlistName = route.name === 'playlist' ? playlists.find((p) => p.id === route.id)?.name : undefined;
  const meta = titleForRoute(route, t, playlistName, albumDetail);

  const online = useMemo(() => {
    const local = providers.filter((p) => p.category === 'local');
    const localActive = local.length === 0 || local.some((p) => p.enabled);
    const nasEnabled = providers.filter((p) => p.category === 'nas' && p.enabled);
    const nasOnline = nasEnabled.some((p) => p.online_state === 'online');
    const cloudOnline = cloudChannels.filter((channel) => channel.online).length;
    return {
      localActive,
      nasLabel: nasOnline ? tx('NAS 在线', 'NAS Online', 'NAS 接続済') : nasEnabled.length > 0 ? tx('NAS 待连接', 'NAS Offline', 'NAS 未接続') : tx('NAS 未配置', 'No NAS', 'NAS 未設定'),
      nasOnline,
      cloudOnline,
    };
  }, [providers, cloudChannels, lang]);

  useEffect(() => {
    if (!themeOpen) return undefined;
    const onPointerDown = (event: PointerEvent) => {
      if (themeRef.current && !themeRef.current.contains(event.target as Node)) setThemeOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setThemeOpen(false);
    };
    document.addEventListener('pointerdown', onPointerDown);
    document.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('pointerdown', onPointerDown);
      document.removeEventListener('keydown', onKeyDown);
    };
  }, [themeOpen]);

  const quickScan = () => {
    void startScanEnabled();
  };

  const handleHeaderMouseDown = (event: React.MouseEvent<HTMLElement>) => {
    if (event.button !== 0 || runtime !== 'tauri') return;
    const el = event.target as Element | null;
    if (el?.closest('button, a, input, select, [role="dialog"]')) return;
    void api.windowStartDragging();
  };

  const handleHeaderDoubleClick = (event: React.MouseEvent<HTMLElement>) => {
    if (runtime !== 'tauri') return;
    const el = event.target as Element | null;
    if (el?.closest('button, a, input, select, [role="dialog"]')) return;
    void api.windowToggleMaximize().then(setMaximized).catch(() => {});
  };

  return (
    <header className="topbar" onMouseDown={handleHeaderMouseDown} onDoubleClick={handleHeaderDoubleClick}>
      <button type="button" className="sonora-icon-btn topbar-menu-btn" onClick={() => setDrawerOpen(true)} aria-label={tx('打开导航菜单', 'Open navigation menu', 'ナビゲーションメニューを開く')}>
        <Menu size={19} />
      </button>

      <div className="topbar-history" role="group" aria-label={tx('页面历史', 'Page history', 'ページ履歴')}>
        <button type="button" className="sonora-icon-btn is-soft" onClick={back} disabled={historyIndex <= 0} aria-label={tx('返回上一页', 'Go back', '前のページへ戻る')} title={tx('返回', 'Back', '戻る')}>
          <ArrowLeft size={18} />
        </button>
        <button type="button" className="sonora-icon-btn is-soft" onClick={forward} disabled={historyIndex >= historyLength - 1} aria-label={tx('前进到下一页', 'Go forward', '次のページへ進む')} title={tx('前进', 'Forward', '進む')}>
          <ArrowRight size={18} />
        </button>
      </div>

      <div className="topbar-title min-w-0">
        <h1 className="truncate">{meta.title}</h1>
        <p className="truncate">{meta.subtitle}</p>
      </div>

      <div className="topbar-spacer" />

      <div className={cx('topbar-scan', scanning && 'is-scanning')}>
        {scanning ? (
          <>
            <span className="topbar-scan-status" role="status" aria-live="polite">
              <LoaderCircle size={15} className="animate-spin" />
              <span className="topbar-scan-label">{tx('扫描中', 'Scanning', 'スキャン中')}</span>
              <span className="topbar-scan-count">{tx(`${scanRun?.listed ?? 0} 项`, `${scanRun?.listed ?? 0} items`, `${scanRun?.listed ?? 0} 件`)}</span>
            </span>
            <button type="button" className="topbar-scan-cancel" onClick={() => void cancelScan()} aria-label={tx('取消扫描', 'Cancel scan', 'スキャンを中止')} title={tx('取消扫描', 'Cancel scan', 'スキャンを中止')}>
              <X size={14} />
            </button>
            <span className="topbar-scan-progress" aria-hidden="true" />
          </>
        ) : (
          <button type="button" className="topbar-scan-btn" onClick={quickScan} title={tx('快速增量扫描所有已启用的音源', 'Quick incremental scan for all enabled sources', '有効なすべての音源を差分スキャン')}>
            <RefreshCw size={15} />
            <span className="topbar-scan-label">{t.incrementalScan}</span>
          </button>
        )}
      </div>

      <div
        className="topbar-online"
        title={tx(
          `本地音源${online.localActive ? '可用' : '已停用'}；${online.nasLabel}；云端通道 ${online.cloudOnline}/7 在线`,
          `Local ${online.localActive ? 'available' : 'disabled'}; ${online.nasLabel}; Cloud ${online.cloudOnline}/7 online`,
          `ローカル${online.localActive ? '利用可能' : '無効'}；${online.nasLabel}；クラウド ${online.cloudOnline}/7 オンライン`,
        )}
      >
        <span className="topbar-online-dot" aria-hidden="true" />
        <HardDrive size={14} className="topbar-online-icon" />
        <span className="topbar-online-text topbar-online-wide">
          {tx('本地', 'Local', 'ローカル')} · {online.nasLabel} · {tx('网盘', 'Cloud', 'クラウド')} ({online.cloudOnline}/7)
        </span>
        <span className="topbar-online-text topbar-online-compact">
          {tx('本地', 'Local', 'ローカル')} · {tx('网盘', 'Cloud', 'クラウド')} ({online.cloudOnline}/7)
        </span>
      </div>

      <div className="topbar-theme-wrap" ref={themeRef}>
        <button
          type="button"
          className={cx('sonora-icon-btn is-soft topbar-theme-btn', themeOpen && 'is-active')}
          onClick={() => setThemeOpen((value) => !value)}
          aria-label={tx('快速切换外观和主题色', 'Quickly switch appearance and accent color', '外観とアクセント色を切替')}
          aria-haspopup="dialog"
          aria-expanded={themeOpen}
          title={tx('主题与强调色', 'Themes & Accent', 'テーマとアクセント')}
        >
          <Palette size={18} />
          <span className="topbar-theme-color" style={{ background: accentColor }} />
        </button>
        {themeOpen && (
          <div className="theme-popover" role="dialog" aria-label={tx('快速主题', 'Quick Themes', 'クイックテーマ')}>
            <div className="theme-popover-head">
              <div>
                <p className="sonora-eyebrow">APPEARANCE</p>
                <h2>{tx('主题与音律配色', 'Themes & Palette', 'テーマと配色')}</h2>
              </div>
              <button type="button" className="sonora-icon-btn is-soft" onClick={() => setThemeOpen(false)} aria-label={tx('关闭主题面板', 'Close theme panel', 'テーマパネルを閉じる')}>
                <X size={16} />
              </button>
            </div>
            <div className="theme-mode-grid">
              <button
                type="button"
                className={cx('theme-mode-card is-light', theme === 'light' && 'is-active')}
                onClick={() => void setTheme('light')}
                aria-pressed={theme === 'light'}
              >
                <span className="theme-mode-preview">
                  <span className="theme-mode-preview-side" />
                  <span className="theme-mode-preview-main">
                    <b />
                    <b />
                    <b />
                  </span>
                </span>
                <span className="theme-mode-name"><Sun size={15} /> {tx('浅色', 'Light', 'ライト')}</span>
                {theme === 'light' && <Check size={15} className="theme-mode-check" />}
              </button>
              <button
                type="button"
                className={cx('theme-mode-card is-dark', theme === 'dark' && 'is-active')}
                onClick={() => void setTheme('dark')}
                aria-pressed={theme === 'dark'}
              >
                <span className="theme-mode-preview">
                  <span className="theme-mode-preview-side" />
                  <span className="theme-mode-preview-main">
                    <b />
                    <b />
                    <b />
                  </span>
                </span>
                <span className="theme-mode-name"><Moon size={15} /> {tx('深色', 'Dark', 'ダーク')}</span>
                {theme === 'dark' && <Check size={15} className="theme-mode-check" />}
              </button>
            </div>
            <div className="theme-section-title">
              <span>{tx('八大概念世界', '8 Visual Worlds', '8つの世界観')}</span>
            </div>
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(2, minmax(0, 1fr))', gap: 7, marginBottom: 12, maxHeight: 224, overflowY: 'auto', paddingRight: 2 }}>
              {THEME_SKINS.map((skin) => (
                <button
                  key={skin.id}
                  type="button"
                  onClick={() => void setThemeSkin(skin.id)}
                  className={cx('topbar-world-chip', currentSkin === skin.id && 'is-active')}
                  style={{ borderColor: currentSkin === skin.id ? skin.defaultAccent : undefined }}
                >
                  <img src={skin.artUrl} alt="" className="topbar-world-thumb" />
                  <span className="topbar-world-label">
                    <i>{skin.badge}</i>
                    {lang === 'en-US' ? skin.label.en : lang === 'ja-JP' ? skin.label.ja : skin.label.zh}
                  </span>
                </button>
              ))}
            </div>
            <label className="theme-ambient-row">
              <span>
                <strong>{tx('封面氛围微光', 'Cover Ambient Glow', 'ジャケット背景微光')}</strong>
                <small>{tx('沉浸页提取当前封面主色', 'Extract palette from cover art', 'カバー画像から配色を抽出')}</small>
              </span>
              <input
                type="checkbox"
                checked={Boolean(settings.appearance.cover_ambient)}
                onChange={(event) => void settingsUpdate({ appearance: { cover_ambient: event.target.checked } })}
              />
            </label>
            <div className="theme-section-title">
              <span>{tx('强调色', 'Accent', 'アクセント')}</span>
              <span className="theme-hex">{accentColor.toUpperCase()}</span>
            </div>
            <div className="theme-swatches">
              {ACCENT_PRESETS.map((preset) => {
                const active = accentColor.toLowerCase() === preset.color.toLowerCase();
                const text = accentPresetText(preset, lang);
                return (
                  <button
                    key={preset.id}
                    type="button"
                    className={cx('theme-swatch', active && 'is-active')}
                    onClick={() => void setAccentPreset(preset.id)}
                    aria-label={`${text.label}`}
                    aria-pressed={active}
                    title={`${text.label} · ${text.note}`}
                  >
                    <span className="theme-swatch-dot" style={{ background: preset.color }}>
                      {active && <Check size={15} />}
                    </span>
                    <span>{text.label}</span>
                  </button>
                );
              })}
            </div>
            <label className="theme-custom">
              <span className="theme-custom-label">
                <span>{tx('自定义颜色', 'Custom Color', 'カスタム色')}</span>
                <span className="theme-custom-note">{tx('实时生效', 'Live', '即時反映')}</span>
              </span>
              <span className="theme-custom-input-wrap">
                <span className="theme-custom-chip" style={{ background: accentColor }} />
                <span className="theme-custom-hex">{accentColor.toUpperCase()}</span>
                <input
                  type="color"
                  value={accentColor}
                  onChange={(event) => void setCustomAccent(event.target.value)}
                  aria-label="自定义强调色"
                />
              </span>
            </label>
            <button
              type="button"
              className="theme-more-btn"
              onClick={() => {
                setThemeOpen(false);
                navigate({ name: 'settings', section: 'appearance' });
              }}
            >
              {tx('更多外观设置', 'More Appearance', '詳細な外観設定')}
              <ArrowRight size={15} />
            </button>
          </div>
        )}
      </div>

      {runtime === 'tauri' && (
        <button
          type="button"
          className="sonora-icon-btn is-soft"
          onClick={() => void api.windowHideToTray()}
          aria-label={tx('最小化到托盘', 'Hide to Tray', 'トレイに格納')}
          title={tx('最小化到托盘（保持桌面歌词流畅）', 'Hide to Tray (keeps desktop lyrics active)', 'トレイに格納（デスクトップ歌詞は維持）')}
        >
          <Minimize2 size={16} />
        </button>
      )}

      <button
        type="button"
        className={cx('sonora-icon-btn is-soft topbar-settings-btn', route.name === 'settings' && 'is-active')}
        onClick={() => navigate({ name: 'settings' })}
        aria-label={t.navSettings}
        title={t.navSettings}
      >
        <Settings2 size={18} />
      </button>

      {runtime === 'tauri' && (
        <div className="window-controls" role="group" aria-label={tx('窗口控制', 'Window Controls', 'ウィンドウ操作')}>
          <button
            type="button"
            className="window-ctrl-btn"
            onClick={() => void api.windowMinimize()}
            aria-label={tx('最小化', 'Minimize', '最小化')}
            title={tx('最小化', 'Minimize', '最小化')}
          >
            <Minus size={14} />
          </button>
          <button
            type="button"
            className="window-ctrl-btn"
            onClick={() => void api.windowToggleMaximize().then(setMaximized).catch(() => {})}
            aria-label={maximized ? tx('还原', 'Restore', '元に戻す') : tx('最大化', 'Maximize', '最大化')}
            title={maximized ? tx('还原', 'Restore', '元に戻す') : tx('最大化', 'Maximize', '最大化')}
          >
            {maximized ? <Copy size={12} /> : <Square size={12} />}
          </button>
          <button
            type="button"
            className="window-ctrl-btn is-close"
            onClick={() => void api.windowClose()}
            aria-label={tx('关闭', 'Close', '閉じる')}
            title={tx('关闭', 'Close', '閉じる')}
          >
            <X size={15} />
          </button>
        </div>
      )}
    </header>
  );
}
