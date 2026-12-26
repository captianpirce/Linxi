import { useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clipboard,
  Cloud,
  ExternalLink,
  Eye,
  EyeOff,
  FolderOpen,
  HardDrive,
  Info,
  KeyRound,
  LoaderCircle,
  LogOut,
  PlugZap,
  QrCode,
  RefreshCw,
  Server,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
} from 'lucide-react';
import { api } from '../lib/api';
import { useI18n } from '../lib/i18n';
import { useAppStore } from '../store/useAppStore';
import type {
  AuthBeginResult,
  DriverDescriptor,
  DriverField,
  ProviderCategory,
  ProviderConfig,
  ProviderSubtype,
  ProviderUpsert,
  RemoteDirEntry,
} from '../types';
import { CATEGORY_LABEL, ONLINE_LABEL, SUBTYPE_LABEL, cx, formatRelativeTime, humanizeError, onlineTone } from '../lib/format';
import { Modal, Toggle } from './ui';

const AUTH_MODE_LABEL: Record<string, string> = {
  local: '本机读取',
  none: '无需认证',
  os_credentials: '使用系统凭据',
  password: '账号密码',
  basic: '基础认证',
  cookie: 'Cookie 兼容',
  open_qr: '115 Open 扫码',
  open_token: '115 Open 令牌',
  qr_login: '网页版扫码',
  qr_token: '扫码令牌',
  oauth: 'OAuth 授权',
  oauth_refresh_token: 'OAuth 刷新令牌',
  token: '访问令牌',
  bearer: 'Bearer 令牌',
  anonymous: '匿名访问',
  access_token: '访问令牌',
  refresh_token: '刷新令牌',
  device_id: '设备标识',
  authorization: 'Authorization',
  sms_code: '短信验证码',
  mail_cookies: '邮件 Cookie',
};

function subtypeIcon(subtype: ProviderSubtype, category: ProviderCategory) {
  if (category === 'local') return <HardDrive size={19} />;
  if (category === 'nas') return subtype === 'webdav_nas' ? <Server size={19} /> : <HardDrive size={19} />;
  return <Cloud size={19} />;
}

const INTERACTIVE_AUTH_MODES = new Set(['open_qr', 'qr_login', 'qr_token', 'oauth', 'oauth_refresh_token']);

// Fields that most users never need to touch are tucked inside "高级选项".
const ADVANCED_FIELD_KEYS = new Set([
  'api_base',
  'auth_base',
  'download_base',
  'login_base',
  'token_url',
  'drive_api_base',
  'order_by',
  'order_direction',
  'page_size',
  'limit_rate',
  'user_agent',
  'referer',
  'qrcode_source',
  'platform',
  'root_id',
  'family_id',
  'cloud_id',
  'domain',
]);

// Drivers whose direct protocol is not yet implemented; recommend a working bridge.
const BRIDGE_RECOMMENDATION: Partial<Record<ProviderSubtype, { label: string; target: ProviderSubtype; note: string }>> = {
  smb: {
    label: '改用「SMB 已挂载目录」',
    target: 'smb_mounted',
    note: '原生 SMB2/3 直连暂未开放。在 Windows 资源管理器映射网络驱动器（如 Z:\\）后，选择「SMB 已挂载目录」即可直接读取，速度与稳定性更好。',
  },
  tianyi: {
    label: '改用 WebDAV 接入（推荐）',
    target: 'webdav_cloud',
    note: '天翼云盘直连协议暂未开放。参考主流音乐播放器（Infuse / Symfonium）的通用做法：先通过支持 WebDAV 的聚合/挂载工具（如 CloudDrive2、rclone）挂载天翼云盘，再用标准 WebDAV 接入聆汐 · Linxi。',
  },
  mobile_cloud: {
    label: '改用 WebDAV 接入（推荐）',
    target: 'webdav_cloud',
    note: '移动云盘直连协议暂未开放。可先通过支持 WebDAV 的挂载工具（如 CloudDrive2、rclone）挂载后，再用标准 WebDAV 接入聆汐 · Linxi。',
  },
};

interface DriverPreset {
  id: string;
  label: string;
  displayName?: string;
  values: Record<string, string | boolean>;
  tip: string;
}

interface Pan115OpenAppOption {
  id: string;
  name: string;
  featured?: boolean;
  note?: string;
}

// Direct official 115 Open PKCE AppID catalog (referenced from chen8945/QMediaSync;
// zero third-party relay servers — QR auth exchanges tokens directly with passportapi.115.com).
const PAN115_OPEN_APPS: Pan115OpenAppOption[] = [
  { id: '100197849', name: 'QMediaSync', featured: true, note: '推荐默认' },
  { id: '100197303', name: 'OpenList', featured: true, note: '生态主流' },
  { id: '100197847', name: 'MoviePilot-115', featured: true, note: '影音常用' },
  { id: '100195313', name: 'CloudDrive', featured: true, note: '挂载常用' },
  { id: '100195125', name: '媒体播放器', featured: true, note: '通用播放' },
  { id: '100195139', name: '艾索洛HIFI播放器', note: 'Hi-Fi' },
  { id: '100195129', name: '飞牛私有云-挂载', note: 'NAS' },
  { id: '100195137', name: 'VidHub播放器' },
  { id: '100195135', name: '网易爆米花' },
  { id: '100195133', name: '恒星播放器' },
  { id: '100195161', name: 'SenPlayer视频播放器' },
  { id: '100195145', name: 'Filebar' },
  { id: '100195149', name: 'DS Cloud' },
  { id: '100195127', name: '蒙太奇播放器' },
  { id: '100195147', name: 'CineUltra' },
  { id: '100195153', name: 'BoxPlayer' },
  { id: '100195155', name: 'Conflux Player' },
  { id: '100195165', name: 'DMP' },
];

const DEFAULT_PAN115_APP_ID = '100197849';

const CLOUD_DRIVER_PRESETS: Partial<Record<ProviderSubtype, DriverPreset[]>> = {
  pan115: [
    {
      id: 'openlist_115_default',
      label: 'OpenList 默认（推荐）',
      values: {
        page_size: '200',
        limit_rate: '2',
        qrcode_source: 'web',
        api_base: 'https://webapi.115.com',
        auth_base: 'https://passportapi.115.com',
        download_base: 'https://proapi.115.com',
      },
      tip: '已填入 OpenList 推荐的 115 标准参数（分页 200、限速 2 次/秒）。可在下方「高级选项」中按需覆盖端点或 UA。',
    },
    {
      id: 'openlist_115_conservative',
      label: '防风控低速模式',
      values: {
        page_size: '100',
        limit_rate: '1',
        qrcode_source: 'web',
      },
      tip: '适合大型曲库或网络波动环境，将速率限制为 1 次/秒、每页 100 条以降低风控概率。',
    },
    {
      id: 'openlist_115_fast',
      label: '大曲库高并发',
      values: {
        page_size: '500',
        limit_rate: '3',
        qrcode_source: 'web',
      },
      tip: '每页 500 条、限速 3 次/秒；如出现 403/429 请切换回「OpenList 默认」。',
    },
  ],
  quark: [
    {
      id: 'openlist_quark_default',
      label: 'OpenList 默认（推荐）',
      values: {
        api_base: 'https://drive.quark.cn/1/clouddrive',
        referer: 'https://pan.quark.cn',
      },
      tip: '已按 OpenList quark_uc 驱动填入标准 API 根地址与 Referer。',
    },
    {
      id: 'openlist_quark_pc',
      label: '夸克 PC 端点',
      values: {
        api_base: 'https://drive-pc.quark.cn/1/clouddrive',
        referer: 'https://pan.quark.cn',
      },
      tip: '当默认 Web 端点直链校验失败时，可切换至 PC 端点尝试。',
    },
  ],
  pan123: [
    {
      id: 'openlist_123_web',
      label: 'OpenList 默认 (Web)',
      values: {
        platform: 'web',
        root_id: '0',
        api_base: 'https://yun.123pan.com/b/api',
        login_base: 'https://login.123pan.com/api',
      },
      tip: '已按 OpenList 123 驱动填入 Web 平台与默认根目录 ID (0)。',
    },
    {
      id: 'openlist_123_pc',
      label: 'PC 客户端请求头',
      values: {
        platform: 'pc',
        root_id: '0',
        api_base: 'https://yun.123pan.com/b/api',
        login_base: 'https://login.123pan.com/api',
      },
      tip: '使用 platform=pc 请求头访问 123 云盘接口。',
    },
  ],
  tianyi: [
    {
      id: 'openlist_189_personal',
      label: '个人云默认 (-11)',
      values: {
        type: 'personal',
        root_id: '-11',
      },
      tip: '已按 OpenList 189pc 驱动预设个人云根目录 (-11)；直连开发中，建议配合 WebDAV 桥接使用。',
    },
    {
      id: 'openlist_189_family',
      label: '家庭云模板',
      values: {
        type: 'family',
        root_id: '',
      },
      tip: '请在「高级选项」中填写家庭云 ID（family_id）。',
    },
  ],
  mobile_cloud: [
    {
      id: 'openlist_139_personal_new',
      label: '个人云新版（推荐）',
      values: {
        type: 'personal_new',
        root_id: '',
      },
      tip: '已按 OpenList 139 驱动预设 personal_new 空间类型；直连开发中，建议配合 WebDAV 桥接使用。',
    },
    {
      id: 'openlist_139_family',
      label: '家庭云模板',
      values: {
        type: 'family',
        root_id: '',
      },
      tip: '请在「高级选项」中填写对应的云 ID（cloud_id）。',
    },
  ],
  google_drive: [
    {
      id: 'openlist_gdrive_default',
      label: 'OpenList 默认（推荐）',
      values: {
        root_id: 'root',
        order_direction: 'desc',
        token_url: 'https://www.googleapis.com/oauth2/v4/token',
        drive_api_base: 'https://www.googleapis.com/drive/v3',
      },
      tip: '已按 OpenList google_drive 驱动填入标准 OAuth 与 Drive v3 端点；共享盘可在「高级选项」修改 root_id。',
    },
    {
      id: 'openlist_gdrive_name_asc',
      label: '按名称升序排序',
      values: {
        root_id: 'root',
        order_by: 'folder,name',
        order_direction: 'asc',
        token_url: 'https://www.googleapis.com/oauth2/v4/token',
        drive_api_base: 'https://www.googleapis.com/drive/v3',
      },
      tip: '文件夹优先、按名称升序排列，便于浏览大型音乐目录。',
    },
  ],
};

interface WebDavPreset {
  id: string;
  label: string;
  displayName: string;
  baseUrl: string;
  rootPath: string;
  tip: string;
}

const WEBDAV_PRESETS_CLOUD: WebDavPreset[] = [
  {
    id: 'local_webdav',
    label: '本机 WebDAV (5244)',
    displayName: '本机网盘服务',
    baseUrl: 'http://127.0.0.1:5244/dav',
    rootPath: '/',
    tip: '适用于本机运行的各类标准 WebDAV 聚合服务（默认端口 5244）。几乎所有国内网盘都可挂载后通过该接口统一读取。',
  },
  {
    id: 'clouddrive2',
    label: 'CloudDrive2',
    displayName: 'CloudDrive2',
    baseUrl: 'http://127.0.0.1:19798/dav',
    rootPath: '/',
    tip: '已填入 CloudDrive2 默认 WebDAV 端口 19798。',
  },
  {
    id: 'jianguoyun',
    label: '坚果云',
    displayName: '坚果云',
    baseUrl: 'https://dav.jianguoyun.com/dav',
    rootPath: '/',
    tip: '坚果云必须使用网页端「安全选项 → 第三方应用管理」生成的「应用专用密码」，不能填登录密码。',
  },
  {
    id: 'rclone',
    label: 'rclone (8080)',
    displayName: 'rclone WebDAV',
    baseUrl: 'http://127.0.0.1:8080',
    rootPath: '/',
    tip: '适用于 `rclone serve webdav` 暴露的标准 WebDAV 接口。',
  },
  {
    id: 'nextcloud',
    label: 'Nextcloud',
    displayName: 'Nextcloud',
    baseUrl: 'https://你的域名/remote.php/dav/files/用户名',
    rootPath: '/',
    tip: '请替换域名与用户名；建议在「安全」页创建应用专用密码。',
  },
];

const WEBDAV_PRESETS_NAS: WebDavPreset[] = [
  {
    id: 'ugreen',
    label: '绿联 UGREEN',
    displayName: '绿联 NAS',
    baseUrl: 'http://192.168.1.100:5005',
    rootPath: '/',
    tip: '绿联 UGOS Pro 开启方式：控制面板 → 文件服务 → WebDAV → 启用（默认 HTTP 5005，HTTPS 5006）。使用绿联 NAS 本地账号密码登录；若只在家中局域网使用，更推荐改用「SMB 已挂载目录」映射盘符（延迟更低）。',
  },
  {
    id: 'ugreen_https',
    label: '绿联 HTTPS (5006)',
    displayName: '绿联 NAS',
    baseUrl: 'https://192.168.1.100:5006',
    rootPath: '/',
    tip: '使用 HTTPS 加密连接绿联 UGOS Pro WebDAV（默认端口 5006）；请把 IP 替换为你的绿联 NAS 地址或域名。',
  },
  {
    id: 'synology',
    label: '群晖 Synology',
    displayName: '群晖 NAS',
    baseUrl: 'http://192.168.1.100:5005',
    rootPath: '/music',
    tip: '默认 HTTP 端口 5005（HTTPS 为 5006），请在群晖套件中心启用 WebDAV Server。',
  },
  {
    id: 'fnos',
    label: '飞牛 fnOS',
    displayName: '飞牛 NAS',
    baseUrl: 'http://192.168.1.100:5005',
    rootPath: '/music',
    tip: '把 IP 换成你家 NAS 的局域网地址，并填入启用 WebDAV 的账号密码。',
  },
  {
    id: 'qnap',
    label: '威联通 QNAP',
    displayName: '威联通 NAS',
    baseUrl: 'http://192.168.1.100:5000',
    rootPath: '/Multimedia',
    tip: '控制台开启 WebDAV 后填入 IP 与端口（常见 5000 / 8080）。',
  },
];

interface QuickGuide {
  title: string;
  steps: string[];
  altTip?: string;
  links?: Array<{ label: string; url: string }>;
}

const QUICK_GUIDES: Partial<Record<ProviderSubtype, QuickGuide>> = {
  local: {
    title: '最快接入方式',
    steps: ['点击「浏览…」选择存放音乐的本机目录（如 D:\\Music）', '保存后点击「扫描」即可自动读取内嵌标签、封面和同目录 .lrc'],
  },
  smb_mounted: {
    title: '绿联 / 群晖 / 飞牛等 NAS 推荐方式（零折腾、最快）',
    steps: [
      '在绿联 UGOS Pro 开启 SMB（控制面板 → 文件服务 → SMB）',
      'Windows 资源管理器右键「此电脑 → 映射网络驱动器」（如 Z:\\），或直接粘贴 smb://IP/共享名（会自动转为 \\\\IP\\共享名）',
      '点击「浏览…」选择已映射盘符或直接填入 \\\\NAS的IP\\音乐文件夹，保存后即可高速扫描播放',
    ],
  },
  pan115: {
    title: '推荐 115 Open 官方接口（内置多应用可选，保留 Cookie 兼容）',
    steps: [
      '「115 Open 扫码」：直接在下方选择内置应用接口（如 QMediaSync / OpenList / MoviePilot / CloudDrive / 艾索洛HIFI 等），无需自己申请开发者账号，点击「保存并生成二维码」即可扫码',
      '「115 Open 令牌」：如已有 access_token / refresh_token 可直接粘贴（自动续期并落盘）',
      '「Cookie 兼容 / 网页版扫码」：仍保留传统 Cookie 方式，遇到单应用限流或设备名额上限时可随时切换其他应用接口',
    ],
    altTip: '扫码直连 passportapi.115.com 官方 PKCE 接口，不经过任何第三方令牌中转；授权后自动弹出目录选择器。',
    links: [
      { label: '115 开放平台', url: 'https://open.115.com' },
      { label: '打开 115 官网', url: 'https://115.com' },
    ],
  },
  quark: {
    title: 'Cookie 获取（3 步）',
    steps: [
      '点击下方按钮在浏览器打开并登录 pan.quark.cn',
      '按 F12 → Network（网络）→ 刷新页面，点击任意请求',
      '复制请求头里的 Cookie 粘贴到下方（会自动清洗前缀）',
    ],
    altTip: '也支持通过 CloudDrive2 / rclone 等工具转为标准 WebDAV 接入。',
    links: [{ label: '打开夸克网盘', url: 'https://pan.quark.cn' }],
  },
  pan123: {
    title: '推荐使用账号密码直连',
    steps: [
      '直接填写 123 云盘邮箱/手机号与登录密码（聆汐 · Linxi 在本地换取令牌并加密保存）',
      '如已有 Access Token，也可切换到「访问令牌」方式粘贴',
    ],
    links: [{ label: '打开 123 云盘', url: 'https://www.123pan.com' }],
  },
  google_drive: {
    title: 'OAuth 凭据准备（兼容标准桌面端 OAuth / rclone）',
    steps: [
      '如已有 rclone 或自建 Google Cloud 桌面端 OAuth 凭据，直接填入 Client ID、Client Secret 与 Refresh Token',
      '如仅临时测试，可只填一个短期 Access Token（其余留空）',
    ],
    altTip: '聆汐 · Linxi 不经过任何第三方令牌中转服务，凭据仅保存在本机加密保险库。',
    links: [{ label: 'Google Cloud 凭据控制台', url: 'https://console.cloud.google.com/apis/credentials' }],
  },
  webdav_cloud: {
    title: '一键填入常见服务，或粘贴完整地址',
    steps: [
      '点击下方预设按钮（本机 WebDAV / CloudDrive2 / 坚果云 / rclone / Nextcloud）快速填充',
      '如地址包含账号密码（如 https://user:pass@host/dav），粘贴后会自动拆分到安全凭据栏',
    ],
  },
  webdav_nas: {
    title: '绿联 / 群晖 / 飞牛 / 威联通一键预设',
    steps: [
      '点击下方预设按钮（绿联默认 HTTP 5005 / HTTPS 5006），把 IP 改成你家 NAS 的地址',
      '填写 NAS 本地账号密码并保存；如只在家用局域网播放，也可直接映射 SMB 盘符选「SMB 已挂载目录」',
    ],
  },
};

const AUTH_CREDENTIAL_HINTS: Record<string, { key: string; label: string; help: string }> = {
  password: { key: 'password', label: '密码', help: '与账号配合登录，仅保存在加密凭据保险库。' },
  cookie: { key: 'cookie', label: 'Cookie 会话凭证', help: '粘贴网页请求头中的 Cookie（自动去掉 Cookie: 前缀）。' },
  qr_token: { key: 'qrcode_token', label: '扫码令牌（qrcode_token）', help: '扫码登录后获取的令牌；仅保存在加密凭据保险库。' },
  access_token: { key: 'access_token', label: '访问令牌（Access Token）', help: '已有会话令牌；仅保存在加密凭据保险库。' },
  refresh_token: { key: 'refresh_token', label: '刷新令牌（Refresh Token）', help: '用于自动刷新访问令牌；仅保存在加密凭据保险库。' },
  authorization: { key: 'authorization', label: 'Authorization', help: '完整的 Authorization 凭据值；仅保存在加密凭据保险库。' },
  bearer: { key: 'bearer_token', label: 'Bearer 令牌', help: '非空时优先于基础认证；仅保存在加密凭据保险库。' },
  sms_code: { key: 'sms_code', label: '短信验证码', help: '二次验证短信码；仅保存在加密凭据保险库。' },
  mail_cookies: { key: 'mail_cookies', label: '邮件 Cookie', help: '用于二次验证的邮件 Cookie；仅保存在加密凭据保险库。' },
  device_id: { key: 'device_id', label: '设备 ID（DEVICEID）', help: '二次设备验证后签发的标识。' },
};

function sanitizeCookie(raw: string): string {
  return raw
    .trim()
    .replace(/^cookie\s*:\s*/i, '')
    .replace(/^["']|["']$/g, '')
    .replace(/[\r\n]+/g, ' ')
    .replace(/\s{2,}/g, ' ')
    .trim();
}

function normalizeSmbPathInput(raw: string): { value: string; converted: boolean } {
  const trimmed = raw.trim().replace(/^["']|["']$/g, '');
  if (/^smb:\/\//i.test(trimmed)) {
    const rest = trimmed.replace(/^smb:\/\//i, '');
    const withoutAuth = rest.includes('@') ? rest.slice(rest.indexOf('@') + 1) : rest;
    const cleaned = withoutAuth.replace(/^\/+|\/+$/g, '').replace(/\//g, '\\');
    return { value: `\\\\${cleaned}`, converted: true };
  }
  return { value: raw, converted: false };
}

function trySplitCredentialUrl(raw: string): { baseUrl: string; username?: string; password?: string } | null {
  const trimmed = raw.trim();
  if (!/^https?:\/\/[^/\s]+@/.test(trimmed)) return null;
  try {
    const parsed = new URL(trimmed);
    if (!parsed.username && !parsed.password) return null;
    const username = parsed.username ? decodeURIComponent(parsed.username) : undefined;
    const password = parsed.password ? decodeURIComponent(parsed.password) : undefined;
    parsed.username = '';
    parsed.password = '';
    const baseUrl = parsed.toString().replace(/\/$/, '');
    return { baseUrl, username, password };
  } catch {
    return null;
  }
}

function isManualAuth(mode: string): boolean {
  return !INTERACTIVE_AUTH_MODES.has(mode);
}

function extraCredentialFields(descriptor: DriverDescriptor | null, mode: string): DriverField[] {
  if (!descriptor) return [];
  if (mode === 'open_token' && descriptor.subtype === 'pan115') {
    const out: DriverField[] = [];
    if (!descriptor.fields.some((f) => f.key === 'access_token' && f.secret)) {
      out.push({
        key: 'access_token',
        label: '115 Open Access Token',
        kind: 'password',
        required: false,
        secret: true,
        default_value: null,
        options: [],
        help: '115 Open 官方访问令牌；可仅填写 refresh_token 自动续期。',
      });
    }
    if (!descriptor.fields.some((f) => f.key === 'refresh_token' && f.secret)) {
      out.push({
        key: 'refresh_token',
        label: '115 Open Refresh Token',
        kind: 'password',
        required: false,
        secret: true,
        default_value: null,
        options: [],
        help: '用于自动刷新并持久化 115 Open 访问令牌，防止 2 小时后失效。',
      });
    }
    return out;
  }
  const hint = AUTH_CREDENTIAL_HINTS[mode];
  if (!hint || descriptor.fields.some((field) => field.key === hint.key && field.secret)) return [];
  return [
    {
      key: hint.key,
      label: hint.label,
      kind: 'password',
      required: false,
      secret: true,
      default_value: null,
      options: [],
      help: hint.help,
    },
  ];
}

function initialConfig(descriptor: DriverDescriptor): Record<string, string | boolean> {
  const values: Record<string, string | boolean> = {};
  for (const field of descriptor.fields) {
    if (field.kind === 'boolean') values[field.key] = field.default_value === 'true';
    else values[field.key] = field.default_value ?? '';
  }
  return values;
}

function configFromProvider(provider: ProviderConfig, descriptor: DriverDescriptor): Record<string, string | boolean> {
  const values = initialConfig(descriptor);
  for (const field of descriptor.fields) {
    if (field.secret) continue;
    const raw = provider.config[field.key];
    if (raw === undefined || raw === null) continue;
    values[field.key] = field.kind === 'boolean' ? Boolean(raw) : String(raw);
  }
  return values;
}

function CategoryGroupLabel({ category }: { category: ProviderCategory }) {
  return (
    <div className="provider-pick-group-label">
      {category === 'local' ? <HardDrive size={15} /> : category === 'nas' ? <Server size={15} /> : <Cloud size={15} />}
      <span>{CATEGORY_LABEL[category]}</span>
      <span className="provider-pick-group-line" />
    </div>
  );
}

function pickDefaultAuthMode(desc: DriverDescriptor): string {
  // Prefer official 115 Open API QR flow for 115, password for 123.
  if (desc.subtype === 'pan123' && desc.auth_modes.includes('password')) return 'password';
  if (desc.subtype === 'pan115' && desc.auth_modes.includes('open_qr')) return 'open_qr';
  return desc.auth_modes[0] ?? 'password';
}

export function ProviderModal() {
  const { tx } = useI18n();
  const modal = useAppStore((state) => state.providerModal);
  const providers = useAppStore((state) => state.providers);
  const descriptors = useAppStore((state) => state.descriptors);
  const close = useAppStore((state) => state.closeProviderModal);
  const saveProvider = useAppStore((state) => state.saveProvider);
  const beginProviderAuth = useAppStore((state) => state.beginProviderAuth);
  const completeProviderAuth = useAppStore((state) => state.completeProviderAuth);
  const logoutProvider = useAppStore((state) => state.logoutProvider);
  const checkProvider = useAppStore((state) => state.checkProvider);
  const refreshProviderData = useAppStore((state) => state.refreshProviderData);
  const openFolderPicker = useAppStore((state) => state.openFolderPicker);
  const pushToast = useAppStore((state) => state.pushToast);
  const runtime = useAppStore((state) => state.runtime);

  const editingProvider = modal?.providerId ? providers.find((p) => p.id === modal.providerId) ?? null : null;
  const [subtype, setSubtype] = useState<ProviderSubtype | null>(null);
  const [savedId, setSavedId] = useState<string | null>(null);
  const [displayName, setDisplayName] = useState('');
  const [config, setConfig] = useState<Record<string, string | boolean>>({});
  const [secrets, setSecrets] = useState<Record<string, string>>({});
  const [visibleSecrets, setVisibleSecrets] = useState<Record<string, boolean>>({});
  const [authMode, setAuthMode] = useState('password');
  const [enabled, setEnabled] = useState(true);
  const [priority, setPriority] = useState(10);
  const [showAdvanced, setShowAdvanced] = useState(false);
  const [presetTip, setPresetTip] = useState<string | null>(null);
  const [showAll115Apps, setShowAll115Apps] = useState(false);
  const [appSearch115, setAppSearch115] = useState('');
  const [formError, setFormError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [authSession, setAuthSession] = useState<AuthBeginResult | null>(null);
  const [authBusy, setAuthBusy] = useState(false);
  const [authMessage, setAuthMessage] = useState<string | null>(null);
  const [qrStatus, setQrStatus] = useState<'idle' | 'waiting' | 'scanned' | 'confirmed' | 'expired' | 'cancelled'>('idle');
  const [qrRemainingSec, setQrRemainingSec] = useState<number>(0);
  const qrStatusRef = useRef(qrStatus);
  qrStatusRef.current = qrStatus;
  const [checking, setChecking] = useState(false);
  const [authCode, setAuthCode] = useState('');
  const [copied, setCopied] = useState(false);
  const [pickingFolder, setPickingFolder] = useState(false);
  const [dirBrowserOpen, setDirBrowserOpen] = useState(false);
  const [dirBrowserPath, setDirBrowserPath] = useState('');
  const [dirBrowserEntries, setDirBrowserEntries] = useState<RemoteDirEntry[]>([]);
  const [dirBrowserLoading, setDirBrowserLoading] = useState(false);
  const [dirBrowserError, setDirBrowserError] = useState<string | null>(null);

  const descriptor = useMemo(() => descriptors.find((item) => item.subtype === subtype) ?? null, [descriptors, subtype]);
  const extraFields = useMemo(() => extraCredentialFields(descriptor, authMode), [descriptor, authMode]);
  const allFields = useMemo(() => (descriptor ? [...descriptor.fields, ...extraFields] : []), [descriptor, extraFields]);

  // Split fields into beginner-friendly basics (non-secret required + primary credentials)
  // vs collapsed advanced fields (API overrides, rate limits, UA, etc.).
  const { basicFields, advancedFields } = useMemo(() => {
    const basic: DriverField[] = [];
    const advanced: DriverField[] = [];
    for (const field of allFields) {
      if (descriptor?.subtype === 'pan115' && field.key === 'client_id' && (authMode === 'cookie' || authMode === 'qr_login')) {
        continue;
      }
      if (descriptor?.subtype === 'pan115' && field.key === 'qrcode_source' && authMode === 'qr_login') {
        basic.push(field);
        continue;
      }
      if (ADVANCED_FIELD_KEYS.has(field.key) && !field.required) advanced.push(field);
      else basic.push(field);
    }
    return { basicFields: basic, advancedFields: advanced };
  }, [allFields, descriptor?.subtype, authMode]);

  const liveProvider = savedId ? providers.find((p) => p.id === savedId) ?? null : null;
  const open = Boolean(modal);

  useEffect(() => {
    if (!modal) return;
    setFormError(null);
    setAuthMessage(null);
    setAuthSession(null);
    setQrStatus('idle');
    setQrRemainingSec(0);
    setChecking(false);
    setAuthCode('');
    setSavedId(null);
    setSecrets({});
    setVisibleSecrets({});
    setCopied(false);
    setShowAdvanced(false);
    setPresetTip(null);
    setShowAll115Apps(false);
    setAppSearch115('');
    setDirBrowserOpen(false);
    setDirBrowserEntries([]);
    setDirBrowserError(null);
    if (editingProvider) {
      const desc = descriptors.find((d) => d.subtype === editingProvider.subtype);
      setSubtype(editingProvider.subtype);
      setDisplayName(editingProvider.display_name);
      setConfig(desc ? configFromProvider(editingProvider, desc) : { ...(editingProvider.config as Record<string, string | boolean>) });
      setAuthMode(String(editingProvider.config.auth_mode ?? (desc ? pickDefaultAuthMode(desc) : 'password')));
      setEnabled(editingProvider.enabled);
      setPriority(editingProvider.priority);
      setSavedId(editingProvider.id);
    } else if (modal.subtype) {
      const desc = descriptors.find((d) => d.subtype === modal.subtype);
      setSubtype(modal.subtype);
      setDisplayName(desc?.display_name ?? '');
      setConfig(desc ? initialConfig(desc) : {});
      setAuthMode(desc ? pickDefaultAuthMode(desc) : 'password');
      setEnabled(true);
      setPriority(desc?.category === 'cloud' ? 10 : desc?.category === 'nas' ? 3 : 1);
    } else {
      setSubtype(null);
      setDisplayName('');
      setConfig({});
      setAuthMode('password');
      setEnabled(true);
      setPriority(10);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [modal?.providerId, modal?.subtype, descriptors.length]);

  // 180s QR expiration countdown while a real QR session is active.
  useEffect(() => {
    if (!open || !authSession?.session_id || !authSession.qr_image) {
      setQrRemainingSec(0);
      return undefined;
    }
    const total = Math.max(30, Number(authSession.expires_in ?? 180));
    setQrRemainingSec(total);
    const interval = window.setInterval(() => {
      if (qrStatusRef.current === 'confirmed' || qrStatusRef.current === 'expired' || qrStatusRef.current === 'cancelled') {
        window.clearInterval(interval);
        return;
      }
      setQrRemainingSec((prev) => {
        if (prev <= 1) {
          window.clearInterval(interval);
          setQrStatus('expired');
          setAuthMessage('二维码已过期，请点击「刷新二维码」重新获取');
          return 0;
        }
        return prev - 1;
      });
    }, 1000);
    return () => window.clearInterval(interval);
  }, [open, authSession?.session_id, authSession?.qr_image, authSession?.expires_in]);

  // Poll 115 QR login status every 2 seconds while a real QR session is active.
  // Intentionally omits `qrStatus` from deps so waiting -> scanned never tears down the timer.
  useEffect(() => {
    if (!open || !savedId || !authSession?.session_id) return;
    if (runtime === 'demo' || descriptor?.subtype !== 'pan115') return;

    let cancelled = false;
    let inFlight = false;
    let consecutiveErrors = 0;
    let timer = 0;
    const sessionId = authSession.session_id;
    const isOpenQr = authMode === 'open_qr';
    const schedule = (delayMs: number) => {
      if (cancelled) return;
      timer = window.setTimeout(runPoll, delayMs);
    };
    const runPoll = async () => {
      if (cancelled || inFlight) return;
      if (qrStatusRef.current === 'confirmed' || qrStatusRef.current === 'expired' || qrStatusRef.current === 'cancelled') {
        return;
      }
      inFlight = true;
      let nextDelay = 2000;
      let keepPolling = true;
      try {
        const res = await api.providersAuthPoll(savedId, sessionId);
        if (cancelled) return;
        consecutiveErrors = 0;
        if (res.message) setAuthMessage(res.message);
        if (res.status === 'scanned') {
          setQrStatus('scanned');
        } else if (res.status === 'confirmed' || res.ok) {
          keepPolling = false;
          setQrStatus('confirmed');
          await refreshProviderData();
          setAuthSession(null);
          const fresh = useAppStore.getState().providers.find((p) => p.id === savedId);
          const existingRootId = String(fresh?.config?.root_id ?? '').trim();
          const existingRootPath = String(fresh?.config?.root_path ?? '').trim();
          const hasConfiguredFolder =
            (existingRootId !== '' && existingRootId !== '0') ||
            (existingRootPath !== '' && existingRootPath !== '/');
          if (hasConfiguredFolder) {
            pushToast(
              'success',
              isOpenQr ? '115 Open 扫码授权成功' : '115 扫码登录成功',
              `已保留扫描目录 ${existingRootPath || existingRootId}，无需重新选择。`,
            );
            close();
          } else {
            pushToast(
              'success',
              isOpenQr ? '115 Open 扫码授权成功' : '115 扫码登录成功',
              res.message || (isOpenQr ? '115 Open 令牌已安全加密保存，正在打开目录选择…' : 'Cookie 已安全加密保存，正在打开目录选择…'),
            );
            close();
            openFolderPicker(savedId);
          }
        } else if (res.status === 'expired') {
          keepPolling = false;
          setQrStatus('expired');
        } else if (res.status === 'cancelled') {
          keepPolling = false;
          setQrStatus('cancelled');
        } else {
          setQrStatus('waiting');
        }
      } catch (error) {
        if (cancelled) return;
        consecutiveErrors += 1;
        if (consecutiveErrors >= 10) {
          keepPolling = false;
          setQrStatus('expired');
          setAuthMessage(`连续 ${consecutiveErrors} 次网络请求失败，已暂停轮询：${humanizeError(error)}。请检查网络后点击「刷新二维码」重试。`);
        } else {
          setAuthMessage(`网络波动，正在自动重试（${consecutiveErrors}/10）：${humanizeError(error)}`);
          nextDelay = Math.min(10000, 2000 * consecutiveErrors);
        }
      } finally {
        inFlight = false;
        if (!cancelled && keepPolling) schedule(nextDelay);
      }
    };
    schedule(2000);

    return () => {
      cancelled = true;
      if (timer) window.clearTimeout(timer);
    };
  }, [open, savedId, authSession?.session_id, authMode, runtime, descriptor?.subtype, refreshProviderData, pushToast, close, openFolderPicker]);

  const chooseSubtype = (next: ProviderSubtype) => {
    const desc = descriptors.find((d) => d.subtype === next);
    setSubtype(next);
    setDisplayName(desc?.display_name ?? '');
    setConfig(desc ? initialConfig(desc) : {});
    setAuthMode(desc ? pickDefaultAuthMode(desc) : 'password');
    setPriority(desc?.category === 'cloud' ? 10 : desc?.category === 'nas' ? 3 : 1);
    setShowAdvanced(false);
    setPresetTip(null);
    setFormError(null);
    setAuthSession(null);
    setQrStatus('idle');
    setAuthMessage(null);
    setAuthCode('');
    setSavedId(null);
    setSecrets({});
    setDirBrowserOpen(false);
    setDirBrowserEntries([]);
    setDirBrowserError(null);
  };

  const applyPreset = (preset: WebDavPreset) => {
    setDisplayName(preset.displayName);
    setConfig((current) => ({ ...current, base_url: preset.baseUrl, root_path: preset.rootPath }));
    setPresetTip(preset.tip);
    setFormError(null);
  };

  const applyDriverPreset = (preset: DriverPreset) => {
    if (preset.displayName) setDisplayName(preset.displayName);
    setConfig((current) => ({ ...current, ...preset.values }));
    setPresetTip(preset.tip);
    setFormError(null);
  };

  const resetAdvancedToDefaults = () => {
    if (!descriptor) return;
    setConfig((current) => {
      const next = { ...current };
      for (const field of advancedFields) {
        if (field.secret) continue;
        next[field.key] = field.kind === 'boolean' ? field.default_value === 'true' : (field.default_value ?? '');
      }
      return next;
    });
    setPresetTip('高级参数已恢复为 OpenList 推荐预设默认值。');
  };

  const select115OpenApp = (app: Pan115OpenAppOption | 'custom') => {
    if (app === 'custom') {
      setConfig((current) => ({ ...current, client_id: '', app_name: '自定义 APP ID' }));
    } else {
      setConfig((current) => ({ ...current, client_id: app.id, app_name: app.name }));
    }
    setAuthSession(null);
    setQrStatus('idle');
    setQrRemainingSec(0);
    setAuthMessage(null);
  };

  const current115ClientId = String(config.client_id ?? '').trim() || DEFAULT_PAN115_APP_ID;
  const matched115App = PAN115_OPEN_APPS.find((item) => item.id === String(config.client_id ?? '').trim()) ?? null;
  const filtered115Apps = useMemo(() => {
    const q = appSearch115.trim().toLowerCase();
    if (!q) return PAN115_OPEN_APPS;
    return PAN115_OPEN_APPS.filter(
      (item) => item.name.toLowerCase().includes(q) || item.id.includes(q) || (item.note?.toLowerCase().includes(q) ?? false),
    );
  }, [appSearch115]);

  const setFieldValue = (key: string, value: string | boolean) => {
    if (key === 'base_url' && typeof value === 'string') {
      const split = trySplitCredentialUrl(value);
      if (split) {
        setConfig((current) => ({
          ...current,
          base_url: split.baseUrl,
          ...(split.username ? { username: split.username } : {}),
        }));
        if (split.password) {
          setSecrets((current) => ({ ...current, password: split.password! }));
        }
        pushToast('info', '已自动拆分账号密码', '已将 URL 中的凭据移入安全凭据栏，公开配置仅保留地址');
        return;
      }
    }
    if ((key === 'mount_path' || key === 'path') && typeof value === 'string') {
      const norm = normalizeSmbPathInput(value);
      if (norm.converted) {
        setConfig((current) => ({ ...current, [key]: norm.value }));
        pushToast('info', '已转换为 Windows 网络路径', norm.value);
        return;
      }
    }
    setConfig((current) => ({ ...current, [key]: value }));
  };

  const handleBrowseLocalFolder = async (fieldKey: string) => {
    setPickingFolder(true);
    try {
      const initial = typeof config[fieldKey] === 'string' ? String(config[fieldKey]) : null;
      const picked = await api.systemPickFolder(initial);
      if (picked) setConfig((current) => ({ ...current, [fieldKey]: picked }));
    } catch (error) {
      pushToast('warning', '无法打开文件夹选择器', humanizeError(error));
    } finally {
      setPickingFolder(false);
    }
  };

  const dirReqSeqRef = useRef(0);
  const loadRemoteDirs = async (targetKey: string) => {
    if (!savedId) return;
    const reqId = ++dirReqSeqRef.current;
    setDirBrowserLoading(true);
    setDirBrowserError(null);
    setDirBrowserPath(targetKey);
    try {
      const dirs = await api.providersListDirs(savedId, targetKey, true);
      if (reqId !== dirReqSeqRef.current) return;
      setDirBrowserEntries(dirs);
    } catch (error) {
      if (reqId !== dirReqSeqRef.current) return;
      setDirBrowserEntries([]);
      setDirBrowserError(humanizeError(error));
    } finally {
      if (reqId === dirReqSeqRef.current) setDirBrowserLoading(false);
    }
  };

  const openExternalLink = async (url: string) => {
    try {
      await api.systemOpenUrl(url);
    } catch (error) {
      pushToast('warning', '未能打开浏览器', humanizeError(error));
    }
  };

  const setSecretValue = (key: string, raw: string) => {
    const cleaned = key === 'cookie' || key === 'mail_cookies' ? sanitizeCookie(raw) : raw;
    setSecrets((current) => ({ ...current, [key]: cleaned }));
  };

  const buildPayload = (desc: DriverDescriptor): ProviderUpsert => {
    if (!displayName.trim()) throw new Error('请填写音源显示名称');
    const payloadConfig: Record<string, unknown> = { ...(liveProvider?.config ?? editingProvider?.config ?? {}) };
    const secretValues: Record<string, string> = {};
    const existingHasCredential = Boolean(editingProvider?.has_credentials || liveProvider?.has_credentials);
    for (const field of allFields) {
      if (field.secret) {
        const raw = secrets[field.key] ?? '';
        const value = field.key === 'cookie' || field.key === 'mail_cookies' ? sanitizeCookie(raw) : raw.trim();
        if (value) secretValues[field.key] = value;
        if (field.required && !value && !existingHasCredential) throw new Error(`请填写「${field.label}」`);
      } else {
        const raw = config[field.key];
        if (field.required && (raw === undefined || raw === null || String(raw).trim() === '')) {
          throw new Error(`请填写「${field.label}」`);
        }
        if (field.kind === 'boolean') payloadConfig[field.key] = Boolean(raw);
        else if (field.kind === 'number') {
          if (raw === '' || raw == null) {
            payloadConfig[field.key] = null;
          } else {
            const parsed = Number(raw);
            if (!Number.isFinite(parsed) || parsed < 0) {
              throw new Error(`「${field.label}」必须为有效的非负数字`);
            }
            payloadConfig[field.key] = parsed;
          }
        }
        else payloadConfig[field.key] = raw == null ? '' : String(raw).trim();
      }
    }
    if (!isManualAuth(authMode) || desc.auth_modes.length > 1 || desc.category !== 'local') {
      payloadConfig.auth_mode = authMode;
    }
    return {
      id: savedId,
      category: desc.category,
      subtype: desc.subtype,
      display_name: displayName.trim(),
      config: payloadConfig,
      enabled,
      priority: Number(priority) || 10,
      secrets: Object.keys(secretValues).length > 0 ? { values: secretValues } : null,
    };
  };

  const persistProvider = async (desc: DriverDescriptor): Promise<ProviderConfig | null> => {
    setFormError(null);
    setSaving(true);
    try {
      const payload = buildPayload(desc);
      const saved = await saveProvider(savedId, payload);
      setSavedId(saved.id);
      setSecrets({});
      return saved;
    } catch (error) {
      const message = humanizeError(error);
      setFormError(message);
      pushToast('error', '保存音源失败', message);
      return null;
    } finally {
      setSaving(false);
    }
  };

  const startAuth = async (providerId: string) => {
    setAuthBusy(true);
    setAuthMessage(null);
    setAuthCode('');
    setQrStatus('idle');
    try {
      const result = await beginProviderAuth(providerId, authMode, config as Record<string, unknown>);
      setAuthSession(result);
      if (result.session_id) setQrStatus('waiting');
      if (result.instruction) setAuthMessage(result.instruction);
    } catch (error) {
      const message = humanizeError(error);
      setAuthMessage(message);
      pushToast('error', '发起授权失败', message);
    } finally {
      setAuthBusy(false);
    }
  };

  const handleCompleteAuth = async () => {
    if (!savedId || !descriptor) return;
    setAuthBusy(true);
    setAuthMessage(null);
    try {
      const result = await completeProviderAuth(
        savedId,
        authSession?.session_id ?? null,
        authSession?.auth_url ?? null,
        authCode.trim() || null,
      );
      setAuthMessage(result.message ?? (result.ok ? '授权完成' : '授权尚未完成'));
      if (result.ok) {
        setAuthSession(null);
        setAuthCode('');
      }
    } catch (error) {
      const message = humanizeError(error);
      setAuthMessage(message);
      pushToast('error', '完成授权失败', message);
    } finally {
      setAuthBusy(false);
    }
  };

  const handleSubmit = async (pickFolderAfter = false) => {
    if (!descriptor) return;
    const interactive = !isManualAuth(authMode);
    const live = savedId ? providers.find((p) => p.id === savedId) ?? null : null;
    const needsDemoAuth = runtime === 'demo' && interactive && !live?.has_credentials;
    const saved = await persistProvider(descriptor);
    if (!saved) return;
    if (needsDemoAuth) {
      await startAuth(saved.id);
      return;
    }
    close();
    if (pickFolderAfter) {
      openFolderPicker(saved.id);
    }
  };

  const handleLogout = async () => {
    if (!savedId) return;
    await logoutProvider(savedId);
    setAuthSession(null);
    setAuthCode('');
    setAuthMessage('已退出授权，可重新开始授权。');
  };

  const handleCheck = async () => {
    if (!savedId || checking) return;
    setChecking(true);
    setAuthMessage('正在检测连接…');
    try {
      await checkProvider(savedId);
      const fresh = useAppStore.getState().providers.find((p) => p.id === savedId);
      if (fresh?.online_state === 'online') {
        setAuthMessage('连接正常，可以开始选择目录或扫描曲库。');
      } else if (fresh?.online_state === 'auth_required') {
        setAuthMessage(`需要重新授权${fresh.last_error_code ? `（${fresh.last_error_code}）` : ''}，请更新凭据或重新扫码。`);
      } else {
        setAuthMessage(`连接失败${fresh?.last_error_code ? `（${fresh.last_error_code}）` : ''}，请检查地址、网络或代理设置。`);
      }
    } finally {
      setChecking(false);
    }
  };

  const copyText = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    } catch {
      setCopied(false);
      pushToast('warning', '复制未成功', '请手动选择授权信息文本进行复制');
    }
  };

  function existingProviderHasSecret(): boolean {
    return Boolean(liveProvider?.has_credentials || editingProvider?.has_credentials);
  }

  const renderField = (field: DriverField) => {
    const value = config[field.key];
    const secretValue = secrets[field.key] ?? '';
    const inputId = `provider-field-${field.key}`;
    if (field.kind === 'boolean') {
      return (
        <div key={field.key} className="provider-field provider-field--switch">
          <div>
            <label htmlFor={inputId}>{field.label}</label>
            {field.help && <p>{field.help}</p>}
          </div>
          <Toggle checked={Boolean(value)} onChange={(next) => setFieldValue(field.key, next)} label={field.label} />
        </div>
      );
    }
    const isSecret = field.secret;
    const inputType = isSecret ? (visibleSecrets[field.key] ? 'text' : 'password') : field.kind === 'number' ? 'number' : 'text';
    const isFullWidth = field.key === 'cookie' || field.key === 'base_url' || field.key === 'path' || field.key === 'mount_path' || field.key === 'root_path';
    const canBrowseLocal = !isSecret && (field.key === 'path' || field.key === 'mount_path');
    const canBrowseRemote =
      !isSecret &&
      field.key === 'root_path' &&
      Boolean(savedId) &&
      (subtype === 'webdav_nas' || subtype === 'webdav_cloud');
    return (
      <div
        key={field.key}
        className={cx('provider-field', field.options.length > 0 && 'provider-field--select', isFullWidth && 'provider-field--full')}
      >
        <label htmlFor={inputId}>
          {field.label}
          {field.required && <span className="provider-required"> *</span>}
          {isSecret && <span className="provider-secret-tag"><KeyRound size={11} /> 安全凭据</span>}
        </label>
        {field.options.length > 0 ? (
          <select
            id={inputId}
            value={isSecret ? secretValue : String(value ?? '')}
            onChange={(event) => (isSecret ? setSecretValue(field.key, event.target.value) : setFieldValue(field.key, event.target.value))}
          >
            <option value="">请选择</option>
            {field.options.map((option) => <option key={option} value={option}>{option}</option>)}
          </select>
        ) : (
          <div className={cx(canBrowseLocal || canBrowseRemote ? 'provider-input-row' : 'provider-input-wrap')}>
            <div className="provider-input-wrap">
              <input
                id={inputId}
                type={inputType}
                value={isSecret ? secretValue : String(value ?? '')}
                placeholder={
                  isSecret
                    ? existingProviderHasSecret()
                      ? '已安全保存，留空保持不变'
                      : field.help || `请输入${field.label}`
                    : field.key === 'mount_path'
                      ? '例如 Z:\\ 或 \\\\192.168.1.100\\music 或 smb://...'
                      : field.help || `请输入${field.label}`
                }
                autoComplete="off"
                spellCheck={false}
                onChange={(event) => {
                  if (isSecret) setSecretValue(field.key, event.target.value);
                  else setFieldValue(field.key, event.target.value);
                }}
              />
              {isSecret && (
                <button
                  type="button"
                  className="provider-input-eye"
                  onClick={() => setVisibleSecrets((current) => ({ ...current, [field.key]: !current[field.key] }))}
                  aria-label={visibleSecrets[field.key] ? `隐藏${field.label}` : `显示${field.label}`}
                >
                  {visibleSecrets[field.key] ? <EyeOff size={15} /> : <Eye size={15} />}
                </button>
              )}
            </div>
            {canBrowseLocal && (
              <button
                type="button"
                className="sonora-btn is-soft is-sm shrink-0"
                disabled={pickingFolder}
                onClick={() => void handleBrowseLocalFolder(field.key)}
              >
                <FolderOpen size={14} /> {pickingFolder ? '选择中…' : '浏览…'}
              </button>
            )}
            {canBrowseRemote && (
              <button
                type="button"
                className="sonora-btn is-soft is-sm shrink-0"
                onClick={() => {
                  const next = !dirBrowserOpen;
                  setDirBrowserOpen(next);
                  if (next) void loadRemoteDirs('');
                }}
              >
                <FolderOpen size={14} /> 浏览目录
              </button>
            )}
          </div>
        )}
        {canBrowseRemote && dirBrowserOpen && (
          <div className="dir-browser-panel">
            <div className="dir-browser-head">
              <span className="truncate">当前：/{dirBrowserPath}</span>
              <div className="flex items-center gap-1.5">
                {dirBrowserPath && (
                  <button
                    type="button"
                    className="sonora-btn is-ghost is-xs"
                    onClick={() => {
                      const parent = dirBrowserPath.includes('/') ? dirBrowserPath.slice(0, dirBrowserPath.lastIndexOf('/')) : '';
                      void loadRemoteDirs(parent);
                    }}
                  >
                    上级
                  </button>
                )}
                <button
                  type="button"
                  className="sonora-btn is-primary is-xs"
                  onClick={() => {
                    setFieldValue('root_path', dirBrowserPath ? `/${dirBrowserPath}` : '/');
                    setDirBrowserOpen(false);
                  }}
                >
                  使用此目录
                </button>
                <button type="button" className="sonora-btn is-ghost is-xs" onClick={() => setDirBrowserOpen(false)}>收起</button>
              </div>
            </div>
            {dirBrowserLoading ? (
              <p className="dir-browser-tip">正在读取远端目录…</p>
            ) : dirBrowserError ? (
              <p className="dir-browser-tip is-err">{dirBrowserError}</p>
            ) : dirBrowserEntries.length === 0 ? (
              <p className="dir-browser-tip">此目录下没有子文件夹</p>
            ) : (
              <div className="dir-browser-list">
                {dirBrowserEntries.map((dir) => (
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
        {field.help && field.kind !== 'boolean' && !isSecret && <p>{field.help}</p>}
        {isSecret && <p>{field.key === 'cookie' ? '自动去除 Cookie: 前缀与换行；仅加密保存在本机凭据库。' : '仅加密保存在本机凭据保险库，不会写入公开配置或快照。'}</p>}
      </div>
    );
  };

  const pickerContent = (
    <div className="provider-picker">
      <p className="provider-picker-lead">选择音源类型。家庭 NAS（绿联 / 群晖 / 飞牛 / 威联通）推荐优先用「SMB 已挂载目录」或「WebDAV」；网盘支持直连或标准 WebDAV 接入。</p>
      {(['local', 'nas', 'cloud'] as ProviderCategory[]).map((category) => {
        const items = descriptors.filter((desc) => desc.category === category);
        if (items.length === 0) return null;
        return (
          <div key={category} className="provider-pick-group">
            <CategoryGroupLabel category={category} />
            <div className="provider-pick-grid">
              {items.map((desc) => {
                const isBridge = Boolean(BRIDGE_RECOMMENDATION[desc.subtype]);
                return (
                  <button key={desc.subtype} type="button" className="provider-pick-card" onClick={() => chooseSubtype(desc.subtype)}>
                    <span className={`provider-pick-icon is-${desc.category}`}>{subtypeIcon(desc.subtype, desc.category)}</span>
                    <span className="min-w-0 flex-1 text-left">
                      <strong className="flex items-center gap-1.5">
                        <span className="truncate">{desc.display_name}</span>
                        {isBridge && <span className="provider-pick-pill is-warn">推荐中转</span>}
                      </strong>
                      <small>{isBridge ? '直连开发中 · 可经 WebDAV/挂载接入' : desc.auth_modes.map((m) => AUTH_MODE_LABEL[m] ?? m).join(' / ')}</small>
                    </span>
                  </button>
                );
              })}
            </div>
          </div>
        );
      })}
      {descriptors.length === 0 && <div className="provider-picker-empty">后端尚未返回驱动列表，请稍后重试。</div>}
    </div>
  );

  const statusTone = liveProvider ? onlineTone(liveProvider.online_state) : null;
  const interactiveAuth = !isManualAuth(authMode);
  const needsDemoAuth = runtime === 'demo' && interactiveAuth && !liveProvider?.has_credentials;
  const bridge = subtype ? BRIDGE_RECOMMENDATION[subtype] : undefined;
  const presets = subtype === 'webdav_cloud' ? WEBDAV_PRESETS_CLOUD : subtype === 'webdav_nas' ? WEBDAV_PRESETS_NAS : null;
  const driverPresets = subtype ? CLOUD_DRIVER_PRESETS[subtype] ?? null : null;
  const guide = subtype ? QUICK_GUIDES[subtype] : undefined;
  const supportsPostConnectPick = Boolean(
    subtype && ['webdav_nas', 'webdav_cloud', 'pan115', 'quark', 'pan123', 'google_drive'].includes(subtype),
  );

  return (
    <Modal
      open={open}
      onClose={close}
      title={subtype ? `${editingProvider ? '配置' : '添加'}音源 · ${descriptor?.display_name ?? SUBTYPE_LABEL[subtype]}` : '添加音源'}
      subtitle={subtype ? '只需填写关键信息即可接入；高级参数已默认折叠。' : '本地、家庭 NAS 与七家网盘通道统一管理。'}
      size="lg"
      footer={
        subtype && descriptor ? (
          <>
            <div className="provider-footer-status min-w-0 flex-1">
              {liveProvider ? (
                <>
                  <span className={`status-badge tone-${statusTone}`}>
                    <span className={`status-dot ${statusTone === 'ok' ? 'is-green' : statusTone === 'bad' ? 'is-red' : statusTone === 'warn' ? 'is-orange' : 'is-gray'}`} />
                    {liveProvider.enabled ? ONLINE_LABEL[liveProvider.online_state] : '已停用'}
                  </span>
                  <small className="truncate">{liveProvider.has_credentials ? '凭据已就绪' : '等待授权或填写凭据'}{liveProvider.last_check_at ? ` · 检测于 ${formatRelativeTime(liveProvider.last_check_at)}` : ''}</small>
                </>
              ) : (
                <small className="truncate">保存后即可检测连接或开始扫描</small>
              )}
            </div>
            <button type="button" className="sonora-btn is-ghost is-sm" onClick={close}>取消</button>
            {supportsPostConnectPick && !needsDemoAuth && (
              <button type="button" className="sonora-btn is-soft is-sm" onClick={() => void handleSubmit(true)} disabled={saving || authBusy}>
                <FolderOpen size={14} /> {editingProvider ? '保存并重选目录' : '先连接，后选目录'}
              </button>
            )}
            <button type="button" className="sonora-btn is-primary is-sm" onClick={() => void handleSubmit(false)} disabled={saving || authBusy}>
              {saving ? <LoaderCircle size={15} className="animate-spin" /> : needsDemoAuth ? <ShieldCheck size={15} /> : <Check size={15} />}
              {saving ? '保存中…' : needsDemoAuth ? '保存并开始授权' : editingProvider ? '保存修改' : '保存音源'}
            </button>
          </>
        ) : (
          <button type="button" className="sonora-btn is-soft is-sm ml-auto" onClick={close}>取消</button>
        )
      }
    >
      {!subtype || !descriptor ? (
        pickerContent
      ) : (
        <div className="provider-form">
          {!editingProvider && (
            <button
              type="button"
              className="provider-back-type"
              onClick={() => {
                setSubtype(null);
                setFormError(null);
                setAuthSession(null);
                setQrStatus('idle');
                setAuthMessage(null);
                setPresetTip(null);
              }}
            >
              <ArrowLeft size={14} /> {tx('更换音源类型', 'Change provider type', '音源タイプを変更')}
            </button>
          )}

          {bridge && (
            <div className="provider-bridge-banner" role="note">
              <Info size={16} />
              <div className="min-w-0 flex-1">
                <strong>{tx('当前建议通过更简单的方式接入', 'A simpler connection is recommended', 'より簡単な接続方法を推奨します')}</strong>
                <p>{bridge.target === 'webdav_cloud'
                  ? tx('当前版本暂未开放直连驱动，建议先通过 WebDAV / Alist 接入。', 'Direct access is not available in this build yet. Connect through WebDAV / Alist first.', 'このバージョンでは直接接続は未対応です。WebDAV / Alist 経由で追加してください。')
                  : bridge.target === 'smb_mounted'
                    ? tx('原生 SMB2/3 直连暂未开放，请先将共享挂载为本地网络驱动器。', 'Native SMB2/3 is not available yet; mount the share as a local network drive first.', 'ネイティブ SMB2/3 は未対応です。先にネットワークドライブとしてマウントしてください。')
                    : bridge.note}</p>
              </div>
              {!editingProvider && (
                <button type="button" className="sonora-btn is-primary is-xs" onClick={() => chooseSubtype(bridge.target)}>
                  {bridge.target === 'webdav_cloud'
                    ? tx('改用 WebDAV 配置', 'Switch to WebDAV setup', 'WebDAV 設定へ切替')
                    : bridge.target === 'smb_mounted'
                      ? tx('改用已挂载 SMB 目录', 'Use mounted SMB folder', 'マウント済み SMB を使用')
                      : bridge.label} <ArrowRight size={12} />
                </button>
              )}
            </div>
          )}

          {guide && (
            <div className="provider-guide-card">
              <div className="provider-guide-head">
                <Sparkles size={14} />
                <strong>{guide.title}</strong>
              </div>
              <ol>
                {guide.steps.map((step, i) => <li key={i}>{step}</li>)}
              </ol>
              {guide.altTip && <p className="provider-guide-alt">{guide.altTip}</p>}
              {guide.links && guide.links.length > 0 && (
                <div className="provider-guide-links">
                  {guide.links.map((link) => (
                    <button
                      key={link.url}
                      type="button"
                      className="sonora-btn is-soft is-xs"
                      onClick={() => void openExternalLink(link.url)}
                    >
                      <ExternalLink size={12} /> {link.label}
                    </button>
                  ))}
                </div>
              )}
            </div>
          )}

          {(presets || driverPresets) && (
            <div className="provider-preset-block">
              <span className="provider-preset-label">{presets ? '一键预设模板：' : 'OpenList 推荐预设：'}</span>
              <div className="provider-preset-row">
                {presets &&
                  presets.map((preset) => (
                    <button
                      key={preset.id}
                      type="button"
                      className="provider-preset-chip"
                      onClick={() => applyPreset(preset)}
                    >
                      {preset.label}
                    </button>
                  ))}
                {driverPresets &&
                  driverPresets.map((preset) => (
                    <button
                      key={preset.id}
                      type="button"
                      className="provider-preset-chip"
                      onClick={() => applyDriverPreset(preset)}
                    >
                      {preset.label}
                    </button>
                  ))}
              </div>
              {presetTip && <p className="provider-preset-tip">{presetTip}</p>}
            </div>
          )}

          <div className="provider-identity-grid">
            <div className="provider-field">
              <label htmlFor="provider-display-name">显示名称<span className="provider-required"> *</span></label>
              <input
                id="provider-display-name"
                type="text"
                value={displayName}
                maxLength={40}
                onChange={(event) => setDisplayName(event.target.value)}
                placeholder={descriptor.display_name}
                autoComplete="off"
              />
            </div>
            <div className="provider-field">
              <label htmlFor="provider-priority">通道优先级</label>
              <input id="provider-priority" type="number" min={0} max={999} value={priority} onChange={(event) => setPriority(Number(event.target.value))} />
            </div>
          </div>

          {descriptor.auth_modes.length > 1 && (
            <div className="auth-mode-row" role="group" aria-label="认证方式">
              {descriptor.auth_modes.map((mode) => (
                <button
                  key={mode}
                  type="button"
                  className={cx('auth-mode-btn', authMode === mode && 'is-active')}
                  onClick={() => {
                    setAuthMode(mode);
                    setAuthSession(null);
                    setQrStatus('idle');
                    setAuthMessage(null);
                    setAuthCode('');
                  }}
                  aria-pressed={authMode === mode}
                >
                  {INTERACTIVE_AUTH_MODES.has(mode) ? (mode.includes('qr') ? <QrCode size={15} /> : <ShieldCheck size={15} />) : <KeyRound size={15} />}
                  {AUTH_MODE_LABEL[mode] ?? mode}
                </button>
              ))}
            </div>
          )}

          {descriptor.subtype === 'pan115' && authMode === 'open_qr' && (
            <div className="pan115-app-picker">
              <div className="pan115-app-picker-head">
                <div className="min-w-0">
                  <strong>选择 115 Open 应用接口（参考 QMediaSync，多应用可切换）</strong>
                  <small>直连官方 PKCE 接口，无第三方令牌中转；单应用限流或设备名额满时可切换其他接口。</small>
                </div>
                <span className="pan115-app-active-badge">
                  {matched115App ? `${matched115App.name} · ${matched115App.id}` : `自定义 · ${String(config.client_id ?? '').trim() || '未填写'}`}
                </span>
              </div>
              <div className="provider-preset-row">
                {PAN115_OPEN_APPS.filter((a) => a.featured).map((app) => {
                  const active = String(config.client_id ?? '').trim() === app.id || (!String(config.client_id ?? '').trim() && app.id === current115ClientId);
                  return (
                    <button
                      key={app.id}
                      type="button"
                      className={cx('provider-preset-chip pan115-app-chip', active && 'is-active')}
                      onClick={() => select115OpenApp(app)}
                      aria-pressed={active}
                    >
                      <span>{app.name}</span>
                      {app.note && <em>{app.note}</em>}
                    </button>
                  );
                })}
                <button
                  type="button"
                  className={cx('provider-preset-chip pan115-app-chip', showAll115Apps && 'is-open')}
                  onClick={() => setShowAll115Apps((v) => !v)}
                >
                  {showAll115Apps ? '收起全部' : `更多应用 (${PAN115_OPEN_APPS.length})`}
                </button>
                <button
                  type="button"
                  className={cx('provider-preset-chip pan115-app-chip', !matched115App && 'is-active')}
                  onClick={() => select115OpenApp('custom')}
                >
                  自定义 APP ID
                </button>
              </div>
              {showAll115Apps && (
                <div className="pan115-app-catalog">
                  <input
                    type="text"
                    className="sonora-input"
                    value={appSearch115}
                    onChange={(event) => setAppSearch115(event.target.value)}
                    placeholder="搜索应用名称或 AppID（例如：艾索洛、飞牛、100195139）"
                    autoComplete="off"
                    spellCheck={false}
                  />
                  <div className="pan115-app-grid">
                    {filtered115Apps.map((app) => {
                      const active = String(config.client_id ?? '').trim() === app.id;
                      return (
                        <button
                          key={app.id}
                          type="button"
                          className={cx('pan115-app-card', active && 'is-active')}
                          onClick={() => {
                            select115OpenApp(app);
                            setShowAll115Apps(false);
                          }}
                        >
                          <strong className="truncate">{app.name}</strong>
                          <small>{app.id}{app.note ? ` · ${app.note}` : ''}</small>
                        </button>
                      );
                    })}
                    {filtered115Apps.length === 0 && (
                      <p className="pan115-app-empty">没有匹配的应用，可直接选择「自定义 APP ID」填写。</p>
                    )}
                  </div>
                </div>
              )}
            </div>
          )}

          <div className="provider-section-title">
            <span><PlugZap size={15} /> 基础连接与凭据</span>
            <small>{basicFields.length} 项必填/常用</small>
          </div>
          <div className="field-grid">{basicFields.map(renderField)}</div>

          {advancedFields.length > 0 && (
            <div className="provider-advanced-box">
              <button
                type="button"
                className="provider-advanced-toggle"
                onClick={() => setShowAdvanced((value) => !value)}
                aria-expanded={showAdvanced}
              >
                <span className="inline-flex items-center gap-1.5">
                  <SlidersHorizontal size={14} />
                  高级选项（一般无需修改 · {advancedFields.length} 项）
                </span>
                {showAdvanced ? <ChevronDown size={15} /> : <ChevronRight size={15} />}
              </button>
              {showAdvanced && (
                <div className="provider-advanced-body">
                  <div className="flex items-center justify-end pb-2">
                    <button
                      type="button"
                      className="sonora-btn is-ghost is-xs"
                      onClick={resetAdvancedToDefaults}
                    >
                      <RefreshCw size={12} /> 恢复预设默认值
                    </button>
                  </div>
                  <div className="field-grid">{advancedFields.map(renderField)}</div>
                </div>
              )}
            </div>
          )}

          <div className="provider-enable-row">
            <div>
              <strong>启用这个音源</strong>
              <p>停用后保留配置与凭据，但不会参与扫描和播放选源。</p>
            </div>
            <Toggle checked={enabled} onChange={setEnabled} label="启用音源" />
          </div>

          <div className={cx('provider-auth-panel', interactiveAuth && 'is-interactive')}>
            {interactiveAuth ? (
              <>
                <div className="provider-auth-panel-head">
                  <span className="provider-auth-icon">{authMode.includes('qr') ? <QrCode size={19} /> : <ShieldCheck size={19} />}</span>
                  <div className="min-w-0 flex-1">
                    <strong>
                      {runtime === 'demo'
                        ? authMode.includes('qr') ? '扫码授权' : 'OAuth 授权'
                        : descriptor.subtype === 'pan115' && authMode.includes('qr')
                          ? '115 扫码登录'
                          : '授权说明与授权码'}
                    </strong>
                    <p>
                      {runtime === 'demo'
                        ? '演示适配器会模拟授权会话，不会打开真实登录页或访问外部服务。'
                        : descriptor.subtype === 'pan115' && authMode.includes('qr')
                          ? '点击下方按钮直接生成官方 115 二维码，手机扫码确认后自动获取并加密保存 Cookie。'
                          : '填写并保存上方凭据后，可查看驱动授权说明；若有一次性授权码也可在此提交。'}
                    </p>
                  </div>
                  {liveProvider && (
                    <span className={cx('status-badge', `tone-${statusTone}`)}>
                      {liveProvider.has_credentials ? (liveProvider.online_state === 'online' ? '已授权' : '凭据已保存') : '未授权'}
                    </span>
                  )}
                </div>

                {!authSession && (
                  <div className="provider-auth-actions">
                    <button
                      type="button"
                      className="sonora-btn is-primary is-sm"
                      disabled={authBusy || saving}
                      onClick={async () => {
                        const needsPersistFor115 =
                          descriptor.subtype === 'pan115' &&
                          (String(liveProvider?.config?.auth_mode ?? '') !== authMode ||
                            String(liveProvider?.config?.client_id ?? '').trim() !== String(config.client_id ?? '').trim());
                        if (!savedId || needsPersistFor115) {
                          const saved = await persistProvider(descriptor);
                          if (!saved) return;
                          await startAuth(saved.id);
                        } else {
                          await startAuth(savedId);
                        }
                      }}
                    >
                      {authBusy ? <LoaderCircle size={15} className="animate-spin" /> : descriptor.subtype === 'pan115' && authMode.includes('qr') ? <QrCode size={15} /> : <Sparkles size={15} />}
                      {authBusy
                        ? descriptor.subtype === 'pan115' && authMode.includes('qr') ? '正在生成二维码…' : '正在创建授权会话…'
                        : descriptor.subtype === 'pan115' && authMode.includes('qr')
                          ? savedId ? '生成 115 二维码' : '保存并生成二维码'
                          : runtime === 'demo'
                            ? savedId ? '重新开始授权' : '保存并开始授权'
                            : savedId ? '查看授权说明' : '保存并查看授权说明'}
                    </button>
                    {liveProvider?.has_credentials && (
                      <>
                        {supportsPostConnectPick && (
                          <button
                            type="button"
                            className="sonora-btn is-primary is-sm"
                            onClick={() => {
                              const id = liveProvider.id;
                              close();
                              openFolderPicker(id);
                            }}
                            disabled={authBusy}
                          >
                            <FolderOpen size={14} /> 选择扫描目录
                          </button>
                        )}
                        <button type="button" className="sonora-btn is-soft is-sm" onClick={() => void handleLogout()} disabled={authBusy}>
                          <LogOut size={14} /> 退出授权
                        </button>
                        <button type="button" className="sonora-btn is-soft is-sm" onClick={() => void handleCheck()} disabled={authBusy || checking}>
                          <RefreshCw size={14} className={checking ? 'animate-spin' : ''} /> {checking ? '检测中…' : '检测连接'}
                        </button>
                      </>
                    )}
                  </div>
                )}

                {authSession && (
                  <div className="provider-auth-session">
                    <div className="provider-auth-session-body">
                      {authSession.qr_image ? (
                        <img
                          src={authSession.qr_image}
                          alt="115 登录二维码"
                          className="provider-qr-img"
                        />
                      ) : authSession.qr_payload ? (
                        <div className="provider-qr" aria-label="授权二维码占位图案">
                          <div className="provider-qr-pattern" aria-hidden="true" />
                          <QrCode size={26} className="provider-qr-center" />
                        </div>
                      ) : (
                        <div className="provider-oauth-visual"><KeyRound size={26} /><span>{runtime === 'demo' ? 'OAuth 2.0' : 'AUTH GUIDE'}</span></div>
                      )}
                      <div className="min-w-0 flex-1">
                        <strong>
                          {authSession.qr_image
                            ? '请使用手机 115 App 扫码登录'
                            : authSession.qr_payload
                              ? '请使用对应 App 扫码'
                              : runtime === 'demo'
                                ? '请在浏览器中完成授权'
                                : '按以下说明准备凭据'}
                        </strong>
                        <p>{authMessage || authSession.instruction || '完成服务商授权后，点击下方按钮继续。'}</p>
                        {authSession.qr_image && (
                          <div className={cx('provider-qr-status', qrStatus === 'scanned' && 'is-scanned', (qrStatus === 'expired' || qrStatus === 'cancelled') && 'is-expired')}>
                            {qrStatus === 'waiting' && <><LoaderCircle size={12} className="animate-spin" /> 等待手机扫码…{qrRemainingSec > 0 ? `（${qrRemainingSec}s）` : ''}</>}
                            {qrStatus === 'scanned' && <><CheckCircle2 size={12} /> 已扫码，请在手机点击确认{qrRemainingSec > 0 ? `（${qrRemainingSec}s）` : ''}</>}
                            {qrStatus === 'expired' && <>二维码已过期，请点击刷新</>}
                            {qrStatus === 'cancelled' && <>已取消，请重新生成</>}
                          </div>
                        )}
                        {!authSession.qr_image && authSession.qr_payload && (
                          <div className="provider-auth-token">
                            <code>{authSession.qr_payload}</code>
                            <button type="button" onClick={() => void copyText(authSession.qr_payload ?? '')} aria-label="复制授权码">
                              {copied ? <Check size={14} /> : <Clipboard size={14} />}
                            </button>
                          </div>
                        )}
                        {authSession.auth_url && (
                          <div className="provider-auth-url">
                            <a href={authSession.auth_url} target="_blank" rel="noreferrer">{authSession.auth_url}</a>
                            <button type="button" onClick={() => void copyText(authSession.auth_url ?? '')} aria-label="复制授权地址">
                              {copied ? <Check size={14} /> : <Clipboard size={14} />}
                            </button>
                          </div>
                        )}
                        {runtime === 'demo' && <small className="provider-demo-note">演示会话 · 图案与链接均为占位，不会连接真实服务</small>}
                        {runtime !== 'demo' && !authSession.qr_image && (
                          <input
                            className="provider-auth-code-input"
                            type="text"
                            value={authCode}
                            onChange={(event) => setAuthCode(event.target.value)}
                            placeholder="授权码 / 一次性 Code（如适用，可留空）"
                            aria-label="授权码或一次性 Code"
                            autoComplete="off"
                            spellCheck={false}
                          />
                        )}
                      </div>
                    </div>
                    <div className="provider-auth-session-actions">
                      <button type="button" className="sonora-btn is-ghost is-sm" onClick={() => { setAuthSession(null); setQrStatus('idle'); setAuthMessage(null); setAuthCode(''); }} disabled={authBusy}>
                        {authSession.qr_image ? '关闭' : runtime === 'demo' ? '稍后授权' : '收起说明'}
                      </button>
                      {authSession.qr_image && savedId ? (
                        <button
                          type="button"
                          className="sonora-btn is-soft is-sm"
                          onClick={() => void startAuth(savedId)}
                          disabled={authBusy}
                        >
                          <RefreshCw size={14} /> 刷新二维码
                        </button>
                      ) : (
                        <button
                          type="button"
                          className="sonora-btn is-primary is-sm"
                          onClick={() => void handleCompleteAuth()}
                          disabled={authBusy || (runtime !== 'demo' && !authCode.trim())}
                        >
                          {authBusy ? <LoaderCircle size={15} className="animate-spin" /> : <CheckCircle2 size={15} />}
                          {authBusy ? '正在确认…' : runtime === 'demo' ? '我已完成授权' : '保存授权码'}
                        </button>
                      )}
                    </div>
                  </div>
                )}

                {authMessage && !authSession && <p className="provider-auth-message">{authMessage}</p>}
              </>
            ) : (
              <div className="provider-manual-auth">
                <div className="min-w-0 flex-1">
                  <strong>{descriptor.category === 'local' ? '直接读取本机目录' : authMode === 'cookie' ? '保存 Cookie 会话' : '账号密码认证'}</strong>
                  <p>
                    {descriptor.category === 'local'
                      ? '本地音源无需登录，保存后即可执行增量扫描与全量扫描。'
                      : '在上方填写凭据并保存，凭据仅加密存储在本地保险库中。'}
                  </p>
                </div>
                {liveProvider && (
                  <div className="provider-auth-actions">
                    {supportsPostConnectPick && liveProvider.has_credentials && (
                      <button
                        type="button"
                        className="sonora-btn is-primary is-sm"
                        onClick={() => {
                          const id = liveProvider.id;
                          close();
                          openFolderPicker(id);
                        }}
                      >
                        <FolderOpen size={14} /> 选择扫描目录
                      </button>
                    )}
                    <button type="button" className="sonora-btn is-soft is-sm" onClick={() => void handleCheck()} disabled={authBusy || checking}>
                      <RefreshCw size={14} className={checking ? 'animate-spin' : ''} /> {checking ? '检测中…' : '检测连接'}
                    </button>
                    {descriptor.category !== 'local' && liveProvider.has_credentials && (
                      <button type="button" className="sonora-btn is-ghost is-sm" onClick={() => void handleLogout()}>
                        <LogOut size={14} /> 清除凭据
                      </button>
                    )}
                  </div>
                )}
              </div>
            )}
          </div>

          {formError && <div className="provider-form-error" role="alert">{formError}</div>}
        </div>
      )}
    </Modal>
  );
}
