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
import { Cover, invalidateCoverCache } from '../Cover';
import { invalidateCoverPalette } from '../../lib/coverColor';

import { SettingsCard, SwitchRow } from './shared';

const DEFAULT_SCRAPER: ScraperConfig = {
  enabled: false,
  mode: 'missing_only',
  fields: { title_artist: true, cover: true, lyrics: true, genre_year: true, album_meta: true },
  sources: { qqmusic: true, netease: true, musicbrainz: true, lrclib: true, itunes: true, acoustid: false },
  primary_source: 'qqmusic',
  write_back_local: false,
  write_back_nas: false,
  acoustid_client_key: '',
  request_timeout_ms: 5000,
};

export function ScraperSection() {
  const { tx } = useI18n();
  const stored = useAppStore((state) => state.settings.scraper) ?? DEFAULT_SCRAPER;
  const settingsUpdate = useAppStore((state) => state.settingsUpdate);
  const pushToast = useAppStore((state) => state.pushToast);
  const runtime = useAppStore((state) => state.runtime);
  const batchProgress = useAppStore((state) => state.batchScrapeProgress);
  const cancelBatchScrape = useAppStore((state) => state.cancelBatchScrape);
  const config: ScraperConfig = {
    ...DEFAULT_SCRAPER,
    ...stored,
    fields: { ...DEFAULT_SCRAPER.fields, ...(stored.fields ?? {}) },
    sources: { ...DEFAULT_SCRAPER.sources, ...(stored.sources ?? {}) },
    primary_source: stored.primary_source ?? 'qqmusic',
    write_back_local: Boolean(stored.write_back_local),
    write_back_nas: Boolean(stored.write_back_nas),
  };
  const [target, setTarget] = useState('');
  const [targetKind, setTargetKind] = useState<'track' | 'album'>('track');
  const [running, setRunning] = useState(false);
  const [status, setStatus] = useState('');
  const save = (next: ScraperConfig) => { void settingsUpdate({ scraper: next }); };
  const toggleField = (key: keyof ScraperConfig['fields']) => save({ ...config, fields: { ...config.fields, [key]: !config.fields[key] } });
  const toggleSource = (key: keyof ScraperConfig['sources']) => save({ ...config, sources: { ...config.sources, [key]: !config.sources[key] } });
  const runManual = async () => {
    const value = target.trim();
    if (!value) { pushToast('info', tx('刮削元数据', 'Metadata Scraping', 'メタデータ取得'), tx('请输入曲目 ID 或专辑名', 'Enter a track ID or album name', '曲 ID またはアルバム名を入力してください')); return; }
    if (runtime !== 'tauri') { pushToast('info', tx('浏览器演示模式', 'Demo Mode', 'デモモード'), tx('手动刮削命令在桌面版可用', 'Manual scrape commands run in desktop mode', 'デスクトップ版で利用できます')); return; }
    setRunning(true);
    setStatus(tx('正在请求所选数据源…', 'Querying selected sources…', '取得中…'));
    try {
      const result = targetKind === 'track'
        ? await invoke<{ status: string; message: string }>('scraper_scrape_track', { trackId: value, manual: true })
        : await invoke<Array<{ status: string; message: string }>>('scraper_scrape_album', { album: value, manual: true });
      const items = Array.isArray(result) ? result : [result];
      const summary = items.map((item) => `${item.status}: ${item.message}`).join(' · ');
      setStatus(summary || tx('没有返回结果', 'No results', '結果なし'));
      if (items.some((item) => item.status === 'ok')) {
        if (targetKind === 'track') {
          invalidateCoverCache(value);
          invalidateCoverPalette(value);
        } else {
          invalidateCoverCache();
          invalidateCoverPalette();
        }
        const activeTrackId = useAppStore.getState().player.track_id;
        if (activeTrackId && (targetKind === 'album' || activeTrackId === value)) {
          void useAppStore.getState().loadLyrics(activeTrackId);
        }
        void useAppStore.getState().refreshRouteData();
      }
      pushToast(items.some((item) => item.status === 'ok') ? 'success' : 'info', tx('元数据刮削', 'Metadata Scraping', 'メタデータ取得'), summary || tx('没有返回结果', 'No results', '結果なし'));
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      setStatus(message);
      pushToast('error', tx('刮削失败', 'Scrape failed', '取得に失敗しました'), message);
    } finally { setRunning(false); }
  };
  return (
    <SettingsCard id="settings-scraper" icon={Sparkles} title={tx('元数据刮削（QQ 音乐优先）', 'Metadata Scraping (QQ Music First)', 'メタデータ取得（QQ 音楽優先）')}
      description={tx('默认彻底关闭，开启后也只在你手动点击时联网。默认仅写入本地 SQLite 与封面缓存；本地 / 已挂载 NAS 文件标签写回为独立高级开关。', 'Off by default and runs only on explicit user action. Defaults to local SQLite/cache; Local/NAS file write-back is opt-in.', '既定では無効。手動実行時のみ取得し、既定ではローカル SQLite のみに保存します。')}
      aside={<span className={cx('status-badge', config.enabled ? 'tone-ok' : 'tone-muted')}><span className={cx('status-dot', config.enabled ? 'is-green' : 'is-gray')} />{config.enabled ? tx('已允许手动刮削', 'Manual scraping enabled', '手動取得を許可') : tx('关闭 · 零外网请求', 'Off · no network requests', '無効・通信なし')}</span>}>
      <SwitchRow icon={Sparkles} title={tx('允许元数据刮削', 'Allow metadata scraping', 'メタデータ取得を許可')}
        description={tx('关闭时扫描、播放、后台流程均不发起任何外网刮削请求。', 'When off, scan/playback/background flows make zero scraping requests.', 'オフ時はスキャン・再生・バックグラウンドで取得しません。')}
        checked={config.enabled} onChange={(enabled) => save({ ...config, enabled })} />

      {batchProgress && (
        <div className="scrape-batch-strip" role="status">
          <span>
            {batchProgress.cancelled
              ? tx('批量刮削已取消', 'Batch cancelled', '一括取得を中止')
              : batchProgress.finished
                ? tx('批量刮削完成', 'Batch finished', '一括取得完了')
                : `${tx('正在批量刮削', 'Scraping', '取得中')} ${batchProgress.done}/${batchProgress.total} · ${batchProgress.current_title}`}
          </span>
          <div className="scrape-batch-bar">
            <span style={{ width: `${Math.round((batchProgress.done / Math.max(1, batchProgress.total)) * 100)}%` }} />
          </div>
          <span>{tx(`成功 ${batchProgress.succeeded} · 跳过 ${batchProgress.skipped} · 失败 ${batchProgress.failed}`, `OK ${batchProgress.succeeded} · Skip ${batchProgress.skipped} · Fail ${batchProgress.failed}`, `成功 ${batchProgress.succeeded}・スキップ ${batchProgress.skipped}・失敗 ${batchProgress.failed}`)}</span>
          {!batchProgress.finished && (
            <button type="button" className="sonora-btn is-danger-soft is-xs" onClick={() => void cancelBatchScrape()}>
              {tx('取消', 'Cancel', '中止')}
            </button>
          )}
        </div>
      )}

      <div className="settings-subsection">
        <div className="settings-sub-head"><h4>{tx('主数据源优先级', 'Primary source priority', '優先データソース')}</h4></div>
        <div className="replaygain-mode-row" role="radiogroup" aria-label={tx('主数据源', 'Primary source', '優先ソース')}>
          {([
            ['qqmusic', tx('QQ 音乐优先（推荐 · 高清封面 + 双语歌词）', 'QQ Music First (Recommended)', 'QQ 音楽優先（推奨）')],
            ['netease', tx('网易云音乐优先', 'NetEase First', 'NetEase 優先')],
            ['overseas', tx('海外源优先 (iTunes / LRCLIB / MB)', 'Overseas First', '海外ソース優先')],
          ] as Array<[string, string]>).map(([value, label]) => (
            <label key={value} style={{ display: 'flex', gap: 6, alignItems: 'center' }}>
              <input type="radio" name="scrape-primary" checked={config.primary_source === value} onChange={() => save({ ...config, primary_source: value })} />
              {label}
            </label>
          ))}
        </div>
      </div>

      <div className="settings-subsection">
        <div className="settings-sub-head"><h4>{tx('触发与覆盖策略', 'Trigger & overwrite policy', '実行と上書き方針')}</h4></div>
        <div className="replaygain-mode-row" role="radiogroup" aria-label={tx('刮削策略', 'Scrape policy', '取得方針')}>
          {([
            ['missing_only', tx('仅补全缺失字段（默认，不覆盖内嵌标签）', 'Missing only (default, never overwrites tags)', '欠損のみ（既定・内蔵タグを保持）')],
            ['manual_only', tx('仅手动触发', 'Manual trigger only', '手動のみ')],
            ['overwrite_selected', tx('覆盖下面勾选的字段', 'Overwrite selected fields', '選択済みフィールドを上書き')],
          ] as Array<[string, string]>).map(([value, label]) => (
            <label key={value} style={{ display: 'flex', gap: 6, alignItems: 'center' }}><input type="radio" name="scrape-mode" checked={config.mode === value} onChange={() => save({ ...config, mode: value })} />{label}</label>
          ))}
        </div>
      </div>
      <div className="settings-subsection">
        <div className="settings-sub-head"><h4>{tx('可覆盖字段', 'Selectable fields', '対象フィールド')}</h4></div>
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))', gap: 8 }}>
          {([
            ['title_artist', tx('标题与歌手 title_artist', 'Title & artist', '曲名・アーティスト')],
            ['cover', tx('封面 cover', 'Cover', 'カバー')],
            ['lyrics', tx('双语歌词 lyrics', 'Bilingual lyrics', '歌詞')],
            ['genre_year', tx('流派与年份 genre_year', 'Genre & year', 'ジャンル・年')],
            ['album_meta', tx('专辑信息 album_meta', 'Album info', 'アルバム情報')],
          ] as Array<[keyof ScraperConfig['fields'], string]>).map(([key, label]) => (
            <label key={key} style={{ display: 'flex', gap: 6, alignItems: 'center' }}><input type="checkbox" checked={config.fields[key] ?? true} onChange={() => toggleField(key)} />{label}</label>
          ))}
        </div>
      </div>
      <div className="settings-subsection">
        <div className="settings-sub-head"><h4>{tx('数据源（各自独立限速与超时）', 'Sources (independent rate limits & timeouts)', 'データソース（個別レート制限・タイムアウト）')}</h4></div>
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(150px, 1fr))', gap: 8 }}>
          {([
            ['qqmusic', tx('QQ 音乐 (qqmusic)', 'QQ Music', 'QQ 音楽')],
            ['netease', tx('网易云音乐 (netease)', 'NetEase Cloud', 'NetEase')],
            ['lrclib', 'LRCLIB'],
            ['itunes', 'iTunes'],
            ['musicbrainz', 'MusicBrainz'],
            ['acoustid', 'AcoustID'],
          ] as Array<[keyof ScraperConfig['sources'], string]>).map(([key, label]) => (
            <label key={key} style={{ display: 'flex', gap: 6, alignItems: 'center' }}><input type="checkbox" checked={Boolean(config.sources[key])} onChange={() => toggleSource(key)} />{label}</label>
          ))}
        </div>
        <p style={{ fontSize: 12, color: 'var(--text-3)', marginTop: 8 }}>{tx('QQ 音乐与网易云音乐刮削均为免登录、免 Cookie 直连，与 music-tag-web 保持一致。', 'QQ Music and NetEase Cloud scraping require zero login or cookies (same as music-tag-web).', 'QQ 音楽・NetEase はログイン・Cookie 不要で直接取得します。')}</p>
        {config.sources.acoustid && (
          <label style={{ display: 'flex', flexDirection: 'column', gap: 4, marginTop: 10, fontSize: 12 }}>
            <span>{tx('AcoustID Client Key（需要真实 Chromaprint 指纹；未提供指纹时自动跳过）', 'AcoustID client key (requires a real Chromaprint fingerprint; skipped without one)', 'AcoustID クライアントキー（実 Chromaprint 指紋が必要）')}</span>
            <input type="password" value={config.acoustid_client_key} onChange={(e) => save({ ...config, acoustid_client_key: e.target.value })} placeholder="AcoustID API key" style={{ padding: '7px 10px', borderRadius: 10 }} />
          </label>
        )}
      </div>

      <div className="settings-subsection">
        <div className="settings-sub-head"><h4>{tx('高级：手动写回音频文件标签（默认关闭）', 'Advanced: Write back tags to audio files (OFF by default)', '詳細：音声ファイルへタグを書戻す（既定オフ）')}</h4></div>
        <SwitchRow icon={HardDrive} title={tx('允许手动写回本地文件标签', 'Allow manual write-back to local files', 'ローカルファイルへの書戻しを許可')}
          description={tx('仅在你手动应用候选或执行批量刮削时通过纯 Rust lofty 写入本机磁盘音频文件。', 'Writes via pure-Rust lofty only on explicit manual apply or batch scrape.', '手動適用または一括取得時のみローカル音声ファイルを更新します。')}
          checked={Boolean(config.write_back_local)} onChange={(write_back_local) => save({ ...config, write_back_local })} />
        <SwitchRow icon={Server} title={tx('允许手动写回已挂载 NAS 文件标签', 'Allow manual write-back to mounted NAS files', 'マウント済み NAS への書戻しを許可')}
          description={tx('仅限 SMB / 已挂载盘符路径且需具备写入权限；WebDAV 与 7 家网盘强制只读，绝不写回。', 'SMB/mounted paths with write permissions only. WebDAV & all 7 cloud drives are strictly read-only.', '書込権限のある SMB/マウントパスのみ。WebDAV と 7 クラウドは読取専用です。')}
          checked={Boolean(config.write_back_nas)} onChange={(write_back_nas) => save({ ...config, write_back_nas })} />
        <p style={{ fontSize: 12, color: 'var(--text-3)', marginTop: 8 }}>{tx('安全提示：在曲目列表右键或曲目详情弹窗中点击「刮削标签与歌词」即可打开 QQ 音乐候选挑选弹窗。多选曲目或进入专辑详情页可一键批量刮削。', 'Tip: Right-click any track or open Track Properties to launch the QQ Music candidate picker. Multi-select tracks or open an album for batch scraping.', 'ヒント：曲の右クリックや詳細画面から QQ 音楽候補選択を開けます。複数選択やアルバム画面で一括取得できます。')}</p>
      </div>

      <div className="settings-subsection">
        <div className="settings-sub-head"><h4>{tx('快速手动触发（按 ID / 专辑名）', 'Quick manual trigger (by ID / album)', '手動実行（ID / アルバム名）')}</h4></div>
        <div style={{ display: 'flex', flexWrap: 'wrap', gap: 8, alignItems: 'center' }}>
          <select value={targetKind} onChange={(e) => setTargetKind(e.target.value as 'track' | 'album')} style={{ padding: '7px 10px', borderRadius: 10 }} aria-label={tx('手动目标类型', 'Manual target type', '手動対象種別')}>
            <option value="track">{tx('单曲（曲目 ID）', 'Track (ID)', '曲 (ID)')}</option><option value="album">{tx('专辑（精确专辑名）', 'Album (exact name)', 'アルバム (完全一致)')}</option>
          </select>
          <input value={target} onChange={(e) => setTarget(e.target.value)} placeholder={targetKind === 'track' ? 'track_id' : tx('专辑名', 'album name', 'アルバム名')} style={{ flex: '1 1 200px', padding: '7px 10px', borderRadius: 10 }} aria-label={tx('刮削目标', 'Scrape target', '取得対象')} />
          <button type="button" className="sonora-btn is-primary is-sm" disabled={running} onClick={() => void runManual()}><Sparkles size={14} /> {running ? tx('刮削中…', 'Scraping…', '取得中…') : tx('刮削元数据', 'Scrape metadata', 'メタデータを取得')}</button>
        </div>
        {status && <p role="status" style={{ fontSize: 12, color: 'var(--text-2)', marginTop: 8 }}>{status}</p>}
      </div>
    </SettingsCard>
  );
}

