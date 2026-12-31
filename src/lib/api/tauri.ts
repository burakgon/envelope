// Envelope's own app: the shell asks the server of the Envelope account and hears what happens there
// (src-tauri/src/cloud.rs). Before it is the same cache as in a browser, so everything shows at once
// and without a network.

import { listen } from '@tauri-apps/api/event';
import { accountState, leaveBrowser, loadAnew, type Told } from '../../desktop/account';
import { NOT_TOLD } from '../../desktop/marks';
import { createCache, WAITS, type Ask } from './cache';
import type { Api, CloudApi } from './index';
import { invoke, run, shellApi } from './shell';
import type * as T from './types';
import { createCloudApi, type Request } from '../cloud/account';
import { forgetPerson, openDisk } from '../cloud/disk';
import { LARGEST } from '../cloud/files';
import { endingSession, isFailure, signedInAgain, type Failure } from '../cloud/http';
import { signedIn } from '../cloud/person';
import { t } from '../i18n';
import { dialogs } from '../stores/dialogs.svelte';
import { toasts } from '../stores/toasts.svelte';
import { fileSize } from '../utils/format';
import { mac } from '../utils/keys';

/** Commands whose answers have messages, by which addresses of pictures and files are kept apart. */
const WITH_MESSAGES = new Set(['thread', 'message', 'load_bodies']);
/** From this size on it is said how far an upload is. */
const LARGE = 1024 * 1024;

const cancelled = (): Failure => ({ kind: 'cancelled', message: t('cloud.cancelled') });

/** What went wrong between here and the server, in the person's language; what the engine there answered stays as it is. */
function inWords(e: unknown, command?: string): unknown {
  if (!isFailure(e) || !('unsent' in e)) return e;
  switch (e.kind) {
    case 'network':
      return { ...e, message: t('cloud.unreachable') };
    case 'unsure':
      return { ...e, message: t(command === 'send' ? 'cloud.unsureSent' : 'cloud.unsure') };
    case 'signedOut':
      return { ...e, message: t('cloud.signedOut') };
    case 'cancelled':
      return { ...e, message: t('cloud.cancelled') };
    case 'keyring':
      return { ...e, message: t(mac ? 'desktop.keychain' : 'desktop.keyring') };
    case 'tooLarge': {
      const { file } = e as { file?: string };
      return file ? { ...e, message: t('cloud.fileTooLarge', { name: file, size: fileSize(LARGEST) }) } : e;
    }
    default:
      return e;
  }
}

/** `own`: what the shell can do here; a phone's is another (phone.ts). */
export async function createTauriApi(own = shellApi): Promise<Api> {
  const { session } = await signedIn;
  const { server, online: reachedBefore } = await accountState();
  const person = session.user.id;

  const heard = new Set<(event: T.EngineEvent) => void>();
  const emit = (event: T.EngineEvent) => heard.forEach((cb) => cb(event));
  const onSettings = new Set<(key: string, value: unknown) => void>();
  const setting = (key: string, value: unknown) => onSettings.forEach((cb) => cb(key, value));

  // ----- whether the server is there -------------------------------------------------

  let online = reachedBefore;
  const onOnline = new Set<(online: boolean) => void>();
  function reached(now: boolean) {
    if (now === online) return;
    online = now;
    onOnline.forEach((cb) => cb(now));
  }

  // ----- commands ---------------------------------------------------------------------

  /** The arguments of what this window asks for and has no answer to yet. */
  const asked = new Set<Record<string, unknown>>();
  const ask: Ask = async <R>(command: string, args: Record<string, unknown> = {}, _low?: boolean, key?: string): Promise<R> => {
    // The cache asks for these again, with the key they had: they are not made twice. All others the
    // shell asks for until it knows what became of them.
    const known = WAITS.has(command) ? key : undefined;
    asked.add(args);
    try {
      for (;;) {
        try {
          return await run<R>(command, args, known);
        } catch (e) {
          if (!isFailure(e) || e.kind !== 'signedOut') throw inWords(e, command);
          const back = signedInAgain();
          if (WAITS.has(command)) {
            // The cache keeps these until then, also when this window is gone by that time.
            back.catch(() => {});
            throw inWords(e);
          }
          await back;
        }
      }
    } finally {
      asked.delete(args);
    }
  };

  // Without the disk the app works all the same, only not without a network.
  const disk = await openDisk(person, `1:${session.version}`).catch((e) => (console.warn('envelope: nothing is kept on this computer', e), null));
  const cache = createCache({
    ask,
    disk,
    emit,
    setting,
    online: () => online,
    onOnline: (cb) => void onOnline.add(cb),
    offline: () => ({ kind: 'network', message: t('cloud.needsNetwork') }),
    back: signedInAgain,
    refused: (change, e) => {
      toasts.error(t('cloud.changeRefused', { error: String((e as { message?: string })?.message ?? '') }));
      // What was written does not go with it.
      if (change.command === 'save_draft') void import('../stores/compose.svelte').then(({ compose }) => compose.giveBack(change.args.id, change.args.data));
    },
  });

  // Numbers of messages and files are used again, and people change: an address says which one is meant.
  const dates = new Map<number, number>();
  const attachmentDates = new Map<number, number>();
  const version = (date: number | undefined) => (date ? `${person}-${date}` : null);
  const versionIn = (date: number | undefined) => (date ? `?v=${version(date)}` : '');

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
  const shell = own(call);

  // ----- what the shell tells ------------------------------------------------------------

  /** Settings on their way from this window: what is heard of them it has said itself, and it may have gone on since. */
  const saying = new Map<string, number>();
  /** Files on their way to the server, and the toasts that say how far they are. */
  const sending = new Map<string, number>();

  function uploading({ path, done, size }: { path: string; done: number; size: number }) {
    const toast = sending.get(path);
    if (done >= size) {
      if (toast !== undefined) toasts.dismiss(toast);
      sending.delete(path);
      return;
    }
    const message = t('cloud.uploading', { name: path.split('/').at(-1)!, percent: Math.floor((done / size) * 100) });
    if (toast !== undefined) return toasts.update(toast, { message });
    // Every window hears of it; the one that sends it says so.
    const named = JSON.stringify(path);
    if (size < LARGE || ![...asked].some((args) => JSON.stringify(args).includes(named))) return;
    const cancel = { label: t('common.cancel'), run: () => void invoke('upload_cancel', { path }) };
    sending.set(path, toasts.show(message, { kind: 'progress', duration: 0, action: cancel }));
  }

  // All of them before anything is asked for: what happens from here on is heard.
  await Promise.all([
    listen<Told>('cloud', ({ payload: told }) => {
      if (told.type === 'hello') {
        reached(true);
        cache.connected(told.resumed);
      } else if (told.type === 'reset') cache.reset();
      else if (told.type === 'lost' || told.type === 'signedOut') cache.lost();
      else if (told.type === 'online') {
        if (!told.online) cache.lost();
        reached(told.online);
      }
    }),
    listen<T.EngineEvent>('engine', ({ payload }) => {
      cache.touched(payload);
      emit(payload);
    }),
    listen<{ key: string; value: unknown }>('setting', ({ payload: { key, value } }) => {
      if (saying.get(key)) return;
      cache.settingChanged(key, value);
      setting(key, value);
    }),
    listen<{ path: string; done: number; size: number }>('upload', ({ payload }) => uploading(payload)),
  ]);
  void accountState().then((now) => {
    reached(now.online);
    // Heard by the shell, but not by this window: what happened before is not known.
    if (now.live) cache.connected(false);
  });

  // ----- the account ------------------------------------------------------------------------

  const inBrowser: NonNullable<CloudApi['inBrowser']> = (page) => shell.openUrl(`${server}/?open=${page}`);
  const request: Request = <R>(path: string, { method, body }: { method?: string; body?: unknown } = {}) =>
    invoke<R>('account_request', { method: method ?? (body === undefined ? 'GET' : 'POST'), path, body: body ?? null }).catch(async (e) => {
      if (!isFailure(e) || e.kind !== 'signInAgain') throw inWords(e);
      // Never with the app's own session: the person goes on in the browser.
      await inBrowser('account');
      throw cancelled();
    });

  /** The person signs in with a provider on its page in the browser. */
  const connect: Api['addOAuthAccount'] = async (provider, loginHint, signal, mailbox) => {
    if (signal?.aborted) throw cancelled();
    const stop = () => void leaveBrowser();
    signal?.addEventListener('abort', stop);
    try {
      return await invoke<T.Account>('account_add_oauth', { provider, loginHint: loginHint ?? null, mailbox: mailbox ?? null });
    } catch (e) {
      throw inWords(e);
    } finally {
      signal?.removeEventListener('abort', stop);
    }
  };

  /** Asks before changes are thrown away that the server does not have yet. */
  async function nothingWaits() {
    const count = cache.waiting();
    if (!count) return;
    const sure = await dialogs.confirm({ title: t('desktop.waiting.title', { count }), message: t('desktop.waiting.text'), confirmLabel: t('desktop.waiting.goOn'), danger: true });
    if (!sure) throw cancelled();
  }

  /** Leaves nothing of the person on this computer. */
  async function leave(told = true) {
    await cache.clear(true);
    await forgetPerson(person).catch(() => {});
    sessionStorage.clear();
    if (!told) sessionStorage.setItem(NOT_TOLD, '1');
    await loadAnew();
  }

  const cloud = createCloudApi({
    request,
    known: () => session,
    online: () => online,
    onOnline: (cb) => {
      onOnline.add(cb);
      return () => onOnline.delete(cb);
    },
    waiting: cache.waiting,
    onWaiting: cache.onWaiting,
    agentsUrl: () => `${server}/mcp`,
    connect,
    // The app stays open while the browser is at a provider's page.
    returned: () => null,
    inBrowser,
    addSignIn: () => inBrowser('account'),
    canAddPasskey: () => false,
    addPasskey: async () => {
      await inBrowser('account');
      throw cancelled();
    },
    // On a computer the shell shows the notifications itself. A phone gets them while Envelope is closed.
    push:
      __TARGET__ === 'phone'
        ? { state: () => invoke('push_state'), enable: () => invoke('push_enable'), disable: () => invoke('push_disable') }
        : { state: async () => 'unsupported', enable: async () => {}, disable: async () => {} },
    signOut: async () => {
      await nothingWaits();
      await endingSession(async () => leave(await invoke<boolean>('account_sign_out')));
    },
    leaving: (work) =>
      endingSession(async () => {
        await work();
        await invoke('account_sign_out');
        await leave();
      }),
  });

  return {
    ...shell,
    cloud,
    info: async () => {
      const [info, now] = await Promise.all([invoke<Pick<T.AppInfo, 'version' | 'trayAvailable' | 'updatesItself'>>('app_info'), accountState()]);
      const { google, microsoft } = (now.session ?? session).connect;
      return { ...info, googleConfigured: google, microsoftConfigured: microsoft };
    },
    // Changes that wait are made by a window: a hidden one stays until they are.
    busy: () => shell.busy() + cache.waiting(),
    addOAuthAccount: connect,

    attachmentOpen: (id) => invoke('attachment_open', { id, version: version(attachmentDates.get(id)) }),
    attachmentUrl: (id) => `${shell.attachmentUrl(id)}${versionIn(attachmentDates.get(id))}`,
    inlineUrl: (message, cid) => `${shell.inlineUrl(message, cid)}${versionIn(dates.get(message))}`,

    setSetting: async (key, value) => {
      saying.set(key, (saying.get(key) ?? 0) + 1);
      try {
        // One of this computer, or the person's on every device.
        if (await invoke<boolean>('setting_here', { key, value })) cache.settingChanged(key, value);
        else await call('settings_set', { key, value });
      } finally {
        saying.set(key, saying.get(key)! - 1);
      }
    },
    onEvent: (cb) => {
      heard.add(cb);
      return () => heard.delete(cb);
    },
    windows: {
      ...shell.windows,
      onSetting: (cb) => {
        onSettings.add(cb);
        return () => onSettings.delete(cb);
      },
    },
    ai: {
      ...shell.ai,
      run: (task, onEvent) => {
        const { promise, cancel } = shell.ai.run(task, onEvent);
        const failed = (e: unknown) => {
          throw inWords(e);
        };
        return { promise: promise.catch(failed), cancel };
      },
    },
  };
}
