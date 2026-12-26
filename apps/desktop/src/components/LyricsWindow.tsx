import '../styles/tokens.css';
import '../styles/worlds.css';
import '../styles/lyrics-window.css';
import { memo, useEffect, useMemo, useRef, useState, type CSSProperties, type PointerEvent as ReactPointerEvent } from 'react';
import {
  AlertCircle,
  Check,
  LoaderCircle,
  Lock,
  Pause,
  Play,
  RefreshCw,
  SkipBack,
  SkipForward,
  Unlock,
  X,
} from 'lucide-react';
import { api } from '../lib/api';
import { defaultDemoSettings } from '../data/demo';
import { clamp, cx, humanizeError } from '../lib/format';
import { useSmoothPosition } from '../lib/useSmoothPosition';
import { getLyricOffset, subscribeLyricOffset } from '../lib/lyricOffset';
import { applyLyricsFont, getThemeSkinDef, normalizeHex, perfTargetFps, resolvePerfMode } from '../lib/theme';
import { normalizeLang, type UiLang } from '../lib/i18n';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { LogicalPosition, LogicalSize } from '@tauri-apps/api/dpi';
import type {
  LyricsDocument,
  LyricsWindowSettings,
  PlaybackState,
} from '../types';

export type LyricsWindowMode = 'lyrics' | 'unlock';

type ResizeDirection = 'left' | 'right' | 'bottom' | 'bottom-left' | 'bottom-right';

const STYLE_OPTIONS: Array<{ id: string; zh: string; en: string; ja: string }> = [
  { id: 'glass', zh: '✦ 星轨晶镜', en: '✦ Starline Glass', ja: '✦ 星軌グラス' },
  { id: 'aurora', zh: '◌ 深海微光', en: '◌ Abyss Glow', ja: '◌ 深海微光' },
  { id: 'pure', zh: '◻ 极简白纸', en: '◻ Pure Paper', ja: '◻ 白紙ミニマル' },
  { id: 'neon', zh: '❀ 星樱幻梦', en: '❀ Sakura Dream', ja: '❀ 星桜ドリーム' },
  { id: 'vinyl', zh: '❖ 墨韵黑胶', en: '❖ Ink Vinyl', ja: '❖ 墨韻バイナル' },
  { id: 'island', zh: '◈ 反重力胶囊', en: '◈ Antigravity Pill', ja: '◈ 反重力ピル' },
  { id: 'gradient', zh: '✧ 棱镜流光', en: '✧ Prism Flow', ja: '✧ プリズム光' },
];

function styleLabel(opt: { zh: string; en: string; ja: string }, lang: UiLang): string {
  return lang === 'en-US' ? opt.en : lang === 'ja-JP' ? opt.ja : opt.zh;
}

function ltx(lang: UiLang, zh: string, en: string, ja: string): string {
  return lang === 'en-US' ? en : lang === 'ja-JP' ? ja : zh;
}

const FALLBACK_SETTINGS: LyricsWindowSettings = defaultDemoSettings().lyrics_window;

export function detectLyricsModeSync(): LyricsWindowMode | null {
  if (typeof window === 'undefined') return null;
  const hash = window.location.hash;
  if (hash.startsWith('#/lyrics-unlock')) return 'unlock';
  if (hash === '#/lyrics' || hash.startsWith('#/lyrics?') || hash === '#/lyrics/') return 'lyrics';
  return null;
}

export async function detectLyricsMode(): Promise<LyricsWindowMode | null> {
  const fromHash = detectLyricsModeSync();
  if (fromHash) return fromHash;
  if (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
    try {
      const label = getCurrentWindow().label.toLowerCase();
      if (label.includes('unlock')) return 'unlock';
      if (label.includes('lyrics') || label.includes('desktop-lyric')) return 'lyrics';
    } catch {
      return null;
    }
  }
  return null;
}

function isLyricsSettings(value: unknown): value is LyricsWindowSettings {
  return Boolean(value && typeof value === 'object' && 'style' in (value as Record<string, unknown>) && 'font_px' in (value as Record<string, unknown>));
}

function clampSettings(next: LyricsWindowSettings): LyricsWindowSettings {
  return {
    ...next,
    font_px: clamp(Number(next.font_px) || FALLBACK_SETTINGS.font_px, 14, 48),
    width: clamp(Number(next.width) || FALLBACK_SETTINGS.width, 320, 1800),
    height: clamp(Number(next.height) || FALLBACK_SETTINGS.height, 88, 520),
    lines: next.lines === 'single' ? 'single' : 'double',
    style: STYLE_OPTIONS.some((item) => item.id === next.style) ? next.style : 'glass',
  };
}

function findActiveLineIndex(lines: LyricsDocument['lines'], positionMs: number): number {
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

function UnlockCapsule({
  locked,
  busy,
  onUnlock,
  demo,
  lang,
}: {
  locked: boolean;
  busy: boolean;
  onUnlock: () => void;
  demo: boolean;
  lang: UiLang;
}) {
  return (
    <div className={cx('lw-unlock-capsule', demo && 'is-demo', !locked && 'is-unlocked')} data-tauri-drag-region>
      <span className="lw-unlock-grip" aria-hidden="true" data-tauri-drag-region><i /><i /><i /><i /><i /><i /></span>
      <span className="lw-unlock-lock" data-tauri-drag-region>
        {locked ? <Lock size={14} /> : <Unlock size={14} />}
      </span>
      <span className="lw-unlock-label" data-tauri-drag-region>{locked ? ltx(lang, '歌词已锁定', 'Lyrics Locked', '歌詞ロック中') : ltx(lang, '歌词未锁定', 'Unlocked', 'ロック解除中')}</span>
      <button type="button" className="lw-unlock-btn" onClick={onUnlock} disabled={busy || !locked} aria-label={ltx(lang, '解锁桌面歌词', 'Unlock desktop lyrics', 'デスクトップ歌詞のロックを解除')}>
        {busy ? <LoaderCircle size={13} className="animate-spin" /> : locked ? <Unlock size={13} /> : <Check size={13} />}
        <span>{busy ? ltx(lang, '解锁中', 'Unlocking', '解除中') : locked ? ltx(lang, '解锁', 'Unlock', '解除') : ltx(lang, '已解锁', 'Unlocked', '解除済')}</span>
      </button>
    </div>
  );
}

const LyricsLinesStage = memo(function LyricsLinesStage({
  lyrics,
  loadingLyrics,
  player,
  linesMode,
  active,
  perfMode,
  customFps,
  lang,
  lyricOffsetMs,
}: {
  lyrics: LyricsDocument | null;
  loadingLyrics: boolean;
  player: PlaybackState | null;
  linesMode: 'single' | 'double';
  active: boolean;
  perfMode: string;
  customFps: number;
  lang: UiLang;
  lyricOffsetMs: number;
}) {
  const isPlaying = player?.status === 'playing';
  const rawSmoothPos = useSmoothPosition(
    player?.track_id ?? null,
    player?.position_ms ?? 0,
    player?.duration_ms ?? 0,
    isPlaying,
    active,
    perfTargetFps(perfMode, 'lyrics', customFps),
  );
  const smoothPos = rawSmoothPos + lyricOffsetMs;
  const lyricLines = lyrics?.lines ?? [];
  const activeIndex = findActiveLineIndex(lyricLines, smoothPos);
  const currentIndex = Math.max(0, activeIndex);
  const currentLine = lyricLines[currentIndex];
  const lineEnd =
    lyricLines[currentIndex + 1]?.time_ms ??
    (player && player.duration_ms > (currentLine?.time_ms ?? 0) ? player.duration_ms : (currentLine?.time_ms ?? 0) + 6500);
  const currentLineProgress =
    activeIndex >= 0 && currentLine
      ? clamp((smoothPos - currentLine.time_ms) / Math.max(500, lineEnd - currentLine.time_ms), 0, 1)
      : 0;

  let fallbackText = ltx(lang, '等待一首歌…', 'Waiting for a track…', '曲を待機中…');
  if (loadingLyrics) fallbackText = ltx(lang, '歌词加载中…', 'Loading lyrics…', '歌詞を読込中…');
  else if (lyrics && lyricLines.length === 0) fallbackText = player?.title ? ltx(lang, '♪ 纯音乐，请沉浸聆听', '♪ Instrumental — enjoy the music', '♪ インストゥルメンタル') : ltx(lang, '等待一首歌…', 'Waiting for a track…', '曲を待機中…');

  if (lyricLines.length === 0 || !currentLine) {
    return (
      <div className={cx('lw-lines is-empty', linesMode === 'single' ? 'is-single' : 'is-double')} data-tauri-drag-region>
        <p className="lw-line is-upcoming" data-tauri-drag-region>{fallbackText}</p>
      </div>
    );
  }

  const hasTranslation = Boolean(currentLine.translation && currentLine.translation.trim().length > 0);
  const showTranslation = linesMode === 'double' && hasTranslation;
  const showNext = linesMode === 'double' && !showTranslation && currentIndex + 1 < lyricLines.length;

  return (
    <div className={cx('lw-lines', linesMode === 'single' ? 'is-single' : 'is-double')} data-tauri-drag-region>
      <p
        key={`${currentLine.time_ms}-${currentIndex}`}
        className={cx('lw-line', activeIndex >= 0 ? 'is-current' : 'is-upcoming')}
        style={activeIndex >= 0 ? ({ '--lw-progress': `${currentLineProgress * 100}%` } as CSSProperties) : undefined}
        data-tauri-drag-region
        title={currentLine.text}
      >
        {currentLine.text}
      </p>
      {showTranslation && (
        <p
          key={`${currentLine.time_ms}-${currentIndex}-tr`}
          className="lw-line is-translation"
          data-tauri-drag-region
          title={currentLine.translation ?? undefined}
        >
          {currentLine.translation}
        </p>
      )}
      {showNext && (
        <p
          key={`${lyricLines[currentIndex + 1].time_ms}-${currentIndex + 1}`}
          className="lw-line is-next"
          data-tauri-drag-region
          title={lyricLines[currentIndex + 1].text}
        >
          {lyricLines[currentIndex + 1].text}
        </p>
      )}
    </div>
  );
});

export function LyricsWindowApp({ mode }: { mode: LyricsWindowMode }) {
  const isDemo = api.runtime === 'demo';
  const [settings, setSettings] = useState<LyricsWindowSettings>(FALLBACK_SETTINGS);
  const [player, setPlayer] = useState<PlaybackState | null>(null);
  const [lyrics, setLyrics] = useState<LyricsDocument | null>(null);
  const [loadingLyrics, setLoadingLyrics] = useState(false);
  const [loaded, setLoaded] = useState(false);
  const [fatalError, setFatalError] = useState<string | null>(null);
  const [inlineError, setInlineError] = useState<string | null>(null);
  const [closed, setClosed] = useState(false);
  const [resizing, setResizing] = useState(false);
  const [resizeDirection, setResizeDirection] = useState<string | null>(null);
  const [resizeOverride, setResizeOverride] = useState<{ width: number; height: number; font_px: number } | null>(null);
  const [unlocking, setUnlocking] = useState(false);
  const [perfMode, setPerfMode] = useState<string>('balanced');
  const [customFps, setCustomFps] = useState<number>(120);
  const [uiLang, setUiLang] = useState<UiLang>('zh-CN');
  const [lyricOffsetMs, setLyricOffsetMs] = useState<number>(0);
  const [lyricsReloadTick, setLyricsReloadTick] = useState(0);
  const previousEnabledRef = useRef<boolean | null>(null);
  const dragStateRef = useRef<{
    x: number;
    y: number;
    width: number;
    height: number;
    fontPx: number;
    direction: ResizeDirection;
    lastWidth: number;
    lastHeight: number;
    lastFontPx: number;
    lastX: number | null;
    lastY: number | null;
    startNativeX: number | null;
    startNativeY: number | null;
  } | null>(null);

  // Transparent document for both native transparent windows and the browser preview.
  useEffect(() => {
    const html = document.documentElement;
    const body = document.body;
    const previous = {
      htmlClass: html.className,
      bodyClass: body.className,
      htmlBg: html.style.background,
      bodyBg: body.style.background,
      bodyOverflow: body.style.overflow,
    };
    html.classList.add('lyrics-document');
    html.dataset.lyricsMode = mode;
    body.classList.add('lyrics-body');
    html.style.background = 'transparent';
    body.style.background = 'transparent';
    body.style.overflow = 'hidden';
    return () => {
      html.className = previous.htmlClass;
      body.className = previous.bodyClass;
      html.style.background = previous.htmlBg;
      body.style.background = previous.bodyBg;
      body.style.overflow = previous.bodyOverflow;
      delete html.dataset.lyricsMode;
    };
  }, [mode]);

  // Backend state + events.
  useEffect(() => {
    let alive = true;
    const unsubscribers: Array<() => void> = [];
    const register = (off: () => void) => {
      if (alive) unsubscribers.push(off);
      else off();
    };
    (async () => {
      try {
        register(
          await api.subscribe('lyrics:state', (next) => {
            if (!alive) return;
            const incoming = clampSettings({ ...FALLBACK_SETTINGS, ...next });
            const wasEnabled = previousEnabledRef.current;
            previousEnabledRef.current = incoming.enabled;
            setSettings(incoming);
            if (incoming.enabled) setClosed(false);
            else if (wasEnabled && mode === 'lyrics') setClosed(true);
          }),
        );
        if (mode === 'lyrics') {
          register(
            await api.subscribe('player:state', (next) => {
              if (!alive || !next || typeof next !== 'object') return;
              setPlayer(next);
            }),
          );
          register(
            await api.subscribe('library:changed', () => {
              if (!alive) return;
              setLyricsReloadTick((n) => n + 1);
            }),
          );
        }
        const applyAppearance = (appearance: unknown) => {
          if (!appearance || typeof appearance !== 'object') return;
          const a = appearance as {
            glass_effect?: boolean;
            performance_mode?: string;
            custom_fps?: number;
            lyrics_font_family?: string;
            lyrics_font_path?: string | null;
            accent_color?: string;
            theme_skin?: string;
            theme?: string;
            ui_language?: string;
          };
          document.documentElement.dataset.glass = a.glass_effect ? 'on' : 'off';
          const modeName = resolvePerfMode(a.performance_mode);
          document.documentElement.dataset.perf = modeName;
          setPerfMode(modeName);
          if (typeof a.ui_language === 'string') setUiLang(normalizeLang(a.ui_language));
          if (typeof a.custom_fps === 'number' && Number.isFinite(a.custom_fps)) {
            setCustomFps(a.custom_fps);
          }
          if (a.theme_skin || a.accent_color) {
            const skin = getThemeSkinDef(a.theme_skin, a.theme === 'light' ? 'light' : 'dark');
            document.documentElement.style.setProperty('--starline-a', skin.waveA);
            document.documentElement.style.setProperty('--starline-b', skin.waveB);
            const acc = normalizeHex(a.accent_color ?? '');
            if (acc) document.documentElement.style.setProperty('--accent', acc);
          }
          if ('lyrics_font_family' in a || 'lyrics_font_path' in a) {
            applyLyricsFont(a.lyrics_font_family, a.lyrics_font_path);
          }
        };
        register(
          await api.subscribe('appearance:state', (next) => {
            if (!alive) return;
            applyAppearance(next);
          }),
        );
        const [windowState, playerState, appSettings] = await Promise.all([
          api.lyricsWindowGetState(),
          mode === 'lyrics' ? api.playerGetState().catch(() => null) : Promise.resolve(null),
          api.settingsGet().catch(() => null),
        ]);
        if (!alive) return;
        if (appSettings?.appearance) applyAppearance(appSettings.appearance);
        const normalized = clampSettings({ ...FALLBACK_SETTINGS, ...windowState });
        previousEnabledRef.current = normalized.enabled;
        setSettings(normalized);
        if (playerState && typeof playerState.status === 'string') setPlayer(playerState);
        setLoaded(true);
      } catch (error) {
        if (!alive) return;
        setFatalError(humanizeError(error));
        setLoaded(true);
      }
    })();
    return () => {
      alive = false;
      for (const off of unsubscribers) {
        try {
          off();
        } catch {
          // Listener might already be removed by the runtime.
        }
      }
    };
  }, [mode]);

  // Load synced lyrics & cross-window offset whenever the shared player changes track.
  useEffect(() => {
    if (mode !== 'lyrics') return undefined;
    const trackId = player?.track_id;
    setLyricOffsetMs(getLyricOffset(trackId));
    const offOffset = subscribeLyricOffset(trackId, setLyricOffsetMs);
    if (!trackId) {
      setLyrics(null);
      return offOffset;
    }
    let alive = true;
    setLoadingLyrics(true);
    api
      .libraryGetLyrics(trackId)
      .then((document) => {
        if (alive) setLyrics(document);
      })
      .catch(() => {
        if (alive) setLyrics(null);
      })
      .finally(() => {
        if (alive) setLoadingLyrics(false);
      });
    return () => {
      alive = false;
      offOffset();
    };
  }, [mode, player?.track_id, lyricsReloadTick]);

  useEffect(() => {
    document.documentElement.dataset.lyricsStyle = settings.style;
  }, [settings.style]);

  const isLocked = settings.locked;
  const isPlaying = player?.status === 'playing';
  const effective = useMemo(() => {
    if (resizeOverride) return { ...settings, ...resizeOverride };
    return settings;
  }, [resizeOverride, settings]);
  const fontPx = clamp(Number(effective.font_px) || 28, 14, 48);
  const style = settings.style || 'glass';
  const linesMode = settings.lines === 'single' ? 'single' : 'double';

  const commitLyricsSettings = async (result: LyricsWindowSettings | void, fallbackPatch?: Partial<LyricsWindowSettings>) => {
    if (isLyricsSettings(result)) {
      setSettings(clampSettings({ ...FALLBACK_SETTINGS, ...result }));
      return;
    }
    if (isDemo) {
      if (fallbackPatch) setSettings((prev) => clampSettings({ ...prev, ...fallbackPatch }));
      return;
    }
    try {
      const fresh = await api.lyricsWindowGetState();
      setSettings(clampSettings({ ...FALLBACK_SETTINGS, ...fresh }));
    } catch {
      if (fallbackPatch) setSettings((prev) => clampSettings({ ...prev, ...fallbackPatch }));
    }
  };

  const runToolbarAction = async (action: () => Promise<void>) => {
    setInlineError(null);
    try {
      await action();
    } catch (error) {
      setInlineError(humanizeError(error));
    }
  };

  const handlePrev = () => runToolbarAction(async () => {
    const next = await api.playerPrevious();
    if (next && typeof next.status === 'string') setPlayer(next);
  });
  const handleNext = () => runToolbarAction(async () => {
    const next = await api.playerNext();
    if (next && typeof next.status === 'string') setPlayer(next);
  });
  const handleToggle = () => runToolbarAction(async () => {
    const next = await api.playerToggle();
    if (next && typeof next.status === 'string') setPlayer(next);
  });
  const handleStyle = (nextStyle: string) => runToolbarAction(async () => {
    setSettings((prev) => ({ ...prev, style: nextStyle }));
    const result = await api.lyricsWindowSetStyle(nextStyle);
    await commitLyricsSettings(result, { style: nextStyle });
  });
  const handleLines = (nextLines: 'single' | 'double') => runToolbarAction(async () => {
    setSettings((prev) => ({ ...prev, lines: nextLines }));
    const result = await api.lyricsWindowSetLines(nextLines);
    await commitLyricsSettings(result, { lines: nextLines });
  });
  const handleAdjustFont = (delta: number) => runToolbarAction(async () => {
    const target = Math.round(clamp(settings.font_px + delta, 14, 48) * 10) / 10;
    setSettings((prev) => ({ ...prev, font_px: target }));
    const result = await api.lyricsWindowAdjustFont(delta);
    await commitLyricsSettings(result, { font_px: target });
  });
  const handleLock = () => runToolbarAction(async () => {
    const result = await api.lyricsWindowSetLocked(true);
    if (isLyricsSettings(result)) setSettings(clampSettings({ ...FALLBACK_SETTINGS, ...result }));
    else if (isDemo) setSettings((prev) => ({ ...prev, locked: true }));
    else {
      try {
        setSettings(clampSettings({ ...FALLBACK_SETTINGS, ...(await api.lyricsWindowGetState()) }));
      } catch {
        setSettings((prev) => ({ ...prev, locked: true }));
      }
    }
  });
  const handleClose = () => runToolbarAction(async () => {
    setClosed(true);
    setSettings((prev) => ({ ...prev, enabled: false }));
    const result = await api.lyricsWindowSetEnabled(false);
    if (isLyricsSettings(result)) setSettings(clampSettings({ ...FALLBACK_SETTINGS, ...result }));
  });
  const handleReopen = () => runToolbarAction(async () => {
    setClosed(false);
    setSettings((prev) => ({ ...prev, enabled: true }));
    const result = await api.lyricsWindowSetEnabled(true);
    if (isLyricsSettings(result)) setSettings(clampSettings({ ...FALLBACK_SETTINGS, ...result }));
  });
  const handleUnlock = async () => {
    if (unlocking) return;
    setUnlocking(true);
    setInlineError(null);
    try {
      const result = await api.lyricsWindowUnlock();
      await commitLyricsSettings(result, { locked: false });
      if (isDemo) setSettings((prev) => ({ ...prev, locked: false }));
    } catch (error) {
      setInlineError(humanizeError(error));
    } finally {
      setUnlocking(false);
    }
  };

  const beginResize = async (event: ReactPointerEvent<HTMLDivElement>, direction: ResizeDirection) => {
    if (isLocked || closed) return;
    event.preventDefault();
    event.stopPropagation();
    const captureTarget = event.currentTarget as HTMLElement;
    try {
      captureTarget.setPointerCapture?.(event.pointerId);
    } catch {
      // Pointer capture is an enhancement; window-level listeners still work without it.
    }

    let nativeWindow: ReturnType<typeof getCurrentWindow> | null = null;
    let startNativeX: number | null = settings.x;
    let startNativeY: number | null = settings.y;
    let logicalOriginX: number | null = null;
    let logicalOriginY: number | null = null;
    if (!isDemo) {
      try {
        nativeWindow = getCurrentWindow();
        const scale = await nativeWindow.scaleFactor();
        const outer = await nativeWindow.outerPosition();
        logicalOriginX = outer.x / scale;
        logicalOriginY = outer.y / scale;
        startNativeX = logicalOriginX;
        startNativeY = logicalOriginY;
      } catch {
        nativeWindow = null;
      }
      if (!nativeWindow) {
        // Capability/API fallback: ask the Rust shell to run the OS resize loop.
        setInlineError(ltx(uiLang, '程序化窗口缩放不可用，已回退到原生拖拽模式', 'Programmatic resize unavailable; fell back to native drag', 'ネイティブリサイズモードに切り替えました'));
        await runToolbarAction(async () => {
          const result = await api.lyricsWindowBeginResize({ direction });
          setResizing(true);
          setResizeDirection(direction);
          let fallbackTimer = 0;
          const clear = () => {
            if (fallbackTimer) {
              window.clearTimeout(fallbackTimer);
              fallbackTimer = 0;
            }
            setResizing(false);
            setResizeDirection(null);
            window.removeEventListener('pointerup', clear);
            window.removeEventListener('mouseup', clear);
            window.removeEventListener('blur', clear);
            void commitLyricsSettings(result);
          };
          window.addEventListener('pointerup', clear);
          window.addEventListener('mouseup', clear);
          window.addEventListener('blur', clear);
          fallbackTimer = window.setTimeout(clear, 30_000);
        });
        return;
      }
    }

    const start = {
      x: event.clientX,
      y: event.clientY,
      width: settings.width,
      height: settings.height,
      fontPx: settings.font_px,
      direction,
      lastWidth: settings.width,
      lastHeight: settings.height,
      lastFontPx: settings.font_px,
      lastX: startNativeX,
      lastY: startNativeY,
      startNativeX,
      startNativeY,
    };
    dragStateRef.current = start;
    setResizing(true);
    setResizeDirection(direction);
    setResizeOverride({ width: start.width, height: start.height, font_px: start.fontPx });

    let nativeFrame = 0;
    const applyNativeFrame = () => {
      nativeFrame = 0;
      const active = dragStateRef.current;
      if (!nativeWindow || !active) return;
      const win = nativeWindow;
      void win.setSize(new LogicalSize(active.lastWidth, active.lastHeight)).catch((error) => {
        setInlineError(humanizeError(error));
      });
      if (
        (active.direction === 'left' || active.direction === 'bottom-left') &&
        active.lastX != null &&
        active.lastY != null
      ) {
        void win.setPosition(new LogicalPosition(active.lastX, active.lastY)).catch((error) => {
          setInlineError(humanizeError(error));
        });
      }
    };

    const scheduleNativeFrame = () => {
      if (!nativeWindow || nativeFrame) return;
      nativeFrame = window.requestAnimationFrame(applyNativeFrame);
    };

    const onMove = (move: PointerEvent) => {
      const active = dragStateRef.current;
      if (!active) return;
      const dx = move.clientX - active.x;
      const dy = move.clientY - active.y;
      let width = active.width;
      let height = active.height;
      if (active.direction === 'left') width = active.width - dx;
      if (active.direction === 'right') width = active.width + dx;
      if (active.direction === 'bottom') height = active.height + dy;
      if (active.direction === 'bottom-left') {
        width = active.width - dx;
        height = active.height + dy;
      }
      if (active.direction === 'bottom-right') {
        width = active.width + dx;
        height = active.height + dy;
      }
      width = clamp(Math.round(width), 320, 1800);
      height = clamp(Math.round(height), 88, 520);
      let scale = 1;
      if (active.direction === 'left' || active.direction === 'right') scale = width / active.width;
      else if (active.direction === 'bottom') scale = height / active.height;
      else scale = Math.sqrt((width / active.width) * (height / active.height));
      // settings.font_px already contains manual A-/A+ offsets; scaling from the
      // drag-start font preserves that offset as the window changes size.
      const nextFont = Math.round(clamp(active.fontPx * scale, 14, 48) * 10) / 10;
      active.lastWidth = width;
      active.lastHeight = height;
      active.lastFontPx = nextFont;
      if (active.direction === 'left' || active.direction === 'bottom-left') {
        const baseX = active.startNativeX ?? logicalOriginX;
        active.lastX = baseX != null ? baseX + (active.width - width) : null;
      } else {
        active.lastX = active.startNativeX;
      }
      active.lastY = active.startNativeY;
      setResizeOverride({ width, height, font_px: nextFont });
      scheduleNativeFrame();
    };

    const cleanup = () => {
      if (nativeFrame) window.cancelAnimationFrame(nativeFrame);
      nativeFrame = 0;
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      window.removeEventListener('pointercancel', onUp);
    };

    const onUp = async () => {
      const active = dragStateRef.current;
      dragStateRef.current = null;
      cleanup();
      if (!active) return;
      try {
        if (!isDemo) {
          if (!nativeWindow) throw new Error('窗口缩放接口不可用');
          const movedHorizontally =
            (direction === 'left' || direction === 'bottom-left') &&
            active.lastX != null &&
            active.startNativeX != null &&
            Math.abs(active.lastX - active.startNativeX) >= 0.5;
          const patch: Partial<LyricsWindowSettings> = {
            width: active.lastWidth,
            height: active.lastHeight,
            font_px: active.lastFontPx,
          };
          if (movedHorizontally && active.lastX != null) {
            patch.x = active.lastX;
            if (active.lastY != null) patch.y = active.lastY;
          }
          applyNativeFrame();
          const saved = await api.settingsUpdate({ lyrics_window: patch });
          if (saved?.lyrics_window) {
            setSettings(clampSettings({ ...FALLBACK_SETTINGS, ...saved.lyrics_window }));
          } else {
            setSettings((prev) => clampSettings({ ...prev, ...patch }));
          }
        } else {
          const result = await api.lyricsWindowBeginResize({
            direction,
            width: active.lastWidth,
            height: active.lastHeight,
            fontPx: active.lastFontPx,
          });
          if (isLyricsSettings(result)) {
            setSettings(clampSettings({ ...FALLBACK_SETTINGS, ...result }));
          } else {
            setSettings((prev) => clampSettings({ ...prev, width: active.lastWidth, height: active.lastHeight, font_px: active.lastFontPx }));
          }
        }
      } catch (error) {
        setInlineError(humanizeError(error));
        try {
          const fresh = await api.lyricsWindowGetState();
          setSettings(clampSettings({ ...FALLBACK_SETTINGS, ...fresh }));
        } catch {
          // Keep the last known geometry.
        }
      } finally {
        setResizeOverride(null);
        setResizing(false);
        setResizeDirection(null);
      }
    };

    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    window.addEventListener('pointercancel', onUp);
  };

  // ── Render: fatal or loading states ──────────────────────────────────────
  const stageClass = cx('lw-stage', isDemo ? 'is-demo' : 'is-native', `is-mode-${mode}`);

  if (!loaded) {
    return (
      <div className={stageClass} data-lyrics-waiting="true">
        {isDemo && <div className="lw-demo-backdrop" aria-hidden="true" />}
        <div className="lw-loading-card">
          <LoaderCircle size={17} className="animate-spin" />
          <span>{ltx(uiLang, '正在连接歌词状态…', 'Connecting to lyrics…', '歌詞状態に接続中…')}</span>
        </div>
      </div>
    );
  }

  if (fatalError) {
    return (
      <div className={stageClass}>
        {isDemo && <div className="lw-demo-backdrop" aria-hidden="true" />}
        <div className="lw-error-card" role="alert">
          <AlertCircle size={20} />
          <div>
            <strong>{mode === 'unlock' ? ltx(uiLang, '无法读取歌词锁定状态', 'Failed to read lock state', 'ロック状態を取得できません') : ltx(uiLang, '桌面歌词暂时未连接', 'Desktop lyrics disconnected', 'デスクトップ歌詞が未接続です')}</strong>
            <p>{fatalError}</p>
          </div>
          <button type="button" onClick={() => window.location.reload()}><RefreshCw size={14} /> {ltx(uiLang, '重试', 'Retry', '再試行')}</button>
        </div>
      </div>
    );
  }

  // ── Render: always-interactive unlock capsule window ─────────────────────
  if (mode === 'unlock') {
    return (
      <div className={stageClass}>
        {isDemo && (
          <>
            <div className="lw-demo-backdrop" aria-hidden="true" />
            <div className="lw-demo-note lw-demo-note--unlock">
              <span>{ltx(uiLang, '解锁胶囊预览', 'Unlock Capsule Preview', 'ロック解除カプセルプレビュー')}</span>
              <p>{ltx(uiLang, '真实应用中这是独立的置顶小窗口；此处模拟它始终可点击，并会与歌词预览页同步锁定状态。', 'In the native app this is an independent always-on-top mini window that stays clickable when lyrics are locked.', '実際のアプリでは独立した最前面ウィンドウとして常にクリック可能です。')}</p>
            </div>
          </>
        )}
        <div className="lw-window-shell lw-unlock-shell">
          <UnlockCapsule locked={isLocked} busy={unlocking} onUnlock={() => void handleUnlock()} demo={isDemo} lang={uiLang} />
        </div>
        {isDemo && !isLocked && (
          <div className="lw-demo-unlock-success">
            <Check size={15} /> {ltx(uiLang, '已解锁 · 返回歌词预览页即可继续悬停工具栏并使用缩放控制', 'Unlocked — hover the lyrics preview to use toolbar and resize handles.', '解除済 — プレビューにホバーしてツールバーとリサイズを利用できます。')}
          </div>
        )}
        {isDemo && inlineError && <div className="lw-inline-error">{inlineError}</div>}
      </div>
    );
  }

  // ── Render: desktop lyrics window ────────────────────────────────────────
  const shellStyle: CSSProperties =
    isDemo
      ? ({ width: `${Math.round(effective.width)}px`, height: `${Math.round(effective.height)}px` } as CSSProperties)
      : {};

  return (
    <div className={stageClass} data-lyrics-style={style}>
      {isDemo && (
        <>
          <div className="lw-demo-backdrop" aria-hidden="true" />
          <div className="lw-demo-note">
            <span>{ltx(uiLang, '桌面歌词预览', 'Desktop Lyrics Preview', 'デスクトップ歌詞プレビュー')} · {(() => { const found = STYLE_OPTIONS.find((item) => item.id === style); return found ? styleLabel(found, uiLang) : style; })()}</span>
            <p>{ltx(uiLang, '把鼠标移到歌词卡片上显示工具栏；拖动左 / 右 / 下边缘或两个底角可缩放，观察尺寸胶囊与自适应字号。', 'Hover to reveal toolbar; drag left / right / bottom edges or corners to resize.', 'ホバーでツールバー表示；左右下の端や角をドラッグしてリサイズできます。')}</p>
          </div>
        </>
      )}
      <div className="lw-window-shell" style={shellStyle}>
        <div
          className={cx(
            'lyrics-window',
            `lw-style-${style}`,
            linesMode === 'single' ? 'is-single' : 'is-double',
            isPlaying && 'is-playing',
            isLocked && 'is-locked',
            closed && 'is-closed',
            resizing && 'is-resizing',
            resizeDirection && `resize-${resizeDirection}`,
          )}
          style={{ fontSize: `${fontPx}px` }}
          data-tauri-drag-region
          data-style={style}
        >
          {style === 'vinyl' && (
            <div className="lw-vinyl-disc" aria-hidden="true" data-tauri-drag-region>
              <span className="lw-vinyl-grooves" />
              <span className="lw-vinyl-label" />
              <span className="lw-vinyl-spindle" />
            </div>
          )}
          {style === 'island' && <span className={cx('lw-island-dot', isPlaying && 'is-live')} aria-hidden="true" data-tauri-drag-region />}
          {style === 'aurora' && (
            <svg className="lw-sonar-decor" viewBox="0 0 780 150" preserveAspectRatio="xMidYMid slice" fill="none" aria-hidden="true">
              <circle cx="676" cy="75" r="56" stroke="#4de2ce" strokeWidth="0.9" opacity="0.28" />
              <circle cx="676" cy="75" r="96" stroke="#74b7ff" strokeWidth="0.8" strokeDasharray="4 8" opacity="0.2" />
              <circle cx="110" cy="128" r="70" stroke="#4de2ce" strokeWidth="0.7" opacity="0.16" />
              <circle cx="676" cy="75" r="3" fill="#b4fff5" opacity="0.7" />
            </svg>
          )}
          {(style === 'glass' || style === 'neon') && (
            <svg className="lw-starline-decor" viewBox="0 0 780 150" preserveAspectRatio="xMidYMid slice" fill="none" aria-hidden="true">
              <polyline
                points="24,116 118,32 288,128 524,26 704,104 762,48"
                stroke={style === 'neon' ? '#ff87c2' : '#72d6ff'}
                strokeWidth="0.85"
                opacity="0.32"
              />
              <path d="M118 22 L119.6 30.4 L128 32 L119.6 33.6 L118 42 L116.4 33.6 L108 32 L116.4 30.4 Z" fill={style === 'neon' ? '#ff87c2' : '#72d6ff'} opacity="0.88" />
              <path d="M524 18 L525.5 24.5 L532 26 L525.5 27.5 L524 34 L522.5 27.5 L516 26 L522.5 24.5 Z" fill={style === 'neon' ? '#b996ff' : '#a98bff'} opacity="0.85" />
              <path d="M704 96 L705.4 102.6 L712 104 L705.4 105.4 L704 112 L702.6 105.4 L696 104 L702.6 102.6 Z" fill="#f4faff" opacity="0.78" />
              <rect x="284" y="124" width="7" height="7" transform="rotate(45 287.5 127.5)" stroke={style === 'neon' ? '#ff87c2' : '#72d6ff'} strokeWidth="0.8" opacity="0.52" />
            </svg>
          )}
          {style === 'gradient' && (
            <div className="lw-gradient-decor" aria-hidden="true" data-tauri-drag-region>
              <i className="orb one" /><i className="orb two" /><span className="gloss" />
            </div>
          )}
          {style === 'glass' && <span className="lw-glass-sheen" aria-hidden="true" data-tauri-drag-region />}

          <div className="lw-content" data-tauri-drag-region>
            <LyricsLinesStage
              lyrics={lyrics}
              loadingLyrics={loadingLyrics}
              player={player}
              linesMode={linesMode}
              active={mode === 'lyrics' && !closed && settings.enabled}
              perfMode={perfMode}
              customFps={customFps}
              lang={uiLang}
              lyricOffsetMs={lyricOffsetMs}
            />
          </div>

          {!isLocked && !closed && (
            <>
              <div className="lw-toolbar" role="toolbar" aria-label={ltx(uiLang, '桌面歌词工具栏', 'Desktop Lyrics Toolbar', 'デスクトップ歌詞ツールバー')}>
                <div className="lw-toolbar-group">
                  <button type="button" className="lw-tb-btn" onClick={() => void handlePrev()} aria-label={ltx(uiLang, '上一首', 'Previous', '前の曲')} title={ltx(uiLang, '上一首', 'Previous', '前の曲')}>
                    <SkipBack size={14} fill="currentColor" />
                  </button>
                  <button type="button" className="lw-tb-btn lw-tb-play" onClick={() => void handleToggle()} aria-label={isPlaying ? ltx(uiLang, '暂停', 'Pause', '一時停止') : ltx(uiLang, '播放', 'Play', '再生')} title={isPlaying ? ltx(uiLang, '暂停', 'Pause', '一時停止') : ltx(uiLang, '播放', 'Play', '再生')}>
                    {isPlaying ? <Pause size={15} fill="currentColor" /> : <Play size={15} fill="currentColor" />}
                  </button>
                  <button type="button" className="lw-tb-btn" onClick={() => void handleNext()} aria-label={ltx(uiLang, '下一首', 'Next', '次の曲')} title={ltx(uiLang, '下一首', 'Next', '次の曲')}>
                    <SkipForward size={14} fill="currentColor" />
                  </button>
                </div>
                <span className="lw-toolbar-sep" />
                <div className="lw-toolbar-styles" role="group" aria-label={ltx(uiLang, '歌词风格', 'Lyrics Style', '歌詞スタイル')}>
                  {STYLE_OPTIONS.map((option) => (
                    <button
                      key={option.id}
                      type="button"
                      className={cx('lw-style-dot', `is-${option.id}`, style === option.id && 'is-active')}
                      onClick={() => void handleStyle(option.id)}
                      aria-label={styleLabel(option, uiLang)}
                      aria-pressed={style === option.id}
                      title={styleLabel(option, uiLang)}
                    />
                  ))}
                </div>
                <span className="lw-toolbar-sep" />
                <div className="lw-toolbar-seg" role="group" aria-label={ltx(uiLang, '显示行数', 'Line Mode', '表示行数')}>
                  <button type="button" className={cx(linesMode === 'single' && 'is-active')} onClick={() => void handleLines('single')} aria-pressed={linesMode === 'single'} title={ltx(uiLang, '单行歌词', 'Single line', '1行表示')}>{ltx(uiLang, '单行', '1L', '1行')}</button>
                  <button type="button" className={cx(linesMode === 'double' && 'is-active')} onClick={() => void handleLines('double')} aria-pressed={linesMode === 'double'} title={ltx(uiLang, '双行歌词', 'Double line', '2行表示')}>{ltx(uiLang, '双行', '2L', '2行')}</button>
                </div>
                <span className="lw-toolbar-sep" />
                <div className="lw-toolbar-group">
                  <button type="button" className="lw-tb-btn lw-tb-font" onClick={() => void handleAdjustFont(-2)} aria-label={ltx(uiLang, '减小字号', 'Smaller font', '文字を小さく')} title={ltx(uiLang, '减小字号', 'Smaller font', '文字を小さく')}>A−</button>
                  <button type="button" className="lw-tb-btn lw-tb-font" onClick={() => void handleAdjustFont(2)} aria-label={ltx(uiLang, '增大字号', 'Larger font', '文字を大きく')} title={ltx(uiLang, '增大字号', 'Larger font', '文字を大きく')}>A+</button>
                </div>
                <span className="lw-toolbar-sep" />
                <div className="lw-toolbar-group">
                  <button type="button" className="lw-tb-btn" onClick={() => void handleLock()} aria-label={ltx(uiLang, '锁定并开启鼠标穿透', 'Lock & click-through', 'ロックしてクリック透過')} title={ltx(uiLang, '锁定并开启鼠标穿透', 'Lock & click-through', 'ロックしてクリック透過')}>
                    <Lock size={14} />
                  </button>
                  <button type="button" className="lw-tb-btn lw-tb-close" onClick={() => void handleClose()} aria-label={ltx(uiLang, '关闭桌面歌词', 'Close desktop lyrics', 'デスクトップ歌詞を閉じる')} title={ltx(uiLang, '关闭桌面歌词', 'Close desktop lyrics', 'デスクトップ歌詞を閉じる')}>
                    <X size={15} />
                  </button>
                </div>
              </div>

              <div className="lw-resize-handle is-left" onPointerDown={(event) => beginResize(event, 'left')} aria-label={ltx(uiLang, '拖动调整歌词窗宽度', 'Drag to resize width', 'ドラッグして幅を調整')} title={ltx(uiLang, '拖动缩放', 'Drag to resize', 'ドラッグでリサイズ')} />
              <div className="lw-resize-handle is-right" onPointerDown={(event) => beginResize(event, 'right')} aria-label={ltx(uiLang, '拖动调整歌词窗宽度', 'Drag to resize width', 'ドラッグして幅を調整')} title={ltx(uiLang, '拖动缩放', 'Drag to resize', 'ドラッグでリサイズ')} />
              <div className="lw-resize-handle is-bottom" onPointerDown={(event) => beginResize(event, 'bottom')} aria-label={ltx(uiLang, '拖动调整歌词窗高度', 'Drag to resize height', 'ドラッグして高さを調整')} title={ltx(uiLang, '拖动缩放', 'Drag to resize', 'ドラッグでリサイズ')} />
              <div className="lw-resize-handle is-bottom-left" onPointerDown={(event) => beginResize(event, 'bottom-left')} aria-label={ltx(uiLang, '拖动调整歌词窗大小', 'Drag to resize window', 'ドラッグしてサイズを調整')} title={ltx(uiLang, '拖动缩放', 'Drag to resize', 'ドラッグでリサイズ')}>
                <span />
              </div>
              <div className="lw-resize-handle is-bottom-right" onPointerDown={(event) => beginResize(event, 'bottom-right')} aria-label={ltx(uiLang, '拖动调整歌词窗大小', 'Drag to resize window', 'ドラッグしてサイズを調整')} title={ltx(uiLang, '拖动缩放', 'Drag to resize', 'ドラッグでリサイズ')}>
                <span />
              </div>
            </>
          )}

          {resizing && (
            <div className="lw-size-capsule" role="status" aria-live="off">
              <span>{Math.round(effective.width)} × {Math.round(effective.height)}</span>
              <i />
              <span>{fontPx.toFixed(1)} px</span>
              <small>{resizeDirection}</small>
            </div>
          )}

          {inlineError && <div className="lw-inline-error" role="alert">{inlineError}</div>}

          {closed && (
            <div className="lw-closed-overlay">
              <div className="lw-closed-card">
                <span className="lw-closed-icon"><X size={18} /></span>
                <div>
                  <strong>{ltx(uiLang, '桌面歌词已收起', 'Desktop lyrics hidden', 'デスクトップ歌詞は非表示')}</strong>
                  <p>{isDemo ? ltx(uiLang, '这只是预览卡片的关闭状态；可以重新展开或回到主窗口再次开启。', 'Preview card closed state. Reopen here or from the main player bar.', 'プレビューを閉じた状態です。ここから再度開けます。') : ltx(uiLang, '可在主窗口底部播放栏的「桌面词」再次开启。', 'Reopen anytime via the Lyrics button in the main player bar.', 'メイン画面の再生バーからいつでも再度開けます。')}</p>
                </div>
                <button type="button" className="sonora-btn is-primary is-xs" onClick={() => void handleReopen()}>{ltx(uiLang, '重新开启', 'Reopen', '再表示')}</button>
              </div>
            </div>
          )}
        </div>
      </div>

      {isDemo && isLocked && (
        <div className="lw-demo-unlock-float">
          <span className="lw-demo-unlock-caption">{ltx(uiLang, '独立解锁胶囊（模拟置顶窗口）', 'Independent Unlock Capsule (simulated overlay)', '独立ロック解除カプセル（擬似オーバーレイ）')}</span>
          <div className="lw-demo-unlock-capsule-wrap">
            <UnlockCapsule locked busy={unlocking} onUnlock={() => void handleUnlock()} demo lang={uiLang} />
          </div>
        </div>
      )}
      {isDemo && isLocked && (
        <div className="lw-lock-hint">
          <Lock size={13} /> {ltx(uiLang, '主歌词窗口已进入鼠标穿透状态，悬停工具栏与缩放手柄全部停用', 'Main lyrics window is click-through; hover toolbar and resize handles are disabled.', 'メイン歌詞ウィンドウはクリック透過中です。')}
        </div>
      )}
    </div>
  );
}
