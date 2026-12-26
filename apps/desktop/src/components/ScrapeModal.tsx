import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import {
  Check,
  Edit3,
  HardDrive,
  ImagePlus,
  LoaderCircle,
  Music2,
  RotateCcw,
  Save,
  Search,
  ShieldAlert,
  Sparkles,
} from 'lucide-react';
import { api } from '../lib/api';
import { useAppStore } from '../store/useAppStore';
import { useI18n } from '../lib/i18n';
import { cx, formatTime } from '../lib/format';
import type {
  ManualTrackTagsInput,
  ScrapeApplyResult,
  ScrapeCandidate,
  ScrapeFields,
  TrackDetail,
} from '../types';
import { Cover, invalidateCoverCache } from './Cover';
import { invalidateCoverPalette } from '../lib/coverColor';
import { Modal } from './ui';

type ModalMode = 'scrape' | 'manual';
type SourceTab = 'qqmusic' | 'netease' | 'all' | 'overseas';

const MAX_COVER_BYTES = 8 * 1024 * 1024;

function CandidateCover({ url, title }: { url: string | null; title: string }) {
  const candidates = useMemo(() => {
    if (!url) return [];
    const list = [url];
    if (url.includes('T002R800x800M000')) {
      list.push(url.replace('T002R800x800M000', 'T002R500x500M000'));
      list.push(url.replace('T002R800x800M000', 'T002R300x300M000'));
    }
    return list;
  }, [url]);
  const [idx, setIdx] = useState(0);
  useEffect(() => {
    setIdx(0);
  }, [url]);
  const src = candidates[idx];
  if (!src) return <Music2 size={20} />;
  return (
    <img
      src={src}
      alt={title}
      loading="lazy"
      decoding="async"
      referrerPolicy="no-referrer"
      onError={() => setIdx((prev) => prev + 1)}
    />
  );
}

function splitArtistInput(raw: string): string[] {
  return raw
    .split(/\s*[/／、;；]\s*/)
    .map((s) => s.trim())
    .filter((s) => s.length > 0);
}

function parseOptionalInt(raw: string): number | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const num = Number.parseInt(trimmed, 10);
  return Number.isFinite(num) && num >= 0 ? num : null;
}

export function ScrapeModal() {
  const { tx } = useI18n();
  const sourceBadgeLabel = (source: string) => {
    switch (source) {
      case 'qqmusic': return tx('QQ 音乐', 'QQ Music', 'QQ 音楽');
      case 'netease': return tx('网易云', 'NetEase', 'NetEase');
      case 'itunes': return 'iTunes';
      case 'musicbrainz': return 'MusicBrainz';
      case 'lrclib': return 'LRCLIB';
      default: return source;
    }
  };

  const trackId = useAppStore((s) => s.scrapeTrackId);
  const close = useAppStore((s) => s.closeScrapeModal);
  const scraper = useAppStore((s) => s.settings.scraper);
  const settingsUpdate = useAppStore((s) => s.settingsUpdate);
  const runtime = useAppStore((s) => s.runtime);
  const pushToast = useAppStore((s) => s.pushToast);
  const refreshRouteData = useAppStore((s) => s.refreshRouteData);
  const loadLyrics = useAppStore((s) => s.loadLyrics);
  const playerTrackId = useAppStore((s) => s.player.track_id);

  const [mode, setMode] = useState<ModalMode>('scrape');
  const [detail, setDetail] = useState<TrackDetail | null>(null);

  // Online scraping state
  const [titleInput, setTitleInput] = useState('');
  const [artistInput, setArtistInput] = useState('');
  const [sourceTab, setSourceTab] = useState<SourceTab>('qqmusic');
  const [candidates, setCandidates] = useState<ScrapeCandidate[]>([]);
  const [searching, setSearching] = useState(false);
  const [applyingId, setApplyingId] = useState<string | null>(null);
  const [fillingId, setFillingId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [previewLyrics, setPreviewLyrics] = useState<Record<string, string | null>>({});
  const [previewingKey, setPreviewingKey] = useState<string | null>(null);

  const [fields, setFields] = useState<ScrapeFields>({
    title_artist: true,
    cover: true,
    lyrics: true,
    album_meta: true,
    genre_year: true,
  });
  const [overwrite, setOverwrite] = useState(true);
  const [writeBackFile, setWriteBackFile] = useState(false);

  // Manual tag editor state (inspired by MusicTag v1.0.9.0)
  const [manualTitle, setManualTitle] = useState('');
  const [manualArtists, setManualArtists] = useState('');
  const [manualAlbum, setManualAlbum] = useState('');
  const [manualAlbumArtist, setManualAlbumArtist] = useState('');
  const [manualGenre, setManualGenre] = useState('');
  const [manualYear, setManualYear] = useState('');
  const [manualTrackNo, setManualTrackNo] = useState('');
  const [manualDiscNo, setManualDiscNo] = useState('');
  const [manualLyrics, setManualLyrics] = useState('');
  const [initialLyrics, setInitialLyrics] = useState('');
  const [manualCoverPreview, setManualCoverPreview] = useState<string | null>(null);
  const [manualCoverBase64, setManualCoverBase64] = useState<string | null>(null);
  const [manualCoverMime, setManualCoverMime] = useState<string | null>(null);
  const [manualCoverUrl, setManualCoverUrl] = useState<string | null>(null);
  const [savingManual, setSavingManual] = useState(false);
  const fileInputRef = useRef<HTMLInputElement>(null);

  const writableSourceInfo = useMemo(() => {
    if (!detail) return { hasLocal: false, hasSmbNas: false, hasReadOnlyOnly: false };
    const hasLocal = detail.sources.some((s) => s.category === 'local');
    const hasSmbNas = detail.sources.some(
      (s) => s.category === 'nas' && (s.subtype === 'smb' || s.subtype === 'smb_mounted'),
    );
    return {
      hasLocal,
      hasSmbNas,
      hasReadOnlyOnly: !hasLocal && !hasSmbNas,
    };
  }, [detail]);

  const needsLocalEnable = writableSourceInfo.hasLocal && !scraper?.write_back_local;
  const needsNasEnable = writableSourceInfo.hasSmbNas && !scraper?.write_back_nas;
  const canWriteBackApplicable =
    (writableSourceInfo.hasLocal && Boolean(scraper?.write_back_local)) ||
    (writableSourceInfo.hasSmbNas && Boolean(scraper?.write_back_nas));
  const needsWriteBackEnable =
    !writableSourceInfo.hasReadOnlyOnly && !canWriteBackApplicable && (needsLocalEnable || needsNasEnable);

  const runSearch = useCallback(
    async (tid: string, customTitle: string, customArtist: string, tab: SourceTab) => {
      if (runtime !== 'tauri') {
        setError(tx('浏览器演示模式不支持在线刮削请求', 'Online scraping is only available in the desktop app.', 'デスクトップ版でのみ利用できます。'));
        return;
      }
      setSearching(true);
      setError(null);
      try {
        const list = await invoke<ScrapeCandidate[]>('scraper_search_candidates', {
          trackId: tid,
          customTitle: customTitle.trim() || null,
          customArtist: customArtist.trim() || null,
          source: tab,
        });
        setCandidates(list);
        if (list.length === 0) {
          setError(tx('未找到匹配候选，可尝试调整关键词或切换数据源', 'No candidates found. Try adjusting keywords or switching source.', '候補が見つかりません。検索語やソースを変更してください。'));
        }
      } catch (err) {
        setError(err instanceof Error ? err.message : String(err));
      } finally {
        setSearching(false);
      }
    },
    [runtime, tx],
  );

  useEffect(() => {
    if (!trackId) {
      setDetail(null);
      setCandidates([]);
      setError(null);
      setPreviewLyrics({});
      setManualCoverPreview(null);
      setManualCoverBase64(null);
      setManualCoverMime(null);
      setManualCoverUrl(null);
      return undefined;
    }
    const currentScraper = useAppStore.getState().settings.scraper;
    const primary = currentScraper?.primary_source;
    const initialTab: SourceTab =
      primary === 'netease' ? 'netease' : primary === 'overseas' ? 'overseas' : 'qqmusic';
    let alive = true;
    setMode('scrape');
    setError(null);
    setCandidates([]);
    setPreviewLyrics({});
    setSourceTab(initialTab);
    setFields({
      title_artist: currentScraper?.fields?.title_artist ?? true,
      cover: currentScraper?.fields?.cover ?? true,
      lyrics: currentScraper?.fields?.lyrics ?? true,
      album_meta: currentScraper?.fields?.album_meta ?? true,
      genre_year: currentScraper?.fields?.genre_year ?? true,
    });
    // Like MusicTag v1.0.9.0, single-track tag apply defaults to overwrite=true so users see immediate updates.
    setOverwrite(true);
    setWriteBackFile(Boolean(currentScraper?.write_back_local || currentScraper?.write_back_nas));
    setManualCoverPreview(null);
    setManualCoverBase64(null);
    setManualCoverMime(null);
    setManualCoverUrl(null);
    setManualTrackNo('');
    setManualDiscNo('');

    void Promise.all([
      api.libraryGetTrack(trackId),
      api.libraryGetLyrics(trackId).catch(() => null),
    ])
      .then(([res, lrc]) => {
        if (!alive) return;
        setDetail(res);
        setTitleInput(res.title);
        setArtistInput(res.artists.join(' / '));
        setManualTitle(res.title);
        setManualArtists(res.artists.join(' / '));
        setManualAlbum(res.album ?? '');
        setManualAlbumArtist(res.album_artist ?? '');
        setManualGenre(res.genre ?? '');
        setManualYear(res.year ? String(res.year) : '');
        const rawLrc = lrc?.raw ?? '';
        setManualLyrics(rawLrc);
        setInitialLyrics(rawLrc);
        if (currentScraper?.enabled) {
          void runSearch(trackId, res.title, res.artists.join(' '), initialTab);
        }
      })
      .catch((err) => {
        if (alive) setError(err instanceof Error ? err.message : String(err));
      });
    return () => {
      alive = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [trackId]);

  if (!trackId) return null;

  const enableAndSearch = async () => {
    const next = {
      enabled: true,
      mode: scraper?.mode ?? 'missing_only',
      fields: {
        title_artist: scraper?.fields?.title_artist ?? true,
        cover: scraper?.fields?.cover ?? true,
        lyrics: scraper?.fields?.lyrics ?? true,
        genre_year: scraper?.fields?.genre_year ?? true,
        album_meta: scraper?.fields?.album_meta ?? true,
      },
      sources: {
        qqmusic: true,
        netease: true,
        musicbrainz: true,
        lrclib: true,
        itunes: true,
        acoustid: false,
        ...(scraper?.sources ?? {}),
      },
      primary_source: scraper?.primary_source ?? 'qqmusic',
      write_back_local: scraper?.write_back_local ?? false,
      write_back_nas: scraper?.write_back_nas ?? false,
      acoustid_client_key: scraper?.acoustid_client_key ?? '',
      request_timeout_ms: scraper?.request_timeout_ms ?? 5000,
    };
    await settingsUpdate({ scraper: next });
    void runSearch(trackId, titleInput, artistInput, sourceTab);
  };

  const enableFileWriteBack = async () => {
    const next = {
      enabled: scraper?.enabled ?? false,
      mode: scraper?.mode ?? 'missing_only',
      fields: {
        title_artist: scraper?.fields?.title_artist ?? true,
        cover: scraper?.fields?.cover ?? true,
        lyrics: scraper?.fields?.lyrics ?? true,
        genre_year: scraper?.fields?.genre_year ?? true,
        album_meta: scraper?.fields?.album_meta ?? true,
      },
      sources: {
        qqmusic: true,
        netease: true,
        musicbrainz: true,
        lrclib: true,
        itunes: true,
        acoustid: false,
        ...(scraper?.sources ?? {}),
      },
      primary_source: scraper?.primary_source ?? 'qqmusic',
      write_back_local: writableSourceInfo.hasLocal ? true : Boolean(scraper?.write_back_local),
      write_back_nas: writableSourceInfo.hasSmbNas ? true : Boolean(scraper?.write_back_nas),
      acoustid_client_key: scraper?.acoustid_client_key ?? '',
      request_timeout_ms: scraper?.request_timeout_ms ?? 5000,
    };
    await settingsUpdate({ scraper: next });
    setWriteBackFile(true);
    pushToast(
      'success',
      tx('已开启文件标签写回', 'File write-back enabled', 'ファイル書戻しを有効化'),
      tx('仅对本地与 SMB 挂载目录生效；网盘与 WebDAV 始终强制只读。', 'Applies to Local/SMB files only. Cloud/WebDAV remain read-only.', 'ローカル・SMB のみ有効。クラウド・WebDAV は読取専用です。'),
    );
  };

  const toggleLyricPreview = async (cand: ScrapeCandidate) => {
    const key = `${cand.source}:${cand.song_id}`;
    if (key in previewLyrics) {
      setPreviewLyrics((prev) => {
        const next = { ...prev };
        delete next[key];
        return next;
      });
      return;
    }
    setPreviewingKey(key);
    try {
      const lrc = await invoke<string | null>('scraper_fetch_candidate_lyrics', {
        source: cand.source,
        songId: cand.song_id,
      });
      setPreviewLyrics((prev) => ({ ...prev, [key]: lrc }));
    } catch {
      setPreviewLyrics((prev) => ({ ...prev, [key]: null }));
    } finally {
      setPreviewingKey(null);
    }
  };

  const fillManualFromCandidate = async (cand: ScrapeCandidate) => {
    const key = `${cand.source}:${cand.song_id}`;
    setFillingId(key);
    try {
      if (cand.title.trim()) setManualTitle(cand.title.trim());
      if (cand.artists.length > 0) setManualArtists(cand.artists.join(' / '));
      if (cand.album) setManualAlbum(cand.album);
      if (cand.album_artist) setManualAlbumArtist(cand.album_artist);
      if (cand.genre) setManualGenre(cand.genre);
      if (cand.year) setManualYear(String(cand.year));
      if (cand.cover_url) {
        setManualCoverUrl(cand.cover_url);
        setManualCoverPreview(null);
        setManualCoverBase64(null);
        setManualCoverMime(null);
      }
      if (cand.lyrics && cand.lyrics.trim()) {
        setManualLyrics(cand.lyrics);
      } else if (key in previewLyrics && previewLyrics[key]) {
        setManualLyrics(previewLyrics[key] ?? '');
      } else if (cand.source === 'qqmusic' || cand.source === 'netease') {
        const lrc = await invoke<string | null>('scraper_fetch_candidate_lyrics', {
          source: cand.source,
          songId: cand.song_id,
        }).catch(() => null);
        if (lrc && lrc.trim()) {
          setManualLyrics(lrc);
          setPreviewLyrics((prev) => ({ ...prev, [key]: lrc }));
        }
      }
      setMode('manual');
      pushToast(
        'info',
        tx('已填入编辑表单', 'Filled editor form', '編集フォームへ入力'),
        tx('可继续修改任意字段（或本地替换封面），再点击「保存并覆盖标签」。', 'Tweak any field and click Save & Overwrite.', '各項目を編集してから保存してください。'),
      );
    } finally {
      setFillingId(null);
    }
  };

  const reportApplyResult = async (res: ScrapeApplyResult, headline: string) => {
    invalidateCoverCache(trackId);
    invalidateCoverPalette(trackId);
    await refreshRouteData();
    if (playerTrackId === trackId) {
      void loadLyrics(trackId);
    }
    const dbPart = res.applied_db.length > 0 ? res.applied_db.join(', ') : tx('无变更', 'no changes', '変更なし');
    const filePart =
      res.applied_file.length > 0
        ? ` · ${tx('已写回文件', 'file updated', 'ファイル書込')}: ${res.applied_file.join(', ')}`
        : res.file_write_error
          ? ` · ${tx('文件写回失败', 'file write failed', '書込失敗')}: ${res.file_write_error}`
          : res.file_write_skipped_reason
            ? ` · ${res.file_write_skipped_reason}`
            : '';
    pushToast(
      res.file_write_error ? 'warning' : 'success',
      headline,
      `${tx('曲库更新', 'Library', 'ライブラリ')}: ${dbPart}${filePart}`,
    );
  };

  const applyCandidate = async (cand: ScrapeCandidate) => {
    const key = `${cand.source}:${cand.song_id}`;
    setApplyingId(key);
    try {
      const res = await invoke<ScrapeApplyResult>('scraper_apply_candidate', {
        trackId,
        candidate: cand,
        fields,
        overwrite,
        writeBackFile: writeBackFile && canWriteBackApplicable,
      });
      await reportApplyResult(res, tx('已应用刮削结果', 'Metadata applied', 'メタデータを適用しました'));
      close();
    } catch (err) {
      pushToast('error', tx('应用失败', 'Apply failed', '適用失敗'), err instanceof Error ? err.message : String(err));
    } finally {
      setApplyingId(null);
    }
  };

  const handleCoverPick = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file) return;
    if (file.size > MAX_COVER_BYTES) {
      pushToast('error', tx('封面图片过大', 'Image too large', '画像が大きすぎます'), tx('请选择不超过 8 MB 的 JPG/PNG/WebP 图片', 'Choose an image <= 8 MB', '8 MB 以下の画像を選択してください'));
      return;
    }
    const reader = new FileReader();
    reader.onload = () => {
      const dataUrl = typeof reader.result === 'string' ? reader.result : '';
      if (!dataUrl) return;
      setManualCoverPreview(dataUrl);
      setManualCoverBase64(dataUrl);
      setManualCoverMime(file.type || null);
      setManualCoverUrl(null);
    };
    reader.readAsDataURL(file);
  };

  const saveManualTags = async (e: React.FormEvent) => {
    e.preventDefault();
    if (runtime !== 'tauri') {
      pushToast('info', tx('浏览器演示模式', 'Demo Mode', 'デモモード'), tx('保存标签仅在桌面版可用', 'Tag editing is only available in desktop mode.', 'デスクトップ版でのみ利用できます。'));
      return;
    }
    const cleanedTitle = manualTitle.trim();
    if (!cleanedTitle) {
      pushToast('warning', tx('标题不能为空', 'Title is required', '曲名は必須です'), tx('请输入曲目标题后再保存', 'Please enter a track title.', '曲名を入力してください。'));
      return;
    }
    const parsedArtists = splitArtistInput(manualArtists);
    const yearVal = manualYear.trim() ? parseOptionalInt(manualYear) : 0;
    const trackNoVal = parseOptionalInt(manualTrackNo);
    const discNoVal = parseOptionalInt(manualDiscNo);

    const payload: ManualTrackTagsInput = {
      title: cleanedTitle,
      artists: parsedArtists.length > 0 ? parsedArtists : null,
      album: manualAlbum.trim(),
      album_artist: manualAlbumArtist.trim(),
      genre: manualGenre.trim(),
      year: yearVal,
      track_no: trackNoVal,
      disc_no: discNoVal,
      lyrics: manualLyrics !== initialLyrics ? manualLyrics : null,
      cover_base64: manualCoverBase64,
      cover_mime: manualCoverMime,
      cover_url: manualCoverBase64 ? null : manualCoverUrl,
      write_back_file: writeBackFile && canWriteBackApplicable,
    };

    setSavingManual(true);
    try {
      const res = await invoke<ScrapeApplyResult>('library_update_track_tags', {
        trackId,
        input: payload,
      });
      await reportApplyResult(res, tx('已保存并覆盖标签', 'Tags saved & overwritten', 'タグを保存・上書きしました'));
      close();
    } catch (err) {
      pushToast('error', tx('保存失败', 'Save failed', '保存失敗'), err instanceof Error ? err.message : String(err));
    } finally {
      setSavingManual(false);
    }
  };

  return (
    <Modal
      open
      onClose={close}
      title={tx('标签编辑与在线刮削', 'Tag Editor & Scraper', 'タグ編集・メタデータ取得')}
      subtitle={detail ? `${detail.title} · ${detail.artists.join(' / ')}` : trackId}
      size="lg"
    >
      <div className="scrape-modal-body">
        <div className="tag-mode-tabs" role="tablist" aria-label={tx('标签模式', 'Tag mode', 'タグモード')}>
          <button
            type="button"
            role="tab"
            aria-selected={mode === 'scrape'}
            className={cx('tag-mode-tab', mode === 'scrape' && 'is-active')}
            onClick={() => setMode('scrape')}
          >
            <Sparkles size={14} /> {tx('在线匹配刮削（QQ 音乐优先）', 'Online Scrape (QQ First)', 'オンライン取得（QQ 優先）')}
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={mode === 'manual'}
            className={cx('tag-mode-tab', mode === 'manual' && 'is-active')}
            onClick={() => setMode('manual')}
          >
            <Edit3 size={14} /> {tx('手动编辑标签（离线可用）', 'Manual Tag Editor (Offline)', '手動タグ編集（オフライン可）')}
          </button>
        </div>

        {mode === 'scrape' ? (
          <>
            {!scraper?.enabled && (
              <div className="scrape-disabled-banner" role="alert">
                <ShieldAlert size={18} />
                <div className="min-w-0 flex-1">
                  <strong>{tx('元数据刮削当前为关闭状态', 'Metadata scraping is currently OFF', 'メタデータ取得は無効です')}</strong>
                  <p>{tx('为保证隐私与零后台请求，刮削默认关闭。点击右侧即可启用并立即检索 QQ 音乐，或切换到「手动编辑标签」离线修改。', 'Disabled by default for zero background requests. Enable to search QQ Music, or switch to Manual Tag Editor offline.', '既定ではオフです。右のボタンで有効化するか、手動タグ編集を利用してください。')}</p>
                </div>
                <button type="button" className="sonora-btn is-primary is-sm" onClick={() => void enableAndSearch()}>
                  <Sparkles size={14} /> {tx('启用并搜索', 'Enable & Search', '有効化して検索')}
                </button>
              </div>
            )}

            <form
              className="scrape-search-bar"
              onSubmit={(e) => {
                e.preventDefault();
                if (scraper?.enabled) void runSearch(trackId, titleInput, artistInput, sourceTab);
              }}
            >
              <input
                type="text"
                value={titleInput}
                onChange={(e) => setTitleInput(e.target.value)}
                placeholder={tx('歌曲标题', 'Track title', '曲名')}
                aria-label={tx('搜索标题', 'Search title', '検索タイトル')}
              />
              <input
                type="text"
                value={artistInput}
                onChange={(e) => setArtistInput(e.target.value)}
                placeholder={tx('歌手（可选）', 'Artist (optional)', 'アーティスト（任意）')}
                aria-label={tx('搜索歌手', 'Search artist', '検索アーティスト')}
              />
              <button
                type="submit"
                className="sonora-btn is-primary is-sm"
                disabled={searching || !scraper?.enabled}
              >
                {searching ? <LoaderCircle size={14} className="animate-spin" /> : <Search size={14} />}
                {tx('搜索', 'Search', '検索')}
              </button>
            </form>

            <div className="scrape-source-tabs" role="tablist" aria-label={tx('数据源筛选', 'Source filter', 'ソース絞込')}>
              {(
                [
                  ['qqmusic', tx('QQ 音乐（优先）', 'QQ Music (Primary)', 'QQ 音楽（優先）')],
                  ['netease', tx('网易云音乐', 'NetEase', 'NetEase')],
                  ['all', tx('全部源对比', 'All Sources', 'すべて')],
                  ['overseas', tx('海外源 (iTunes)', 'Overseas (iTunes)', '海外 (iTunes)')],
                ] as Array<[SourceTab, string]>
              ).map(([id, label]) => (
                <button
                  key={id}
                  type="button"
                  role="tab"
                  aria-selected={sourceTab === id}
                  className={cx('scrape-tab', sourceTab === id && 'is-active')}
                  onClick={() => {
                    setSourceTab(id);
                    if (scraper?.enabled) void runSearch(trackId, titleInput, artistInput, id);
                  }}
                >
                  {label}
                </button>
              ))}
            </div>

            <div className="scrape-results">
              {searching ? (
                <div className="track-info-state">
                  <LoaderCircle size={20} className="animate-spin" />
                  <span>{tx('正在匹配候选元数据…', 'Searching candidates…', '候補を検索中…')}</span>
                </div>
              ) : error && candidates.length === 0 ? (
                <p className="track-info-state">{error}</p>
              ) : candidates.length === 0 ? (
                <p className="track-info-state">{tx('点击「搜索」开始检索候选封面、专辑与双语歌词', 'Click Search to look up covers, albums, and bilingual lyrics.', '「検索」を押して候補を取得します。')}</p>
              ) : (
                candidates.map((cand) => {
                  const key = `${cand.source}:${cand.song_id}`;
                  const hasPreview = key in previewLyrics;
                  const lyricText = previewLyrics[key];
                  const supportsLyrics = cand.source === 'qqmusic' || cand.source === 'netease';
                  return (
                    <article key={key} className="scrape-cand-card">
                      <div className="scrape-cand-cover">
                        <CandidateCover url={cand.cover_url} title={cand.title} />
                      </div>
                      <div className="scrape-cand-main">
                        <div className="scrape-cand-title-row">
                          <strong>{cand.title}</strong>
                          <span className={cx('scrape-src-badge', `is-${cand.source}`)}>
                            {sourceBadgeLabel(cand.source)}
                          </span>
                          <span className="scrape-score-pill" title={tx('匹配度得分', 'Match score', '一致スコア')}>
                            {cand.score} {tx('分', 'pt', '点')}
                          </span>
                        </div>
                        <p className="scrape-cand-meta">
                          {cand.artists.join(' / ') || '—'}
                          {cand.album ? ` · ${cand.album}` : ''}
                          {cand.year ? ` · ${cand.year}` : ''}
                          {cand.duration_ms > 0 ? ` · ${formatTime(cand.duration_ms)}` : ''}
                        </p>
                        {hasPreview && (
                          <pre className="scrape-lyric-preview">
                            {lyricText ? lyricText.slice(0, 600) : tx('该候选暂无歌词', 'No lyrics available', '歌詞はありません')}
                          </pre>
                        )}
                      </div>
                      <div className="scrape-cand-actions">
                        {supportsLyrics && (
                          <button
                            type="button"
                            className="sonora-btn is-soft is-xs"
                            disabled={previewingKey === key}
                            onClick={() => void toggleLyricPreview(cand)}
                          >
                            {previewingKey === key ? (
                              <LoaderCircle size={12} className="animate-spin" />
                            ) : hasPreview ? (
                              tx('收起歌词', 'Hide', '閉じる')
                            ) : (
                              tx('预览歌词', 'Lyrics', '歌詞確認')
                            )}
                          </button>
                        )}
                        <button
                          type="button"
                          className="sonora-btn is-soft is-xs"
                          disabled={fillingId !== null}
                          onClick={() => void fillManualFromCandidate(cand)}
                        >
                          {fillingId === key ? <LoaderCircle size={12} className="animate-spin" /> : <Edit3 size={12} />}
                          {tx('填入编辑', 'Fill Editor', '編集へ')}
                        </button>
                        <button
                          type="button"
                          className="sonora-btn is-primary is-xs"
                          disabled={applyingId !== null}
                          onClick={() => void applyCandidate(cand)}
                        >
                          {applyingId === key ? <LoaderCircle size={12} className="animate-spin" /> : <Check size={13} />}
                          {overwrite ? tx('覆盖应用', 'Overwrite', '上書適用') : tx('补全应用', 'Apply', '適用')}
                        </button>
                      </div>
                    </article>
                  );
                })
              )}
            </div>

            <div className="scrape-field-checks">
              {(
                [
                  ['title_artist', tx('标题与歌手', 'Title & Artist', '曲名・歌手')],
                  ['cover', tx('封面', 'Cover', 'カバー')],
                  ['lyrics', tx('双语歌词', 'Lyrics', '歌詞')],
                  ['album_meta', tx('专辑信息', 'Album', 'アルバム')],
                  ['genre_year', tx('流派/年份', 'Year/Genre', '年/ジャンル')],
                ] as Array<[keyof ScrapeFields, string]>
              ).map(([k, label]) => (
                <label key={k}>
                  <input
                    type="checkbox"
                    checked={fields[k] ?? true}
                    onChange={() => setFields((prev) => ({ ...prev, [k]: !(prev[k] ?? true) }))}
                  />
                  {label}
                </label>
              ))}
            </div>
          </>
        ) : (
          <form id="manual-tag-editor-form" className="tag-editor-form" onSubmit={(e) => void saveManualTags(e)}>
            <div className="tag-editor-cover-row">
              <div className="tag-editor-cover-box">
                {manualCoverPreview ? (
                  <img src={manualCoverPreview} alt={manualTitle || 'cover preview'} />
                ) : manualCoverUrl ? (
                  <CandidateCover url={manualCoverUrl} title={manualTitle || 'cover preview'} />
                ) : (
                  <Cover
                    seed={detail?.cover_key ?? `album:${detail?.album ?? detail?.title ?? trackId}`}
                    trackId={trackId}
                    title={manualTitle}
                    className="h-full w-full"
                    flat
                  />
                )}
              </div>
              <div className="tag-editor-cover-info">
                <strong>{manualCoverPreview || manualCoverUrl ? tx('已选择新封面（保存时覆盖）', 'New cover selected', '新しいカバーを選択済み') : tx('曲目封面', 'Track Cover', 'カバー画像')}</strong>
                <small>{tx('支持 JPG / PNG / WebP，最大 8 MB。不更换请保持默认。', 'JPG / PNG / WebP up to 8 MB.', 'JPG / PNG / WebP（最大 8 MB）')}</small>
                <div className="tag-editor-cover-btns">
                  <input
                    ref={fileInputRef}
                    type="file"
                    accept="image/jpeg,image/png,image/webp"
                    hidden
                    onChange={handleCoverPick}
                  />
                  <button
                    type="button"
                    className="sonora-btn is-soft is-xs"
                    onClick={() => fileInputRef.current?.click()}
                  >
                    <ImagePlus size={13} /> {tx('选择本地封面', 'Pick Cover', 'カバーを選択')}
                  </button>
                  {(manualCoverPreview || manualCoverUrl) && (
                    <button
                      type="button"
                      className="sonora-btn is-ghost is-xs"
                      onClick={() => {
                        setManualCoverPreview(null);
                        setManualCoverBase64(null);
                        setManualCoverMime(null);
                        setManualCoverUrl(null);
                      }}
                    >
                      <RotateCcw size={12} /> {tx('清除已选封面', 'Reset', 'リセット')}
                    </button>
                  )}
                </div>
              </div>
            </div>

            <div className="tag-editor-grid">
              <label className="tag-editor-field">
                <span>{tx('标题 *', 'Title *', '曲名 *')}</span>
                <input
                  type="text"
                  value={manualTitle}
                  onChange={(e) => setManualTitle(e.target.value)}
                  placeholder={tx('歌曲标题', 'Track title', '曲名')}
                  required
                />
              </label>
              <label className="tag-editor-field">
                <span>{tx('歌手（多歌手用 / 分隔）', 'Artists (separate with /)', 'アーティスト（/ 区切り）')}</span>
                <input
                  type="text"
                  value={manualArtists}
                  onChange={(e) => setManualArtists(e.target.value)}
                  placeholder="周杰伦 / 蔡依林"
                />
              </label>
              <label className="tag-editor-field">
                <span>{tx('专辑', 'Album', 'アルバム')}</span>
                <input
                  type="text"
                  value={manualAlbum}
                  onChange={(e) => setManualAlbum(e.target.value)}
                  placeholder={tx('专辑名称（留空则清除）', 'Album name', 'アルバム名')}
                />
              </label>
              <label className="tag-editor-field">
                <span>{tx('专辑歌手', 'Album Artist', 'アルバム歌手')}</span>
                <input
                  type="text"
                  value={manualAlbumArtist}
                  onChange={(e) => setManualAlbumArtist(e.target.value)}
                  placeholder={tx('专辑艺术家', 'Album artist', 'アルバムアーティスト')}
                />
              </label>
              <label className="tag-editor-field">
                <span>{tx('流派', 'Genre', 'ジャンル')}</span>
                <input
                  type="text"
                  value={manualGenre}
                  onChange={(e) => setManualGenre(e.target.value)}
                  placeholder="Pop / Rock / Classical"
                />
              </label>
              <div className="tag-editor-nums">
                <label className="tag-editor-field">
                  <span>{tx('年份', 'Year', '発売年')}</span>
                  <input
                    type="number"
                    min={0}
                    max={9999}
                    value={manualYear}
                    onChange={(e) => setManualYear(e.target.value)}
                    placeholder="2025"
                  />
                </label>
                <label className="tag-editor-field">
                  <span>{tx('音轨号', 'Track #', 'トラック')}</span>
                  <input
                    type="number"
                    min={0}
                    max={999}
                    value={manualTrackNo}
                    onChange={(e) => setManualTrackNo(e.target.value)}
                    placeholder="—"
                  />
                </label>
                <label className="tag-editor-field">
                  <span>{tx('碟号', 'Disc #', 'ディスク')}</span>
                  <input
                    type="number"
                    min={0}
                    max={99}
                    value={manualDiscNo}
                    onChange={(e) => setManualDiscNo(e.target.value)}
                    placeholder="—"
                  />
                </label>
              </div>
              <label className="tag-editor-field is-full">
                <span>{tx('歌词（支持 LRC 时间轴或纯文本，修改后强制覆盖）', 'Lyrics (LRC or plain text; overrides existing)', '歌詞（LRC・プレーンテキスト）')}</span>
                <textarea
                  className="tag-editor-lyrics"
                  value={manualLyrics}
                  onChange={(e) => setManualLyrics(e.target.value)}
                  placeholder={'[00:00.00]输入或粘贴歌词…'}
                />
              </label>
            </div>
          </form>
        )}

        <footer className="scrape-modal-footer">
          {mode === 'scrape' && (
            <div className="scrape-policy-row">
              <label>
                <input type="checkbox" checked={overwrite} onChange={(e) => setOverwrite(e.target.checked)} />
                {tx('覆盖已有字段（推荐）', 'Overwrite existing (recommended)', '既存を上書き（推奨）')}
              </label>
            </div>
          )}

          {writableSourceInfo.hasReadOnlyOnly ? (
            <div className="scrape-writeback-readonly">
              <ShieldAlert size={14} />
              <span>{tx('此曲仅位于网盘 / WebDAV（强制只读），保存后仅更新本地曲库。', 'Cloud/WebDAV only (read-only). Updates local library database only.', 'クラウド/WebDAV のみ（読取専用）。ローカル DB のみ更新します。')}</span>
            </div>
          ) : needsWriteBackEnable ? (
            <div className="scrape-writeback-prompt">
              <HardDrive size={14} />
              <span>{tx('当前仅更新本地曲库；如需同步覆盖磁盘音频文件标签：', 'Currently updating library DB only. To overwrite the audio file on disk:', '現在は DB のみ更新します。実ファイルにも書戻す場合：')}</span>
              <button
                type="button"
                className="sonora-btn is-soft is-xs"
                onClick={() => void enableFileWriteBack()}
              >
                {tx('开启本地 / NAS 文件写回', 'Enable File Write-Back', 'ファイル書戻しを有効化')}
              </button>
            </div>
          ) : (
            <div className="scrape-policy-row">
              <label>
                <input
                  type="checkbox"
                  checked={writeBackFile && canWriteBackApplicable}
                  disabled={!canWriteBackApplicable}
                  onChange={(e) => setWriteBackFile(e.target.checked)}
                />
                {tx('同时覆盖写入本地 / NAS 音频文件标签（纯 Rust lofty）', 'Also overwrite Local/NAS audio file tags (pure-Rust lofty)', 'ローカル/NAS 音声ファイルにも上書保存（lofty）')}
              </label>
            </div>
          )}

          {mode === 'manual' && (
            <div className="tag-editor-submit-row">
              <button type="button" className="sonora-btn is-ghost is-sm" onClick={close}>
                {tx('取消', 'Cancel', 'キャンセル')}
              </button>
              <button
                type="submit"
                form="manual-tag-editor-form"
                className="sonora-btn is-primary is-sm"
                disabled={savingManual}
              >
                {savingManual ? <LoaderCircle size={14} className="animate-spin" /> : <Save size={14} />}
                {tx('保存并覆盖标签', 'Save & Overwrite Tags', '保存して上書き')}
              </button>
            </div>
          )}
        </footer>
      </div>
    </Modal>
  );
}
