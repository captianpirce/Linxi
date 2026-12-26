import { useEffect, useState, type FormEvent } from 'react';
import {
  AlertTriangle,
  Check,
  CheckCircle2,
  Info,
  ListPlus,
  Plus,
  Sparkles,
  X,
  XCircle,
} from 'lucide-react';
import { useAppStore } from '../store/useAppStore';
import { useI18n } from '../lib/i18n';
import { cx } from '../lib/format';
import { Cover } from './Cover';
import { Modal } from './ui';

export function AddToPlaylistModal() {
  const { tx } = useI18n();
  const picker = useAppStore((state) => state.playlistPicker);
  const playlists = useAppStore((state) => state.playlists);
  const close = useAppStore((state) => state.closePlaylistPicker);
  const addTracksToPlaylist = useAppStore((state) => state.addTracksToPlaylist);
  const createPlaylist = useAppStore((state) => state.createPlaylist);
  const [addingId, setAddingId] = useState<string | null>(null);
  const [creating, setCreating] = useState(false);
  const [newName, setNewName] = useState('');
  const [newSaving, setNewSaving] = useState(false);

  useEffect(() => {
    if (!picker) {
      setAddingId(null);
      setCreating(false);
      setNewName('');
      setNewSaving(false);
    }
  }, [picker]);

  if (!picker) return null;
  const count = picker.trackIds.length;
  const subtitle = picker.label
    ? tx(`将「${picker.label}」添加到歌单`, `Add “${picker.label}” to a playlist`, `「${picker.label}」をリストに追加`)
    : tx(`将 ${count} 首曲目添加到歌单`, `Add ${count} tracks to a playlist`, `${count} 曲をリストに追加`);

  const handleAdd = async (playlistId: string) => {
    if (addingId) return;
    setAddingId(playlistId);
    try {
      await addTracksToPlaylist(playlistId, picker.trackIds);
      close();
    } catch {
      // Store emits a descriptive toast; leave the modal open for another choice.
    } finally {
      setAddingId(null);
    }
  };

  const handleCreate = async (event: FormEvent) => {
    event.preventDefault();
    const name = newName.trim();
    if (!name || newSaving) return;
    setNewSaving(true);
    try {
      const playlist = await createPlaylist(name, null, false);
      await addTracksToPlaylist(playlist.id, picker.trackIds);
      close();
    } catch {
      // Error toast already shown.
    } finally {
      setNewSaving(false);
    }
  };

  return (
    <Modal open onClose={close} title={tx('添加到歌单', 'Add to Playlist', 'プレイリストに追加')} subtitle={subtitle} size="md">
      <div className="picker-list">
        {playlists.length === 0 && !creating && (
          <div className="picker-empty">
            <span><ListPlus size={24} /></span>
            <h3>{tx('还没有歌单', 'No playlists yet', 'プレイリストがありません')}</h3>
            <p>{tx('新建一个歌单，把这首歌作为第一首收藏。', 'Create a playlist to save these tracks.', '新しいプレイリストを作成して追加しましょう。')}</p>
            <button type="button" className="sonora-btn is-primary is-sm" onClick={() => setCreating(true)}>
              <Plus size={15} /> {tx('新建歌单', 'New Playlist', '新規作成')}
            </button>
          </div>
        )}
        {playlists.map((playlist) => (
          <button
            key={playlist.id}
            type="button"
            className="picker-row"
            onClick={() => void handleAdd(playlist.id)}
            disabled={Boolean(addingId)}
          >
            <Cover seed={`playlist:${playlist.id}`} className="picker-row-cover" flat />
            <span className="picker-row-text">
              <strong>{playlist.name}</strong>
              <small>{playlist.track_count} {tx('首曲目', 'tracks', '曲')}{playlist.description ? ` · ${playlist.description}` : ''}</small>
            </span>
            <span className={cx('picker-row-action', addingId === playlist.id && 'is-loading')}>
              {addingId === playlist.id ? tx('添加中…', 'Adding…', '追加中…') : <><Plus size={15} /> {tx('添加', 'Add', '追加')}</>}
            </span>
          </button>
        ))}
      </div>

      <div className="picker-create">
        {creating ? (
          <form className="picker-create-form" onSubmit={handleCreate}>
            <input
              autoFocus
              type="text"
              value={newName}
              maxLength={48}
              onChange={(event) => setNewName(event.target.value)}
              placeholder={tx('新歌单名称', 'Playlist name', '新しいリスト名')}
              aria-label={tx('新歌单名称', 'Playlist name', '新しいリスト名')}
              onKeyDown={(event) => {
                if (event.key === 'Escape') {
                  event.stopPropagation();
                  setCreating(false);
                  setNewName('');
                }
              }}
            />
            <button type="submit" className="sonora-btn is-primary is-sm" disabled={!newName.trim() || newSaving}>
              {newSaving ? tx('创建中…', 'Creating…', '作成中…') : tx('新建并添加', 'Create & Add', '作成して追加')}
            </button>
            <button type="button" className="sonora-btn is-ghost is-sm" onClick={() => { setCreating(false); setNewName(''); }}>
              {tx('取消', 'Cancel', 'キャンセル')}
            </button>
          </form>
        ) : (
          <button type="button" className="picker-new-btn" onClick={() => setCreating(true)}>
            <span><Plus size={17} /></span>
            <span><strong>{tx('新建歌单并添加', 'Create New & Add', '新規作成して追加')}</strong><small>{tx('用一个新名字整理这几首曲目', 'Organize these tracks into a new playlist', '新しい名前で曲を整理')}</small></span>
          </button>
        )}
      </div>
    </Modal>
  );
}

export function ConfirmDialog() {
  const { tx } = useI18n();
  const dialog = useAppStore((state) => state.confirmDialog);
  const close = useAppStore((state) => state.closeConfirm);
  const pushToast = useAppStore((state) => state.pushToast);
  const [busy, setBusy] = useState(false);
  if (!dialog) return null;

  const handleConfirm = async () => {
    if (busy) return;
    setBusy(true);
    try {
      await dialog.onConfirm();
      close();
    } catch (error) {
      pushToast('error', tx('操作未完成', 'Action failed', '操作に失敗しました'), error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal open onClose={busy ? () => undefined : close} title={dialog.title} size="sm">
      <div className="confirm-content">
        <span className={cx('confirm-icon', dialog.danger && 'is-danger')}>
          <AlertTriangle size={22} />
        </span>
        <p>{dialog.message}</p>
      </div>
      <div className="confirm-actions">
        <button type="button" className="sonora-btn is-ghost is-sm" onClick={close} disabled={busy}>{tx('取消', 'Cancel', 'キャンセル')}</button>
        <button type="button" className={cx('sonora-btn is-sm', dialog.danger ? 'is-danger' : 'is-primary')} onClick={() => void handleConfirm()} disabled={busy}>
          {busy ? tx('处理中…', 'Working…', '処理中…') : dialog.confirmLabel ?? tx('确认', 'Confirm', '確認')}
        </button>
      </div>
    </Modal>
  );
}

export function ToastStack() {
  const { tx } = useI18n();
  const toasts = useAppStore((state) => state.toasts);
  const dismiss = useAppStore((state) => state.dismissToast);
  if (toasts.length === 0) return null;
  return (
    <div className="toast-stack" aria-live="polite" aria-atomic="false">
      {toasts.map((toast) => {
        const Icon = toast.kind === 'success' ? CheckCircle2 : toast.kind === 'error' ? XCircle : toast.kind === 'warning' ? AlertTriangle : Info;
        return (
          <div key={toast.id} className={cx('sonora-toast', `is-${toast.kind}`)} role="status">
            <span className="sonora-toast-icon"><Icon size={18} /></span>
            <div className="min-w-0 flex-1">
              <strong>{toast.title}</strong>
              {toast.message && <p>{toast.message}</p>}
            </div>
            <button type="button" className="sonora-toast-close" onClick={() => dismiss(toast.id)} aria-label={tx('关闭提示', 'Dismiss notification', '通知を閉じる')}>
              <X size={15} />
            </button>
          </div>
        );
      })}
    </div>
  );
}

export function BatchScrapePill() {
  const { tx } = useI18n();
  const progress = useAppStore((s) => s.batchScrapeProgress);
  const cancel = useAppStore((s) => s.cancelBatchScrape);
  if (!progress || progress.finished) return null;
  const pct = Math.round((progress.done / Math.max(1, progress.total)) * 100);
  return (
    <div className="batch-scrape-pill" role="status" aria-live="polite">
      <div className="batch-scrape-pill-head">
        <Sparkles size={14} />
        <strong>{tx('正在批量刮削', 'Batch Scraping', '一括取得中')}</strong>
        <span>{progress.done}/{progress.total} ({pct}%)</span>
      </div>
      <div className="scrape-batch-bar">
        <span style={{ width: `${pct}%` }} />
      </div>
      <div className="batch-scrape-pill-sub">
        <span className="batch-scrape-pill-title">
          {progress.current_title || tx('准备中…', 'Preparing…', '準備中…')}
        </span>
        <button type="button" className="sonora-btn is-danger-soft is-xs" onClick={() => void cancel()}>
          {tx('取消', 'Cancel', '中止')}
        </button>
      </div>
    </div>
  );
}

export function useModalEscape(open: boolean, onClose: () => void) {
  useEffect(() => {
    if (!open) return undefined;
    const handle = (event: KeyboardEvent) => {
      if (event.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', handle);
    return () => window.removeEventListener('keydown', handle);
  }, [open, onClose]);
}
