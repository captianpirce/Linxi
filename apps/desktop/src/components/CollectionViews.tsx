import { useMemo, useState, type ReactNode } from 'react';
import {
  ArrowRight,
  AudioLines,
  ChevronRight,
  Disc3,
  Folder,
  FolderOpen,
  Heart,
  History,
  Library,
  Mic2,
  Play,
  Search,
  SearchX,
  Shuffle,
  Sparkles,
  X,
} from 'lucide-react';
import { api } from '../lib/api';
import { useAppStore } from '../store/useAppStore';
import { useI18n } from '../lib/i18n';
import type { Track } from '../types';
import { cx, formatCount, formatRelativeTime, formatTotalDuration, formatTime } from '../lib/format';
import { Cover } from './Cover';
import { TrackList } from './TrackList';
import { EmptyState } from './ui';

function fisherYates<T>(items: T[]): T[] {
  const out = [...items];
  for (let i = out.length - 1; i > 0; i -= 1) {
    const j = Math.floor(Math.random() * (i + 1));
    [out[i], out[j]] = [out[j], out[i]];
  }
  return out;
}

function playCollection(tracks: Track[], shuffled = false): void {
  if (tracks.length === 0) return;
  const store = useAppStore.getState();
  if (!shuffled) {
    void store.playTrack(tracks[0].id, tracks.map((track) => track.id));
    return;
  }
  const shuffledTracks = fisherYates(tracks);
  void store.playTrack(shuffledTracks[0].id, shuffledTracks.map((track) => track.id));
}

interface CollectionHeroProps {
  seed: string;
  title: string;
  eyebrow: string;
  description?: string | null;
  tracks: Track[];
  coverClassName?: string;
  extraMeta?: ReactNode;
  actions?: ReactNode;
  children?: ReactNode;
  tone?: 'plain' | 'favorite' | 'recent';
}

export function CollectionHero({
  seed,
  title,
  eyebrow,
  description,
  tracks,
  coverClassName,
  extraMeta,
  actions,
  children,
  tone = 'plain',
}: CollectionHeroProps) {
  const { tx } = useI18n();
  const totalDuration = tracks.reduce((sum, track) => sum + track.duration_ms, 0);
  const hiresCount = tracks.filter((track) => track.hires).length;
  return (
    <section className={cx('collection-hero', tone !== 'plain' && `tone-${tone}`)}>
      <div className="collection-hero-wash" aria-hidden="true" />
      <div className={cx('collection-hero-cover', coverClassName)}>
        <Cover seed={seed} trackId={tracks[0]?.id ?? null} title={title} className="h-full w-full" />
      </div>
      <div className="collection-hero-body">
        <p className="sonora-eyebrow">{eyebrow}</p>
        <h2 className="collection-hero-title">{title}</h2>
        {description && <p className="collection-hero-desc">{description}</p>}
        <div className="collection-hero-meta">
          <span>{tracks.length} {tx('首曲目', 'tracks', '曲')}</span>
          {totalDuration > 0 && <span>{formatTotalDuration(totalDuration)}</span>}
          {hiresCount > 0 && <span>{hiresCount} Hi-Res</span>}
          {extraMeta}
        </div>
        <div className="collection-hero-actions">
          <button type="button" className="sonora-btn is-primary is-sm" onClick={() => playCollection(tracks)} disabled={tracks.length === 0}>
            <Play size={15} fill="currentColor" /> {tx('播放全部', 'Play All', 'すべて再生')}
          </button>
          <button type="button" className="sonora-btn is-soft is-sm" onClick={() => playCollection(tracks, true)} disabled={tracks.length === 0}>
            <Shuffle size={15} /> {tx('随机播放', 'Shuffle', 'シャッフル')}
          </button>
          {actions}
        </div>
      </div>
      {children}
    </section>
  );
}

export function DetailSkeleton() {
  return (
    <div className="view-stack" aria-label="正在加载">
      <div className="collection-hero collection-hero-skeleton">
        <span className="skeleton-block is-hero-cover" />
        <div className="flex-1 space-y-3">
          <span className="skeleton-block is-short" />
          <span className="skeleton-block is-title" />
          <span className="skeleton-block is-line w-2/5" />
          <span className="skeleton-block is-button" />
        </div>
      </div>
      <div className="skeleton-list">
        {Array.from({ length: 6 }).map((_, index) => (
          <div className="skeleton-row" key={index}>
            <span className="skeleton-block is-cover" />
            <span className="skeleton-lines"><i /><i /></span>
            <span className="skeleton-block is-line" />
            <span className="skeleton-block is-short" />
          </div>
        ))}
      </div>
    </div>
  );
}

function GridSkeleton({ count = 8 }: { count?: number }) {
  return (
    <div className="skeleton-grid" aria-label="正在加载">
      {Array.from({ length: count }).map((_, index) => (
        <div className="skeleton-card" key={index}>
          <span className="skeleton-block is-square" />
          <span className="skeleton-block is-line w-3/4" />
          <span className="skeleton-block is-short w-1/2" />
        </div>
      ))}
    </div>
  );
}

function PageIntro({ eyebrow, title, description, icon, count }: { eyebrow: string; title: string; description: string; icon: ReactNode; count?: string }) {
  return (
    <section className="page-intro">
      <div className="page-intro-icon">{icon}</div>
      <div className="min-w-0 flex-1">
        <p className="sonora-eyebrow">{eyebrow}</p>
        <h2>{title}</h2>
        <p>{description}</p>
      </div>
      {count && <span className="page-intro-count">{count}</span>}
    </section>
  );
}

function FilterBox({ value, onChange, placeholder }: { value: string; onChange: (v: string) => void; placeholder: string }) {
  return (
    <div className="collection-filter-wrap">
      <Search size={14} className="opacity-55 shrink-0" />
      <input
        type="search"
        className="collection-filter-input"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        placeholder={placeholder}
        aria-label={placeholder}
        spellCheck={false}
      />
      {value && (
        <button type="button" className="collection-filter-clear" onClick={() => onChange('')} aria-label="Clear filter">
          <X size={13} />
        </button>
      )}
    </div>
  );
}

// ── Folders ────────────────────────────────────────────────────────────────

export function FoldersView() {
  const { t, tx } = useI18n();
  const folders = useAppStore((state) => state.folders);
  const loading = useAppStore((state) => state.loading);
  const navigate = useAppStore((state) => state.navigate);
  const [filterText, setFilterText] = useState('');
  const filtered = useMemo(() => {
    const q = filterText.trim().toLowerCase();
    return q ? folders.filter((f) => f.name.toLowerCase().includes(q) || f.path.toLowerCase().includes(q)) : folders;
  }, [folders, filterText]);

  return (
    <div className="view-stack">
      <PageIntro eyebrow="FOLDERS" title={t.pageFolders} description={t.pageFoldersSub} icon={<FolderOpen size={24} />} count={`${folders.length}`} />
      {folders.length > 0 && (
        <div className="sort-bar" style={{ marginBottom: 4 }}>
          <FilterBox value={filterText} onChange={setFilterText} placeholder={tx('筛选文件夹名称或路径…', 'Filter folder name or path…', 'フォルダ名・パスで絞込…')} />
        </div>
      )}
      {loading && folders.length === 0 ? (
        <GridSkeleton count={4} />
      ) : folders.length === 0 ? (
        <EmptyState icon={<Folder size={28} />} title={tx('还没有扫描到文件夹', 'No folders yet', 'フォルダがありません')} description={tx('在设置中启动一次本地或 NAS 扫描，目录会出现在这里。', 'Start a local or NAS scan in Settings to populate folders.', '設定からスキャンを実行するとここに表示されます。')} action={<button type="button" className="sonora-btn is-primary is-sm" onClick={() => navigate({ name: 'settings', section: 'scan-sync' })}>{tx('前往扫描', 'Go to Scan', 'スキャン設定へ')}</button>} />
      ) : (
        <div className="folder-grid">
          {filtered.map((folder, index) => (
            <button key={folder.path} type="button" className="folder-card" onClick={() => navigate({ name: 'folder', path: folder.path, label: folder.name })}>
              <span className="folder-card-icon"><Folder size={26} /></span>
              <span className="folder-card-main">
                <span className="folder-card-name">{folder.name}</span>
                <span className="folder-card-path" title={folder.path}>{folder.path}</span>
                <span className="folder-card-meta">{folder.track_count} {tx('首曲目', 'tracks', '曲')}</span>
              </span>
              <span className="folder-card-arrow"><ChevronRight size={18} /></span>
              <span className="folder-card-index" aria-hidden="true">{String(index + 1).padStart(2, '0')}</span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

export function FolderDetailView({ path, label }: { path: string; label: string }) {
  const { tx } = useI18n();
  const detail = useAppStore((state) => state.folderDetail);
  const loading = useAppStore((state) => state.loading);
  const navigate = useAppStore((state) => state.navigate);
  if (loading) return <DetailSkeleton />;
  const tracks = detail?.path === path ? detail.tracks : [];
  return (
    <div className="view-stack">
      <button type="button" className="back-link" onClick={() => navigate({ name: 'folders' })}><ChevronRight size={15} className="rotate-180" /> {tx('返回文件夹', 'Back to Folders', 'フォルダ一覧へ戻る')}</button>
      <CollectionHero seed={`folder:${path}`} title={label} eyebrow="FOLDER" description={path} tracks={tracks} extraMeta={<span className="mono-text">{formatCount(tracks.length)} {tx('个文件', 'files', '件')}</span>} />
      {tracks.length === 0 ? (
        <EmptyState icon={<Folder size={28} />} title={tx('这个文件夹里没有曲目', 'No tracks in this folder', 'このフォルダに曲はありません')} description={tx('它可能只包含子目录，或者文件还没有被扫描入库。', 'It may only contain subfolders or unscanned files.', 'サブフォルダのみか、未スキャンの可能性があります。')} />
      ) : (
        <TrackList tracks={tracks} />
      )}
    </div>
  );
}

// ── Albums ─────────────────────────────────────────────────────────────────

export function AlbumsView() {
  const { t, tx } = useI18n();
  const albums = useAppStore((state) => state.albums);
  const loading = useAppStore((state) => state.loading);
  const navigate = useAppStore((state) => state.navigate);
  const pushToast = useAppStore((state) => state.pushToast);
  const [sortBy, setSortBy] = useState<'name' | 'year' | 'tracks'>('name');
  const [desc, setDesc] = useState(false);
  const [filterText, setFilterText] = useState('');

  const sorted = useMemo(() => {
    const q = filterText.trim().toLowerCase();
    const list = q
      ? albums.filter((a) => a.album.toLowerCase().includes(q) || (a.album_artist ?? '').toLowerCase().includes(q))
      : [...albums];
    list.sort((a, b) => {
      let cmp = 0;
      if (sortBy === 'year') cmp = (a.year ?? 0) - (b.year ?? 0);
      else if (sortBy === 'tracks') cmp = a.track_count - b.track_count;
      else cmp = a.album.localeCompare(b.album, undefined, { numeric: true, sensitivity: 'base' });
      return desc ? -cmp : cmp;
    });
    return list;
  }, [albums, sortBy, desc, filterText]);

  const quickPlayAlbum = (event: React.MouseEvent, albumKey: string) => {
    event.stopPropagation();
    void api.libraryGetAlbum(albumKey).then((res) => {
      if (res.tracks.length > 0) playCollection(res.tracks);
    }).catch(() => pushToast('error', tx('无法播放专辑', 'Failed to play album', 'アルバム再生に失敗'), albumKey));
  };

  return (
    <div className="view-stack">
      <PageIntro eyebrow="ALBUMS" title={t.pageAlbums} description={t.pageAlbumsSub} icon={<Disc3 size={24} />} count={`${albums.length}`} />
      {albums.length > 0 && (
        <div className="sort-bar" style={{ marginBottom: 4, flexWrap: 'wrap' }}>
          <FilterBox value={filterText} onChange={setFilterText} placeholder={tx('筛选专辑或歌手…', 'Filter album or artist…', 'アルバム・歌手で絞込…')} />
          <div className="sort-select-wrap">
            <select
              className="sort-select"
              value={sortBy}
              onChange={(e) => {
                const v = e.target.value as 'name' | 'year' | 'tracks';
                setSortBy(v);
                setDesc(v !== 'name');
              }}
            >
              <option value="name">{tx('专辑名 A–Z', 'Album A–Z', 'アルバム名 A–Z')}</option>
              <option value="year">{tx('发行年份', 'Release Year', '発売年')}</option>
              <option value="tracks">{tx('曲目数量', 'Track Count', '曲数')}</option>
            </select>
          </div>
          <button type="button" className="sort-dir-btn" onClick={() => setDesc((d) => !d)}>
            {desc ? tx('降序 ↓', 'Desc ↓', '降順 ↓') : tx('升序 ↑', 'Asc ↑', '昇順 ↑')}
          </button>
        </div>
      )}
      {loading && albums.length === 0 ? (
        <GridSkeleton count={8} />
      ) : albums.length === 0 ? (
        <EmptyState icon={<Disc3 size={28} />} title={tx('还没有专辑', 'No albums yet', 'アルバムがありません')} description={tx('扫描带有专辑标签的音乐后，这里会自动按唱片归类。', 'Scan tracks with album tags to populate this view.', 'アルバムタグ付きの曲をスキャンすると表示されます。')} />
      ) : (
        <div className="album-grid">
          {sorted.map((album) => (
            <div
              key={album.key}
              role="button"
              tabIndex={0}
              className="album-card"
              onClick={() => navigate({ name: 'album', key: album.key })}
              onKeyDown={(e) => {
                if (e.key === 'Enter' || e.key === ' ') {
                  e.preventDefault();
                  navigate({ name: 'album', key: album.key });
                }
              }}
            >
              <div className="album-card-cover-wrap">
                <Cover seed={`album:${album.album}`} trackId={album.cover_track_id} title={album.album} className="album-card-cover" />
                <button
                  type="button"
                  className="album-card-play"
                  onClick={(e) => quickPlayAlbum(e, album.key)}
                  aria-label={`${tx('播放专辑', 'Play album', 'アルバムを再生')} ${album.album}`}
                  title={tx('直接播放', 'Play now', '今すぐ再生')}
                >
                  <Play size={19} fill="currentColor" />
                </button>
              </div>
              <div className="album-card-meta">
                <h3 title={album.album}>{album.album}</h3>
                <p>{album.album_artist ?? tx('未知歌手', 'Unknown Artist', '不明なアーティスト')}{album.year ? ` · ${album.year}` : ''}</p>
                <span>{album.track_count} {tx('首曲目', 'tracks', '曲')}</span>
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

export function AlbumDetailView({ albumKey }: { albumKey: string }) {
  const { tx } = useI18n();
  const detail = useAppStore((state) => state.albumDetail);
  const loading = useAppStore((state) => state.loading);
  const navigate = useAppStore((state) => state.navigate);
  if (loading) return <DetailSkeleton />;
  const tracks = detail?.tracks ?? [];
  if (tracks.length === 0) {
    return (
      <div className="view-stack">
        <button type="button" className="back-link" onClick={() => navigate({ name: 'albums' })}><ChevronRight size={15} className="rotate-180" /> {tx('返回专辑', 'Back to Albums', 'アルバム一覧へ戻る')}</button>
        <EmptyState icon={<Disc3 size={28} />} title={tx('没有找到这张专辑', 'Album not found', 'アルバムが見つかりません')} description={tx('它可能已被移除，或者还没有完成扫描。', 'It may have been removed or not yet scanned.', '削除されたか、未スキャンの可能性があります。')} action={<button type="button" className="sonora-btn is-primary is-sm" onClick={() => navigate({ name: 'albums' })}>{tx('浏览其他专辑', 'Browse Albums', '他のアルバムを見る')}</button>} />
      </div>
    );
  }
  const album = detail?.album;
  const fallbackTitle = (() => {
    const unitSep = albumKey.indexOf('\u001f');
    if (unitSep >= 0) return albumKey.slice(unitSep + 1) || albumKey;
    const pipe = albumKey.indexOf('|');
    if (pipe >= 0) return albumKey.slice(0, pipe) || albumKey;
    return albumKey;
  })();
  const artist = album?.album_artist ?? tracks[0]?.album_artist ?? tracks[0]?.artists[0] ?? tx('未知歌手', 'Unknown Artist', '不明なアーティスト');
  return (
    <div className="view-stack">
      <button type="button" className="back-link" onClick={() => navigate({ name: 'albums' })}><ChevronRight size={15} className="rotate-180" /> {tx('返回专辑', 'Back to Albums', 'アルバム一覧へ戻る')}</button>
      <CollectionHero
        seed={`album:${albumKey}`}
        title={album?.album ?? fallbackTitle}
        eyebrow={`ALBUM${album?.year ? ` · ${album.year}` : ''}`}
        tracks={tracks}
        extraMeta={
          <>
            <button type="button" className="hero-meta-link" onClick={() => navigate({ name: 'artist', artist })}>{artist}</button>
            {album?.year && <span>{album.year}</span>}
            <button
              type="button"
              className="sonora-btn is-soft is-xs"
              onClick={() => {
                const cfg = useAppStore.getState().settings.scraper;
                void useAppStore.getState().startBatchScrape(
                  tracks.map((t) => t.id),
                  Boolean(cfg?.write_back_local || cfg?.write_back_nas),
                );
              }}
            >
              <Sparkles size={13} /> {tx('刮削专辑元数据', 'Scrape Album', 'アルバム情報取得')}
            </button>
          </>
        }
      />
      <TrackList tracks={tracks} showAlbum={false} />
    </div>
  );
}

// ── Genres ─────────────────────────────────────────────────────────────────

export function GenresView() {
  const { t, tx } = useI18n();
  const genres = useAppStore((state) => state.genres);
  const loading = useAppStore((state) => state.loading);
  const navigate = useAppStore((state) => state.navigate);
  const [filterText, setFilterText] = useState('');
  const filtered = useMemo(() => {
    const q = filterText.trim().toLowerCase();
    return q ? genres.filter((g) => g.genre.toLowerCase().includes(q)) : genres;
  }, [genres, filterText]);

  return (
    <div className="view-stack">
      <PageIntro eyebrow="GENRES" title={t.pageGenres} description={t.pageGenresSub} icon={<AudioLines size={24} />} count={`${genres.length}`} />
      {genres.length > 0 && (
        <div className="sort-bar" style={{ marginBottom: 4 }}>
          <FilterBox value={filterText} onChange={setFilterText} placeholder={tx('筛选类型名称…', 'Filter genre…', 'ジャンル名で絞込…')} />
        </div>
      )}
      {loading && genres.length === 0 ? (
        <GridSkeleton count={6} />
      ) : genres.length === 0 ? (
        <EmptyState
          icon={<AudioLines size={28} />}
          title={tx('还没有类型分类', 'No genres yet', 'ジャンルがありません')}
          description={tx('扫描带有流派标签的音乐后，这里会自动分类显示。', 'Scan tracks with genre tags to populate this view.', 'ジャンルタグ付きの曲をスキャンすると表示されます。')}
        />
      ) : (
        <div className="genre-grid">
          {filtered.map((genre, index) => (
            <button key={genre.genre} type="button" className="genre-card" onClick={() => navigate({ name: 'genre', genre: genre.genre })}>
              <Cover seed={`genre:${genre.genre}`} className="genre-card-cover" />
              <div className="genre-card-meta">
                <span className="genre-card-index">GENRE / {String(index + 1).padStart(2, '0')}</span>
                <h3>{genre.genre}</h3>
                <p>{genre.track_count} {tx('首曲目', 'tracks', '曲')}</p>
              </div>
              <span className="genre-card-arrow"><ArrowRight size={17} /></span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

export function GenreDetailView({ genre }: { genre: string }) {
  const { tx } = useI18n();
  const detail = useAppStore((state) => state.genreDetail);
  const loading = useAppStore((state) => state.loading);
  const navigate = useAppStore((state) => state.navigate);
  if (loading) return <DetailSkeleton />;
  const tracks = detail?.genre === genre ? detail.tracks : [];
  return (
    <div className="view-stack">
      <button type="button" className="back-link" onClick={() => navigate({ name: 'genres' })}><ChevronRight size={15} className="rotate-180" /> {tx('返回类型', 'Back to Genres', 'ジャンル一覧へ戻る')}</button>
      <CollectionHero seed={`genre:${genre}`} title={genre} eyebrow="GENRE" description={tx('同一类型里的不同表达，按自己的节奏收听。', 'Explore different voices within this genre.', '同じジャンル内の多彩なサウンドを楽しもう。')} tracks={tracks} />
      {tracks.length === 0 ? (
        <EmptyState icon={<AudioLines size={28} />} title={tx('这个类型下还没有曲目', 'No tracks in this genre', 'このジャンルに曲はありません')} description={tx('扫描更多音乐后再回来看看。', 'Scan more music and check back later.', 'さらに音楽をスキャンしてください。')} />
      ) : (
        <TrackList tracks={tracks} />
      )}
    </div>
  );
}

// ── Artists ────────────────────────────────────────────────────────────────

export function ArtistsView() {
  const { t, tx } = useI18n();
  const artists = useAppStore((state) => state.artists);
  const loading = useAppStore((state) => state.loading);
  const navigate = useAppStore((state) => state.navigate);
  const pushToast = useAppStore((state) => state.pushToast);
  const [sortBy, setSortBy] = useState<'name' | 'tracks' | 'albums'>('name');
  const [desc, setDesc] = useState(false);
  const [filterText, setFilterText] = useState('');

  const sorted = useMemo(() => {
    const q = filterText.trim().toLowerCase();
    const list = q ? artists.filter((a) => a.name.toLowerCase().includes(q)) : [...artists];
    list.sort((a, b) => {
      let cmp = 0;
      if (sortBy === 'tracks') cmp = a.track_count - b.track_count;
      else if (sortBy === 'albums') cmp = a.album_count - b.album_count;
      else cmp = a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' });
      return desc ? -cmp : cmp;
    });
    return list;
  }, [artists, sortBy, desc, filterText]);

  const quickPlayArtist = (event: React.MouseEvent, artistName: string) => {
    event.stopPropagation();
    void api.libraryGetArtist(artistName).then((res) => {
      if (res.tracks.length > 0) playCollection(res.tracks);
    }).catch(() => pushToast('error', tx('无法播放歌手曲目', 'Failed to play artist', '再生に失敗しました'), artistName));
  };

  const jumpArtist = (letter: string) => {
    const initialOf = (name: string) => {
      const s = name.trim();
      return s ? s[0].toUpperCase() : '';
    };
    let idx = sorted.findIndex((ar) => {
      const ch = initialOf(ar.name);
      return letter === '#' ? !ch || ch < 'A' || ch > 'Z' : ch === letter;
    });
    if (idx < 0 && letter !== '#') {
      idx = sorted.findIndex((ar) => {
        const ch = initialOf(ar.name);
        if (!ch || ch < 'A' || ch > 'Z') return false;
        return desc ? ch <= letter : ch >= letter;
      });
    }
    if (idx >= 0) {
      document.querySelector(`[data-artist-idx="${idx}"]`)?.scrollIntoView({ behavior: 'smooth', block: 'center' });
    }
  };

  return (
    <div className="view-stack">
      <PageIntro eyebrow="ARTISTS" title={t.pageArtists} description={t.pageArtistsSub} icon={<Mic2 size={24} />} count={`${artists.length}`} />
      {artists.length > 0 && (
        <>
          <div className="sort-bar" style={{ marginBottom: 4, flexWrap: 'wrap' }}>
            <FilterBox value={filterText} onChange={setFilterText} placeholder={tx('筛选歌手名称…', 'Filter artist…', 'アーティスト名で絞込…')} />
            <div className="sort-select-wrap">
              <select
                className="sort-select"
                value={sortBy}
                onChange={(e) => {
                  const v = e.target.value as 'name' | 'tracks' | 'albums';
                  setSortBy(v);
                  setDesc(v !== 'name');
                }}
              >
                <option value="name">{tx('歌手名 A–Z', 'Artist A–Z', 'アーティスト名 A–Z')}</option>
                <option value="tracks">{tx('曲目数量', 'Track Count', '曲数')}</option>
                <option value="albums">{tx('专辑数量', 'Album Count', 'アルバム数')}</option>
              </select>
            </div>
            <button type="button" className="sort-dir-btn" onClick={() => setDesc((d) => !d)}>
              {desc ? tx('降序 ↓', 'Desc ↓', '降順 ↓') : tx('升序 ↑', 'Asc ↑', '昇順 ↑')}
            </button>
          </div>
          {sortBy === 'name' && sorted.length > 15 && (
            <div className="az-strip" role="navigation" aria-label={tx('A–Z 快速定位', 'A–Z quick jump', 'A–Z ジャンプ')}>
              {['#', ...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('')].map((ch) => (
                <button key={ch} type="button" className="az-btn" onClick={() => jumpArtist(ch)}>{ch}</button>
              ))}
            </div>
          )}
        </>
      )}
      {loading && artists.length === 0 ? (
        <GridSkeleton count={6} />
      ) : artists.length === 0 ? (
        <EmptyState
          icon={<Mic2 size={28} />}
          title={tx('还没有歌手', 'No artists yet', 'アーティストがいません')}
          description={tx('扫描带有歌手标签的音乐后，这里会自动按歌手汇总。', 'Scan tracks with artist tags to populate this view.', 'アーティストタグ付きの曲をスキャンすると表示されます。')}
        />
      ) : (
        <div className="artist-grid">
          {sorted.map((artist, idx) => (
            <div
              key={artist.id}
              data-artist-idx={idx}
              role="button"
              tabIndex={0}
              className="artist-card"
              onClick={() => navigate({ name: 'artist', artist: artist.name })}
              onKeyDown={(e) => {
                if (e.key === 'Enter' || e.key === ' ') {
                  e.preventDefault();
                  navigate({ name: 'artist', artist: artist.name });
                }
              }}
            >
              <div className="artist-card-avatar-wrap">
                <Cover seed={`artist:${artist.name}`} trackId={artist.cover_track_id} title={artist.name} className="artist-card-avatar" />
                <button
                  type="button"
                  className="artist-card-play"
                  onClick={(e) => quickPlayArtist(e, artist.name)}
                  aria-label={`${tx('播放歌手', 'Play artist', '再生')} ${artist.name}`}
                  title={tx('直接播放', 'Play now', '今すぐ再生')}
                >
                  <Play size={17} fill="currentColor" />
                </button>
              </div>
              <h3>{artist.name}</h3>
              <p>{artist.album_count} {tx('张专辑', 'albums', 'アルバム')} · {artist.track_count} {tx('首曲目', 'tracks', '曲')}</p>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

export function ArtistDetailView({ artistName }: { artistName: string }) {
  const { tx } = useI18n();
  const detail = useAppStore((state) => state.artistDetail);
  const loading = useAppStore((state) => state.loading);
  const navigate = useAppStore((state) => state.navigate);
  if (loading) return <DetailSkeleton />;
  const tracks = detail?.tracks ?? [];
  if (tracks.length === 0) {
    return (
      <div className="view-stack">
        <button type="button" className="back-link" onClick={() => navigate({ name: 'artists' })}><ChevronRight size={15} className="rotate-180" /> {tx('返回歌手', 'Back to Artists', 'アーティスト一覧へ戻る')}</button>
        <EmptyState icon={<Mic2 size={28} />} title={tx('没有找到这位歌手', 'Artist not found', 'アーティストが見つかりません')} description={tx('换个名字试试，或者回到音乐库重新搜索。', 'Try another name or search from Library.', '別の名前で検索してください。')} />
      </div>
    );
  }
  const albums = detail?.albums ?? [];
  return (
    <div className="view-stack">
      <button type="button" className="back-link" onClick={() => navigate({ name: 'artists' })}><ChevronRight size={15} className="rotate-180" /> {tx('返回歌手', 'Back to Artists', 'アーティスト一覧へ戻る')}</button>
      <CollectionHero
        seed={`artist:${artistName}`}
        title={artistName}
        eyebrow="ARTIST"
        description={tx('所有作品、合作与不同专辑里的声音片段。', 'All tracks, collaborations and albums.', 'すべての作品・アルバムをまとめて表示。')}
        tracks={tracks}
        coverClassName="collection-hero-cover--round"
        extraMeta={<span>{albums.length} {tx('张专辑', 'albums', 'アルバム')}</span>}
      />
      {albums.length > 0 && (
        <div className="artist-albums-strip" aria-label={tx('歌手专辑', 'Artist Albums', 'アルバム')}>
          {albums.map((album) => (
            <button key={album.key} type="button" className="artist-album-pill" onClick={() => navigate({ name: 'album', key: album.key })}>
              <Cover seed={`album:${album.album}`} trackId={album.cover_track_id} className="artist-album-pill-cover" flat />
              <span className="min-w-0 text-left">
                <strong className="block truncate">{album.album}</strong>
                <small>{album.year ?? tx('专辑', 'Album', 'アルバム')} · {album.track_count} {tx('首', 'tracks', '曲')}</small>
              </span>
              <ChevronRight size={15} className="ml-auto shrink-0 opacity-50" />
            </button>
          ))}
        </div>
      )}
      <TrackList tracks={tracks} />
    </div>
  );
}

// ── Recent & favorites ─────────────────────────────────────────────────────

export function RecentView() {
  const { t, tx } = useI18n();
  const tracks = useAppStore((state) => state.recentTracks);
  const loading = useAppStore((state) => state.loading);
  const navigate = useAppStore((state) => state.navigate);
  if (loading && tracks.length === 0) return <DetailSkeleton />;
  return (
    <div className="view-stack">
      <CollectionHero
        seed="recent:sonora"
        title={t.pageRecent}
        eyebrow="LISTENING HISTORY"
        description={tx('那些刚刚经过耳边的旋律，按最近播放时间排列。', 'Tracks you listened to recently, newest first.', '最近再生した曲を新しい順に表示。')}
        tracks={tracks}
        coverClassName="collection-hero-cover--recent"
        tone="recent"
      />
      {tracks.length === 0 ? (
        <EmptyState icon={<History size={28} />} title={tx('还没有播放记录', 'No listening history yet', '再生履歴がありません')} description={tx('从音乐库播放一首歌，它会自动出现在这里。', 'Play any song from Library and it will appear here.', 'ライブラリから曲を再生すると表示されます。')} action={<button type="button" className="sonora-btn is-primary is-sm" onClick={() => navigate({ name: 'library' })}>{tx('去音乐库', 'Go to Library', 'ライブラリへ')}</button>} />
      ) : (
        <TrackList tracks={tracks} />
      )}
    </div>
  );
}

export function FavoritesView() {
  const { t, tx } = useI18n();
  const tracks = useAppStore((state) => state.favoriteTracks);
  const loading = useAppStore((state) => state.loading);
  const navigate = useAppStore((state) => state.navigate);
  if (loading && tracks.length === 0) return <DetailSkeleton />;
  return (
    <div className="view-stack">
      <CollectionHero
        seed="favorites:sonora"
        title={t.pageFavorites}
        eyebrow="LIKED SONGS"
        description={tx('点亮的每一颗心，都值得被认真听见。', 'Every track you loved, gathered in one place.', 'お気に入りに登録した大切な曲たち。')}
        tracks={tracks}
        tone="favorite"
      />
      {tracks.length === 0 ? (
        <EmptyState icon={<Heart size={28} />} title={tx('还没有收藏的曲目', 'No favorites yet', 'お気に入りがありません')} description={tx('在曲目列表或播放栏点击心形图标，把喜欢的歌收进这里。', 'Tap the heart icon on any track to save it here.', 'ハートボタンを押してお気に入りに追加できます。')} action={<button type="button" className="sonora-btn is-primary is-sm" onClick={() => navigate({ name: 'library' })}>{tx('发现音乐', 'Browse Library', '音楽を探す')}</button>} />
      ) : (
        <TrackList tracks={tracks} />
      )}
    </div>
  );
}

export function SearchView({ query }: { query: string }) {
  const { tx } = useI18n();
  const results = useAppStore((state) => state.searchResults);
  const loading = useAppStore((state) => state.loading);
  const navigate = useAppStore((state) => state.navigate);
  const setSearchInput = useAppStore((state) => state.setSearchInput);
  if (loading && (!results || results.query !== query)) return <DetailSkeleton />;
  const current = results?.query === query ? results : { query, tracks: [], albums: [], artists: [] };
  const total = current.tracks.length + current.albums.length + current.artists.length;
  return (
    <div className="view-stack">
      <section className="search-summary">
        <div className="search-summary-icon"><SearchX size={23} /></div>
        <div className="min-w-0 flex-1">
          <p className="sonora-eyebrow">SEARCH RESULTS</p>
          <h2>“{query}” {tx('的搜索结果', 'results', 'の検索結果')}</h2>
          <p>{tx(`找到 ${current.tracks.length} 首曲目、${current.albums.length} 张专辑和 ${current.artists.length} 位歌手`, `${current.tracks.length} tracks, ${current.albums.length} albums and ${current.artists.length} artists`, `曲 ${current.tracks.length} ・ アルバム ${current.albums.length} ・ 歌手 ${current.artists.length}`)}</p>
        </div>
        <button type="button" className="sonora-btn is-soft is-sm" onClick={() => { setSearchInput(query); navigate({ name: 'library' }); }}>
          <Library size={15} /> {tx('回到音乐库', 'Back to Library', 'ライブラリへ戻る')}
        </button>
      </section>

      {total === 0 ? (
        <EmptyState
          icon={<SearchX size={28} />}
          title={tx('没有找到匹配的内容', 'No matching results', '一致する項目がありません')}
          description={tx('可以尝试歌曲名、歌手、专辑、类型，或像 FLAC、24bit、96kHz 这样的格式关键词。', 'Try title, artist, album, genre or format keywords like FLAC, 24bit, 96kHz.', '曲名・歌手・アルバムや FLAC・24bit などの形式でも検索できます。')}
        />
      ) : (
        <>
          {current.albums.length > 0 && (
            <section>
              <div className="result-section-head"><h3><Disc3 size={17} /> {tx('专辑', 'Albums', 'アルバム')}</h3><span>{current.albums.length}</span></div>
              <div className="search-album-row">
                {current.albums.map((album) => (
                  <button key={album.key} type="button" className="search-album-card" onClick={() => navigate({ name: 'album', key: album.key })}>
                    <Cover seed={`album:${album.album}`} trackId={album.cover_track_id} className="search-album-cover" />
                    <span className="min-w-0"><strong className="block truncate">{album.album}</strong><small className="block truncate">{album.album_artist ?? tx('未知歌手', 'Unknown', '不明')} · {album.year ?? '—'}</small></span>
                  </button>
                ))}
              </div>
            </section>
          )}
          {current.artists.length > 0 && (
            <section>
              <div className="result-section-head"><h3><Mic2 size={17} /> {tx('歌手', 'Artists', 'アーティスト')}</h3><span>{current.artists.length}</span></div>
              <div className="search-artist-row">
                {current.artists.map((artist) => (
                  <button key={artist.id} type="button" className="search-artist-chip" onClick={() => navigate({ name: 'artist', artist: artist.name })}>
                    <Cover seed={`artist:${artist.name}`} trackId={artist.cover_track_id} className="search-artist-avatar" />
                    <span className="min-w-0"><strong className="block truncate">{artist.name}</strong><small>{artist.track_count} {tx('首', 'tracks', '曲')} · {artist.album_count} {tx('张专辑', 'albums', '枚')}</small></span>
                  </button>
                ))}
              </div>
            </section>
          )}
          {current.tracks.length > 0 && (
            <section>
              <div className="result-section-head"><h3><AudioLines size={17} /> {tx('曲目', 'Tracks', '曲')}</h3><span>{current.tracks.length}</span></div>
              <TrackList tracks={current.tracks} contextIds={current.tracks.map((track) => track.id)} />
            </section>
          )}
        </>
      )}
    </div>
  );
}

export function formatPlaylistUpdated(timestamp: number): string {
  return `${formatRelativeTime(timestamp)}更新`;
}
