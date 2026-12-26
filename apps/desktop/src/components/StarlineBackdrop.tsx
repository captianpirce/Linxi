import { memo } from 'react';
import { useAppStore } from '../store/useAppStore';
import { getThemeSkinDef, type ThemeMotif } from '../lib/theme';

const FOUR_POINT_STAR = 'M0 -8 L1.6 -1.6 L8 0 L1.6 1.6 L0 8 L-1.6 1.6 L-8 0 L-1.6 -1.6 Z';

function MotifOverlay({ motif }: { motif: ThemeMotif }) {
  if (motif === 'starline') {
    const stars: Array<[number, number, number, string, string]> = [
      [112, 84, 1.0, 'star-twinkle-a', 'var(--starline-a)'],
      [468, 78, 0.85, 'star-twinkle-c', 'var(--starline-b)'],
      [862, 66, 1.2, 'star-twinkle-b', 'var(--starline-a)'],
      [1288, 88, 1.1, 'star-twinkle-a', '#f4faff'],
      [1372, 262, 0.72, 'star-twinkle-b', 'var(--starline-a)'],
      [214, 382, 0.78, 'star-twinkle-c', 'var(--starline-b)'],
      [1326, 598, 0.8, 'star-twinkle-a', 'var(--starline-b)'],
    ];
    return (
      <svg className="starline-backdrop-svg" viewBox="0 0 1440 900" preserveAspectRatio="xMidYMid slice" fill="none">
        {stars.map(([x, y, s, cls, c], i) => (
          <g key={i} transform={`translate(${x} ${y}) scale(${s})`} className={cls}>
            <path d={FOUR_POINT_STAR} fill={c} opacity="0.88" />
          </g>
        ))}
      </svg>
    );
  }
  if (motif === 'sakura') {
    const stars: Array<[number, number, number, string, string]> = [
      [186, 132, 0.9, 'star-twinkle-a', '#ff87c2'],
      [962, 128, 1.15, 'star-twinkle-b', '#fff0f7'],
      [1274, 282, 0.85, 'star-twinkle-c', '#b996ff'],
      [342, 624, 0.75, 'star-twinkle-b', '#ff87c2'],
    ];
    return (
      <svg className="starline-backdrop-svg" viewBox="0 0 1440 900" preserveAspectRatio="xMidYMid slice" fill="none">
        {stars.map(([x, y, s, cls, c], i) => (
          <g key={i} transform={`translate(${x} ${y}) scale(${s})`} className={cls}>
            <path d={FOUR_POINT_STAR} fill={c} opacity="0.86" />
          </g>
        ))}
      </svg>
    );
  }
  if (motif === 'ink') {
    const flecks: Array<[number, number, number, string]> = [
      [212, 198, 1.8, 'star-twinkle-a'],
      [540, 260, 1.4, 'star-twinkle-b'],
      [884, 168, 1.9, 'star-twinkle-c'],
      [1218, 224, 1.7, 'star-twinkle-a'],
      [1096, 442, 1.5, 'star-twinkle-b'],
    ];
    return (
      <svg className="starline-backdrop-svg" viewBox="0 0 1440 900" preserveAspectRatio="xMidYMid slice" fill="none">
        {flecks.map(([x, y, r, cls], i) => (
          <circle key={i} cx={x} cy={y} r={r} fill="#e6b96a" className={cls} opacity="0.65" />
        ))}
      </svg>
    );
  }
  if (motif === 'abyss') {
    return (
      <svg className="starline-backdrop-svg" viewBox="0 0 1440 900" preserveAspectRatio="xMidYMid slice" fill="none">
        <circle cx="1104" cy="242" r="146" stroke="#4de2ce" strokeWidth="0.9" opacity="0.22" className="star-twinkle-a" />
        <circle cx="248" cy="642" r="192" stroke="#74b7ff" strokeWidth="0.8" opacity="0.18" className="star-twinkle-b" />
        <circle cx="980" cy="482" r="2.2" fill="#a6fff5" className="star-twinkle-c" />
        <circle cx="384" cy="218" r="2" fill="#74b7ff" className="star-twinkle-a" />
      </svg>
    );
  }
  if (motif === 'prism') {
    return (
      <svg className="starline-backdrop-svg" viewBox="0 0 1440 900" preserveAspectRatio="xMidYMid slice" fill="none">
        <circle cx="420" cy="148" r="3" fill="#3d6bff" className="star-twinkle-a" opacity="0.45" />
        <circle cx="964" cy="124" r="2.8" fill="#8e74ff" className="star-twinkle-b" opacity="0.45" />
        <circle cx="1012" cy="702" r="3" fill="#46b9e8" className="star-twinkle-c" opacity="0.45" />
      </svg>
    );
  }
  if (motif === 'vinyl') {
    return (
      <svg className="starline-backdrop-svg" viewBox="0 0 1440 900" preserveAspectRatio="xMidYMid slice" fill="none">
        <circle cx="1104" cy="482" r="220" stroke="#f0a44b" strokeWidth="0.85" strokeDasharray="12 10" opacity="0.2" />
        <circle cx="1104" cy="482" r="320" stroke="#c97b32" strokeWidth="0.7" opacity="0.14" />
        <circle cx="1104" cy="482" r="4" fill="#f5c982" className="star-twinkle-a" opacity="0.65" />
      </svg>
    );
  }
  if (motif === 'jade') {
    return (
      <svg className="starline-backdrop-svg" viewBox="0 0 1440 900" preserveAspectRatio="xMidYMid slice" fill="none">
        <circle cx="1120" cy="210" r="118" stroke="#1d8a6e" strokeWidth="0.85" opacity="0.14" className="star-twinkle-b" />
        <circle cx="290" cy="640" r="160" stroke="#5da892" strokeWidth="0.8" strokeDasharray="6 12" opacity="0.12" />
      </svg>
    );
  }
  // architect: crisp static Swiss precision ticks (calm, zero twinkle)
  return null;
}

/**
 * Full-world atmospheric canvas combining the active theme's bespoke vector
 * artwork plate with a lightweight motif-matched SVG twinkle/accent layer.
 * Zero RGB/LED strips; pauses automatically in eco mode or when minimized.
 */
export const StarlineBackdrop = memo(function StarlineBackdrop() {
  const skinId = useAppStore((s) => s.settings.appearance.theme_skin);
  const theme = useAppStore((s) => (s.settings.appearance.theme === 'light' ? 'light' : 'dark'));
  const skin = getThemeSkinDef(skinId, theme);
  return (
    <div className="starline-backdrop" aria-hidden="true">
      <div className="theme-art-canvas" />
      <MotifOverlay motif={skin.motif} />
    </div>
  );
});
