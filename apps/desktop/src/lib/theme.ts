import { invoke } from '@tauri-apps/api/core';
import type { AccentPreset, ThemeMode, ThemeSkin } from '../types';
import starlineNightArt from '../assets/themes/starline_night.svg';
import antigravityPrismArt from '../assets/themes/antigravity_prism.svg';
import inkScrollArt from '../assets/themes/ink_scroll.svg';
import sakuraOrbitArt from '../assets/themes/sakura_orbit.svg';
import abyssBiolumArt from '../assets/themes/abyss_biolum.svg';
import monoArchitectArt from '../assets/themes/mono_architect.svg';
import amberVinylArt from '../assets/themes/amber_vinyl.svg';
import jadeMistArt from '../assets/themes/jade_mist.svg';

export type ThemeMotif = 'starline' | 'prism' | 'ink' | 'sakura' | 'abyss' | 'architect' | 'vinyl' | 'jade';

export interface ThemeText {
  zh: string;
  en: string;
  ja: string;
}

export interface ThemeSkinDef {
  id: ThemeSkin;
  motif: ThemeMotif;
  mode: ThemeMode;
  artUrl: string;
  defaultAccent: string;
  bg: string;
  panel: string;
  waveA: string;
  waveB: string;
  label: ThemeText;
  note: ThemeText;
  eyebrow: string;
  heroTitle: ThemeText;
  heroLead: ThemeText;
  brandSub: ThemeText;
  badge: string;
}

export const THEME_SKINS: ThemeSkinDef[] = [
  {
    id: 'starline_night',
    motif: 'starline',
    mode: 'dark',
    artUrl: starlineNightArt,
    defaultAccent: '#72d6ff',
    bg: '#070b18',
    panel: '#0e162b',
    waveA: '#72d6ff',
    waveB: '#a98bff',
    badge: '✦',
    label: { zh: '星轨夜曲', en: 'Starline Nocturne', ja: '星軌ノクターン' },
    note: { zh: '深空透视音轨、星座连线与四芒星芒', en: 'Perspective lanes, starlines & 4-point stars', ja: '透視星線と星座、四芒星の夜空' },
    eyebrow: '✦ STARLINE · ORBITAL RHYTHM',
    heroTitle: { zh: '星轨声场', en: 'Starline Stage', ja: '星軌サウンド' },
    heroLead: { zh: '在纤细星轨与四芒星光之间，聆听每一段无损旋律。', en: 'Lossless sound suspended along fine starlines and quiet constellations.', ja: '繊細な星線と四芒星の光の中で、ロスレスの音色を。' },
    brandSub: { zh: '星轨音律 · 多源无损', en: 'Starline · Multi-Source', ja: '星軌音律 · マルチソース' },
  },
  {
    id: 'antigravity_prism',
    motif: 'prism',
    mode: 'light',
    artUrl: antigravityPrismArt,
    defaultAccent: '#3d6bff',
    bg: '#eef3ff',
    panel: '#ffffff',
    waveA: '#3d6bff',
    waveB: '#8e74ff',
    badge: '◈',
    label: { zh: '反重力棱镜', en: 'Antigravity Prism', ja: '反重力プリズム' },
    note: { zh: '失重悬浮空间、折射晶体与轻盈光感', en: 'Weightless pearl space & refracting crystal planes', ja: '無重力のパール空間と透き通るプリズム' },
    eyebrow: '◈ ANTIGRAVITY · SPATIAL AUDIO',
    heroTitle: { zh: '轻盈声境', en: 'Spatial Library', ja: '軽やかな音空間' },
    heroLead: { zh: '失重般的通透留白与棱镜微光，让音乐自然浮现。', en: 'Airy spatial clarity with weightless cards and prism light.', ja: '無重力のような余白とプリズムの光に包まれた音楽空間。' },
    brandSub: { zh: '失重空间 · 原生无损', en: 'Spatial · Pure Rust', ja: '無重力空間 · ロスレス' },
  },
  {
    id: 'ink_scroll',
    motif: 'ink',
    mode: 'dark',
    artUrl: inkScrollArt,
    defaultAccent: '#e6b96a',
    bg: '#11100e',
    panel: '#1a1815',
    waveA: '#e6b96a',
    waveB: '#dc5c4f',
    badge: '❖',
    label: { zh: '墨韵雅集', en: 'Ink Scroll', ja: '墨韻雅集' },
    note: { zh: '玄纸远山、流金微尘与朱砂弧月', en: 'Obsidian xuan paper, gold dust & vermilion arc', ja: '玄紙の遠山と金箔、朱色の弧月' },
    eyebrow: '❖ INK SCROLL · 东方墨韵',
    heroTitle: { zh: '墨染听涛', en: 'Ink Anthology', ja: '墨染の響き' },
    heroLead: { zh: '静对玄纸烟岚与一笔朱砂，细听岁月留声。', en: 'Quiet ink-wash horizons framed by warm gold leaf and serif type.', ja: '墨絵の山並みと金砂に寄り添う、静寂のリスニング。' },
    brandSub: { zh: '玄纸墨韵 · 静听留声', en: 'Ink Edition · Lossless', ja: '墨韻エディション · 静聴' },
  },
  {
    id: 'sakura_orbit',
    motif: 'sakura',
    mode: 'dark',
    artUrl: sakuraOrbitArt,
    defaultAccent: '#ff87c2',
    bg: '#140b20',
    panel: '#201330',
    waveA: '#ff87c2',
    waveB: '#b996ff',
    badge: '❀',
    label: { zh: '星樱流梦', en: 'Sakura Orbit', ja: '星桜オービット' },
    note: { zh: '暮紫星纱、绯樱花瓣与纤月轨道', en: 'Velvet twilight, drifting petals & crescent orbits', ja: '暮紫の空に舞う桜と三日月の軌道' },
    eyebrow: '❀ SAKURA ORBIT · 绯樱星纱',
    heroTitle: { zh: '花影律动', en: 'Petal Reverie', ja: '花影の律動' },
    heroLead: { zh: '暮紫微风拂过弯月星环，收集每一首温柔心动。', en: 'Twilight sakura petals drifting along gossamer starlight orbits.', ja: '暮紫の風に舞う花びらと、三日月の星環に包まれて。' },
    brandSub: { zh: '星樱流梦 · 柔光无损', en: 'Sakura · Soft Resonance', ja: '星桜ドリーム · 柔光' },
  },
  {
    id: 'abyss_biolum',
    motif: 'abyss',
    mode: 'dark',
    artUrl: abyssBiolumArt,
    defaultAccent: '#4de2ce',
    bg: '#05131c',
    panel: '#0b212e',
    waveA: '#4de2ce',
    waveB: '#74b7ff',
    badge: '◌',
    label: { zh: '深海微光', en: 'Abyssal Biolume', ja: '深海の微光' },
    note: { zh: '幽蓝深潜、水母荧光与声呐涟漪', en: 'Midnight abyss, jellyfish glow & sonar ripples', ja: '深海の青とクラゲの微光、ソナーの波紋' },
    eyebrow: '◌ DEEP BIOLUME · 深海聆汐',
    heroTitle: { zh: '深潜听潮', en: 'Abyssal Echo', ja: '深潜エコー' },
    heroLead: { zh: '潜入静谧幽蓝声场，随荧光涟漪缓缓呼吸。', en: 'Submerge into serene bioluminescent acoustics and soft sonar rings.', ja: '静かな深海の響きと、柔らかな蛍光の波紋に委ねて。' },
    brandSub: { zh: '深海聆汐 · 静谧声呐', en: 'Abyss · Deep Acoustics', ja: '深海聆汐 · 静寂音響' },
  },
  {
    id: 'mono_architect',
    motif: 'architect',
    mode: 'light',
    artUrl: monoArchitectArt,
    defaultAccent: '#c84630',
    bg: '#f5f2eb',
    panel: '#fbfaf6',
    waveA: '#1b1916',
    waveB: '#c84630',
    badge: '◻',
    label: { zh: '极简白纸', en: 'Mono Architect', ja: '白紙の構築美' },
    note: { zh: '暖白纸面、瑞士网格与一点朱红准星', en: 'Warm ivory paper, Swiss grid & vermilion focal dot', ja: '温かな白紙とスイスグリッド、朱の一点' },
    eyebrow: '◻ ARCHIVE 01 · HI-FI MONOLITH',
    heroTitle: { zh: '纯粹声典', en: 'Sound Archive', ja: '純粋な音典' },
    heroLead: { zh: '剥离多余装饰，仅保留纸面秩序、精度与音乐本身。', en: 'Stripped back to editorial grids, tactile paper and pure audio.', ja: '余分な装飾を削ぎ落とし、秩序と音楽そのものだけを。' },
    brandSub: { zh: '建筑典藏 · 精密直出', en: 'Archive · Bit-Pure', ja: '建築アーカイブ · 原音' },
  },
  {
    id: 'amber_vinyl',
    motif: 'vinyl',
    mode: 'dark',
    artUrl: amberVinylArt,
    defaultAccent: '#f0a44b',
    bg: '#120e0b',
    panel: '#1d1611',
    waveA: '#f0a44b',
    waveB: '#c97b32',
    badge: '◉',
    label: { zh: '琥珀黑胶', en: 'Amber Vinyl', ja: '琥珀バイナル' },
    note: { zh: '胡桃木暗调、黄铜纹路与暖光唱针', en: 'Espresso wood, brass grooves & warm turntable glow', ja: '胡桃の暗色と真鍮の溝、温かな針先の光' },
    eyebrow: '◉ ANALOG WARMTH · 33⅓ RPM',
    heroTitle: { zh: '琥珀唱盘', en: 'Amber Lounge', ja: '琥珀ラウンジ' },
    heroLead: { zh: '温润木质暗调与黄铜刻纹，重现深夜黑胶聆听仪式感。', en: 'Warm walnut tones and fine brass grooves for late-night vinyl listening.', ja: '温もりある木質トーンと真鍮の溝で、深夜のレコード体験を。' },
    brandSub: { zh: '模拟暖韵 · 原生直解', en: 'Analog · Lossless', ja: 'アナログ暖韻 · ロスレス' },
  },
  {
    id: 'jade_mist',
    motif: 'jade',
    mode: 'light',
    artUrl: jadeMistArt,
    defaultAccent: '#1d8a6e',
    bg: '#eef5f1',
    panel: '#fafdfb',
    waveA: '#1d8a6e',
    waveB: '#5da892',
    badge: '◇',
    label: { zh: '青岚雾雨', en: 'Jade Mist', ja: '青嵐の霧' },
    note: { zh: '青瓷薄雾、层峦微弧与清透草木色', en: 'Celadon sage paper, misty hills & quiet botanical lines', ja: '青磁の薄霧と穏やかな稜線、澄んだ草木色' },
    eyebrow: '◇ CELADON ACOUSTICS · SERENE',
    heroTitle: { zh: '青岚静听', en: 'Celadon Calm', ja: '青嵐リスニング' },
    heroLead: { zh: '浅青雾面与温润留白，在清透呼吸感中细听自然人声。', en: 'Breathable celadon surfaces crafted for acoustic clarity and calm.', ja: '淡い青磁の余白と澄んだ空気感で、柔らかな響きを。' },
    brandSub: { zh: '青瓷雾雨 · 清透无损', en: 'Celadon · Pure Rust', ja: '青磁の霧 · ロスレス' },
  },
];

const LEGACY_SKIN_MAP: Record<string, ThemeSkin> = {
  starline_night: 'starline_night',
  antigravity_prism: 'antigravity_prism',
  ink_scroll: 'ink_scroll',
  sakura_orbit: 'sakura_orbit',
  abyss_biolum: 'abyss_biolum',
  mono_architect: 'mono_architect',
  amber_vinyl: 'amber_vinyl',
  jade_mist: 'jade_mist',
  starline_dawn: 'antigravity_prism',
  tide_prism: 'antigravity_prism',
  forest_acoustic: 'jade_mist',
  starline_sakura: 'sakura_orbit',
  sakura_melody: 'sakura_orbit',
  starline_aurora: 'abyss_biolum',
  deep_tide: 'abyss_biolum',
  midnight_studio: 'starline_night',
};

export function resolveThemeSkin(skin?: string | null, theme?: ThemeMode): ThemeSkin {
  const mapped = skin ? LEGACY_SKIN_MAP[skin] : undefined;
  const found = mapped ? THEME_SKINS.find((s) => s.id === mapped) : undefined;
  if (found && (!theme || found.mode === theme)) return found.id;
  if (theme === 'light') return 'antigravity_prism';
  return 'starline_night';
}

export function getThemeSkinDef(skin?: string | null, theme?: ThemeMode): ThemeSkinDef {
  const id = resolveThemeSkin(skin, theme);
  return THEME_SKINS.find((s) => s.id === id) ?? THEME_SKINS[0];
}

export interface AccentPresetDef {
  id: AccentPreset;
  label: string;
  shortLabel: string;
  color: string;
  note: string;
  labelI18n: ThemeText;
  noteI18n: ThemeText;
}

export const ACCENT_PRESETS: AccentPresetDef[] = [
  { id: 'hyperblue', label: '星轨青', shortLabel: '青', color: '#72d6ff', note: '星芒清澈', labelI18n: { zh: '星轨青', en: 'Star Cyan', ja: '星軌シアン' }, noteI18n: { zh: '星芒清澈', en: 'Crisp starlight', ja: '澄んだ星光' } },
  { id: 'twilight_purple', label: '暮光紫', shortLabel: '紫', color: '#a98bff', note: '克制梦幻', labelI18n: { zh: '暮光紫', en: 'Twilight', ja: 'トワイライト' }, noteI18n: { zh: '克制梦幻', en: 'Muted dream', ja: '上品な幻想' } },
  { id: 'sakura_pink', label: '绯樱粉', shortLabel: '粉', color: '#ff87c2', note: '温柔亮色', labelI18n: { zh: '绯樱粉', en: 'Sakura', ja: '緋桜ピンク' }, noteI18n: { zh: '温柔亮色', en: 'Soft blush', ja: '柔らかな桃' } },
  { id: 'emerald', label: '深海碧', shortLabel: '碧', color: '#4de2ce', note: '幽蓝微光', labelI18n: { zh: '深海碧', en: 'Biolume', ja: '深海碧' }, noteI18n: { zh: '幽蓝微光', en: 'Teal shimmer', ja: '幽玄な微光' } },
  { id: 'xiaomi_orange', label: '流金砂', shortLabel: '金', color: '#e6b96a', note: '玄纸暖金', labelI18n: { zh: '流金砂', en: 'Warm Gold', ja: '流金砂' }, noteI18n: { zh: '玄纸暖金', en: 'Amber leaf', ja: '温かな金箔' } },
  { id: 'minimal_ink', label: '朱印红', shortLabel: '朱', color: '#c84630', note: '建筑点睛', labelI18n: { zh: '朱印红', en: 'Vermilion', ja: '朱印レッド' }, noteI18n: { zh: '建筑点睛', en: 'Editorial dot', ja: '建築の朱点' } },
];

export function accentPresetText(preset: AccentPresetDef, lang: string): { label: string; note: string } {
  if (lang === 'en-US') return { label: preset.labelI18n.en, note: preset.noteI18n.en };
  if (lang === 'ja-JP') return { label: preset.labelI18n.ja, note: preset.noteI18n.ja };
  return { label: preset.labelI18n.zh, note: preset.noteI18n.zh };
}

export const ACCENT_ALIASES: Record<string, AccentPreset> = {
  hyperblue: 'hyperblue',
  blue: 'hyperblue',
  '星轨青': 'hyperblue',
  '澎湃蓝': 'hyperblue',
  orange: 'xiaomi_orange',
  xiaomi_orange: 'xiaomi_orange',
  '小米橙': 'xiaomi_orange',
  '流金砂': 'xiaomi_orange',
  emerald: 'emerald',
  green: 'emerald',
  '翡翠绿': 'emerald',
  '深海碧': 'emerald',
  twilight: 'twilight_purple',
  twilight_purple: 'twilight_purple',
  purple: 'twilight_purple',
  '暮光紫': 'twilight_purple',
  sakura: 'sakura_pink',
  sakura_pink: 'sakura_pink',
  pink: 'sakura_pink',
  '樱花粉': 'sakura_pink',
  '绯樱粉': 'sakura_pink',
  ink: 'minimal_ink',
  minimal_ink: 'minimal_ink',
  '极简墨': 'minimal_ink',
  '朱印红': 'minimal_ink',
};

export function resolvePresetId(value: string | undefined | null): AccentPreset {
  if (!value) return 'hyperblue';
  return ACCENT_ALIASES[value] ?? 'hyperblue';
}

export function accentColorFor(preset: string | undefined | null, custom?: string | null): string {
  if (custom && /^#[0-9a-f]{6}$/i.test(custom)) return custom;
  const id = resolvePresetId(preset);
  return ACCENT_PRESETS.find((p) => p.id === id)?.color ?? ACCENT_PRESETS[0].color;
}

export function normalizeHex(value: string): string | null {
  const raw = value.trim();
  if (/^#[0-9a-f]{6}$/i.test(raw)) return raw.toLowerCase();
  if (/^#[0-9a-f]{3}$/i.test(raw)) {
    return `#${raw
      .slice(1)
      .split('')
      .map((c) => c + c)
      .join('')}`.toLowerCase();
  }
  const rgb = raw.match(/^rgba?\(\s*(\d{1,3})[\s,]+(\d{1,3})[\s,]+(\d{1,3})/i);
  if (rgb) {
    const parts = rgb.slice(1, 4).map((n) => Math.max(0, Math.min(255, Number(n))));
    return `#${parts.map((n) => n.toString(16).padStart(2, '0')).join('')}`;
  }
  return null;
}

export function hexToRgb(hex: string): [number, number, number] {
  const normalized = normalizeHex(hex) ?? '#72d6ff';
  return [
    parseInt(normalized.slice(1, 3), 16),
    parseInt(normalized.slice(3, 5), 16),
    parseInt(normalized.slice(5, 7), 16),
  ];
}

export function mixHex(hex: string, target: string, ratio: number): string {
  const a = hexToRgb(hex);
  const b = hexToRgb(target);
  const t = Math.max(0, Math.min(1, ratio));
  const out = a.map((v, i) => Math.round(v + (b[i] - v) * t));
  return `#${out.map((v) => v.toString(16).padStart(2, '0')).join('')}`;
}

function relativeLuminance(hex: string): number {
  const [r, g, b] = hexToRgb(hex).map((v) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

export interface AppliedTheme {
  theme: ThemeMode;
  accent: string;
}

export interface AppearanceEffects {
  glass_effect?: boolean;
  performance_mode?: string;
  cover_ambient?: boolean;
  lyrics_font_family?: string;
  lyrics_font_path?: string | null;
  lyrics_font_size?: number;
  ui_language?: string;
  custom_fps?: number;
  immersive_style?: string;
  theme_skin?: string;
}

const loadedFontFaces = new Map<string, string>();

export function applyLyricsFont(family?: string, path?: string | null): void {
  const root = document.documentElement;
  const safeFamily = (family ?? '').trim() || 'Microsoft YaHei UI';
  if (!path || path.startsWith('demo://')) {
    root.style.setProperty('--lyrics-font-family', `"${safeFamily.replace(/"/g, '')}", "Microsoft YaHei UI", sans-serif`);
    return;
  }
  const existing = loadedFontFaces.get(path);
  if (existing) {
    root.style.setProperty('--lyrics-font-family', `"${existing}", "${safeFamily.replace(/"/g, '')}", sans-serif`);
    return;
  }
  const fontAlias = `LinxiCustom_${Math.abs(path.split('').reduce((a, c) => ((a << 5) - a + c.charCodeAt(0)) | 0, 0))}`;
  const isTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
  if (!isTauri) {
    root.style.setProperty('--lyrics-font-family', `"${safeFamily.replace(/"/g, '')}", "Microsoft YaHei UI", sans-serif`);
    return;
  }
  void invoke<string>('fonts_read_base64', { path })
    .then(async (b64) => {
      if (!b64) return;
      const bin = atob(b64);
      const bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
      const face = new FontFace(fontAlias, bytes.buffer);
      await face.load();
      document.fonts.add(face);
      loadedFontFaces.set(path, fontAlias);
      root.style.setProperty('--lyrics-font-family', `"${fontAlias}", "${safeFamily.replace(/"/g, '')}", sans-serif`);
    })
    .catch(() => {
      root.style.setProperty('--lyrics-font-family', `"${safeFamily.replace(/"/g, '')}", "Microsoft YaHei UI", sans-serif`);
    });
}

export type PerfProfile = 'eco' | 'balanced' | 'smooth' | 'custom';

export function resolvePerfMode(value: string | undefined | null): PerfProfile {
  if (value === 'eco' || value === 'smooth' || value === 'custom') return value;
  return 'balanced';
}

export function clampCustomFps(value: number | undefined | null): number {
  const n = Number(value);
  if (!Number.isFinite(n)) return 120;
  return Math.max(15, Math.min(240, Math.round(n)));
}

export function perfTargetFps(
  value: string | undefined | null,
  surface: 'dock' | 'lyrics',
  customFps?: number | null,
): number {
  const mode = resolvePerfMode(value);
  if (mode === 'custom') {
    const fps = clampCustomFps(customFps);
    return surface === 'dock' ? Math.min(60, fps) : fps;
  }
  if (surface === 'dock') {
    if (mode === 'eco') return 8;
    if (mode === 'smooth') return 20;
    return 12;
  }
  if (mode === 'eco') return 18;
  if (mode === 'smooth') return 60;
  return 30;
}

/**
 * Applies the active full-world theme by writing CSS custom properties and data
 * attributes on <html>. Every surface, artwork plate, and SVG motif responds live.
 */
export function applyTheme(
  themeInput: string | undefined,
  presetInput: string | undefined,
  colorInput: string | undefined,
  effects?: AppearanceEffects,
): AppliedTheme {
  const theme: ThemeMode = themeInput === 'light' ? 'light' : 'dark';
  const presetId = resolvePresetId(presetInput);
  const skinMeta = getThemeSkinDef(effects?.theme_skin, theme);
  const resolvedSkin = skinMeta.id;
  const accent = normalizeHex(colorInput ?? '') ?? skinMeta.defaultAccent;
  const [r, g, b] = hexToRgb(accent);
  const root = document.documentElement;
  root.dataset.theme = theme;
  root.dataset.skin = resolvedSkin;
  root.dataset.motif = skinMeta.motif;
  root.dataset.design = 'world';
  root.dataset.accent = presetId;
  root.dataset.glass = effects?.glass_effect ? 'on' : 'off';
  root.dataset.perf = resolvePerfMode(effects?.performance_mode);
  root.dataset.ambient = effects?.cover_ambient ? 'on' : 'off';
  root.style.setProperty('--starline-a', skinMeta.waveA);
  root.style.setProperty('--starline-b', skinMeta.waveB);
  root.style.setProperty('--theme-art-url', `url("${skinMeta.artUrl}")`);
  if (effects?.lyrics_font_family || effects?.lyrics_font_path) {
    applyLyricsFont(effects.lyrics_font_family, effects.lyrics_font_path);
  }
  if (effects?.lyrics_font_size && Number.isFinite(effects.lyrics_font_size)) {
    root.style.setProperty('--lyrics-font-size', `${Math.max(16, Math.min(48, effects.lyrics_font_size))}px`);
  }
  if (effects?.ui_language === 'en-US' || effects?.ui_language === 'ja-JP' || effects?.ui_language === 'zh-CN') {
    root.lang = effects.ui_language;
  }
  root.style.setProperty('--accent', accent);
  root.style.setProperty('--accent-rgb', `${r} ${g} ${b}`);
  root.style.setProperty('--accent-hover', theme === 'dark' ? mixHex(accent, '#ffffff', 0.14) : mixHex(accent, '#000000', 0.1));
  root.style.setProperty('--accent-deep', mixHex(accent, '#000000', theme === 'dark' ? 0.28 : 0.2));
  root.style.setProperty('--accent-soft', mixHex(accent, theme === 'dark' ? skinMeta.panel : '#ffffff', 0.84));
  root.style.setProperty('--accent-softer', mixHex(accent, theme === 'dark' ? skinMeta.bg : '#ffffff', 0.92));
  root.style.setProperty('--accent-contrast', relativeLuminance(accent) > 0.42 ? '#07101f' : '#ffffff');
  root.style.setProperty('--accent-glow', `rgb(${r} ${g} ${b} / ${theme === 'dark' ? 0.36 : 0.22})`);
  root.style.colorScheme = theme;
  const meta = document.querySelector('meta[name="theme-color"]');
  if (meta) meta.setAttribute('content', skinMeta.bg);
  return { theme, accent };
}

export function createAccentGradient(accent: string, amount = 0.25): string {
  const a = mixHex(accent, '#ffffff', 0.12);
  const b = mixHex(accent, '#000000', amount + 0.1);
  return `linear-gradient(135deg, ${a}, ${mixHex(accent, '#ff8a5b', 0.18)} 44%, ${b})`;
}
