import { memo, useId, useMemo, useState, useSyncExternalStore } from 'react';
import { api } from '../lib/api';
import { coverVariantFor, paletteFor, paletteStyle } from '../lib/covers';
import { cx } from '../lib/format';

const isWindows = typeof navigator !== 'undefined' && /win/i.test(navigator.userAgent || navigator.platform || '');
const failedKeys = new Set<string>();
const coverRevisions = new Map<string, number>();
let globalCoverRevision = 0;
const coverRevListeners = new Set<() => void>();

function notifyCoverRevListeners(): void {
  for (const listener of coverRevListeners) listener();
}

function subscribeCoverRev(listener: () => void): () => void {
  coverRevListeners.add(listener);
  return () => {
    coverRevListeners.delete(listener);
  };
}

function getCoverRevSnapshot(trackId?: string | null): number {
  if (!trackId) return globalCoverRevision;
  return Math.max(globalCoverRevision, coverRevisions.get(trackId) ?? 0);
}

/**
 * Returns the custom Tauri protocol URL serving cached JPEG artwork bytes
 * directly from Rust without Base64 inflation or JSON IPC overhead.
 */
export function artworkProtocolUrl(trackId: string, maxDim: number, cacheBust?: string): string {
  const encoded = encodeURIComponent(trackId);
  const k = cacheBust ? `&k=${encodeURIComponent(cacheBust)}` : '';
  return isWindows
    ? `http://linxi-art.localhost/track/${encoded}?dim=${maxDim}${k}`
    : `linxi-art://localhost/track/${encoded}?dim=${maxDim}${k}`;
}

/** Clear negative-cache entries and bump revision for a track (or all tracks) after cover update. */
export function invalidateCoverCache(trackId?: string): void {
  if (!trackId) {
    failedKeys.clear();
    globalCoverRevision += 1;
    notifyCoverRevListeners();
    return;
  }
  const prefix = `${trackId}@`;
  for (const key of Array.from(failedKeys)) {
    if (key.startsWith(prefix)) failedKeys.delete(key);
  }
  coverRevisions.set(trackId, (coverRevisions.get(trackId) ?? globalCoverRevision) + 1);
  notifyCoverRevListeners();
}

/** Trim negative-cache set when minimized/hidden. */
export function trimArtworkCache(keep = 12): void {
  if (failedKeys.size > Math.max(keep, 256)) {
    failedKeys.clear();
  }
}

interface CoverProps {
  seed: string | null | undefined;
  trackId?: string | null;
  className?: string;
  title?: string;
  flat?: boolean;
  /** Set true only for large hero views (e.g. ImmersiveLyrics). Default false -> 128px thumbnail. */
  highRes?: boolean;
}

/**
 * Displays embedded album artwork via the zero-IPC `linxi-art://` protocol,
 * letting WebView2's native image cache handle decoding and eviction.
 * Falls back cleanly to a zero-network vector SVG cover.
 */
export const Cover = memo(function Cover({ seed, trackId, className, title, flat = false, highRes = false }: CoverProps) {
  const rawId = useId().replace(/[^a-zA-Z0-9_-]/g, '');
  const key = seed && seed.trim() ? seed : 'sonora';
  const maxDim = highRes ? 360 : 128;
  const rev = useSyncExternalStore(
    subscribeCoverRev,
    () => getCoverRevSnapshot(trackId),
    () => 0,
  );
  const cacheBust = rev > 0 ? `${key}-v${rev}` : (seed && seed.trim() ? seed : undefined);
  const cacheKey = trackId ? `${trackId}@${maxDim}@${key}@${rev}` : '';
  const palette = useMemo(() => paletteFor(key), [key]);
  const variant = useMemo(() => coverVariantFor(key), [key]);
  const style = useMemo(() => paletteStyle(palette), [palette]);
  const [failedKey, setFailedKey] = useState<string>('');
  const [a, b, c, d] = palette.colors;
  const gradBase = `base-${rawId}`;
  const gradLight = `light-${rawId}`;

  const canLoadProtocol = Boolean(trackId && api.runtime === 'tauri' && !failedKeys.has(cacheKey) && failedKey !== cacheKey);
  const artworkUrl = canLoadProtocol && trackId ? artworkProtocolUrl(trackId, maxDim, cacheBust) : null;

  let artwork: JSX.Element;
  switch (palette.kind) {
    case 'sunset':
      artwork = (
        <>
          <circle cx="142" cy="64" r="38" fill={d} opacity=".9" />
          <circle cx="142" cy="64" r="52" fill="none" stroke={d} strokeOpacity=".35" strokeWidth="1" />
          <path d="M0 132 C35 110 58 142 92 126 S150 108 200 134 V200 H0 Z" fill={a} opacity=".78" />
          <path d="M0 154 C40 132 74 164 118 146 S168 138 200 150 V200 H0 Z" fill={b} opacity=".48" />
          <path d="M0 176 C45 166 92 178 140 164 S184 164 200 168 V200 H0 Z" fill={d} opacity=".26" />
          <path d="M28 92 H78 M28 100 H62 M120 138 H174" stroke={palette.ink} strokeOpacity=".55" strokeWidth="1.6" strokeLinecap="round" />
        </>
      );
      break;
    case 'orbit':
      artwork = (
        <>
          <circle cx="100" cy="100" r="68" fill="none" stroke={d} strokeOpacity=".22" strokeWidth="1.2" />
          <ellipse cx="100" cy="100" rx="82" ry="34" fill="none" stroke={d} strokeOpacity=".72" strokeWidth="1.6" transform="rotate(-28 100 100)" />
          <ellipse cx="100" cy="100" rx="64" ry="24" fill="none" stroke={c} strokeOpacity=".5" strokeWidth="1" transform="rotate(34 100 100)" />
          <circle cx="100" cy="100" r="26" fill={a} opacity=".9" />
          <circle cx="157" cy="64" r="9" fill={d} />
          <circle cx="43" cy="144" r="4" fill={c} />
          <circle cx="160" cy="132" r="2.2" fill={d} />
          <circle cx="72" cy="34" r="1.8" fill={d} />
          <circle cx="34" cy="62" r="1.4" fill={d} opacity=".7" />
          <circle cx="124" cy="39" r="1.6" fill={c} />
          <path d="M22 172 C58 148 132 154 180 118" stroke={d} strokeOpacity=".28" strokeWidth="1" fill="none" />
        </>
      );
      break;
    case 'botanical':
      artwork = (
        <>
          <circle cx="150" cy="52" r="26" fill={d} opacity=".72" />
          <path d="M86 190 C96 140 110 96 132 58" fill="none" stroke={d} strokeOpacity=".72" strokeWidth="2" strokeLinecap="round" />
          <ellipse cx="78" cy="122" rx="36" ry="15" fill={a} opacity=".88" transform="rotate(-32 78 122)" />
          <ellipse cx="131" cy="102" rx="34" ry="14" fill={b} opacity=".8" transform="rotate(28 131 102)" />
          <ellipse cx="91" cy="78" rx="29" ry="12" fill={c} opacity=".56" transform="rotate(-40 91 78)" />
          <ellipse cx="148" cy="145" rx="30" ry="12" fill={d} opacity=".34" transform="rotate(32 148 145)" />
          <path d="M22 162 C44 148 58 150 78 160 M24 42 C40 36 56 40 66 52 M160 172 C172 164 182 166 190 174" fill="none" stroke={d} strokeOpacity=".36" strokeWidth="1.2" strokeLinecap="round" />
        </>
      );
      break;
    case 'horizon':
      artwork = (
        <>
          <circle cx="104" cy="72" r="34" fill={d} opacity=".92" />
          <circle cx="104" cy="72" r="48" fill="none" stroke={d} strokeOpacity=".28" strokeWidth="1.2" />
          <path d="M0 150 L36 118 L68 136 L108 98 L150 134 L176 118 L200 136 V200 H0 Z" fill={a} opacity=".85" />
          <path d="M0 164 L44 140 L84 160 L126 136 L168 158 L200 148 V200 H0 Z" fill={d} opacity=".42" />
          <path d="M0 178 C30 168 58 180 92 172 S156 168 200 180 V200 H0 Z" fill={b} opacity=".45" />
          <path d="M24 58 C42 46 58 48 72 54 M136 44 C150 38 164 40 174 48" fill="none" stroke={palette.ink} strokeOpacity=".6" strokeWidth="1.6" strokeLinecap="round" />
        </>
      );
      break;
    case 'amber':
      artwork = (
        <>
          <circle cx="100" cy="158" r="88" fill="none" stroke={d} strokeOpacity=".26" strokeWidth="1.2" />
          <circle cx="100" cy="158" r="62" fill="none" stroke={d} strokeOpacity=".42" strokeWidth="1.4" />
          <circle cx="100" cy="158" r="38" fill={d} opacity=".9" />
          <path d="M32 0 V86 M52 0 V72 M70 0 V93 M92 0 V66 M112 0 V88 M132 0 V72 M152 0 V94 M172 0 V70" stroke={palette.ink} strokeOpacity=".22" strokeWidth="2" />
          <path d="M18 118 H182" stroke={d} strokeOpacity=".44" strokeWidth="1.2" />
          <circle cx="42" cy="44" r="4" fill={b} opacity=".7" />
          <circle cx="166" cy="112" r="2.4" fill={d} />
        </>
      );
      break;
    case 'prism':
      artwork = (
        <>
          <path d="M100 24 L176 170 H24 Z" fill={a} opacity=".58" stroke={d} strokeOpacity=".45" strokeWidth="1.2" />
          <path d="M100 24 L128 170 H72 Z" fill={c} opacity=".6" />
          <path d="M100 24 L176 170" stroke={d} strokeOpacity=".75" strokeWidth="2" />
          <path d="M0 138 L64 94 L74 98 L0 152 Z" fill={d} opacity=".85" />
          <path d="M200 28 L104 164 L113 170 L200 40 Z" fill={d} opacity=".4" />
          <circle cx="42" cy="56" r="18" fill="none" stroke={d} strokeOpacity=".4" strokeWidth="1.2" />
          <circle cx="164" cy="48" r="6" fill={d} opacity=".85" />
          <path d="M26 174 H174" stroke={palette.ink} strokeOpacity=".45" strokeWidth="1.3" />
        </>
      );
      break;
    case 'dusk':
      artwork = (
        <>
          <path d="M126 38 A46 46 0 1 0 166 112 A38 38 0 1 1 126 38 Z" fill={d} opacity=".9" />
          <circle cx="46" cy="46" r="2" fill={d} />
          <circle cx="88" cy="30" r="1.5" fill={d} opacity=".8" />
          <circle cx="170" cy="146" r="2" fill={d} opacity=".75" />
          <path d="M-10 154 C38 130 64 162 112 140 S172 130 214 148 V200 H-10 Z" fill={a} opacity=".85" />
          <path d="M-10 174 C40 158 86 182 134 160 S184 164 214 170 V200 H-10 Z" fill={b} opacity=".45" />
          <path d="M60 92 C72 84 84 84 96 92 M42 106 C50 100 58 100 66 104" fill="none" stroke={palette.ink} strokeOpacity=".55" strokeWidth="1.6" strokeLinecap="round" />
        </>
      );
      break;
    case 'mono':
    default:
      artwork = (
        <>
          <circle cx="138" cy="62" r="40" fill={d} opacity=".9" />
          <circle cx="138" cy="62" r="62" fill="none" stroke={c} strokeOpacity=".46" strokeWidth="1" strokeDasharray="2 7" />
          <path d="M0 156 C48 126 96 158 142 134 S182 134 200 144 V200 H0 Z" fill={a} opacity=".8" />
          <path d="M0 176 C48 166 88 184 132 168 S184 164 200 172 V200 H0 Z" fill={c} opacity=".3" />
          <path d="M24 42 H86 M24 52 H64" stroke={palette.ink} strokeOpacity=".6" strokeWidth="1.6" strokeLinecap="round" />
          <path d="M34 104 L64 84 L94 108" fill="none" stroke={palette.ink} strokeOpacity=".4" strokeWidth="1.4" strokeLinecap="round" strokeLinejoin="round" />
        </>
      );
  }

  return (
    <div
      className={cx('sonora-cover', flat && 'sonora-cover--flat', className)}
      style={style}
      data-variant={variant}
      role="img"
      aria-label={title ? `${title} 封面` : '专辑封面'}
    >
      {artworkUrl ? (
        <img
          src={artworkUrl}
          alt={title ? `${title} 封面` : '专辑封面'}
          className="sonora-cover-img"
          loading="lazy"
          decoding="async"
          onError={() => {
            if (cacheKey) {
              failedKeys.add(cacheKey);
              setFailedKey(cacheKey);
            }
          }}
        />
      ) : (
        <svg viewBox="0 0 200 200" preserveAspectRatio="xMidYMid slice" aria-hidden="true">
          <defs>
            <linearGradient id={gradBase} x1="0" y1="0" x2="1" y2="1">
              <stop offset="0" stopColor={a} />
              <stop offset="0.5" stopColor={b} />
              <stop offset="1" stopColor={c} />
            </linearGradient>
            <radialGradient id={gradLight} cx="0.22" cy="0.12" r="0.8">
              <stop offset="0" stopColor="#ffffff" stopOpacity=".34" />
              <stop offset="0.55" stopColor="#ffffff" stopOpacity="0" />
            </radialGradient>
          </defs>
          <rect width="200" height="200" fill={`url(#${gradBase})`} />
          {artwork}
          <rect width="200" height="200" fill={`url(#${gradLight})`} />
        </svg>
      )}
      {!flat && <span className="cover-sheen" aria-hidden="true" />}
    </div>
  );
});
