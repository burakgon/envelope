// The web app starts here: who is signed in comes first, and what is needed for that is little. The
// app, the page to sign in and the page that asks about agents are loaded when one of them shows.

import '@fontsource-variable/inter';
import '../app.css';
import '../phone.css';
import './page.css';
import '../lib/utils/install.svelte';
import { mount, unmount } from 'svelte';
import type { CloudSession, ThreadQuery } from '../lib/api/types';
import { sessionOf } from '../lib/cloud/account';
import { json, onSignedOut, ownPath } from '../lib/cloud/http';
import { endedHere, isOwn, remember, remembered, renewed, start, tellWorker, UNWRITTEN, visitOf, windows, type Coming, type Person } from '../lib/cloud/person';
import { SIGN_IN, signInError } from '../lib/cloud/provider';
import { setLanguage, storedLanguage, t } from '../lib/i18n';

const target = document.getElementById('app')!;
const params = new URLSearchParams(location.search);

/** Whoever is signed in now, whatever this window thinks. */
const whoNow = () => sessionOf(<T>(path: string) => json<T>(path, { anybody: true }));

/** Shows the page to sign in until somebody has. */
async function signIn(again: CloudSession | null = null, unwritten: CloudSession | null = null): Promise<CloudSession> {
  const { default: SignIn } = await import('./SignIn.svelte');
  return new Promise((resolve) => {
    const page = mount(SignIn, {
      target: again ? document.body : target,
      props: {
        again: again?.user ?? null,
        error: params.get('signInError'),
        provider: params.get('provider'),
        unwritten,
        // The app is on its way while the browser asks for the passkey.
        onbegin: () => void (location.pathname === '/' && import('../App.svelte').catch(() => {})),
        onsigned: (session: CloudSession) => {
          void unmount(page);
          resolve(session);
        },
      },
    });
  });
}

/** Opening a mailbox can take its time where nothing of it is kept: after a moment the page says so. Returns how to end that. */
function opening(): () => void {
  let line: HTMLElement | null = null;
  const timer = setTimeout(() => {
    line = document.createElement('p');
    line.className = 'opening';
    line.setAttribute('role', 'status');
    line.textContent = t('cloud.opening');
    document.body.append(line);
  }, 700);
  return () => {
    clearTimeout(timer);
    line?.remove();
  };
}

/** The times on the screen are those of the zone it was loaded in: in another one it is loaded again, unless something would be lost. */
function followZone() {
  const zone = () => Intl.DateTimeFormat().resolvedOptions().timeZone;
  const here = zone();
  document.addEventListener('visibilitychange', async () => {
    if (document.visibilityState !== 'visible' || zone() === here) return;
    const { quiet } = await import('../lib/stores/release.svelte');
    if (quiet()) location.reload();
  });
}

async function openApp(person: Person) {
  const { session } = person;
  visitOf(session.user.id);
  const opened = opening();
  onSignedOut(() => ended(session));
  windows?.addEventListener('message', ({ data }: MessageEvent<Coming>) => {
    // Signed out in another window, or somebody else signed in there: nothing here is theirs.
    if (data.type === 'signed-out' ? data.person === session.user.id : data.person !== session.user.id) location.replace('/');
  });
  start(person);
  // At the same time: the app does nothing with the API before it is mounted.
  const loading = import('../App.svelte');
  const { apiPromise } = await import('../lib/api');
  const api = await apiPromise;
  // While the app's code is loaded, the server answers what it will ask first.
  void warm(api);
  const [{ default: App }, { limitNativeMenu }] = await Promise.all([loading, import('../lib/utils/contextmenu')]);
  limitNativeMenu(window);
  mount(App, { target, props: { onbooted: opened } });
  worker(session.user.id);
  void keepNotifications(session);
  followZone();
}

async function warm(api: Awaited<typeof import('../lib/api').apiPromise>) {
  if (new URLSearchParams(location.search).has('window')) return;
  const settings = Promise.all([api.settings(), api.accounts(), api.identities(), api.folders()]).then(([s]) => s);
  const { splitInbox, conversationView, sortOrders } = (await settings.catch(() => ({}))) as { splitInbox?: boolean; conversationView?: boolean; sortOrders?: Record<string, ThreadQuery['sort']> };
  const query: ThreadQuery = {
    mailbox: { kind: 'unified', role: 'inbox' },
    filter: splitInbox === false ? {} : { category: 'people' },
    search: null,
    sort: sortOrders?.['unified:inbox'] ?? 'newest',
    messages: conversationView === false,
    offset: 0,
    limit: 150,
  };
  await api.threads(query).catch(() => {});
}

/** The session ended while the app is open. */
async function ended(session: CloudSession): Promise<void> {
  await endedHere(session.user.id);
  const { compose } = await import('../lib/stores/compose.svelte');
  if (!compose.list.length) {
    location.reload();
    return new Promise(() => {});
  }
  // Something is being written: it stays behind the page to sign in.
  target.inert = true;
  target.style.visibility = 'hidden';
  // Signed in again in another window, this one goes on too.
  const elsewhere = new Promise<CloudSession>((resolve) => {
    windows?.addEventListener('message', ({ data }: MessageEvent<Coming>) => {
      if (data.type === 'signed-in') void whoNow().then((s) => s && resolve(s));
    });
  });
  const now = await Promise.race([signIn(session), elsewhere]);
  if (now.user.id !== session.user.id) {
    await arrived(now);
    location.replace('/');
    return new Promise(() => {});
  }
  await arrived(now);
  renewed(now);
  void keepNotifications(now);
  document.querySelector('.sign-in-again')?.remove();
  target.inert = false;
  target.style.visibility = '';
}

/** Somebody signed in: remembered, on their own device, and told to the other windows. */
async function arrived(session: CloudSession): Promise<Person> {
  await remember(session);
  tellWorker(session.user.id);
  windows?.postMessage({ type: 'signed-in', person: session.user.id } satisfies Coming);
  return { session, own: isOwn() };
}

/** Notifications go on for the person they are for, and for nobody else. */
async function keepNotifications(session: CloudSession) {
  await (await import('../lib/push')).keepPush(session.user.id, session.device).catch(() => {});
}

/** The worker that shows notifications and opens the app without a network (src/service-worker.ts). */
function worker(person: string) {
  if (!import.meta.env.PROD || !('serviceWorker' in navigator)) return;
  const address = '/service-worker.js';
  // The page's policy lets scripts be loaded from this address only.
  const types = (window as { trustedTypes?: { createPolicy(name: string, rules: { createScriptURL(url: string): string }): { createScriptURL(url: string): string } } }).trustedTypes;
  const policy = types?.createPolicy('envelope-worker', {
    createScriptURL: (url) => {
      if (url !== address) throw new TypeError('not the worker');
      return url;
    },
  });
  requestAnimationFrame(() =>
    setTimeout(() => {
      navigator.serviceWorker.register(policy ? policy.createScriptURL(address) : address, { scope: '/' }).catch((e) => console.warn('envelope: no service worker', e));
      tellWorker(person);
    }),
  );
}

async function main() {
  await setLanguage(storedLanguage());
  if (location.pathname === '/oauth/authorize') {
    const { default: Consent } = await import('./Consent.svelte');
    mount(Consent, { target, props: { signIn: async () => arrived(await signIn()) } });
    return;
  }
  // Their own device shows what it has at once; whether they are still signed in is found out behind it.
  const before = params.has('signInError') || params.has('next') ? null : remembered();
  if (before) {
    // An invitation is for somebody who has no account yet.
    if (params.has('invite')) history.replaceState(null, '', '/');
    void openApp(before);
    const now = await whoNow().catch(() => undefined);
    if (now?.user.id === before.session.user.id) {
      await remember(now);
      renewed(now);
    } else if (now !== undefined) await endedHere(before.session.user.id).then(() => location.reload());
    return;
  }
  let session = await askWho();
  if (!session) visitOf(null);
  const failure = session && params.has('signInError') ? signInError(params.get('signInError')!, params.get('provider')) : null;
  if (!session) session = await signIn();
  // Loaded again before the recovery code of a new account was written down: that step comes back.
  else if (sessionStorage.getItem(UNWRITTEN) === session.user.id) session = await signIn(null, session);
  const person = await arrived(session);
  // Where to go now, when it is one of the pages that send people here.
  const to = ownPath(params.get('next'));
  const inApp = !to || new URL(to, location.origin).pathname === '/';
  if (!inApp) return location.replace(to);
  if (to || params.has('signInError') || params.has('invite')) history.replaceState(null, '', to ?? '/');
  await openApp(person);
  // Somebody who is signed in was at a provider for one more way to do so, and it did not work.
  if (failure) (await import('../lib/stores/toasts.svelte')).toasts.error(failure);
}

/** Who is signed in; without an answer the page says so and asks again. */
async function askWho(): Promise<CloudSession | null> {
  try {
    return await whoNow();
  } catch {
    const { default: Unreachable } = await import('./Unreachable.svelte');
    return new Promise((resolve) => {
      const page = mount(Unreachable, {
        target,
        props: {
          retry: async () => {
            const session = await whoNow();
            void unmount(page);
            resolve(session);
          },
        },
      });
    });
  }
}

if (params.has('signedIn') || (params.has('signInError') && params.get('next') === '/?signedIn=1')) {
  // The window of a provider's sign-in, back with us: it tells the app behind it, and goes.
  new BroadcastChannel(SIGN_IN).postMessage({ error: params.get('signInError') });
  window.close();
  // Should the browser not let it, it becomes a window of the app.
  setTimeout(() => location.replace('/'), 1500);
} else {
  void main();
}
