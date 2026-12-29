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
  CacheStatus,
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

export function PlaybackSection() {
  const { tx } = useI18n();
  const settings = useAppStore((state) => state.settings);
  const settingsUpdate = useAppStore((state) => state.settingsUpdate);
  const bootstrap = useAppStore((state) => state.bootstrap);
  const player = useAppStore((state) => state.player);
  const runtime = useAppStore((state) => state.runtime);
  const pushToast = useAppStore((state) => state.pushToast);
  const playback = settings.playback;
  const cacheCfg = settings.cache ?? { cache_dir: null, clear_on_exit: false };
  const chain = player.chain;
  const [devices, setDevices] = useState<string[]>([]);
  const [loadingDevices, setLoadingDevices] = useState(false);
  const [cacheStatus, setCacheStatus] = useState<CacheStatus | null>(null);
  const [cacheBusy, setCacheBusy] = useState(false);

  const loadCacheStatus = async () => {
    try {
      const st = await api.cacheGetStatus();
      setCacheStatus(st);
    } catch {
      // Keep UI responsive when running on older backends.
    }
  };

  const formatBytes = (bytes: number): string => {
    if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
    if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  };

  const pickCacheDir = async () => {
    try {
      const picked = await api.systemPickFolder(cacheStatus?.effective_dir ?? cacheCfg.cache_dir ?? null);
      if (!picked) return;
      await settingsUpdate({ cache: { ...cacheCfg, cache_dir: picked } });
      await loadCacheStatus();
      pushToast(
        'success',
        tx('已更新缓存目录', 'Cache directory updated', 'キャッシュ先を更新しました'),
        tx('封面缩略图已立即切换；WebView 界面缓存目录将在下次启动后生效。', 'Thumbnail cache switched immediately; WebView cache applies on next restart.', 'サムネイルは即時反映。WebView キャッシュは次回起動時に反映されます。'),
      );
    } catch (err) {
      pushToast('error', tx('设置缓存目录失败', 'Failed to set cache directory', 'キャッシュ先の設定失敗'), err instanceof Error ? err.message : String(err));
    }
  };

  const resetCacheDir = async () => {
    try {
      await settingsUpdate({ cache: { ...cacheCfg, cache_dir: null } });
      await loadCacheStatus();
      pushToast('success', tx('已恢复默认缓存目录', 'Cache directory reset', '既定キャッシュ先に戻しました'), tx('将使用便携数据目录下的 cache 文件夹。', 'Using default cache folder under data directory.', 'data 配下の cache フォルダを使用します。'));
    } catch (err) {
      pushToast('error', tx('恢复失败', 'Reset failed', 'リセット失敗'), err instanceof Error ? err.message : String(err));
    }
  };

  const handleClearCache = async () => {
    setCacheBusy(true);
    try {
      const res = await api.cacheClear();
      await loadCacheStatus();
      const lockedNote = res.skipped_locked > 0
        ? tx(`（${res.skipped_locked} 个文件被占用，建议开启「退出后自动清理」）`, ` (${res.skipped_locked} in use; enable auto-clear on exit)`, `（${res.skipped_locked} 件は使用中のためスキップ）`)
        : '';
      pushToast(
        'success',
        tx('缓存清理完成', 'Cache cleared', 'キャッシュを削除しました'),
        tx(`已释放 ${formatBytes(res.freed_bytes)}（删除 ${res.removed_files} 个文件）${lockedNote}`, `Freed ${formatBytes(res.freed_bytes)} (${res.removed_files} files)${lockedNote}`, `${formatBytes(res.freed_bytes)} 解放（${res.removed_files} 件削除）${lockedNote}`),
      );
    } catch (err) {
      pushToast('error', tx('清理缓存失败', 'Clear cache failed', 'キャッシュ削除失敗'), err instanceof Error ? err.message : String(err));
    } finally {
      setCacheBusy(false);
    }
  };

  const loadDevices = async () => {
    setLoadingDevices(true);
    try {
      const list = await api.audioListOutputDevices();
      setDevices(list);
    } catch {
      setDevices([]);
    } finally {
      setLoadingDevices(false);
    }
  };

  useEffect(() => {
    void loadDevices();
    void loadCacheStatus();
  }, []);

  const updatePlayback = (patch: Partial<typeof playback>) => {
    void settingsUpdate({ playback: patch });
  };

  return (
    <div className="settings-stack">
      <SettingsCard id="settings-playback" icon={Waves} title={tx('播放与歌词增强', 'Playback & Enhancement', '再生と拡張')} description={tx('调整输出设备、响度、局域网选源和沉浸页的视觉呈现。', 'Output device, ReplayGain, LAN priority and visual spectrum.', '出力デバイス・音量均一化・LAN 優先・スペクトラム設定。')}>
        <div className="settings-switch-stack">
          <div className="replaygain-mode-row audio-device-row">
            <span>{tx('音频输出设备', 'Output Device', '出力デバイス')}</span>
            <div style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap', flex: 1, minWidth: 220 }}>
              <select
                className="sonora-input"
                style={{ flex: '1 1 220px', padding: '7px 10px' }}
                value={playback.output_device ?? ''}
                onChange={(e) => updatePlayback({ output_device: e.target.value || null })}
                aria-label={tx('音频输出设备', 'Audio output device', '出力デバイス')}
              >
                <option value="">{tx('系统默认输出', 'System Default Output', 'システム既定出力')}</option>
                {devices.map((dev) => (
                  <option key={dev} value={dev}>{dev}</option>
                ))}
                {playback.output_device && !devices.includes(playback.output_device) && (
                  <option value={playback.output_device}>{playback.output_device} ({tx('当前未连接', 'Unavailable', '未接続')})</option>
                )}
              </select>
              <button type="button" className="sonora-btn is-soft is-xs" onClick={() => void loadDevices()} disabled={loadingDevices}>
                <RefreshCw size={13} className={loadingDevices ? 'animate-spin' : ''} /> {tx('刷新设备', 'Refresh', '更新')}
              </button>
            </div>
            <small>{tx('切换输出设备后会自动在当前进度重建纯 Rust cpal 输出流。', 'Seamlessly re-opens the pure-Rust cpal stream at the current position.', '現在の再生位置のまま cpal 出力ストリームを再構築します。')}</small>
          </div>
          <div className="settings-switch-block">
            <SwitchRow
              icon={Activity}
              title={tx('ReplayGain 响度归一化', 'ReplayGain Normalization', 'ReplayGain 音量均一化')}
              description={tx('读取曲目或专辑的 ReplayGain 标签，在解码后、输出前应用增益，让不同唱片的音量更一致。', 'Balances loudness across albums with peak clipping protection.', 'アルバム間の音量を均一化し音割れを防ぎます。')}
              checked={playback.replay_gain_enabled}
              onChange={(next) => updatePlayback({ replay_gain_enabled: next })}
            />
            <div className={cx('replaygain-mode-row', !playback.replay_gain_enabled && 'is-disabled')}>
              <span>{tx('增益模式', 'Gain Mode', 'ゲインモード')}</span>
              <Segmented
                size="sm"
                value={playback.replay_gain_mode === 'album' ? 'album' : 'track'}
                onChange={(value) => {
                  if (playback.replay_gain_enabled) updatePlayback({ replay_gain_mode: value });
                }}
                options={[
                  { value: 'track', label: tx('按曲目 Track', 'Track', 'トラック') },
                  { value: 'album', label: tx('按专辑 Album', 'Album', 'アルバム') },
                ]}
                ariaLabel="ReplayGain"
              />
              <small>{tx('缺失标签时按 0 dB 直通，并保留防削波保护。', 'Passes through at 0 dB when tags are missing.', 'タグが無い場合は 0 dB で直通します。')}</small>
            </div>
          </div>
          <SwitchRow
            icon={AudioLines}
            title={tx('沉浸歌词页 · 虚拟频谱', 'Immersive · Visual Spectrum', '没入表示 · スペクトラム')}
            description={tx('在封面下方显示装饰性虚拟频谱。暂停时会平滑静止。', 'Decorative rhythmic bars beneath the cover art.', 'ジャケット下に装飾波形を表示します。')}
            checked={playback.virtual_spectrum}
            onChange={(next) => updatePlayback({ virtual_spectrum: next })}
          />
          <SwitchRow
            icon={Wifi}
            title={tx('局域网直连优先（LAN First）', 'LAN First Priority', 'LAN 直接接続を優先')}
            description={tx('同一曲目多源并存时优先使用本地或 NAS 直连。', 'Prefers local/NAS direct streams over cloud drives.', '複数音源がある場合はローカル/NASを優先します。')}
            checked={playback.lan_first}
            onChange={(next) => updatePlayback({ lan_first: next })}
          />
        </div>
      </SettingsCard>

      <SettingsCard
        id="settings-cache"
        icon={HardDrive}
        title={tx('缓存目录与清理', 'Cache Directory & Cleanup', 'キャッシュ管理')}
        description={tx('自定义封面缩略图与界面缓存目录，支持手动清理或退出后自动清理。', 'Choose a custom cache folder, clear manually, or auto-clear on exit.', 'キャッシュ先の指定・手動削除・終了時の自動削除を設定します。')}
        aside={(
          <span className="readonly-badge">
            {cacheStatus ? formatBytes(cacheStatus.total_bytes) : '—'}
          </span>
        )}
      >
        <div className="settings-switch-stack">
          <div className="replaygain-mode-row audio-device-row">
            <span>{tx('缓存目录', 'Cache Folder', 'キャッシュ先')}</span>
            <div style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap', flex: 1, minWidth: 240 }}>
              <input
                type="text"
                readOnly
                className="sonora-input"
                style={{ flex: '1 1 240px', padding: '7px 10px' }}
                value={cacheStatus?.effective_dir ?? cacheCfg.cache_dir ?? tx('默认（数据目录/cache）', 'Default (data/cache)', '既定 (data/cache)')}
                aria-label={tx('缓存目录路径', 'Cache directory path', 'キャッシュパス')}
              />
              <button type="button" className="sonora-btn is-soft is-xs" onClick={() => void pickCacheDir()}>
                <FolderOpen size={13} /> {tx('选择目录', 'Choose', '選択')}
              </button>
              <button type="button" className="sonora-btn is-ghost is-xs" onClick={() => void api.cacheOpenDir().catch(() => undefined)}>
                <ArrowRight size={13} /> {tx('打开', 'Open', '開く')}
              </button>
              {(cacheCfg.cache_dir || cacheStatus?.custom_dir) && (
                <button type="button" className="sonora-btn is-ghost is-xs" onClick={() => void resetCacheDir()}>
                  <RefreshCw size={13} /> {tx('恢复默认', 'Reset', '既定に戻す')}
                </button>
              )}
            </div>
            <small>
              {tx(
                `当前占用：${cacheStatus ? `${formatBytes(cacheStatus.total_bytes)}（封面缩略图 ${formatBytes(cacheStatus.thumb_bytes)} · 界面缓存 ${formatBytes(cacheStatus.webview_bytes)} · ${cacheStatus.file_count} 个文件）` : '正在统计…'}`,
                `Usage: ${cacheStatus ? `${formatBytes(cacheStatus.total_bytes)} (Thumbs ${formatBytes(cacheStatus.thumb_bytes)} · WebView ${formatBytes(cacheStatus.webview_bytes)} · ${cacheStatus.file_count} files)` : 'Calculating…'}`,
                `使用量：${cacheStatus ? `${formatBytes(cacheStatus.total_bytes)}（サムネ ${formatBytes(cacheStatus.thumb_bytes)} · WebView ${formatBytes(cacheStatus.webview_bytes)} · ${cacheStatus.file_count} 件）` : '集計中…'}`,
              )}
            </small>
          </div>

          {cacheStatus?.restart_required_for_webview && (
            <div className="settings-demo-tip">
              <Info size={15} />
              <span>{tx('封面缩略图已切换至新目录；WebView2 界面缓存将在下次重启应用后生效。', 'Thumbnail cache moved immediately. WebView2 cache directory will apply after restart.', 'サムネイル先は即時反映されました。WebView2 キャッシュ先は次回再起動後に反映されます。')}</span>
            </div>
          )}

          <div className="replaygain-mode-row">
            <span>{tx('手动清理', 'Manual Cleanup', '手動削除')}</span>
            <div style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}>
              <button
                type="button"
                className="sonora-btn is-soft is-xs"
                onClick={() => void handleClearCache()}
                disabled={cacheBusy}
              >
                <Trash2 size={13} /> {cacheBusy ? tx('清理中…', 'Clearing…', '削除中…') : tx('立即清理缓存', 'Clear Cache Now', '今すぐ削除')}
              </button>
              <button
                type="button"
                className="sonora-btn is-ghost is-xs"
                onClick={() => void loadCacheStatus()}
                disabled={cacheBusy}
              >
                <RefreshCw size={13} /> {tx('刷新统计', 'Refresh', '更新')}
              </button>
            </div>
            <small>{tx('仅清理封面缩略图与 WebView2 临时缓存，不会影响曲库数据库、登录凭据、歌单、收藏或已导入字体。', 'Clears only disposable thumbnails and WebView2 caches. Library DB, credentials, playlists, favorites, and fonts are never touched.', 'サムネイルと WebView2 一時キャッシュのみ削除します。ライブラリ DB・認証情報・プレイリスト・お気に入り・フォントは保護されます。')}</small>
          </div>

          <SwitchRow
            icon={Trash2}
            title={tx('退出后自动清理缓存', 'Auto-Clear Cache on Exit', '終了時にキャッシュを自動削除')}
            description={tx('正常退出应用时自动清理封面缩略图与可释放的界面缓存文件。', 'Automatically removes disposable thumbnail and WebView caches when exiting cleanly.', 'アプリ終了時にサムネイルと解放可能な WebView キャッシュを自動削除します。')}
            checked={Boolean(cacheCfg.clear_on_exit)}
            onChange={(next) => {
              void settingsUpdate({ cache: { ...cacheCfg, clear_on_exit: next } }).then(() => void loadCacheStatus());
            }}
          />
        </div>
      </SettingsCard>

      <SettingsCard
        id="settings-core"
        icon={ShieldCheck}
        title={tx('音频内核', 'Audio Engine', 'オーディオコア')}
        description={tx('以下信息来自后端启动信息与当前播放链路，只能查看。', 'Read-only live signal chain from the Rust audio engine.', 'Rust オーディオエンジンの稼働状態（読取専用）。')}
        aside={<span className="readonly-badge"><Lock size={13} /> {tx('只读', 'Read-only', '読取専用')}</span>}
      >
        <div className="core-banner">
          <div className="core-banner-logo" aria-hidden="true">
            <svg viewBox="0 0 64 64" fill="none">
              <rect width="64" height="64" rx="20" fill="currentColor" opacity=".12" />
              <path d="M14 35c0-10 8-18 18-18s18 8 18 18" stroke="currentColor" strokeWidth="3.2" strokeLinecap="round" />
              <path d="M21 36c0-6 5-11 11-11s11 5 11 11" stroke="currentColor" strokeWidth="2.8" strokeLinecap="round" opacity=".7" />
              <circle cx="32" cy="37" r="5" fill="currentColor" />
              <path d="M32 49v6" stroke="currentColor" strokeWidth="3.2" strokeLinecap="round" opacity=".65" />
            </svg>
          </div>
          <div className="min-w-0 flex-1">
            <p className="sonora-eyebrow">NATIVE AUDIO CORE</p>
            <h4>{bootstrap?.core_label || 'Rust 原生内核 (Symphonia + cpal)'}</h4>
            <p>{runtime === 'demo' ? tx('当前运行在浏览器演示适配器上；下方数值为界面展示用的模拟链路，不代表真实音频设备已被打开。', 'Running on the browser demo adapter; values below represent a simulated signal chain rather than an actual audio device.', 'ブラウザデモで動作中です。下の数値は画面表示用のシミュレーションです。') : tx('解码、增益与设备输出由 Rust 后端统一协调，前端仅展示实时信号链路。', 'Decoding, gain, and device output are coordinated by the Rust backend; the UI shows the live signal chain.', 'デコード・ゲイン・出力は Rust バックエンドで制御され、画面は現在の信号経路を表示します。')}</p>
          </div>
          <span className={cx('core-runtime-badge', runtime === 'demo' && 'is-demo')}>{runtime === 'demo' ? tx('浏览器演示', 'Browser Demo', 'ブラウザデモ') : tx('Tauri 运行时', 'Tauri Runtime', 'Tauri ランタイム')}</span>
        </div>
        <dl className="core-info-grid">
          <div><dt>{tx('解码内核', 'Decoder Core', 'デコーダー')}</dt><dd>{chain.decoder || bootstrap?.core_label || 'Rust 原生内核 (Symphonia + cpal)'}</dd></div>
          <div><dt>{tx('输出设备', 'Output Device', '出力デバイス')}</dt><dd>{chain.output_device || bootstrap?.audio_output || tx('未打开', 'Closed', '未接続')}</dd></div>
          <div><dt>{tx('当前编解码器', 'Active Codec', 'コーデック')}</dt><dd>{chain.active_codec ? chain.active_codec.toUpperCase() : tx('等待播放', 'Idle', '待機中')}</dd></div>
          <div><dt>{tx('源采样率 / 位深', 'Source Rate / Depth', 'ソース形式')}</dt><dd>{chain.active_sample_rate ? `${chain.active_sample_rate} Hz · ${chain.active_bit_depth ?? '—'} bit` : '—'}</dd></div>
          <div><dt>{tx('输出格式', 'Output Format', '出力形式')}</dt><dd>{chain.output_format || '—'}</dd></div>
          <div><dt>{tx('输出采样率 / 位深', 'Output Rate / Depth', '出力レート')}</dt><dd>{chain.output_sample_rate ? `${chain.output_sample_rate} Hz · ${chain.output_bit_depth ?? '—'} bit` : '—'}</dd></div>
          <div><dt>{tx('估算输出延迟', 'Est. Latency', '推定遅延')}</dt><dd>{chain.estimated_latency_ms != null ? `${chain.estimated_latency_ms.toFixed(1)} ms` : '—'}</dd></div>
          <div><dt>{tx('ReplayGain 实际应用', 'ReplayGain Applied', 'ReplayGain 適用値')}</dt><dd>{chain.replay_gain_enabled ? chain.replay_gain_applied_db != null ? `${chain.replay_gain_applied_db.toFixed(1)} dB（${chain.replay_gain_mode === 'album' ? tx('专辑', 'Album', 'アルバム') : tx('曲目', 'Track', 'トラック')}）` : tx('已启用 · 无标签（0 dB）', 'Enabled · No tag (0 dB)', '有効・タグなし (0 dB)') : tx('直通', 'Bypass', 'バイパス')}</dd></div>
        </dl>
        <div className="core-chain-line">
          <span>{tx('本机音源 / NAS / 云端', 'Local / NAS / Cloud', 'ローカル / NAS / クラウド')}</span><ChevronRight size={14} /><span>Rust 原生内核 (Symphonia + cpal)</span><ChevronRight size={14} /><span>ReplayGain</span><ChevronRight size={14} /><span>{tx('本地输出', 'Local Output', 'ローカル出力')}</span>
        </div>
        {bootstrap?.onboarding_note && (
          <div className="settings-demo-tip">
            <Info size={15} />
            <span>{bootstrap.onboarding_note}</span>
          </div>
        )}
      </SettingsCard>
    </div>
  );
}

// ── Main settings view ─────────────────────────────────────────────────────

