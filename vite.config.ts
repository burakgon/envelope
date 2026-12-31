import { readFileSync } from 'node:fs';
import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { pwa } from './vite.pwa.ts';
import { web } from './vite.web.ts';

/** What the interface is built for: Envelope Cloud's web app, the demo, the app of a phone or that of a computer. */
function target(mode: string): 'web' | 'demo' | 'phone' | 'desktop' {
  if (mode === 'web' || mode === 'demo') return mode;
  // The app of a phone with the mailbox of the demo, to look at it.
  if (process.env.ENVELOPE_SAMPLE) return 'demo';
  return ['ios', 'android'].includes(process.env.TAURI_ENV_PLATFORM ?? '') ? 'phone' : 'desktop';
}

// Tauri expects a fixed dev server port.
export default defineConfig(({ mode }) => ({
  plugins: [svelte(), ...(mode === 'web' ? [web()] : []), pwa(mode)],
  clearScreen: false,
  define: {
    __TARGET__: JSON.stringify(target(mode)),
    __SHELL__: JSON.stringify(['desktop', 'phone'].includes(target(mode))),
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
