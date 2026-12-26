import { useEffect, useState, type FormEvent } from 'react';
import {
  Check,
  Download,
  ListMusic,
  Pencil,
  Plus,
  SearchX,
  Trash2,
  X,
} from 'lucide-react';
import { useAppStore } from '../store/useAppStore';
import { useI18n } from '../lib/i18n';
import { formatDateTime, formatRelativeTime } from '../lib/format';
import { Cover } from './Cover';
import { CollectionHero, DetailSkeleton } from './CollectionViews';
import { TrackList } from './TrackList';
import { EmptyState, SectionHeading } from './ui';

export function PlaylistsView() {
  const { tx } = useI18n();
  const playlists = useAppStore((state) => state.playlists);
  const loading = useAppStore((state) => state.loading);
  const navigate = useAppStore((state) => state.navigate);
  const createPlaylist = useAppStore((state) => state.createPlaylist);
  const [creating, setCreating] = useState(false);
  const [name, setName] = useState('');
  const [saving, setSaving] = useState(false);

  const onCreate = async (event: FormEvent) => {
    event.preventDefault();
    if (!name.trim() || saving) return;
    setSaving(true);
    try {
      await createPlaylist(name.trim(), null, true);
      setName('');
      setCreating(false);
    } catch {
      // Store already surfaced an error toast.
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="view-stack">
      <SectionHeading
        eyebrow="PLAYLISTS"
        title={tx('我的歌单', 'My Playlists', 'マイプレイリスト')}
        description={tx('把不同心情的歌放在一起，随时回到那个时刻。', 'Collect songs by mood and moment.', '気分やシーンごとに曲をまとめましょう。')}
        action={
          <button type="button" className="sonora-btn is-primary is-sm" onClick={() => setCreating((value) => !value)}>
            {creating ? <X size={15} /> : <Plus size={16} />} {creating ? tx('取消', 'Cancel', 'キャンセル') : tx('新建歌单', 'New Playlist', '新規作成')}
          </button>
        }
      />
      {creating && (
        <form className="playlist-create-bar" onSubmit={onCreate}>
          <span className="playlist-create-icon"><ListMusic size={18} /></span>
          <input
            autoFocus
            type="text"
            value={name}
            maxLength={48}
            onChange={(event) => setName(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Escape') {
                setCreating(false);
                setName('');
              }
            }}
            placeholder={tx('给新歌单起个名字，例如：雨天循环', 'Name your playlist, e.g. Rainy Day Mix', '新しいリスト名（例：雨の日の曲）')}
            aria-label={tx('新歌单名称', 'New playlist name', '新しいプレイリスト名')}
          />
          <button type="submit" className="sonora-btn is-primary is-sm" disabled={!name.trim() || saving}>
            {saving ? tx('创建中…', 'Creating…', '作成中…') : tx('创建并打开', 'Create & Open', '作成して開く')}
          </button>
        </form>
      )}
      {loading && playlists.length === 0 ? (
        <DetailSkeleton />
      ) : playlists.length === 0 ? (
        <EmptyState
          icon={<ListMusic size={28} />}
          title={tx('还没有自己的歌单', 'No playlists yet', 'プレイリストがありません')}
          description={tx('按场景、心情或年代建一个歌单，把喜欢的曲目收进去。', 'Create a playlist for your favorite tracks.', 'お気に入りの曲をシーン別に整理できます。')}
          action={<button type="button" className="sonora-btn is-primary is-sm" onClick={() => setCreating(true)}><Plus size={15} /> {tx('新建第一个歌单', 'Create First Playlist', '最初のリストを作成')}</button>}
        />
      ) : (
        <div className="playlist-grid">
          {playlists.map((playlist, index) => (
            <button key={playlist.id} type="button" className="playlist-card" onClick={() => navigate({ name: 'playlist', id: playlist.id })}>
              <div className="playlist-card-cover-wrap">
                <Cover seed={`playlist:${playlist.id}`} title={playlist.name} className="playlist-card-cover" />
                <span className="playlist-card-number">#{String(index + 1).padStart(2, '0')}</span>
                <span className="playlist-card-play"><ListMusic size={20} /></span>
              </div>
              <div className="playlist-card-meta">
                <h3>{playlist.name}</h3>
                <p>{playlist.description || tx('还没有描述', 'No description yet', '説明がありません')}</p>
                <span>{tx(`${playlist.track_count} 首曲目 · ${formatRelativeTime(playlist.updated_at)}更新`, `${playlist.track_count} tracks · Updated ${formatRelativeTime(playlist.updated_at)}`, `${playlist.track_count} 曲 · ${formatRelativeTime(playlist.updated_at)}更新`)}</span>
              </div>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}

export function PlaylistDetailView({ playlistId }: { playlistId: string }) {
  const { tx } = useI18n();
  const detail = useAppStore((state) => state.playlistDetail);
  const loading = useAppStore((state) => state.loading);
  const navigate = useAppStore((state) => state.navigate);
  const renamePlaylist = useAppStore((state) => state.renamePlaylist);
  const deletePlaylist = useAppStore((state) => state.deletePlaylist);
  const removeTracksFromPlaylist = useAppStore((state) => state.removeTracksFromPlaylist);
  const movePlaylistTrack = useAppStore((state) => state.movePlaylistTrack);
  const requestConfirm = useAppStore((state) => state.requestConfirm);
  const pushToast = useAppStore((state) => state.pushToast);
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState('');
  const [renaming, setRenaming] = useState(false);
  const current = detail && detail.playlist.id === playlistId ? detail : null;
  const playlist = current?.playlist;
  const tracks = current?.tracks ?? [];

  useEffect(() => {
    setEditing(false);
    setDraft(playlist?.name ?? '');
  }, [playlistId, playlist?.name]);

  if (loading) return <DetailSkeleton />;
  if (!current || !playlist) {
    return (
      <div className="view-stack">
        <EmptyState
          icon={<SearchX size={28} />}
          title={tx('这个歌单不见了', 'Playlist not found', 'プレイリストが見つかりません')}
          description={tx('它可能已经被删除，或者链接已经失效。', 'It may have been deleted or is no longer available.', '削除されたか、リンクが無効です。')}
          action={<button type="button" className="sonora-btn is-primary is-sm" onClick={() => navigate({ name: 'playlists' })}>{tx('查看全部歌单', 'View All Playlists', 'すべてのリストを見る')}</button>}
        />
      </div>
    );
  }

  const submitRename = async (event?: FormEvent) => {
    event?.preventDefault();
    const next = draft.trim();
    if (!next || renaming) return;
    if (next === playlist.name) {
      setEditing(false);
      return;
    }
    setRenaming(true);
    await renamePlaylist(playlist.id, next);
    setRenaming(false);
    setEditing(false);
  };

  const confirmDelete = () => {
    requestConfirm({
      title: tx(`删除歌单「${playlist.name}」？`, `Delete playlist “${playlist.name}”?`, `プレイリスト「${playlist.name}」を削除しますか？`),
      message: tx('歌单会被永久删除，其中的曲目仍会完整保留在音乐库里。', 'The playlist will be permanently deleted. Tracks remain safe in your library.', 'プレイリストを削除します。楽曲ファイルはライブラリに残ります。'),
      confirmLabel: tx('删除歌单', 'Delete Playlist', '削除'),
      danger: true,
      onConfirm: async () => {
        await deletePlaylist(playlist.id);
      },
    });
  };

  const confirmRemove = (trackId: string, title: string) => {
    requestConfirm({
      title: tx('从歌单中移除这首歌？', 'Remove track from playlist?', 'この曲をリストから外しますか？'),
      message: tx(`《${title}》将不再出现在「${playlist.name}」中，曲目文件本身不会受到影响。`, `“${title}” will be removed from “${playlist.name}”. The audio file is not deleted.`, `「${title}」を「${playlist.name}」から外します。曲ファイルは保持されます。`),
      confirmLabel: tx('移除曲目', 'Remove Track', '外す'),
      danger: true,
      onConfirm: async () => {
        await removeTracksFromPlaylist(playlist.id, [trackId]);
      },
    });
  };

  const exportM3u8 = () => {
    if (tracks.length === 0) return;
    const lines = ['#EXTM3U'];
    for (const track of tracks) {
      const sec = Math.max(0, Math.round(track.duration_ms / 1000));
      const artist = track.artists.join(' / ');
      lines.push(`#EXTINF:${sec},${artist ? `${artist} - ${track.title}` : track.title}`);
      lines.push(`${artist ? `${artist} - ` : ''}${track.title}`);
    }
    const blob = new Blob([lines.join('\n') + '\n'], { type: 'audio/x-mpegurl;charset=utf-8' });
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    const safeName = playlist.name.replace(/[<>:"/\\|?*]+/g, '_').trim() || 'playlist';
    link.href = url;
    link.download = `${safeName}.m3u8`;
    document.body.appendChild(link);
    link.click();
    link.remove();
    URL.revokeObjectURL(url);
    pushToast('success', tx('已导出 M3U8 歌单', 'Exported M3U8 Playlist', 'M3U8 を書き出しました'), `${safeName}.m3u8`);
  };

  return (
    <div className="view-stack">
      <button type="button" className="back-link" onClick={() => navigate({ name: 'playlists' })}>
        <ChevronLeftIcon /> {tx('全部歌单', 'All Playlists', 'すべてのリスト')}
      </button>
      <CollectionHero
        seed={`playlist:${playlist.id}`}
        title={playlist.name}
        eyebrow={`PLAYLIST · REV ${playlist.revision}`}
        description={playlist.description || tx('把此刻想听的歌，都放在同一个地方。', 'Keep the songs you love in one place.', '好きな曲をひとつの場所に。')}
        tracks={tracks}
        extraMeta={<span>{tx(`更新于 ${formatRelativeTime(playlist.updated_at)}`, `Updated ${formatRelativeTime(playlist.updated_at)}`, `${formatRelativeTime(playlist.updated_at)}更新`)}</span>}
        actions={
          <>
            <button type="button" className="sonora-btn is-soft is-sm" onClick={() => { setDraft(playlist.name); setEditing(true); }}>
              <Pencil size={14} /> {tx('重命名', 'Rename', '名前変更')}
            </button>
            <button type="button" className="sonora-btn is-soft is-sm" onClick={exportM3u8} disabled={tracks.length === 0}>
              <Download size={14} /> {tx('导出 M3U8', 'Export M3U8', 'M3U8 出力')}
            </button>
            <button type="button" className="sonora-btn is-soft is-sm playlist-delete-btn" onClick={confirmDelete}>
              <Trash2 size={14} /> {tx('删除', 'Delete', '削除')}
            </button>
          </>
        }
      />
      {editing && (
        <form className="playlist-rename-bar" onSubmit={submitRename}>
          <label htmlFor="playlist-rename-input">{tx('歌单名称', 'Playlist Name', 'リスト名')}</label>
          <input
            id="playlist-rename-input"
            autoFocus
            type="text"
            value={draft}
            maxLength={48}
            onChange={(event) => setDraft(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === 'Escape') {
                setEditing(false);
                setDraft(playlist.name);
              }
            }}
          />
          <button type="submit" className="sonora-btn is-primary is-sm" disabled={!draft.trim() || renaming}>
            <Check size={15} /> {renaming ? tx('保存中…', 'Saving…', '保存中…') : tx('保存名称', 'Save Name', '名前を保存')}
          </button>
          <button type="button" className="sonora-btn is-ghost is-sm" onClick={() => { setEditing(false); setDraft(playlist.name); }}>
            {tx('取消', 'Cancel', 'キャンセル')}
          </button>
        </form>
      )}
      {tracks.length === 0 ? (
        <EmptyState
          icon={<ListMusic size={28} />}
          title={tx('这个歌单还没有曲目', 'This playlist is empty', 'このリストには曲がありません')}
          description={tx('去音乐库，把想听的歌通过「添加到歌单」放进来。', 'Add songs from your Library using “Add to Playlist”.', 'ライブラリから「プレイリストに追加」で曲を追加できます。')}
          action={<button type="button" className="sonora-btn is-primary is-sm" onClick={() => navigate({ name: 'library' })}>{tx('去音乐库挑歌', 'Browse Library', 'ライブラリへ')}</button>}
        />
      ) : (
        <>
          <div className="playlist-detail-bar">
            <p>{tx(`共 ${tracks.length} 首 · 支持拖拽或上下箭头排序`, `${tracks.length} tracks · Drag or use arrows to reorder`, `全 ${tracks.length} 曲 · ドラッグまたは矢印で並べ替え`)}</p>
            <button type="button" className="sonora-btn is-soft is-xs" onClick={() => navigate({ name: 'library' })}>
              <Plus size={14} /> {tx('添加更多曲目', 'Add Tracks', '曲を追加')}
            </button>
          </div>
          <TrackList
            tracks={tracks}
            playlistMode
            onRemoveTrack={(track) => confirmRemove(track.id, track.title)}
            onMoveTrack={(from, to, track) => {
              if (to >= 0 && to < tracks.length) void movePlaylistTrack(playlist.id, from, to, track.id);
            }}
          />
        </>
      )}
      <p className="playlist-created-note">{tx(`创建于 ${formatDateTime(playlist.created_at)} · 最近编辑 ${formatDateTime(playlist.updated_at)}`, `Created ${formatDateTime(playlist.created_at)} · Edited ${formatDateTime(playlist.updated_at)}`, `作成 ${formatDateTime(playlist.created_at)} · 最終編集 ${formatDateTime(playlist.updated_at)}`)}</p>
    </div>
  );
}

function ChevronLeftIcon() {
  return (
    <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="m15 18-6-6 6-6" />
    </svg>
  );
}
