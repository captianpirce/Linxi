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

import { SettingsCard, SwitchRow } from './shared';

export function AppearanceSection() {
  const { lang, t, tx } = useI18n();
  const settings = useAppStore((state) => state.settings);
  const setTheme = useAppStore((state) => state.setTheme);
  const setThemeSkin = useAppStore((state) => state.setThemeSkin);
  const setAccentPreset = useAppStore((state) => state.setAccentPreset);
  const setCustomAccent = useAppStore((state) => state.setCustomAccent);
  const setLibraryView = useAppStore((state) => state.setLibraryView);
  const settingsUpdate = useAppStore((state) => state.settingsUpdate);
  const theme = settings.appearance.theme === 'dark' ? 'dark' : 'light';
  const currentSkin = settings.appearance.theme_skin ?? (theme === 'dark' ? 'starline_night' : 'antigravity_prism');
  const glassEffect = Boolean(settings.appearance.glass_effect);
  const coverAmbient = Boolean(settings.appearance.cover_ambient);
  const customFps = Math.max(15, Math.min(240, Math.round(Number(settings.appearance.custom_fps ?? 120) || 120)));
  const closeBehavior = settings.appearance.close_behavior === 'tray' ? 'tray' : 'exit';
  const minimizeToTray = Boolean(settings.appearance.minimize_to_tray);
  const perfMode =
    settings.appearance.performance_mode === 'eco' ||
    settings.appearance.performance_mode === 'smooth' ||
    settings.appearance.performance_mode === 'custom'
      ? settings.appearance.performance_mode
      : 'balanced';
  const accentColor = normalizeHex(settings.appearance.accent_color) ?? getThemeSkinDef(currentSkin, theme).defaultAccent;
  const currentPreset = ACCENT_PRESETS.find((preset) => preset.color.toLowerCase() === accentColor.toLowerCase());

  return (
    <SettingsCard id="settings-appearance" icon={Palette} title={t.settingsNavAppearance} description={tx('八大原创概念世界，切换时同步改变主视觉插画、排版字体、几何构图与品牌徽章。', 'Eight curated visual worlds transforming artwork, typography, layout & brand emblems.', '8つの世界観が背景アート・書体・造形・ブランド印まで一変させます。')}>
      <div className="settings-subsection">
        <div className="settings-sub-head">
          <h4>{tx('八大概念世界（构图与内容联动）', '8 Visual Worlds (Full Redesign)', '8つの世界観ギャラリー')}</h4>
          <span>{tx('Antigravity × MUSYNX 概念设计', 'Inspired by Antigravity & MUSYNX', 'Antigravity × MUSYNX 造形理念')}</span>
        </div>
        <div className="skin-gallery skin-gallery-worlds">
          {THEME_SKINS.map((skin) => {
            const active = currentSkin === skin.id;
            const label = lang === 'en-US' ? skin.label.en : lang === 'ja-JP' ? skin.label.ja : skin.label.zh;
            const note = lang === 'en-US' ? skin.note.en : lang === 'ja-JP' ? skin.note.ja : skin.note.zh;
            return (
              <button
                key={skin.id}
                type="button"
                className={cx('skin-card is-world-card', active && 'is-active')}
                onClick={() => void setThemeSkin(skin.id)}
                aria-pressed={active}
              >
                <span className="skin-card-preview is-world-preview" style={{ background: skin.bg }}>
                  <img src={skin.artUrl} alt="" className="skin-card-art-img" />
                  <span className="skin-card-badge" style={{ color: skin.mode === 'dark' ? '#f4f8ff' : '#141a2b' }}>{skin.badge}</span>
                  {active && (
                    <span className="skin-card-dot" style={{ background: skin.defaultAccent, color: skin.mode === 'dark' && skin.id !== 'antigravity_prism' && skin.id !== 'mono_architect' ? '#07101f' : '#ffffff' }}>
                      <Check size={10} />
                    </span>
                  )}
                </span>
                <span className="skin-card-meta">
                  <strong>{label}</strong>
                  <small>{note}</small>
                </span>
              </button>
            );
          })}
        </div>
      </div>

      <div className="settings-subsection">
        <div className="settings-sub-head"><h4>{tx('明暗模式', 'Appearance Mode', '明暗モード')}</h4><span>{theme === 'dark' ? tx('深色模式', 'Dark Mode', 'ダーク') : tx('浅色模式', 'Light Mode', 'ライト')}</span></div>
        <div className="settings-theme-grid">
          <button type="button" className={cx('settings-theme-card is-light', theme === 'light' && 'is-active')} onClick={() => void setTheme('light')} aria-pressed={theme === 'light'}>
            <span className="settings-theme-preview">
              <i className="settings-theme-preview-side" />
              <i className="settings-theme-preview-main"><b /><b /><b /></i>
              <i className="settings-theme-preview-dock" />
            </span>
            <span className="settings-theme-card-foot">
              <span><Sun size={16} /> {tx('浅色模式', 'Light Mode', 'ライト')}</span>
              <small>{tx('通透、清爽，适合白天与明亮环境', 'Crisp & airy for bright spaces', '昼間や明るい環境に最適')}</small>
              {theme === 'light' && <span className="settings-picked"><Check size={13} /></span>}
            </span>
          </button>
          <button type="button" className={cx('settings-theme-card is-dark', theme === 'dark' && 'is-active')} onClick={() => void setTheme('dark')} aria-pressed={theme === 'dark'}>
            <span className="settings-theme-preview">
              <i className="settings-theme-preview-side" />
              <i className="settings-theme-preview-main"><b /><b /><b /></i>
              <i className="settings-theme-preview-dock" />
            </span>
            <span className="settings-theme-card-foot">
              <span><Moon size={16} /> {tx('深色模式', 'Dark Mode', 'ダーク')}</span>
              <small>{tx('沉浸、柔和，适合夜晚与专注聆听', 'Soft & focused for night listening', '夜や集中リスニングに最適')}</small>
              {theme === 'dark' && <span className="settings-picked"><Check size={13} /></span>}
            </span>
          </button>
        </div>
      </div>

      <div className="settings-subsection">
        <div className="settings-sub-head"><h4>{tx('强调色', 'Accent Color', 'アクセント色')}</h4><span>{tx('侧栏、顶栏与控件会同步着色', 'Syncs across sidebar, bar & controls', 'サイドバーやボタンへ即時反映')}</span></div>
        <div className="accent-preset-grid">
          {ACCENT_PRESETS.map((preset) => {
            const active = currentPreset?.id === preset.id;
            const text = accentPresetText(preset, lang);
            return (
              <button
                key={preset.id}
                type="button"
                className={cx('accent-preset-card', active && 'is-active')}
                onClick={() => void setAccentPreset(preset.id)}
                aria-pressed={active}
              >
                <span className="accent-preset-swatch" style={{ background: preset.color }}>
                  {active && <Check size={16} />}
                </span>
                <span className="accent-preset-text">
                  <strong>{text.label}</strong>
                  <small>{text.note}</small>
                </span>
                {active && <span className="accent-preset-check"><Check size={13} /></span>}
              </button>
            );
          })}
        </div>
      </div>

      <div className="settings-custom-color">
        <div className="settings-custom-color-preview">
          <span style={{ background: `linear-gradient(135deg, ${accentColor}, ${accentColor}b3)` }} />
          <div>
            <strong>{tx('自定义强调色', 'Custom Accent Color', 'カスタムアクセント色')}</strong>
            <p>{tx('使用系统取色器选择任意颜色，修改后立即作用到全部界面。', 'Pick any color to apply live across the entire interface.', '任意の色を選ぶと画面全体に即時反映されます。')}</p>
          </div>
        </div>
        <div className="settings-color-control">
          <span className="settings-color-readout">{accentColor.toUpperCase()}</span>
          <input
            type="color"
            value={accentColor}
            onChange={(event) => void setCustomAccent(event.target.value)}
            aria-label="选择自定义强调色"
          />
        </div>
      </div>

      <div className="settings-subsection">
        <div className="settings-sub-head"><h4>{tx('音乐库默认视图', 'Default Library View', 'ライブラリ既定表示')}</h4><span>{tx('随时可在顶栏切换', 'Switch anytime in toolbar', 'いつでも切替可能')}</span></div>
        <Segmented
          value={settings.appearance.library_view === 'grid' ? 'grid' : 'list'}
          onChange={(value) => void setLibraryView(value)}
          options={[
            { value: 'list', label: tx('列表视图', 'List View', 'リスト表示'), icon: <List size={16} /> },
            { value: 'grid', label: tx('网格视图', 'Grid View', 'グリッド表示'), icon: <LayoutGrid size={16} /> },
          ]}
          ariaLabel={tx('音乐库默认视图', 'Default library view', 'ライブラリ既定表示')}
        />
      </div>

      <div className="settings-subsection">
        <div className="settings-sub-head">
          <h4>{t.perfTitle}</h4>
          <span>{t.perfSub}</span>
        </div>
        <div className="settings-switch-stack">
          <div className="replaygain-mode-row">
            <span>{t.perfModeLabel}</span>
            <Segmented
              size="sm"
              value={perfMode}
              onChange={(value) => void settingsUpdate({ appearance: { performance_mode: value } })}
              options={[
                { value: 'eco', label: t.perfEco },
                { value: 'balanced', label: t.perfBalanced },
                { value: 'smooth', label: t.perfSmooth },
                { value: 'custom', label: t.perfCustom },
              ]}
              ariaLabel="性能与流畅度档位"
            />
            <small>
              {perfMode === 'eco'
                ? tx('进度条 12 fps / 歌词 24 fps，暂停装饰动画，最低 CPU 与 GPU 占用。', 'Dock 12 fps / Lyrics 24 fps, decorative motion paused for lowest CPU.', 'バー 12 fps / 歌詞 24 fps、省電力優先。')
                : perfMode === 'smooth'
                  ? tx('进度条 30 fps / 歌词 60 fps 原生刷新率，保留完整过渡动画。', 'Dock 30 fps / Lyrics 60 fps with full smooth transitions.', 'バー 30 fps / 歌詞 60 fps で滑らかに表示。')
                  : perfMode === 'custom'
                    ? tx(`自定义歌词目标帧率：${customFps} fps（进度条上限 60 fps）。`, `Custom target: ${customFps} fps (dock capped at 60 fps).`, `カスタム目標：${customFps} fps（バー上限 60 fps）。`)
                    : tx('进度条 24 fps / 歌词 48 fps，流畅度与低占用平衡。', 'Dock 24 fps / Lyrics 48 fps, balanced smoothness & efficiency.', 'バー 24 fps / 歌詞 48 fps、バランス重視。')}
            </small>
          </div>
          {perfMode === 'custom' && (
            <div className="replaygain-mode-row">
              <span>{t.customFpsLabel}</span>
              <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap', alignItems: 'center' }}>
                {[60, 90, 120, 144, 240].map((hz) => (
                  <button
                    key={hz}
                    type="button"
                    className={cx('sonora-btn is-xs', customFps === hz ? 'is-primary' : 'is-soft')}
                    onClick={() => void settingsUpdate({ appearance: { custom_fps: hz } })}
                  >
                    {hz} Hz
                  </button>
                ))}
                <input
                  type="text"
                  inputMode="numeric"
                  className="sonora-input"
                  defaultValue={String(customFps)}
                  key={`fps-${customFps}`}
                  onBlur={(e) => {
                    const raw = Number(e.target.value.trim());
                    const n = Number.isFinite(raw) ? Math.max(15, Math.min(240, Math.round(raw))) : customFps;
                    e.target.value = String(n);
                    if (n !== customFps) void settingsUpdate({ appearance: { custom_fps: n } });
                  }}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') (e.currentTarget as HTMLInputElement).blur();
                  }}
                  style={{ width: 78, padding: '4px 8px' }}
                  aria-label="自定义帧率"
                />
              </div>
            </div>
          )}
          <SwitchRow
            icon={Sparkles}
            title={tx('毛玻璃质感（可选）', 'Frosted Glass (Optional)', 'すりガラス効果（任意）')}
            description={tx('在顶栏、播放栏、弹窗与「流光玻璃」桌面歌词上启用轻量磨砂模糊。', 'Enable soft backdrop blur on bars, popovers & glass desktop lyrics.', 'バーやポップオーバーに柔らかなぼかしを適用します。')}
            checked={glassEffect}
            onChange={(next) => void settingsUpdate({ appearance: { glass_effect: next } })}
          />
          <SwitchRow
            icon={Waves}
            title={tx('沉浸歌词页 · 动态背景光斑', 'Immersive · Ambient Glow', '没入表示 · 背景グロウ')}
            description={tx('在全屏歌词页叠加缓慢漂移的柔和渐变光斑（无高斯模糊）。', 'Slow drifting ambient color waves behind full-screen lyrics.', '全画面歌詞の背後に柔らかな光の波を表示します。')}
            checked={coverAmbient}
            onChange={(next) => void settingsUpdate({ appearance: { cover_ambient: next } })}
          />
          <div className="replaygain-mode-row">
            <span>{t.langLabel}</span>
            <Segmented
              size="sm"
              value={settings.appearance.ui_language === 'en-US' || settings.appearance.ui_language === 'ja-JP' ? settings.appearance.ui_language : 'zh-CN'}
              onChange={(next) => void settingsUpdate({ appearance: { ui_language: next } })}
              options={[
                { value: 'zh-CN', label: '简体中文' },
                { value: 'en-US', label: 'English' },
                { value: 'ja-JP', label: '日本語' },
              ]}
              ariaLabel="界面语言"
            />
            <small>{t.langHint}</small>
          </div>
        </div>
      </div>

      <div className="settings-subsection">
        <div className="settings-sub-head">
          <h4>{t.windowTrayTitle}</h4>
          <span>{t.windowTraySub}</span>
        </div>
        <div className="settings-switch-stack">
          <div className="replaygain-mode-row">
            <span>{t.closeBehaviorLabel}</span>
            <Segmented
              size="sm"
              value={closeBehavior}
              onChange={(next) => void settingsUpdate({ appearance: { close_behavior: next } })}
              options={[
                { value: 'exit', label: t.closeExit },
                { value: 'tray', label: t.closeTray },
              ]}
              ariaLabel={t.closeBehaviorLabel}
            />
          </div>
          <SwitchRow
            icon={Layers3}
            title={t.minToTrayTitle}
            description={t.minToTrayDesc}
            checked={minimizeToTray}
            onChange={(next) => void settingsUpdate({ appearance: { minimize_to_tray: next } })}
          />
        </div>
      </div>
    </SettingsCard>
  );
}

// ── Desktop lyrics settings ────────────────────────────────────────────────

