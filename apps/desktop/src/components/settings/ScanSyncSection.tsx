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

const SCAN_MODES: Array<{
  value: ScanRequest['mode'];
  label: string;
  en: string;
  desc: string;
  icon: LucideIcon;
}> = [
  { value: 'incremental', label: '增量扫描', en: 'Incremental', desc: '只处理新增和发生变化的文件，日常更新最快。', icon: FilePlus2 },
  { value: 'folder', label: '指定文件夹', en: 'Folder', desc: '只扫描一个子目录，适合补扫刚放入的音乐。', icon: FolderSearch },
  { value: 'full', label: '全量扫描', en: 'Full', desc: '重新读取全部文件、标签与歌词，适合批量改动后重建。', icon: DatabaseBackup },
];

function ScanCard() {
  const { tx } = useI18n();
  const providers = useAppStore((state) => state.providers);
  const scanning = useAppStore((state) => state.scanning);
  const scanRun = useAppStore((state) => state.scanRun);
  const startScan = useAppStore((state) => state.startScan);
  const cancelScan = useAppStore((state) => state.cancelScan);
  const startScanEnabled = useAppStore((state) => state.startScanEnabled);
  const pushToast = useAppStore((state) => state.pushToast);
  const enabledProviders = providers.filter((p) => p.enabled);
  const [mode, setMode] = useState<ScanRequest['mode']>('incremental');
  const [providerId, setProviderId] = useState('');
  const [folder, setFolder] = useState('');
  const [rereadTags, setRereadTags] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [pickingFolder, setPickingFolder] = useState(false);
  const [remoteBrowserOpen, setRemoteBrowserOpen] = useState(false);
  const [remotePath, setRemotePath] = useState('');
  const [remoteDirs, setRemoteDirs] = useState<RemoteDirEntry[]>([]);
  const [remoteLoading, setRemoteLoading] = useState(false);
  const [remoteError, setRemoteError] = useState<string | null>(null);

  const selectedProvider = enabledProviders.find((p) => p.id === providerId) ?? null;
  const isLocalLike = selectedProvider?.subtype === 'local' || selectedProvider?.subtype === 'smb_mounted';

  const loadRemoteDirs = async (targetKey: string) => {
    if (!providerId) return;
    setRemoteLoading(true);
    setRemoteError(null);
    setRemotePath(targetKey);
    try {
      const dirs = await api.providersListDirs(providerId, targetKey);
      setRemoteDirs(dirs);
    } catch (error) {
      setRemoteDirs([]);
      setRemoteError(error instanceof Error ? error.message : String(error));
    } finally {
      setRemoteLoading(false);
    }
  };

  const handleBrowseFolder = async () => {
    if (!selectedProvider) return;
    if (isLocalLike) {
      setPickingFolder(true);
      try {
        const picked = await api.systemPickFolder(folder || null);
        if (picked) setFolder(picked);
      } catch (error) {
        pushToast('warning', tx('无法打开文件夹选择器', 'Cannot open folder picker', 'フォルダ選択を開けません'), error instanceof Error ? error.message : String(error));
      } finally {
        setPickingFolder(false);
      }
      return;
    }
    const nextOpen = !remoteBrowserOpen;
    setRemoteBrowserOpen(nextOpen);
    if (nextOpen) void loadRemoteDirs('');
  };

  useEffect(() => {
    if (enabledProviders.length === 0) {
      setProviderId('');
      return;
    }
    if (!providerId || !enabledProviders.some((p) => p.id === providerId)) {
      const preferred = enabledProviders.find((p) => p.category === 'local') ?? enabledProviders[0];
      setProviderId(preferred.id);
    }
  }, [enabledProviders, providerId]);

  const handleStart = async () => {
    setFormError(null);
    if (!providerId) {
      setFormError(tx('请先启用并选择一个音源通道。', 'Please enable and select a source channel first.', '先に有効な音源チャンネルを選択してください。'));
      return;
    }
    if (mode === 'folder' && !folder.trim()) {
      setFormError(tx('指定文件夹扫描需要填写目标目录。', 'Please specify a target folder for folder scan.', 'フォルダスキャンには対象フォルダを指定してください。'));
      return;
    }
    await startScan({
      provider_id: providerId,
      mode,
      folder: mode === 'folder' ? folder.trim() : null,
      reread_tags: rereadTags,
    });
  };

  const runProvider = scanRun ? providers.find((p) => p.id === scanRun.provider_id) : null;
  const runActive = scanning && scanRun != null;
  const modeLabel = (m: ScanRequest['mode']) =>
    m === 'incremental'
      ? tx('增量扫描', 'Incremental', '差分スキャン')
      : m === 'folder'
        ? tx('指定文件夹', 'Folder', 'フォルダ指定')
        : tx('全量扫描', 'Full Scan', '完全スキャン');
  const modeDesc = (m: ScanRequest['mode']) =>
    m === 'incremental'
      ? tx('只处理新增和发生变化的文件，日常更新最快。', 'Only scans new or modified files; fastest for daily updates.', '新規・変更ファイルのみを高速にスキャンします。')
      : m === 'folder'
        ? tx('只扫描一个子目录，适合补扫刚放入的音乐。', 'Scans a single subfolder for quick additions.', '指定したサブフォルダのみをスキャンします。')
        : tx('重新读取全部文件、标签与歌词，适合批量改动后重建。', 'Re-reads all files, tags & lyrics after bulk edits.', '全ファイルとタグ・歌詞を再読込して再構築します。');
  const stateLabel = (st: string) =>
    st === 'completed'
      ? tx('已完成', 'Completed', '完了')
      : st === 'running'
        ? tx('扫描中', 'Running', 'スキャン中')
        : st === 'cancelled'
          ? tx('已取消', 'Cancelled', '中止')
          : st === 'failed'
            ? tx('失败', 'Failed', '失敗')
            : st;

  return (
    <SettingsCard id="settings-scan" icon={Radar} title={tx('音乐扫描', 'Library Scan', 'ライブラリスキャン')} description={tx('三种模式覆盖日常补扫、局部扫描与全量重建，进度和取消状态会实时同步。', 'Incremental, folder-scoped, or full scan with live progress & safe cancel.', '差分・フォルダ指定・完全スキャンの3モードに対応。')}>
      <div className="scan-mode-grid" role="radiogroup" aria-label={tx('扫描模式', 'Scan Mode', 'スキャンモード')}>
        {SCAN_MODES.map((item) => {
          const Icon = item.icon;
          const active = mode === item.value;
          return (
            <button
              key={item.value}
              type="button"
              role="radio"
              aria-checked={active}
              className={cx('scan-mode-card', active && 'is-active')}
              onClick={() => { setMode(item.value); setFormError(null); }}
            >
              <span className="scan-mode-radio">{active && <span />}</span>
              <span className="scan-mode-icon"><Icon size={19} /></span>
              <span className="scan-mode-text">
                <span><strong>{modeLabel(item.value)}</strong><small>{item.en}</small></span>
                <p>{modeDesc(item.value)}</p>
              </span>
            </button>
          );
        })}
      </div>

      <div className="scan-form">
        <div className="settings-field">
          <label htmlFor="scan-provider">{tx('扫描通道', 'Source Channel', '対象チャンネル')}</label>
          <select id="scan-provider" value={providerId} onChange={(event) => setProviderId(event.target.value)} disabled={enabledProviders.length === 0 || runActive}>
            {enabledProviders.length === 0 && <option value="">{tx('没有已启用的音源', 'No enabled sources', '有効な音源がありません')}</option>}
            {enabledProviders.map((provider) => (
              <option key={provider.id} value={provider.id}>{provider.display_name} · {CATEGORY_LABEL[provider.category]}</option>
            ))}
          </select>
        </div>
        {mode === 'folder' && (
          <div className="settings-field scan-folder-field">
            <label htmlFor="scan-folder">{tx('目标文件夹', 'Target Folder', '対象フォルダ')}</label>
            <div className="provider-input-row">
              <input
                id="scan-folder"
                type="text"
                value={folder}
                onChange={(event) => setFolder(event.target.value)}
                placeholder={tx('例如 D:\\Music\\新专辑、Z:\\Music 或 /音乐/2025', 'e.g. D:\\Music\\New, Z:\\Music or /Music/2025', '例：D:\\Music\\New や /Music/2025')}
                spellCheck={false}
                autoComplete="off"
              />
              <button
                type="button"
                className="sonora-btn is-soft is-sm shrink-0"
                disabled={!selectedProvider || pickingFolder}
                onClick={() => void handleBrowseFolder()}
              >
                <FolderOpen size={14} /> {pickingFolder ? tx('选择中…', 'Picking…', '選択中…') : tx('浏览…', 'Browse…', '参照…')}
              </button>
            </div>
            {remoteBrowserOpen && !isLocalLike && (
              <div className="dir-browser-panel">
                <div className="dir-browser-head">
                  <span className="truncate">{tx('当前：', 'Current: ', '現在：')}/{remotePath}</span>
                  <div className="flex items-center gap-1.5">
                    {remotePath && (
                      <button
                        type="button"
                        className="sonora-btn is-ghost is-xs"
                        onClick={() => {
                          const parent = remotePath.includes('/') ? remotePath.slice(0, remotePath.lastIndexOf('/')) : '';
                          void loadRemoteDirs(parent);
                        }}
                      >
                        {tx('上级', 'Up', '上へ')}
                      </button>
                    )}
                    <button
                      type="button"
                      className="sonora-btn is-primary is-xs"
                      onClick={() => {
                        setFolder(remotePath ? `/${remotePath}` : '/');
                        setRemoteBrowserOpen(false);
                      }}
                    >
                      {tx('使用此目录', 'Use Folder', 'このフォルダを使用')}
                    </button>
                    <button type="button" className="sonora-btn is-ghost is-xs" onClick={() => setRemoteBrowserOpen(false)}>{tx('收起', 'Close', '閉じる')}</button>
                  </div>
                </div>
                {remoteLoading ? (
                  <p className="dir-browser-tip">{tx('正在读取远端目录…', 'Reading remote folders…', 'リモートフォルダを読込中…')}</p>
                ) : remoteError ? (
                  <p className="dir-browser-tip is-err">{remoteError}</p>
                ) : remoteDirs.length === 0 ? (
                  <p className="dir-browser-tip">{tx('此目录下没有子文件夹', 'No subfolders here', 'サブフォルダがありません')}</p>
                ) : (
                  <div className="dir-browser-list">
                    {remoteDirs.map((dir) => (
                      <button
                        key={dir.remote_key}
                        type="button"
                        className="dir-browser-item"
                        onClick={() => void loadRemoteDirs(dir.remote_key)}
                      >
                        <FolderOpen size={13} />
                        <span className="truncate">{dir.name}</span>
                      </button>
                    ))}
                  </div>
                )}
              </div>
            )}
            <p>{tx('路径格式跟随所选音源：本地与 NAS 挂载使用目录路径，WebDAV / 网盘可点击「浏览…」直接选远端目录。', 'Local & mounted NAS use filesystem paths; WebDAV & cloud drives support remote browsing.', 'ローカル/マウント NAS はパス指定、WebDAV/クラウドは参照ダイアログで選択できます。')}</p>
          </div>
        )}
        {mode === 'full' && (
          <div className="scan-warning">
            <CircleAlert size={15} />
            <span>{tx('全量扫描会重新读取所有文件；曲库很大时耗时更长，但不会删除已有歌单与收藏。', 'Full scan re-reads all files and takes longer, while preserving playlists and favorites.', '完全スキャンは時間がかかりますが、プレイリストとお気に入りは保持されます。')}</span>
          </div>
        )}
        <div className="scan-options-row">
          <label className="scan-reread">
            <input type="checkbox" checked={rereadTags} onChange={(event) => setRereadTags(event.target.checked)} />
            <span className="source-checkbox-box"><Check size={12} /></span>
            <span><strong>{tx('重新读取内嵌标签与歌词', 'Re-read embedded tags & lyrics', '内蔵タグと歌詞を再読込')}</strong><small>{tx('忽略已索引的标签摘要，强制重新解析文件元数据', 'Forces re-parsing metadata ignoring cached fingerprints', 'キャッシュを無視してメタデータを再解析します')}</small></span>
          </label>
          <div className="scan-actions">
            {runActive ? (
              <button type="button" className="sonora-btn is-danger-soft is-sm" onClick={() => void cancelScan()}>
                <span className="stop-square" /> {tx('取消扫描', 'Cancel Scan', '中止')}
              </button>
            ) : (
              <button type="button" className="sonora-btn is-primary is-sm" onClick={() => void handleStart()} disabled={enabledProviders.length === 0}>
                <Play size={15} fill="currentColor" /> {tx('开始扫描', 'Start Scan', 'スキャン開始')}
              </button>
            )}
            <button type="button" className="sonora-btn is-soft is-sm" onClick={() => void startScanEnabled()} disabled={runActive || enabledProviders.length === 0}>
              <Layers3 size={15} /> {tx('扫描全部已启用', 'Scan All Enabled', '有効な音源をすべてスキャン')}
            </button>
          </div>
        </div>
        {formError && <div className="provider-form-error" role="alert">{formError}</div>}
      </div>

      {scanRun && (
        <div className={cx('scan-progress-panel', `is-${scanRun.state}`, runActive && 'is-running')}>
          <div className="scan-progress-top">
            <div className="flex min-w-0 items-center gap-2.5">
              <span className="scan-progress-status-icon">
                {runActive ? <RefreshCw size={16} className="animate-spin" /> : scanRun.state === 'completed' ? <CheckCircle2 size={16} /> : scanRun.state === 'cancelled' ? <Minus size={16} /> : <CircleAlert size={16} />}
              </span>
              <div className="min-w-0">
                <strong>{stateLabel(scanRun.state)} · {runProvider?.display_name ?? scanRun.provider_id}</strong>
                <p>{modeLabel(scanRun.mode as ScanRequest['mode'])}{scanRun.folder ? ` · ${scanRun.folder}` : ''} · {tx(`第 ${scanRun.generation} 代索引`, `Gen #${scanRun.generation}`, `第 ${scanRun.generation} 世代`)}</p>
              </div>
            </div>
            <span className="scan-progress-time">{runActive ? tx('实时进度', 'Live', '進行中') : scanRun.finished_at ? formatRelativeTime(scanRun.finished_at) : ''}</span>
          </div>
          {runActive && <div className="scan-indeterminate" aria-hidden="true"><span /></div>}
          <div className="scan-progress-stats">
            <div><span>{tx('已列出', 'Listed', '検出')}</span><strong>{scanRun.listed}</strong></div>
            <div><span>{tx('有变更', 'Changed', '更新')}</span><strong>{scanRun.changed}</strong></div>
            <div><span>{tx('已跳过', 'Skipped', 'スキップ')}</span><strong>{scanRun.skipped}</strong></div>
            <div className="scan-run-id"><span>{tx('任务 ID', 'Run ID', 'タスク ID')}</span><code>{scanRun.id}</code></div>
          </div>
          {scanRun.error_message && <p className="scan-error-text">{scanRun.error_code ? `[${scanRun.error_code}] ` : ''}{scanRun.error_message}</p>}
        </div>
      )}
    </SettingsCard>
  );
}

function syncDefaultFromState(sync: ReturnType<typeof useAppStore.getState>['sync'], fallback: SyncSettings): SyncSettings {
  return sync?.settings ?? fallback;
}

function SyncCard() {
  const { tx } = useI18n();
  const sync = useAppStore((state) => state.sync);
  const settings = useAppStore((state) => state.settings);
  const saveSyncConfig = useAppStore((state) => state.saveSyncConfig);
  const setSyncPassphrase = useAppStore((state) => state.setSyncPassphrase);
  const setSyncWebdavPassword = useAppStore((state) => state.setSyncWebdavPassword);
  const testSyncConnection = useAppStore((state) => state.testSyncConnection);
  const runSync = useAppStore((state) => state.runSync);
  const cancelSync = useAppStore((state) => state.cancelSync);
  const previewRemote = useAppStore((state) => state.previewRemote);
  const applyRemote = useAppStore((state) => state.applyRemote);
  const syncPreview = useAppStore((state) => state.syncPreview);
  const runtime = useAppStore((state) => state.runtime);
  const [draft, setDraft] = useState<SyncSettings>(() => syncDefaultFromState(sync, settings.sync));
  const [webdavPassword, setWebdavPassword] = useState('');
  const [showWebdavPassword, setShowWebdavPassword] = useState(false);
  const [savingWebdav, setSavingWebdav] = useState(false);
  const [passphrase, setPassphrase] = useState('');
  const [showPassphrase, setShowPassphrase] = useState(false);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<{ ok: boolean; message: string } | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [applying, setApplying] = useState(false);
  const stamp = sync ? JSON.stringify(sync.settings) : JSON.stringify(settings.sync);

  useEffect(() => {
    try {
      const parsed = JSON.parse(stamp) as SyncSettings;
      setDraft(parsed);
    } catch {
      // Keep the in-progress draft.
    }
  }, [stamp]);

  const updateDraft = <K extends keyof SyncSettings>(key: K, value: SyncSettings[K]) => {
    setDraft((current) => ({ ...current, [key]: value }));
    setTestResult(null);
  };

  const handleSave = async () => {
    setSaving(true);
    setTestResult(null);
    try {
      const saved = await saveSyncConfig(draft);
      if (saved) setDraft(saved.settings);
    } finally {
      setSaving(false);
    }
  };

  const handleTest = async () => {
    setTesting(true);
    setTestResult(null);
    try {
      setTestResult(await testSyncConnection(draft, webdavPassword.trim() || undefined));
    } finally {
      setTesting(false);
    }
  };

  const handleWebdavPassword = async () => {
    if (!webdavPassword.trim() || savingWebdav) return;
    setSavingWebdav(true);
    try {
      const ok = await setSyncWebdavPassword(webdavPassword);
      if (ok) setWebdavPassword('');
    } finally {
      setSavingWebdav(false);
    }
  };

  const handlePassphrase = async () => {
    if (!passphrase.trim()) return;
    const ok = await setSyncPassphrase(passphrase);
    if (ok) setPassphrase('');
  };

  const handlePreview = async () => {
    setPreviewLoading(true);
    try {
      await previewRemote();
    } finally {
      setPreviewLoading(false);
    }
  };

  const handleApply = async (previewId?: string | null) => {
    setApplying(true);
    try {
      await applyRemote(previewId);
    } finally {
      setApplying(false);
    }
  };

  const running = Boolean(sync?.running);
  const hasPassphrase = Boolean(sync?.has_passphrase);
  const hasWebdavPassword = Boolean(sync?.has_webdav_password);
  const progress = Math.max(0, Math.min(100, sync?.progress ?? 0));
  const syncStatusLabel = running ? tx('同步中', 'Syncing', '同期中') : sync?.settings.enabled ? tx('自动同步已开启', 'Auto Sync On', '自動同期オン') : tx('同步未启用', 'Sync Off', '同期オフ');
  const lastSyncAt = sync?.settings.last_sync_at ?? draft.last_sync_at;

  return (
    <SettingsCard
      id="settings-sync"
      icon={CloudCog}
      title={tx('WebDAV 同步', 'WebDAV Sync', 'WebDAV 同期')}
      description={tx('在设备之间同步设置、收藏与歌单；口令与凭据保护由同步层独立处理。', 'Sync settings, favorites & playlists securely across devices.', '設定・お気に入り・プレイリストを端末間で安全に同期。')}
      aside={
        <span className={cx('status-badge', running ? 'tone-info' : sync?.settings.enabled ? 'tone-ok' : 'tone-muted')}>
          <span className={cx('status-dot', running ? 'is-blue is-pulsing' : sync?.settings.enabled ? 'is-green' : 'is-gray')} />
          {syncStatusLabel}
        </span>
      }
    >
      <div className="sync-enable-row">
        <div>
          <strong>{tx('启用 WebDAV 同步', 'Enable WebDAV Sync', 'WebDAV 同期を有効化')}</strong>
          <p>{tx('关闭后仍保留配置与上次同步状态，只是不会自动运行。', 'Keeps your configuration and last sync state when disabled.', '無効にしても設定と最終同期状態は保持されます。')}</p>
        </div>
        <Toggle checked={draft.enabled} onChange={(next) => updateDraft('enabled', next)} label={tx('启用 WebDAV 同步', 'Enable WebDAV Sync', 'WebDAV 同期を有効化')} />
      </div>

      <div className="sync-form-grid">
        <div className="settings-field sync-field-wide">
          <label htmlFor="sync-url">{tx('WebDAV 地址', 'WebDAV URL', 'WebDAV URL')}</label>
          <input
            id="sync-url"
            type="url"
            value={draft.url}
            onChange={(event) => updateDraft('url', event.target.value)}
            placeholder="https://dav.example.com/remote.php/dav/files/me"
            spellCheck={false}
            autoComplete="off"
          />
          <p>{tx('支持 Nextcloud、坚果云、群晖 WebDAV 等标准 WebDAV 服务。', 'Supports Nextcloud, Nutstore, Synology and any standard WebDAV server.', 'Nextcloud・堅果雲・Synology などの標準 WebDAV に対応。')}</p>
        </div>
        <div className="settings-field">
          <label htmlFor="sync-username">{tx('用户名', 'Username', 'ユーザー名')}</label>
          <input id="sync-username" type="text" value={draft.username} onChange={(event) => updateDraft('username', event.target.value)} placeholder={tx('WebDAV 账号', 'WebDAV account', 'WebDAV アカウント')} autoComplete="off" spellCheck={false} />
        </div>
        <div className="settings-field">
          <label htmlFor="sync-root">{tx('远端根目录', 'Remote Root', 'リモートルート')}</label>
          <input id="sync-root" type="text" value={draft.root_path} onChange={(event) => updateDraft('root_path', event.target.value)} placeholder="linxi" autoComplete="off" spellCheck={false} />
        </div>
      </div>

      <div className="sync-passphrase-row">
        <div className="sync-passphrase-info">
          <span className={cx('sync-passphrase-icon', hasWebdavPassword && 'is-ready')}><Lock size={17} /></span>
          <div>
            <strong>{tx('WebDAV 访问密码', 'WebDAV Password', 'WebDAV パスワード')} <span className={cx('sync-pass-badge', hasWebdavPassword && 'is-ready')}>{hasWebdavPassword ? tx('已保存', 'Saved', '保存済') : tx('待设置', 'Not set', '未設定')}</span></strong>
            <p>{tx('与 WebDAV 用户名配合使用，可使用应用专用密码。密码只保存在本机凭据保险库，不写入同步配置。', 'Used with your WebDAV username (app passwords supported). Stored only in the local credential vault.', 'WebDAV ユーザー名と組み合わせて使用します。認証情報はローカルの安全な保管庫にのみ保存されます。')}</p>
          </div>
        </div>
        <div className="sync-passphrase-form">
          <div className="provider-input-wrap">
            <input
              type={showWebdavPassword ? 'text' : 'password'}
              value={webdavPassword}
              onChange={(event) => setWebdavPassword(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === 'Enter') void handleWebdavPassword();
              }}
              placeholder={hasWebdavPassword ? tx('已安全保存，输入新密码可更换', 'Saved securely; enter a new password to replace', '保存済。新しいパスワードで更新') : tx('输入 WebDAV 密码或应用专用密码', 'Enter WebDAV or app password', 'WebDAV またはアプリパスワードを入力')}
              aria-label={tx('WebDAV 访问密码', 'WebDAV Password', 'WebDAV パスワード')}
              autoComplete="new-password"
            />
            <button type="button" className="provider-input-eye" onClick={() => setShowWebdavPassword((value) => !value)} aria-label={showWebdavPassword ? tx('隐藏 WebDAV 密码', 'Hide WebDAV password', 'パスワードを隠す') : tx('显示 WebDAV 密码', 'Show WebDAV password', 'パスワードを表示')}>
              {showWebdavPassword ? <EyeOff size={15} /> : <Eye size={15} />}
            </button>
          </div>
          <button type="button" className="sonora-btn is-soft is-sm" onClick={() => void handleWebdavPassword()} disabled={!webdavPassword.trim() || savingWebdav}>
            {savingWebdav ? tx('保存中…', 'Saving…', '保存中…') : tx('保存密码', 'Save Password', 'パスワード保存')}
          </button>
        </div>
      </div>

      <div className="sync-passphrase-row">
        <div className="sync-passphrase-info">
          <span className={cx('sync-passphrase-icon', hasPassphrase && 'is-ready')}><KeyRound size={17} /></span>
          <div>
            <strong>{tx('端到端同步口令', 'E2E Sync Passphrase', 'E2E 同期パスフレーズ')} <span className={cx('sync-pass-badge', hasPassphrase && 'is-ready')}>{hasPassphrase ? tx('已设置', 'Set', '設定済') : tx('未设置', 'Not set', '未設定')}</span></strong>
            <p>{tx('用于加密同步载荷。口令只保存在本机安全存储，不会上传，也无法从服务器找回。', 'Used to encrypt synced credential payloads. Stored locally only and cannot be recovered from the server.', '同期される認証情報の暗号化に使用します。ローカルにのみ保存され、サーバーから復元できません。')}</p>
          </div>
        </div>
        <div className="sync-passphrase-form">
          <div className="provider-input-wrap">
            <input
              type={showPassphrase ? 'text' : 'password'}
              value={passphrase}
              onChange={(event) => setPassphrase(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === 'Enter') void handlePassphrase();
              }}
              placeholder={hasPassphrase ? tx('输入新口令以更换（至少 8 位）', 'Enter new passphrase (min 8 chars)', '新しいパスフレーズ（8文字以上）') : tx('设置同步口令（至少 8 位）', 'Set passphrase (min 8 chars)', 'パスフレーズを設定（8文字以上）')}
              aria-label={tx('同步口令', 'Sync passphrase', '同期パスフレーズ')}
              autoComplete="new-password"
            />
            <button type="button" className="provider-input-eye" onClick={() => setShowPassphrase((value) => !value)} aria-label={showPassphrase ? tx('隐藏口令', 'Hide passphrase', 'パスフレーズを隠す') : tx('显示口令', 'Show passphrase', 'パスフレーズを表示')}>
              {showPassphrase ? <EyeOff size={15} /> : <Eye size={15} />}
            </button>
          </div>
          <button type="button" className="sonora-btn is-soft is-sm" onClick={() => void handlePassphrase()} disabled={!passphrase.trim()}>
            {tx('设置口令', 'Set Passphrase', '設定')}
          </button>
        </div>
      </div>

      <div className="settings-subsection">
        <div className="settings-sub-head"><h4>{tx('同步内容', 'Sync Scope', '同期対象')}</h4><span>{tx('按需选择，凭据同步默认关闭', 'Select items; credential sync defaults OFF', '項目を選択（認証情報同期は既定オフ）')}</span></div>
        <div className="sync-toggle-grid">
          <SwitchRow title={tx('设置与外观', 'Settings & Appearance', '設定と外観')} description={tx('主题、强调色、歌词窗与音源公开配置', 'Theme, accent, lyrics window & non-secret source config', 'テーマ・アクセント・歌詞窓・公開音源設定')} checked={draft.sync_settings} onChange={(next) => updateDraft('sync_settings', next)} />
          <SwitchRow title={tx('用户状态', 'User State', 'ユーザー状態')} description={tx('收藏、播放队列、最近播放与歌单', 'Favorites, queue, recent plays & playlists', 'お気に入り・キュー・再生履歴・プレイリスト')} checked={draft.sync_user_state} onChange={(next) => updateDraft('sync_user_state', next)} />
          <SwitchRow title={tx('曲库快照', 'Library Snapshot', 'ライブラリ控え')} description={tx('曲目元数据索引；不上传任何音频文件', 'Metadata index only; no audio files uploaded', 'メタデータのみ（音声ファイルは送信しません）')} checked={draft.sync_library_snapshot} onChange={(next) => updateDraft('sync_library_snapshot', next)} />
          <SwitchRow title={tx('加密凭据索引', 'Encrypted Credentials', '暗号化認証情報')} description={tx('仅同步加密后的凭据引用，建议只在自己的服务器启用', 'Encrypted vault only; use only on self-hosted servers', '暗号化データのみ（自己ホスト環境推奨）')} checked={draft.sync_credentials} onChange={(next) => updateDraft('sync_credentials', next)} />
        </div>
      </div>

      <div className="sync-config-actions">
        <button type="button" className="sonora-btn is-primary is-sm" onClick={() => void handleSave()} disabled={saving}>
          {saving ? <RefreshCw size={14} className="animate-spin" /> : <Check size={15} />} {tx('保存同步配置', 'Save Sync Config', '同期設定を保存')}
        </button>
        <button type="button" className="sonora-btn is-soft is-sm" onClick={() => void handleTest()} disabled={testing}>
          {testing ? <RefreshCw size={14} className="animate-spin" /> : <Wifi size={15} />} {testing ? tx('正在测试连接…', 'Testing…', '接続テスト中…') : tx('测试连接', 'Test Connection', '接続テスト')}
        </button>
        {testResult && (
          <div className={cx('sync-test-result', testResult.ok ? 'is-ok' : 'is-bad')} role="status">
            {testResult.ok ? <CheckCircle2 size={15} /> : <CircleAlert size={15} />}
            <span>{testResult.message}</span>
          </div>
        )}
      </div>

      <div className="sync-run-panel">
        <div className="sync-run-head">
          <div>
            <h4><UploadCloud size={16} /> {tx('手动同步', 'Manual Sync', '手動同期')}</h4>
            <p>{runtime === 'demo' ? tx('浏览器演示使用模拟进度与远端变更，不会发起真实网络请求。', 'Browser demo uses simulated sync progress without real network requests.', 'デモモードは擬似進捗を表示します。') : tx('同步前可先预览远端变更，再决定是否应用。', 'Preview remote changes before applying.', '適用前にリモート変更をプレビューできます。')}</p>
          </div>
          <div className="sync-run-actions">
            {running ? (
              <button type="button" className="sonora-btn is-danger-soft is-sm" onClick={() => void cancelSync()}><span className="stop-square" /> {tx('取消同步', 'Cancel Sync', '同期を中止')}</button>
            ) : (
              <button type="button" className="sonora-btn is-primary is-sm" onClick={() => void runSync()}><FolderSync size={15} /> {tx('立即同步', 'Sync Now', '今すぐ同期')}</button>
            )}
            <button type="button" className="sonora-btn is-soft is-sm" onClick={() => void handlePreview()} disabled={previewLoading || running || !draft.url.trim()}>
              {previewLoading ? <RefreshCw size={14} className="animate-spin" /> : <Eye size={15} />} {previewLoading ? tx('正在获取预览…', 'Loading preview…', 'プレビュー取得中…') : tx('预览远端变更', 'Preview Remote', '変更をプレビュー')}
            </button>
          </div>
        </div>

        {(running || progress > 0) && (
          <div className="sync-progress">
            <div className="sync-progress-label">
              <span>{sync?.message || (running ? tx('正在同步…', 'Syncing…', '同期中…') : tx('等待同步', 'Waiting', '待機中'))}</span>
              <strong>{Math.round(progress)}%</strong>
            </div>
            <div className="sync-progress-track" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(progress)} aria-label={tx('同步进度', 'Sync progress', '同期進捗')}>
              <span style={{ width: `${progress}%` }} className={running ? 'is-running' : ''} />
            </div>
          </div>
        )}

        <div className="sync-meta-grid">
          <div><span>{tx('上次同步', 'Last Sync', '最終同期')}</span><strong>{formatDateTime(lastSyncAt)}</strong></div>
          <div><span>{tx('远端版本', 'Remote Rev', 'リモート版')}</span><strong>{sync?.settings.remote_etag ? sync.settings.remote_etag.replace(/"/g, '') : tx('尚未建立', 'None', '未作成')}</strong></div>
          <div><span>{tx('最近结果', 'Last Result', '最新結果')}</span><strong>{sync?.last_result || sync?.message || tx('尚无同步记录', 'No sync history', '同期履歴なし')}</strong></div>
        </div>
        {(sync?.settings.last_error || sync?.last_result) && (
          <p className={cx('sync-last-result', sync?.settings.last_error && 'is-error')}>{sync?.settings.last_error ?? sync?.last_result}</p>
        )}
      </div>

      {syncPreview && (
        <div className="sync-preview-panel">
          <div className="sync-preview-head">
            <div>
              <p className="sonora-eyebrow">REMOTE PREVIEW</p>
              <h4>{tx('远端变更预览', 'Remote Changes Preview', 'リモート変更プレビュー')} {runtime === 'demo' && <span>{tx('演示数据', 'Demo', 'デモ')}</span>}</h4>
            </div>
            <div className="sync-preview-counts">
              <span className="is-download">{tx('下载', 'Download', 'ダウンロード')} <strong>{syncPreview.downloads}</strong></span>
              <span className="is-upload">{tx('上传', 'Upload', 'アップロード')} <strong>{syncPreview.uploads}</strong></span>
              <span className="is-conflict">{tx('冲突', 'Conflict', '競合')} <strong>{syncPreview.conflicts}</strong></span>
            </div>
          </div>
          <div className="sync-preview-list">
            {syncPreview.items.length === 0 && <p className="sync-preview-empty">{tx('远端与本地已经一致，没有需要应用的变更。', 'Remote and local are already in sync.', 'リモートとローカルは既に一致しています。')}</p>}
            {syncPreview.items.map((item, index) => (
              <div key={`${item.label}-${index}`} className={cx('sync-preview-item', `is-${item.kind}`)}>
                <span className="sync-preview-item-kind">{item.kind === 'download' ? tx('下载', 'Download', 'ダウンロード') : item.kind === 'upload' ? tx('上传', 'Upload', 'アップロード') : tx('冲突', 'Conflict', '競合')}</span>
                <span className="sync-preview-item-main"><strong>{item.label}</strong><small>{item.detail ?? ''}</small></span>
              </div>
            ))}
          </div>
          <div className="sync-preview-actions">
            <p>{syncPreview.message || tx('确认后将按默认策略合并：较新的本机版本优先，下载项合并到本地。', 'Confirm to merge using default rules: newer changes win and downloads merge locally.', '既定ルールでマージします：新しい変更を優先し、ダウンロード項目をローカルへ統合します。')}</p>
            <button type="button" className="sonora-btn is-primary is-sm" onClick={() => void handleApply(syncPreview.preview_id)} disabled={applying}>
              {applying ? <RefreshCw size={14} className="animate-spin" /> : <Check size={15} />} {applying ? tx('正在应用…', 'Applying…', '適用中…') : tx('应用远端变更', 'Apply Remote Changes', 'リモート変更を適用')}
            </button>
          </div>
        </div>
      )}
    </SettingsCard>
  );
}

export function ScanSyncSection() {
  return (
    <div id="settings-scan-sync" className="settings-stack settings-section">
      <ScanCard />
      <SyncCard />
    </div>
  );
}

// ── Playback & core ────────────────────────────────────────────────────────

