import React from 'react';
import ReactDOM from 'react-dom/client';

const container = document.getElementById('root');

if (!container) {
  throw new Error('Linxi: #root container is missing');
}

class RootErrorBoundary extends React.Component<
  { children: React.ReactNode; label: string },
  { error: Error | null }
> {
  state: { error: Error | null } = { error: null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error, info: React.ErrorInfo) {
    console.error(`[Linxi ${this.props.label}] uncaught render error:`, error, info.componentStack);
  }

  render() {
    if (!this.state.error) return this.props.children;
    return (
      <div style={{ padding: 24, fontFamily: 'system-ui, sans-serif', color: '#151b25', background: '#f6f9fd', minHeight: '100vh' }}>
        <h2 style={{ fontSize: 16, fontWeight: 700, marginBottom: 8 }}>聆汐 · Linxi ({this.props.label}) 遇到渲染异常</h2>
        <pre style={{ fontSize: 12, padding: 12, borderRadius: 12, background: '#eef2f8', overflow: 'auto', marginBottom: 14 }}>
          {this.state.error.message}
        </pre>
        <button
          type="button"
          onClick={() => window.location.reload()}
          style={{ padding: '8px 16px', borderRadius: 999, border: 'none', background: '#0d84ff', color: '#fff', cursor: 'pointer', fontSize: 13 }}
        >
          重新加载界面
        </button>
      </div>
    );
  }
}

const root = ReactDOM.createRoot(container);

function detectLyricsModeSync(): 'lyrics' | 'unlock' | null {
  if (typeof window === 'undefined') return null;
  const hash = window.location.hash;
  if (hash.startsWith('#/lyrics-unlock')) return 'unlock';
  if (hash === '#/lyrics' || hash.startsWith('#/lyrics?') || hash === '#/lyrics/') return 'lyrics';
  return null;
}

async function detectLyricsModeFast(): Promise<'lyrics' | 'unlock' | null> {
  const fromHash = detectLyricsModeSync();
  if (fromHash) return fromHash;
  if (typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
    try {
      const { getCurrentWindow } = await import('@tauri-apps/api/window');
      const label = getCurrentWindow().label.toLowerCase();
      if (label.includes('unlock')) return 'unlock';
      if (label.includes('lyrics') || label.includes('desktop-lyric')) return 'lyrics';
    } catch {
      return null;
    }
  }
  return null;
}

async function bootstrap() {
  const lyricsMode = await detectLyricsModeFast();
  if (lyricsMode) {
    document.documentElement.classList.add('lyrics-document');
    const { LyricsWindowApp } = await import('./components/LyricsWindow');
    root.render(
      <RootErrorBoundary label="桌面歌词">
        <LyricsWindowApp mode={lyricsMode} />
      </RootErrorBoundary>,
    );
  } else {
    const { default: App } = await import('./App');
    root.render(
      <React.StrictMode>
        <RootErrorBoundary label="主界面">
          <App />
        </RootErrorBoundary>
      </React.StrictMode>,
    );
  }
}

// If the hash changes from the main window to a lyrics preview while already open,
// reload so the independent lyrics runtime takes over cleanly.
window.addEventListener('hashchange', () => {
  const mode = detectLyricsModeSync();
  if (mode && !document.documentElement.classList.contains('lyrics-document')) {
    window.location.reload();
  }
});

void bootstrap();
