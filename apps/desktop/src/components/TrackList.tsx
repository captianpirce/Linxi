import { memo, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import {
  ArrowDown,
  ArrowUp,
  Copy,
  Disc3,
  GripVertical,
  Heart,
  Info,
  ListEnd,
  ListPlus,
  ListStart,
  Mic2,
  Pause,
  Play,
  Sparkles,
  Trash2,
} from 'lucide-react';
import { useAppStore } from '../store/useAppStore';
import { useI18n } from '../lib/i18n';
import type { Track } from '../types';
import { cx, formatQuality, formatSampleRate, formatTime } from '../lib/format';
import { Cover } from './Cover';

interface ContextMenuState {
  track: Track;
  selectedTracks?: Track[];
  x: number;
  y: number;
  contextIds: string[];
  onRemove?: () => void;
  removeLabel?: string;
}

function TrackContextMenu({
  menu,
  onClose,
}: {
  menu: ContextMenuState;
  onClose: () => void;
}) {
  const { tx } = useI18n();
  const menuRef = useRef<HTMLDivElement>(null);
  const currentTrackId = useAppStore((s) => s.player.track_id);
  const isPlayingState = useAppStore((s) => s.player.status === 'playing');
  const playTrack = useAppStore((s) => s.playTrack);
  const togglePlay = useAppStore((s) => s.togglePlay);
  const queueAddNext = useAppStore((s) => s.queueAddNext);
  const queueAddEnd = useAppStore((s) => s.queueAddEnd);
  const openPlaylistPicker = useAppStore((s) => s.openPlaylistPicker);
  const toggleFavorite = useAppStore((s) => s.toggleFavorite);
  const navigate = useAppStore((s) => s.navigate);
  const openTrackInfo = useAppStore((s) => s.openTrackInfo);
  const openScrapeModal = useAppStore((s) => s.openScrapeModal);
  const pushToast = useAppStore((s) => s.pushToast);

  const [pos, setPos] = useState({ left: menu.x, top: menu.y });

  useEffect(() => {
    const el = menuRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const pad = 10;
    const left = Math.max(pad, Math.min(menu.x, window.innerWidth - rect.width - pad));
    const top = Math.max(pad, Math.min(menu.y, window.innerHeight - rect.height - pad));
    setPos({ left, top });
  }, [menu.x, menu.y]);

  useEffect(() => {
    const onPointerDown = (event: PointerEvent) => {
      if (menuRef.current && !menuRef.current.contains(event.target as Node)) onClose();
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        onClose();
      }
    };
    const onScroll = () => onClose();
    document.addEventListener('pointerdown', onPointerDown, true);
    document.addEventListener('keydown', onKeyDown, true);
    window.addEventListener('scroll', onScroll, true);
    window.addEventListener('resize', onScroll);
    return () => {
      document.removeEventListener('pointerdown', onPointerDown, true);
      document.removeEventListener('keydown', onKeyDown, true);
      window.removeEventListener('scroll', onScroll, true);
      window.removeEventListener('resize', onScroll);
    };
  }, [onClose]);

  const { track } = menu;
  const batchTracks = menu.selectedTracks && menu.selectedTracks.length > 1 ? menu.selectedTracks : null;
  const targetIds = batchTracks ? batchTracks.map((t) => t.id) : [track.id];
  const isCurrentPlaying = !batchTracks && currentTrackId === track.id && isPlayingState;
  const artistName = track.artists[0] ?? '';

  const copyInfo = () => {
    const text = batchTracks
      ? batchTracks.map((t) => (t.artists.length > 0 ? `${t.title} - ${t.artists.join(' / ')}` : t.title)).join('\n')
      : track.artists.length > 0 ? `${track.title} - ${track.artists.join(' / ')}` : track.title;
    void navigator.clipboard?.writeText(text).then(
      () => pushToast('success', tx('已复制曲目信息', 'Copied track info', '曲情報をコピーしました'), batchTracks ? `${batchTracks.length} ${tx('首曲目', 'tracks', '曲')}` : text),
      () => pushToast('error', tx('复制失败', 'Copy failed', 'コピー失敗'), text),
    );
    onClose();
  };

  return createPortal(
    <div
      ref={menuRef}
      className="track-context-menu"
      role="menu"
      aria-label={batchTracks ? `${batchTracks.length} tracks` : track.title}
      style={{ left: pos.left, top: pos.top }}
    >
      <div className="track-context-header">
        <strong>{batchTracks ? tx(`已选 ${batchTracks.length} 首曲目`, `${batchTracks.length} Tracks Selected`, `${batchTracks.length} 曲を選択中`) : track.title}</strong>
        <small>{batchTracks ? tx('批量操作', 'Batch Actions', '一括操作') : (track.artists.join(' / ') || tx('未知歌手', 'Unknown Artist', '不明なアーティスト'))}</small>
      </div>
      <button
        type="button"
        className="track-context-item"
        role="menuitem"
        onClick={() => {
          if (batchTracks) void playTrack(targetIds[0], targetIds);
          else if (isCurrentPlaying) void togglePlay();
          else void playTrack(track.id, menu.contextIds);
          onClose();
        }}
      >
        {isCurrentPlaying ? <Pause size={15} /> : <Play size={15} />}
        <span>{batchTracks ? tx('播放所选曲目', 'Play Selected', '選択曲を再生') : isCurrentPlaying ? tx('暂停播放', 'Pause', '一時停止') : tx('立即播放', 'Play Now', '今すぐ再生')}</span>
      </button>
      <button
        type="button"
        className="track-context-item"
        role="menuitem"
        onClick={() => {
          void queueAddNext(targetIds);
          onClose();
        }}
      >
        <ListStart size={15} />
        <span>{tx('下一首播放', 'Play Next', '次に再生')}</span>
      </button>
      <button
        type="button"
        className="track-context-item"
        role="menuitem"
        onClick={() => {
          void queueAddEnd(targetIds);
          onClose();
        }}
      >
        <ListEnd size={15} />
        <span>{tx('添加到队列末尾', 'Add to Queue', 'キューに追加')}</span>
      </button>
      <div className="track-context-sep" />
      <button
        type="button"
        className="track-context-item"
        role="menuitem"
        onClick={() => {
          openPlaylistPicker({ trackIds: targetIds, label: batchTracks ? undefined : track.title });
          onClose();
        }}
      >
        <ListPlus size={15} />
        <span>{tx('添加到歌单…', 'Add to Playlist…', 'プレイリストに追加…')}</span>
      </button>
      <button
        type="button"
        className="track-context-item"
        role="menuitem"
        onClick={() => {
          if (batchTracks) {
            for (const bt of batchTracks) void toggleFavorite(bt.id, true);
            pushToast('success', tx('已批量加入收藏', 'Added to Favorites', 'お気に入りに追加しました'), `${batchTracks.length} ${tx('首曲目', 'tracks', '曲')}`);
          } else {
            void toggleFavorite(track.id);
          }
          onClose();
        }}
      >
        <Heart size={15} fill={!batchTracks && track.favorite ? 'currentColor' : 'none'} />
        <span>{batchTracks ? tx('全部加入收藏', 'Favorite All', 'すべてお気に入り') : track.favorite ? tx('取消收藏', 'Unfavorite', 'お気に入り解除') : tx('加入我的收藏', 'Favorite', 'お気に入りに追加')}</span>
      </button>
      {!batchTracks && (artistName || track.album) && <div className="track-context-sep" />}
      {!batchTracks && artistName && (
        <button
          type="button"
          className="track-context-item"
          role="menuitem"
          onClick={() => {
            navigate({ name: 'artist', artist: artistName });
            onClose();
          }}
        >
          <Mic2 size={15} />
          <span>{tx('查看歌手', 'Go to Artist', 'アーティストを表示')}</span>
        </button>
      )}
      {!batchTracks && track.album && (
        <button
          type="button"
          className="track-context-item"
          role="menuitem"
          onClick={() => {
            navigate({
              name: 'album',
              key: track.album_artist ? `${track.album_artist}\u001f${track.album}` : track.album!,
            });
            onClose();
          }}
        >
          <Disc3 size={15} />
          <span>{tx('查看专辑', 'Go to Album', 'アルバムを表示')}</span>
        </button>
      )}
      <div className="track-context-sep" />
      <button type="button" className="track-context-item" role="menuitem" onClick={copyInfo}>
        <Copy size={15} />
        <span>{tx('复制曲目信息', 'Copy Track Info', '曲情報をコピー')}</span>
      </button>
      {batchTracks && (
        <button
          type="button"
          className="track-context-item"
          role="menuitem"
          onClick={() => {
            const cfg = useAppStore.getState().settings.scraper;
            void useAppStore
              .getState()
              .startBatchScrape(targetIds, Boolean(cfg?.write_back_local || cfg?.write_back_nas));
            onClose();
          }}
        >
          <Sparkles size={15} />
          <span>{tx('批量刮削标签', 'Batch Scrape Tags', 'タグを一括取得')}</span>
        </button>
      )}
      {!batchTracks && (
        <button
          type="button"
          className="track-context-item"
          role="menuitem"
          onClick={() => {
            openScrapeModal(track.id);
            onClose();
          }}
        >
          <Sparkles size={15} />
          <span>{tx('编辑 / 刮削标签（QQ 音乐优先）', 'Edit / Scrape Tags', 'タグ編集・取得')}</span>
        </button>
      )}
      {!batchTracks && (
        <button
          type="button"
          className="track-context-item"
          role="menuitem"
          onClick={() => {
            openTrackInfo(track.id);
            onClose();
          }}
        >
          <Info size={15} />
          <span>{tx('曲目详情与音源信息', 'Track Properties', '曲の詳細・音源情報')}</span>
        </button>
      )}
      {!batchTracks && menu.onRemove && (
        <>
          <div className="track-context-sep" />
          <button
            type="button"
            className="track-context-item is-danger"
            role="menuitem"
            onClick={() => {
              menu.onRemove?.();
              onClose();
            }}
          >
            <Trash2 size={15} />
            <span>{menu.removeLabel ?? tx('从歌单移除', 'Remove from Playlist', 'リストから削除')}</span>
          </button>
        </>
      )}
    </div>,
    document.body,
  );
}

interface TrackRowProps {
  track: Track;
  index: number;
  contextIds: string[];
  showAlbum?: boolean;
  showFormat?: boolean;
  onRemove?: () => void;
  onMoveUp?: () => void;
  onMoveDown?: () => void;
  canMoveUp?: boolean;
  canMoveDown?: boolean;
  removeLabel?: string;
  selected?: boolean;
  onSelectClick?: (event: React.MouseEvent, track: Track, index: number) => void;
  onContextMenu?: (event: React.MouseEvent, track: Track) => void;
  draggable?: boolean;
  isDragging?: boolean;
  isDragOver?: boolean;
  onDragStart?: (event: React.DragEvent, index: number) => void;
  onDragOver?: (event: React.DragEvent, index: number) => void;
  onDrop?: (event: React.DragEvent, index: number) => void;
  onDragEnd?: () => void;
}

function qualitySummary(track: Track): string {
  if (!track.best_codec) return 'AUDIO';
  const rate = track.best_sample_rate ? ` ${formatSampleRate(track.best_sample_rate)}` : '';
  const depth = track.best_bit_depth ? ` / ${track.best_bit_depth}bit` : '';
  const bitrate = !track.best_sample_rate && track.best_bitrate ? ` ${Math.round(track.best_bitrate / 1000)}kbps` : '';
  return `${track.best_codec.toUpperCase()}${depth}${rate}${bitrate}`;
}

function Equalizer({ playing }: { playing: boolean }) {
  const { tx } = useI18n();
  return (
    <span className={cx('eq-bars', playing && 'is-playing')} aria-label={playing ? tx('正在播放', 'Playing', '再生中') : tx('已暂停', 'Paused', '一時停止中')}>
      <i />
      <i />
      <i />
    </span>
  );
}

export const TrackRow = memo(function TrackRow({
  track,
  index,
  contextIds,
  showAlbum = true,
  showFormat = true,
  onRemove,
  onMoveUp,
  onMoveDown,
  canMoveUp = false,
  canMoveDown = false,
  removeLabel,
  selected = false,
  onSelectClick,
  onContextMenu,
  draggable = false,
  isDragging = false,
  isDragOver = false,
  onDragStart,
  onDragOver,
  onDrop,
  onDragEnd,
}: TrackRowProps) {
  const { tx } = useI18n();
  const isCurrent = useAppStore((state) => state.player.track_id === track.id);
  const isPlaying = useAppStore((state) => state.player.track_id === track.id && state.player.status === 'playing');
  const playTrack = useAppStore((state) => state.playTrack);
  const togglePlay = useAppStore((state) => state.togglePlay);
  const toggleFavorite = useAppStore((state) => state.toggleFavorite);
  const openPlaylistPicker = useAppStore((state) => state.openPlaylistPicker);
  const navigate = useAppStore((state) => state.navigate);
  const coverSeed = track.cover_key ?? `album:${track.album ?? track.title}`;
  const effectiveRemoveLabel = removeLabel ?? tx('从歌单移除', 'Remove from playlist', 'リストから削除');

  return (
    <div
      className={cx('track-row', isCurrent && 'is-current', selected && 'is-selected', isDragging && 'is-dragging', isDragOver && 'is-drag-over')}
      onClick={onSelectClick ? (event) => onSelectClick(event, track, index) : undefined}
      onDoubleClick={() => void playTrack(track.id, contextIds)}
      onContextMenu={onContextMenu ? (event) => onContextMenu(event, track) : undefined}
      data-track-id={track.id}
      aria-selected={selected || undefined}
      draggable={draggable || undefined}
      onDragStart={onDragStart ? (event) => onDragStart(event, index) : undefined}
      onDragOver={onDragOver ? (event) => onDragOver(event, index) : undefined}
      onDrop={onDrop ? (event) => onDrop(event, index) : undefined}
      onDragEnd={onDragEnd}
    >
      <div className="track-index-cell">
        {draggable && (
          <span className="track-drag-handle" aria-hidden="true" title={tx('拖拽调整顺序', 'Drag to reorder', 'ドラッグで並べ替え')}>
            <GripVertical size={13} />
          </span>
        )}
        <span className="track-index-number">{String(index + 1).padStart(2, '0')}</span>
        {isCurrent ? (
          <button
            type="button"
            className="track-index-state"
            onClick={() => void togglePlay()}
            aria-label={isPlaying ? tx('暂停', 'Pause', '一時停止') : tx('继续播放', 'Resume', '再開')}
          >
            <Equalizer playing={isPlaying} />
          </button>
        ) : (
          <button
            type="button"
            className="track-index-play"
            onClick={() => void playTrack(track.id, contextIds)}
            aria-label={`${tx('播放', 'Play', '再生')} ${track.title}`}
          >
            <Play size={14} fill="currentColor" />
          </button>
        )}
      </div>

      <div className="track-main-cell">
        <div className="track-cover-wrap">
          <Cover seed={coverSeed} trackId={track.id} title={track.album ?? track.title} className="track-cover" flat />
          <button
            type="button"
            className="track-cover-play"
            onClick={() => void (isCurrent ? togglePlay() : playTrack(track.id, contextIds))}
            aria-label={isPlaying ? `${tx('暂停', 'Pause', '一時停止')} ${track.title}` : `${tx('播放', 'Play', '再生')} ${track.title}`}
          >
            {isPlaying ? <Pause size={16} fill="currentColor" /> : <Play size={16} fill="currentColor" />}
          </button>
        </div>
        <div className="track-title-wrap">
          <div className="track-title-line">
            <button
              type="button"
              className="track-title-btn"
              onClick={() => void playTrack(track.id, contextIds)}
              title={`${tx('播放', 'Play', '再生')} ${track.title}`}
            >
              {track.title}
            </button>
            {track.hires && <span className="quality-tag is-hires">Hi-Res</span>}
          </div>
          <div className="track-sub-line">
            <button
              type="button"
              className="track-artist-btn"
              disabled={track.artists.length === 0}
              onClick={() => { if (track.artists[0]) navigate({ name: 'artist', artist: track.artists[0] }); }}
              title={track.artists.join(' / ')}
            >
              {track.artists.join(' / ') || tx('未知歌手', 'Unknown Artist', '不明なアーティスト')}
            </button>
            {track.multi_source && (
              <span className="source-tag" title={tx(`${track.source_count} 个可用音源`, `${track.source_count} available sources`, `${track.source_count} 件の音源`)}>
                {tx('多源', 'Multi', '複数')} · {track.source_count}
              </span>
            )}
            <span className="track-mobile-format">{qualitySummary(track)}</span>
          </div>
        </div>
      </div>

      {showAlbum && (
        <div className="track-album-cell">
          {track.album ? (
            <button
              type="button"
              className="track-album-link"
              onClick={() => navigate({ name: 'album', key: track.album_artist ? `${track.album_artist}\u001f${track.album}` : track.album! })}
              title={track.album}
            >
              {track.album}
            </button>
          ) : (
            <span className="track-muted">{tx('未知专辑', 'Unknown Album', '不明なアルバム')}</span>
          )}
        </div>
      )}

      {showFormat && (
        <div className="track-format-cell" title={formatQuality(track.best_codec, track.best_sample_rate, track.best_bit_depth, track.best_bitrate)}>
          <span className="track-format-codec">{track.best_codec?.toUpperCase() ?? 'AUDIO'}</span>
          <span className="track-format-spec">
            {track.best_bit_depth ? `${track.best_bit_depth}bit` : ''}
            {track.best_bit_depth && track.best_sample_rate ? ' · ' : ''}
            {track.best_sample_rate ? formatSampleRate(track.best_sample_rate) : track.best_bitrate ? `${Math.round(track.best_bitrate / 1000)} kbps` : ''}
          </span>
        </div>
      )}

      <div className="track-duration-cell">{formatTime(track.duration_ms)}</div>

      <div className="track-actions-cell">
        {onMoveUp && (
          <button type="button" className="track-action-btn track-reorder-btn" onClick={onMoveUp} disabled={!canMoveUp} aria-label={tx('上移', 'Move up', '上へ')} title={tx('上移', 'Move up', '上へ')}>
            <ArrowUp size={15} />
          </button>
        )}
        {onMoveDown && (
          <button type="button" className="track-action-btn track-reorder-btn" onClick={onMoveDown} disabled={!canMoveDown} aria-label={tx('下移', 'Move down', '下へ')} title={tx('下移', 'Move down', '下へ')}>
            <ArrowDown size={15} />
          </button>
        )}
        <button
          type="button"
          className={cx('track-action-btn track-fav-btn', track.favorite && 'is-favorite')}
          onClick={() => void toggleFavorite(track.id)}
          aria-label={track.favorite ? `${tx('取消收藏', 'Unfavorite', 'お気に入り解除')} ${track.title}` : `${tx('收藏', 'Favorite', 'お気に入り')} ${track.title}`}
          aria-pressed={track.favorite}
          title={track.favorite ? tx('取消收藏', 'Unfavorite', 'お気に入り解除') : tx('收藏', 'Favorite', 'お気に入り')}
        >
          <Heart size={16} fill={track.favorite ? 'currentColor' : 'none'} />
        </button>
        <button
          type="button"
          className="track-action-btn track-add-btn"
          onClick={() => openPlaylistPicker({ trackIds: [track.id], label: track.title })}
          aria-label={`${tx('添加到歌单', 'Add to playlist', 'プレイリストに追加')} ${track.title}`}
          title={tx('添加到歌单', 'Add to playlist', 'プレイリストに追加')}
        >
          <ListPlus size={17} />
        </button>
        {onRemove && (
          <button
            type="button"
            className="track-action-btn track-remove-btn"
            onClick={onRemove}
            aria-label={`${effectiveRemoveLabel} ${track.title}`}
            title={effectiveRemoveLabel}
          >
            <Trash2 size={15} />
          </button>
        )}
      </div>
    </div>
  );
});

interface TrackListProps {
  tracks: Track[];
  contextIds?: string[];
  showAlbum?: boolean;
  showFormat?: boolean;
  playlistMode?: boolean;
  jumpRequest?: { index: number; token: number } | null;
  onRemoveTrack?: (track: Track, index: number) => void;
  onMoveTrack?: (fromIndex: number, toIndex: number, track: Track) => void;
}

const VIRTUAL_THRESHOLD = 80;
const VIRTUAL_DEFAULT_ROW_HEIGHT = 67;
const VIRTUAL_OVERSCAN = 10;

export function TrackList({
  tracks,
  contextIds,
  showAlbum = true,
  showFormat = true,
  playlistMode = false,
  jumpRequest = null,
  onRemoveTrack,
  onMoveTrack,
}: TrackListProps) {
  const { tx } = useI18n();
  const bodyRef = useRef<HTMLDivElement>(null);
  const virtualize = tracks.length > VIRTUAL_THRESHOLD;
  const [rowHeight, setRowHeight] = useState(VIRTUAL_DEFAULT_ROW_HEIGHT);
  const [range, setRange] = useState<[number, number]>([0, Math.min(tracks.length, 40)]);
  const [contextMenu, setContextMenu] = useState<ContextMenuState | null>(null);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [dragFromIndex, setDragFromIndex] = useState<number | null>(null);
  const [dragOverIndex, setDragOverIndex] = useState<number | null>(null);
  const lastSelectedIdxRef = useRef<number | null>(null);
  const closeContextMenu = useCallback(() => setContextMenu(null), []);
  const clearSelection = useCallback(() => {
    setSelectedIds(new Set());
    lastSelectedIdxRef.current = null;
  }, []);
  const playTrack = useAppStore((s) => s.playTrack);
  const queueAddNext = useAppStore((s) => s.queueAddNext);
  const queueAddEnd = useAppStore((s) => s.queueAddEnd);
  const openPlaylistPicker = useAppStore((s) => s.openPlaylistPicker);
  const toggleFavorite = useAppStore((s) => s.toggleFavorite);
  const pushToast = useAppStore((s) => s.pushToast);
  const ids = useMemo(
    () => (contextIds && contextIds.length > 0 ? contextIds : tracks.map((track) => track.id)),
    [contextIds, tracks],
  );

  // Drop stale selections if the underlying track list changes.
  useEffect(() => {
    if (selectedIds.size === 0) return;
    const valid = new Set(tracks.map((t) => t.id));
    let changed = false;
    const next = new Set<string>();
    for (const id of selectedIds) {
      if (valid.has(id)) next.add(id);
      else changed = true;
    }
    if (changed) setSelectedIds(next);
  }, [tracks, selectedIds]);

  useEffect(() => {
    if (selectedIds.size === 0) return undefined;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !contextMenu) {
        clearSelection();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [selectedIds.size, contextMenu, clearSelection]);

  const handleRowSelect = useCallback(
    (event: React.MouseEvent, track: Track, index: number) => {
      if (!event.ctrlKey && !event.metaKey && !event.shiftKey) return;
      event.preventDefault();
      event.stopPropagation();
      setSelectedIds((prev) => {
        const next = new Set(prev);
        if (event.shiftKey && lastSelectedIdxRef.current !== null) {
          const lo = Math.min(lastSelectedIdxRef.current, index);
          const hi = Math.max(lastSelectedIdxRef.current, index);
          for (let i = lo; i <= hi; i += 1) {
            if (tracks[i]) next.add(tracks[i].id);
          }
        } else if (next.has(track.id)) {
          next.delete(track.id);
        } else {
          next.add(track.id);
        }
        return next;
      });
      lastSelectedIdxRef.current = index;
    },
    [tracks],
  );

  const selectedTracks = useMemo(
    () => (selectedIds.size > 0 ? tracks.filter((t) => selectedIds.has(t.id)) : []),
    [tracks, selectedIds],
  );

  useEffect(() => {
    if (!virtualize) {
      setRowHeight(VIRTUAL_DEFAULT_ROW_HEIGHT);
      return;
    }
    const body = bodyRef.current;
    if (!body) return;
    const readHeight = () => {
      const row = body.querySelector<HTMLElement>('[data-track-id]');
      const measured = row?.getBoundingClientRect().height ?? 0;
      if (measured > 24) {
        const next = measured + 1; // track-table-body row gap
        setRowHeight((previous) => (Math.abs(previous - next) > 0.35 ? next : previous));
        return;
      }
      const cssValue = parseFloat(getComputedStyle(body).getPropertyValue('--track-row-virtual-height'));
      if (Number.isFinite(cssValue) && cssValue > 0) setRowHeight(cssValue);
    };
    readHeight();
    const resizeObserver = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(readHeight) : null;
    if (resizeObserver) {
      resizeObserver.observe(body);
      const row = body.querySelector<HTMLElement>('[data-track-id]');
      if (row) resizeObserver.observe(row);
    }
    window.addEventListener('resize', readHeight, { passive: true });
    return () => {
      resizeObserver?.disconnect();
      window.removeEventListener('resize', readHeight);
    };
  }, [virtualize, Math.min(range[0], tracks.length), tracks.length]);

  useEffect(() => {
    if (!jumpRequest || jumpRequest.index < 0) return;
    const el = bodyRef.current;
    if (!el) return;
    const scroller = document.getElementById('app-content');
    if (scroller) {
      const elRect = el.getBoundingClientRect();
      const sRect = scroller.getBoundingClientRect();
      const targetTop = scroller.scrollTop + (elRect.top - sRect.top) + jumpRequest.index * rowHeight - 120;
      scroller.scrollTo({ top: Math.max(0, targetTop), behavior: 'smooth' });
      return;
    }
    const rect = el.getBoundingClientRect();
    const targetTop = window.scrollY + rect.top + jumpRequest.index * rowHeight - 120;
    window.scrollTo({ top: Math.max(0, targetTop), behavior: 'smooth' });
  }, [jumpRequest, rowHeight]);

  useEffect(() => {
    if (!virtualize) return;
    let raf = 0;
    const scroller = document.getElementById('app-content');
    const measure = () => {
      raf = 0;
      const el = bodyRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      const sRect = scroller?.getBoundingClientRect();
      const viewTop = (sRect ? sRect.top : 0) - rect.top;
      const viewBottom = (sRect ? sRect.bottom : window.innerHeight) - rect.top;
      const start = Math.max(0, Math.floor(viewTop / rowHeight) - VIRTUAL_OVERSCAN);
      const end = Math.min(tracks.length, Math.ceil(viewBottom / rowHeight) + VIRTUAL_OVERSCAN);
      setRange((prev) => (prev[0] === start && prev[1] === end ? prev : [start, end]));
    };
    const schedule = () => {
      if (!raf) raf = window.requestAnimationFrame(measure);
    };
    measure();
    const target: EventTarget = scroller ?? window;
    target.addEventListener('scroll', schedule, { passive: true });
    window.addEventListener('resize', schedule, { passive: true });
    return () => {
      if (raf) window.cancelAnimationFrame(raf);
      target.removeEventListener('scroll', schedule);
      window.removeEventListener('resize', schedule);
    };
  }, [virtualize, tracks.length, rowHeight]);

  const startIdx = virtualize ? Math.min(range[0], tracks.length) : 0;
  const endIdx = virtualize ? Math.min(Math.max(range[1], startIdx), tracks.length) : tracks.length;
  const visible = virtualize ? tracks.slice(startIdx, endIdx) : tracks;
  const padTop = virtualize ? startIdx * rowHeight : 0;
  const padBottom = virtualize ? Math.max(0, (tracks.length - endIdx) * rowHeight) : 0;

  return (
    <div className={cx('track-table', !showAlbum && 'no-album', !showFormat && 'no-format', playlistMode && 'has-reorder')}>
      <div className="track-table-head" aria-hidden="true">
        <span className="track-index-cell">#</span>
        <span className="track-main-cell">{tx('标题', 'Title', 'タイトル')}</span>
        {showAlbum && <span className="track-album-cell">{tx('专辑', 'Album', 'アルバム')}</span>}
        {showFormat && <span className="track-format-cell">{tx('音质', 'Quality', '音質')}</span>}
        <span className="track-duration-cell">{tx('时长', 'Time', '時間')}</span>
        <span className="track-actions-cell" />
      </div>
      <div ref={bodyRef} className="track-table-body">
        {padTop > 0 && <div style={{ height: padTop, flexShrink: 0 }} aria-hidden="true" />}
        {visible.map((track, offset) => {
          const index = startIdx + offset;
          return (
            <TrackRow
              key={`${track.id}-${index}`}
              track={track}
              index={index}
              contextIds={ids}
              showAlbum={showAlbum}
              showFormat={showFormat}
              onRemove={onRemoveTrack ? () => onRemoveTrack(track, index) : undefined}
              onMoveUp={onMoveTrack ? () => onMoveTrack(index, index - 1, track) : undefined}
              onMoveDown={onMoveTrack ? () => onMoveTrack(index, index + 1, track) : undefined}
              canMoveUp={index > 0}
              canMoveDown={index < tracks.length - 1}
              selected={selectedIds.has(track.id)}
              onSelectClick={handleRowSelect}
              draggable={Boolean(playlistMode && onMoveTrack)}
              isDragging={dragFromIndex === index}
              isDragOver={dragOverIndex === index && dragFromIndex !== null && dragFromIndex !== index}
              onDragStart={playlistMode && onMoveTrack ? (event, fromIdx) => {
                setDragFromIndex(fromIdx);
                event.dataTransfer.effectAllowed = 'move';
                event.dataTransfer.setData('text/plain', String(fromIdx));
              } : undefined}
              onDragOver={playlistMode && onMoveTrack ? (event, overIdx) => {
                if (dragFromIndex === null) return;
                event.preventDefault();
                event.dataTransfer.dropEffect = 'move';
                if (dragOverIndex !== overIdx) setDragOverIndex(overIdx);
              } : undefined}
              onDrop={playlistMode && onMoveTrack ? (event, toIdx) => {
                event.preventDefault();
                const from = dragFromIndex ?? Number(event.dataTransfer.getData('text/plain'));
                setDragFromIndex(null);
                setDragOverIndex(null);
                if (Number.isInteger(from) && from >= 0 && from !== toIdx && tracks[from]) {
                  onMoveTrack(from, toIdx, tracks[from]);
                }
              } : undefined}
              onDragEnd={playlistMode && onMoveTrack ? () => {
                setDragFromIndex(null);
                setDragOverIndex(null);
              } : undefined}
              onContextMenu={(event, item) => {
                event.preventDefault();
                const useBatch = selectedIds.has(item.id) && selectedTracks.length > 1;
                setContextMenu({
                  track: item,
                  selectedTracks: useBatch ? selectedTracks : undefined,
                  x: event.clientX,
                  y: event.clientY,
                  contextIds: ids,
                  onRemove: !useBatch && onRemoveTrack ? () => onRemoveTrack(item, index) : undefined,
                });
              }}
            />
          );
        })}
        {padBottom > 0 && <div style={{ height: padBottom, flexShrink: 0 }} aria-hidden="true" />}
      </div>
      {contextMenu && <TrackContextMenu menu={contextMenu} onClose={closeContextMenu} />}
      {selectedTracks.length > 0 && createPortal(
        <div className="batch-action-bar" role="toolbar" aria-label={tx('批量曲目操作', 'Batch Track Actions', '一括操作')}>
          <span className="batch-count-pill">{tx(`已选 ${selectedTracks.length} 首`, `${selectedTracks.length} selected`, `${selectedTracks.length} 曲選択中`)}</span>
          <button
            type="button"
            className="batch-btn is-primary"
            onClick={() => {
              const selIds = selectedTracks.map((t) => t.id);
              void playTrack(selIds[0], selIds);
              clearSelection();
            }}
          >
            <Play size={14} fill="currentColor" /> {tx('播放', 'Play', '再生')}
          </button>
          <button
            type="button"
            className="batch-btn"
            onClick={() => {
              void queueAddNext(selectedTracks.map((t) => t.id));
              clearSelection();
            }}
          >
            <ListStart size={14} /> {tx('下一首', 'Next', '次に再生')}
          </button>
          <button
            type="button"
            className="batch-btn"
            onClick={() => {
              void queueAddEnd(selectedTracks.map((t) => t.id));
              clearSelection();
            }}
          >
            <ListEnd size={14} /> {tx('入队', 'Queue', 'キュー')}
          </button>
          <button
            type="button"
            className="batch-btn"
            onClick={() => openPlaylistPicker({ trackIds: selectedTracks.map((t) => t.id) })}
          >
            <ListPlus size={14} /> {tx('加歌单', 'Playlist', 'リスト')}
          </button>
          <button
            type="button"
            className="batch-btn"
            onClick={() => {
              const selIds = selectedTracks.map((t) => t.id);
              const cfg = useAppStore.getState().settings.scraper;
              void useAppStore.getState().startBatchScrape(selIds, Boolean(cfg?.write_back_local || cfg?.write_back_nas));
              clearSelection();
            }}
          >
            <Sparkles size={14} /> {tx('批量刮削', 'Scrape', '一括取得')}
          </button>
          <button
            type="button"
            className="batch-btn"
            onClick={() => {
              for (const t of selectedTracks) void toggleFavorite(t.id, true);
              pushToast('success', tx('已批量加入收藏', 'Added to Favorites', 'お気に入りに追加しました'), `${selectedTracks.length} ${tx('首曲目', 'tracks', '曲')}`);
              clearSelection();
            }}
          >
            <Heart size={14} /> {tx('收藏', 'Fav', 'お気に入り')}
          </button>
          <button
            type="button"
            className="batch-btn"
            onClick={() => setSelectedIds(new Set(tracks.map((t) => t.id)))}
          >
            {tx('全选', 'All', '全選択')}
          </button>
          <button type="button" className="batch-btn is-ghost" onClick={clearSelection}>
            {tx('取消', 'Clear', '解除')}
          </button>
        </div>,
        document.body,
      )}
    </div>
  );
}

interface TrackGridProps {
  tracks: Track[];
  contextIds?: string[];
}

export function TrackGrid({ tracks, contextIds }: TrackGridProps) {
  const { tx } = useI18n();
  const currentTrackId = useAppStore((state) => state.player.track_id);
  const isPlayingState = useAppStore((state) => state.player.status === 'playing');
  const playTrack = useAppStore((state) => state.playTrack);
  const togglePlay = useAppStore((state) => state.togglePlay);
  const toggleFavorite = useAppStore((state) => state.toggleFavorite);
  const openPlaylistPicker = useAppStore((state) => state.openPlaylistPicker);
  const navigate = useAppStore((state) => state.navigate);
  const [contextMenu, setContextMenu] = useState<ContextMenuState | null>(null);
  const closeContextMenu = useCallback(() => setContextMenu(null), []);
  const ids = useMemo(
    () => (contextIds && contextIds.length > 0 ? contextIds : tracks.map((track) => track.id)),
    [contextIds, tracks],
  );
  const outerRef = useRef<HTMLDivElement>(null);
  const [layout, setLayout] = useState({ columns: 5, rowStride: 250 });
  const [gridRange, setGridRange] = useState<[number, number]>([0, 25]);
  const rows = Math.max(1, Math.ceil(tracks.length / Math.max(1, layout.columns)));

  useEffect(() => {
    const outer = outerRef.current;
    if (!outer) return;
    const measure = () => {
      const inner = outer.querySelector<HTMLElement>('.track-grid');
      if (!inner) return;
      const style = getComputedStyle(inner);
      const columns = Math.max(1, style.gridTemplateColumns.split(' ').filter((part) => part.endsWith('px')).length);
      const rowGap = parseFloat(style.rowGap) || 22;
      const card = inner.querySelector<HTMLElement>('.track-card');
      const cardHeight = card?.getBoundingClientRect().height ?? 0;
      const width = outer.clientWidth;
      const estimated = cardHeight > 0 ? cardHeight + rowGap : (width - 18 * (columns - 1)) / columns + 96 + rowGap;
      setLayout((previous) => (
        previous.columns === columns && Math.abs(previous.rowStride - estimated) < 0.4
          ? previous
          : { columns, rowStride: estimated }
      ));
    };
    const frame = requestAnimationFrame(measure);
    const resizeObserver = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(measure) : null;
    resizeObserver?.observe(outer);
    const firstCard = outer.querySelector<HTMLElement>('.track-card');
    if (firstCard) resizeObserver?.observe(firstCard);
    window.addEventListener('resize', measure, { passive: true });
    return () => {
      cancelAnimationFrame(frame);
      resizeObserver?.disconnect();
      window.removeEventListener('resize', measure);
    };
  }, [tracks.length]);

  useEffect(() => {
    const outer = outerRef.current;
    if (!outer) return;
    let frame = 0;
    const update = () => {
      frame = 0;
      const rect = outer.getBoundingClientRect();
      const scroller = document.getElementById('app-content');
      const sRect = scroller?.getBoundingClientRect();
      const viewTop = Math.max(0, (sRect?.top ?? 0) - rect.top);
      const viewBottom = Math.max(viewTop, Math.min(rect.height, (sRect?.bottom ?? window.innerHeight) - rect.top));
      const stride = Math.max(40, layout.rowStride);
      const firstRow = Math.max(0, Math.floor(viewTop / stride) - 2);
      const lastRow = Math.min(rows - 1, Math.ceil(viewBottom / stride) + 2);
      const start = Math.min(tracks.length, firstRow * layout.columns);
      const end = Math.min(tracks.length, (lastRow + 1) * layout.columns);
      setGridRange((previous) => (previous[0] === start && previous[1] === end ? previous : [start, end]));
    };
    const schedule = () => {
      if (frame === 0) frame = requestAnimationFrame(update);
    };
    update();
    const scroller = document.getElementById('app-content');
    scroller?.addEventListener('scroll', schedule, { passive: true });
    window.addEventListener('scroll', schedule, { passive: true });
    window.addEventListener('resize', schedule, { passive: true });
    return () => {
      if (frame) cancelAnimationFrame(frame);
      scroller?.removeEventListener('scroll', schedule);
      window.removeEventListener('scroll', schedule);
      window.removeEventListener('resize', schedule);
    };
  }, [tracks.length, rows, layout.columns, layout.rowStride]);

  const visibleTracks = tracks.slice(gridRange[0], gridRange[1]);
  const totalHeight = tracks.length === 0 ? 0 : Math.max(0, rows * layout.rowStride - 22);

  return (
    <div ref={outerRef} className="track-grid-virtual" style={{ height: totalHeight }}>
      <div className="track-grid" style={{ position: 'absolute', top: 0, left: 0, right: 0, transform: `translate3d(0, ${Math.floor(Math.min(gridRange[0], Math.max(0, tracks.length - 1)) / layout.columns) * layout.rowStride}px, 0)` }}>
      {visibleTracks.map((track, localIndex) => {
        const isCurrent = currentTrackId === track.id;
        const isPlaying = isCurrent && isPlayingState;
        const coverSeed = track.cover_key ?? `album:${track.album ?? track.title}`;
        return (
          <article
            key={track.id}
            data-grid-index={gridRange[0] + localIndex}
            className={cx('track-card', isCurrent && 'is-current')}
            onDoubleClick={() => void playTrack(track.id, ids)}
            onContextMenu={(event) => {
              event.preventDefault();
              setContextMenu({ track, x: event.clientX, y: event.clientY, contextIds: ids });
            }}
          >
            <div className="track-card-cover-wrap">
              <Cover seed={coverSeed} trackId={track.id} title={track.album ?? track.title} className="track-card-cover" />
              <div className="track-card-badges">
                {track.hires && <span className="quality-tag is-hires is-on-cover">Hi-Res</span>}
                {track.multi_source && <span className="source-tag is-on-cover">{tx('多源', 'Multi', '複数')} · {track.source_count}</span>}
              </div>
              <button
                type="button"
                className={cx('track-card-fav', track.favorite && 'is-favorite')}
                onClick={() => void toggleFavorite(track.id)}
                aria-label={track.favorite ? `${tx('取消收藏', 'Unfavorite', 'お気に入り解除')} ${track.title}` : `${tx('收藏', 'Favorite', 'お気に入り')} ${track.title}`}
                aria-pressed={track.favorite}
              >
                <Heart size={16} fill={track.favorite ? 'currentColor' : 'none'} />
              </button>
              <div className="track-card-hover-actions">
                <button
                  type="button"
                  className="track-card-play"
                  onClick={() => void (isCurrent ? togglePlay() : playTrack(track.id, ids))}
                  aria-label={isPlaying ? `${tx('暂停', 'Pause', '一時停止')} ${track.title}` : `${tx('播放', 'Play', '再生')} ${track.title}`}
                >
                  {isPlaying ? <Pause size={20} fill="currentColor" /> : <Play size={20} fill="currentColor" />}
                </button>
                <button
                  type="button"
                  className="track-card-add"
                  onClick={() => openPlaylistPicker({ trackIds: [track.id], label: track.title })}
                  aria-label={`${tx('添加到歌单', 'Add to playlist', 'プレイリストに追加')} ${track.title}`}
                >
                  <ListPlus size={18} />
                </button>
              </div>
            </div>
            <div className="track-card-meta">
              <button type="button" className="track-card-title" onClick={() => void playTrack(track.id, ids)} title={track.title}>
                {track.title}
              </button>
              <button
                type="button"
                className="track-card-artist"
                disabled={track.artists.length === 0}
                onClick={() => { if (track.artists[0]) navigate({ name: 'artist', artist: track.artists[0] }); }}
              >
                {track.artists.join(' / ') || tx('未知歌手', 'Unknown Artist', '不明なアーティスト')}
              </button>
              <p className="track-card-spec">{qualitySummary(track)}</p>
            </div>
          </article>
        );
      })}
      </div>
      {contextMenu && <TrackContextMenu menu={contextMenu} onClose={closeContextMenu} />}
    </div>
  );
}
