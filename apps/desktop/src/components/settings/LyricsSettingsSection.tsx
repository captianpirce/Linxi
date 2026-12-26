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

import { AlignGlyph, LYRICS_STYLES, MicGlyph, SettingsCard, SwitchRow } from './shared';

function LyricsStylePreview({ style }: { style: LyricsWindowStyle }) {
  return (
    <div className={`lw-mini lw-mini--${style}`} aria-hidden="true">
      {(style === 'glass' || style === 'neon') && (
        <svg className="lw-mini-svg" viewBox="0 0 180 56" fill="none">
          <polyline points="12,38 56,16 112,32 168,14" stroke={style === 'neon' ? '#ff87c2' : '#72d6ff'} strokeWidth="0.9" opacity="0.52" />
          <path d="M56 10 L57.4 14.6 L62 16 L57.4 17.4 L56 22 L54.6 17.4 L50 16 L54.6 14.6 Z" fill={style === 'neon' ? '#ff87c2' : '#72d6ff'} />
          <path d="M150 36 L151.1 39.9 L155 41 L151.1 42.1 L150 46 L148.9 42.1 L145 41 L148.9 39.9 Z" fill={style === 'neon' ? '#b996ff' : '#a98bff'} opacity="0.85" />
        </svg>
      )}
      {style === 'aurora' && (
        <svg className="lw-mini-svg" viewBox="0 0 180 56" fill="none">
          <circle cx="150" cy="28" r="24" stroke="#4de2ce" strokeWidth="0.9" opacity="0.34" />
          <circle cx="150" cy="28" r="38" stroke="#74b7ff" strokeWidth="0.7" strokeDasharray="3 6" opacity="0.24" />
        </svg>
      )}
      {style === 'vinyl' && <i className="lw-mini-vinyl" />}
      {style === 'island' && <i className="lw-mini-island-dot" />}
      {style === 'gradient' && <><i className="lw-mini-shape one" /><i className="lw-mini-shape two" /></>}
      <span className="lw-mini-text">{style === 'island' ? '晚风把黄昏写成诗' : style === 'pure' ? '月光落在旧唱片上' : style === 'vinyl' ? '墨染千山听晚钟' : '这一刻，只听这一首'}</span>
      {style === 'pure' && <i className="lw-mini-pure-bar" />}
    </div>
  );
}

export function LyricsSettingsSection() {
  const { tx } = useI18n();
  const settings = useAppStore((state) => state.settings);
  const settingsUpdate = useAppStore((state) => state.settingsUpdate);
  const settingsPreview = useAppStore((state) => state.settingsPreview);
  const pushToast = useAppStore((state) => state.pushToast);
  const lyricsWindow = useAppStore((state) => state.lyricsWindow);
  const updateLyricsWindow = useAppStore((state) => state.updateLyricsWindow);
  const runtime = useAppStore((state) => state.runtime);
  const fontPx = Math.round(lyricsWindow.font_px * 10) / 10;
  const basePath = typeof window !== 'undefined' ? `${window.location.pathname}${window.location.search}` : '';
  const [importedFonts, setImportedFonts] = useState<ImportedFontInfo[]>([]);
  const fontInputRef = useRef<HTMLInputElement>(null);
  const fontKeyboardAdjusting = useRef(false);
  const fontCommitTimer = useRef<number | null>(null);
  const cancelFontCommit = () => {
    if (fontCommitTimer.current !== null) {
      window.clearTimeout(fontCommitTimer.current);
      fontCommitTimer.current = null;
    }
  };
  const commitFont = (value: number) => {
    cancelFontCommit();
    void settingsUpdate({ lyrics_window: { font_px: value } });
  };
  const scheduleFontCommit = (value: number) => {
    cancelFontCommit();
    fontCommitTimer.current = window.setTimeout(() => {
      fontCommitTimer.current = null;
      void settingsUpdate({ lyrics_window: { font_px: value } });
    }, 150);
  };
  const previewFont = (value: number, keyboardActive: boolean) => {
    void settingsPreview({ lyrics_window: { font_px: value } });
    if (keyboardActive) scheduleFontCommit(value);
  };

  useEffect(() => {
    void api.fontsList().then(setImportedFonts).catch(() => {});
    return cancelFontCommit;
  }, []);

  const currentFontValue = settings.appearance.lyrics_font_path
    ? `file:${settings.appearance.lyrics_font_path}`
    : `sys:${settings.appearance.lyrics_font_family || 'Microsoft YaHei UI'}`;

  const onSelectFont = (val: string) => {
    if (val.startsWith('file:')) {
      const path = val.slice(5);
      const found = importedFonts.find((f) => f.path === path);
      void settingsUpdate({
        appearance: { lyrics_font_family: found?.name ?? 'Custom Font', lyrics_font_path: path },
      });
    } else {
      void settingsUpdate({
        appearance: { lyrics_font_family: val.slice(4), lyrics_font_path: null },
      });
    }
  };

  const onImportFont = async (event: React.ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    event.target.value = '';
    if (!file) return;
    try {
      const buf = new Uint8Array(await file.arrayBuffer());
      let binary = '';
      for (let i = 0; i < buf.length; i += 0x8000) {
        binary += String.fromCharCode(...buf.subarray(i, i + 0x8000));
      }
      const b64 = btoa(binary);
      const saved = await api.fontsImport(file.name, b64);
      setImportedFonts((prev) => [...prev.filter((x) => x.path !== saved.path), saved]);
      await settingsUpdate({
        appearance: { lyrics_font_family: saved.name, lyrics_font_path: saved.path },
      });
      pushToast(
        'success',
        tx('字体已导入', 'Font Imported', 'フォントを読み込みました'),
        tx(`已应用「${saved.name}」到沉浸歌词与桌面歌词`, `Applied "${saved.name}" to immersive and desktop lyrics`, `「${saved.name}」を没入・デスクトップ歌詞に適用しました`),
      );
    } catch (err) {
      pushToast('error', tx('导入字体失败', 'Failed to import font', 'フォントの読込に失敗しました'), err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <SettingsCard
      id="settings-lyrics"
      icon={MicVocal}
      title={tx('桌面歌词', 'Desktop Lyrics', 'デスクトップ歌詞')}
      description={tx('独立的透明歌词窗口，可悬浮在桌面和其他应用之上。', 'Independent transparent lyrics window floating above apps.', '他のアプリの上に表示できる透過歌詞ウィンドウ。')}
      aside={
        <div className="settings-inline-aside">
          {runtime === 'demo' && (
            <a className="sonora-btn is-soft is-xs" href={`${basePath}#/lyrics`} target="_blank" rel="noreferrer">
              <Eye size={14} /> {tx('预览歌词窗', 'Preview', 'プレビュー')}
            </a>
          )}
          <span className={cx('status-badge', lyricsWindow.enabled ? 'tone-ok' : 'tone-muted')}>
            <span className={cx('status-dot', lyricsWindow.enabled ? 'is-green' : 'is-gray')} />
            {lyricsWindow.enabled ? tx('已开启', 'Enabled', '有効') : tx('未开启', 'Off', 'オフ')}
          </span>
        </div>
      }
    >
      <SwitchRow
        icon={MonitorSpeaker}
        title={tx('启用桌面歌词窗口', 'Enable Desktop Lyrics', 'デスクトップ歌詞を有効化')}
        description={tx('开启后歌词窗口会同步当前播放状态；也可以从底部播放栏的「桌面词」快速开关。', 'Syncs live playback even when the main window is minimized to tray.', 'メイン画面を最小化しても滑らかに同期します。')}
        checked={lyricsWindow.enabled}
        onChange={(next) => void updateLyricsWindow({ enabled: next })}
      />
      {runtime === 'demo' && (
        <div className="settings-demo-tip">
          <Info size={15} />
          <span>{tx('浏览器演示中，用「预览歌词窗」打开独立页面体验悬停工具栏与拖拽缩放；', 'Use Preview to test the floating window in demo mode; ', 'デモモードではプレビューから操作を試せます；')}<a href={`${basePath}#/lyrics-unlock`} target="_blank" rel="noreferrer">{tx('解锁胶囊预览', 'Unlock pill preview', 'ロック解除プレビュー')}</a>。</span>
        </div>
      )}

      <div className="settings-subsection">
        <div className="settings-sub-head"><h4>{tx('歌词风格', 'Lyrics Style', '歌詞スタイル')}</h4><span>{tx('七种完整视觉主题，实时同步到桌面歌词窗', '7 complete themes synced live', '7種のスタイルを即時反映')}</span></div>
        <div className="lyrics-style-grid">
          {LYRICS_STYLES.map((style) => {
            const active = lyricsWindow.style === style.id;
            const styleNames: Record<string, string> = {
              glass: tx('✦ 星轨晶镜', '✦ Starline Glass', '✦ 星軌クリスタル'),
              aurora: tx('◌ 深海微光', '◌ Abyssal Glow', '◌ 深海の微光'),
              pure: tx('◻ 极简白纸', '◻ Swiss Paper', '◻ 白紙ミニマル'),
              neon: tx('❀ 星樱幻梦', '❀ Sakura Orbit', '❀ 星桜ドリーム'),
              vinyl: tx('❖ 墨韵黑胶', '❖ Ink Vinyl', '❖ 墨韻レコード'),
              island: tx('◈ 反重力胶囊', '◈ Prism Pill', '◈ プリズムピル'),
              gradient: tx('✧ 棱镜流光', '✧ Prism Light', '✧ プリズム光'),
            };
            const styleDescs: Record<string, string> = {
              glass: tx('深空星轨细线、四角准星与四芒星芒', 'Deep indigo crystal, reticle ticks & 4-point stars', '星線と四芒星のクリスタル枠'),
              aurora: tx('幽蓝深潜与同心声呐涟漪', 'Midnight teal with soft sonar ripple arcs', '深海の青とソナー波紋'),
              pure: tx('暖白纸面、锐利边框与朱红细线', 'Warm ivory paper with crisp vermilion rule', '暖白の紙面と朱の細線'),
              neon: tx('暮紫星纱、绯樱折线与花影星点', 'Twilight plum with sakura starlines', '暮紫と桜色の星線'),
              vinyl: tx('玄纸暖金宋体排版与旋转黑胶', 'Obsidian xuan-paper, serif type & mini disc', '玄紙と明朝体・黒盤'),
              island: tx('紧凑悬浮胶囊与菱形呼吸星标', 'Compact floating pill & diamond indicator', '浮遊ピルと菱形サイン'),
              gradient: tx('珠白蓝紫棱镜折射与清透高光', 'Pearl-sapphire-lavender crystal sheen', 'パールと青紫のプリズム光'),
            };
            return (
              <button
                key={style.id}
                type="button"
                className={cx('lyrics-style-card', active && 'is-active')}
                onClick={() => void updateLyricsWindow({ style: style.id })}
                aria-pressed={active}
              >
                <LyricsStylePreview style={style.id} />
                <span className="lyrics-style-meta">
                  <span>
                    <strong>{styleNames[style.id] ?? style.name}</strong>
                    <small>{style.en}</small>
                  </span>
                  {active && <span className="settings-picked"><Check size={13} /></span>}
                </span>
                <span className="lyrics-style-desc">{styleDescs[style.id] ?? style.desc}</span>
              </button>
            );
          })}
        </div>
      </div>

      <div className="settings-two-col">
        <div className="settings-subsection">
          <div className="settings-sub-head"><h4>{tx('显示行数', 'Line Count', '表示行数')}</h4><span>{tx('单行更简洁，双行有上下文', 'Single is minimal; double shows next line', '1行はすっきり、2行は次行を表示')}</span></div>
          <Segmented
            value={lyricsWindow.lines === 'single' ? 'single' : 'double'}
            onChange={(value) => void updateLyricsWindow({ lines: value })}
            options={[
              { value: 'single', label: tx('单行', 'Single', '1行'), icon: <Minus size={15} /> },
              { value: 'double', label: tx('双行', 'Double', '2行'), icon: <AlignGlyph /> },
            ]}
            ariaLabel={tx('桌面歌词显示行数', 'Lyrics line count', '歌詞表示行数')}
          />
        </div>
        <div className="settings-subsection">
          <div className="settings-sub-head"><h4>{tx('字体大小', 'Font Size', '文字サイズ')}</h4><span>{tx('范围 14–48 px', 'Range 14–48 px', '範囲 14–48 px')}</span></div>
          <div className="lyrics-font-control">
            <button type="button" className="font-step-btn" onClick={() => void updateLyricsWindow({ font_px: Math.max(14, fontPx - 2) })} disabled={fontPx <= 14} aria-label={tx('减小歌词字号', 'Decrease lyrics font size', '歌詞フォントを縮小')}>
              A-
            </button>
            <input
              type="range"
              className="settings-range"
              min={14}
              max={48}
              step={1}
              value={fontPx}
              onChange={(event) => previewFont(Number(event.target.value), fontKeyboardAdjusting.current)}
              onPointerUp={(event) => commitFont(Number(event.currentTarget.value))}
              onBlur={(event) => commitFont(Number(event.currentTarget.value))}
              onKeyDown={() => { fontKeyboardAdjusting.current = true; }}
              onKeyUp={(event) => {
                fontKeyboardAdjusting.current = false;
                scheduleFontCommit(Number(event.currentTarget.value));
              }}
              style={{ '--range-progress': `${((fontPx - 14) / 34) * 100}%` } as React.CSSProperties}
              aria-label={tx('桌面歌词字体大小', 'Desktop lyrics font size', 'デスクトップ歌詞のフォントサイズ')}
            />
            <button type="button" className="font-step-btn" onClick={() => void updateLyricsWindow({ font_px: Math.min(48, fontPx + 2) })} disabled={fontPx >= 48} aria-label={tx('增大歌词字号', 'Increase lyrics font size', '歌詞フォントを拡大')}>
              A+
            </button>
            <span className="lyrics-font-readout">{fontPx}<small>px</small></span>
          </div>
        </div>
      </div>

      <SwitchRow
        icon={Lock}
        title={tx('锁定歌词窗（鼠标穿透）', 'Lock Lyrics (Click-Through)', '歌詞ロック（クリック透過）')}
        description={tx('锁定后主歌词窗口不接收鼠标事件，仅保留独立的解锁胶囊；解锁后恢复悬停工具栏和缩放控制。', 'Click-through enabled while keeping the floating unlock capsule.', 'マウス操作を透過させ、解除カプセルのみ残します。')}
        checked={lyricsWindow.locked}
        onChange={(next) => void updateLyricsWindow({ locked: next })}
      />

      <div className="lyrics-resize-note">
        <span className="lyrics-resize-note-icon"><Sparkles size={16} /></span>
        <div>
          <strong>{tx('自适应字号与尺寸', 'Adaptive Font & Size', '自動サイズ調整')}</strong>
          <p>{tx(`当前窗口 ${Math.round(lyricsWindow.width)} × ${Math.round(lyricsWindow.height)}。拖动左、右、下边缘或两个底角可调整大小并自动联动字号（14–48 px）。`, `Window: ${Math.round(lyricsWindow.width)} × ${Math.round(lyricsWindow.height)}. Drag left, right, bottom edges or corners to resize & scale font (14–48 px).`, `現在 ${Math.round(lyricsWindow.width)} × ${Math.round(lyricsWindow.height)}。端や角をドラッグすると文字サイズも連動します（14–48 px）。`)}</p>
        </div>
      </div>

      <div className="settings-subsection">
        <div className="settings-sub-head">
          <h4>{tx('自定义歌词字体（支持导入 .ttf / .otf）', 'Custom Lyrics Font (.ttf / .otf)', 'カスタム歌詞フォント (.ttf / .otf)')}</h4>
          <span>{tx('实时同步应用到「沉浸歌词页」和「独立桌面歌词窗」', 'Applies live to immersive & desktop lyrics', '没入歌詞・デスクトップ歌詞へ即時反映')}</span>
        </div>
        <div style={{ display: 'flex', gap: 10, alignItems: 'center', flexWrap: 'wrap' }}>
          <select
            className="sonora-input"
            style={{ width: 240, padding: '7px 10px' }}
            value={currentFontValue}
            onChange={(e) => onSelectFont(e.target.value)}
            aria-label={tx('选择歌词字体', 'Select lyrics font', '歌詞フォントを選択')}
          >
            {['Microsoft YaHei UI', 'Segoe UI Variable Text', 'PingFang SC', 'DengXian', 'SimHei', 'KaiTi', 'FangSong'].map((f) => (
              <option key={f} value={`sys:${f}`}>{f}</option>
            ))}
            {importedFonts.map((f) => (
              <option key={f.path} value={`file:${f.path}`}>{f.name} ({tx('已导入', 'Imported', '読込済')})</option>
            ))}
          </select>
          <input ref={fontInputRef} type="file" accept=".ttf,.otf" style={{ display: 'none' }} onChange={(e) => void onImportFont(e)} />
          <button type="button" className="sonora-btn is-soft is-sm" onClick={() => fontInputRef.current?.click()}>
            <FilePlus2 size={14} /> {tx('导入字体', 'Import Font', 'フォント読込')}
          </button>
        </div>
      </div>
    </SettingsCard>
  );
}

// ── DSP / Dolby Spatial / 10-band EQ ──────────────────────────────────────

