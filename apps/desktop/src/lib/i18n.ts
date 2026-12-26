import { useAppStore } from '../store/useAppStore';

export type UiLang = 'zh-CN' | 'en-US' | 'ja-JP';

export function normalizeLang(value?: string | null): UiLang {
  if (value === 'en-US' || value === 'ja-JP') return value;
  return 'zh-CN';
}

export interface UiStrings {
  brandSub: string;
  searchPlaceholder: string;
  navBrowse: string;
  navLibrary: string;
  navFolders: string;
  navAlbums: string;
  navGenres: string;
  navArtists: string;
  navMine: string;
  navRecent: string;
  navFavorites: string;
  navPlaylists: string;
  navSettings: string;
  noPlaylists: string;
  localFirstBadge: string;
  rustCoreOnline: string;

  pageLibrary: string;
  pageLibrarySub: string;
  pageFolders: string;
  pageFoldersSub: string;
  pageAlbums: string;
  pageAlbumsSub: string;
  pageGenres: string;
  pageGenresSub: string;
  pageArtists: string;
  pageArtistsSub: string;
  pageRecent: string;
  pageRecentSub: string;
  pageFavorites: string;
  pageFavoritesSub: string;
  pagePlaylists: string;
  pagePlaylistsSub: string;
  pageSettings: string;
  pageSettingsSub: string;
  pageSearch: string;

  incrementalScan: string;
  playAll: string;
  desktopLyrics: string;
  singleSource: string;
  multiSource: string;

  immCollapse: string;
  immLyricsTitle: string;
  immStyleBtn: string;
  immStyleStarline: string;
  immStyleConstellation: string;
  immStyleEditorial: string;
  immStyleAurora: string;
  immStyleVinyl: string;
  immStyleApple: string;
  immStylePoster: string;
  immStyleMinimal: string;
  immStylePrism: string;
  immEmptyTitle: string;
  immEmptySub: string;
  immNoTrackTitle: string;
  immNoTrackSub: string;
  immClickSeek: string;

  settingsEyebrow: string;
  settingsTitle: string;
  settingsHeadTitle: string;
  settingsHeadSub: string;
  settingsNavAppearance: string;
  settingsNavAppearanceSub: string;
  settingsNavLyrics: string;
  settingsNavLyricsSub: string;
  settingsNavDsp: string;
  settingsNavDspSub: string;
  settingsNavProviders: string;
  settingsNavProvidersSub: string;
  settingsNavScanSync: string;
  settingsNavScanSyncSub: string;
  settingsNavPlayback: string;
  settingsNavPlaybackSub: string;
  settingsFooterRight: string;

  langLabel: string;
  langHint: string;
  windowTrayTitle: string;
  windowTraySub: string;
  closeBehaviorLabel: string;
  closeExit: string;
  closeTray: string;
  minToTrayTitle: string;
  minToTrayDesc: string;
  perfTitle: string;
  perfSub: string;
  perfModeLabel: string;
  perfEco: string;
  perfBalanced: string;
  perfSmooth: string;
  perfCustom: string;
  customFpsLabel: string;
}

const ZH: UiStrings = {
  brandSub: '聆汐 · 多源无损音乐',
  searchPlaceholder: '搜索歌曲 / 歌手 / 专辑 / 格式',
  navBrowse: '浏览',
  navLibrary: '音乐库',
  navFolders: '文件夹',
  navAlbums: '专辑',
  navGenres: '类型',
  navArtists: '歌手',
  navMine: '我的',
  navRecent: '最近播放',
  navFavorites: '我的收藏',
  navPlaylists: '歌单',
  navSettings: '设置',
  noPlaylists: '还没有歌单，点击 + 新建一个。',
  localFirstBadge: '本地优先 · 多源无缝',
  rustCoreOnline: 'Rust 原生内核在线',

  pageLibrary: '音乐库',
  pageLibrarySub: '全部本地、NAS 与网盘音乐',
  pageFolders: '文件夹',
  pageFoldersSub: '按目录浏览你的收藏',
  pageAlbums: '专辑',
  pageAlbumsSub: '封面与曲目合集',
  pageGenres: '类型',
  pageGenresSub: '按风格探索',
  pageArtists: '歌手',
  pageArtistsSub: '熟悉的声音与名字',
  pageRecent: '最近播放',
  pageRecentSub: '刚刚听过的旋律',
  pageFavorites: '我的收藏',
  pageFavoritesSub: '留住心动的那几首',
  pagePlaylists: '歌单',
  pagePlaylistsSub: '把此刻的心情收进清单',
  pageSettings: '设置',
  pageSettingsSub: '主题、音源、同步与内核',
  pageSearch: '搜索',

  incrementalScan: '增量扫描',
  playAll: '全部播放',
  desktopLyrics: '桌面词',
  singleSource: '单一源',
  multiSource: '多源',

  immCollapse: '收起',
  immLyricsTitle: '歌词',
  immStyleBtn: '风格',
  immStyleStarline: '✦ 星轨舞台',
  immStyleConstellation: '✧ 星图诗篇',
  immStyleEditorial: '◻ 艺术画报',
  immStyleAurora: '流体极光',
  immStyleVinyl: '黑胶唱片',
  immStyleApple: '漫反射光',
  immStylePoster: '海报居中',
  immStyleMinimal: '纯净专注',
  immStylePrism: '棱镜玻璃',
  immEmptyTitle: '这首歌暂时没有同步歌词',
  immEmptySub: '可以把它当作一首纯音乐，或者为音频文件补充 LRC 歌词后重新扫描。',
  immNoTrackTitle: '还没有正在播放的歌曲',
  immNoTrackSub: '回到音乐库，挑一首歌，让这里出现它的歌词。',
  immClickSeek: '点击跳转',

  settingsEyebrow: 'SETTINGS',
  settingsTitle: '设置',
  settingsHeadTitle: '把聆汐调成你喜欢的样子',
  settingsHeadSub: '所有更改即时生效并保存在本机；同步开启后可跟随 WebDAV 在其他设备使用。',
  settingsNavAppearance: '外观与主题',
  settingsNavAppearanceSub: '主题、强调色、语言',
  settingsNavLyrics: '桌面歌词',
  settingsNavLyricsSub: '七种风格与字体导入',
  settingsNavDsp: '调音与音效',
  settingsNavDspSub: '杜比空间、10段EQ、导入',
  settingsNavProviders: '音源与网盘',
  settingsNavProvidersSub: '本地、NAS、统一云端',
  settingsNavScanSync: '扫描与同步',
  settingsNavScanSyncSub: '索引与 WebDAV',
  settingsNavPlayback: '播放与内核',
  settingsNavPlaybackSub: 'ReplayGain、虚拟频谱',
  settingsFooterRight: '本地优先 · 多源无损音乐播放器',

  langLabel: '界面语言（仅中文 / 英文 / 日文）',
  langHint: '实时切换主界面、导航、顶栏、沉浸页与设置分类文字。',
  windowTrayTitle: '窗口与托盘行为',
  windowTraySub: '最小化后自动暂停动画并降低后台 IPC 频率',
  closeBehaviorLabel: '关闭按钮行为',
  closeExit: '直接退出',
  closeTray: '最小化到托盘',
  minToTrayTitle: '最小化时隐藏到托盘',
  minToTrayDesc: '点击最小化后不占任务栏，单击系统托盘图标可随时恢复窗口。',
  perfTitle: '性能与视觉特效',
  perfSub: '默认轻量省电，可自定义 15–240 Hz 刷新率',
  perfModeLabel: '流畅度 / 性能档位',
  perfEco: '极速省电',
  perfBalanced: '均衡推荐',
  perfSmooth: '丝滑视觉',
  perfCustom: '自定义帧率',
  customFpsLabel: '目标帧率 (Hz / fps)',
};

const EN: UiStrings = {
  brandSub: 'Linxi · Multi-Source Lossless',
  searchPlaceholder: 'Search tracks / artists / albums / format',
  navBrowse: 'Browse',
  navLibrary: 'Library',
  navFolders: 'Folders',
  navAlbums: 'Albums',
  navGenres: 'Genres',
  navArtists: 'Artists',
  navMine: 'My Music',
  navRecent: 'Recently Played',
  navFavorites: 'Favorites',
  navPlaylists: 'Playlists',
  navSettings: 'Settings',
  noPlaylists: 'No playlists yet. Click + to create one.',
  localFirstBadge: 'Local-First · Multi-Source',
  rustCoreOnline: 'Rust Audio Core Ready',

  pageLibrary: 'Library',
  pageLibrarySub: 'All local, NAS & cloud music',
  pageFolders: 'Folders',
  pageFoldersSub: 'Browse your collection by folder',
  pageAlbums: 'Albums',
  pageAlbumsSub: 'Covers and album collections',
  pageGenres: 'Genres',
  pageGenresSub: 'Explore by music style',
  pageArtists: 'Artists',
  pageArtistsSub: 'Familiar voices & names',
  pageRecent: 'Recently Played',
  pageRecentSub: 'Songs you listened to recently',
  pageFavorites: 'Favorites',
  pageFavoritesSub: 'Keep the tracks you love',
  pagePlaylists: 'Playlists',
  pagePlaylistsSub: 'Curate moments into playlists',
  pageSettings: 'Settings',
  pageSettingsSub: 'Theme, sources, sync & audio core',
  pageSearch: 'Search',

  incrementalScan: 'Quick Scan',
  playAll: 'Play All',
  desktopLyrics: 'Lyrics',
  singleSource: '1 Source',
  multiSource: 'Multi',

  immCollapse: 'Close',
  immLyricsTitle: 'Lyrics',
  immStyleBtn: 'Style',
  immStyleStarline: '✦ Starline Stage',
  immStyleConstellation: '✧ Constellation',
  immStyleEditorial: '◻ Art Editorial',
  immStyleAurora: 'Fluid Aurora',
  immStyleVinyl: 'Vinyl Disc',
  immStyleApple: 'Ambient Glow',
  immStylePoster: 'Center Poster',
  immStyleMinimal: 'Pure Focus',
  immStylePrism: 'Prism Glass',
  immEmptyTitle: 'No synced lyrics for this track',
  immEmptySub: 'Enjoy it as an instrumental, or add a local .lrc file and rescan.',
  immNoTrackTitle: 'Nothing playing yet',
  immNoTrackSub: 'Pick a song from your library to see its lyrics here.',
  immClickSeek: 'Jump here',

  settingsEyebrow: 'SETTINGS',
  settingsTitle: 'Settings',
  settingsHeadTitle: 'Tune Linxi to your taste',
  settingsHeadSub: 'Changes apply instantly and save locally; sync via WebDAV across devices.',
  settingsNavAppearance: 'Appearance',
  settingsNavAppearanceSub: 'Theme, accent, language',
  settingsNavLyrics: 'Desktop Lyrics',
  settingsNavLyricsSub: '7 styles & custom fonts',
  settingsNavDsp: 'EQ & Spatial',
  settingsNavDspSub: 'Dolby, 10-band EQ, import',
  settingsNavProviders: 'Sources & Cloud',
  settingsNavProvidersSub: 'Local, NAS, 7 cloud drives',
  settingsNavScanSync: 'Scan & Sync',
  settingsNavScanSyncSub: 'Indexing & WebDAV',
  settingsNavPlayback: 'Playback & Core',
  settingsNavPlaybackSub: 'ReplayGain, spectrum',
  settingsFooterRight: 'Local-First · Multi-Source Lossless Player',

  langLabel: 'Interface Language (ZH / EN / JA)',
  langHint: 'Switches navigation, headers, immersive view and settings labels live.',
  windowTrayTitle: 'Window & Tray Behavior',
  windowTraySub: 'Auto-pauses animations and throttles IPC when minimized',
  closeBehaviorLabel: 'Close Button Action',
  closeExit: 'Quit App',
  closeTray: 'Hide to Tray',
  minToTrayTitle: 'Minimize to System Tray',
  minToTrayDesc: 'Hide the taskbar button when minimized; click the tray icon to restore.',
  perfTitle: 'Performance & Visual Effects',
  perfSub: 'Lightweight by default; supports custom 15–240 Hz',
  perfModeLabel: 'Frame Rate / Performance',
  perfEco: 'Eco',
  perfBalanced: 'Balanced',
  perfSmooth: 'Smooth',
  perfCustom: 'Custom FPS',
  customFpsLabel: 'Target Frame Rate (Hz / fps)',
};

const JA: UiStrings = {
  brandSub: '聆汐 · マルチソースロスレス',
  searchPlaceholder: '曲・アーティスト・アルバム・形式を検索',
  navBrowse: 'ブラウズ',
  navLibrary: 'ライブラリ',
  navFolders: 'フォルダ',
  navAlbums: 'アルバム',
  navGenres: 'ジャンル',
  navArtists: 'アーティスト',
  navMine: 'マイ音楽',
  navRecent: '最近再生',
  navFavorites: 'お気に入り',
  navPlaylists: 'プレイリスト',
  navSettings: '設定',
  noPlaylists: 'プレイリストがありません。+ で作成。',
  localFirstBadge: 'ローカル優先 · マルチソース',
  rustCoreOnline: 'Rust オーディオコア稼働中',

  pageLibrary: 'ライブラリ',
  pageLibrarySub: 'ローカル・NAS・クラウドの音楽',
  pageFolders: 'フォルダ',
  pageFoldersSub: 'フォルダ別にコレクションを表示',
  pageAlbums: 'アルバム',
  pageAlbumsSub: 'ジャケットとアルバム一覧',
  pageGenres: 'ジャンル',
  pageGenresSub: 'スタイルから探す',
  pageArtists: 'アーティスト',
  pageArtistsSub: 'おなじみの声と名前',
  pageRecent: '最近再生',
  pageRecentSub: '最近聴いた曲',
  pageFavorites: 'お気に入り',
  pageFavoritesSub: '好きな曲をまとめて表示',
  pagePlaylists: 'プレイリスト',
  pagePlaylistsSub: '気分に合わせてリスト作成',
  pageSettings: '設定',
  pageSettingsSub: 'テーマ・音源・同期・コア',
  pageSearch: '検索',

  incrementalScan: '差分スキャン',
  playAll: 'すべて再生',
  desktopLyrics: 'デスクトップ詞',
  singleSource: '単一音源',
  multiSource: '複数音源',

  immCollapse: '閉じる',
  immLyricsTitle: '歌詞',
  immStyleBtn: 'スタイル',
  immStyleStarline: '✦ 星軌ステージ',
  immStyleConstellation: '✧ 星座の詩',
  immStyleEditorial: '◻ エディトリアル',
  immStyleAurora: 'オーロラ流体',
  immStyleVinyl: 'レコード盤',
  immStyleApple: 'アンビエント光',
  immStylePoster: 'ポスター中央',
  immStyleMinimal: 'シンプル集中',
  immStylePrism: 'プリズムガラス',
  immEmptyTitle: '同期歌詞が見つかりません',
  immEmptySub: 'インスト曲として楽しむか、.lrc ファイルを追加して再スキャンしてください。',
  immNoTrackTitle: '再生中の曲はありません',
  immNoTrackSub: 'ライブラリから曲を選ぶとここに歌詞が表示されます。',
  immClickSeek: 'ここへ移動',

  settingsEyebrow: 'SETTINGS',
  settingsTitle: '設定',
  settingsHeadTitle: '聆汐を自分好みにカスタマイズ',
  settingsHeadSub: '変更は即座に適用・保存され、WebDAV 同期で他の端末と共有できます。',
  settingsNavAppearance: '外観とテーマ',
  settingsNavAppearanceSub: 'テーマ・配色・言語',
  settingsNavLyrics: 'デスクトップ歌詞',
  settingsNavLyricsSub: '7種のスタイルとフォント',
  settingsNavDsp: 'EQ・空間音響',
  settingsNavDspSub: 'Dolby・10バンドEQ・読込',
  settingsNavProviders: '音源・クラウド',
  settingsNavProvidersSub: 'ローカル・NAS・7大クラウド',
  settingsNavScanSync: 'スキャンと同期',
  settingsNavScanSyncSub: '索引と WebDAV',
  settingsNavPlayback: '再生とコア',
  settingsNavPlaybackSub: 'ReplayGain・スペクトラム',
  settingsFooterRight: 'ローカル優先 · マルチソース音楽プレーヤー',

  langLabel: '表示言語（中 / 英 / 日のみ）',
  langHint: 'ナビ・ヘッダー・没入表示・設定ラベルを即時に切り替えます。',
  windowTrayTitle: 'ウィンドウとトレイ動作',
  windowTraySub: '最小化時はアニメーションを停止しバックグラウンド負荷を軽減',
  closeBehaviorLabel: '閉じるボタンの動作',
  closeExit: 'アプリを終了',
  closeTray: 'トレイに格納',
  minToTrayTitle: '最小化時にトレイへ格納',
  minToTrayDesc: '最小化時にタスクバーから隠し、トレイアイコンから復元できます。',
  perfTitle: 'パフォーマンスと視覚効果',
  perfSub: '標準は軽量設計・15〜240 Hz のカスタム指定に対応',
  perfModeLabel: 'フレームレート / 性能',
  perfEco: '省電力',
  perfBalanced: 'バランス',
  perfSmooth: '滑らか',
  perfCustom: 'カスタム FPS',
  customFpsLabel: '目標フレームレート (Hz / fps)',
};

const DICTS: Record<UiLang, UiStrings> = {
  'zh-CN': ZH,
  'en-US': EN,
  'ja-JP': JA,
};

export function useI18n(): {
  lang: UiLang;
  t: UiStrings;
  tx: (zh: string, en: string, ja: string) => string;
} {
  const raw = useAppStore((state) => state.settings.appearance.ui_language);
  const lang = normalizeLang(raw);
  const tx = (zh: string, en: string, ja: string) => (lang === 'en-US' ? en : lang === 'ja-JP' ? ja : zh);
  return { lang, t: DICTS[lang], tx };
}
