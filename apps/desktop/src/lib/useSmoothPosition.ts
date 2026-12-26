import { useEffect, useRef, useState } from 'react';

interface Anchor {
  trackId: string | null;
  posMs: number;
  perfNow: number;
}

/**
 * Smooth monotonic playback clock anchored to backend snapshots.
 * Eliminates discrete IPC stair-stepping and backward jitter from OS audio
 * buffer granularity, keeping progress bars and lyric sweeps smooth while
 * throttling React re-renders to `maxFps` to minimize CPU/GPU overhead.
 */
export function useSmoothPosition(
  trackId: string | null,
  backendPosMs: number,
  durationMs: number,
  isPlaying: boolean,
  active = true,
  maxFps = 30,
): number {
  const anchorRef = useRef<Anchor>({
    trackId,
    posMs: backendPosMs,
    perfNow: typeof performance !== 'undefined' ? performance.now() : 0,
  });
  const lastBackendRef = useRef<{ trackId: string | null; posMs: number }>({
    trackId,
    posMs: backendPosMs,
  });
  const pendingSnapRef = useRef<number | null>(null);
  const [smoothMs, setSmoothMs] = useState(backendPosMs);
  const [pageHidden, setPageHidden] = useState(() =>
    typeof document !== 'undefined' ? document.hidden : false,
  );
  const maxDur = durationMs > 0 ? durationMs : Number.POSITIVE_INFINITY;
  const clampedBackend = Math.min(maxDur, Math.max(0, backendPosMs));

  // Synchronously snap on track changes or explicit seeks so the bar never
  // flashes back to the previous position for even a single frame.
  let snappedNow = false;
  if (
    lastBackendRef.current.trackId !== trackId ||
    (backendPosMs !== lastBackendRef.current.posMs && Math.abs(clampedBackend - smoothMs) > 450)
  ) {
    const now = typeof performance !== 'undefined' ? performance.now() : 0;
    anchorRef.current = { trackId, posMs: clampedBackend, perfNow: now };
    lastBackendRef.current = { trackId, posMs: backendPosMs };
    pendingSnapRef.current = clampedBackend;
    snappedNow = true;
  }

  // Pause rAF loop completely when minimized / hidden to slash background CPU usage.
  useEffect(() => {
    if (typeof document === 'undefined') return undefined;
    const applyHidden = (hidden: boolean) => {
      setPageHidden(hidden);
      if (!hidden && isPlaying) {
        const a = anchorRef.current;
        const now = performance.now();
        const next = Math.min(maxDur, Math.max(0, a.posMs + (now - a.perfNow)));
        setSmoothMs(next);
      }
    };
    const onVis = () => applyHidden(document.hidden);
    const onCustomVis = (event: Event) => {
      const hidden = Boolean((event as CustomEvent<{ hidden?: boolean }>).detail?.hidden);
      applyHidden(hidden);
    };
    document.addEventListener('visibilitychange', onVis);
    window.addEventListener('linxi:visibility', onCustomVis);
    return () => {
      document.removeEventListener('visibilitychange', onVis);
      window.removeEventListener('linxi:visibility', onCustomVis);
    };
  }, [isPlaying, maxDur]);

  // Sync anchor whenever backend snapshot changes.
  useEffect(() => {
    const now = performance.now();
    const cur = anchorRef.current;
    lastBackendRef.current = { trackId, posMs: backendPosMs };
    if (pendingSnapRef.current !== null) {
      pendingSnapRef.current = null;
      anchorRef.current = { trackId, posMs: clampedBackend, perfNow: now };
      setSmoothMs(clampedBackend);
      return;
    }
    if (cur.trackId !== trackId || !isPlaying) {
      anchorRef.current = { trackId, posMs: clampedBackend, perfNow: now };
      setSmoothMs(clampedBackend);
      return;
    }
    const predicted = cur.posMs + (now - cur.perfNow);
    const drift = clampedBackend - predicted;
    // Ignore tiny backward/forward WASAPI buffer jitter (< 450 ms) so the bar
    // and lyrics never wobble; snap cleanly on real seeks or stalls.
    if (Math.abs(drift) > 450) {
      anchorRef.current = { trackId, posMs: clampedBackend, perfNow: now };
      setSmoothMs(clampedBackend);
    } else if (drift > 40) {
      // Gently pull forward if slightly behind backend clock.
      anchorRef.current = { trackId, posMs: predicted + drift * 0.35, perfNow: now };
    } else if (drift < -60) {
      // Gently damp negative drift without jumping the displayed position backward.
      anchorRef.current = { trackId, posMs: Math.max(0, predicted + drift * 0.25), perfNow: now };
    }
  }, [trackId, backendPosMs, clampedBackend, isPlaying]);

  // Smooth rAF loop only while actively playing, visible and not minimized, throttled to maxFps.
  useEffect(() => {
    if (!isPlaying || !active || pageHidden || !trackId) return undefined;
    const minIntervalMs = maxFps > 0 && maxFps < 240 ? Math.max(0, 1000 / maxFps - 0.5) : 0;
    let lastEmit = 0;
    let rafId = 0;
    const tick = (now: number) => {
      if (minIntervalMs === 0 || now - lastEmit >= minIntervalMs) {
        lastEmit = now;
        const a = anchorRef.current;
        const next = Math.min(maxDur, Math.max(0, a.posMs + (now - a.perfNow)));
        setSmoothMs((prev) => (Math.abs(next - prev) >= 1 ? next : prev));
      }
      rafId = window.requestAnimationFrame(tick);
    };
    rafId = window.requestAnimationFrame(tick);
    return () => {
      if (rafId) window.cancelAnimationFrame(rafId);
    };
  }, [isPlaying, active, pageHidden, trackId, maxDur, maxFps]);

  const awaitingSnapCommit =
    pendingSnapRef.current !== null && Math.abs(pendingSnapRef.current - smoothMs) > 1;
  return snappedNow || awaitingSnapCommit ? clampedBackend : smoothMs;
}
