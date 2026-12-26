import { useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowDownWideNarrow,
  ArrowUpRight,
  ArrowUpWideNarrow,
  AudioLines,
  Check,
  Clock3,
  Disc3,
  Heart,
  LayoutGrid,
  List,
  Play,
  SearchX,
  Shuffle,
  Sparkles,
  Waves,
} from 'lucide-react';
import { useAppStore } from '../store/useAppStore';
import { useI18n } from '../lib/i18n';
import { getThemeSkinDef } from '../lib/theme';
import type { TrackSortField } from '../types';
import { cx, formatCount, formatTotalDuration } from '../lib/format';
import { Cover } from './Cover';
import { TrackGrid, TrackList } from './TrackList';
import { EmptyState } from './ui';

const AZ_LETTERS = ['#', ...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'.split('')];

export function LibraryView() {
  const { lang, t, tx } = useI18n();
  const themeSkin = useAppStore((state) => state.settings.appearance.theme_skin);
  const themeMode = useAppStore((state) => (state.settings.appearance.theme === 'light' ? 'light' : 'dark'));
  const skinDef = getThemeSkinDef(themeSkin, themeMode);
  const heroTitle = lang === 'en-US' ? skinDef.heroTitle.en : lang === 'ja-JP' ? skinDef.heroTitle.ja : skinDef.heroTitle.zh;
  const heroLead = lang === 'en-US' ? skinDef.heroLead.en : lang === 'ja-JP' ? skinDef.heroLead.ja : skinDef.heroLead.zh;
  const tracks = useAppStore((state) => state.tracks);
  const trackTotal = useAppStore((state) => state.trackTotal);
  const trackHasMore = useAppStore((state) => state.trackHasMore);
  const loadingMoreTracks = useAppStore((state) => state.loadingMoreTracks);
  const loadMoreLibraryTracks = useAppStore((state) => state.loadMoreLibraryTracks);
  const loading = useAppStore((state) => state.loading);
  const filter = useAppStore((state) => state.libraryFilter);
  const setFilter = useAppStore((state) => state.setLibraryFilter);
  const librarySort = useAppStore((state) => state.librarySort);
  const libraryDesc = useAppStore((state) => state.libraryDesc);
  const setLibrarySort = useAppStore((state) => state.setLibrarySort);
  const toggleLibrarySortDir = useAppStore((state) => state.toggleLibrarySortDir);
  const view = useAppStore((state) => (state.settings.appearance.library_view === 'grid' ? 'grid' : 'list'));
  const setView = useAppStore((state) => state.setLibraryView);
  const counts = useAppStore((state) => state.counts);
  const albums = useAppStore((state) => state.albums);
  const runtime = useAppStore((state) => state.runtime);
  const playTrack = useAppStore((state) => state.playTrack);
  const pushToast = useAppStore((state) => state.pushToast);
  const navigate = useAppStore((state) => state.navigate);
  const immersiveOpen = useAppStore((state) => state.immersiveOpen);
  const setImmersive = useAppStore((state) => state.setImmersive);
  const [activeLetter, setActiveLetter] = useState<string | null>(null);
  const [jumpReq, setJumpReq] = useState<{ index: number; token: number } | null>(null);
  const loadMoreSentinelRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const node = loadMoreSentinelRef.current;
    if (!node || !trackHasMore || typeof IntersectionObserver === 'undefined') return;
    const observer = new IntersectionObserver((entries) => {
      if (entries.some((entry) => entry.isIntersecting)) void loadMoreLibraryTracks();
    }, { rootMargin: '600px 0px', threshold: 0.01 });
    observer.observe(node);
    return () => observer.disconnect();
  }, [trackHasMore, tracks.length, loadMoreLibraryTracks]);

  const FILTERS: Array<{ value: 'all' | 'hires' | 'multi_source'; label: string }> = [
    { value: 'all', label: tx('全部', 'All', 'すべて') },
    { value: 'hires', label: 'Hi-Res' },
    { value: 'multi_source', label: tx('多源可选', 'Multi-Source', '複数音源') },
  ];

  const SORT_OPTIONS: Array<{ value: TrackSortField; label: string }> = [
    { value: 'title', label: tx('标题 A–Z', 'Title A–Z', 'タイトル A–Z') },
    { value: 'added', label: tx('添加时间', 'Date Added', '追加日') },
    { value: 'artist', label: tx('歌手 A–Z', 'Artist A–Z', 'アーティスト A–Z') },
    { value: 'album', label: tx('专辑 A–Z', 'Album A–Z', 'アルバム A–Z') },
    { value: 'duration', label: tx('时长', 'Duration', '再生時間') },
    { value: 'last_played', label: tx('最近播放', 'Last Played', '最近再生') },
    { value: 'play_count', label: tx('播放次数', 'Play Count', '再生回数') },
  ];

  const showAzStrip =
    view === 'list' &&
    tracks.length > 15 &&
    (librarySort === 'title' || librarySort === 'artist' || librarySort === 'album');

  const jumpToLetter = (letter: string) => {
    setActiveLetter(letter);
    const keyOf = (tr: typeof tracks[number]) => {
      if (librarySort === 'artist') return (tr.artists[0] ?? '').trim();
      if (librarySort === 'album') return (tr.album ?? '').trim();
      return tr.title.trim();
    };
    const isAlpha = (ch: string) => ch >= 'A' && ch <= 'Z';
    let idx = -1;
    if (letter === '#') {
      idx = tracks.findIndex((tr) => {
        const s = keyOf(tr);
        return !s || !isAlpha(s[0].toUpperCase());
      });
    } else {
      idx = tracks.findIndex((tr) => {
        const s = keyOf(tr);
        return Boolean(s) && s[0].toUpperCase() === letter;
      });
      if (idx < 0) {
        idx = tracks.findIndex((tr) => {
          const s = keyOf(tr);
          if (!s) return false;
          const ch = s[0].toUpperCase();
          return isAlpha(ch) && (libraryDesc ? ch <= letter : ch >= letter);
        });
      }
    }
    if (idx >= 0) setJumpReq({ index: idx, token: Date.now() });
  };

  const contextIds = useMemo(() => tracks.map((track) => track.id), [tracks]);
  const totalDuration = useMemo(() => tracks.reduce((sum, track) => sum + track.duration_ms, 0), [tracks]);
  const hiresCount = useMemo(() => tracks.filter((track) => track.hires).length, [tracks]);

  const playAll = () => {
    if (tracks.length === 0) {
      pushToast('info', tx('这里暂时没有可播放的曲目', 'No playable tracks here', '再生できる曲がありません'), tx('试试切换筛选条件或重新扫描音源', 'Try changing filters or rescanning sources', 'フィルター変更または再スキャンをお試しください'));
      return;
    }
    void playTrack(tracks[0].id, contextIds);
  };

  const shuffleAll = () => {
    if (tracks.length === 0) return;
    const shuffled = [...tracks];
    for (let i = shuffled.length - 1; i > 0; i -= 1) {
      const j = Math.floor(Math.random() * (i + 1));
      [shuffled[i], shuffled[j]] = [shuffled[j], shuffled[i]];
    }
    void playTrack(shuffled[0].id, shuffled.map((track) => track.id));
  };

  const filterEmpty = tracks.length === 0 && !loading;

  return (
    <div className="view-stack">
      <section className="library-hero">
        <div className="library-hero-bg" aria-hidden="true">
          <div className="hero-theme-art" />
          <span className="library-orb one" />
          <span className="library-orb two" />
          <span className="library-grid-pattern" />
        </div>
        <div className="library-hero-content">
          <div className="min-w-0">
            <p className="sonora-eyebrow">{skinDef.eyebrow}</p>
            <h2 className="library-hero-title">{heroTitle}</h2>
            <p className="library-hero-desc">{heroLead}</p>
            <div className="library-hero-actions">
              <button type="button" className="sonora-btn is-primary is-md" onClick={playAll}>
                <Play size={17} fill="currentColor" /> {t.playAll}
              </button>
              <button type="button" className="sonora-btn is-glass is-md" onClick={shuffleAll}>
                <Shuffle size={16} /> {tx('随机播放', 'Shuffle', 'シャッフル')}
              </button>
              <button type="button" className="sonora-btn is-glass is-md library-immersive-btn" onClick={() => void setImmersive(true)} disabled={immersiveOpen}>
                <MicIcon /> {tx('沉浸歌词', 'Immersive', '没入歌詞')}
              </button>
            </div>
          </div>
          <div className="library-hero-art" aria-hidden="true">
            {(() => {
              const heroAlbums = albums.slice(0, 3);
              const firstKey = heroAlbums[0]?.key ?? (runtime === 'demo' ? '夜航星图' : '');
              const secondKey = heroAlbums[1]?.key ?? (runtime === 'demo' ? '橘子汽水日落' : '');
              const thirdKey = heroAlbums[2]?.key ?? (runtime === 'demo' ? '潮汐备忘录' : '');
              const openAlbum = (key: string) => {
                if (key) navigate({ name: 'album', key });
                else navigate({ name: 'albums' });
              };
              return (
                <>
                  <button type="button" className="hero-disc hero-disc-back" onClick={() => openAlbum(firstKey)} tabIndex={-1}>
                    <Cover seed={firstKey ? `album:${firstKey}` : 'sonora:disc-1'} trackId={heroAlbums[0]?.cover_track_id} className="h-full w-full" />
                  </button>
                  <button type="button" className="hero-disc hero-disc-mid" onClick={() => openAlbum(secondKey)} tabIndex={-1}>
                    <Cover seed={secondKey ? `album:${secondKey}` : 'sonora:disc-2'} trackId={heroAlbums[1]?.cover_track_id} className="h-full w-full" />
                  </button>
                  <button type="button" className="hero-disc hero-disc-front" onClick={() => openAlbum(thirdKey)} tabIndex={-1}>
                    <Cover seed={thirdKey ? `album:${thirdKey}` : 'sonora:disc-3'} trackId={heroAlbums[2]?.cover_track_id} className="h-full w-full" />
                  </button>
                </>
              );
            })()}
            <span className="hero-float-chip hero-float-chip-top"><Waves size={13} /> {hiresCount > 0 ? tx('Hi-Res 无损音频', 'Hi-Res Lossless', 'Hi-Res ロスレス') : tx('纯 Rust 解码内核', 'Pure Rust Engine', '純 Rust コア')}</span>
            <span className="hero-float-chip hero-float-chip-bottom"><Disc3 size={13} /> {counts.albums} {tx('张专辑', 'Albums', '枚')}</span>
          </div>
        </div>
      </section>

      <section className="library-stats-row" aria-label={t.pageLibrary}>
        <div className="library-stat">
          <span className="library-stat-icon"><AudioLines size={17} /></span>
          <div><strong>{formatCount(counts.tracks || tracks.length)}</strong><span>{tx('首曲目', 'Tracks', '曲')}</span></div>
        </div>
        <div className="library-stat">
          <span className="library-stat-icon"><Clock3 size={17} /></span>
          <div><strong>{totalDuration > 0 ? formatTotalDuration(totalDuration) : '—'}</strong><span>{tx('当前列表时长', 'Total Duration', '合計時間')}</span></div>
        </div>
        <div className="library-stat">
          <span className="library-stat-icon"><Sparkles size={17} /></span>
          <div><strong>{hiresCount}</strong><span>{tx('Hi-Res 高解析', 'Hi-Res Tracks', 'Hi-Res 音源')}</span></div>
        </div>
        <div className="library-stat">
          <span className="library-stat-icon"><Heart size={17} /></span>
          <div><strong>{formatCount(counts.albums || 0)}</strong><span>{tx('已收录专辑', 'Albums', 'アルバム')}</span></div>
        </div>
      </section>

      <section className="library-content" aria-label="曲目列表">
        <div className="library-toolbar">
          <div className="library-toolbar-left">
            <div className="filter-chips" role="group" aria-label="筛选曲目">
              {FILTERS.map((item) => (
                <button
                  key={item.value}
                  type="button"
                  className={cx('filter-chip', filter === item.value && 'is-active')}
                  onClick={() => setFilter(item.value)}
                  aria-pressed={filter === item.value}
                >
                  {filter === item.value && <Check size={13} />}
                  {item.label}
                </button>
              ))}
            </div>
            <span className="library-count-label">{tx(`已加载 ${tracks.length} / 共 ${trackTotal} 首`, `${tracks.length} loaded / ${trackTotal} tracks`, `${tracks.length} 読込済 / 全 ${trackTotal} 曲`)}</span>
          </div>
          <div className="library-toolbar-right" style={{ display: 'flex', alignItems: 'center', gap: 8 }}>
            <div className="sort-bar">
              <div className="sort-select-wrap">
                <select
                  className="sort-select"
                  value={librarySort}
                  onChange={(e) => {
                    setActiveLetter(null);
                    setLibrarySort(e.target.value as TrackSortField);
                  }}
                  aria-label={tx('排序方式', 'Sort by', '並び替え')}
                >
                  {SORT_OPTIONS.map((opt) => (
                    <option key={opt.value} value={opt.value}>{opt.label}</option>
                  ))}
                </select>
              </div>
              <button
                type="button"
                className="sort-dir-btn"
                onClick={toggleLibrarySortDir}
                title={libraryDesc ? tx('降序', 'Descending', '降順') : tx('升序', 'Ascending', '昇順')}
                aria-label={tx('切换升降序', 'Toggle sort direction', '昇順・降順を切替')}
              >
                {libraryDesc ? <ArrowDownWideNarrow size={15} /> : <ArrowUpWideNarrow size={15} />}
                <span>{libraryDesc ? 'Z–A / ↓' : 'A–Z / ↑'}</span>
              </button>
            </div>
            <div className="view-toggle" role="group" aria-label={tx('切换曲库视图', 'Toggle view', '表示切替')}>
              <button
                type="button"
                className={cx('view-toggle-btn', view === 'list' && 'is-active')}
                onClick={() => void setView('list')}
                aria-label="列表视图"
                aria-pressed={view === 'list'}
                title="列表视图"
              >
                <List size={17} />
              </button>
              <button
                type="button"
                className={cx('view-toggle-btn', view === 'grid' && 'is-active')}
                onClick={() => void setView('grid')}
                aria-label="网格视图"
                aria-pressed={view === 'grid'}
                title="网格视图"
              >
                <LayoutGrid size={16} />
              </button>
            </div>
          </div>
        </div>

        {showAzStrip && (
          <div className="az-strip" role="navigation" aria-label={tx('A–Z 快速定位', 'A–Z quick jump', 'A–Z ジャンプ')}>
            {AZ_LETTERS.map((letter) => (
              <button
                key={letter}
                type="button"
                className={cx('az-btn', activeLetter === letter && 'is-active')}
                onClick={() => jumpToLetter(letter)}
              >
                {letter}
              </button>
            ))}
          </div>
        )}

        {loading && tracks.length === 0 ? (
          <div className="skeleton-list" aria-label="正在加载音乐库">
            {Array.from({ length: 7 }).map((_, index) => (
              <div className="skeleton-row" key={index}>
                <span className="skeleton-block is-cover" />
                <span className="skeleton-lines"><i /><i /></span>
                <span className="skeleton-block is-line" />
                <span className="skeleton-block is-short" />
              </div>
            ))}
          </div>
        ) : filterEmpty ? (
          <EmptyState
            icon={filter === 'hires' ? <Sparkles size={28} /> : filter === 'multi_source' ? <ArrowUpRight size={28} /> : <SearchX size={28} />}
            title={filter === 'all' ? '音乐库还是空的' : '这个筛选下暂时没有曲目'}
            description={filter === 'all' ? '扫描本地目录、NAS 或网盘通道，把音乐带到这里。' : '切换到「全部」查看完整曲库，或到设置中扫描新的音源。'}
            action={
              filter === 'all' ? (
                <button type="button" className="sonora-btn is-primary is-sm" onClick={() => navigate({ name: 'settings', section: 'providers' })}>
                  配置音源
                </button>
              ) : (
                <button type="button" className="sonora-btn is-soft is-sm" onClick={() => setFilter('all')}>
                  查看全部曲目
                </button>
              )
            }
          />
        ) : view === 'grid' ? (
          <TrackGrid tracks={tracks} contextIds={contextIds} />
        ) : (
          <TrackList tracks={tracks} contextIds={contextIds} jumpRequest={jumpReq} />
        )}
        {(trackHasMore || loadingMoreTracks) && (
          <div ref={loadMoreSentinelRef} className="library-load-more" role="status" aria-live="polite">
            {loadingMoreTracks ? tx('正在续载下一首…', 'Loading more tracks…', '次の曲を読込中…') : tx('向下滚动续载更多曲目', 'Scroll to load more', 'スクロールでさらに読込')}
          </div>
        )}
      </section>
    </div>
  );
}

function MicIcon() {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="9" y="2" width="6" height="12" rx="3" />
      <path d="M5 10a7 7 0 0 0 14 0M12 17v4M8 21h8" />
    </svg>
  );
}
