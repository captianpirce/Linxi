import { api } from './api';
import { artworkProtocolUrl } from '../components/Cover';
import { hexToRgb, mixHex } from './theme';

const MAX_CACHE_ENTRIES = 48;
const paletteCache = new Map<string, [string, string, string, string] | null>();

function remember(key: string, value: [string, string, string, string] | null) {
  if (paletteCache.has(key)) paletteCache.delete(key);
  paletteCache.set(key, value);
  while (paletteCache.size > MAX_CACHE_ENTRIES) {
    const oldest = paletteCache.keys().next().value;
    if (oldest === undefined) break;
    paletteCache.delete(oldest);
  }
}

function rgbToHex(r: number, g: number, b: number): string {
  const clampByte = (v: number) => Math.max(0, Math.min(255, Math.round(v)));
  return `#${clampByte(r).toString(16).padStart(2, '0')}${clampByte(g).toString(16).padStart(2, '0')}${clampByte(b).toString(16).padStart(2, '0')}`;
}

function rgbToHsl(r: number, g: number, b: number): [number, number, number] {
  const rn = r / 255;
  const gn = g / 255;
  const bn = b / 255;
  const max = Math.max(rn, gn, bn);
  const min = Math.min(rn, gn, bn);
  const l = (max + min) / 2;
  if (max === min) return [0, 0, l];
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  let h = 0;
  if (max === rn) h = (gn - bn) / d + (gn < bn ? 6 : 0);
  else if (max === gn) h = (bn - rn) / d + 2;
  else h = (rn - gn) / d + 4;
  return [h * 60, s, l];
}

function hueDistance(a: number, b: number): number {
  const d = Math.abs(a - b);
  return Math.min(d, 360 - d);
}

/** Remove cached palette entries for `trackId` (or all tracks) after scraping a new cover. */
export function invalidateCoverPalette(trackId?: string): void {
  if (!trackId) {
    paletteCache.clear();
    return;
  }
  const prefix = `${trackId}@`;
  paletteCache.delete(trackId);
  for (const key of Array.from(paletteCache.keys())) {
    if (key.startsWith(prefix)) paletteCache.delete(key);
  }
}

/**
 * Extracts a 4-color harmonious palette `[primary, secondary, highlight, deep]`
 * from a track's embedded cover artwork. Uses a tiny offscreen 24x24 canvas and
 * an LRU cache; returns `null` in demo mode or when artwork is unavailable.
 */
export async function extractCoverPalette(
  trackId: string,
  cacheBust?: string,
): Promise<[string, string, string, string] | null> {
  if (!trackId || api.runtime !== 'tauri') return null;
  const cacheKey = cacheBust ? `${trackId}@${cacheBust}` : trackId;
  if (paletteCache.has(cacheKey)) return paletteCache.get(cacheKey) ?? null;

  try {
    const loadImg = (src: string, crossOrigin = false) =>
      new Promise<HTMLImageElement>((resolve, reject) => {
        const el = new Image();
        el.decoding = 'async';
        if (crossOrigin) el.crossOrigin = 'anonymous';
        el.onload = () => resolve(el);
        el.onerror = () => reject(new Error('artwork decode failed'));
        el.src = src;
      });

    let img: HTMLImageElement;
    try {
      img = await loadImg(artworkProtocolUrl(trackId, 64, cacheBust), true);
    } catch {
      const dataUrl = await api.libraryGetArtwork(trackId, 64);
      if (!dataUrl || !dataUrl.startsWith('data:image/')) {
        remember(cacheKey, null);
        return null;
      }
      img = await loadImg(dataUrl, false);
    }

    const size = 24;
    const canvas = document.createElement('canvas');
    canvas.width = size;
    canvas.height = size;
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    if (!ctx) {
      remember(cacheKey, null);
      return null;
    }
    ctx.drawImage(img, 0, 0, size, size);
    const pixels = ctx.getImageData(0, 0, size, size).data;

    interface Bucket {
      r: number;
      g: number;
      b: number;
      hue: number;
      weight: number;
      score: number;
      count: number;
    }
    const buckets = new Map<number, Bucket>();
    let avgR = 0;
    let avgG = 0;
    let avgB = 0;
    let avgCount = 0;

    for (let i = 0; i < pixels.length; i += 4) {
      const a = pixels[i + 3];
      if (a < 180) continue;
      const r = pixels[i];
      const g = pixels[i + 1];
      const b = pixels[i + 2];
      avgR += r;
      avgG += g;
      avgB += b;
      avgCount += 1;

      const [h, s, l] = rgbToHsl(r, g, b);
      // Skip near-black and near-white noise when ranking vibrant swatches.
      if (l < 0.1 || l > 0.92) continue;
      const lumScore = 1 - Math.abs(l - 0.52) * 1.45;
      const score = Math.max(0.05, s * 1.7 + lumScore * 0.65);
      const bin = Math.floor(h / 15) * 15;
      const prev = buckets.get(bin);
      if (prev) {
        prev.r += r * score;
        prev.g += g * score;
        prev.b += b * score;
        prev.weight += score;
        prev.score += score;
        prev.count += 1;
      } else {
        buckets.set(bin, { r: r * score, g: g * score, b: b * score, hue: h, weight: score, score, count: 1 });
      }
    }

    if (avgCount === 0) {
      remember(trackId, null);
      return null;
    }

    const sorted = Array.from(buckets.values()).sort((a, b) => b.score - a.score);
    let primaryHex: string;
    let primaryHue = 210;
    if (sorted.length > 0) {
      const top = sorted[0];
      primaryHex = rgbToHex(top.r / top.weight, top.g / top.weight, top.b / top.weight);
      primaryHue = top.hue;
    } else {
      primaryHex = rgbToHex(avgR / avgCount, avgG / avgCount, avgB / avgCount);
      primaryHue = rgbToHsl(avgR / avgCount, avgG / avgCount, avgB / avgCount)[0];
    }

    const secondaryBucket = sorted.find((b) => hueDistance(b.hue, primaryHue) >= 38);
    const secondaryHex = secondaryBucket
      ? rgbToHex(secondaryBucket.r / secondaryBucket.weight, secondaryBucket.g / secondaryBucket.weight, secondaryBucket.b / secondaryBucket.weight)
      : mixHex(primaryHex, '#8a7dff', 0.42);

    const [pr, pg, pb] = hexToRgb(primaryHex);
    const highlightHex = mixHex(rgbToHex(pr, pg, pb), '#f4f7ff', 0.42);
    const deepHex = mixHex(secondaryHex, '#090d1a', 0.52);

    const result: [string, string, string, string] = [primaryHex, secondaryHex, highlightHex, deepHex];
    remember(trackId, result);
    return result;
  } catch {
    remember(trackId, null);
    return null;
  }
}
