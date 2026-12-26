export interface CoverPalette {
  id: string;
  name: string;
  colors: [string, string, string, string];
  ink: string;
  kind: 'sunset' | 'orbit' | 'botanical' | 'horizon' | 'amber' | 'prism' | 'dusk' | 'mono';
}

export const COVER_PALETTES: CoverPalette[] = [
  { id: 'coral-tide', name: '珊瑚潮汐', colors: ['#ff7d5c', '#ffbf7a', '#5b3c88', '#1f2544'], ink: '#fff8ef', kind: 'horizon' },
  { id: 'midnight-orbit', name: '午夜轨道', colors: ['#172a5c', '#285c9e', '#59d7e8', '#ffb35c'], ink: '#f6fbff', kind: 'orbit' },
  { id: 'citrus-pop', name: '柑橘气泡', colors: ['#ff8f3d', '#ffc35c', '#ff6b86', '#fff0d2'], ink: '#4a2316', kind: 'sunset' },
  { id: 'misty-pines', name: '雾岭松风', colors: ['#0f4b42', '#2f8f73', '#a9d8b8', '#eef4df'], ink: '#f7fbf2', kind: 'botanical' },
  { id: 'plum-paper', name: '梅子纸月', colors: ['#402b68', '#a34c88', '#f39bac', '#ffe6c8'], ink: '#fff7fb', kind: 'dusk' },
  { id: 'amber-train', name: '琥珀慢车', colors: ['#5b2f22', '#c0713d', '#f1b765', '#fbe7bf'], ink: '#fff9ee', kind: 'amber' },
  { id: 'neon-garden', name: '霓虹花园', colors: ['#0c4a57', '#0a9a93', '#ef4d8e', '#f7d754'], ink: '#f5fffc', kind: 'prism' },
  { id: 'porcelain', name: '青花瓷白', colors: ['#1e3f75', '#4e86c4', '#d5e6f5', '#f8fbff'], ink: '#ffffff', kind: 'orbit' },
  { id: 'peach-hour', name: '蜜桃时刻', colors: ['#d85473', '#ff8e8e', '#ffc6a8', '#fff2e4'], ink: '#fff9f6', kind: 'sunset' },
  { id: 'olive-grove', name: '橄榄绿洲', colors: ['#3f4d2f', '#7d934d', '#d2c785', '#f7f0d8'], ink: '#faf8ec', kind: 'botanical' },
  { id: 'ink-study', name: '水墨留白', colors: ['#14171d', '#3f4652', '#b8bcc4', '#f1f2f4'], ink: '#f7f8fa', kind: 'mono' },
  { id: 'blue-dusk', name: '克莱因暮色', colors: ['#101b5c', '#2748be', '#7a9cf5', '#f0b8a8'], ink: '#f4f7ff', kind: 'prism' },
];

function hashString(input: string): number {
  let hash = 2166136261;
  for (let i = 0; i < input.length; i += 1) {
    hash ^= input.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  return Math.abs(hash);
}

const KEYWORD_PALETTES: Array<[RegExp, number]> = [
  [/潮汐|退潮|盐风|甜酒|海风/i, 0],
  [/夜航|星图|轨道|电台|宇宙/i, 1],
  [/橘子|汽水|晴天|星期八|苏晚晴/i, 2],
  [/山|木屋|雾|白屿|民谣/i, 3],
  [/纸月亮|凌晨|信封|木槿/i, 4],
  [/琥珀|慢速|时间|林汐/i, 5],
  [/霓虹|光合|闪电|空山/i, 6],
];

export function paletteFor(seed: string | null | undefined): CoverPalette {
  const key = seed && seed.trim() ? seed : 'sonora';
  // Strip the namespace before keyword matching so "album:潮汐备忘录" resolves properly.
  const semantic = key.replace(/^(album|artist|playlist|genre|track|folder):/, '');
  for (const [pattern, index] of KEYWORD_PALETTES) {
    if (pattern.test(semantic)) return COVER_PALETTES[index];
  }
  return COVER_PALETTES[hashString(semantic) % COVER_PALETTES.length];
}

export function coverVariantFor(seed: string): number {
  return hashString(`v::${seed}`) % 4;
}

export function paletteStyle(palette: CoverPalette): Record<string, string> {
  return {
    '--cover-a': palette.colors[0],
    '--cover-b': palette.colors[1],
    '--cover-c': palette.colors[2],
    '--cover-d': palette.colors[3],
    '--cover-ink': palette.ink,
  };
}
