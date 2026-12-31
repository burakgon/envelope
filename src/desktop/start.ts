// Before the interface of the desktop app there is somebody to sign in to their Envelope account, and
// again when the session ends meanwhile.

import { mount, unmount } from 'svelte';
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type { CloudSession } from '../lib/api/types';
import { emptyDisk, forgetPeople } from '../lib/cloud/disk';
import { onSignedOut, signedInAgain } from '../lib/cloud/http';
import { renewed, start, visitOf } from '../lib/cloud/person';
import { rawMessages, setLanguage, storedLanguage } from '../lib/i18n';
import { shown } from '../lib/native';
import { errorMessage } from '../lib/stores/toasts.svelte';
import { accountState, loadAnew, onTold, type AccountState } from './account';

const target = document.getElementById('app')!;
/** A window of its own shows a conversation or a message being written; signing in is the main one's. */
const main = !new URLSearchParams(location.search).has('window');

/** Resolves once somebody is signed in. */
export async function begin(): Promise<void> {
  // The interface alone in a browser, as while it is worked on.
  if (!('__TAURI_INTERNALS__' in window)) return;
  let state: AccountState | null = null;
  let error: string | null = null;
  try {
    state = await accountState();
  } catch (e) {
    error = errorMessage(e);
  }
  open(state?.signedIn && state.session ? state.session : await signIn({ state, error }));
}

/** Shows the page to sign in, until somebody has. `again`: over the interface of that person. */
async function signIn({ state, error = null, again = null }: { state: AccountState | null; error?: string | null; again?: CloudSession | null }): Promise<CloudSession> {
  if (!main) {
    // Nobody is there any more to show it something: the shell closes it.
    await invoke('page_shown');
    return new Promise(() => {});
  }
  if (!again) visitOf(null);
  await setLanguage(storedLanguage());
  // The pages in the browser and the menu of the tray speak the same language.
  void invoke('set_native_strings', { strings: rawMessages('native.') }).catch(() => {});
  const { default: SignIn } = await import('./SignIn.svelte');
  return new Promise((resolve) => {
    const page = mount(SignIn, {
      target: again ? document.body : target,
      props: {
        state,
        error,
        again: again?.user ?? null,
        onsigned: async (session: CloudSession) => {
          // Of anybody else nothing stays here.
          await forgetPeople(session.user.id).catch(() => {});
          await unmount(page);
          resolve(session);
        },
      },
    });
    if (!again) void invoke('page_shown');
    shown();
  });
}

function open(session: CloudSession) {
  visitOf(session.user.id);
  start({ session, own: true });
  onSignedOut(() => ended(session));
  onTold((told) => {
    if (told.type === 'signedOut') void signedInAgain().catch(() => {});
    // Nothing in this window is theirs.
    else if (told.type === 'signedIn' && told.person !== session.user.id) void leave();
  });
}

const leave = () => (main ? loadAnew() : getCurrentWindow().destroy());

/** The session ended while the interface is open, here or on another device. */
async function ended(session: CloudSession): Promise<void> {
  await emptyDisk(session.user.id).catch(() => {});
  const now = main ? await signInOver(session) : await signedInElsewhere();
  if (now.user.id !== session.user.id) {
    await leave();
    return new Promise(() => {});
  }
  renewed(now);
}

async function signInOver(session: CloudSession): Promise<CloudSession> {
  const { compose } = await import('../lib/stores/compose.svelte');
  if (!compose.list.length) return loadAnew();
  // Something is being written: it stays behind the page to sign in.
  target.inert = true;
  target.style.visibility = 'hidden';
  const now = await signIn({ state: await accountState().catch(() => null), again: session });
  if (now.user.id === session.user.id) {
    target.inert = false;
    target.style.visibility = '';
  }
  return now;
}

/** Resolves when somebody has signed in in the main window. */
function signedInElsewhere(): Promise<CloudSession> {
  return new Promise((resolve) => {
    const stop = onTold(async (told) => {
      if (told.type !== 'signedIn') return;
      stop();
      const { session } = await accountState();
      if (session) resolve(session);
    });
  });
}
