import { Channel, invoke as call } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { open as openDialog, save as saveDialog } from '@tauri-apps/plugin-dialog';
import { createEngineApi, type Call } from './engine';
import type { Api, Asked } from './index';
import type * as T from './types';
import { t } from '../i18n';
import { mac } from '../utils/keys';

/** Calls not answered yet: the main window is not let go of while one is under way. */
let calls = 0;

export function invoke<T>(...args: Parameters<typeof call>): Promise<T> {
  calls++;
  return call<T>(...args).finally(() => calls--);
}

/**
 * A command of the engine on the server (crates/envelope-api). Quick ones run in the order they are asked.
 * `key`: what the server knows a change by, for who may ask for it again.
 */
export function run<T>(command: string, args?: Record<string, unknown>, key?: string): Promise<T> {
  return invoke('call', { command, args: JSON.stringify(args ?? {}), key });
}

/** `target`: only what is meant for this window, by its label. */
export function subscribe<P>(event: string, cb: (payload: P) => void, target?: string): () => void {
  let unlisten: (() => void) | null = null;
  let cancelled = false;
  listen<P>(event, (e) => cb(e.payload), target ? { target } : undefined).then((u) => {
    if (cancelled) u();
    else unlisten = u;
  });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

/** What the desktop app adds to these (`tauri.ts`). */
export type Shell = Omit<Api, 'cloud' | 'info' | 'addOAuthAccount' | 'attachmentOpen' | 'setSetting' | 'onEvent'>;

/** The windows and files of this computer, and the engine's commands over `command`. `files`: where the shell shows them. */
export function shellApi(command: Call, files = 'att://localhost'): Shell {
  const win = getCurrentWindow();
  const openUrl = (url: string) => invoke<void>('open_url', { url });
  const engine = createEngineApi(command, openUrl);
  return {
    ...engine,
    isDemo: false,
    platform: 'desktop',
    windowed: true,
    ready: () => invoke('app_ready'),
    updates: {
      find: (look) => invoke('newer_release', { look }),
      onFound: (cb) => subscribe<T.Release | null>('newer-release', cb),
      install: (asked) => invoke('release_install', { asked }),
      onProgress: (cb) => subscribe<number>('update-progress', cb),
      restart: (view) => invoke('restart', { view }),
      onRestartAsked: (cb) => subscribe<null>('restart-asked', () => cb()),
    },
    busy: () => calls,
    main: {
      restored: () => invoke('main_restored'),
      onRelease: (cb) => subscribe<number>('release', cb),
      release: (ask, view) => invoke('main_release', { ask, view }),
    },
    autostart: {
      get: () => invoke('autostart_get'),
      set: (enabled) => invoke('autostart_set', { enabled }),
    },
    mailLinks: mac ? { get: () => invoke('mail_links_get'), take: () => invoke('mail_links_take') } : null,

    accountsElsewhere: () => invoke('accounts_elsewhere'),
    stashFile: (filename, data) => invoke('stash_file', { filename, data: Array.from(data) }),
    pickFiles: async (title) => {
      const r = await openDialog({ multiple: true, directory: false, title: title ?? t('composer.attachFiles') });
      if (!r) return [];
      return Array.isArray(r) ? r : [r];
    },
    pickSavePath: async (filename) => (await saveDialog({ defaultPath: filename })) ?? null,
    pickFolder: async (title) => {
      const r = await openDialog({ directory: true, multiple: false, title });
      return typeof r === 'string' ? r : null;
    },
    pickFile: async (title, filters) => {
      const r = await openDialog({ directory: false, multiple: false, title, filters });
      return typeof r === 'string' ? r : null;
    },
    revealPath: (path) => invoke('reveal_path', { path }),
    attachmentUrl: (id) => `${files}/file/${id}`,
    inlineUrl: (messageId, cid) => `${files}/inline/${messageId}/${encodeURIComponent(cid)}`,
    sentUrl: (path) => path.replace(/^upload:([^/]+)\/(.*)$/, (_, id, name) => `${files}/sent/${id}/${encodeURIComponent(name)}`),

    setDecorations: (native) => invoke('set_decorations', { native }),
    setNativeStrings: (strings) => invoke('set_native_strings', { strings }),
    openUrl,

    onMailto: (cb) => subscribe<string>('mailto', cb),
    onWebcal: (cb) => subscribe<string>('webcal', cb),
    onOpenFile: (cb) => subscribe<string>('open-file', cb),
    onShare: (cb) => subscribe<T.Shared>('share', cb),
    onOpenThread: (cb) => subscribe<number | null>('open-thread', cb),
    onOpenTask: (cb) => subscribe<number>('open-task', cb),
    onOpenEvent: (cb) => subscribe<{ id: number; start: number }>('open-event', cb),
    onAsked: (cb) => subscribe<Asked>('asked', cb, win.label),

    window: {
      minimize: () => win.minimize(),
      toggleMaximize: () => win.toggleMaximize(),
      close: () => win.close(),
      isMaximized: () => (mac ? win.isFullscreen() : win.isMaximized()),
      onResized: (cb) => {
        let un: (() => void) | null = null;
        win.onResized(() => cb()).then((u) => (un = u));
        return () => un?.();
      },
      setTitle: (title) => win.setTitle(title),
      setTheme: async (theme) => {
        if (mac) await win.setTheme(theme === 'system' ? null : theme);
      },
      setZoom: (level) => getCurrentWebview().setZoom(level),
      onCloseRequested: (cb) => {
        let un: (() => void) | null = null;
        let cancelled = false;
        // The window closes once the promise is done (Tauri destroys it then).
        win.onCloseRequested(() => cb()).then((u) => (cancelled ? u() : (un = u)));
        return () => {
          cancelled = true;
          un?.();
        };
      },
    },

    windows: {
      open: (kind, id, title) => invoke('window_open', { kind, id, title }),
      focus: (kind, id) => invoke('window_focus', { kind, id }),
      handOver: (toast) => invoke('window_hand_over', { toast }),
      onHandOver: (cb) => subscribe<T.HandOver>('hand-over', cb),
      onSetting: (cb) => subscribe<{ key: string; value: unknown }>('setting', (p) => cb(p.key, p.value)),
    },

    files: {
      ...engine.files,
      openPart: (path, partId, filename) => invoke('file_part_open', { path, partId, filename }),
    },
    ai: {
      ...engine.ai,
      run: (task, onEvent) => {
        const runId = `run-${Date.now()}-${Math.random().toString(36).slice(2)}`;
        const channel = new Channel<T.AiEvent>();
        channel.onmessage = (e) => onEvent?.(e);
        const promise = invoke<string>('ai_run', { runId, task, onEvent: channel });
        return { promise, cancel: () => void invoke('ai_cancel', { runId }) };
      },
    },
  };
}
