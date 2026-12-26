import { useRef, useState, type FormEvent } from 'react';
import { createPortal } from 'react-dom';
import {
  AudioLines,
  Disc3,
  FolderOpen,
  Heart,
  History,
  Library,
  ListMusic,
  Mic2,
  Plus,
  Search,
  Settings2,
  X,
} from 'lucide-react';
import { useAppStore } from '../store/useAppStore';
import { useI18n } from '../lib/i18n';
import { getThemeSkinDef, type ThemeMotif } from '../lib/theme';
import { api } from '../lib/api';
import type { Route } from '../types';
import { cx } from '../lib/format';
import { Cover } from './Cover';

function BrandMark({ motif }: { motif: ThemeMotif }) {
  return (
    <span className="brand-mark" aria-hidden="true">
      <svg viewBox="0 0 44 44" fill="none">
        <defs>
          <linearGradient id="brandGrad" x1="4" y1="4" x2="40" y2="40" gradientUnits="userSpaceOnUse">
            <stop stopColor="var(--starline-a, var(--accent-hover))" />
            <stop offset="1" stopColor="var(--starline-b, var(--accent-deep))" />
          </linearGradient>
        </defs>
        {motif === 'architect' ? (
          <>
            <rect x="1" y="1" width="42" height="42" rx="4" fill="#1b1916" />
            <line x1="1" y1="22" x2="43" y2="22" stroke="#f5f2eb" strokeWidth="0.9" opacity="0.28" />
            <line x1="22" y1="1" x2="22" y2="43" stroke="#f5f2eb" strokeWidth="0.9" opacity="0.28" />
            <rect x="12" y="12" width="20" height="20" stroke="#f5f2eb" strokeWidth="1.8" />
            <circle cx="29" cy="15" r="3.4" fill="#c84630" />
          </>
        ) : motif === 'ink' ? (
          <>
            <rect x="1" y="1" width="42" height="42" rx="8" fill="#181512" stroke="#e6b96a" strokeWidth="1.2" />
            <path d="M13 13 A12 12 0 1 1 14 31" stroke="#dc5c4f" strokeWidth="2.2" strokeLinecap="round" />
            <circle cx="22" cy="22" r="3.2" fill="#e6b96a" />
          </>
        ) : motif === 'prism' ? (
          <>
            <rect x="1" y="1" width="42" height="42" rx="14" fill="url(#brandGrad)" />
            <polygon points="22,9 34,22 22,35 10,22" fill="rgb(255 255 255 / 0.24)" stroke="white" strokeWidth="1.8" />
            <line x1="22" y1="9" x2="22" y2="35" stroke="white" strokeWidth="1.1" opacity="0.7" />
          </>
        ) : motif === 'sakura' ? (
          <>
            <rect x="1" y="1" width="42" height="42" rx="16" fill="url(#brandGrad)" />
            <path d="M22 10 C25 17 27 19 34 22 C27 25 25 27 22 34 C19 27 17 25 10 22 C17 19 19 17 22 10 Z" fill="white" opacity="0.95" />
          </>
        ) : motif === 'abyss' ? (
          <>
            <rect x="1" y="1" width="42" height="42" rx="21" fill="url(#brandGrad)" />
            <circle cx="22" cy="22" r="12" stroke="white" strokeWidth="1.4" opacity="0.52" />
            <circle cx="22" cy="22" r="7" stroke="white" strokeWidth="1.8" opacity="0.88" />
            <circle cx="22" cy="22" r="2.6" fill="white" />
          </>
        ) : motif === 'vinyl' ? (
          <>
            <rect x="1" y="1" width="42" height="42" rx="21" fill="#1c140d" stroke="#f0a44b" strokeWidth="1.3" />
            <circle cx="22" cy="22" r="12" stroke="#e4a95a" strokeWidth="0.9" opacity="0.45" />
            <circle cx="22" cy="22" r="7" fill="#f0a44b" opacity="0.88" />
            <circle cx="22" cy="22" r="2.2" fill="#1c140d" />
          </>
        ) : motif === 'jade' ? (
          <>
            <rect x="1" y="1" width="42" height="42" rx="14" fill="url(#brandGrad)" />
            <path d="M22 10 L32 22 L22 34 L12 22 Z" stroke="white" strokeWidth="1.5" fill="rgb(255 255 255 / 0.16)" />
            <circle cx="22" cy="22" r="2.8" fill="white" />
          </>
        ) : (
          <>
            <rect x="1" y="1" width="42" height="42" rx="12" fill="url(#brandGrad)" />
            <path d="M22 9 L24.6 19.4 L35 22 L24.6 24.6 L22 35 L19.4 24.6 L9 22 L19.4 19.4 Z" fill="#07101f" opacity="0.9" />
            <circle cx="22" cy="22" r="2.2" fill="white" />
          </>
        )}
      </svg>
    </span>
  );
}

interface NavItemProps {
  icon: React.ReactNode;
  label: string;
  active?: boolean;
  count?: number | string;
  onClick: () => void;
}

function NavItem({ icon, label, active = false, count, onClick }: NavItemProps) {
  return (
    <button type="button" className={cx('nav-item', active && 'is-active')} onClick={onClick} aria-current={active ? 'page' : undefined}>
      <span className="nav-item-icon">{icon}</span>
      <span className="nav-item-label">{label}</span>
      {count !== undefined && <span className="nav-item-count">{count}</span>}
    </button>
  );
}

function SidebarContent({ onNavigate }: { onNavigate?: () => void }) {
  const { lang, t, tx } = useI18n();
  const route = useAppStore((state) => state.route);
  const navigate = useAppStore((state) => state.navigate);
  const themeSkin = useAppStore((state) => state.settings.appearance.theme_skin);
  const themeMode = useAppStore((state) => (state.settings.appearance.theme === 'light' ? 'light' : 'dark'));
  const skinDef = getThemeSkinDef(themeSkin, themeMode);
  const brandSub = lang === 'en-US' ? skinDef.brandSub.en : lang === 'ja-JP' ? skinDef.brandSub.ja : skinDef.brandSub.zh;
  const playlists = useAppStore((state) => state.playlists);
  const counts = useAppStore((state) => state.counts);
  const runtime = useAppStore((state) => state.runtime);
  const searchInput = useAppStore((state) => state.searchInput);
  const setSearchInput = useAppStore((state) => state.setSearchInput);
  const submitSearch = useAppStore((state) => state.submitSearch);
  const clearSearch = useAppStore((state) => state.clearSearch);
  const createPlaylist = useAppStore((state) => state.createPlaylist);
  const inputRef = useRef<HTMLInputElement>(null);
  const [creating, setCreating] = useState(false);
  const [newName, setNewName] = useState('');
  const [saving, setSaving] = useState(false);

  const go = (next: Route) => {
    navigate(next);
    onNavigate?.();
  };

  const onSubmitSearch = (event: FormEvent) => {
    event.preventDefault();
    submitSearch();
    onNavigate?.();
  };

  const onCreate = async (event: FormEvent) => {
    event.preventDefault();
    if (saving) return;
    const name = newName.trim();
    if (!name) return;
    setSaving(true);
    try {
      await createPlaylist(name, null, true);
      setNewName('');
      setCreating(false);
      onNavigate?.();
    } catch {
      // Toast is raised by the store; keep the inline input for correction.
    } finally {
      setSaving(false);
    }
  };

  const navActive = (names: Route['name'][]) => names.includes(route.name);

  return (
    <div className="sidebar-inner">
      <div
        className="sidebar-brand-row"
        onMouseDown={(event) => {
          if (event.button !== 0 || runtime !== 'tauri') return;
          if ((event.target as Element).closest('button, a, input')) return;
          void api.windowStartDragging();
        }}
        onDoubleClick={(event) => {
          if (runtime !== 'tauri') return;
          if ((event.target as Element).closest('button, a, input')) return;
          void api.windowToggleMaximize();
        }}
      >
        <button type="button" className="sidebar-brand" onClick={() => go({ name: 'library' })} aria-label={tx('聆汐 · Linxi 音乐库首页', 'Linxi Library Home', 'Linxi ライブラリホーム')}>
          <BrandMark motif={skinDef.motif} />
          <span className="brand-text">
            <span className="brand-name">聆汐 · Linxi</span>
            <span className="brand-sub">{brandSub}</span>
          </span>
        </button>
      </div>

      <form className="sidebar-search" onSubmit={onSubmitSearch} role="search">
        <Search size={16} className="sidebar-search-icon" aria-hidden="true" />
        <input
          ref={inputRef}
          data-sidebar-search
          type="search"
          value={searchInput}
          onChange={(event) => setSearchInput(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === 'Escape') {
              clearSearch();
              inputRef.current?.blur();
            }
          }}
          placeholder={t.searchPlaceholder}
          aria-label={t.searchPlaceholder}
          autoComplete="off"
          spellCheck={false}
        />
        {searchInput ? (
          <button type="button" className="sidebar-search-clear" onClick={clearSearch} aria-label={tx('清空搜索', 'Clear search', '検索をクリア')}>
            <X size={13} />
          </button>
        ) : (
          <kbd
            className="sidebar-search-kbd cursor-pointer"
            title="Ctrl+K"
            onClick={() => useAppStore.getState().setCommandPaletteOpen(true)}
          >
            ⌘K
          </kbd>
        )}
      </form>

      <nav className="sidebar-scroll" aria-label={tx('主导航', 'Main navigation', 'メインナビゲーション')}>
        <p className="sidebar-label">{t.navBrowse}</p>
        <div className="sidebar-group">
          <NavItem icon={<Library size={18} />} label={t.navLibrary} active={route.name === 'library'} count={counts.tracks || undefined} onClick={() => go({ name: 'library' })} />
          <NavItem icon={<FolderOpen size={18} />} label={t.navFolders} active={navActive(['folders', 'folder'])} onClick={() => go({ name: 'folders' })} />
          <NavItem icon={<Disc3 size={18} />} label={t.navAlbums} active={navActive(['albums', 'album'])} count={counts.albums || undefined} onClick={() => go({ name: 'albums' })} />
          <NavItem icon={<AudioLines size={18} />} label={t.navGenres} active={navActive(['genres', 'genre'])} onClick={() => go({ name: 'genres' })} />
          <NavItem icon={<Mic2 size={18} />} label={t.navArtists} active={navActive(['artists', 'artist'])} count={counts.artists || undefined} onClick={() => go({ name: 'artists' })} />
        </div>

        <p className="sidebar-label mt-6">{t.navMine}</p>
        <div className="sidebar-group">
          <NavItem icon={<History size={18} />} label={t.navRecent} active={route.name === 'recent'} onClick={() => go({ name: 'recent' })} />
          <NavItem icon={<Heart size={18} />} label={t.navFavorites} active={route.name === 'favorites'} onClick={() => go({ name: 'favorites' })} />
        </div>

        <div className="sidebar-playlist-head">
          <p className="sidebar-label !mb-0">{t.navPlaylists}</p>
          <button
            type="button"
            className={cx('sidebar-add-btn', creating && 'is-open')}
            onClick={() => setCreating((value) => !value)}
            aria-label={creating ? tx('取消新建歌单', 'Cancel new playlist', '新規プレイリストをキャンセル') : tx('新建歌单', 'New playlist', '新規プレイリスト')}
            aria-expanded={creating}
          >
            {creating ? <X size={15} /> : <Plus size={16} />}
          </button>
        </div>

        {creating && (
          <form className="sidebar-create-form" onSubmit={onCreate}>
            <input
              type="text"
              value={newName}
              maxLength={48}
              autoFocus
              onChange={(event) => setNewName(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === 'Escape') {
                  setCreating(false);
                  setNewName('');
                }
              }}
              placeholder={tx('给歌单起个名字', 'Playlist name', 'プレイリスト名')}
              aria-label={tx('新歌单名称', 'New playlist name', '新しいプレイリスト名')}
            />
            <div className="flex gap-1.5">
              <button type="submit" className="sonora-btn is-primary is-xs flex-1" disabled={!newName.trim() || saving}>
                {saving ? tx('创建中…', 'Creating…', '作成中…') : tx('创建', 'Create', '作成')}
              </button>
              <button
                type="button"
                className="sonora-btn is-ghost is-xs"
                onClick={() => {
                  setCreating(false);
                  setNewName('');
                }}
              >
                {tx('取消', 'Cancel', 'キャンセル')}
              </button>
            </div>
          </form>
        )}

        <div className="sidebar-playlists">
          {playlists.length === 0 && <p className="sidebar-empty-hint">{t.noPlaylists}</p>}
          {playlists.map((playlist) => {
            const active = route.name === 'playlist' && route.id === playlist.id;
            return (
              <button
                key={playlist.id}
                type="button"
                className={cx('sidebar-playlist', active && 'is-active')}
                onClick={() => go({ name: 'playlist', id: playlist.id })}
                title={playlist.name}
              >
                <Cover seed={`playlist:${playlist.id}`} className="sidebar-playlist-cover" flat />
                <span className="sidebar-playlist-text">
                  <span className="sidebar-playlist-name">{playlist.name}</span>
                  <span className="sidebar-playlist-meta">{tx(`${playlist.track_count} 首歌曲`, `${playlist.track_count} tracks`, `${playlist.track_count} 曲`)}</span>
                </span>
              </button>
            );
          })}
        </div>
      </nav>

      <div className="sidebar-footer">
        <div className="sidebar-engine-card">
          <div className="sidebar-engine-icon"><ListMusic size={16} /></div>
          <div className="min-w-0 flex-1">
            <p className="sidebar-engine-title">{t.localFirstBadge}</p>
            <p className="sidebar-engine-sub">{runtime === 'demo' ? 'Demo Adapter' : t.rustCoreOnline}</p>
          </div>
          <span className={cx('status-dot', runtime === 'demo' ? 'is-orange' : 'is-green')} />
        </div>
        <button
          type="button"
          className={cx('nav-item sidebar-settings-btn', route.name === 'settings' && 'is-active')}
          onClick={() => go({ name: 'settings' })}
          aria-current={route.name === 'settings' ? 'page' : undefined}
        >
          <span className="nav-item-icon"><Settings2 size={18} /></span>
          <span className="nav-item-label">{t.navSettings}</span>
        </button>
      </div>
    </div>
  );
}

export function Sidebar() {
  return (
    <aside className="sidebar sidebar--desktop" aria-label="侧边栏">
      <SidebarContent />
    </aside>
  );
}

export function MobileSidebarDrawer() {
  const open = useAppStore((state) => state.drawerOpen);
  const setOpen = useAppStore((state) => state.setDrawerOpen);
  if (!open) return null;
  return createPortal(
    <div className="drawer-layer">
      <button type="button" className="drawer-scrim" onClick={() => setOpen(false)} aria-label="关闭导航抽屉" />
      <aside className="sidebar sidebar--drawer sidebar-drawer" aria-label="移动导航抽屉">
        <button type="button" className="drawer-close sonora-icon-btn" onClick={() => setOpen(false)} aria-label="关闭导航">
          <X size={18} />
        </button>
        <SidebarContent onNavigate={() => setOpen(false)} />
      </aside>
    </div>,
    document.body,
  );
}
