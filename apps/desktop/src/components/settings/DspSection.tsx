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

const EQ_BAND_LABELS = ['31Hz', '62Hz', '125Hz', '250Hz', '500Hz', '1kHz', '2kHz', '4kHz', '8kHz', '16kHz'];
const DSP_PRESETS: Array<{ id: string; label: string }> = [
  { id: 'flat', label: '原声直通' },
  { id: 'dolby_cinema', label: '杜比影院空间' },
  { id: 'dolby_concert', label: '杜比音乐厅' },
  { id: 'vinyl_warm', label: '黑胶暖声' },
  { id: 'vocal_clarity', label: '人声清澈' },
  { id: 'deep_bass', label: '重低音澎湃' },
  { id: 'studio', label: '监听平直' },
];

const DEFAULT_DSP: DspSettings = {
  enabled: false,
  preset: 'flat',
  preamp_db: 0,
  bands_db: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
  spatial_width: 1.0,
  bass_boost: 0,
  clarity: 0,
  imported_name: null,
  imported_filters: [],
};

export function DspSection() {
  const { tx } = useI18n();
  const settings = useAppStore((state) => state.settings);
  const settingsUpdate = useAppStore((state) => state.settingsUpdate);
  const settingsPreview = useAppStore((state) => state.settingsPreview);
  const pushToast = useAppStore((state) => state.pushToast);
  const dsp: DspSettings = { ...DEFAULT_DSP, ...(settings.playback.dsp ?? {}) };
  const bands = Array.isArray(dsp.bands_db) && dsp.bands_db.length === 10 ? dsp.bands_db : DEFAULT_DSP.bands_db;
  const profileInputRef = useRef<HTMLInputElement>(null);
  const keyboardAdjusting = useRef(false);
  const commitTimer = useRef<number | null>(null);

  useEffect(() => () => {
    if (commitTimer.current !== null) window.clearTimeout(commitTimer.current);
  }, []);

  const commit = (next: DspSettings) => {
    void settingsUpdate({ playback: { dsp: next } });
  };
  const previewValue = (next: DspSettings) => {
    void settingsPreview({ playback: { dsp: next } });
  };
  const cancelScheduledCommit = () => {
    if (commitTimer.current !== null) {
      window.clearTimeout(commitTimer.current);
      commitTimer.current = null;
    }
  };
  const commitValue = (next: DspSettings) => {
    cancelScheduledCommit();
    void settingsUpdate({ playback: { dsp: next } });
  };
  // Keyboard range changes are a stream of onChange events. Persist only on
  // the trailing edge after the last key event settles.
  const scheduleCommit = (next: DspSettings) => {
    cancelScheduledCommit();
    commitTimer.current = window.setTimeout(() => {
      commitTimer.current = null;
      void settingsUpdate({ playback: { dsp: next } });
    }, 150);
  };
  const previewSlider = (next: DspSettings, keyboardActive: boolean) => {
    previewValue(next);
    if (keyboardActive) scheduleCommit(next);
  };
  const rangeHandlers = (makeNext: (value: number) => DspSettings) => ({
    onPointerUp: (event: React.PointerEvent<HTMLInputElement>) => commitValue(makeNext(Number(event.currentTarget.value))),
    onBlur: (event: React.FocusEvent<HTMLInputElement>) => commitValue(makeNext(Number(event.currentTarget.value))),
    onKeyDown: () => { keyboardAdjusting.current = true; },
    onKeyUp: (event: React.KeyboardEvent<HTMLInputElement>) => {
      keyboardAdjusting.current = false;
      scheduleCommit(makeNext(Number(event.currentTarget.value)));
    },
  });

  const presetLabel = (id: string) => {
    switch (id) {
      case 'flat': return tx('原声直通', 'Flat Bypass', 'フラット');
      case 'dolby_cinema': return tx('杜比影院空间', 'Dolby Cinema', 'Dolby シネマ');
      case 'dolby_concert': return tx('杜比音乐厅', 'Concert Hall', 'コンサートホール');
      case 'vinyl_warm': return tx('黑胶暖声', 'Vinyl Warm', 'アナログ暖音');
      case 'vocal_clarity': return tx('人声清澈', 'Vocal Clarity', 'ボーカル明瞭');
      case 'deep_bass': return tx('重低音澎湃', 'Deep Bass', '重低音');
      case 'studio': return tx('监听平直', 'Studio Monitor', 'スタジオ');
      case 'imported': return tx('第三方调音', 'Imported', 'インポート');
      case 'custom': return tx('自定义', 'Custom', 'カスタム');
      default: return id;
    }
  };

  const applyPreset = async (id: string) => {
    try {
      const next = await api.dspPreset(id);
      commit(next);
      pushToast(
        'success',
        tx('已应用调音预设', 'DSP Preset Applied', 'EQ プリセットを適用しました'),
        next.enabled
          ? `${tx('当前', 'Active', '現在')}: ${presetLabel(id)}`
          : tx('已切回原声直通', 'Switched back to bypass', 'バイパスに戻しました'),
      );
    } catch (err) {
      pushToast('error', tx('切换预设失败', 'Failed to switch preset', 'プリセット切替に失敗しました'), err instanceof Error ? err.message : String(err));
    }
  };

  const onImportProfile = async (event: React.ChangeEvent<HTMLInputElement>) => {
    const file = event.target.files?.[0];
    event.target.value = '';
    if (!file) return;
    try {
      const text = await file.text();
      const parsed = await api.dspParseProfile(file.name, text);
      commit(parsed);
      pushToast(
        'success',
        tx('第三方调音已导入', 'EQ Profile Imported', 'EQ 設定を読み込みました'),
        `${tx('已加载', 'Loaded', '読込完了')}: ${parsed.imported_name ?? file.name}`,
      );
    } catch (err) {
      pushToast('error', tx('导入调音失败', 'Failed to import profile', 'EQ 設定の読込に失敗しました'), err instanceof Error ? err.message : String(err));
    }
  };

  return (
    <SettingsCard
      id="settings-dsp"
      icon={Waves}
      title={tx('调音与空间音效', 'EQ & Spatial Audio', 'EQ・空間音響')}
      description={tx('纯 Rust 实时 10 段均衡器 + Mid/Side 杜比风格声场扩展 + 软削波限制器，支持导入 Equalizer APO / AutoEQ / Peace EQ (.txt / .json)。', 'Pure-Rust 10-band EQ, Mid/Side Dolby-style spatial widener & limiter. Imports AutoEQ / Equalizer APO (.txt / .json).', '純 Rust 10バンドEQ・空間拡張・リミッター。Equalizer APO / AutoEQ (.txt / .json) を読込可能。')}
      aside={
        <span className={cx('status-badge', dsp.enabled ? 'tone-ok' : 'tone-muted')}>
          <span className={cx('status-dot', dsp.enabled ? 'is-green' : 'is-gray')} />
          {dsp.enabled ? (dsp.imported_name ? `${tx('第三方', 'Imported', '読込')}: ${dsp.imported_name}` : presetLabel(dsp.preset)) : tx('原声直通', 'Bypass', 'バイパス')}
        </span>
      }
    >
      <SwitchRow
        icon={AudioLines}
        title={tx('启用实时 DSP 调音引擎', 'Enable Real-Time DSP', 'リアルタイム DSP を有効化')}
        description={tx('关闭时为 Bit-exact 原声直通，零额外音染；开启后在解码线程实时处理。', 'Bit-exact passthrough when off; processes in decoder thread when on.', 'オフ時はビットパーフェクト直通で動作します。')}
        checked={dsp.enabled}
        onChange={(enabled) => commit({ ...dsp, enabled })}
      />

      <div className="settings-subsection">
        <div className="settings-sub-head">
          <h4>{tx('内置声效与杜比风格预设', 'Presets & Dolby-Style Profiles', 'プリセットと空間効果')}</h4>
          <span>{tx('支持 Equalizer APO / AutoEQ / Peace EQ (.txt / .json) 导入', 'Supports Equalizer APO / AutoEQ / Peace EQ', 'Equalizer APO / AutoEQ 対応')}</span>
        </div>
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8 }}>
          {DSP_PRESETS.map((preset) => {
            const pLabel = presetLabel(preset.id);
            return (
              <button
                key={preset.id}
                type="button"
                className={cx('sonora-btn is-sm', dsp.preset === preset.id && dsp.enabled ? 'is-primary' : 'is-soft')}
                onClick={() => void applyPreset(preset.id)}
              >
                {pLabel}
              </button>
            );
          })}
        </div>
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8, marginTop: 10 }}>
          <input ref={profileInputRef} type="file" accept=".txt,.json" style={{ display: 'none' }} onChange={(e) => void onImportProfile(e)} />
          <button type="button" className="sonora-btn is-soft is-sm" onClick={() => profileInputRef.current?.click()}>
            <FilePlus2 size={14} /> {tx('导入第三方调音 (.txt / .json)', 'Import EQ Profile (.txt / .json)', 'EQ 設定を読込 (.txt / .json)')}
          </button>
          <button
            type="button"
            className="sonora-btn is-soft is-sm"
            onClick={() => {
              void api.systemOpenUrl('ms-settings:sound').catch((err) => {
                pushToast(
                  'error',
                  tx('打开系统声音设置失败', 'Failed to open Sound Settings', 'サウンド設定を開けませんでした'),
                  err instanceof Error ? err.message : String(err),
                );
              });
            }}
          >
            <MonitorSpeaker size={14} /> {tx('打开 Windows 杜比全景声 / 空间音效', 'Open Windows Spatial Sound', 'Windows 立体音響を開く')}
          </button>
        </div>
      </div>

      <div className="eq-band-grid">
        {EQ_BAND_LABELS.map((label, idx) => (
          <div key={label} className="eq-band">
            <small style={{ fontSize: 10, opacity: 0.72 }}>{bands[idx] >= 0 ? `+${bands[idx].toFixed(1)}` : bands[idx].toFixed(1)}</small>
            <input
              type="range"
              min={-12}
              max={12}
              step={0.5}
              value={bands[idx]}
              {...rangeHandlers((value) => {
                const nextBands = [...bands];
                nextBands[idx] = value;
                return { ...dsp, enabled: true, preset: 'custom', bands_db: nextBands };
              })}
              onChange={(e) => {
                const nextBands = [...bands];
                nextBands[idx] = Number(e.target.value);
                previewSlider({ ...dsp, enabled: true, preset: 'custom', bands_db: nextBands }, keyboardAdjusting.current);
              }}
              className="eq-band-slider"
              style={{ accentColor: 'var(--accent)' }}
              aria-label={`${label} 增益`}
            />
            <small style={{ fontSize: 10, fontWeight: 600 }}>{label}</small>
          </div>
        ))}
      </div>

      <div style={{ display: 'grid', gridTemplateColumns: 'repeat(2, minmax(0, 1fr))', gap: 14, marginTop: 14 }}>
        <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12 }}>
          <span>{tx('空间环绕宽度', 'Spatial Width', '空間の広がり')}：{Math.round(dsp.spatial_width * 100)}%</span>
          <input type="range" min={50} max={180} step={5} value={Math.round(dsp.spatial_width * 100)} {...rangeHandlers((value) => ({ ...dsp, enabled: true, spatial_width: value / 100 }))} onChange={(e) => { const next = { ...dsp, enabled: true, spatial_width: Number(e.target.value) / 100 }; previewSlider(next, keyboardAdjusting.current); }} style={{ accentColor: 'var(--accent)' }} />
        </label>
        <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12 }}>
          <span>{tx('重低音增强', 'Bass Boost', '重低音ブースト')}：{dsp.bass_boost >= 0 ? `+${dsp.bass_boost.toFixed(1)}` : dsp.bass_boost.toFixed(1)} dB</span>
          <input type="range" min={-6} max={12} step={0.5} value={dsp.bass_boost} {...rangeHandlers((value) => ({ ...dsp, enabled: true, bass_boost: value }))} onChange={(e) => { const next = { ...dsp, enabled: true, bass_boost: Number(e.target.value) }; previewSlider(next, keyboardAdjusting.current); }} style={{ accentColor: 'var(--accent)' }} />
        </label>
        <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12 }}>
          <span>{tx('人声空气感', 'Vocal Clarity', 'ボーカル明瞭感')}：{dsp.clarity >= 0 ? `+${dsp.clarity.toFixed(1)}` : dsp.clarity.toFixed(1)} dB</span>
          <input type="range" min={-6} max={10} step={0.5} value={dsp.clarity} {...rangeHandlers((value) => ({ ...dsp, enabled: true, clarity: value }))} onChange={(e) => { const next = { ...dsp, enabled: true, clarity: Number(e.target.value) }; previewSlider(next, keyboardAdjusting.current); }} style={{ accentColor: 'var(--accent)' }} />
        </label>
        <label style={{ display: 'flex', flexDirection: 'column', gap: 4, fontSize: 12 }}>
          <span>{tx('前级增益', 'Preamp', 'プリアンプ')}：{dsp.preamp_db >= 0 ? `+${dsp.preamp_db.toFixed(1)}` : dsp.preamp_db.toFixed(1)} dB</span>
          <input type="range" min={-12} max={8} step={0.5} value={dsp.preamp_db} {...rangeHandlers((value) => ({ ...dsp, enabled: true, preamp_db: value }))} onChange={(e) => { const next = { ...dsp, enabled: true, preamp_db: Number(e.target.value) }; previewSlider(next, keyboardAdjusting.current); }} style={{ accentColor: 'var(--accent)' }} />
        </label>
      </div>
    </SettingsCard>
  );
}

