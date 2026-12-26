import { memo, useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from 'react';
import {
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  LoaderCircle,
  MicVocal,
  Minus,
  Palette,
  Pause,
  Play,
  Radio,
  SkipBack,
  SkipForward,
  Sparkles,
  Square,
  X,
} from 'lucide-react';
import { useAppStore } from '../store/useAppStore';
import { api } from '../lib/api';
import { useSmoothPosition } from '../lib/useSmoothPosition';
import { useI18n } from '../lib/i18n';
import { extractCoverPalette } from '../lib/coverColor';
import {
  LYRIC_OFFSET_STEP_MS,
  formatLyricOffset,
  getLyricOffset,
  setLyricOffset,
  subscribeLyricOffset,
} from '../lib/lyricOffset';
import type { ImmersiveStyle, LyricsLine, Track } from '../types';
import { paletteFor } from '../lib/covers';
import { mixHex, perfTargetFps } from '../lib/theme';
import { CATEGORY_LABEL, SUBTYPE_LABEL, clamp, cx, formatQuality, formatSampleRate, formatTime } from '../lib/format';
import { Cover } from './Cover';

function pickCurrentTrack(trackId: string | null, state: ReturnType<typeof useAppStore.getState>): Track | null {
  if (!trackId) return null;
  return (
    state.tracks.find((track) => track.id === trackId) ??
    state.favoriteTracks.find((track) => track.id === trackId) ??
    state.recentTracks.find((track) => track.id === trackId) ??
    state.albumDetail?.tracks.find((track) => track.id === trackId) ??
    state.artistDetail?.tracks.find((track) => track.id === trackId) ??
    state.genreDetail?.tracks.find((track) => track.id === trackId) ??
    state.folderDetail?.tracks.find((track) => track.id === trackId) ??
    state.playlistDetail?.tracks.find((track) => track.id === trackId) ??
    state.searchResults?.tracks.find((track) => track.id === trackId) ??
    null
  );
}

function activeLineIndex(lines: LyricsLine[], positionMs: number): number {
  if (lines.length === 0) return -1;
  let low = 0;
  let high = lines.length - 1;
  let found = -1;
  while (low <= high) {
    const mid = Math.floor((low + high) / 2);
    if (lines[mid].time_ms <= positionMs) {
      found = mid;
      low = mid + 1;
    } else {
      high = mid - 1;
    }
  }
  return found;
}

function VirtualSpectrum({
  playing,
  colors,
  starline = false,
}: {
  playing: boolean;
  colors: [string, string, string, string];
  starline?: boolean;
}) {
  const { tx } = useI18n();
  const bars = useMemo(
    () =>
      Array.from({ length: starline ? 24 : 28 }).map((_, index) => {
        const count = starline ? 23 : 27;
        const arc = Math.sin((index / count) * Math.PI);
        const peak = 16 + arc * 48 + ((index * 29 + 13) % 23);
        return {
          peak: Math.min(96, Math.round(peak)),
          duration: 0.58 + ((index * 17 + 3) % 47) / 100,
          delay: -(((index * 11 + 5) % 60) / 100),
          width: starline ? 2 : index % 4 === 0 ? 5 : index % 3 === 0 ? 3 : 4,
        };
      }),
    [starline],
  );
  return (
    <div
      className={cx('virtual-spectrum-wrap', starline && 'is-starline-spectrum')}
      style={{ '--spec-a': colors[0], '--spec-b': colors[2], '--spec-c': colors[3] } as CSSProperties}
    >
      <div className={cx('virtual-spectrum', playing && 'is-playing')} aria-hidden="true">
        {bars.map((bar, index) => (
          <span
            key={index}
            style={
              {
                '--peak': `${bar.peak}%`,
                '--dur': `${bar.duration}s`,
                '--delay': `${bar.delay}s`,
                '--bar-w': `${bar.width}px`,
              } as CSSProperties
            }
          />
        ))}
      </div>
      <div className="virtual-spectrum-caption">
        <span><Sparkles size={11} /> {starline ? 'STARLINE SPECTRUM' : 'VIRTUAL SPECTRUM'}</span>
        <span className="virtual-spectrum-line" />
        <span>{tx('装饰性视觉律动', 'Decorative pulse', '装飾ビジュアライザー')}</span>
      </div>
    </div>
  );
}

const LyricLineView = memo(function LyricLineView({
  index,
  line,
  active,
  distance,
  seekHint,
  showTranslation,
  onSeek,
}: {
  index: number;
  line: LyricsLine;
  active: boolean;
  distance: number;
  seekHint: string;
  showTranslation: boolean;
  onSeek: (timeMs: number) => void;
}) {
  return (
    <button
      type="button"
      data-lyric-idx={index}
      className={cx('lyric-line', active && 'is-active', !active && distance === 1 && 'is-near', !active && distance > 2 && 'is-far')}
      onClick={() => onSeek(line.time_ms)}
      aria-current={active ? 'true' : undefined}
      title={seekHint}
    >
      <span className="lyric-line-main">
        {line.words.length > 0 ? (
          <span className="lyric-line-words">
            {line.words.map((word, wIdx) => (
              <span key={`${word.time_ms}-${wIdx}`} className="lyric-word">
                {word.text}
              </span>
            ))}
          </span>
        ) : (
          <span className="lyric-line-plain">{line.text}</span>
        )}
      </span>
      {showTranslation && line.translation && <span className="lyric-line-trans">{line.translation}</span>}
      {!active && <span className="lyric-line-hover-hint">{seekHint}</span>}
    </button>
  );
});

/** Isolated active lyric line leaf so high-FPS sweep updates never re-render the rest of the screen. */
const ActiveLyricLine = memo(function ActiveLyricLine({
  index,
  line,
  nextTime,
  seekHint,
  lyricOffsetMs,
  showTranslation,
  onSeek,
  open,
}: {
  index: number;
  line: LyricsLine;
  nextTime: number;
  seekHint: string;
  lyricOffsetMs: number;
  showTranslation: boolean;
  onSeek: (timeMs: number) => void;
  open: boolean;
}) {
  const trackId = useAppStore((s) => s.player.track_id);
  const positionMs = useAppStore((s) => s.player.position_ms);
  const durationMs = useAppStore((s) => s.player.duration_ms);
  const isPlaying = useAppStore((s) => s.player.status === 'playing');
  const perfMode = useAppStore((s) => s.settings.appearance.performance_mode);
  const customFps = useAppStore((s) => s.settings.appearance.custom_fps);
  const rawSmoothPos = useSmoothPosition(
    trackId,
    positionMs,
    durationMs,
    isPlaying,
    open,
    perfTargetFps(perfMode, 'lyrics', customFps),
  );
  const smoothPos = rawSmoothPos + lyricOffsetMs;
  const lineDuration = Math.max(500, nextTime - line.time_ms);
  const lineProgress = clamp((smoothPos - line.time_ms) / lineDuration, 0, 1);
  const hasWords = line.words.length > 0;

  return (
    <button
      type="button"
      data-lyric-idx={index}
      className="lyric-line is-active"
      onClick={() => onSeek(line.time_ms)}
      aria-current="true"
      title={seekHint}
      style={{ '--line-progress': `${lineProgress * 100}%` } as CSSProperties}
    >
      <span className="lyric-line-main">
        {hasWords ? (
          <span className="lyric-line-words">
            {line.words.map((word, wIdx) => {
              const wordStart = word.time_ms;
              const wordEnd = line.words[wIdx + 1]?.time_ms ?? line.time_ms + lineDuration;
              const wordProgress = clamp((smoothPos - wordStart) / Math.max(180, wordEnd - wordStart), 0, 1);
              return (
                <span
                  key={`${word.time_ms}-${wIdx}`}
                  className={cx('lyric-word', smoothPos >= wordStart && 'is-reached')}
                  style={{ '--word-progress': `${wordProgress * 100}%` } as CSSProperties}
                >
                  {word.text}
                </span>
              );
            })}
          </span>
        ) : (
          <span className="lyric-line-plain">{line.text}</span>
        )}
      </span>
      {showTranslation && line.translation && <span className="lyric-line-trans">{line.translation}</span>}
    </button>
  );
});

/** Isolated progress footer leaf running at <=15 fps and centered across the full immersive view. */
const ImmersiveProgressFooter = memo(function ImmersiveProgressFooter({
  activeLineText,
  hasTrack,
  open,
}: {
  activeLineText: string | null;
  hasTrack: boolean;
  open: boolean;
}) {
  const { tx } = useI18n();
  const trackId = useAppStore((s) => s.player.track_id);
  const positionMs = useAppStore((s) => s.player.position_ms);
  const durationMs = useAppStore((s) => s.player.duration_ms);
  const status = useAppStore((s) => s.player.status);
  const buffering = useAppStore((s) => s.player.buffering);
  const activeSampleRate = useAppStore((s) => s.player.chain.active_sample_rate);
  const runtime = useAppStore((s) => s.runtime);
  const perfMode = useAppStore((s) => s.settings.appearance.performance_mode);
  const customFps = useAppStore((s) => s.settings.appearance.custom_fps);
  const togglePlay = useAppStore((s) => s.togglePlay);
  const nextTrack = useAppStore((s) => s.nextTrack);
  const previousTrack = useAppStore((s) => s.previousTrack);
  const seekMs = useAppStore((s) => s.seekMs);

  const isPlaying = status === 'playing';
  const targetFps = Math.min(15, perfTargetFps(perfMode, 'lyrics', customFps));
  const smoothPos = useSmoothPosition(trackId, positionMs, durationMs, isPlaying, open, targetFps);

  const [dragSeekMs, setDragSeekMs] = useState<number | null>(null);
  const dragSeekRef = useRef<number | null>(null);
  const isDraggingRef = useRef(false);
  const disabled = !hasTrack || durationMs <= 0;

  const calcMsFromClientX = (el: HTMLElement, clientX: number): number => {
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0 || durationMs <= 0) return 0;
    const ratio = clamp((clientX - rect.left) / rect.width, 0, 1);
    return Math.round(ratio * durationMs);
  };

  const displayPos = dragSeekMs ?? smoothPos;
  const progress = durationMs > 0 ? clamp(displayPos / durationMs, 0, 1) : 0;

  return (
    <footer className="immersive-bottom">
      <div className="immersive-transport">
        <button type="button" className="imm-transport-btn" onClick={() => void previousTrack()} aria-label={tx('上一首', 'Previous', '前の曲')} title={tx('上一首', 'Previous', '前の曲')}>
          <SkipBack size={20} fill="currentColor" />
        </button>
        <button type="button" className="imm-play-btn" onClick={() => void togglePlay()} aria-label={isPlaying ? tx('暂停', 'Pause', '一時停止') : tx('播放', 'Play', '再生')} title={isPlaying ? tx('暂停（空格）', 'Pause (Space)', '一時停止 (Space)') : tx('播放（空格）', 'Play (Space)', '再生 (Space)')}>
          {status === 'loading' || buffering ? <LoaderCircle size={22} className="animate-spin" /> : isPlaying ? <Pause size={22} fill="currentColor" /> : <Play size={22} fill="currentColor" />}
        </button>
        <button type="button" className="imm-transport-btn" onClick={() => void nextTrack()} aria-label={tx('下一首', 'Next', '次の曲')} title={tx('下一首', 'Next', '次の曲')}>
          <SkipForward size={20} fill="currentColor" />
        </button>
      </div>
      <div className="immersive-progress">
        <span>{formatTime(displayPos)}</span>
        <div
          role="slider"
          tabIndex={disabled ? -1 : 0}
          className={cx('imm-progress-track', disabled && 'is-disabled', dragSeekMs !== null && 'is-dragging')}
          aria-label={tx('沉浸页播放进度', 'Immersive playback progress', '没入再生シークバー')}
          aria-valuemin={0}
          aria-valuemax={durationMs > 0 ? durationMs : 0}
          aria-valuenow={Math.round(displayPos)}
          aria-valuetext={`${formatTime(displayPos)} / ${formatTime(durationMs)}`}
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
            if (event.key === 'ArrowLeft') next = clamp(displayPos - 5000, 0, durationMs);
            else if (event.key === 'ArrowRight') next = clamp(displayPos + 5000, 0, durationMs);
            else if (event.key === 'PageDown') next = clamp(displayPos - 15000, 0, durationMs);
            else if (event.key === 'PageUp') next = clamp(displayPos + 15000, 0, durationMs);
            else if (event.key === 'Home') next = 0;
            else if (event.key === 'End') next = durationMs;
            if (next !== null) {
              event.preventDefault();
              void seekMs(next);
            }
          }}
        >
          <div className="imm-progress-rail">
            <span className="imm-progress-fill" style={{ transform: `scaleX(${progress})` }} />
            <span className="imm-progress-thumb" style={{ left: `${progress * 100}%` }} />
          </div>
        </div>
        <span>{formatTime(durationMs)}</span>
      </div>
      <div className="immersive-bottom-meta">
        <span className="truncate">{activeLineText ? `“${activeLineText}”` : runtime === 'demo' ? tx('浏览器演示 · 虚拟频谱', 'Demo · Virtual Spectrum', 'デモ · 仮想スペクトラム') : tx('本地优先 · 多源播放', 'Local-First · Multi-Source', 'ローカル優先 · マルチソース')}</span>
        <span className="shrink-0">
          {activeSampleRate ? formatSampleRate(activeSampleRate) : '—'}
          <ChevronRight size={12} />
        </span>
      </div>
    </footer>
  );
});

export function ImmersiveLyrics() {
  const { t, tx } = useI18n();
  const open = useAppStore((state) => state.immersiveOpen);
  const settingsUpdate = useAppStore((state) => state.settingsUpdate);
  const player = useAppStore((state) => state.player);
  const lyrics = useAppStore((state) => state.lyrics);
  const lyricsLoading = useAppStore((state) => state.lyricsLoading);
  const settings = useAppStore((state) => state.settings);
  const playerSources = useAppStore((state) => state.playerSources);
  const runtime = useAppStore((state) => state.runtime);
  const setImmersive = useAppStore((state) => state.setImmersive);
  const seekMs = useAppStore((state) => state.seekMs);
  const refreshPlayerSources = useAppStore((state) => state.refreshPlayerSources);
  const switchSource = useAppStore((state) => state.switchSource);
  const currentTrack = useAppStore((state) => pickCurrentTrack(state.player.track_id, state));
  const [sourceOpen, setSourceOpen] = useState(false);
  const [styleOpen, setStyleOpen] = useState(false);
  const [maximized, setMaximized] = useState(false);
  const [userScrolling, setUserScrolling] = useState(false);
  const [showTranslation, setShowTranslation] = useState(true);
  const [lyricOffsetMs, setLyricOffsetMs] = useState<number>(() => getLyricOffset(player.track_id));
  const [extractedColors, setExtractedColors] = useState<[string, string, string, string] | null>(null);
  const sourceRef = useRef<HTMLDivElement>(null);
  const styleRef = useRef<HTMLDivElement>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  const scrollRafRef = useRef<number>(0);
  const userScrollTimerRef = useRef<number>(0);
  const userScrollingRef = useRef(false);
  const handleSeekLine = useCallback((timeMs: number) => {
    setUserScrolling(false);
    userScrollingRef.current = false;
    if (userScrollTimerRef.current) {
      window.clearTimeout(userScrollTimerRef.current);
      userScrollTimerRef.current = 0;
    }
    void seekMs(Math.max(0, timeMs - lyricOffsetMs));
  }, [seekMs, lyricOffsetMs]);

  useEffect(() => {
    setLyricOffsetMs(getLyricOffset(player.track_id));
    return subscribeLyricOffset(player.track_id, setLyricOffsetMs);
  }, [player.track_id]);

  const coverAmbientEnabled = Boolean(settings.appearance.cover_ambient);
  useEffect(() => {
    if (!open || !player.track_id || !coverAmbientEnabled) {
      setExtractedColors(null);
      return undefined;
    }
    let alive = true;
    const bust = currentTrack?.cover_key ?? undefined;
    void extractCoverPalette(player.track_id, bust).then((colors) => {
      if (alive) setExtractedColors(colors);
    });
    return () => {
      alive = false;
    };
  }, [open, player.track_id, currentTrack?.cover_key, coverAmbientEnabled]);

  const adjustOffset = useCallback((deltaMs: number) => {
    if (!player.track_id) return;
    setLyricOffsetMs((prev) => setLyricOffset(player.track_id, prev + deltaMs));
  }, [player.track_id]);

  const resetOffset = useCallback(() => {
    if (!player.track_id) return;
    setLyricOffsetMs(setLyricOffset(player.track_id, 0));
  }, [player.track_id]);

  const handleUserScrollIntent = useCallback(() => {
    if (scrollRafRef.current) {
      window.cancelAnimationFrame(scrollRafRef.current);
      scrollRafRef.current = 0;
    }
    if (!userScrollingRef.current) {
      userScrollingRef.current = true;
      setUserScrolling(true);
    }
    if (userScrollTimerRef.current) window.clearTimeout(userScrollTimerRef.current);
    userScrollTimerRef.current = window.setTimeout(() => {
      userScrollingRef.current = false;
      setUserScrolling(false);
      userScrollTimerRef.current = 0;
    }, 3500);
  }, []);

  const recenterToActiveLine = useCallback(() => {
    userScrollingRef.current = false;
    setUserScrolling(false);
    if (userScrollTimerRef.current) {
      window.clearTimeout(userScrollTimerRef.current);
      userScrollTimerRef.current = 0;
    }
    const container = scrollRef.current;
    if (!container) return;
    const node = container.querySelector<HTMLButtonElement>('[data-lyric-idx][aria-current="true"]');
    if (node) {
      const nodeRect = node.getBoundingClientRect();
      const cRect = container.getBoundingClientRect();
      const target = container.scrollTop + (nodeRect.top - cRect.top) + nodeRect.height * 0.5 - container.clientHeight * 0.44;
      container.scrollTo({ top: Math.max(0, target), behavior: 'smooth' });
    }
  }, []);

  const rawStyle = settings.appearance.immersive_style;
  const immersiveStyleId: ImmersiveStyle =
    rawStyle === 'starline' ||
    rawStyle === 'constellation' ||
    rawStyle === 'editorial' ||
    rawStyle === 'vinyl' ||
    rawStyle === 'prism' ||
    rawStyle === 'minimal'
      ? rawStyle
      : 'starline';

  const styleOptions: Array<{ id: ImmersiveStyle; label: string }> = [
    { id: 'starline', label: t.immStyleStarline },
    { id: 'constellation', label: t.immStyleConstellation },
    { id: 'editorial', label: t.immStyleEditorial },
    { id: 'vinyl', label: t.immStyleVinyl },
    { id: 'prism', label: t.immStylePrism },
    { id: 'minimal', label: t.immStyleMinimal },
  ];

  const coverSeed = currentTrack?.cover_key ?? (currentTrack?.album ? `album:${currentTrack.album}` : 'sonora:immersive');
  const palette = useMemo(() => paletteFor(coverSeed), [coverSeed]);
  const activeColors: [string, string, string, string] = extractedColors ?? palette.colors;
  const lines = useMemo(() => lyrics?.lines ?? [], [lyrics]);
  const hasAnyTranslation = useMemo(() => lines.some((l) => Boolean(l.translation && l.translation.trim().length > 0)), [lines]);
  const isPlaying = player.status === 'playing';
  const anchorRef = useRef<{ pos: number; at: number; trackId: string | null }>({
    pos: player.position_ms,
    at: performance.now(),
    trackId: player.track_id,
  });
  useEffect(() => {
    anchorRef.current = { pos: player.position_ms, at: performance.now(), trackId: player.track_id };
  }, [player.position_ms, player.track_id, isPlaying]);

  const [activeIndex, setActiveIndex] = useState<number>(() => activeLineIndex(lines, player.position_ms + lyricOffsetMs));
  useEffect(() => {
    if (!open || lines.length === 0) {
      setActiveIndex(-1);
      return undefined;
    }
    const update = () => {
      const a = anchorRef.current;
      const elapsed = isPlaying ? Math.max(0, performance.now() - a.at) : 0;
      const est = (player.duration_ms > 0 ? Math.min(player.duration_ms, a.pos + elapsed) : a.pos + elapsed) + lyricOffsetMs;
      const next = activeLineIndex(lines, est);
      setActiveIndex((prev) => (prev === next ? prev : next));
    };
    update();
    if (!isPlaying) return undefined;
    const timer = window.setInterval(update, 200);
    return () => window.clearInterval(timer);
  }, [open, lines, player.position_ms, player.duration_ms, isPlaying, lyricOffsetMs]);

  const currentSource = playerSources.find((source) => source.source_id === player.source_id);
  const hasTrack = Boolean(player.track_id);

  const immersiveStyle = useMemo(
    () =>
      ({
        '--imm-base': mixHex(activeColors[3], '#060912', 0.78),
        '--imm-deep': mixHex(activeColors[0], '#050912', 0.86),
        '--imm-a': activeColors[0],
        '--imm-b': activeColors[1],
        '--imm-c': activeColors[2],
        '--imm-d': activeColors[3],
        '--imm-ink': palette.ink,
      }) as CSSProperties,
    [activeColors, palette.ink],
  );

  useEffect(() => {
    if (!open) {
      setSourceOpen(false);
      setStyleOpen(false);
      return undefined;
    }
    const previousOverflow = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    return () => {
      document.body.style.overflow = previousOverflow;
    };
  }, [open]);

  useEffect(() => {
    if (!sourceOpen && !styleOpen) return undefined;
    const onPointerDown = (event: PointerEvent) => {
      if (sourceRef.current && !sourceRef.current.contains(event.target as Node)) setSourceOpen(false);
      if (styleRef.current && !styleRef.current.contains(event.target as Node)) setStyleOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        setSourceOpen(false);
        setStyleOpen(false);
      }
    };
    document.addEventListener('pointerdown', onPointerDown);
    document.addEventListener('keydown', onKeyDown, true);
    return () => {
      document.removeEventListener('pointerdown', onPointerDown);
      document.removeEventListener('keydown', onKeyDown, true);
    };
  }, [sourceOpen, styleOpen]);

  useEffect(() => {
    if (!open || userScrollingRef.current) return undefined;
    const container = scrollRef.current;
    if (!container) return undefined;

    if (scrollRafRef.current) {
      window.cancelAnimationFrame(scrollRafRef.current);
      scrollRafRef.current = 0;
    }

    const animateScrollTo = (targetTop: number) => {
      const reduced = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
      const clamped = Math.max(0, Math.min(container.scrollHeight - container.clientHeight, targetTop));
      if (reduced) {
        container.scrollTop = clamped;
        return;
      }
      const startTop = container.scrollTop;
      const delta = clamped - startTop;
      if (Math.abs(delta) < 1) return;
      const duration = 420;
      const startTime = performance.now();
      const step = (now: number) => {
        const t = Math.min(1, (now - startTime) / duration);
        // Smooth ease-out-cubic curve for silky Apple Music-like lyric centering
        const eased = 1 - Math.pow(1 - t, 3);
        container.scrollTop = startTop + delta * eased;
        if (t < 1) {
          scrollRafRef.current = window.requestAnimationFrame(step);
        } else {
          scrollRafRef.current = 0;
        }
      };
      scrollRafRef.current = window.requestAnimationFrame(step);
    };

    if (activeIndex < 0) {
      animateScrollTo(0);
    } else {
      const node = container.querySelector<HTMLButtonElement>(`[data-lyric-idx="${activeIndex}"]`);
      if (node) {
        const nodeRect = node.getBoundingClientRect();
        const cRect = container.getBoundingClientRect();
        const target = container.scrollTop + (nodeRect.top - cRect.top) + nodeRect.height * 0.5 - container.clientHeight * 0.44;
        animateScrollTo(target);
      }
    }

    return () => {
      if (scrollRafRef.current) {
        window.cancelAnimationFrame(scrollRafRef.current);
        scrollRafRef.current = 0;
      }
    };
  }, [activeIndex, open, lyrics?.track_id]);

  if (!open) return null;

  const activeLine = activeIndex >= 0 ? lines[activeIndex] : null;
  const currentSourceLabel =
    currentSource?.provider_name ??
    (player.chain.source_label ? player.chain.source_label.split(' · ')[0] : tx('选择音源', 'Source', '音源'));
  const sourceCount = playerSources.length || currentTrack?.source_count || 1;
  const isStarlineImm = immersiveStyleId === 'starline' || immersiveStyleId === 'constellation';

  return (
    <div
      className={cx('immersive', `is-style-${immersiveStyleId}`, !isPlaying && 'is-paused', isPlaying && 'is-playing')}
      style={immersiveStyle}
      role="dialog"
      aria-modal="true"
      aria-label={t.immLyricsTitle}
    >
      <div className="immersive-bg" aria-hidden="true">
        <span className="immersive-blob blob-one" />
        <span className="immersive-blob blob-two" />
        <span className="immersive-blob blob-three" />
        <span className="immersive-blob blob-four" />
        {isStarlineImm && (
          <svg className="imm-starline-stage" viewBox="0 0 1440 900" preserveAspectRatio="xMidYMid slice" fill="none">
            <defs>
              <linearGradient id="imm-sl-lane" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stopColor="var(--starline-a, #72d6ff)" stopOpacity="0" />
                <stop offset="45%" stopColor="var(--starline-a, #72d6ff)" stopOpacity="0.2" />
                <stop offset="100%" stopColor="var(--starline-b, #a98bff)" stopOpacity="0.34" />
              </linearGradient>
              <linearGradient id="imm-sl-chord" x1="0" y1="0" x2="1" y2="0.6">
                <stop offset="0%" stopColor="var(--starline-a, #72d6ff)" stopOpacity="0.45" />
                <stop offset="100%" stopColor="var(--starline-b, #a98bff)" stopOpacity="0" />
              </linearGradient>
            </defs>
            {/* Converging perspective rhythm-lane hairlines */}
            <g stroke="url(#imm-sl-lane)" strokeWidth="0.75">
              <line x1="720" y1="310" x2="0" y2="900" />
              <line x1="720" y1="310" x2="260" y2="900" />
              <line x1="720" y1="310" x2="500" y2="900" />
              <line x1="720" y1="310" x2="720" y2="900" />
              <line x1="720" y1="310" x2="940" y2="900" />
              <line x1="720" y1="310" x2="1180" y2="900" />
              <line x1="720" y1="310" x2="1440" y2="900" />
            </g>
            {/* Concentric orbital arcs */}
            <g stroke="var(--starline-b, #a98bff)" strokeWidth="0.75" opacity="0.22">
              <circle cx="320" cy="430" r="240" strokeDasharray="4 10" />
              <circle cx="320" cy="430" r="320" strokeDasharray="2 12" opacity="0.65" />
            </g>
            {/* Constellation polylines */}
            <g stroke="url(#imm-sl-chord)" strokeWidth="0.85" opacity="0.58">
              <polyline points="92,130 248,90 420,168 594,104" />
              <polyline points="860,96 1044,162 1218,86 1352,196" />
              <line x1="1044" y1="162" x2="1146" y2="346" opacity="0.55" />
            </g>
            {/* Crisp 4-point vector diamond stars */}
            {[
              [92, 130, 0.9, 'star-twinkle-a', 'var(--starline-a, #72d6ff)'],
              [248, 90, 1.2, 'star-twinkle-b', '#f2f7ff'],
              [594, 104, 0.85, 'star-twinkle-c', 'var(--starline-b, #a98bff)'],
              [860, 96, 1.15, 'star-twinkle-a', 'var(--starline-a, #72d6ff)'],
              [1218, 86, 1.35, 'star-twinkle-b', '#f2f7ff'],
              [1352, 196, 0.9, 'star-twinkle-c', 'var(--starline-b, #a98bff)'],
              [1146, 346, 0.72, 'star-twinkle-a', 'var(--starline-a, #72d6ff)'],
              [134, 642, 0.95, 'star-twinkle-b', 'var(--starline-b, #a98bff)'],
              [1318, 692, 1.0, 'star-twinkle-c', 'var(--starline-a, #72d6ff)'],
            ].map(([x, y, s, cls, color], idx) => (
              <g key={idx} transform={`translate(${x} ${y}) scale(${s})`} className={String(cls)}>
                <path d="M0 -8 L1.6 -1.6 L8 0 L1.6 1.6 L0 8 L-1.6 1.6 L-8 0 L-1.6 -1.6 Z" fill={String(color)} opacity="0.9" />
              </g>
            ))}
            {/* Tiny diamond constellation vertices */}
            <g fill="none" stroke="var(--starline-a, #72d6ff)" strokeWidth="0.8" opacity="0.46">
              <rect x="416" y="164" width="8" height="8" transform="rotate(45 420 168)" />
              <rect x="1040" y="158" width="8" height="8" transform="rotate(45 1044 162)" />
              <rect x="716" y="306" width="8" height="8" transform="rotate(45 720 310)" />
            </g>
          </svg>
        )}
        <span className="immersive-grain" />
        <span className="immersive-vignette" />
      </div>

      <header
        className="immersive-top"
        onMouseDown={(event) => {
          if (event.button !== 0 || runtime !== 'tauri') return;
          if ((event.target as Element | null)?.closest('button, a, input, .imm-style-popover, .imm-source-pop')) return;
          void api.windowStartDragging();
        }}
        onDoubleClick={(event) => {
          if (runtime !== 'tauri') return;
          if ((event.target as Element | null)?.closest('button, a, input, .imm-style-popover, .imm-source-pop')) return;
          void api.windowToggleMaximize().then(setMaximized).catch(() => {});
        }}
      >
        <button type="button" className="immersive-collapse" onClick={() => void setImmersive(false)}>
          <span className="immersive-collapse-icon"><ChevronDown size={19} /></span>
          <span>{t.immCollapse}</span>
          <kbd>Esc</kbd>
        </button>

        <div className="immersive-top-status" aria-live="polite">
          <span className={cx('immersive-status-dot', isPlaying && 'is-live')} />
          <span>{isPlaying ? 'IMMERSIVE · NOW PLAYING' : 'IMMERSIVE · PAUSED'}</span>
        </div>

        <div className="imm-top-actions">
          <div className="imm-style-wrap" ref={styleRef}>
            <button
              type="button"
              className={cx('imm-source-btn', styleOpen && 'is-open')}
              onClick={() => setStyleOpen((v) => !v)}
              aria-haspopup="dialog"
              aria-expanded={styleOpen}
              title={t.immStyleBtn}
            >
              <span className="imm-source-btn-icon"><Palette size={15} /></span>
              <span className="imm-source-btn-text">
                <small>{t.immStyleBtn}</small>
                <strong>{styleOptions.find((o) => o.id === immersiveStyleId)?.label ?? t.immStyleStarline}</strong>
              </span>
            </button>
            {styleOpen && (
              <div className="imm-style-popover" role="dialog" aria-label={t.immStyleBtn}>
                {styleOptions.map((opt) => (
                  <button
                    key={opt.id}
                    type="button"
                    className={cx('imm-style-option', immersiveStyleId === opt.id && 'is-active')}
                    onClick={() => {
                      void settingsUpdate({ appearance: { immersive_style: opt.id } });
                      setStyleOpen(false);
                    }}
                  >
                    <span>{opt.label}</span>
                  </button>
                ))}
              </div>
            )}
          </div>

          <div className="imm-source-wrap" ref={sourceRef}>
          <button
            type="button"
            className={cx('imm-source-btn', sourceOpen && 'is-open')}
            onClick={() => {
              const next = !sourceOpen;
              setSourceOpen(next);
              if (next) void refreshPlayerSources(player.track_id ?? undefined);
            }}
            aria-haspopup="dialog"
            aria-expanded={sourceOpen}
          >
            <span className="imm-source-btn-icon"><Radio size={15} /></span>
            <span className="imm-source-btn-text">
              <small>{tx('当前音源', 'Source', '音源')}</small>
              <strong>{currentSourceLabel}</strong>
            </span>
            <span className="imm-source-count">{sourceCount}</span>
            <ChevronDown size={15} className={cx('imm-source-chevron', sourceOpen && 'is-open')} />
          </button>
          {sourceOpen && (
            <div className="imm-source-pop" role="dialog" aria-label="快速切换音源">
              <div className="imm-source-pop-head">
                <span>快速切换音源</span>
                <small>{player.title ?? '当前曲目'}</small>
              </div>
              {playerSources.length === 0 && <p className="imm-source-empty">正在读取可用音源…</p>}
              {playerSources.map((source) => {
                const active = source.source_id === player.source_id;
                return (
                  <button
                    key={source.source_id}
                    type="button"
                    className={cx('imm-source-row', active && 'is-active')}
                    disabled={!source.online || active}
                    onClick={() => {
                      if (player.track_id) void switchSource(player.track_id, source.source_id, false);
                      setSourceOpen(false);
                    }}
                  >
                    <span className="imm-source-row-mark">{active ? <Check size={13} /> : <span className={cx('status-dot', source.online ? 'is-green' : 'is-gray')} />}</span>
                    <span className="min-w-0 flex-1 text-left">
                      <strong className="block truncate">{source.provider_name}</strong>
                      <small className="block truncate">
                        {CATEGORY_LABEL[source.category] ?? source.category} · {SUBTYPE_LABEL[source.subtype] ?? source.subtype} · {source.online ? source.reason || '在线' : '离线'}
                      </small>
                    </span>
                    {active && <span className="imm-source-now">播放中</span>}
                  </button>
                );
              })}
              <p className="imm-source-hint">切换只影响本次播放；在底部多源列表中可设为默认。</p>
            </div>
          )}
          </div>
          {runtime === 'tauri' && (
            <div className="window-controls is-immersive-controls" role="group" aria-label="Window Controls">
              <button type="button" className="window-ctrl-btn" onClick={() => void api.windowMinimize()} aria-label="Minimize">
                <Minus size={14} />
              </button>
              <button type="button" className="window-ctrl-btn" onClick={() => void api.windowToggleMaximize().then(setMaximized).catch(() => {})} aria-label="Maximize">
                {maximized ? <Copy size={12} /> : <Square size={12} />}
              </button>
              <button type="button" className="window-ctrl-btn is-close" onClick={() => void api.windowClose()} aria-label="Close">
                <X size={15} />
              </button>
            </div>
          )}
        </div>
      </header>

      <main className="immersive-main">
        <section className="immersive-left" aria-label="当前曲目">
          {immersiveStyleId === 'vinyl' ? (
            <div className="vinyl-turntable">
              <div className="vinyl-disc">
                <div className="vinyl-label">
                  <Cover seed={coverSeed} trackId={player.track_id} title={currentTrack?.album ?? player.title ?? '聆汐'} className="h-full w-full" highRes flat />
                </div>
                <span className="vinyl-spindle" aria-hidden="true" />
              </div>
              <span className="vinyl-tonearm" aria-hidden="true" />
            </div>
          ) : immersiveStyleId === 'starline' ? (
            <div className="starline-astrolabe">
              <svg className="starline-orbit-outer" viewBox="0 0 360 360" fill="none" aria-hidden="true">
                <circle cx="180" cy="180" r="170" stroke="var(--starline-a, #72d6ff)" strokeWidth="0.9" strokeDasharray="6 10" opacity="0.52" />
                <line x1="180" y1="2" x2="180" y2="20" stroke="var(--starline-a, #72d6ff)" strokeWidth="1.2" opacity="0.78" />
                <line x1="180" y1="340" x2="180" y2="358" stroke="var(--starline-a, #72d6ff)" strokeWidth="1.2" opacity="0.78" />
                <line x1="2" y1="180" x2="20" y2="180" stroke="var(--starline-b, #a98bff)" strokeWidth="1.2" opacity="0.78" />
                <line x1="340" y1="180" x2="358" y2="180" stroke="var(--starline-b, #a98bff)" strokeWidth="1.2" opacity="0.78" />
                <path d="M180 6 L182 11 L187 13 L182 15 L180 20 L178 15 L173 13 L178 11 Z" fill="var(--starline-a, #72d6ff)" />
                <rect x="342" y="176" width="8" height="8" fill="var(--starline-b, #a98bff)" transform="rotate(45 346 180)" />
              </svg>
              <svg className="starline-orbit-inner" viewBox="0 0 320 320" fill="none" aria-hidden="true">
                <circle cx="160" cy="160" r="144" stroke="var(--starline-b, #a98bff)" strokeWidth="0.85" strokeDasharray="48 18 6 18" opacity="0.48" />
                <circle cx="160" cy="16" r="2.6" fill="#f4faff" />
                <circle cx="160" cy="304" r="2.2" fill="var(--starline-a, #72d6ff)" />
              </svg>
              <div className="starline-astrolabe-cover">
                <Cover seed={coverSeed} trackId={player.track_id} title={currentTrack?.album ?? player.title ?? '聆汐'} className="h-full w-full" highRes flat />
                {!hasTrack && (
                  <span className="immersive-cover-empty">
                    <MicVocal size={32} />
                    <span>{tx('等待一首歌', 'Waiting…', '待機中…')}</span>
                  </span>
                )}
              </div>
            </div>
          ) : immersiveStyleId === 'editorial' ? (
            <div className="editorial-frame">
              <div className="editorial-rule-top">
                <span>ARCHIVE · NO. {String(Math.max(1, (player.queue_index ?? 0) + 1)).padStart(2, '0')}</span>
                <span>{currentTrack?.year ?? 'LOSSLESS'}</span>
              </div>
              <div className="editorial-cover-box">
                <Cover seed={coverSeed} trackId={player.track_id} title={currentTrack?.album ?? player.title ?? '聆汐'} className="h-full w-full" highRes flat />
              </div>
              <div className="editorial-rule-bottom">
                <i className="editorial-dot" />
                <span>{currentTrack?.best_codec ? formatQuality(currentTrack.best_codec, currentTrack.best_sample_rate, currentTrack.best_bit_depth) : 'PURE RUST'}</span>
              </div>
            </div>
          ) : immersiveStyleId === 'constellation' ? (
            <div className="constellation-cover-diamond">
              <div className="constellation-cover-inner">
                <Cover seed={coverSeed} trackId={player.track_id} title={currentTrack?.album ?? player.title ?? '聆汐'} className="h-full w-full" highRes flat />
              </div>
            </div>
          ) : (
            <div className="immersive-cover-stage">
              <span className="immersive-cover-halo halo-one" aria-hidden="true" />
              <span className="immersive-cover-halo halo-two" aria-hidden="true" />
              <div className="immersive-cover-breath">
                <Cover seed={coverSeed} trackId={player.track_id} title={currentTrack?.album ?? player.title ?? '聆汐'} className="immersive-cover" highRes />
                {!hasTrack && (
                  <span className="immersive-cover-empty">
                    <MicVocal size={34} />
                    <span>{tx('等待一首歌', 'Waiting…', '待機中…')}</span>
                  </span>
                )}
              </div>
              <span className="immersive-cover-shadow" aria-hidden="true" />
            </div>
          )}

          {settings.playback.virtual_spectrum && (
            <VirtualSpectrum playing={isPlaying} colors={activeColors} starline={isStarlineImm} />
          )}

          <div className="immersive-song-meta">
            <div className="immersive-song-badges">
              {currentTrack?.hires && <span className="imm-badge is-hires">Hi-Res</span>}
              {currentTrack?.best_codec && <span className="imm-badge">{formatQuality(currentTrack.best_codec, currentTrack.best_sample_rate, currentTrack.best_bit_depth)}</span>}
              {currentTrack?.multi_source && <span className="imm-badge">多源 · {currentTrack.source_count}</span>}
            </div>
            <h2>{player.title ?? '聆汐 · Linxi'}</h2>
            <p>{player.artists.length > 0 ? player.artists.join(' / ') : '从音乐库选择一首歌开始'}</p>
            {currentTrack?.album && <small>{currentTrack.album}{currentTrack.year ? ` · ${currentTrack.year}` : ''}</small>}
          </div>
        </section>

        <section className="immersive-right" aria-label="歌词">
          <div className="immersive-lyrics-head">
            <div>
              <p className="sonora-eyebrow">{isStarlineImm ? '✦ STARLINE LYRICS' : 'LYRICS'}</p>
              <h3>{t.immLyricsTitle}</h3>
            </div>
            <div className="imm-lyrics-tools" role="toolbar" aria-label={tx('歌词微调工具', 'Lyrics Controls', '歌詞コントロール')}>
              {lyrics?.synced && (
                <div className="imm-tool-group" title={tx('歌词时间轴偏移（仅本机生效，不修改文件）', 'Lyric timing offset (local only, read-only on audio)', '歌詞タイミング補正（ローカルのみ）')}>
                  <button type="button" className="imm-tool-btn" onClick={() => adjustOffset(-LYRIC_OFFSET_STEP_MS)} aria-label={tx('歌词延后 0.5 秒', 'Delay lyrics 0.5s', '歌詞を0.5秒遅らせる')}>−0.5s</button>
                  <button type="button" className={cx('imm-tool-btn is-readout', lyricOffsetMs !== 0 && 'is-active')} onClick={resetOffset} title={tx('点击归零', 'Click to reset', 'クリックでリセット')}>
                    {formatLyricOffset(lyricOffsetMs)}
                  </button>
                  <button type="button" className="imm-tool-btn" onClick={() => adjustOffset(LYRIC_OFFSET_STEP_MS)} aria-label={tx('歌词提前 0.5 秒', 'Advance lyrics 0.5s', '歌詞を0.5秒早める')}>+0.5s</button>
                </div>
              )}
              {hasAnyTranslation && (
                <button
                  type="button"
                  className={cx('imm-tool-btn', showTranslation && 'is-active')}
                  onClick={() => setShowTranslation((v) => !v)}
                  aria-pressed={showTranslation}
                  title={tx('显示或隐藏翻译', 'Toggle translation', '翻訳を表示/非表示')}
                >
                  {tx('译', 'TR', '訳')}
                </button>
              )}
              <div className="imm-tool-group">
                <button
                  type="button"
                  className="imm-tool-btn"
                  onClick={() => {
                    const cur = Number(settings.appearance.lyrics_font_size) || 26;
                    void settingsUpdate({ appearance: { lyrics_font_size: clamp(cur - 2, 16, 44) } });
                  }}
                  aria-label={tx('缩小歌词字号', 'Decrease lyric size', '文字を小さく')}
                >
                  A−
                </button>
                <button
                  type="button"
                  className="imm-tool-btn"
                  onClick={() => {
                    const cur = Number(settings.appearance.lyrics_font_size) || 26;
                    void settingsUpdate({ appearance: { lyrics_font_size: clamp(cur + 2, 16, 44) } });
                  }}
                  aria-label={tx('放大歌词字号', 'Increase lyric size', '文字を大きく')}
                >
                  A+
                </button>
              </div>
              <div className="immersive-lyrics-origin">
                {lyrics?.synced ? <><span className="status-dot is-green" /> {tx('逐句同步', 'Synced', '同期歌詞')}{lyrics.origin ? ` · ${lyrics.origin}` : ''}</> : <>{tx('纯音乐 / 暂无同步歌词', 'Instrumental / No synced lyrics', 'インスト / 同期歌詞なし')}</>}
              </div>
            </div>
          </div>

          <div
            className="immersive-lyrics-scroll"
            ref={scrollRef}
            onWheel={handleUserScrollIntent}
            onTouchMove={handleUserScrollIntent}
          >
            {lyricsLoading ? (
              <div className="imm-lyrics-loading">
                <LoaderCircle size={22} className="animate-spin" />
                <span>{tx('正在读取歌词…', 'Loading lyrics…', '歌詞を読み込み中…')}</span>
              </div>
            ) : lines.length === 0 ? (
              <div className="imm-lyrics-empty">
                <span className="imm-lyrics-empty-icon"><MicVocal size={30} /></span>
                <h3>{hasTrack ? t.immEmptyTitle : t.immNoTrackTitle}</h3>
                <p>{hasTrack ? t.immEmptySub : t.immNoTrackSub}</p>
              </div>
            ) : (
              <div className="imm-lyrics-list">
                {lines.map((line, index) =>
                  index === activeIndex ? (
                    <ActiveLyricLine
                      key={`${line.time_ms}-${index}`}
                      index={index}
                      line={line}
                      nextTime={lines[index + 1]?.time_ms ?? (player.duration_ms > line.time_ms ? player.duration_ms : line.time_ms + 6500)}
                      seekHint={t.immClickSeek}
                      lyricOffsetMs={lyricOffsetMs}
                      showTranslation={showTranslation}
                      onSeek={handleSeekLine}
                      open={open}
                    />
                  ) : (
                    <LyricLineView
                      key={`${line.time_ms}-${index}`}
                      index={index}
                      line={line}
                      active={false}
                      distance={activeIndex < 0 ? index + 1 : Math.abs(index - activeIndex)}
                      seekHint={t.immClickSeek}
                      showTranslation={showTranslation}
                      onSeek={handleSeekLine}
                    />
                  ),
                )}
              </div>
            )}
          </div>
          {userScrolling && activeIndex >= 0 && (
            <button
              type="button"
              className="imm-recenter-btn"
              onClick={recenterToActiveLine}
            >
              <span>✦</span>
              <span>{tx('回到当前句', 'Back to current', '現在の歌詞へ')}</span>
            </button>
          )}
        </section>
      </main>
      <ImmersiveProgressFooter
        activeLineText={activeLine?.text ?? null}
        hasTrack={hasTrack}
        open={open}
      />
    </div>
  );
}
