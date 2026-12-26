import { memo, useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import {
  ArrowDown,
  ArrowUp,
  Check,
  ChevronRight,
  CircleDot,
  GripVertical,
  Heart,
  Info,
  Layers3,
  ListMusic,
  ListPlus,
  LoaderCircle,
  MicVocal,
  Pause,
  Play,
  Radio,
  Repeat,
  Repeat1,
  Shuffle,
  SkipBack,
  SkipForward,
  Timer,
  Trash2,
  Volume1,
  Volume2,
  VolumeX,
  Waves,
  X,
  Zap,
} from 'lucide-react';
import { useAppStore } from '../store/useAppStore';
import { useSmoothPosition } from '../lib/useSmoothPosition';
import { perfTargetFps } from '../lib/theme';
import { useI18n } from '../lib/i18n';
import type { Track } from '../types';
import {
  CATEGORY_LABEL,
  SUBTYPE_LABEL,
  clamp,
  cx,
  formatQuality,
  formatSampleRate,
  formatTime,
} from '../lib/format';
import { Cover } from './Cover';

function useCurrentTrack(): Track | null {
  return useAppStore((state) => {
    const id = state.player.track_id;
    if (!id) return null;
    return (
      state.tracks.find((track) => track.id === id) ??
      state.favoriteTracks.find((track) => track.id === id) ??
      state.recentTracks.find((track) => track.id === id) ??
      state.albumDetail?.tracks.find((track) => track.id === id) ??
      state.artistDetail?.tracks.find((track) => track.id === id) ??
      state.genreDetail?.tracks.find((track) => track.id === id) ??
      state.folderDetail?.tracks.find((track) => track.id === id) ??
      state.playlistDetail?.tracks.find((track) => track.id === id) ??
      state.searchResults?.tracks.find((track) => track.id === id) ??
      null
    );
  });
}

const DockProgress = memo(function DockProgress({ active }: { active: boolean }) {
  const { tx } = useI18n();
  const trackId = useAppStore((state) => state.player.track_id);
  const positionMs = useAppStore((state) => state.player.position_ms);
  const durationMs = useAppStore((state) => state.player.duration_ms);
  const isPlaying = useAppStore((state) => state.player.status === 'playing');
  const perfMode = useAppStore((state) => state.settings.appearance.performance_mode);
  const customFps = useAppStore((state) => state.settings.appearance.custom_fps);
  const seekMs = useAppStore((state) => state.seekMs);

  const [dragSeekMs, setDragSeekMs] = useState<number | null>(null);
  const dragSeekRef = useRef<number | null>(null);
  const isDraggingRef = useRef(false);
  const disabled = !trackId || durationMs <= 0;
  const duration = Math.max(1, durationMs);
  const smoothPos = useSmoothPosition(
    trackId,
    positionMs,
    durationMs,
    isPlaying,
    active,
    perfTargetFps(perfMode, 'dock', customFps),
  );
  const position = clamp(dragSeekMs ?? smoothPos, 0, duration);
  const seekPercent = durationMs > 0 ? clamp((position / durationMs) * 100, 0, 100) : 0;

  const calcMsFromClientX = (el: HTMLElement, clientX: number): number => {
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0 || durationMs <= 0) return 0;
    const ratio = clamp((clientX - rect.left) / rect.width, 0, 1);
    return Math.round(ratio * durationMs);
  };

  return (
    <div className="dock-seek">
      <span className="dock-time" aria-hidden="true">{formatTime(position)}</span>
      <div
        role="slider"
        tabIndex={disabled ? -1 : 0}
        className={cx('dock-seek-track', disabled && 'is-disabled', dragSeekMs !== null && 'is-dragging')}
        aria-label={tx('播放进度', 'Playback progress', '再生シークバー')}
        aria-valuemin={0}
        aria-valuemax={durationMs > 0 ? durationMs : 0}
        aria-valuenow={Math.round(position)}
        aria-valuetext={`${formatTime(position)} / ${formatTime(durationMs)}`}
        aria-disabled={disabled}
        onPointerDown={(event) => {
          if (disabled || event.button !== 0) return;
          event.preventDefault();
          const el = event.currentTarget;
          el.setPointerCapture?.(event.pointerId);
          const ms = calcMsFromClientX(el, event.clientX);
          isDraggingRef.current = true;
          dragSeekRef.current = ms;
          setDragSeekMs(ms);
        }}
        onPointerMove={(event) => {
          if (!isDraggingRef.current || disabled) return;
          const ms = calcMsFromClientX(event.currentTarget, event.clientX);
          dragSeekRef.current = ms;
          setDragSeekMs(ms);
        }}
        onPointerUp={(event) => {
          if (!isDraggingRef.current) return;
          const el = event.currentTarget;
          if (el.hasPointerCapture?.(event.pointerId)) {
            el.releasePointerCapture(event.pointerId);
          }
          const finalMs = disabled ? null : calcMsFromClientX(el, event.clientX);
          const target = finalMs ?? dragSeekRef.current;
          if (target != null) void seekMs(target);
          isDraggingRef.current = false;
          dragSeekRef.current = null;
          setDragSeekMs(null);
        }}
        onPointerCancel={(event) => {
          const el = event.currentTarget;
          if (el.hasPointerCapture?.(event.pointerId)) {
            el.releasePointerCapture(event.pointerId);
          }
          isDraggingRef.current = false;
          dragSeekRef.current = null;
          setDragSeekMs(null);
        }}
        onKeyDown={(event) => {
          if (disabled) return;
          let next: number | null = null;
          if (event.key === 'ArrowLeft') next = clamp(position - 5000, 0, durationMs);
          else if (event.key === 'ArrowRight') next = clamp(position + 5000, 0, durationMs);
          else if (event.key === 'PageDown') next = clamp(position - 15000, 0, durationMs);
          else if (event.key === 'PageUp') next = clamp(position + 15000, 0, durationMs);
          else if (event.key === 'Home') next = 0;
          else if (event.key === 'End') next = durationMs;
          if (next !== null) {
            event.preventDefault();
            void seekMs(next);
          }
        }}
      >
        <div className="dock-seek-rail">
          <span className="dock-seek-fill" style={{ width: `${seekPercent}%` }} />
          <span className="dock-seek-thumb" style={{ left: `${seekPercent}%` }} />
        </div>
      </div>
      <span className="dock-time" aria-hidden="true">{formatTime(durationMs)}</span>
    </div>
  );
});

export function PlayerDock() {
  const player = useAppStore((state) => state.player);
  const queue = useAppStore((state) => state.queue);
  const playerSources = useAppStore((state) => state.playerSources);
  const lyricsWindow = useAppStore((state) => state.lyricsWindow);
  const immersiveOpen = useAppStore((state) => state.immersiveOpen);
  const { t, tx } = useI18n();
  const runtime = useAppStore((state) => state.runtime);
  const togglePlay = useAppStore((state) => state.togglePlay);
  const nextTrack = useAppStore((state) => state.nextTrack);
  const previousTrack = useAppStore((state) => state.previousTrack);
  const setVolume = useAppStore((state) => state.setVolume);
  const toggleMuted = useAppStore((state) => state.toggleMuted);
  const toggleShuffle = useAppStore((state) => state.toggleShuffle);
  const cycleRepeat = useAppStore((state) => state.cycleRepeat);
  const toggleFavorite = useAppStore((state) => state.toggleFavorite);
  const setImmersive = useAppStore((state) => state.setImmersive);
  const updateLyricsWindow = useAppStore((state) => state.updateLyricsWindow);
  const pushToast = useAppStore((state) => state.pushToast);
  const refreshPlayerSources = useAppStore((state) => state.refreshPlayerSources);
  const switchSource = useAppStore((state) => state.switchSource);
  const refreshChain = useAppStore((state) => state.refreshChain);
  const refreshQueue = useAppStore((state) => state.refreshQueue);
  const queueJump = useAppStore((state) => state.queueJump);
  const queueRemove = useAppStore((state) => state.queueRemove);
  const queueMove = useAppStore((state) => state.queueMove);
  const queueClear = useAppStore((state) => state.queueClear);
  const createPlaylist = useAppStore((state) => state.createPlaylist);
  const addTracksToPlaylist = useAppStore((state) => state.addTracksToPlaylist);
  const openTrackInfo = useAppStore((state) => state.openTrackInfo);
  const sleepTimerMode = useAppStore((state) => state.sleepTimerMode);
  const sleepTimerRemainingSec = useAppStore((state) => state.sleepTimerRemainingSec);
  const setSleepTimerMinutes = useAppStore((state) => state.setSleepTimerMinutes);
  const setSleepTimerTrackEnd = useAppStore((state) => state.setSleepTimerTrackEnd);
  const cancelSleepTimer = useAppStore((state) => state.cancelSleepTimer);
  const navigate = useAppStore((state) => state.navigate);
  const dockRef = useRef<HTMLElement>(null);
  const [sourceOpen, setSourceOpen] = useState(false);
  const [chainOpen, setChainOpen] = useState(false);
  const [sleepOpen, setSleepOpen] = useState(false);
  const [customSleepMin, setCustomSleepMin] = useState('25');
  const [queueOpen, setQueueOpen] = useState(false);
  const [savingQueuePl, setSavingQueuePl] = useState(false);
  const [queuePlName, setQueuePlName] = useState('');
  const [queuePlBusy, setQueuePlBusy] = useState(false);
  const [rememberSource, setRememberSource] = useState(true);
  const [dragFromIndex, setDragFromIndex] = useState<number | null>(null);
  const [dragOverIndex, setDragOverIndex] = useState<number | null>(null);
  const queueListRef = useRef<HTMLDivElement>(null);
  const currentTrack = useCurrentTrack();

  const trackLookup = useMemo(() => {
    if (!queueOpen) return new Map<string, Track>();
    const st = useAppStore.getState();
    const map = new Map<string, Track>();
    for (const list of [
      st.tracks,
      st.favoriteTracks,
      st.recentTracks,
      st.albumDetail?.tracks ?? [],
      st.artistDetail?.tracks ?? [],
      st.genreDetail?.tracks ?? [],
      st.folderDetail?.tracks ?? [],
      st.playlistDetail?.tracks ?? [],
      st.searchResults?.tracks ?? [],
    ]) {
      for (const t of list) {
        if (!map.has(t.id)) map.set(t.id, t);
      }
    }
    return map;
  }, [queueOpen, queue]);

  const chain = player.chain;
  const isPlaying = player.status === 'playing';
  const volumePercent = clamp(player.volume, 0, 1) * 100;
  const isLoading = player.status === 'loading' || player.buffering;
  const coverSeed = currentTrack?.cover_key ?? (currentTrack?.album ? `album:${currentTrack.album}` : 'sonora');
  const multiCount = currentTrack?.source_count ?? (playerSources.length > 1 ? playerSources.length : 0);
  const repeatActive = player.repeat !== 'off';
  const VolumeIcon = player.muted || player.volume <= 0.001 ? VolumeX : player.volume < 0.45 ? Volume1 : Volume2;

  const chainNodes = useMemo(
    () => [
      {
        key: 'source',
        eyebrow: 'SOURCE',
        title: chain.source_kind === 'cloud' ? tx('云端音源', 'Cloud Source', 'クラウド音源') : chain.source_kind === 'nas' ? tx('NAS 音源', 'NAS Source', 'NAS 音源') : chain.source_kind === 'local' ? tx('本地音源', 'Local Source', 'ローカル音源') : tx('音源', 'Source', '音源'),
        primary: chain.source_label || '—',
        secondary: chain.source_spec || '—',
        icon: <Radio size={16} />,
      },
      {
        key: 'decoder',
        eyebrow: 'DECODER',
        title: tx('Rust 原生内核', 'Rust Native Core', 'Rust ネイティブコア'),
        primary: chain.decoder || 'Rust Native (Symphonia + cpal)',
        secondary: chain.active_codec
          ? `${chain.active_codec.toUpperCase()} · ${chain.active_bit_depth ?? '—'}bit / ${formatSampleRate(chain.active_sample_rate)}`
          : tx('Symphonia 解码 · cpal 输出', 'Symphonia Decode · cpal Output', 'Symphonia デコード · cpal 出力'),
        icon: <Zap size={16} />,
      },
      {
        key: 'gain',
        eyebrow: 'REPLAYGAIN',
        title: chain.replay_gain_enabled ? tx('响度归一化已启用', 'ReplayGain Enabled', 'ReplayGain 有効') : tx('ReplayGain 直通', 'ReplayGain Bypass', 'ReplayGain バイパス'),
        primary:
          chain.replay_gain_enabled && chain.replay_gain_applied_db != null
            ? `${chain.replay_gain_applied_db >= 0 ? '+' : ''}${chain.replay_gain_applied_db.toFixed(1)} dB · ${chain.replay_gain_mode === 'album' ? tx('专辑增益', 'Album Gain', 'アルバムゲイン') : tx('曲目增益', 'Track Gain', 'トラックゲイン')}`
            : chain.replay_gain_enabled
              ? tx('未写入增益标签，按 0 dB 直通', 'No gain tag; 0 dB passthrough', 'タグなし（0 dB スルー）')
              : tx('未调整输出电平', 'Gain adjustment off', 'ゲイン調整オフ'),
        secondary:
          chain.replay_gain_peak != null ? tx(`峰值 ${chain.replay_gain_peak.toFixed(2)} · 防削波保护`, `Peak ${chain.replay_gain_peak.toFixed(2)} · Clip guard`, `ピーク ${chain.replay_gain_peak.toFixed(2)} · クリップ防止`) : tx('ReplayGain 元数据', 'ReplayGain metadata', 'ReplayGain メタデータ'),
        icon: <Waves size={16} />,
      },
      {
        key: 'output',
        eyebrow: 'OUTPUT',
        title: tx('本地输出', 'Local Output', 'ローカル出力'),
        primary: chain.output_device || tx('未打开', 'Not opened', '未接続'),
        secondary: `${chain.output_format || '—'}${chain.estimated_latency_ms != null ? ` · ~${chain.estimated_latency_ms.toFixed(1)} ms` : ''}`,
        icon: <CircleDot size={16} />,
      },
    ],
    [chain, tx],
  );

  useEffect(() => {
    if (!sourceOpen && !chainOpen && !sleepOpen) return undefined;
    const onPointerDown = (event: PointerEvent) => {
      const node = event.target as Element | null;
      if (!node?.closest?.('[data-dock-pop-anchor]')) {
        setSourceOpen(false);
        setChainOpen(false);
        setSleepOpen(false);
      }
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setSourceOpen(false);
        setChainOpen(false);
        setSleepOpen(false);
      }
    };
    document.addEventListener('pointerdown', onPointerDown);
    document.addEventListener('keydown', onKeyDown);
    return () => {
      document.removeEventListener('pointerdown', onPointerDown);
      document.removeEventListener('keydown', onKeyDown);
    };
  }, [sourceOpen, chainOpen, sleepOpen]);

  useEffect(() => {
    if (!queueOpen) {
      setDragFromIndex(null);
      setDragOverIndex(null);
      return undefined;
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') setQueueOpen(false);
    };
    document.addEventListener('keydown', onKeyDown);
    return () => document.removeEventListener('keydown', onKeyDown);
  }, [queueOpen]);

  // Auto-scroll to currently playing item when the queue drawer opens.
  useEffect(() => {
    if (!queueOpen || queue.length === 0) return undefined;
    const raf = window.requestAnimationFrame(() => {
      const currentEl = queueListRef.current?.querySelector<HTMLElement>('.queue-item.is-current');
      currentEl?.scrollIntoView({ block: 'center', behavior: 'smooth' });
    });
    return () => window.cancelAnimationFrame(raf);
  }, [queueOpen, queue.length]);

  const openSourcePopover = () => {
    const next = !sourceOpen;
    setChainOpen(false);
    setSleepOpen(false);
    setSourceOpen(next);
    if (next) void refreshPlayerSources(player.track_id ?? undefined);
  };

  const openChainPopover = () => {
    const next = !chainOpen;
    setSourceOpen(false);
    setSleepOpen(false);
    setChainOpen(next);
    if (next) void refreshChain(player.track_id);
  };

  const openSleepPopover = () => {
    const next = !sleepOpen;
    setSourceOpen(false);
    setChainOpen(false);
    setSleepOpen(next);
  };

  const formatCountdown = (sec: number) => {
    const m = Math.floor(sec / 60);
    const s = sec % 60;
    return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
  };

  const openQueueDrawer = () => {
    setSourceOpen(false);
    setChainOpen(false);
    setSleepOpen(false);
    setQueueOpen(true);
    void refreshQueue();
  };

  const toggleLyricsWindow = () => {
    const next = !lyricsWindow.enabled;
    void updateLyricsWindow({ enabled: next });
    if (runtime === 'demo' && next) {
      pushToast('info', '桌面歌词已开启', '浏览器演示可在 设置 → 桌面歌词 中预览 7 种样式');
    }
  };

  return (
    <>
      <footer className={cx('player-dock', immersiveOpen && 'is-concealed')} ref={dockRef} aria-label={tx('播放控制', 'Playback controls', '再生コントロール')}>
        <div className="player-dock-glow" aria-hidden="true" />
        <div className="player-dock-inner">
          <div className="dock-left">
            <button
              type="button"
              className="dock-cover-btn"
              onClick={() => void setImmersive(true)}
              aria-label={tx('打开沉浸歌词', 'Open immersive lyrics', '没入歌詞を開く')}
              title={tx('打开沉浸歌词', 'Open immersive lyrics', '没入歌詞を開く')}
            >
              <Cover seed={coverSeed} trackId={player.track_id} title={currentTrack?.album ?? '当前曲目'} className="dock-cover" />
              <span className="dock-cover-expand"><MicVocal size={16} /></span>
            </button>
            <div className="dock-meta">
              <button
                type="button"
                className="dock-title"
                onClick={() => void setImmersive(true)}
                title={player.title ?? tx('暂无播放', 'Nothing playing', '再生なし')}
              >
                {player.title ?? tx('选择一首歌开始播放', 'Select a track to play', '曲を選んで再生')}
              </button>
              <p className="dock-artists" title={(player.artists.length ? player.artists : currentTrack?.artists ?? []).join(' / ')}>
                {player.artists.length > 0 ? player.artists.join(' / ') : currentTrack?.artists.join(' / ') || tx('把喜欢的音乐放进队列', 'Add favorites to queue', 'お気に入りの曲をキューへ')}
              </p>
            </div>
            <button
              type="button"
              className={cx('dock-fav-btn', currentTrack?.favorite && 'is-favorite')}
              onClick={() => currentTrack && void toggleFavorite(currentTrack.id)}
              disabled={!currentTrack}
              aria-label={currentTrack?.favorite ? tx('取消收藏', 'Unfavorite', 'お気に入り解除') : tx('收藏当前曲目', 'Favorite track', 'お気に入りに追加')}
              aria-pressed={Boolean(currentTrack?.favorite)}
              title={currentTrack?.favorite ? tx('取消收藏', 'Unfavorite', 'お気に入り解除') : tx('收藏', 'Favorite', 'お気に入り')}
            >
              <Heart size={17} fill={currentTrack?.favorite ? 'currentColor' : 'none'} />
            </button>
          </div>

          <div className="dock-center">
            <div className="dock-controls">
              <button
                type="button"
                className={cx('dock-ctrl-btn', player.shuffle && 'is-active')}
                onClick={() => void toggleShuffle()}
                aria-label={player.shuffle ? tx('关闭随机播放', 'Disable shuffle', 'シャッフルオフ') : tx('开启随机播放', 'Enable shuffle', 'シャッフルオン')}
                aria-pressed={player.shuffle}
                title={player.shuffle ? tx('随机播放：开', 'Shuffle: On', 'シャッフル：オン') : tx('随机播放：关', 'Shuffle: Off', 'シャッフル：オフ')}
              >
                <Shuffle size={17} />
              </button>
              <button type="button" className="dock-ctrl-btn" onClick={() => void previousTrack()} aria-label={tx('上一首', 'Previous', '前の曲')} title={tx('上一首 (Shift+←)', 'Previous (Shift+←)', '前の曲 (Shift+←)')}>
                <SkipBack size={21} fill="currentColor" />
              </button>
              <button
                type="button"
                className={cx('dock-play-btn', isPlaying && 'is-playing')}
                onClick={() => void togglePlay()}
                aria-label={isPlaying ? tx('暂停', 'Pause', '一時停止') : tx('播放', 'Play', '再生')}
                title={isPlaying ? tx('暂停 (Space)', 'Pause (Space)', '一時停止 (Space)') : tx('播放 (Space)', 'Play (Space)', '再生 (Space)')}
              >
                {isLoading ? <LoaderCircle size={22} className="animate-spin" /> : isPlaying ? <Pause size={23} fill="currentColor" /> : <Play size={23} fill="currentColor" className="dock-play-glyph" />}
              </button>
              <button type="button" className="dock-ctrl-btn" onClick={() => void nextTrack()} aria-label={tx('下一首', 'Next', '次の曲')} title={tx('下一首 (Shift+→)', 'Next (Shift+→)', '次の曲 (Shift+→)')}>
                <SkipForward size={21} fill="currentColor" />
              </button>
              <button
                type="button"
                className={cx('dock-ctrl-btn', repeatActive && 'is-active')}
                onClick={() => void cycleRepeat()}
                aria-label={player.repeat === 'one' ? tx('单曲循环', 'Repeat one', '1曲リピート') : player.repeat === 'all' ? tx('列表循环', 'Repeat all', '全曲リピート') : tx('循环关闭', 'Repeat off', 'リピートオフ')}
                aria-pressed={repeatActive}
                title={player.repeat === 'one' ? tx('单曲循环', 'Repeat one', '1曲リピート') : player.repeat === 'all' ? tx('列表循环', 'Repeat all', '全曲リピート') : tx('循环：关', 'Repeat: Off', 'リピート：オフ')}
              >
                {player.repeat === 'one' ? <Repeat1 size={18} /> : <Repeat size={18} />}
              </button>
            </div>
            <DockProgress active={!immersiveOpen} />
          </div>

          <div className="dock-right">
            <button
              type="button"
              className={cx('dock-chip dock-lyrics-toggle', lyricsWindow.enabled && 'is-active')}
              onClick={toggleLyricsWindow}
              aria-pressed={lyricsWindow.enabled}
              aria-label={lyricsWindow.enabled ? tx('关闭桌面歌词', 'Hide desktop lyrics', 'デスクトップ歌詞を隠す') : tx('开启桌面歌词', 'Show desktop lyrics', 'デスクトップ歌詞を表示')}
              title={lyricsWindow.enabled ? tx('桌面歌词已开启 · 点击关闭', 'Desktop lyrics ON · Click to hide', 'デスクトップ歌詞オン') : tx('开启桌面歌词（L）', 'Show desktop lyrics (L)', 'デスクトップ歌詞を表示 (L)')}
            >
              <span className="dock-chip-glyph">词</span>
              <span className="dock-chip-label">{t.desktopLyrics}</span>
              <span className={cx('dock-chip-led', lyricsWindow.enabled && 'is-on')} />
            </button>

            <div className="dock-pop-wrap" data-dock-pop-anchor>
              <button
                type="button"
                className={cx('dock-icon-btn dock-sleep-btn', sleepOpen && 'is-open', sleepTimerMode !== 'off' && 'is-active')}
                onClick={openSleepPopover}
                aria-label={tx('睡眠定时', 'Sleep Timer', 'スリープタイマー')}
                aria-haspopup="dialog"
                aria-expanded={sleepOpen}
                title={tx('睡眠定时（柔和淡出暂停）', 'Sleep Timer (10s gentle fade-out)', 'スリープタイマー')}
                data-dock-pop-anchor
              >
                <Timer size={18} />
                {sleepTimerMode !== 'off' && (
                  <span className="dock-sleep-badge">
                    {sleepTimerMode === 'track_end' ? tx('1曲', '1T', '1曲') : formatCountdown(sleepTimerRemainingSec)}
                  </span>
                )}
              </button>
              {sleepOpen && (
                <div className="dock-popover sleep-popover" role="dialog" aria-label={tx('睡眠定时', 'Sleep Timer', 'スリープタイマー')} data-dock-pop-anchor>
                  <div className="dock-popover-head">
                    <div>
                      <p className="sonora-eyebrow">SLEEP TIMER</p>
                      <h2>{tx('睡眠定时', 'Sleep Timer', 'スリープタイマー')}</h2>
                    </div>
                    <span className="dock-popover-badge">
                      {sleepTimerMode === 'off'
                        ? tx('未开启', 'Off', 'オフ')
                        : sleepTimerMode === 'track_end'
                          ? tx('播完本曲', 'After track', '曲終了後')
                          : formatCountdown(sleepTimerRemainingSec)}
                    </span>
                  </div>
                  <div className="sleep-presets">
                    {[15, 30, 45, 60].map((min) => (
                      <button
                        key={min}
                        type="button"
                        className="sleep-preset-btn"
                        onClick={() => {
                          setSleepTimerMinutes(min);
                          setSleepOpen(false);
                        }}
                      >
                        {min} {tx('分钟', 'min', '分')}
                      </button>
                    ))}
                    <button
                      type="button"
                      className={cx('sleep-preset-btn is-wide', sleepTimerMode === 'track_end' && 'is-active')}
                      onClick={() => {
                        setSleepTimerTrackEnd();
                        setSleepOpen(false);
                      }}
                    >
                      {tx('播完当前曲目后暂停', 'Stop after current track', '現在の曲が終わったら停止')}
                    </button>
                  </div>
                  <form
                    className="sleep-custom-row"
                    onSubmit={(event) => {
                      event.preventDefault();
                      const val = Number(customSleepMin);
                      if (Number.isFinite(val) && val >= 1) {
                        setSleepTimerMinutes(val);
                        setSleepOpen(false);
                      }
                    }}
                  >
                    <input
                      type="number"
                      min={1}
                      max={240}
                      value={customSleepMin}
                      onChange={(e) => setCustomSleepMin(e.target.value)}
                      aria-label={tx('自定义分钟数', 'Custom minutes', 'カスタム分')}
                    />
                    <span>{tx('分钟后', 'min', '分後')}</span>
                    <button type="submit" className="sonora-btn is-primary is-xs">{tx('开始', 'Start', '開始')}</button>
                  </form>
                  <p className="sleep-hint">{tx('倒计时最后 10 秒自动柔和淡出音量并恢复原音量。', 'Fades out smoothly over the final 10 seconds, then restores volume.', '最後の10秒で音量をフェードアウトし、元の音量に戻します。')}</p>
                  {sleepTimerMode !== 'off' && (
                    <button
                      type="button"
                      className="sonora-btn is-soft is-xs w-full"
                      onClick={() => {
                        cancelSleepTimer();
                        setSleepOpen(false);
                      }}
                    >
                      {tx('取消定时', 'Cancel Timer', 'タイマー解除')}
                    </button>
                  )}
                </div>
              )}
            </div>

            <div className="dock-pop-wrap" data-dock-pop-anchor>
              <button
                type="button"
                className={cx('dock-icon-btn dock-chain-btn', chainOpen && 'is-open')}
                onClick={openChainPopover}
                aria-label={tx('查看信号链路', 'View signal chain', '信号チェーンを表示')}
                aria-haspopup="dialog"
                aria-expanded={chainOpen}
                title={tx('信号链路', 'Signal Chain', '信号チェーン')}
                data-dock-pop-anchor
              >
                <span className={cx('chain-wave-icon', isPlaying && 'is-playing')} aria-hidden="true">
                  <i />
                  <i />
                  <i />
                  <i />
                  <i />
                </span>
              </button>
              {chainOpen && (
                <div className="dock-popover chain-popover" role="dialog" aria-label={tx('信号链路', 'Signal Chain', '信号チェーン')} data-dock-pop-anchor>
                  <div className="dock-popover-head">
                    <div>
                      <p className="sonora-eyebrow">SIGNAL CHAIN</p>
                      <h2>{tx('此刻的声音链路', 'Live Signal Chain', '信号チェーン')}</h2>
                    </div>
                    <div className="flex items-center gap-2">
                      {player.track_id && (
                        <button
                          type="button"
                          className="sonora-btn is-ghost is-xs"
                          onClick={() => {
                            setChainOpen(false);
                            if (player.track_id) openTrackInfo(player.track_id);
                          }}
                        >
                          <Info size={13} /> {tx('详情', 'Info', '詳細')}
                        </button>
                      )}
                      <span className="dock-popover-badge"><span className="status-dot is-green" /> {player.track_id ? tx('实时', 'Live', '稼働中') : tx('待机', 'Idle', '待機中')}</span>
                    </div>
                  </div>
                  <div className="chain-flow">
                    {chainNodes.map((node, index) => (
                      <div key={node.key} className="chain-step">
                        <div className="chain-node">
                          <div className="chain-node-top">
                            <span className="chain-node-icon">{node.icon}</span>
                            <span className="chain-node-eyebrow">{node.eyebrow}</span>
                          </div>
                          <p className="chain-node-title">{node.title}</p>
                          <p className="chain-node-primary">{node.primary}</p>
                          <p className="chain-node-secondary" title={node.secondary}>{node.secondary}</p>
                        </div>
                        {index < chainNodes.length - 1 && (
                          <span className="chain-arrow" aria-hidden="true"><ChevronRight size={15} /></span>
                        )}
                      </div>
                    ))}
                  </div>
                  <div className="chain-eq">
                    <span>{tx('源', 'Source', '音源')}</span>
                    <span className="chain-eq-arrow">→</span>
                    <span>{tx('Rust 原生内核 (Symphonia + cpal)', 'Rust Native Core (Symphonia + cpal)', 'Rust ネイティブコア (Symphonia + cpal)')}</span>
                    <span className="chain-eq-arrow">→</span>
                    <span>ReplayGain</span>
                    <span className="chain-eq-arrow">→</span>
                    <span>{tx('本地输出', 'Local Output', 'ローカル出力')}</span>
                  </div>
                  <div className="chain-footnote">
                    <span><strong>{tx('解码', 'Decoder', 'デコーダ')}</strong>{chain.decoder || 'Rust Native (Symphonia + cpal)'}</span>
                    <span><strong>{tx('输出', 'Output', '出力')}</strong>{chain.output_device || tx('未打开', 'Not opened', '未接続')}</span>
                  </div>
                </div>
              )}
            </div>

            <div className="dock-pop-wrap" data-dock-pop-anchor>
              <button
                type="button"
                className={cx('dock-chip dock-source-btn', sourceOpen && 'is-open', multiCount > 1 && 'is-multi')}
                onClick={openSourcePopover}
                aria-label={tx('切换当前曲目的音源', 'Switch source for current track', '音源を切替')}
                aria-haspopup="dialog"
                aria-expanded={sourceOpen}
                title={tx('多源切换', 'Multi-Source Switch', 'マルチソース切替')}
                data-dock-pop-anchor
              >
                <Layers3 size={15} />
                <span className="dock-chip-label">{multiCount > 1 ? `${t.multiSource} · ${multiCount}` : t.singleSource}</span>
              </button>
              {sourceOpen && (
                <div className="dock-popover source-popover" role="dialog" aria-label={tx('音源选择', 'Source Selection', '音源選択')} data-dock-pop-anchor>
                  <div className="dock-popover-head">
                    <div className="min-w-0">
                      <p className="sonora-eyebrow">SOURCES</p>
                      <h2 className="truncate">{tx('选择音源', 'Select Source', '音源を選択')} · {player.title ?? tx('未播放', 'Idle', '停止中')}</h2>
                    </div>
                    <span className="dock-popover-badge">{playerSources.length || multiCount || 0} {tx('个可用', 'avail.', '件')}</span>
                  </div>
                  <div className="source-list">
                    {playerSources.length === 0 && (
                      <p className="source-empty">{tx('当前曲目暂无更多音源信息。', 'No additional sources for this track.', '他の音源はありません。')}</p>
                    )}
                    {playerSources.map((source) => {
                      const active = player.source_id === source.source_id;
                      return (
                        <button
                          key={source.source_id}
                          type="button"
                          className={cx('source-row', active && 'is-active')}
                          disabled={!source.online || active}
                          onClick={() => {
                            if (player.track_id) {
                              void switchSource(player.track_id, source.source_id, rememberSource);
                              setSourceOpen(false);
                            }
                          }}
                        >
                          <span className={cx('source-radio', active && 'is-active')}>
                            {active && <Check size={12} />}
                          </span>
                          <span className="source-row-main">
                            <span className="source-row-title">
                              {source.provider_name}
                              <span className="source-kind-tag">{CATEGORY_LABEL[source.category] ?? source.category}</span>
                              <span className="source-subtype-tag">{SUBTYPE_LABEL[source.subtype] ?? source.subtype}</span>
                            </span>
                            <span className="source-row-sub">
                              {source.online ? source.reason || tx('在线可用', 'Online', 'オンライン') : tx('当前离线', 'Offline', 'オフライン')}
                              {active ? tx(' · 正在播放', ' · Playing', ' · 再生中') : ''}
                            </span>
                          </span>
                          <span className={cx('source-online-dot', source.online ? 'is-online' : 'is-offline')} />
                        </button>
                      );
                    })}
                  </div>
                  <label className="source-remember">
                    <input
                      type="checkbox"
                      checked={rememberSource}
                      onChange={(event) => setRememberSource(event.target.checked)}
                    />
                    <span className="source-checkbox-box"><Check size={12} /></span>
                    <span>
                      {tx('记住为默认音源', 'Remember as default', 'デフォルト音源にする')}
                      <small>{tx('下次播放这首歌时优先使用所选音源', 'Prefer this source next time', '次回再生時にこの音源を優先')}</small>
                    </span>
                  </label>
                </div>
              )}
            </div>

            <button
              type="button"
              className={cx('dock-icon-btn dock-queue-btn', queueOpen && 'is-open')}
              onClick={openQueueDrawer}
              aria-label={tx('打开播放队列', 'Open play queue', '再生キューを開く')}
              aria-haspopup="dialog"
              aria-expanded={queueOpen}
              title={tx('播放队列', 'Play Queue', '再生キュー')}
            >
              <ListMusic size={19} />
              {queue.length > 0 && <span className="dock-queue-count">{queue.length > 99 ? '99+' : queue.length}</span>}
            </button>

            <div
              className="dock-volume"
              onWheel={(event) => {
                event.preventDefault();
                const delta = event.deltaY < 0 ? 0.04 : -0.04;
                if (delta > 0 && player.muted) void toggleMuted();
                void setVolume(clamp(player.volume + delta, 0, 1));
              }}
              title={tx('滚轮调节音量 (↑/↓ · M 静音)', 'Scroll to adjust volume (↑/↓ · M Mute)', 'ホイールで音量調整 (↑/↓ · M ミュート)')}
            >
              <button
                type="button"
                className="dock-icon-btn dock-mute-btn"
                onClick={() => void toggleMuted()}
                aria-label={player.muted ? tx('取消静音', 'Unmute', 'ミュート解除') : tx('静音', 'Mute', 'ミュート')}
                title={player.muted ? tx('取消静音 (M)', 'Unmute (M)', 'ミュート解除 (M)') : tx('静音 (M)', 'Mute (M)', 'ミュート (M)')}
              >
                <VolumeIcon size={19} />
              </button>
              <input
                type="range"
                className="dock-range dock-volume-range"
                min={0}
                max={1}
                step={0.01}
                value={clamp(player.volume, 0, 1)}
                onChange={(event) => void setVolume(Number(event.target.value))}
                style={{ '--range-progress': `${volumePercent}%` } as React.CSSProperties}
                aria-label={tx('音量', 'Volume', '音量')}
                aria-valuetext={`${Math.round(player.volume * 100)}%`}
              />
            </div>
          </div>
        </div>
      </footer>

      {queueOpen && createPortal(
        <div className="queue-layer">
          <button type="button" className="queue-scrim" onClick={() => setQueueOpen(false)} aria-label="关闭播放队列" />
          <aside className="queue-drawer" role="dialog" aria-modal="false" aria-label="播放队列">
            <header className="queue-header">
              <div>
                <p className="sonora-eyebrow">UP NEXT</p>
                <h2>{tx('播放队列', 'Play Queue', '再生キュー')} <span>{queue.length}</span></h2>
              </div>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  className="sonora-btn is-soft is-xs"
                  onClick={() => setSavingQueuePl((v) => !v)}
                  disabled={queue.length === 0}
                  title={tx('将当前队列保存为新歌单', 'Save queue as playlist', 'キューをプレイリストとして保存')}
                >
                  <ListPlus size={14} /> {tx('存为歌单', 'Save', '保存')}
                </button>
                <button
                  type="button"
                  className="sonora-btn is-soft is-xs"
                  onClick={() => void queueClear()}
                  disabled={queue.length === 0}
                >
                  <Trash2 size={14} /> {tx('清空', 'Clear', 'クリア')}
                </button>
                <button type="button" className="sonora-icon-btn is-soft" onClick={() => setQueueOpen(false)} aria-label={tx('关闭队列', 'Close queue', 'キューを閉じる')}>
                  <X size={18} />
                </button>
              </div>
            </header>
            {savingQueuePl && queue.length > 0 && (
              <form
                className="queue-save-bar"
                onSubmit={async (event) => {
                  event.preventDefault();
                  const name = queuePlName.trim();
                  if (!name || queuePlBusy) return;
                  setQueuePlBusy(true);
                  try {
                    const pl = await createPlaylist(name, null, false);
                    await addTracksToPlaylist(pl.id, queue.map((item) => item.track_id));
                    setQueuePlName('');
                    setSavingQueuePl(false);
                  } catch {
                    // Store emits descriptive error toast.
                  } finally {
                    setQueuePlBusy(false);
                  }
                }}
              >
                <input
                  autoFocus
                  type="text"
                  maxLength={48}
                  value={queuePlName}
                  onChange={(e) => setQueuePlName(e.target.value)}
                  placeholder={tx('输入新歌单名称…', 'New playlist name…', '新しいリスト名…')}
                  aria-label={tx('新歌单名称', 'Playlist name', '新しいリスト名')}
                  onKeyDown={(e) => {
                    if (e.key === 'Escape') {
                      e.stopPropagation();
                      setSavingQueuePl(false);
                    }
                  }}
                />
                <button type="submit" className="sonora-btn is-primary is-xs" disabled={!queuePlName.trim() || queuePlBusy}>
                  {queuePlBusy ? '…' : tx('保存', 'Save', '保存')}
                </button>
                <button type="button" className="sonora-btn is-ghost is-xs" onClick={() => setSavingQueuePl(false)}>
                  {tx('取消', 'Cancel', '取消')}
                </button>
              </form>
            )}
            <div className="queue-current-strip">
              <span className="status-dot is-green" />
              <span className="truncate">{player.title ? `${tx('正在播放', 'Now Playing', '再生中')} · ${player.title}` : tx('当前没有播放中的曲目', 'Nothing playing', '再生中の曲はありません')}</span>
              <span className="ml-auto shrink-0">{player.queue_index != null && queue.length > 0 ? `${player.queue_index + 1} / ${queue.length}` : ''}</span>
            </div>
            <div className="queue-list" ref={queueListRef}>
              {queue.length === 0 ? (
                <div className="queue-empty">
                  <div className="queue-empty-icon"><ListMusic size={28} /></div>
                  <h3>{tx('播放队列是空的', 'Queue is empty', 'キューは空です')}</h3>
                  <p>{tx('去音乐库挑一首喜欢的歌，或者把整张专辑加入队列。', 'Pick a track or add an album from your library.', 'ライブラリから曲やアルバムを追加してください。')}</p>
                  <button
                    type="button"
                    className="sonora-btn is-primary is-sm"
                    onClick={() => {
                      setQueueOpen(false);
                      navigate({ name: 'library' });
                    }}
                  >
                    {tx('去音乐库看看', 'Browse Library', 'ライブラリを見る')}
                  </button>
                </div>
              ) : (
                queue.map((item, index) => {
                  const active = player.track_id === item.track_id && (player.queue_index == null || player.queue_index === index);
                  const track = trackLookup.get(item.track_id) ?? ({ id: item.track_id, title: item.title, artists: item.artists, album: null } as unknown as Track);
                  const isDragging = dragFromIndex === index;
                  const isDragOver = dragOverIndex === index && dragFromIndex !== null && dragFromIndex !== index;
                  return (
                    <div
                      key={`${item.track_id}-${index}`}
                      className={cx('queue-item', active && 'is-current', isDragging && 'is-dragging', isDragOver && 'is-drag-over')}
                      draggable
                      onDragStart={(event) => {
                        setDragFromIndex(index);
                        event.dataTransfer.effectAllowed = 'move';
                        event.dataTransfer.setData('text/plain', String(index));
                      }}
                      onDragOver={(event) => {
                        if (dragFromIndex === null) return;
                        event.preventDefault();
                        event.dataTransfer.dropEffect = 'move';
                        if (dragOverIndex !== index) setDragOverIndex(index);
                      }}
                      onDrop={(event) => {
                        event.preventDefault();
                        const from = dragFromIndex ?? Number(event.dataTransfer.getData('text/plain'));
                        setDragFromIndex(null);
                        setDragOverIndex(null);
                        if (Number.isInteger(from) && from >= 0 && from !== index) {
                          void queueMove(from, index);
                        }
                      }}
                      onDragEnd={() => {
                        setDragFromIndex(null);
                        setDragOverIndex(null);
                      }}
                    >
                      <span className="queue-drag-handle" aria-hidden="true" title={tx('拖拽调整顺序', 'Drag to reorder', 'ドラッグで並べ替え')}>
                        <GripVertical size={13} />
                      </span>
                      <button type="button" className="queue-item-main" onClick={() => void queueJump(index)} title={tx('播放这首', 'Play this track', 'この曲を再生')}>
                        <span className="queue-item-index">
                          {active ? <span className={cx('queue-eq', isPlaying && 'is-playing')}><i /><i /><i /></span> : String(index + 1).padStart(2, '0')}
                        </span>
                        <Cover seed={track.cover_key ?? `album:${track.album ?? item.title}`} trackId={item.track_id} className="queue-item-cover" flat />
                        <span className="queue-item-text">
                          <span className="queue-item-title">{item.title}</span>
                          <span className="queue-item-sub">{item.artists.join(' / ')}{item.source_label ? ` · ${item.source_label}` : ''}</span>
                        </span>
                        <span className="queue-item-duration">{formatTime(item.duration_ms)}</span>
                      </button>
                      <div className="queue-item-actions">
                        <button type="button" className="queue-mini-btn" disabled={index === 0} onClick={() => void queueMove(index, index - 1)} aria-label={tx('上移', 'Move up', '上へ')} title={tx('上移', 'Move up', '上へ')}>
                          <ArrowUp size={14} />
                        </button>
                        <button type="button" className="queue-mini-btn" disabled={index === queue.length - 1} onClick={() => void queueMove(index, index + 1)} aria-label={tx('下移', 'Move down', '下へ')} title={tx('下移', 'Move down', '下へ')}>
                          <ArrowDown size={14} />
                        </button>
                        <button type="button" className="queue-mini-btn is-danger" onClick={() => void queueRemove(index)} aria-label={tx('从队列移除', 'Remove from queue', 'キューから削除')} title={tx('移除', 'Remove', '削除')}>
                          <X size={14} />
                        </button>
                      </div>
                    </div>
                  );
                })
              )}
            </div>
            <footer className="queue-footer">
              <span>{tx('来源质量', 'Source Quality', 'ソース品質')}</span>
              <span className="truncate">{currentTrack ? formatQuality(currentTrack.best_codec, currentTrack.best_sample_rate, currentTrack.best_bit_depth) : tx('等待选择曲目', 'Waiting for track', '曲を選択してください')}</span>
            </footer>
          </aside>
        </div>,
        document.body,
      )}
    </>
  );
}
