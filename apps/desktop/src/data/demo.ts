import type {
  AlbumSummary,
  AppSettings,
  ArtistSummary,
  ChannelStatus,
  DriverDescriptor,
  DriverField,
  FolderEntry,
  GenreSummary,
  LibraryCounts,
  LyricsDocument,
  PlaybackSettings,
  Playlist,
  ProviderCategory,
  ProviderConfig,
  ProviderSubtype,
  Track,
  TrackSource,
} from '../types';
import { CLOUD_CHANNEL_LABEL, CLOUD_CHANNEL_ORDER, formatQuality } from '../lib/format';

const NOW = Date.now();
const HOUR = 3_600_000;
const DAY = 24 * HOUR;

const field = (
  key: string,
  label: string,
  kind: DriverField['kind'] = 'text',
  options: Partial<Pick<DriverField, 'required' | 'secret' | 'default_value' | 'options' | 'help'>> = {},
): DriverField => ({
  key,
  label,
  kind,
  required: options.required ?? false,
  secret: options.secret ?? false,
  default_value: options.default_value ?? null,
  options: options.options ?? [],
  help: options.help ?? '',
});

export const DEMO_DESCRIPTORS: DriverDescriptor[] = [
  {
    subtype: 'local',
    display_name: '本地文件',
    category: 'local',
    openlist_reference: '本机磁盘',
    auth_modes: ['local'],
    fields: [
      field('root_paths', '音乐目录', 'text', { required: true, default_value: 'D:\\Music', help: '多个目录可使用分号分隔。' }),
      field('follow_symlinks', '跟随符号链接', 'boolean', { default_value: 'false' }),
    ],
    capabilities: ['scan', 'playback', 'embeddable-tags', 'sidecar-lrc'],
  },
  {
    subtype: 'smb',
    display_name: 'SMB / Samba',
    category: 'nas',
    openlist_reference: '局域网共享',
    auth_modes: ['password'],
    fields: [
      field('host', '主机地址', 'text', { required: true, help: '例如 192.168.31.20。' }),
      field('port', '端口', 'number', { required: true, default_value: '445' }),
      field('share', '共享名称', 'text', { required: true, default_value: 'Music' }),
      field('username', '用户名', 'text', { required: true }),
      field('password', '密码', 'password', { required: true, secret: true }),
      field('domain', '域（可选）', 'text'),
    ],
    capabilities: ['scan', 'playback', 'lan-direct'],
  },
  {
    subtype: 'smb_mounted',
    display_name: 'SMB 挂载点',
    category: 'nas',
    openlist_reference: '系统已挂载磁盘',
    auth_modes: ['local'],
    fields: [
      field('mount_path', '挂载路径', 'text', { required: true, help: '填写系统已经挂载好的 NAS 路径。' }),
      field('root_path', '子目录', 'text', { default_value: '/' }),
    ],
    capabilities: ['scan', 'playback', 'lan-direct'],
  },
  {
    subtype: 'webdav_nas',
    display_name: 'WebDAV NAS',
    category: 'nas',
    openlist_reference: '局域网 WebDAV',
    auth_modes: ['basic'],
    fields: [
      field('url', 'WebDAV 地址', 'text', { required: true, help: '以 http:// 或 https:// 开头。' }),
      field('username', '用户名', 'text', { required: true }),
      field('password', '密码', 'password', { required: true, secret: true }),
      field('root_path', '根目录', 'text', { default_value: '/' }),
    ],
    capabilities: ['scan', 'playback', 'lan-direct'],
  },
  ...[
    ['pan115', '115 网盘', 'qr_login', 'cookie'],
    ['quark', '夸克网盘', 'cookie', 'cookie'],
    ['tianyi', '天翼云盘', 'password', 'password'],
    ['pan123', '123 云盘', 'password', 'password'],
    ['mobile_cloud', '移动云盘', 'password', 'password'],
  ].map(([subtype, displayName, primaryAuth, fallbackAuth]): DriverDescriptor => ({
    subtype: subtype as ProviderSubtype,
    display_name: displayName,
    category: 'cloud',
    openlist_reference: '云端标准协议',
    auth_modes: primaryAuth === fallbackAuth ? [primaryAuth] : [primaryAuth, fallbackAuth],
    fields:
      primaryAuth === 'password'
        ? [
            field('username', '账号', 'text', { required: true }),
            field('password', '密码', 'password', { required: true, secret: true }),
            field('root_path', '根目录', 'text', { default_value: '/' }),
          ]
        : [
            field('cookie', 'Cookie / 会话凭证', 'password', { required: false, secret: true, help: '可选择扫码授权，凭证不会写入普通配置。' }),
            field('root_path', '根目录', 'text', { default_value: '/' }),
          ],
    capabilities: ['scan', 'playback', 'oauth-or-cookie'],
  })),
  {
    subtype: 'google_drive',
    display_name: 'Google Drive',
    category: 'cloud',
    openlist_reference: 'OAuth 2.0',
    auth_modes: ['oauth', 'token'],
    fields: [
      field('client_id', 'Client ID', 'text', { required: true }),
      field('client_secret', 'Client Secret', 'password', { required: true, secret: true }),
      field('refresh_token', 'Refresh Token', 'password', { required: false, secret: true, help: '选择 OAuth 授权后可留空。' }),
      field('root_folder', '根目录 ID', 'text', { default_value: 'root' }),
    ],
    capabilities: ['scan', 'playback', 'oauth'],
  },
  {
    subtype: 'webdav_cloud',
    display_name: 'WebDAV 网盘',
    category: 'cloud',
    openlist_reference: '远程 WebDAV',
    auth_modes: ['basic'],
    fields: [
      field('url', 'WebDAV 地址', 'text', { required: true }),
      field('username', '用户名', 'text', { required: true }),
      field('password', '密码', 'password', { required: true, secret: true }),
      field('root_path', '根目录', 'text', { default_value: '/' }),
    ],
    capabilities: ['scan', 'playback', 'remote-sync'],
  },
];

export function defaultDemoSettings(): AppSettings {
  const playback: PlaybackSettings = {
    lan_first: true,
    replay_gain_enabled: true,
    replay_gain_mode: 'track',
    virtual_spectrum: true,
  };
  return {
    schema_version: 1,
    appearance: {
      theme: 'dark',
      accent_preset: 'hyperblue',
      accent_color: '#72d6ff',
      library_view: 'list',
      open_immersive: false,
      glass_effect: false,
      performance_mode: 'balanced',
      cover_ambient: false,
      theme_skin: 'starline_night',
      immersive_style: 'starline',
      design_version: 4,
    },
    lyrics_window: {
      enabled: false,
      style: 'glass',
      lines: 'double',
      font_px: 28,
      locked: false,
      width: 780,
      height: 150,
      x: null,
      y: null,
    },
    playback,
    scraper: {
      enabled: false,
      mode: 'missing_only',
      fields: { cover: true, lyrics: true, genre_year: true, album_meta: true },
      sources: { musicbrainz: true, lrclib: true, itunes: true, acoustid: false },
      acoustid_client_key: '',
      request_timeout_ms: 5000,
    },
    sync: {
      enabled: false,
      url: '',
      username: '',
      root_path: 'sonora',
      sync_settings: true,
      sync_user_state: true,
      sync_library_snapshot: false,
      sync_credentials: false,
      last_sync_at: null,
      remote_etag: null,
      last_error: null,
    },
    cache: {
      cache_dir: null,
      clear_on_exit: false,
    },
  };
}

interface TrackSeed {
  id: string;
  title: string;
  artist: string;
  album: string;
  genre: string;
  year: number;
  durationMs: number;
  codec: 'FLAC' | 'ALAC' | 'WAV' | 'MP3' | 'AAC';
  sampleRate: number;
  bitDepth: number;
  bitrate: number;
  favorite?: boolean;
  lastPlayedHoursAgo?: number;
  playCount: number;
  sources: SourceKind[];
}

type SourceKind = 'local' | 'nas' | 'pan115' | 'quark';

const TRACK_SEEDS: TrackSeed[] = [
  { id: 't01', title: '潮汐备忘录', artist: '林汐', album: '潮汐备忘录', genre: '氛围流行', year: 2025, durationMs: 252000, codec: 'FLAC', sampleRate: 96000, bitDepth: 24, bitrate: 2411000, favorite: true, lastPlayedHoursAgo: 0.2, playCount: 48, sources: ['local', 'nas'] },
  { id: 't02', title: '退潮以后', artist: '林汐', album: '潮汐备忘录', genre: '氛围流行', year: 2025, durationMs: 228000, codec: 'FLAC', sampleRate: 96000, bitDepth: 24, bitrate: 2205000, lastPlayedHoursAgo: 6, playCount: 21, sources: ['local'] },
  { id: 't03', title: '盐风来信', artist: '林汐', album: '潮汐备忘录', genre: '氛围流行', year: 2025, durationMs: 245000, codec: 'ALAC', sampleRate: 44100, bitDepth: 16, bitrate: 951000, lastPlayedHoursAgo: 30, playCount: 16, sources: ['local', 'nas'] },
  { id: 't04', title: '夜航星图', artist: '北纬三十', album: '夜航星图', genre: '电子', year: 2024, durationMs: 236000, codec: 'FLAC', sampleRate: 192000, bitDepth: 24, bitrate: 4822000, favorite: true, lastPlayedHoursAgo: 2, playCount: 67, sources: ['local', 'pan115', 'quark'] },
  { id: 't05', title: '低空轨道', artist: '北纬三十', album: '夜航星图', genre: '电子', year: 2024, durationMs: 262000, codec: 'FLAC', sampleRate: 96000, bitDepth: 24, bitrate: 2506000, lastPlayedHoursAgo: 20, playCount: 29, sources: ['local', 'nas'] },
  { id: 't06', title: '海岸线电台', artist: '北纬三十', album: '夜航星图', genre: '电子', year: 2024, durationMs: 217000, codec: 'WAV', sampleRate: 192000, bitDepth: 24, bitrate: 9216000, lastPlayedHoursAgo: 48, playCount: 14, sources: ['local'] },
  { id: 't07', title: '橘子汽水日落', artist: '苏晚晴', album: '橘子汽水日落', genre: '独立流行', year: 2025, durationMs: 201000, codec: 'FLAC', sampleRate: 48000, bitDepth: 24, bitrate: 1690000, favorite: true, lastPlayedHoursAgo: 1, playCount: 53, sources: ['local', 'quark'] },
  { id: 't08', title: '漫漫晴天', artist: '苏晚晴', album: '橘子汽水日落', genre: '独立流行', year: 2025, durationMs: 224000, codec: 'ALAC', sampleRate: 48000, bitDepth: 24, bitrate: 1540000, lastPlayedHoursAgo: 28, playCount: 18, sources: ['local'] },
  { id: 't09', title: '山的背面', artist: '白屿', album: '山的背面', genre: '民谣', year: 2023, durationMs: 276000, codec: 'FLAC', sampleRate: 96000, bitDepth: 24, bitrate: 2330000, favorite: true, lastPlayedHoursAgo: 4, playCount: 36, sources: ['local', 'nas'] },
  { id: 't10', title: '木屋与雾', artist: '白屿', album: '山的背面', genre: '民谣', year: 2023, durationMs: 238000, codec: 'MP3', sampleRate: 44100, bitDepth: 16, bitrate: 320000, lastPlayedHoursAgo: 60, playCount: 12, sources: ['local'] },
  { id: 't11', title: '纸月亮', artist: '木槿', album: '纸月亮', genre: '爵士', year: 2024, durationMs: 248000, codec: 'ALAC', sampleRate: 96000, bitDepth: 24, bitrate: 2700000, favorite: true, lastPlayedHoursAgo: 3, playCount: 44, sources: ['local', 'nas', 'pan115'] },
  { id: 't12', title: '凌晨两点半', artist: '木槿', album: '纸月亮', genre: '爵士', year: 2024, durationMs: 302000, codec: 'FLAC', sampleRate: 44100, bitDepth: 16, bitrate: 912000, lastPlayedHoursAgo: 8, playCount: 25, sources: ['local'] },
  { id: 't13', title: '琥珀时间', artist: '林汐', album: '琥珀时间', genre: '氛围流行', year: 2023, durationMs: 284000, codec: 'FLAC', sampleRate: 192000, bitDepth: 24, bitrate: 4680000, favorite: true, lastPlayedHoursAgo: 12, playCount: 71, sources: ['local', 'nas', 'pan115'] },
  { id: 't14', title: '霓虹植物园', artist: '空山乐队', album: '霓虹植物园', genre: '摇滚', year: 2025, durationMs: 251000, codec: 'WAV', sampleRate: 96000, bitDepth: 24, bitrate: 4608000, lastPlayedHoursAgo: 5, playCount: 33, sources: ['local', 'nas'] },
  { id: 't15', title: '光合作用', artist: '空山乐队', album: '霓虹植物园', genre: '摇滚', year: 2025, durationMs: 213000, codec: 'FLAC', sampleRate: 48000, bitDepth: 24, bitrate: 1720000, lastPlayedHoursAgo: 36, playCount: 19, sources: ['local'] },
  { id: 't16', title: '星期八的雨', artist: '苏晚晴', album: '橘子汽水日落', genre: '独立流行', year: 2024, durationMs: 232000, codec: 'AAC', sampleRate: 44100, bitDepth: 16, bitrate: 256000, favorite: true, lastPlayedHoursAgo: 16, playCount: 27, sources: ['local', 'quark'] },
];

const PROVIDERS: ProviderConfig[] = [
  {
    id: 'local-library',
    category: 'local',
    subtype: 'local',
    display_name: '本地音乐',
    config: { root_paths: 'D:\\Music', follow_symlinks: false },
    enabled: true,
    online_state: 'online',
    last_check_at: NOW - 42_000,
    last_error_code: null,
    priority: 1,
    has_credentials: true,
    committed_scan_gen: 12,
  },
  {
    id: 'nas-study',
    category: 'nas',
    subtype: 'smb',
    display_name: '书房 NAS',
    config: { host: '192.168.31.20', port: 445, share: 'Music', username: 'sonora', domain: '' },
    enabled: true,
    online_state: 'online',
    last_check_at: NOW - 36_000,
    last_error_code: null,
    priority: 2,
    has_credentials: true,
    committed_scan_gen: 8,
  },
  {
    id: 'cloud-115-home',
    category: 'cloud',
    subtype: 'pan115',
    display_name: '115 网盘',
    config: { root_path: '/音乐', auth_mode: 'qr_login' },
    enabled: true,
    online_state: 'online',
    last_check_at: NOW - 51_000,
    last_error_code: null,
    priority: 10,
    has_credentials: true,
    committed_scan_gen: 5,
  },
  {
    id: 'cloud-quark-home',
    category: 'cloud',
    subtype: 'quark',
    display_name: '夸克网盘',
    config: { root_path: '/收藏', auth_mode: 'cookie' },
    enabled: true,
    online_state: 'online',
    last_check_at: NOW - 64_000,
    last_error_code: null,
    priority: 11,
    has_credentials: true,
    committed_scan_gen: 4,
  },
];

const CLOUD_CHANNELS: ChannelStatus[] = CLOUD_CHANNEL_ORDER.map((channel) => {
  const instances = PROVIDERS.filter((p) => p.category === 'cloud' && channelForSubtype(p.subtype) === channel);
  return {
    channel,
    label: CLOUD_CHANNEL_LABEL[channel],
    online: instances.some((p) => p.enabled && p.online_state === 'online'),
    configured: instances.length > 0,
    instance_count: instances.length,
  };
});

function channelForSubtype(subtype: ProviderSubtype) {
  switch (subtype) {
    case 'pan115':
      return 'pan115';
    case 'quark':
      return 'quark';
    case 'tianyi':
      return 'tianyi';
    case 'pan123':
      return 'pan123';
    case 'mobile_cloud':
      return 'mobile_cloud';
    case 'google_drive':
      return 'google_drive';
    case 'webdav_cloud':
      return 'webdav';
    default:
      return null;
  }
}

function extFor(codec: TrackSeed['codec']): string {
  switch (codec) {
    case 'ALAC':
      return 'm4a';
    case 'MP3':
      return 'mp3';
    case 'AAC':
      return 'm4a';
    default:
      return codec.toLowerCase();
  }
}

function qualityForSource(seed: TrackSeed, kind: SourceKind) {
  if (kind === 'local') {
    return { codec: seed.codec, sampleRate: seed.sampleRate, bitDepth: seed.bitDepth, bitrate: seed.bitrate };
  }
  if (kind === 'nas') {
    return { codec: seed.codec === 'MP3' || seed.codec === 'AAC' ? 'FLAC' : seed.codec, sampleRate: 96000, bitDepth: 24, bitrate: Math.max(seed.bitrate, 2300000) };
  }
  if (kind === 'pan115') {
    const hi = seed.sampleRate >= 192000;
    return { codec: 'FLAC', sampleRate: hi ? 96000 : 44100, bitDepth: hi ? 24 : 16, bitrate: hi ? 2410000 : 930000 };
  }
  return { codec: 'AAC', sampleRate: 44100, bitDepth: 16, bitrate: 320000 };
}

function sourcesFor(trackIndex: number, seed: TrackSeed): TrackSource[] {
  const ext = extFor(seed.codec);
  const fileName = `${String(trackIndex + 1).padStart(2, '0')} ${seed.title}.${ext}`;
  return seed.sources.map((kind, index) => {
    const quality = qualityForSource(seed, kind);
    const providerId =
      kind === 'local' ? 'local-library' : kind === 'nas' ? 'nas-study' : kind === 'pan115' ? 'cloud-115-home' : 'cloud-quark-home';
    const providerName = kind === 'local' ? '本地音乐' : kind === 'nas' ? '书房 NAS' : kind === 'pan115' ? '115 网盘' : '夸克网盘';
    const category: ProviderCategory = kind === 'local' ? 'local' : kind === 'nas' ? 'nas' : 'cloud';
    const subtype: ProviderSubtype = kind === 'local' ? 'local' : kind === 'nas' ? 'smb' : kind === 'pan115' ? 'pan115' : 'quark';
    const remotePath =
      kind === 'local'
        ? `D:\\Music\\${seed.album}\\${fileName}`
        : kind === 'nas'
          ? `\\\\192.168.31.20\\Music\\${seed.album}\\${fileName}`
          : kind === 'pan115'
            ? `/音乐/${seed.album}/${fileName}`
            : `/收藏/${seed.album}/${fileName}`;
    const gain = kind === 'local' ? -5.8 - (trackIndex % 4) * 0.4 : kind === 'nas' ? -5.6 - (trackIndex % 4) * 0.4 : -6.1;
    return {
      id: `src-${seed.id}-${kind}`,
      track_id: seed.id,
      provider_id: providerId,
      provider_name: providerName,
      category,
      subtype,
      remote_key: `${providerId}:${remotePath}`,
      remote_path: remotePath,
      file_size: Math.round((quality.bitrate / 8) * (seed.durationMs / 1000) * 1.03),
      mtime_ms: NOW - (trackIndex + 3) * DAY,
      etag: `demo-${seed.id}-${kind}`,
      codec: quality.codec,
      sample_rate: quality.sampleRate,
      bit_depth: quality.bitDepth,
      bitrate: quality.bitrate,
      channels: 2,
      replay_gain_track_db: gain,
      replay_gain_track_peak: 0.92 - (trackIndex % 3) * 0.03,
      replay_gain_album_db: gain - 0.3,
      replay_gain_album_peak: 0.95,
      duration_ms: seed.durationMs,
      has_embedded_cover: true,
      has_embedded_lrc: seed.id !== 't15',
      online: true,
      is_preferred: index === 0,
      preferred_reason: index === 0 ? '本地优先' : kind === 'nas' ? '局域网直连' : '云端备份',
    };
  });
}

interface DemoAlbumMeta {
  name: string;
  year: number;
}

const ALBUM_ORDER: DemoAlbumMeta[] = [
  { name: '潮汐备忘录', year: 2025 },
  { name: '夜航星图', year: 2024 },
  { name: '橘子汽水日落', year: 2025 },
  { name: '山的背面', year: 2023 },
  { name: '纸月亮', year: 2024 },
  { name: '琥珀时间', year: 2023 },
  { name: '霓虹植物园', year: 2025 },
];

const LYRIC_LINES: Record<string, string[]> = {
  t01: [
    '潮水把|黄昏|推成|一封|长信',
    '盐粒|落在|你未|寄出的|姓名',
    '灯塔|数着|归航|迟到的|脚印',
    '我在|退潮的|沙滩|捡起|回声',
    '风把|日历|翻到|夏天的|背面',
    '每一道|浪|都写着|同一句|晚安',
    '如果|思念|也有|涨落的|时刻',
    '请把|这片海|留在|我的|耳边',
    '月光|慢慢|校对|漫长的|等待',
    '你是|潮汐|留给|我的|备忘录',
  ],
  t02: [
    '退潮以后|礁石|露出|沉默的|轮廓',
    '我们|留下的|脚印|被海|轻轻|抹去',
    '风停了|海鸥|飞向|更远的|天边',
    '搁浅的|小船|还在|等一次|出发',
    '那些|没说完的|话|沉入|蓝色的|海底',
    '像贝壳|把心事|藏进|细小的|纹路',
    '你说|告别|不过是|另一种|靠岸',
    '我在|空荡的|码头|学会|和自己|相处',
    '等下一次|潮水|漫过|清晨的|堤岸',
    '会有|新的|故事|在浪花里|醒来',
  ],
  t03: [
    '盐风|从南边|吹来|带着|你的|字迹',
    '信封上|没有|地址|只有|一枚|贝壳',
    '你写|北方的|冬天|很早就|黑了',
    '炉火|照着|窗台|像未|熄灭的|星',
    '你说|海边的|日子|慢得|像一首|老歌',
    '每一个|黄昏|都值得|认真|收藏',
    '我把|信纸|折成|一只|小小的|船',
    '放进|梦里|那条|通往|春天的|河',
    '等盐风|再次|吹过|我的|窗台',
    '我会|认出|你留在|字里|行间的|光',
    '请记得|远方|总有一盏|灯|为你|亮着',
  ],
  t04: [
    '把城市|调成|静音|让星光|接管|夜空',
    '我们|沿着|虚线|飞向|未命名|星座',
    '云层|在脚下|铺开|深蓝的|海图',
    '引擎|轻轻|哼着|一首|关于|远方的|歌',
    '别怕|迷路|每一颗|星|都是|坐标',
    '银河|只是|宇宙|写给|夜晚的|情书',
    '我看见|极光|在|地平线|缓慢|展开',
    '像你|曾在|梦里|描述过的|那种|自由',
    '当黎明|靠近|请把|这页|星图|折好',
    '下一个|夜航|我们|还会|再次|相遇',
  ],
  t05: [
    '低空|轨道|绕过|沉睡的|街区',
    '霓虹|在车窗外|拉长|成一道道|光年',
    '我数着|路灯|像数着|未读的|讯息',
    '信号灯|把夜晚|切成|红与|蓝的|片段',
    '请不要|叫醒|这座|假装|安静的城市',
    '让心跳|和|节拍器|保持|同样的|频率',
    '我们|沿着|低空|划过|你的|梦境',
    '在离地|三百米|的地方|练习|失重',
    '等清晨|第一班|列车|驶出|站台',
    '我会|把|这一夜的|星光|慢慢|降落',
  ],
  t06: [
    '这里是|海岸线|电台|正在|播放|晚风',
    '请调频|到|北纬三十|度|的|夏天',
    '如果你|听见|潮声|请不必|感到|意外',
    '那是|大海|替我|说出的|开场白',
    '接下来|这首歌|送给|还没|回家的人',
    '愿所有|漂泊|都能|找到|自己的|港湾',
    '信号|忽远忽近|像记忆|里|的|某个|片段',
    '但总|有一段|旋律|会|稳稳|接住|你',
    '夜深了|请把|音量|调到|刚好|听见|星星',
    '这里是|海岸线|电台|晚安|好梦',
  ],
  t07: [
    '拧开|一瓶|橘子味|的|日落',
    '气泡|顺着|吸管|爬上|微甜的|云朵',
    '你骑车|经过|那条|种满|香樟的|街',
    '影子|被夕阳|拉成|一封|长长的|信',
    '蝉鸣|是夏天|最认真|的|背景|音乐',
    '冰块|碰杯|叮叮当当|像小小的|烟花',
    '我们把|烦恼|留给|晚风|去|处理',
    '只带走|橘子汽水|一样的|好心情',
    '等到|最后一抹|橘色|沉入|楼宇',
    '记得|把今天|装进|口袋|慢慢|回味',
    '星期八|如果|下雨|也没关系',
  ],
  t08: [
    '连绵的|雨|终于|停在|清晨|六点',
    '窗台|晒着|刚刚|醒来的|阳光',
    '我把|旧外套|挂在|门后|的|晴天里',
    '风一吹|整间屋子|都是|肥皂的|清香',
    '漫漫|晴天|不必|赶着|去往|哪里',
    '坐在|台阶上|看云|慢慢|变成|棉花糖',
    '你发来|消息|说|路边的|花|开了',
    '我回|一个|太阳|和|三颗|跳动的|心',
    '生活|偶尔|阴天|也没有|关系',
    '太阳|只是|在云后|认真地|等我们',
    '把|今天|过成|一首|轻轻的|歌',
  ],
  t09: [
    '山的背面|藏着|一条|不赶路的|溪流',
    '石头|被岁月|磨得|温柔又|安静',
    '我背着|旧吉他|走过|长长的|木桥',
    '云雾|从山谷|升起|像谁|轻轻|叹气',
    '城里|的|灯火|此刻|一定|很远',
    '远得|只剩|一轮|不慌|不忙的|月亮',
    '你问|我为什么|总想|往|山里|走',
    '大概|是风|从不催|任何人|回答',
    '山顶的|松树|记得|每一个|迷路的|旅人',
    '它把|影子|借给|黄昏|把寂静|借给我',
    '等雾散了|我就|下山|带着|一身|松香',
  ],
  t10: [
    '木屋|坐在|半山腰|听雾|经过',
    '烟囱|吐出|一小朵|慢吞吞|的|云',
    '柴火|噼啪|讲着|去年|冬天的|故事',
    '茶壶|在炉上|哼着|没歌词|的|调子',
    '我推开窗|放进|一声|早起的|鸟鸣',
    '松针上的|露水|正好|落进|我的|掌心',
    '如果|你也|厌倦了|不断|加速的|日程',
    '就来|这里|和雾|一起|什么|也不想',
    '等炊烟|散去|我们|去林间|捡松果',
    '把|一整个|下午|走成|一条|安静|的|线',
  ],
  t11: [
    '我用|旧报纸|折了|一枚|月亮',
    '把它|挂在你|回家|会经过的|窗旁',
    '它不会|发光|却认得|你脚步|的|声响',
    '在凌晨|的街口|替我|把夜色|照亮',
    '钢琴|把|蓝色|信封|拆成|缓慢|的|雨',
    '每个音符|都|落在|杯沿|晃动的|影子里',
    '你说|城市|太吵|真心话|总要|小声|讲',
    '于是|我把|心事|写成|一支|慵懒的|爵士',
    '纸月亮|也会有|潮湿的|晚上',
    '只要你|抬头|它就在|老地方|等你',
    '等一杯|咖啡|从热|坐到|微凉',
  ],
  t12: [
    '凌晨|两点半|街灯|还没有|睡意',
    '末班车|载着|几颗|疲惫的|星',
    '便利店|的灯|把影子|拉得|很瘦',
    '热咖啡|的雾气|在玻璃上|写诗',
    '我坐在|靠窗|的|第二个|位置',
    '看雨滴|把霓虹|翻译成|模糊的|句子',
    '有些人|只在|深夜|才敢|想起',
    '有些话|只在|心里|反复|练习',
    '萨克斯|替我说出|那一句|没关系',
    '天快亮了|就把|心事|留在|这里',
    '等早晨|到来|再做一个|体面的|大人',
  ],
  t13: [
    '把钟表|拨慢|半格|让黄昏|多停留|一会儿',
    '阳光|穿过|玻璃|在|木地板上|凝成|琥珀',
    '我们|坐在|旧沙发|里|听|唱片|慢慢转',
    '灰尘|在|光柱里|跳着|一支|很旧的|舞',
    '那些|被时间|封存的|温柔|从未|褪色',
    '只是|换了一种|方式|陪在|我们|身旁',
    '你递来|一杯|热茶|说|冬天|也不坏',
    '我点点头|看窗外|银杏|铺满|整条|街',
    '如果|此刻|可以|被|好好|收藏',
    '我希望|它像|琥珀|一样|透明|又|恒久',
    '等很多年|以后再|打开|仍然|有余温',
  ],
  t14: [
    '午夜|十二点|霓虹|开始|发芽',
    '藤蔓|沿着|高架桥|悄悄|攀爬',
    '粉色的|光|落在|你|扬起的|衣角',
    '整座城市|变成|一座|会呼吸的|花园',
    '快跟上|鼓点|别|停在|原地',
    '让|节拍|像|光合作用|穿过|身体',
    '我们是|夜里|最倔强的|植物',
    '向着|闪电|也|可以|开出花来',
    '把音量|推高|一格|再高|一格',
    '听|整片|夜空|和我们|一起|合唱',
    '天亮之前|这里|永远|不会|打烊',
  ],
  t15: [
    '把窗帘|拉开|让|第一束|光|进来',
    '昨晚的|疲惫|在|叶脉里|慢慢|蒸发',
    '我们|需要|的|其实|并不|太多',
    '一点|阳光|一点|水|和一个|好天气',
    '光合作用|把|二氧化碳|写成|氧气',
    '就像|一首|好歌|把|沉默|写成|呼吸',
    '如果你|觉得|世界|有一点|重',
    '就靠|近一点|绿色的|声音',
    '在|树荫下|伸一个|大大的|懒腰',
    '把|没电的|心情|重新|充满',
    '明天|又是|亮晶晶|的|一天',
  ],
  t16: [
    '日历|翻到|最后|多出|一个|星期八',
    '那里|下着|一场|不赶时间|的|雨',
    '街上|的伞|开成|五颜六色|的|蘑菇',
    '积水|倒映|整座|慢下来|的|城',
    '我踩着|水花|去|买|一袋|热栗子',
    '遇见|一只|躲雨|的|橘猫|在屋檐下',
    '如果|多出|一天|你会|用来|做什么',
    '我想|什么也不做|只是|好好|听雨',
    '听它|敲着|窗|敲着|屋檐|敲着|下午',
    '听它|把|平凡|的|日子|洗得|发亮',
    '星期八|结束|之前|记得|把伞|晾干',
  ],
};

export function buildLyrics(trackId: string, durationMs: number, rawLines: string[]): LyricsDocument {
  const first = 4800;
  const last = Math.max(first + 35_000, durationMs - 11_000);
  const gap = rawLines.length > 1 ? (last - first) / (rawLines.length - 1) : 0;
  const lines = rawLines.map((raw, index) => {
    const timeMs = Math.round(first + gap * index);
    const nextTime = index < rawLines.length - 1 ? Math.round(first + gap * (index + 1)) : Math.min(durationMs - 1500, timeMs + Math.max(5200, gap * 0.9));
    const chunks = raw.split('|').filter(Boolean);
    const totalChars = chunks.reduce((total, chunk) => total + Array.from(chunk).length, 0) || 1;
    const span = Math.max(2200, (nextTime - timeMs) * 0.82);
    let consumed = 0;
    const words = chunks.map((chunk) => {
      const start = timeMs + Math.round((consumed / totalChars) * span);
      consumed += Array.from(chunk).length;
      return { time_ms: start, text: chunk };
    });
    return { time_ms: timeMs, text: chunks.join(''), words };
  });
  return {
    track_id: trackId,
    origin: 'embedded',
    synced: true,
    lines,
    raw: rawLines.map((line) => line.replace(/\|/g, '')).join('\n'),
  };
}

const FOLDER_SEEDS: Array<{ path: string; trackIds: string[] }> = [
  { path: 'D:\\Music\\华语流行', trackIds: ['t01', 't02', 't03', 't07', 't08', 't13', 't16'] },
  { path: 'D:\\Music\\电子氛围', trackIds: ['t04', 't05', 't06'] },
  { path: 'D:\\Music\\民谣与爵士', trackIds: ['t09', 't10', 't11', 't12'] },
  { path: 'D:\\Music\\乐队现场', trackIds: ['t14', 't15'] },
];

const PLAYLIST_SEEDS: Array<{ id: string; name: string; description: string; trackIds: string[]; daysAgo: number }> = [
  {
    id: 'pl-night-drive',
    name: '深夜公路',
    description: '适合夜行与车窗外的风',
    trackIds: ['t04', 't05', 't01', 't13', 't11'],
    daysAgo: 12,
  },
  {
    id: 'pl-sunday-slow',
    name: '周日下午的松弛感',
    description: '阳光、茶和一首不赶时间的歌',
    trackIds: ['t07', 't08', 't09', 't10', 't16'],
    daysAgo: 7,
  },
  {
    id: 'pl-lossless-picks',
    name: '无损试音精选',
    description: '从 24bit/192kHz 到爵士现场',
    trackIds: ['t01', 't04', 't11', 't13', 't14'],
    daysAgo: 3,
  },
];

export interface DemoData {
  tracks: Track[];
  sources: Record<string, TrackSource[]>;
  lyrics: Record<string, LyricsDocument>;
  providers: ProviderConfig[];
  channels: ChannelStatus[];
  descriptors: DriverDescriptor[];
  playlists: Playlist[];
  playlistTracks: Record<string, string[]>;
  folders: FolderEntry[];
  folderTracks: Record<string, string[]>;
  settings: AppSettings;
  counts: LibraryCounts;
}

export function createDemoData(): DemoData {
  const sources: Record<string, TrackSource[]> = {};
  const tracks: Track[] = TRACK_SEEDS.map((seed, index) => {
    const trackSources = sourcesFor(index, seed);
    sources[seed.id] = trackSources;
    const local = trackSources[0];
    const localRate = local.sample_rate ?? 0;
    const localDepth = local.bit_depth ?? 0;
    const hires = localRate >= 48000 && (localDepth >= 24 || localRate > 48000);
    return {
      id: seed.id,
      title: seed.title,
      artists: [seed.artist],
      album: seed.album,
      album_artist: seed.artist,
      genre: seed.genre,
      year: seed.year,
      duration_ms: seed.durationMs,
      has_embedded_cover: true,
      has_embedded_lrc: seed.id !== 't15',
      has_sidecar_lrc: seed.id === 't15',
      favorite: Boolean(seed.favorite),
      last_played_at: seed.lastPlayedHoursAgo == null ? null : NOW - seed.lastPlayedHoursAgo * HOUR,
      play_count: seed.playCount,
      preferred_source_id: local.id,
      source_count: trackSources.length,
      best_codec: local.codec,
      best_sample_rate: local.sample_rate,
      best_bit_depth: local.bit_depth,
      best_bitrate: local.bitrate,
      multi_source: trackSources.length > 1,
      hires,
      cover_key: `album:${seed.album}`,
    } satisfies Track;
  });

  const lyrics: Record<string, LyricsDocument> = {};
  TRACK_SEEDS.forEach((seed) => {
    lyrics[seed.id] = buildLyrics(seed.id, seed.durationMs, LYRIC_LINES[seed.id] ?? [seed.title, '旋律在耳畔轻轻经过', '把这一刻留给音乐']);
  });

  const playlistTracks: Record<string, string[]> = {};
  const playlists: Playlist[] = PLAYLIST_SEEDS.map((seed) => {
    playlistTracks[seed.id] = [...seed.trackIds];
    return {
      id: seed.id,
      name: seed.name,
      description: seed.description,
      revision: 1,
      track_count: seed.trackIds.length,
      created_at: NOW - seed.daysAgo * DAY,
      updated_at: NOW - (seed.daysAgo - 1) * DAY,
    };
  });

  const folderTracks: Record<string, string[]> = {};
  const folders: FolderEntry[] = FOLDER_SEEDS.map((seed) => {
    folderTracks[seed.path] = [...seed.trackIds];
    return {
      name: seed.path.split('\\').pop() ?? seed.path,
      path: seed.path,
      is_dir: true,
      track_count: seed.trackIds.length,
    };
  });

  const providers = structuredClone(PROVIDERS);
  const settings = defaultDemoSettings();
  return {
    tracks,
    sources,
    lyrics,
    providers,
    channels: structuredClone(CLOUD_CHANNELS),
    descriptors: structuredClone(DEMO_DESCRIPTORS),
    playlists,
    playlistTracks,
    folders,
    folderTracks,
    settings,
    counts: {
      tracks: tracks.length,
      albums: new Set(tracks.map((t) => t.album)).size,
      artists: new Set(tracks.flatMap((t) => t.artists)).size,
      playlists: playlists.length,
    },
  };
}

export function albumsFromTracks(tracks: Track[], search?: string): AlbumSummary[] {
  const map = new Map<string, AlbumSummary>();
  const needle = search?.trim().toLowerCase();
  for (const track of tracks) {
    const album = track.album ?? '未知专辑';
    if (needle && !`${album} ${track.album_artist ?? ''} ${track.year ?? ''}`.toLowerCase().includes(needle)) continue;
    const existing = map.get(album);
    if (existing) {
      existing.track_count += 1;
    } else {
      map.set(album, {
        key: album,
        album,
        album_artist: track.album_artist ?? track.artists[0] ?? null,
        year: track.year,
        track_count: 1,
        cover_track_id: track.id,
      });
    }
  }
  const order = new Map(ALBUM_ORDER.map((a, i) => [a.name, i]));
  return Array.from(map.values()).sort((a, b) => (order.get(a.album) ?? 99) - (order.get(b.album) ?? 99));
}

export function artistsFromTracks(tracks: Track[], search?: string): ArtistSummary[] {
  const map = new Map<string, { trackIds: Set<string>; albums: Set<string>; coverTrackId: string | null }>();
  const needle = search?.trim().toLowerCase();
  for (const track of tracks) {
    for (const artist of track.artists) {
      if (needle && !artist.toLowerCase().includes(needle)) continue;
      const entry = map.get(artist) ?? { trackIds: new Set<string>(), albums: new Set<string>(), coverTrackId: null };
      entry.trackIds.add(track.id);
      if (track.album) entry.albums.add(track.album);
      if (!entry.coverTrackId) entry.coverTrackId = track.id;
      map.set(artist, entry);
    }
  }
  return Array.from(map.entries()).map(([name, entry]) => ({
    id: `artist:${name}`,
    name,
    track_count: entry.trackIds.size,
    album_count: entry.albums.size,
    cover_track_id: entry.coverTrackId,
  }));
}

export function genresFromTracks(tracks: Track[]): GenreSummary[] {
  const map = new Map<string, number>();
  for (const track of tracks) {
    const genre = track.genre ?? '未分类';
    map.set(genre, (map.get(genre) ?? 0) + 1);
  }
  return Array.from(map.entries()).map(([genre, track_count]) => ({ genre, track_count })).sort((a, b) => b.track_count - a.track_count);
}

export function formatSourceQuality(source: Pick<TrackSource, 'codec' | 'sample_rate' | 'bit_depth' | 'bitrate'>): string {
  return formatQuality(source.codec, source.sample_rate, source.bit_depth, source.bitrate);
}
