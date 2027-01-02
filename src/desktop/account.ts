// The Envelope account of the desktop app, as the shell knows it (src-tauri/src/account.rs).

import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { CloudSession, Release } from '../lib/api/types';

export interface AccountState {
  signedIn: boolean;
  /** Who is signed in, or was last. */
  session: CloudSession | null;
  /** Events are heard. */
  live: boolean;
  online: boolean;
  /** The address of the account's server. */
  server: string;
  /** The person named that server: it is not everybody's. */
  ownServer: boolean;
  /** The browser came back from a sign-in when nobody waited for it ({@link cameBack}). */
  cameBack?: boolean;
}

/** What the shell says of the account, to every window. */
export type Told =
  | { type: 'hello'; resumed: boolean }
  | { type: 'reset' }
  /** Nothing is heard until the next `hello`. */
  | { type: 'lost' }
  | { type: 'online'; online: boolean }
  | { type: 'signedOut' }
  | { type: 'signedIn'; person: string }
  /** The page that was opened in the browser, in case that none came up. */
  | { type: 'browser'; url: string };

export const accountState = () => invoke<AccountState>('account_state');

/** Hears what the shell says until the returned function is called. `now`: it is heard from here on. */
function hears<T>(event: string, cb: (said: T) => void, now?: () => void): () => void {
  let stop: (() => void) | null = null;
  let over = false;
  void listen<T>(event, ({ payload }) => cb(payload)).then((unlisten) => {
    if (over) return unlisten();
    stop = unlisten;
    now?.();
  });
  return () => {
    over = true;
    stop?.();
  };
}

/** Hears of the account until the returned function is called. */
export const onTold = (cb: (told: Told) => void) => hears('cloud', cb);

/** Signing in in the browser; `server`: another one than the last. */
export const signIn = (server: string | null) => invoke<CloudSession>('account_sign_in', { server });
/** Gives up what waits for the browser. */
export const leaveBrowser = () => invoke<void>('account_sign_in_cancel');
/**
 * Android may have ended Envelope while somebody was in the browser, or they had been here meanwhile: then nobody waits
 * for what the browser comes back with. This finishes that sign-in. Null: there is none.
 */
export const cameBack = () => invoke<CloudSession | null>('account_came_back');
/** `cb` hears of it also where that was before anybody listened, and then perhaps twice. */
export const onCameBack = (cb: () => void) => hears('came-back', cb, () => void accountState().then((now) => now.cameBack && cb(), () => {}));

/** A newer Envelope, which Android puts in the place of this one. In the interface its menu says so. */
export const newer = {
  known: () => invoke<Release | null>('newer_release', { look: 'known' }),
  onFound: (cb: (release: Release | null) => void) => hears('newer-release', cb),
  onProgress: (cb: (percent: number) => void) => hears('update-progress', cb),
  fetch: () => invoke<Release>('release_install', { asked: true }),
  /** This one ends with it. False: the person thought better of it. */
  take: () => invoke<boolean>('restart'),
};
/** Loads the interface anew; the page is gone after it. */
export async function loadAnew(): Promise<never> {
  await invoke('page_reload');
  return new Promise(() => {});
}
