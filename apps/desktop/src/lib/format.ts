import type { CloudChannel, OnlineState, ProviderCategory, ProviderSubtype } from '../types';

export function cx(...values: Array<string | false | null | undefined>): string {
  return values.filter(Boolean).join(' ');
}

export function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

export function formatTime(ms: number | null | undefined, forceHours = false): string {
  const safe = Math.max(0, Number.isFinite(ms) ? Number(ms) : 0);
  const totalSeconds = Math.floor(safe / 1000);
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  if (hours > 0 || forceHours) {
    return `${hours > 0 ? String(hours).padStart(2, '0') : '0'}:${String(minutes).padStart(2, '0')}:${String(seconds).padStart(2, '0')}`;
  }
  return `${minutes}:${String(seconds).padStart(2, '0')}`;
}

export function formatTotalDuration(ms: number): string {
  const minutes = Math.round(ms / 60000);
  if (minutes < 60) return `${minutes} 分钟`;
  const h = Math.floor(minutes / 60);
  const m = minutes % 60;
  return m ? `${h} 小时 ${m} 分钟` : `${h} 小时`;
}

export function formatCount(n: number): string {
  if (!Number.isFinite(n)) return '0';
  if (n >= 10000) return `${(n / 10000).toFixed(n >= 100000 ? 0 : 1)} 万`;
  return n.toLocaleString('zh-CN');
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '—';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let value = bytes;
  let idx = 0;
  while (value >= 1024 && idx < units.length - 1) {
    value /= 1024;
    idx += 1;
  }
  return `${value >= 100 || idx === 0 ? value.toFixed(0) : value.toFixed(1)} ${units[idx]}`;
}

export function formatSampleRate(hz: number | null | undefined): string {
  if (!hz) return '—';
  const khz = hz / 1000;
  return `${Number.isInteger(khz) ? khz : khz.toFixed(1)} kHz`;
}

export function formatQuality(codec?: string | null, sampleRate?: number | null, bitDepth?: number | null, bitrate?: number | null): string {
  const codecText = codec ? codec.toUpperCase() : '音频';
  if (sampleRate || bitDepth) {
    const rate = sampleRate ? formatSampleRate(sampleRate) : '';
    return `${codecText}${bitDepth ? ` ${bitDepth}bit` : ''}${rate ? ` / ${rate}` : ''}`;
  }
  if (bitrate) return `${codecText} ${Math.round(bitrate / 1000)} kbps`;
  return codecText;
}

export function formatBitrate(bps?: number | null): string {
  if (!bps) return '—';
  return bps >= 1000000 ? `${(bps / 1000000).toFixed(2)} Mbps` : `${Math.round(bps / 1000)} kbps`;
}

export function formatRelativeTime(timestamp: number | null | undefined): string {
  if (!timestamp) return '尚未';
  const diff = Math.max(0, Date.now() - timestamp);
  const min = Math.floor(diff / 60000);
  if (min < 1) return '刚刚';
  if (min < 60) return `${min} 分钟前`;
  const hours = Math.floor(min / 60);
  if (hours < 24) return `${hours} 小时前`;
  const days = Math.floor(hours / 24);
  if (days < 30) return `${days} 天前`;
  return new Date(timestamp).toLocaleDateString('zh-CN', { month: 'short', day: 'numeric' });
}

export function formatDateTime(timestamp: number | null | undefined): string {
  if (!timestamp) return '尚未同步';
  return new Date(timestamp).toLocaleString('zh-CN', {
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
  });
}

export const CATEGORY_LABEL: Record<ProviderCategory, string> = {
  local: '本地文件',
  nas: '家庭 NAS',
  cloud: '网盘',
};

export const SUBTYPE_LABEL: Record<ProviderSubtype, string> = {
  local: '本地文件',
  smb: 'SMB',
  smb_mounted: 'SMB 挂载',
  webdav_nas: 'WebDAV NAS',
  pan115: '115',
  quark: '夸克',
  tianyi: '天翼',
  pan123: '123',
  mobile_cloud: '移动云盘',
  google_drive: 'Google Drive',
  webdav_cloud: 'WebDAV',
};

export const CLOUD_CHANNEL_ORDER: CloudChannel[] = [
  'pan115',
  'quark',
  'tianyi',
  'pan123',
  'mobile_cloud',
  'google_drive',
  'webdav',
];

export const CLOUD_CHANNEL_LABEL: Record<CloudChannel, string> = {
  pan115: '115',
  quark: '夸克',
  tianyi: '天翼',
  pan123: '123',
  mobile_cloud: '移动云盘',
  google_drive: 'Google Drive',
  webdav: 'WebDAV',
};

export const CLOUD_CHANNEL_SUBTYPE: Record<CloudChannel, ProviderSubtype> = {
  pan115: 'pan115',
  quark: 'quark',
  tianyi: 'tianyi',
  pan123: 'pan123',
  mobile_cloud: 'mobile_cloud',
  google_drive: 'google_drive',
  webdav: 'webdav_cloud',
};

export const CHANNEL_COLORS: Record<CloudChannel, string> = {
  pan115: '#2a7fff',
  quark: '#5c6cff',
  tianyi: '#e94b4b',
  pan123: '#1f9cf0',
  mobile_cloud: '#12a7a0',
  google_drive: '#22a566',
  webdav: '#8a6a4a',
};

export const ONLINE_LABEL: Record<OnlineState, string> = {
  unknown: '待检测',
  online: '在线',
  offline: '离线',
  degraded: '响应缓慢',
  auth_required: '需要授权',
  disabled: '已停用',
};

export function onlineTone(state: OnlineState | string | undefined): 'ok' | 'warn' | 'bad' | 'muted' {
  if (state === 'online') return 'ok';
  if (state === 'degraded' || state === 'auth_required' || state === 'unknown') return 'warn';
  if (state === 'offline') return 'bad';
  return 'muted';
}

export function humanizeError(error: unknown): string {
  if (typeof error === 'string') return error;
  if (error && typeof error === 'object' && 'message' in error) {
    return String((error as { message?: unknown }).message ?? error);
  }
  try {
    return JSON.stringify(error);
  } catch {
    return '发生了未知错误';
  }
}

export function isHiResCandidate(track: { best_codec: string | null; best_sample_rate: number | null; best_bit_depth: number | null }): boolean {
  if (!track.best_codec) return false;
  const codec = track.best_codec.toLowerCase();
  const lossless = codec.includes('flac') || codec.includes('alac') || codec.includes('wav') || codec.includes('pcm') || codec.includes('dsd');
  return lossless && ((track.best_sample_rate ?? 0) > 48000 || (track.best_bit_depth ?? 0) > 16);
}
