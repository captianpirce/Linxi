import { useEffect, useState } from 'react';
import { Copy, LoaderCircle, Radio, Sparkles } from 'lucide-react';
import { api } from '../lib/api';
import { useAppStore } from '../store/useAppStore';
import { useI18n } from '../lib/i18n';
import { CATEGORY_LABEL, SUBTYPE_LABEL, cx, formatQuality, formatSampleRate, formatTime } from '../lib/format';
import type { TrackDetail } from '../types';
import { Cover } from './Cover';
import { Modal } from './ui';

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '—';
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function TrackInfoModal() {
  const { tx } = useI18n();
  const trackId = useAppStore((s) => s.trackInfoId);
  const close = useAppStore((s) => s.closeTrackInfo);
  const playerTrackId = useAppStore((s) => s.player.track_id);
  const playerSourceId = useAppStore((s) => s.player.source_id);
  const switchSource = useAppStore((s) => s.switchSource);
  const pushToast = useAppStore((s) => s.pushToast);

  const [detail, setDetail] = useState<TrackDetail | null>(null);
  const [lyricOrigin, setLyricOrigin] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    if (!trackId) {
      setDetail(null);
      setLyricOrigin(null);
      setError(null);
      return undefined;
    }
    let alive = true;
    setLoading(true);
    setError(null);
    setLyricOrigin(null);
    void Promise.all([
      api.libraryGetTrack(trackId),
      api.libraryGetLyrics(trackId).catch(() => null),
    ])
      .then(([res, lrc]) => {
        if (alive) {
          setDetail(res);
          setLyricOrigin(lrc?.origin ?? null);
        }
      })
      .catch((err) => {
        if (alive) setError(err instanceof Error ? err.message : String(err));
      })
      .finally(() => {
        if (alive) setLoading(false);
      });
    return () => {
      alive = false;
    };
  }, [trackId]);

  if (!trackId) return null;

  const copyPath = (value: string) => {
    void navigator.clipboard?.writeText(value).then(
      () => pushToast('success', tx('已复制路径', 'Path copied', 'パスをコピーしました'), value),
      () => pushToast('error', tx('复制失败', 'Copy failed', 'コピー失敗'), value),
    );
  };

  return (
    <Modal
      open
      onClose={close}
      title={tx('曲目详情与多源信息', 'Track Properties & Sources', '曲の詳細・音源情報')}
      subtitle={detail?.title ?? trackId}
      size="lg"
    >
      {loading ? (
        <div className="track-info-state">
          <LoaderCircle size={20} className="animate-spin" />
          <span>{tx('正在读取元数据与音源明细…', 'Loading metadata & source specs…', 'メタデータを読込中…')}</span>
        </div>
      ) : error ? (
        <p className="track-info-state is-error">{error}</p>
      ) : detail ? (
        <div className="track-info-body">
          <div className="track-info-head">
            <Cover
              seed={detail.cover_key ?? `album:${detail.album ?? detail.title}`}
              trackId={detail.id}
              title={detail.title}
              className="track-info-cover"
              highRes
            />
            <div className="track-info-meta">
              <h3>{detail.title}</h3>
              <p className="track-info-artist">{detail.artists.join(' / ') || tx('未知歌手', 'Unknown Artist', '不明なアーティスト')}</p>
              <dl className="track-info-grid">
                <div><dt>{tx('专辑', 'Album', 'アルバム')}</dt><dd>{detail.album ?? '—'}</dd></div>
                <div><dt>{tx('专辑歌手', 'Album Artist', 'アルバム歌手')}</dt><dd>{detail.album_artist ?? '—'}</dd></div>
                <div><dt>{tx('流派', 'Genre', 'ジャンル')}</dt><dd>{detail.genre ?? '—'}</dd></div>
                <div><dt>{tx('年份', 'Year', '発売年')}</dt><dd>{detail.year ?? '—'}</dd></div>
                <div><dt>{tx('时长', 'Duration', '再生時間')}</dt><dd>{formatTime(detail.duration_ms)}</dd></div>
                <div><dt>{tx('播放次数', 'Plays', '再生回数')}</dt><dd>{detail.play_count}</dd></div>
              </dl>
              <div className="track-info-badges">
                {detail.hires && <span className="quality-tag is-hires">Hi-Res</span>}
                <span className="track-info-pill">
                  <Sparkles size={11} />
                  {lyricOrigin === 'scraped'
                    ? tx('在线刮削歌词', 'Scraped Lyrics', '取得済み歌詞')
                    : detail.has_embedded_lrc
                      ? tx('内嵌歌词', 'Embedded Lyrics', '内蔵歌詞')
                      : detail.has_sidecar_lrc
                        ? tx('同目录 .lrc', 'Sidecar .lrc', '外部 .lrc')
                        : tx('暂无歌词', 'No Lyrics', '歌詞なし')}
                </span>
                <span className="track-info-pill">
                  {detail.cover_key?.startsWith('scraped:')
                    ? tx('在线刮削封面', 'Scraped Cover', '取得済みカバー')
                    : detail.has_embedded_cover
                      ? tx('内嵌封面', 'Embedded Cover', '内蔵カバー')
                      : tx('生成封面', 'Generated Cover', '生成カバー')}
                </span>
                <button
                  type="button"
                  className="sonora-btn is-soft is-xs"
                  onClick={() => {
                    const tid = detail.id;
                    close();
                    useAppStore.getState().openScrapeModal(tid);
                  }}
                >
                  <Sparkles size={12} /> {tx('编辑 / 刮削标签', 'Edit / Scrape Tags', 'タグ編集・取得')}
                </button>
              </div>
            </div>
          </div>

          <section className="track-info-sources">
            <h4>
              <Radio size={15} />
              <span>{tx(`物理音源（${detail.sources.length}）`, `Physical Sources (${detail.sources.length})`, `物理音源 (${detail.sources.length})`)}</span>
            </h4>
            <div className="track-info-source-list">
              {detail.sources.map((src) => {
                const isActive = playerTrackId === detail.id && playerSourceId === src.id;
                const rgTrack = src.replay_gain_track_db != null ? `${src.replay_gain_track_db >= 0 ? '+' : ''}${src.replay_gain_track_db.toFixed(2)} dB` : '—';
                const rgAlbum = src.replay_gain_album_db != null ? `${src.replay_gain_album_db >= 0 ? '+' : ''}${src.replay_gain_album_db.toFixed(2)} dB` : '—';
                return (
                  <article key={src.id} className={cx('track-info-source-card', isActive && 'is-active')}>
                    <div className="track-info-source-top">
                      <span className={cx('status-dot', src.online ? 'is-green' : 'is-gray')} />
                      <strong>{src.provider_name}</strong>
                      <span className="source-kind-tag">{CATEGORY_LABEL[src.category] ?? src.category}</span>
                      <span className="source-subtype-tag">{SUBTYPE_LABEL[src.subtype] ?? src.subtype}</span>
                      {isActive && <span className="imm-source-now">{tx('播放中', 'Playing', '再生中')}</span>}
                      <div className="ml-auto flex items-center gap-1.5">
                        <button
                          type="button"
                          className="sonora-btn is-ghost is-xs"
                          onClick={() => copyPath(src.remote_path || src.remote_key)}
                          title={tx('复制路径', 'Copy Path', 'パスをコピー')}
                        >
                          <Copy size={12} /> {tx('复制', 'Copy', 'コピー')}
                        </button>
                        {playerTrackId === detail.id && !isActive && src.online && (
                          <button
                            type="button"
                            className="sonora-btn is-soft is-xs"
                            onClick={() => {
                              void switchSource(detail.id, src.id, false);
                              close();
                            }}
                          >
                            {tx('切换至此源', 'Switch', '切替')}
                          </button>
                        )}
                      </div>
                    </div>
                    <p className="track-info-path" title={src.remote_path || src.remote_key}>{src.remote_path || src.remote_key}</p>
                    <dl className="track-info-source-specs">
                      <div><dt>{tx('规格', 'Format', '形式')}</dt><dd>{formatQuality(src.codec, src.sample_rate, src.bit_depth, src.bitrate)}</dd></div>
                      <div><dt>{tx('采样 / 声道', 'Rate / Ch', 'サンプリング')}</dt><dd>{src.sample_rate ? formatSampleRate(src.sample_rate) : '—'}{src.channels ? ` · ${src.channels}ch` : ''}</dd></div>
                      <div><dt>{tx('文件大小', 'Size', 'サイズ')}</dt><dd>{formatBytes(src.file_size)}</dd></div>
                      <div><dt>ReplayGain</dt><dd>T: {rgTrack} · A: {rgAlbum}</dd></div>
                    </dl>
                  </article>
                );
              })}
            </div>
          </section>
        </div>
      ) : null}
    </Modal>
  );
}
