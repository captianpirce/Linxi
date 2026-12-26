import { useEffect, useRef, useState } from 'react';
import { ChevronRight, Settings2, Sparkles } from 'lucide-react';
import { useAppStore } from '../store/useAppStore';
import { useI18n } from '../lib/i18n';
import type { SettingsSection } from '../types';
import { cx } from '../lib/format';
import { NAV_ITEMS } from './settings/shared';
import { AppearanceSection } from './settings/AppearanceSection';
import { LyricsSettingsSection } from './settings/LyricsSettingsSection';
import { DspSection } from './settings/DspSection';
import { ScraperSection } from './settings/ScraperSection';
import { ProvidersSection } from './settings/ProvidersSection';
import { ScanSyncSection } from './settings/ScanSyncSection';
import { PlaybackSection } from './settings/PlaybackSection';

export { LYRICS_STYLES } from './settings/shared';

export function SettingsView() {
  const { t, tx } = useI18n();
  const route = useAppStore((state) => state.route);
  const gotoSection = useAppStore((state) => state.gotoSection);
  const runtime = useAppStore((state) => state.runtime);
  const navLabels: Record<SettingsSection, { label: string; sub: string }> = {
    appearance: { label: t.settingsNavAppearance, sub: t.settingsNavAppearanceSub },
    lyrics: { label: t.settingsNavLyrics, sub: t.settingsNavLyricsSub },
    dsp: { label: t.settingsNavDsp, sub: t.settingsNavDspSub },
    scraper: { label: tx('元数据刮削', 'Metadata Scraper', 'メタデータ取得'), sub: tx('QQ 音乐优先、网易云、写回', 'QQ Music, NetEase & write-back', 'QQ 音楽・NetEase・書戻し') },
    providers: { label: t.settingsNavProviders, sub: t.settingsNavProvidersSub },
    'scan-sync': { label: t.settingsNavScanSync, sub: t.settingsNavScanSyncSub },
    playback: { label: t.settingsNavPlayback, sub: t.settingsNavPlaybackSub },
  };
  const [active, setActive] = useState<SettingsSection>(route.name === 'settings' && route.section ? route.section : 'appearance');
  const scrolledFor = useRef<string | null>(null);
  const programmaticScrollUntilRef = useRef(0);
  const navListRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (route.name !== 'settings') return undefined;
    const section = route.section ?? 'appearance';
    setActive(section);
    if (route.section && scrolledFor.current !== section) {
      scrolledFor.current = section;
      programmaticScrollUntilRef.current = Date.now() + 650;
      const timer = window.setTimeout(() => {
        document.getElementById(`settings-${section}`)?.scrollIntoView({ behavior: 'smooth', block: 'start' });
      }, 90);
      return () => window.clearTimeout(timer);
    }
    return undefined;
  }, [route]);

  // Keep left settings nav highlighted in sync as the user scrolls the content area.
  useEffect(() => {
    const orderedIds = NAV_ITEMS.map((item) => item.id);
    const scroller = document.getElementById('app-content');
    let raf = 0;

    const computeActive = () => {
      raf = 0;
      if (Date.now() < programmaticScrollUntilRef.current) return;

      const scrollerRect = scroller?.getBoundingClientRect();
      const scrollTop = scroller ? scroller.scrollTop : window.scrollY;
      const clientHeight = scroller ? scroller.clientHeight : window.innerHeight;
      const scrollHeight = scroller ? scroller.scrollHeight : document.documentElement.scrollHeight;

      if (scrollHeight > clientHeight && scrollTop + clientHeight >= scrollHeight - 24) {
        setActive((prev) => (prev === 'playback' ? prev : 'playback'));
        return;
      }

      const topBase = scrollerRect ? scrollerRect.top : 0;
      const anchorY = topBase + Math.min(180, clientHeight * 0.28);
      let next: SettingsSection = orderedIds[0];
      for (const id of orderedIds) {
        const el = document.getElementById(`settings-${id}`);
        if (!el) continue;
        if (el.getBoundingClientRect().top <= anchorY) {
          next = id;
        }
      }
      setActive((prev) => (prev === next ? prev : next));
    };

    const schedule = () => {
      if (!raf) raf = window.requestAnimationFrame(computeActive);
    };

    const target: EventTarget = scroller ?? window;
    target.addEventListener('scroll', schedule, { passive: true });
    window.addEventListener('resize', schedule, { passive: true });
    raf = window.requestAnimationFrame(computeActive);

    return () => {
      if (raf) window.cancelAnimationFrame(raf);
      target.removeEventListener('scroll', schedule);
      window.removeEventListener('resize', schedule);
    };
  }, []);

  // Ensure the active nav item stays visible inside the sidebar list on shorter windows.
  useEffect(() => {
    const activeBtn = navListRef.current?.querySelector<HTMLElement>('.settings-nav-item.is-active');
    activeBtn?.scrollIntoView({ block: 'nearest' });
  }, [active]);

  const jump = (section: SettingsSection) => {
    setActive(section);
    scrolledFor.current = section;
    programmaticScrollUntilRef.current = Date.now() + 650;
    gotoSection(section);
    window.setTimeout(() => {
      document.getElementById(`settings-${section}`)?.scrollIntoView({ behavior: 'smooth', block: 'start' });
    }, 20);
  };

  return (
    <div className="settings-layout">
      <aside className="settings-nav" aria-label="设置分类">
        <div className="settings-nav-head">
          <p className="sonora-eyebrow">{t.settingsEyebrow}</p>
          <h2>{t.settingsTitle}</h2>
          <p>{t.pageSettingsSub}</p>
        </div>
        <div className="settings-nav-list" ref={navListRef}>
          {NAV_ITEMS.map((item) => {
            const Icon = item.icon;
            return (
              <button
                key={item.id}
                type="button"
                className={cx('settings-nav-item', active === item.id && 'is-active')}
                onClick={() => jump(item.id)}
                aria-current={active === item.id ? 'true' : undefined}
              >
                <span className="settings-nav-icon"><Icon size={18} /></span>
                <span className="min-w-0 text-left">
                  <strong>{navLabels[item.id]?.label ?? item.label}</strong>
                  <small>{navLabels[item.id]?.sub ?? item.sub}</small>
                </span>
                <ChevronRight size={15} className="ml-auto shrink-0 opacity-40" />
              </button>
            );
          })}
        </div>
        <div className="settings-nav-foot">
          <span className={cx('status-dot', runtime === 'demo' ? 'is-orange' : 'is-green')} />
          <div>
            <strong>{runtime === 'demo' ? '浏览器演示模式' : '聆汐 · Linxi'}</strong>
            <p>{runtime === 'demo' ? tx('内置示例库，不连接真实服务', 'Built-in demo library', 'デモライブラリ') : tx('由 Tauri 与 Rust 原生内核驱动', 'Powered by Tauri & Rust Audio Core', 'Tauri + Rust コア駆動')}</p>
          </div>
        </div>
      </aside>

      <div className="settings-content">
        <div className="settings-page-head">
          <div>
            <p className="sonora-eyebrow">PREFERENCES</p>
            <h2>{t.settingsHeadTitle}</h2>
            <p>{t.settingsHeadSub}</p>
          </div>
          {runtime === 'demo' && <span className="settings-demo-badge"><Sparkles size={14} /> 演示适配器</span>}
        </div>
        <AppearanceSection />
        <LyricsSettingsSection />
        <DspSection />
        <ScraperSection />
        <ProvidersSection />
        <ScanSyncSection />
        <PlaybackSection />
        <footer className="settings-footer-note">
          <span>聆汐 · Linxi</span>
          <span>{t.settingsFooterRight}</span>
        </footer>
      </div>
    </div>
  );
}
