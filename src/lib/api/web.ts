// Envelope in a browser, with the engine on a server (docs/CLOUD.md): commands over HTTP with a
// cache before them, events as they happen, and the browser's own files, windows and links.

import { createEngineApi } from './engine';
import { createCache } from './cache';
import type { Api } from './index';
import type * as T from './types';
import { t } from '../i18n';
import { toasts } from '../stores/toasts.svelte';
import { createCloudApi } from '../cloud/account';
import { createCalls } from '../cloud/calls';
import { beforeLeaving, confirmed } from '../cloud/confirm';
import { openDisk } from '../cloud/disk';
import { chooseFiles, download, upload } from '../cloud/files';
import { asPerson, endingSession, json, lines, reach, send, signedInAgain, unreachable } from '../cloud/http';
import { makePasskey, passkeysWork } from '../cloud/passkeys';
import { forgetHere, keepsHere, setKeepsHere, signedIn, tellWorker, windows as others } from '../cloud/person';
import { connectEnded, connectMailbox, signInBehind, takeReturned } from '../cloud/provider';
import { Stream } from '../cloud/stream';
import { disablePush, dropPush, enablePush, pushState } from '../push';

/** What the windows of Envelope in this browser tell each other. */
type Word = { type: 'setting'; key: string; value: unknown };

/** Commands whose answers have messages, by which addresses of pictures and files are kept apart. */
const WITH_MESSAGES = new Set(['thread', 'message', 'load_bodies']);

function parsed(address: string): URL | null {
  try {
    return new URL(address);
  } catch {
    return null;
  }
}

export async function createWebApi(): Promise<Api> {
  const { session, own } = await signedIn;
  const person = session.user.id;
  asPerson(person);

  const heard = new Set<(event: T.EngineEvent) => void>();
  const emit = (event: T.EngineEvent) => heard.forEach((cb) => cb(event));
  const onSettings = new Set<(key: string, value: unknown) => void>();
  const setting = (key: string, value: unknown) => onSettings.forEach((cb) => cb(key, value));

  const calls = createCalls((file) => download(`/api/files/${file}`));
  // Without the disk (a private window, no room) the app works all the same, only not without a network.
  const disk = own ? await openDisk(person, `1:${session.version}`).catch((e) => (console.warn('envelope: nothing is kept on this device', e), null)) : null;
  setKeepsHere(!!disk);
  const cache = createCache({
    ask: calls.ask,
    disk,
    emit,
    setting,
    online: () => reach.online,
    onOnline: (cb) => void reach.on(cb),
    offline: () => ({ kind: 'network', message: t('cloud.needsNetwork') }),
    back: signedInAgain,
    refused: (change, e) => {
      toasts.error(t('cloud.changeRefused', { error: String((e as { message?: string })?.message ?? '') }));
      // What was written does not go with it.
      if (change.command === 'save_draft') void import('../stores/compose.svelte').then(({ compose }) => compose.giveBack(change.args.id, change.args.data));
    },
    ahead: () => !(navigator as { connection?: { saveData?: boolean } }).connection?.saveData,
  });

  // ----- pictures and files by address -----------------------------------------------

  const dates = new Map<number, number>();
  const attachmentDates = new Map<number, number>();
  /** Kept by the browser for good, or not at all: ids are used again, and people change. */
  const version = (date: number | undefined) => (!own ? '?keep=0' : date ? `?v=${person}-${date}` : '');

  const call = async <R>(command: string, args?: Record<string, unknown>): Promise<R> => {
    const answer = await cache.call<R>(command, args);
    if (WITH_MESSAGES.has(command)) {
      const messages = Array.isArray(answer) ? (answer as T.MessageView[]) : (answer as T.ThreadDetail).messages;
      for (const m of messages) {
        dates.set(m.id, m.date);
        for (const a of m.attachments) attachmentDates.set(a.id, m.date);
      }
    }
    return answer;
  };

  // ----- windows ------------------------------------------------------------------------

  const words = new BroadcastChannel(`envelope-${person}`);
  words.onmessage = ({ data }: MessageEvent<Word>) => {
    if (data.type !== 'setting') return;
    cache.settingChanged(data.key, data.value);
    setting(data.key, data.value);
  };

  const opened = new Map<string, Window>();
  const origin = location.origin;

  // ----- events ---------------------------------------------------------------------------

  const stream = new Stream(
    {
      hello: (hello) => cache.connected(!!hello.resumed),
      engine: (event) => {
        cache.touched(event);
        emit(event);
      },
      setting: async ({ key, value, from }) => {
        // Set in this browser: its windows told each other, and may have gone on from there.
        if (from === session.device) return;
        // A large one (a signature with a picture) is only named.
        if (value === undefined) value = (await calls.ask<Record<string, unknown>>('settings_get').catch(() => null))?.[key];
        if (value === undefined) return;
        cache.settingChanged(key, value);
        setting(key, value);
      },
      connect: connectEnded,
      reset: () => cache.reset(),
      lost: () => cache.lost(),
      signedOut: signedInAgain,
    },
    null,
  );
  stream.start();

  // ----- leaving -----------------------------------------------------------------------------

  // What is still sent as the page goes outlives it; first of its listeners, so before what they save.
  window.addEventListener('pagehide', () => calls.leaving(true));
  window.addEventListener('pageshow', () => calls.leaving(false));
  window.addEventListener('beforeunload', (e) => {
    calls.mayLeave();
    // Kept on the disk, changes that wait survive this page; in its memory they do not. Nor does what
    // is not answered yet and cannot wait: a message on its way to the server.
    if (calls.open() || (cache.waiting() && !keepsHere())) e.preventDefault();
  });

  /** Leaves nothing of the person in this browser, and tells its other windows. */
  async function leave() {
    stream.stop();
    tellWorker(null);
    await dropPush().catch(() => {});
    await cache.clear(true);
    await forgetHere(person);
    sessionStorage.clear();
    others?.postMessage({ type: 'signed-out', person });
    location.replace('/');
  }

  /** Before this tab goes to a provider's page: what is being written is saved. */
  const saved = async () => (await import('../stores/compose.svelte')).compose.closeAll();
  beforeLeaving(saved);
  const connect: Api['addOAuthAccount'] = (provider, hint, signal, mailbox) =>
    connectMailbox(provider, hint ?? null, { signal, mailbox, leaving: saved, accounts: () => calls.ask<T.Account[]>('accounts') });

  const openUrl: Api['openUrl'] = async (address) => {
    // Addresses come from strangers' mail: only what a link may be, and nothing of ours.
    const url = parsed(address);
    if (!url || url.hostname === location.hostname) throw { kind: 'invalid', message: t('cloud.linkRefused') };
    if (url.protocol === 'http:' || url.protocol === 'https:') window.open(url.href, '_blank', 'noopener,noreferrer');
    else if (url.protocol === 'mailto:' || url.protocol === 'tel:') location.href = url.href;
    else throw { kind: 'invalid', message: t('cloud.linkRefused') };
  };

  const engine = createEngineApi(call, openUrl);
  /** Files sent before, by their path: asked about again right after. */
  const sent = new Map<string, T.FileInfo>();
  const put = async (name: string, data: Blob) => {
    const file = await upload(name, data);
    sent.set(file.path, file);
    return file;
  };
  const pick = async (multiple: boolean, accept?: string): Promise<string[]> => {
    const paths: string[] = [];
    for (const file of await chooseFiles(multiple, accept)) {
      try {
        paths.push((await put(file.name, file)).path);
      } catch (e) {
        // One too large, or given up: the others still go.
        if ((e as { kind?: string }).kind !== 'cancelled') toasts.error((e as Error).message);
      }
    }
    return paths;
  };

  return {
    ...engine,
    isDemo: false,
    platform: 'web',
    windowed: false,
    cloud: createCloudApi({
      request: (path, options) => confirmed(() => json(path, options)),
      known: () => session,
      online: () => reach.online,
      onOnline: (cb) => reach.on(cb),
      waiting: cache.waiting,
      onWaiting: cache.onWaiting,
      agentsUrl: () => `${origin}/mcp`,
      connect,
      returned: takeReturned,
      addSignIn: async (provider, signal) => {
        // A page cannot ask for it.
        await confirmed(() => json('/api/session/fresh'));
        const ways = async () => (await json<T.CloudIdentity[]>('/api/identities')).map((way) => way.id);
        // Not waited for: the window has to open in the click.
        const before = ways();
        before.catch(() => {});
        const look = async () => {
          const had = await before;
          return (await ways()).some((id) => !had.includes(id));
        };
        return signInBehind(provider, { add: true, signal, leaving: saved, look });
      },
      canAddPasskey: passkeysWork,
      addPasskey: async (name) => {
        const { id, options } = await confirmed(() => json<{ id: string; options: { publicKey: Record<string, unknown> } }>('/api/passkeys/add/start', { body: { name: name || null } }));
        return json<T.Passkey>('/api/passkeys/add/finish', { body: { id, credential: await makePasskey(options) } });
      },
      push: { state: pushState, enable: () => enablePush(person, session.device), disable: disablePush },
      signOut: () =>
        endingSession(async () => {
          await json('/api/session/sign-out', { method: 'POST', body: {} }).catch((e) => {
            // Signed out already, or somebody else is signed in by now.
            if (e.kind !== 'signedOut') throw e;
          });
          await leave();
        }),
      leaving: (work) =>
        endingSession(async () => {
          await work();
          await leave();
        }),
    }),
    ready: async () => [],
    info: async () => {
      // This page may have been open since before the server offered them.
      const { connect } = await json<T.CloudSession>('/api/session').catch(() => session);
      return { version: session.version, googleConfigured: connect.google, microsoftConfigured: connect.microsoft, trayAvailable: false };
    },
    updates: {
      find: async () => null,
      onFound: () => () => {},
      install: () => Promise.reject(new Error('the browser has the newest one')),
      onProgress: () => () => {},
      restart: async () => location.reload(),
      onRestartAsked: () => () => {},
    },
    busy: calls.busy,
    main: { restored: async () => null, onRelease: () => () => {}, release: async () => false },
    autostart: { get: async () => false, set: async () => {} },
    mailLinks: null,
    addOAuthAccount: connect,
    accountsElsewhere: async () => [],

    fileInfo: async (paths) => {
      const known = paths.map((path) => sent.get(path));
      return known.every((f) => !!f) ? known : engine.fileInfo(paths);
    },
    stashFile: (name, data) => put(name, new Blob([data as Uint8Array<ArrayBuffer>])),
    pickFiles: () => pick(true),
    pickFile: async (_, filters) => (await pick(false, filters.flatMap((f) => f.extensions).map((x) => `.${x}`).join(',')))[0] ?? null,
    // The browser asks where to save, or knows; several files come as one archive.
    pickSavePath: async (filename) => `download:${filename}`,
    pickFolder: async () => 'download:',
    // Out of reach, the new tab would show whatever stands before the server.
    attachmentOpen: async (id) => {
      if (!reach.online) throw unreachable(true);
      window.open(`/api/attachments/${id}${version(attachmentDates.get(id))}`, '_blank', 'noopener,noreferrer');
    },
    attachmentSave: async (id) => {
      if (!reach.online) throw unreachable(true);
      download(`/api/attachments/${id}?download=1`);
    },
    revealPath: async () => {},
    attachmentUrl: (id) => `/api/attachments/${id}${version(attachmentDates.get(id))}`,
    inlineUrl: (message, cid) => `/api/inline/${message}/${encodeURIComponent(cid)}${version(dates.get(message))}`,
    sentUrl: () => '',

    setSetting: async (key, value) => {
      await call('settings_set', { key, value });
      words.postMessage({ type: 'setting', key, value } satisfies Word);
    },
    setDecorations: async () => {},
    setNativeStrings: async () => {},
    openUrl,

    onEvent: (cb) => {
      heard.add(cb);
      return () => heard.delete(cb);
    },
    // What a browser is asked to open comes in the address (`src/lib/utils/launch.ts`).
    onMailto: () => () => {},
    onWebcal: () => () => {},
    onOpenFile: () => () => {},
    onShare: () => () => {},
    onOpenThread: () => () => {},
    onOpenTask: () => () => {},
    onOpenEvent: () => () => {},
    onAsked: () => () => {},

    window: {
      minimize: async () => {},
      toggleMaximize: async () => {},
      close: async () => {
        window.close();
        // A tab the person opened stays: it shows Envelope then.
        setTimeout(() => location.replace('/'), 150);
      },
      isMaximized: async () => false,
      onResized: (cb) => {
        window.addEventListener('resize', cb);
        return () => window.removeEventListener('resize', cb);
      },
      setTitle: async (title) => void (document.title = title),
      setTheme: async () => {},
      // The browser has its own zoom.
      setZoom: async () => {},
      onCloseRequested: (cb) => {
        const run = () => void cb();
        window.addEventListener('pagehide', run);
        return () => window.removeEventListener('pagehide', run);
      },
    },

    windows: {
      open: async (kind, id) => {
        const size = kind === 'compose' ? 'width=760,height=700' : 'width=920,height=840';
        const name = id == null ? '_blank' : `envelope-${kind}-${id}`;
        const win = window.open(`/?window=${kind}${id == null ? '' : `&id=${id}`}`, name, `popup,${size}`);
        if (!win) throw { kind: 'invalid', message: t('cloud.popupBlocked') };
        if (id != null) opened.set(name, win);
      },
      focus: async (kind, id) => {
        const win = opened.get(`envelope-${kind}-${id}`);
        if (!win || win.closed) return false;
        win.focus();
        return true;
      },
      handOver: async (toast) => {
        const main = window.opener as Window | null;
        if (!main || main.closed || main.document.visibilityState !== 'visible') return false;
        main.postMessage({ type: 'envelope-hand-over', toast }, origin);
        return true;
      },
      onHandOver: (cb) => {
        const listen = (e: MessageEvent) => {
          if (e.origin === origin && e.data?.type === 'envelope-hand-over') cb(e.data.toast);
        };
        window.addEventListener('message', listen);
        return () => window.removeEventListener('message', listen);
      },
      onSetting: (cb) => {
        onSettings.add(cb);
        return () => onSettings.delete(cb);
      },
    },

    files: {
      ...engine.files,
      openPart: (path, partId, filename) => call('file_part_save', { path, partId, target: `download:${filename}` }),
    },
    ai: {
      ...engine.ai,
      run: (task, onEvent) => {
        const abort = new AbortController();
        const run = async (): Promise<string> => {
          const res = await send('/api/ai/run', { body: { task }, signal: abort.signal });
          for await (const line of lines(res)) {
            if (!line.trim()) continue;
            const said = JSON.parse(line);
            if (said.event) onEvent?.(said.event);
            else if (said.err) throw said.err;
            else if ('ok' in said) return said.ok;
          }
          throw unreachable();
        };
        const promise = run().catch((e) => {
          throw abort.signal.aborted ? { kind: 'cancelled', message: t('cloud.cancelled') } : e;
        });
        return { promise, cancel: () => abort.abort() };
      },
    },
  };
}
