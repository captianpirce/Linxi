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

import { SettingsCard } from './shared';

function AlignGlyph() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
      <path d="M4 7h16M4 12h16M4 17h10" />
    </svg>
  );
}

// ── Providers ──────────────────────────────────────────────────────────────

function channelForSubtype(subtype: ProviderSubtype): CloudChannel | null {
  const found = (Object.keys(CLOUD_CHANNEL_SUBTYPE) as CloudChannel[]).find((channel) => CLOUD_CHANNEL_SUBTYPE[channel] === subtype);
  return found ?? null;
}

function providerIcon(provider: ProviderConfig): LucideIcon {
  if (provider.category === 'local') return HardDrive;
  if (provider.category === 'nas') return provider.subtype === 'webdav_nas' ? Server : Wifi;
  return Cloud;
}

function canPickFolder(provider: ProviderConfig): boolean {
  return !['smb', 'tianyi', 'mobile_cloud'].includes(provider.subtype);
}

function providerSummary(provider: ProviderConfig): string {
  const config = provider.config;
  switch (provider.subtype) {
    case 'local':
      return String(config.path ?? config.root_paths ?? '未设置目录');
    case 'smb':
      return `${config.host ?? '—'}:${config.port ?? 445} / ${config.share ?? '—'}`;
    case 'smb_mounted':
      return String(config.mount_path ?? '未设置挂载点');
    case 'webdav_nas':
    case 'webdav_cloud': {
      const base = String(config.base_url ?? config.url ?? '未设置地址');
      const root = String(config.root_path ?? '/');
      return root && root !== '/' ? `${base} · ${root}` : base;
    }
    case 'google_drive': {
      const root = String(config.root_path ?? config.root_folder ?? '');
      return root ? `目录 ${root}` : '未限定目录（连接后可点右侧选目录）';
    }
    default: {
      const root = String(config.root_path ?? '');
      return root ? `目录 ${root}` : '根目录（连接后可点右侧选目录）';
    }
  }
}

function ProviderStatusBadge({ provider }: { provider: ProviderConfig }) {
  const { tx } = useI18n();
  const tone = provider.enabled ? onlineTone(provider.online_state) : 'muted';
  const label = provider.enabled ? ONLINE_LABEL[provider.online_state] ?? provider.online_state : tx('已停用', 'Disabled', '無効');
  const dot = tone === 'ok' ? 'is-green' : tone === 'bad' ? 'is-red' : tone === 'warn' ? 'is-orange' : 'is-gray';
  return (
    <span className={cx('status-badge', `tone-${tone}`)} title={provider.last_check_at ? `${tx('最近检测', 'Last checked', '最終確認')} ${formatRelativeTime(provider.last_check_at)}` : tx('尚未检测', 'Not checked yet', '未確認')}>
      <span className={cx('status-dot', dot)} />
      {label}
    </span>
  );
}

function ProviderRow({ provider }: { provider: ProviderConfig }) {
  const { tx } = useI18n();
  const openProviderModal = useAppStore((state) => state.openProviderModal);
  const openFolderPicker = useAppStore((state) => state.openFolderPicker);
  const checkProvider = useAppStore((state) => state.checkProvider);
  const toggleProviderEnabled = useAppStore((state) => state.toggleProviderEnabled);
  const removeProvider = useAppStore((state) => state.removeProvider);
  const requestConfirm = useAppStore((state) => state.requestConfirm);
  const Icon = providerIcon(provider);

  const confirmRemove = () => {
    requestConfirm({
      title: tx(`移除「${provider.display_name}」？`, `Remove "${provider.display_name}"?`, `「${provider.display_name}」を削除しますか？`),
      message: tx('该通道的配置与安全凭据会一并移除，已扫描入库的曲目不会自动删除。', 'Channel configuration and credentials will be removed. Scanned tracks remain in your library.', '設定と認証情報を削除します。スキャン済み楽曲はライブラリに残ります。'),
      confirmLabel: tx('移除通道', 'Remove', '削除'),
      danger: true,
      onConfirm: async () => {
        await removeProvider(provider.id);
      },
    });
  };

  return (
    <div className={cx('provider-row', !provider.enabled && 'is-disabled')}>
      <span className={`provider-row-icon is-${provider.category}`}><Icon size={19} /></span>
      <div className="provider-row-main">
        <div className="provider-row-title-line">
          <strong>{provider.display_name}</strong>
          <span className="provider-type-pill">{SUBTYPE_LABEL[provider.subtype] ?? provider.subtype}</span>
          <ProviderStatusBadge provider={provider} />
        </div>
        <p className="provider-row-summary" title={providerSummary(provider)}>{providerSummary(provider)}</p>
        <small>
          {provider.last_check_at ? `${tx('检测于', 'Checked', '確認')} ${formatRelativeTime(provider.last_check_at)}` : tx('尚未检测连接', 'Not checked yet', '未確認')}
          {provider.has_credentials ? tx(' · 凭据已配置', ' · Credentials saved', ' · 認証情報あり') : provider.category === 'local' ? '' : tx(' · 尚未配置凭据', ' · No credentials', ' · 認証情報なし')}
        </small>
      </div>
      <div className="provider-row-actions">
        <Toggle size="sm" checked={provider.enabled} onChange={(next) => void toggleProviderEnabled(provider.id, next)} label={`${provider.enabled ? tx('停用', 'Disable', '無効化') : tx('启用', 'Enable', '有効化')} ${provider.display_name}`} />
        {canPickFolder(provider) && (
          <button type="button" className="sonora-icon-btn is-soft" onClick={() => openFolderPicker(provider.id)} aria-label={`${tx('选择', 'Pick folder for', 'フォルダ選択')} ${provider.display_name}`} title={tx('选择扫描目录', 'Select scan folders', 'スキャンフォルダを選択')}>
            <FolderOpen size={15} />
          </button>
        )}
        <button type="button" className="sonora-icon-btn is-soft" onClick={() => void checkProvider(provider.id)} aria-label={`${tx('检测', 'Check', '確認')} ${provider.display_name}`} title={tx('检测连接', 'Check connection', '接続確認')}>
          <RefreshCw size={15} />
        </button>
        <button type="button" className="sonora-icon-btn is-soft" onClick={() => openProviderModal({ providerId: provider.id })} aria-label={`${tx('配置', 'Configure', '設定')} ${provider.display_name}`} title={tx('配置', 'Configure', '設定')}>
          <Settings2 size={16} />
        </button>
        {provider.category !== 'local' && (
          <button type="button" className="sonora-icon-btn is-soft is-danger-soft" onClick={confirmRemove} aria-label={`${tx('移除', 'Remove', '削除')} ${provider.display_name}`} title={tx('移除', 'Remove', '削除')}>
            <Trash2 size={15} />
          </button>
        )}
      </div>
    </div>
  );
}

function CloudChannelCard({ channel }: { channel: CloudChannel }) {
  const { tx } = useI18n();
  const providers = useAppStore((state) => state.providers);
  const channels = useAppStore((state) => state.cloudChannels);
  const openProviderModal = useAppStore((state) => state.openProviderModal);
  const openFolderPicker = useAppStore((state) => state.openFolderPicker);
  const checkProvider = useAppStore((state) => state.checkProvider);
  const removeProvider = useAppStore((state) => state.removeProvider);
  const requestConfirm = useAppStore((state) => state.requestConfirm);
  const subtype = CLOUD_CHANNEL_SUBTYPE[channel];
  const instances = providers.filter((p) => p.category === 'cloud' && p.subtype === subtype);
  const status = channels.find((c) => c.channel === channel);
  const color = CHANNEL_COLORS[channel];
  const label = CLOUD_CHANNEL_LABEL[channel];
  const anyOnline = instances.some((p) => p.enabled && p.online_state === 'online');
  const configured = instances.length > 0 || Boolean(status?.configured);
  const glyph = channel === 'pan115' ? '115' : channel === 'pan123' ? '123' : channel === 'google_drive' ? 'G' : channel === 'webdav' ? 'W' : label.slice(0, 1);

  const confirmRemove = (provider: ProviderConfig) => {
    requestConfirm({
      title: tx(`断开「${provider.display_name}」？`, `Disconnect "${provider.display_name}"?`, `「${provider.display_name}」を切断しますか？`),
      message: tx('云盘配置与授权凭据会被移除，本地已扫描的曲目不会自动删除。', 'Cloud config and auth tokens will be removed. Scanned tracks remain in your library.', 'クラウド設定と認証情報を削除します。スキャン済み楽曲は保持されます。'),
      confirmLabel: tx('断开并移除', 'Disconnect', '切断して削除'),
      danger: true,
      onConfirm: async () => {
        await removeProvider(provider.id);
      },
    });
  };

  return (
    <article className={cx('cloud-card', anyOnline && 'is-online', !configured && 'is-unconfigured')} style={{ '--channel-color': color } as React.CSSProperties}>
      <div className="cloud-card-top">
        <span className="cloud-card-logo">{glyph}</span>
        <div className="min-w-0 flex-1">
          <h4>{label}</h4>
          <p>
            <span className={cx('status-dot', anyOnline ? 'is-green' : configured ? 'is-orange' : 'is-gray')} />
            {anyOnline ? tx(`${instances.length} 个实例 · 在线`, `${instances.length} online`, `${instances.length} 件オンライン`) : configured ? tx(`${instances.length} 个实例 · 待连接或授权`, `${instances.length} · Needs auth/check`, `${instances.length} 件 · 認証/確認待ち`) : tx('未配置', 'Not configured', '未設定')}
          </p>
        </div>
      </div>

      {instances.length > 0 ? (
        <div className="cloud-instance-list">
          {instances.map((provider) => (
            <div key={provider.id} className="cloud-instance-row">
              <button type="button" className="cloud-instance-main" onClick={() => openProviderModal({ providerId: provider.id })} title={tx('配置这个云盘实例', 'Configure instance', 'インスタンスを設定')}>
                <span className={cx('status-dot', !provider.enabled ? 'is-gray' : provider.online_state === 'online' ? 'is-green' : provider.online_state === 'auth_required' ? 'is-orange' : 'is-blue')} />
                <span className="truncate">{provider.display_name}</span>
                <ChevronRight size={14} className="ml-auto shrink-0 opacity-45" />
              </button>
              {canPickFolder(provider) && (
                <button type="button" className="cloud-instance-btn" onClick={() => openFolderPicker(provider.id)} aria-label={`${tx('选择目录', 'Pick folder', 'フォルダ選択')} ${provider.display_name}`} title={tx('选择扫描目录', 'Select scan folders', 'スキャンフォルダを選択')}>
                  <FolderOpen size={13} />
                </button>
              )}
              <button type="button" className="cloud-instance-btn" onClick={() => void checkProvider(provider.id)} aria-label={`${tx('检测', 'Check', '確認')} ${provider.display_name}`} title={tx('检测连接', 'Check connection', '接続確認')}>
                <RefreshCw size={13} />
              </button>
              <button type="button" className="cloud-instance-btn is-danger" onClick={() => confirmRemove(provider)} aria-label={`${tx('移除', 'Remove', '削除')} ${provider.display_name}`} title={tx('移除', 'Remove', '削除')}>
                <Trash2 size={13} />
              </button>
            </div>
          ))}
        </div>
      ) : (
        <p className="cloud-card-empty">{tx('连接后即可扫描网盘中的音乐，并参与多源自动选源。', 'Connect to scan cloud music and enable automatic multi-source fallback.', '接続するとクラウド音楽をスキャンし自動マルチソース選択に参加します。')}</p>
      )}

      <button type="button" className="cloud-card-add" onClick={() => openProviderModal({ subtype })}>
        {configured ? <><Plus size={14} /> {tx('添加实例', 'Add Instance', 'インスタンス追加')}</> : <><CloudCog size={14} /> {tx('配置并连接', 'Configure & Connect', '設定して接続')}</>}
      </button>
    </article>
  );
}

export function ProvidersSection() {
  const { tx } = useI18n();
  const providers = useAppStore((state) => state.providers);
  const descriptors = useAppStore((state) => state.descriptors);
  const openProviderModal = useAppStore((state) => state.openProviderModal);
  const checkAllProviders = useAppStore((state) => state.checkAllProviders);
  const [checkingAll, setCheckingAll] = useState(false);
  const localNas = providers.filter((p) => p.category === 'local' || p.category === 'nas');
  const onlineCloud = useAppStore((state) => state.cloudChannels.filter((c) => c.online).length);

  const runCheckAll = async () => {
    setCheckingAll(true);
    await checkAllProviders();
    setCheckingAll(false);
  };

  return (
    <div className="settings-stack">
      <section id="settings-providers" className="settings-card settings-section">
        <header className="settings-card-head">
          <div className="settings-card-title-wrap">
            <span className="settings-card-icon"><Layers3 size={19} /></span>
            <div>
              <h3>{tx('音源与通道', 'Sources & Channels', '音源とチャンネル')}</h3>
              <p>{tx('本地、家庭 NAS 与七家网盘统一管理；同一首歌的多个来源会被自动识别为多源。', 'Unified local, home NAS & 7 cloud drives with auto multi-source matching.', 'ローカル・NAS・7大クラウドを一元管理し自動統合します。')}</p>
            </div>
          </div>
          <div className="settings-inline-aside">
            <button type="button" className="sonora-btn is-soft is-sm" onClick={() => void runCheckAll()} disabled={checkingAll}>
              <RefreshCw size={14} className={checkingAll ? 'animate-spin' : ''} /> {tx('检测全部', 'Check All', 'すべて検証')}
            </button>
            <button type="button" className="sonora-btn is-primary is-sm" onClick={() => openProviderModal({})}>
              <Plus size={15} /> {tx('添加音源', 'Add Source', '音源を追加')}
            </button>
          </div>
        </header>
        <div className="settings-card-body">
          <div className="settings-subsection">
            <div className="settings-sub-head">
              <h4><HardDrive size={16} /> {tx('本地与 NAS 通道', 'Local & NAS Channels', 'ローカル・NAS チャンネル')}</h4>
              <span>{tx(`${localNas.filter((p) => p.enabled && p.online_state === 'online').length} 个通道在线`, `${localNas.filter((p) => p.enabled && p.online_state === 'online').length} online`, `${localNas.filter((p) => p.enabled && p.online_state === 'online').length} オンライン`)}</span>
            </div>
            <div className="provider-list">
              {localNas.map((provider) => <ProviderRow key={provider.id} provider={provider} />)}
              {localNas.length === 0 && (
                <div className="provider-empty-row">
                  <HardDrive size={21} />
                  <div><strong>{tx('还没有本地或 NAS 通道', 'No local or NAS channels yet', 'ローカルまたは NAS チャンネルがありません')}</strong><p>{tx('本地目录无需任何服务器；SMB、WebDAV 或已挂载目录都可以作为家庭 NAS 接入。', 'Local folders need no server; SMB, WebDAV or mounted paths work for home NAS.', 'ローカルフォルダはサーバー不要。SMB・WebDAV・マウントパスも利用できます。')}</p></div>
                  <button type="button" className="sonora-btn is-primary is-sm" onClick={() => openProviderModal({ subtype: 'local' })}><Plus size={14} /> {tx('添加本地目录', 'Add Local Folder', 'ローカルフォルダを追加')}</button>
                </div>
              )}
            </div>
            <div className="provider-quick-add">
              <span>{tx('快速添加：', 'Quick add:', 'クイック追加：')}</span>
              {(['local', 'smb', 'smb_mounted', 'webdav_nas'] as ProviderSubtype[]).map((subtype) => {
                const desc = descriptors.find((d) => d.subtype === subtype);
                return (
                  <button key={subtype} type="button" onClick={() => openProviderModal({ subtype })}>
                    <Plus size={12} /> {desc?.display_name ?? SUBTYPE_LABEL[subtype]}
                  </button>
                );
              })}
            </div>
          </div>
        </div>
      </section>

      <section id="settings-cloud" className="settings-card settings-section">
        <header className="settings-card-head">
          <div className="settings-card-title-wrap">
            <span className="settings-card-icon"><Cloud size={19} /></span>
            <div>
              <h3>{tx('统一网盘', 'Unified Cloud Drives', '統合クラウド')} <span className="settings-title-badge">{tx('7 家', '7', '7 種')}</span></h3>
              <p>{tx('115、夸克、天翼、123、移动云盘、Google Drive 与 WebDAV 共享同一套扫描、选源与播放链路。', '115, Quark, Tianyi, 123, Mobile Cloud, Google Drive & WebDAV share one unified scan and playback pipeline.', '115・Quark・Tianyi・123・Mobile Cloud・Google Drive・WebDAV を統合パイプラインで扱います。')}</p>
            </div>
          </div>
          <span className="status-badge tone-ok"><span className="status-dot is-green" /> {onlineCloud}/7 {tx('在线', 'online', 'オンライン')}</span>
        </header>
        <div className="settings-card-body">
          <div className="cloud-card-grid">
            {CLOUD_CHANNEL_ORDER.map((channel) => <CloudChannelCard key={channel} channel={channel} />)}
          </div>
          <div className="settings-demo-tip">
            <ShieldCheck size={15} />
            <span>{tx('各驱动的字段由后端 `providers_describe` 返回；密码、Cookie、刷新令牌等标记为 secret 的字段不会写入普通配置。', 'Secret fields (passwords, cookies, refresh tokens) are stored exclusively in the local encrypted vault.', 'パスワード・Cookie・トークン等の機密項目はローカル暗号化保管庫にのみ保存されます。')}</span>
          </div>
        </div>
      </section>
    </div>
  );
}

// ── Scan and Sync ──────────────────────────────────────────────────────────

