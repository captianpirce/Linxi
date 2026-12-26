import { useEffect, useRef, useState } from 'react';
import {
  ChevronRight,
  FolderOpen,
  HardDrive,
  LoaderCircle,
  Play,
  RefreshCw,
} from 'lucide-react';
import { api } from '../lib/api';
import { useI18n } from '../lib/i18n';
import { useAppStore } from '../store/useAppStore';
import type { RemoteDirEntry } from '../types';
import { humanizeError } from '../lib/format';
import { Modal } from './ui';

interface Crumb {
  key: string;
  name: string;
}

const ID_ROOT_SUBTYPES = new Set(['pan115', 'quark', 'pan123', 'google_drive']);

export function FolderPickerModal() {
  const { tx } = useI18n();
  const picker = useAppStore((state) => state.folderPicker);
  const providers = useAppStore((state) => state.providers);
  const close = useAppStore((state) => state.closeFolderPicker);
  const saveProvider = useAppStore((state) => state.saveProvider);
  const startScan = useAppStore((state) => state.startScan);
  const pushToast = useAppStore((state) => state.pushToast);

  const provider = picker ? providers.find((p) => p.id === picker.providerId) ?? null : null;
  const isLocalLike = provider?.subtype === 'local' || provider?.subtype === 'smb_mounted';
  const usesIdRoot = provider ? ID_ROOT_SUBTYPES.has(provider.subtype) : false;

  const [crumbs, setCrumbs] = useState<Crumb[]>([{ key: '', name: tx('根目录', 'Root', 'ルート') }]);
  const [entries, setEntries] = useState<RemoteDirEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [localPath, setLocalPath] = useState('');
  const reqSeqRef = useRef(0);

  const normalizeLocalPath = (raw: string): string => {
    const trimmed = raw.trim().replace(/^["']|["']$/g, '');
    if (/^smb:\/\//i.test(trimmed)) {
      const rest = trimmed.replace(/^smb:\/\//i, '');
      const withoutAuth = rest.includes('@') ? rest.slice(rest.indexOf('@') + 1) : rest;
      const cleaned = withoutAuth.replace(/^\/+|\/+$/g, '').replace(/\//g, '\\');
      return `\\\\${cleaned}`;
    }
    return raw;
  };

  const currentCrumb = crumbs[crumbs.length - 1] ?? { key: '', name: tx('根目录', 'Root', 'ルート') };
  const displayPath =
    crumbs.length <= 1
      ? '/'
      : `/${crumbs
          .slice(1)
          .map((c) => c.name)
          .join('/')}`;

  const loadDir = async (targetKey: string) => {
    if (!provider || isLocalLike) return;
    const seq = ++reqSeqRef.current;
    setLoading(true);
    setError(null);
    try {
      // Pass fromRoot=true so users can browse from the real NAS/cloud root
      // even when changing away from a previously selected subfolder.
      const dirs = await api.providersListDirs(provider.id, targetKey, true);
      if (seq !== reqSeqRef.current) return;
      setEntries(dirs);
    } catch (err) {
      if (seq !== reqSeqRef.current) return;
      setEntries([]);
      setError(humanizeError(err));
    } finally {
      if (seq === reqSeqRef.current) setLoading(false);
    }
  };

  useEffect(() => {
    if (!picker || !provider) return;
    setCrumbs([{ key: '', name: tx('根目录', 'Root', 'ルート') }]);
    setEntries([]);
    setError(null);
    if (isLocalLike) {
      const key = provider.subtype === 'local' ? 'path' : 'mount_path';
      setLocalPath(String(provider.config[key] ?? ''));
    } else {
      void loadDir('');
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [picker?.providerId]);

  if (!picker || !provider) return null;

  const enterDir = (dir: RemoteDirEntry) => {
    setCrumbs((prev) => [...prev, { key: dir.remote_key, name: dir.name }]);
    void loadDir(dir.remote_key);
  };

  const jumpToCrumb = (index: number) => {
    const target = crumbs[index];
    if (!target) return;
    setCrumbs((prev) => prev.slice(0, index + 1));
    void loadDir(target.key);
  };

  const pickNativeFolder = async () => {
    try {
      const picked = await api.systemPickFolder(localPath || null);
      if (picked) setLocalPath(picked);
    } catch (err) {
      pushToast('warning', tx('无法打开文件夹选择器', 'Cannot open folder picker', 'フォルダ選択を開けません'), humanizeError(err));
    }
  };

  const applySelection = async (scanNow: boolean) => {
    setSaving(true);
    try {
      const nextConfig: Record<string, unknown> = { ...provider.config };
      if (isLocalLike) {
        const trimmed = localPath.trim();
        if (!trimmed) {
          pushToast('warning', tx('请先选择目录', 'Select a folder first', '先にフォルダを選択してください'), tx('点击「系统浏览…」或直接填入路径', 'Click Browse… or enter a path', '「参照…」をクリックするかパスを入力してください'));
          setSaving(false);
          return;
        }
        if (provider.subtype === 'local') nextConfig.path = trimmed;
        else nextConfig.mount_path = trimmed;
      } else if (usesIdRoot) {
        const defaultRoot = provider.subtype === 'google_drive' ? 'root' : '0';
        nextConfig.root_id = currentCrumb.key || defaultRoot;
        nextConfig.root_path = displayPath;
      } else {
        // WebDAV NAS / Cloud
        nextConfig.root_path = displayPath;
      }

      await saveProvider(provider.id, {
        id: provider.id,
        category: provider.category,
        subtype: provider.subtype,
        display_name: provider.display_name,
        config: nextConfig,
        enabled: provider.enabled,
        priority: provider.priority,
        secrets: null,
      });

      close();
      if (scanNow) {
        await startScan({
          provider_id: provider.id,
          mode: 'incremental',
          folder: null,
          reread_tags: false,
        });
      }
    } catch (err) {
      pushToast('error', tx('保存目录失败', 'Failed to save folder', 'フォルダ保存に失敗しました'), humanizeError(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      open={Boolean(picker)}
      onClose={close}
      title={tx(`选择音乐目录 · ${provider.display_name}`, `Choose Music Folder · ${provider.display_name}`, `音楽フォルダを選択 · ${provider.display_name}`)}
      subtitle={tx('连接后可随时在此切换要扫描的文件夹，不影响已保存的登录凭据。', 'Switch the scanned folder anytime without affecting saved credentials.', '保存済みの認証情報に影響せず、いつでもスキャン対象フォルダを変更できます。')}
      size="md"
      footer={
        <>
          <span className="min-w-0 flex-1 truncate text-[11px] text-[var(--text-2)]">
            {isLocalLike ? tx(`已选：${localPath || '未选择'}`, `Selected: ${localPath || 'None'}`, `選択中：${localPath || '未選択'}`) : tx(`已选：${displayPath}`, `Selected: ${displayPath}`, `選択中：${displayPath}`)}
          </span>
          <button type="button" className="sonora-btn is-ghost is-sm" onClick={close} disabled={saving}>
            {tx('稍后再选', 'Later', '後で選択')}
          </button>
          <button type="button" className="sonora-btn is-soft is-sm" onClick={() => void applySelection(false)} disabled={saving}>
            {tx('设为目录', 'Set Folder', 'フォルダに設定')}
          </button>
          <button type="button" className="sonora-btn is-primary is-sm" onClick={() => void applySelection(true)} disabled={saving}>
            {saving ? <LoaderCircle size={14} className="animate-spin" /> : <Play size={14} fill="currentColor" />}
            {tx('设为目录并扫描', 'Set & Scan', '設定してスキャン')}
          </button>
        </>
      }
    >
      {isLocalLike ? (
        <div className="space-y-3">
          <div className="provider-input-row">
            <input
              type="text"
              className="sonora-input"
              value={localPath}
              onChange={(e) => {
                const next = normalizeLocalPath(e.target.value);
                if (next !== e.target.value) {
                  pushToast('info', tx('已转换为 Windows 网络路径', 'Converted to Windows UNC path', 'Windows ネットワークパスに変換しました'), next);
                }
                setLocalPath(next);
              }}
              placeholder={tx('例如 Z:\\Music、\\\\192.168.1.100\\music 或 smb://...', 'e.g. Z:\\Music, \\\\192.168.1.100\\music or smb://...', '例：Z:\\Music や \\\\192.168.1.100\\music')}
              spellCheck={false}
              autoComplete="off"
            />
            <button type="button" className="sonora-btn is-soft is-sm shrink-0" onClick={() => void pickNativeFolder()}>
              <HardDrive size={14} /> {tx('系统浏览…', 'Browse…', '参照…')}
            </button>
          </div>
          <p className="text-[11px] text-[var(--text-3)]">
            {tx('支持本地盘符、已映射 NAS 盘符（如 Z:\\）、UNC 路径（\\\\IP\\共享名）或直接粘贴 smb:// 地址（自动转换）。', 'Supports local drives, mapped NAS drives (e.g. Z:\\), UNC paths (\\\\IP\\Share), or smb:// URLs.', 'ローカルドライブ・割当済み NAS・UNC パス・smb:// URL に対応。')}
          </p>
        </div>
      ) : (
        <div className="dir-browser-panel" style={{ marginTop: 0 }}>
          <div className="dir-browser-head">
            <div className="flex min-w-0 flex-wrap items-center gap-0.5">
              {crumbs.map((crumb, idx) => (
                <span key={`${crumb.key}-${idx}`} className="inline-flex min-w-0 items-center gap-0.5">
                  {idx > 0 && <ChevronRight size={12} className="opacity-45" />}
                  <button
                    type="button"
                    className="sonora-btn is-ghost is-xs"
                    style={{ height: 22, padding: '0 6px', fontWeight: idx === crumbs.length - 1 ? 700 : 500 }}
                    onClick={() => jumpToCrumb(idx)}
                  >
                    {crumb.name}
                  </button>
                </span>
              ))}
            </div>
            <button
              type="button"
              className="sonora-btn is-ghost is-xs shrink-0"
              disabled={loading}
              onClick={() => void loadDir(currentCrumb.key)}
            >
              <RefreshCw size={12} className={loading ? 'animate-spin' : ''} /> {tx('刷新', 'Refresh', '更新')}
            </button>
          </div>

          {loading ? (
            <p className="dir-browser-tip flex items-center gap-2">
              <LoaderCircle size={13} className="animate-spin" /> {tx('正在读取目录列表…', 'Loading folders…', 'フォルダ一覧を読込中…')}
            </p>
          ) : error ? (
            <div className="dir-browser-tip is-err space-y-2">
              <p>{error}</p>
              <p className="text-[var(--text-3)]">{tx('请确认连接地址、账号密码或扫码授权是否有效后点击「刷新」重试。', 'Check URL, credentials or authorization, then click Refresh.', 'URL・認証情報を確認して「更新」を押してください。')}</p>
            </div>
          ) : entries.length === 0 ? (
            <p className="dir-browser-tip">{tx('当前目录下没有子文件夹，你可以直接点击下方「设为目录并扫描」扫描此目录中的音频。', 'No subfolders here. Click “Set & Scan” below to scan audio in this directory.', 'サブフォルダはありません。下の「設定してスキャン」でスキャンできます。')}</p>
          ) : (
            <div className="dir-browser-list" style={{ maxHeight: 280 }}>
              {entries.map((dir) => (
                <button
                  key={dir.remote_key}
                  type="button"
                  className="dir-browser-item"
                  onClick={() => enterDir(dir)}
                >
                  <FolderOpen size={14} />
                  <span className="truncate">{dir.name}</span>
                </button>
              ))}
            </div>
          )}
        </div>
      )}
    </Modal>
  );
}
