import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Activity,
  ArrowRight,
  AudioLines,
  Check,
  CheckCircle2,
  ChevronRight,
  CircleAlert,
  Cloud,
  CloudCog,
  DatabaseBackup,
  Eye,
  EyeOff,
  FilePlus2,
  FolderOpen,
  FolderSearch,
  FolderSync,
  HardDrive,
  Info,
  KeyRound,
  Layers3,
  LayoutGrid,
  List,
  Lock,
  Minus,
  Moon,
  MonitorSpeaker,
  MicVocal,
  Music2,
  Palette,
  Pencil,
  Play,
  Plus,
  Radio,
  Radar,
  RefreshCw,
  Server,
  Settings2,
  ShieldCheck,
  Sparkles,
  Sun,
  Trash2,
  UploadCloud,
  Waves,
  Wifi,
  Zap,
  type LucideIcon,
} from 'lucide-react';
import { api } from '../../lib/api';
import { invoke } from '@tauri-apps/api/core';
import { useAppStore } from '../../store/useAppStore';
import { useI18n } from '../../lib/i18n';
import type {
  CloudChannel,
  DspSettings,
  ImportedFontInfo,
  LyricsWindowStyle,
  ProviderCategory,
  ProviderConfig,
  ProviderSubtype,
  RemoteDirEntry,
  ScanRequest,
  SettingsSection,
  ScraperConfig,
  SyncSettings,
} from '../../types';
import {
  ACCENT_PRESETS,
  THEME_SKINS,
  accentColorFor,
  accentPresetText,
  getThemeSkinDef,
  normalizeHex,
} from '../../lib/theme';
import {
  CATEGORY_LABEL,
  CHANNEL_COLORS,
  CLOUD_CHANNEL_LABEL,
  CLOUD_CHANNEL_ORDER,
  CLOUD_CHANNEL_SUBTYPE,
  ONLINE_LABEL,
  SUBTYPE_LABEL,
  cx,
  formatDateTime,
  formatRelativeTime,
  onlineTone,
} from '../../lib/format';
import { Segmented, Toggle } from '../ui';
import { Cover } from '../Cover';

export const NAV_ITEMS: Array<{ id: SettingsSection; label: string; sub: string; icon: LucideIcon }> = [
  { id: 'appearance', label: '外观与主题', sub: '主题、强调色、语言', icon: Palette },
  { id: 'lyrics', label: '桌面歌词', sub: '七种风格与字体导入', icon: MicVocal },
  { id: 'dsp', label: '调音与音效', sub: '杜比空间、10段EQ、导入', icon: Waves },
  { id: 'scraper', label: '元数据刮削', sub: 'QQ 音乐、网易云、写回', icon: Sparkles },
  { id: 'providers', label: '音源与网盘', sub: '本地、NAS、统一云端', icon: Layers3 },
  { id: 'scan-sync', label: '扫描与同步', sub: '索引与 WebDAV', icon: Radar },
  { id: 'playback', label: '播放与内核', sub: 'ReplayGain、虚拟频谱', icon: Activity },
];

export function MicGlyph({ size = 18 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <rect x="9" y="2" width="6" height="12" rx="3" />
      <path d="M5 10a7 7 0 0 0 14 0M12 17v4M8 21h8" />
    </svg>
  );
}

export function AlignGlyph() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
      <path d="M4 7h16M4 12h16M4 17h10" />
    </svg>
  );
}

export const LYRICS_STYLES: Array<{ id: LyricsWindowStyle; name: string; en: string; desc: string }> = [
  { id: 'glass', name: '流光玻璃', en: 'Glass', desc: '通透毛玻璃与细腻高光' },
  { id: 'aurora', name: '极光幕布', en: 'Aurora', desc: '流动的极光渐变与柔光' },
  { id: 'pure', name: '纯白纸页', en: 'Pure', desc: '干净克制的黑白排版' },
  { id: 'neon', name: '霓虹夜色', en: 'Neon', desc: '高饱和霓虹描边与辉光' },
  { id: 'vinyl', name: '黑胶唱片', en: 'Vinyl', desc: '暖调木质与旋转黑胶' },
  { id: 'island', name: '灵动岛', en: 'Island', desc: '紧凑黑色胶囊与呼吸光点' },
  { id: 'gradient', name: '渐变海报', en: 'Gradient', desc: '跟随封面配色的海报感' },
];

export function SettingsCard({
  id,
  icon: Icon,
  title,
  description,
  aside,
  children,
}: {
  id?: string;
  icon: LucideIcon;
  title: string;
  description?: string;
  aside?: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <section id={id} className="settings-card settings-section">
      <header className="settings-card-head">
        <div className="settings-card-title-wrap">
          <span className="settings-card-icon"><Icon size={19} /></span>
          <div>
            <h3>{title}</h3>
            {description && <p>{description}</p>}
          </div>
        </div>
        {aside}
      </header>
      <div className="settings-card-body">{children}</div>
    </section>
  );
}

export function SwitchRow({
  title,
  description,
  checked,
  onChange,
  disabled,
  icon: Icon,
}: {
  title: string;
  description?: string;
  checked: boolean;
  onChange: (next: boolean) => void;
  disabled?: boolean;
  icon?: LucideIcon;
}) {
  return (
    <div className={cx('settings-switch-row', disabled && 'is-disabled')}>
      {Icon && <span className="settings-switch-icon"><Icon size={17} /></span>}
      <div className="min-w-0 flex-1">
        <strong>{title}</strong>
        {description && <p>{description}</p>}
      </div>
      <Toggle checked={checked} onChange={onChange} disabled={disabled} label={title} />
    </div>
  );
}

// ── Appearance ─────────────────────────────────────────────────────────────

