// What makes a lasting way into the account, or ends it, needs a sign-in from the last minutes: a session
// that was left open must not be enough. The server says so (403 `signInAgain`), the person signs in once
// more, and what they wanted is asked for again.

import { mount, unmount } from 'svelte';
import type { CloudSession } from '../api/types';
import { remember, renewed, windows, type Coming } from './person';
import { cancelled } from './provider';

/** Who it was before, and who signed in now. */
export interface Confirmation {
  before: CloudSession;
  now: CloudSession;
}

let asking: Promise<void> | null = null;
let save: () => Promise<void> = async () => {};

/** What to do before this tab goes to a provider's page: what is being written is saved. */
export const beforeLeaving = (run: () => Promise<void>) => void (save = run);

/** Runs something that may need that. When the person does not sign in it fails with an error of the kind `cancelled`. */
export async function confirmed<T>(work: () => Promise<T>): Promise<T> {
  try {
    return await work();
  } catch (e) {
    if ((e as { kind?: string } | null)?.kind !== 'signInAgain') throw e;
  }
  await (asking ??= confirm().finally(() => (asking = null)));
  return work();
}

async function confirm(): Promise<void> {
  const { default: Confirm } = await import('../components/cloud/Confirm.svelte');
  const answer = await new Promise<Confirmation | null>((resolve) => {
    const dialog = mount(Confirm, {
      target: document.body,
      props: {
        leaving: () => save(),
        onend: (answer: Confirmation | null) => {
          void unmount(dialog);
          resolve(answer);
        },
      },
    });
  });
  if (!answer) throw cancelled();
  const { before, now } = answer;
  await remember(now);
  windows?.postMessage({ type: 'signed-in', person: now.user.id } satisfies Coming);
  if (now.user.id === before.user.id) {
    renewed(now);
    return;
  }
  // Somebody else: what was asked for is not theirs, and nothing here is.
  location.reload();
  await new Promise(() => {});
}
