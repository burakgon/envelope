// Google's and Microsoft's pages: signing in to Envelope while the app stays open, and connecting a
// mailbox.
//
// On a computer they open in a window of their own. Nothing is concluded from that window being
// `closed`: a page with a Cross-Origin-Opener-Policy, as providers have them, is cut off from us, and
// then it says so while the person is still typing. The page of ours that they come back to says how it
// went; should that word be lost, the server is asked when the person is back here.
//
// Where windows do not work well (a phone shows them in another tab, an installed app in a sheet that
// cannot reach it, pop-ups may be blocked) this very tab goes to the provider and comes back, and the
// app that starts then finds out how it went (`returned`).

import type { Account, ApiError, OAuthProvider, ReturnedMailbox, SharedMailbox } from '../api/types';
import { t } from '../i18n';
import { json } from './http';
import { isOwn } from './person';

/** The channel on which the page that a sign-in comes back to says so (`src/web/main.ts`); its window's name, too. */
export const SIGN_IN = 'envelope-sign-in';
/** The same for a mailbox (`/connect/callback`, a page of the server). */
const CONNECT = 'envelope-connect';

/** In this tab's storage: what it went to a provider for, and what the page it came back to says of it. */
const AWAY = 'envelope.connect';
const BACK = 'envelope.connected';

/** What the shell does for a provider's page. */
export interface Errand {
  /** Ends the waiting. */
  signal?: AbortSignal;
  /** This page is about to go: what is being written is saved first. */
  leaving(): Promise<void>;
  /** It must not go, as that would be lost: only a window will do. */
  stay?: boolean;
  /** Where this tab comes back to, if it goes itself; to the app without it. */
  next?: string;
}

export const cancelled = () => ({ kind: 'cancelled', message: t('cloud.cancelled') });

/** What `/?signInError=` says, in words. */
export function signInError(why: string, provider: string | null): string {
  const name = provider === 'microsoft' ? 'Microsoft' : 'Google';
  switch (why) {
    case 'invite':
      return t('cloud.signIn.errorInvite');
    case 'closed':
      return t('cloud.signIn.errorClosed');
    case 'expired':
      return t('cloud.signIn.errorExpired');
    case 'taken':
      return t('cloud.signIn.errorTaken', { provider: name });
    case 'cancelled':
      return t('cloud.signIn.errorCancelled', { provider: name });
    case 'again':
      return t('cloud.signIn.errorAgain');
    default:
      return t('cloud.signIn.errorFailed', { provider: name });
  }
}

/**
 * Opens a window in the click that asks for it: later, browsers take it for an advertisement. Null where
 * windows do not work, for this tab to go there itself.
 */
function openWindow(address: string, name: string, stay = false): Window | null {
  if (!stay && !matchMedia('(pointer: fine)').matches) return null;
  const [width, height] = [520, 700];
  const left = Math.max(0, screenX + (outerWidth - width) / 2);
  const top = Math.max(0, screenY + (outerHeight - height) / 2);
  const win = window.open(address, name, `popup,width=${width},height=${height},left=${left},top=${top}`);
  if (!win && stay) throw { kind: 'invalid', message: t('cloud.popupBlocked') };
  win?.focus();
  return win;
}

/** Takes this tab there. It only comes to an end when the person stays or comes back without an answer. */
async function goThere(address: string, { signal, leaving }: Errand): Promise<never> {
  await leaving();
  return new Promise((_, reject) => {
    const stay = () => {
      sessionStorage.removeItem(AWAY);
      reject(cancelled());
    };
    if (signal?.aborted) return stay();
    signal?.addEventListener('abort', stay);
    // Shown again as it was, by the browser's Back.
    window.addEventListener('pageshow', (e) => e.persisted && stay());
    location.href = address;
  });
}

/** Ends the waiting for an earlier page: a new one takes over its window. */
let giveWay: (() => void) | null = null;

interface Settle<T> {
  ok(value: T): void;
  failed(reason: unknown): void;
}

/**
 * Waits for how it went in the other window: what `listen` hears, or what `look` finds at the server
 * when the person is back here (null: nothing yet).
 */
function outcome<T>(win: Window, signal: AbortSignal | undefined, listen: (settle: Settle<T>) => () => void, look: () => Promise<T | null>): Promise<T> {
  giveWay?.();
  return new Promise((resolve, reject) => {
    const end = () => {
      giveWay = null;
      stop();
      window.removeEventListener('focus', back);
      document.removeEventListener('visibilitychange', back);
      signal?.removeEventListener('abort', cancel);
    };
    const ok = (value: T) => (end(), win.close(), resolve(value));
    const failed = (reason: unknown) => (end(), win.close(), reject(reason));
    const cancel = () => failed(cancelled());
    giveWay = () => (end(), reject(cancelled()));
    const back = () => {
      if (document.visibilityState !== 'visible') return;
      // Without an answer the word may still come.
      look().then((value) => value !== null && ok(value), () => {});
    };
    const stop = listen({ ok, failed });
    window.addEventListener('focus', back);
    document.addEventListener('visibilitychange', back);
    signal?.addEventListener('abort', cancel);
    if (signal?.aborted) cancel();
  });
}

/**
 * Signs in with a provider while the app stays open behind it or, with `add`, makes it one more way to
 * sign in. `look` says whether that has happened.
 */
export async function signInBehind(provider: OAuthProvider, errand: Errand & { add?: boolean; look(): Promise<boolean> }): Promise<void> {
  const start = (next: string) => `/auth/${provider}/start?${errand.add ? 'add=1&' : isOwn() ? '' : 'remember=0&'}next=${encodeURIComponent(next)}`;
  const win = openWindow(start('/?signedIn=1'), SIGN_IN, errand.stay);
  if (!win) return goThere(start(errand.next ?? (errand.add ? '/?open=account' : '/')), errand);
  return outcome<void>(
    win,
    errand.signal,
    ({ ok, failed }) => {
      const channel = new BroadcastChannel(SIGN_IN);
      channel.onmessage = ({ data }) => (data?.error ? failed({ kind: 'invalid', message: signInError(data.error, provider) }) : ok());
      return () => channel.close();
    },
    async () => ((await errand.look()) ? undefined : null),
  );
}

const heard = new Set<(message: ConnectMessage) => void>();

interface ConnectMessage {
  type?: string;
  state: string;
  ok?: Account;
  err?: ApiError | { message: string; kind: 'cancelled' };
}

/** The event stream heard how connecting a mailbox ended. */
export function connectEnded(message: unknown) {
  for (const cb of heard) cb(message as ConnectMessage);
}

/** Whether a mailbox is one of the provider's, signed in to through its page. */
const isOf = (provider: OAuthProvider, a: Account) => a.config.auth === (provider === 'google' ? 'oAuthGoogle' : 'oAuthMicrosoft');

interface Connecting extends Errand {
  accounts(): Promise<Account[]>;
  /** The one to connect is shared with the person, and opens with the account that `hint` names. */
  mailbox?: SharedMailbox;
}

/** Connects a mailbox: signs in with the provider and lets Envelope use its mail. */
export async function connectMailbox(provider: OAuthProvider, hint: string | null, errand: Connecting): Promise<Account> {
  const { mailbox } = errand;
  const win = openWindow('about:blank', CONNECT);
  let url: URL;
  let state: string;
  let before: Set<number>;
  let again: boolean;
  try {
    const [asked, there] = await Promise.all([json<{ url: string; state: string }>(`/api/connect/${provider}`, { body: { hint: hint ?? undefined, mailbox } }), errand.accounts()]);
    state = asked.state;
    before = new Set(there.map((a) => a.id));
    again = !mailbox && !!hint && there.some((a) => a.email.toLowerCase() === hint.toLowerCase());
    url = new URL(asked.url);
    if (url.protocol !== 'https:' && url.hostname !== 'localhost' && url.hostname !== '127.0.0.1') throw cancelled();
    if (errand.signal?.aborted) throw cancelled();
  } catch (e) {
    win?.close();
    throw e;
  }
  if (!win) {
    const shared = mailbox && { mailbox, through: hint ?? '' };
    sessionStorage.setItem(AWAY, JSON.stringify({ state, provider, again, shared } satisfies Away));
    return goThere(url.href, errand);
  }
  win.location.href = url.href;
  return outcome<Account>(
    win,
    errand.signal,
    ({ ok, failed }) => {
      // It says so in up to three ways, as browsers cut windows off from each other: the first counts.
      const hear = (message: ConnectMessage) => {
        if (message?.state !== state) return;
        if (message.ok) ok(message.ok);
        else failed(message.err?.kind === 'cancelled' ? cancelled() : message.err);
      };
      const posted = (e: MessageEvent) => e.origin === location.origin && e.data?.type === 'envelope-connect' && hear(e.data);
      const channel = new BroadcastChannel(CONNECT);
      channel.onmessage = ({ data }) => hear(data);
      window.addEventListener('message', posted);
      heard.add(hear);
      return () => {
        channel.close();
        window.removeEventListener('message', posted);
        heard.delete(hear);
      };
    },
    async () => (await errand.accounts()).find((a) => !before.has(a.id) && isOf(provider, a) && !mailbox === !a.config.sharedThrough) ?? null,
  );
}

interface Away extends Pick<ReturnedMailbox, 'provider' | 'again' | 'shared'> {
  state: string;
}

/** Tells how that went, once, as the app starts; null when the tab was not away. */
export function takeReturned(): ReturnedMailbox | null {
  const read = <T>(key: string): T | null => {
    const kept = sessionStorage.getItem(key);
    sessionStorage.removeItem(key);
    return kept ? JSON.parse(kept) : null;
  };
  const away = read<Away>(AWAY);
  const back = read<ConnectMessage>(BACK);
  if (!away || back?.state !== away.state) return null;
  const { provider, again, shared } = away;
  return { provider, again, shared, account: back.ok, error: back.err && back.err.kind !== 'cancelled' ? back.err : undefined };
}
