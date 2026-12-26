import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  plugins: [
    react({
      babel: {
        presets: [
          ['@babel/preset-react', { runtime: 'automatic' }],
          '@babel/preset-typescript',
        ],
      },
    }),
    {
      // plugin-react contributes an `esbuild` option itself; re-assert `false`
      // afterwards so no esbuild child process is needed during the build.
      name: 'sonora-disable-esbuild',
      enforce: 'pre',
      config: (_config, env) => (env.command === 'build' ? { esbuild: false } : undefined),
    },
  ],
  // The React plugin compiles TS/TSX through Babel. Disabling Vite's second
  // esbuild pass keeps builds self-contained in environments where spawning an
  // esbuild child process is restricted.
  esbuild: false,
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || '127.0.0.1',
    hmr: host
      ? {
          protocol: 'ws',
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ['**/src-tauri/**'],
    },
  },
  envPrefix: ['VITE_', 'TAURI_ENV_*'],
  build: {
    target: 'esnext',
    minify: false,
    cssMinify: false,
    sourcemap: Boolean(process.env.TAURI_ENV_DEBUG),
    rollupOptions: {
      output: {
        manualChunks: {
          'vendor-react': ['react', 'react-dom', 'zustand'],
          'vendor-icons': ['lucide-react'],
        },
      },
    },
  },
});
