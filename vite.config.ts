import { readFileSync } from 'node:fs';
import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { pwa } from './vite.pwa.ts';
import { web } from './vite.web.ts';

// Tauri expects a fixed dev server port.
export default defineConfig(({ mode }) => ({
  plugins: [svelte(), ...(mode === 'web' ? [web()] : []), pwa(mode)],
  clearScreen: false,
  define: {
    // What the interface is built for: the desktop app, Envelope Cloud's web app, or the demo.
    __TARGET__: JSON.stringify(mode === 'demo' || mode === 'web' ? mode : 'desktop'),
    __VERSION__: JSON.stringify(JSON.parse(readFileSync(new URL('./package.json', import.meta.url), 'utf8')).version),
  },
  server: {
    port: 1420,
    strictPort: true,
    host: '127.0.0.1',
    watch: { ignored: ['**/src-tauri/**', '**/crates/**', '**/target/**'] },
  },
  envPrefix: ['VITE_', 'TAURI_ENV_'],
  build: {
    // WebKitGTK 2.4x is roughly Safari 16+.
    target: 'safari16',
    minify: true,
    sourcemap: false,
    chunkSizeWarningLimit: 2000,
  },
}));
