const KEY_PREFIX = 'linxi.lyricOffset.';
const EVENT_NAME = 'linxi:lyric-offset';

export const LYRIC_OFFSET_MIN_MS = -10_000;
export const LYRIC_OFFSET_MAX_MS = 10_000;
export const LYRIC_OFFSET_STEP_MS = 500;

function clampOffset(ms: number): number {
  if (!Number.isFinite(ms)) return 0;
  const rounded = Math.round(ms / 100) * 100;
  return Math.max(LYRIC_OFFSET_MIN_MS, Math.min(LYRIC_OFFSET_MAX_MS, rounded));
}

export function getLyricOffset(trackId: string | null | undefined): number {
  if (!trackId || typeof window === 'undefined') return 0;
  try {
    const raw = window.localStorage.getItem(`${KEY_PREFIX}${trackId}`);
    if (!raw) return 0;
    return clampOffset(Number(raw));
  } catch {
    return 0;
  }
}

export function setLyricOffset(trackId: string | null | undefined, offsetMs: number): number {
  const next = clampOffset(offsetMs);
  if (!trackId || typeof window === 'undefined') return next;
  const storageKey = `${KEY_PREFIX}${trackId}`;
  try {
    if (next === 0) window.localStorage.removeItem(storageKey);
    else window.localStorage.setItem(storageKey, String(next));
  } catch {
    // Ignore storage quota or private-mode errors cleanly.
  }
  window.dispatchEvent(new CustomEvent(EVENT_NAME, { detail: { trackId, offsetMs: next } }));
  return next;
}

export function subscribeLyricOffset(
  trackId: string | null | undefined,
  callback: (offsetMs: number) => void,
): () => void {
  if (!trackId || typeof window === 'undefined') return () => undefined;
  const storageKey = `${KEY_PREFIX}${trackId}`;
  const onLocal = (event: Event) => {
    const detail = (event as CustomEvent<{ trackId?: string; offsetMs?: number }>).detail;
    if (detail?.trackId === trackId && typeof detail.offsetMs === 'number') {
      callback(clampOffset(detail.offsetMs));
    }
  };
  const onStorage = (event: StorageEvent) => {
    if (event.key === storageKey) {
      callback(event.newValue ? clampOffset(Number(event.newValue)) : 0);
    }
  };
  window.addEventListener(EVENT_NAME, onLocal);
  window.addEventListener('storage', onStorage);
  return () => {
    window.removeEventListener(EVENT_NAME, onLocal);
    window.removeEventListener('storage', onStorage);
  };
}

export function formatLyricOffset(offsetMs: number): string {
  const sec = offsetMs / 1000;
  if (Math.abs(sec) < 0.05) return '0.0s';
  return `${sec > 0 ? '+' : ''}${sec.toFixed(1)}s`;
}
