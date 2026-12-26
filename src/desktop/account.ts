// The Envelope account of the desktop app, as the shell knows it (src-tauri/src/account.rs).

import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import type { CloudSession } from '../lib/api/types';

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

/** Hears of the account until the returned function is called. */
export function onTold(cb: (told: Told) => void): () => void {
  let stop: (() => void) | null = null;
  let over = false;
  void listen<Told>('cloud', ({ payload }) => cb(payload)).then((unlisten) => (over ? unlisten() : (stop = unlisten)));
  return () => {
    over = true;
    stop?.();
  };
}

/** Signing in in the browser; `server`: another one than the last. */
export const signIn = (server: string | null) => invoke<CloudSession>('account_sign_in', { server });
/** Gives up what waits for the browser. */
export const leaveBrowser = () => invoke<void>('account_sign_in_cancel');
/** Loads the interface anew; the page is gone after it. */
export async function loadAnew(): Promise<never> {
  await invoke('page_reload');
  return new Promise(() => {});
}
