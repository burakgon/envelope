// The service worker of the web app, built to /service-worker.js by vite.pwa.ts. It keeps the app's own
// files, so that Envelope opens at once and without a network, and shows what the server pushes.
//
// It answers for the page at `/` and for files with the build's own names, and for nothing else: what
// holds anybody's mail (/api, /auth, /oauth, /connect, /mcp, /.well-known) goes past it to the network and
// into no cache of it. Mail read offline is kept by the page, one database per person (src/lib/cloud/disk.ts).

/** What the build knows (vite.pwa.ts). */
declare const __WORKER__: {
  /** Names this set of files. */
  version: string;
  /** The script that the page of this version starts. */
  entry: string;
  /** Kept from the start. */
  files: string[];
  /** Kept once they are used: the languages, the letters of other scripts, pictures. */
  later: string[];
  /** The file of each language. */
  languages: Record<string, string>;
  /** The words of the notifications, by language. */
  words: Record<string, Record<string, string>>;
};

// TypeScript knows workers from another library than pages, and has room for one of them: what is used here.
interface Lasting extends Event {
  waitUntil(work: Promise<unknown>): void;
}
interface Installing extends Lasting {
  /** Not in every browser. */
  addRoutes?(rules: { condition: { urlPattern: { pathname: string } }; source: 'network' }[]): Promise<void>;
}
interface Fetching extends Lasting {
  readonly request: Request;
  respondWith(answer: Promise<Response>): void;
}
interface Pushed extends Lasting {
  readonly data: { json(): unknown } | null;
}
interface Clicked extends Lasting {
  readonly notification: Notification;
  readonly action: string;
}
interface Resubscribed extends Lasting {
  readonly oldSubscription?: PushSubscription | null;
  readonly newSubscription?: PushSubscription | null;
}
interface Window {
  readonly url: string;
  readonly focused: boolean;
  readonly visibilityState: DocumentVisibilityState;
  focus(): Promise<Window>;
  postMessage(message: unknown): void;
}
interface Worker {
  readonly registration: ServiceWorkerRegistration;
  readonly location: Location;
  readonly navigator: Navigator;
  readonly clients: {
    claim(): Promise<void>;
    matchAll(options: { type: 'window'; includeUncontrolled: boolean }): Promise<Window[]>;
    openWindow(url: string): Promise<Window | null>;
  };
  skipWaiting(): Promise<void>;
  addEventListener(type: 'install', run: (e: Installing) => void): void;
  addEventListener(type: 'activate', run: (e: Lasting) => void): void;
  addEventListener(type: 'fetch', run: (e: Fetching) => void): void;
  addEventListener(type: 'message', run: (e: Lasting & MessageEvent) => void): void;
  addEventListener(type: 'push', run: (e: Pushed) => void): void;
  addEventListener(type: 'notificationclick', run: (e: Clicked) => void): void;
  addEventListener(type: 'pushsubscriptionchange', run: (e: Resubscribed) => void): void;
}
const sw = self as unknown as Worker;

const { version, entry, files, later, languages, words } = __WORKER__;

// ----- the app's files ---------------------------------------------------------------

const PREFIX = 'envelope-app-';
const APP = PREFIX + version;
const OWN = new Set([...files, ...later]);
/** Under /assets/ a name changes with the content: the same name is the same file, whatever version keeps it. */
const lasting = (path: string) => path.startsWith('/assets/');
const EXACT = { ignoreVary: true };

sw.addEventListener('install', (e) => {
  e.waitUntil(install());
  // What is asked of the server does not go through here, where the browser can be told so: it need not start
  // this worker for that, and what a page sends while it goes away gets lost on the way through a worker.
  e.addRoutes?.(['/api/*', '/auth/*', '/oauth/*', '/connect/*'].map((pathname) => ({ condition: { urlPattern: { pathname } }, source: 'network' }))).catch(() => {});
});
sw.addEventListener('activate', (e) => e.waitUntil(activate()));
sw.addEventListener('fetch', (e) => {
  const { request } = e;
  const url = new URL(request.url);
  if (request.method !== 'GET' || url.origin !== sw.location.origin) return;
  if (!OWN.has(url.pathname) && !lasting(url.pathname)) return;
  // Pages are asked of the server, all but the app's. What asks for `/` without opening it wants the server.
  if ((request.mode === 'navigate') !== (url.pathname === '/')) return;
  e.respondWith(answer(e, url.pathname));
});

/** All of the files, or this version is not taken; what had arrived is there for the next attempt. */
async function install() {
  const cache = await caches.open(APP);
  const language = languages[(await recall('language')) ?? ''];
  await Promise.all((language ? [...files, language] : files).map((path) => keep(cache, path)));
}

async function keep(cache: Cache, path: string) {
  // Most files are the same as in the version before: they are not loaded again.
  const kept = lasting(path) ? await caches.match(path, EXACT) : undefined;
  const res = kept ?? (await fetch(path, { cache: lasting(path) ? 'default' : 'no-cache' }));
  if (!good(res)) throw new Error(`${path}: ${res.status}`);
  // While a new version is being rolled out, the page can be of another one than this worker.
  if (path === '/' && !(await res.clone().text()).includes(entry)) throw new Error('The page is of another version.');
  await cache.put(path, res);
}

/** Ours, and not the page of something that stands in the way (a hotel's network, a sign-in in front). */
const good = (res: Response) => res.ok && !res.redirected && res.type === 'basic';

async function activate() {
  // The version before stays until the next one comes: a window of it may still want its files.
  const old = (await caches.keys()).filter((name) => name.startsWith(PREFIX) && name !== APP);
  await Promise.all(old.slice(0, -1).map((name) => caches.delete(name)));
  await sw.clients.claim();
}

async function answer(e: Fetching, path: string): Promise<Response> {
  const cache = await caches.open(APP);
  const kept = (await cache.match(path, EXACT)) ?? (lasting(path) ? await caches.match(path, EXACT) : undefined);
  if (kept) return kept;
  // A language used for the first time, or the browser needed the space.
  const res = await fetch(e.request);
  // Not the page: it may be of a newer version than these files.
  if (path !== '/' && OWN.has(path) && good(res)) e.waitUntil(cache.put(path, res.clone()));
  return res;
}

// ----- what it is told, and remembers --------------------------------------------------

/** A worker is stopped and started at any time: these outlive that. None is anybody's mail. */
type Remembered = 'language' | 'person' | 'installed';
const NOTES = 'envelope-worker';

const recall = async (what: Remembered) => (await (await caches.open(NOTES)).match(`/${what}`))?.text();
const remember = async (what: Remembered, value: string) => (await caches.open(NOTES)).put(`/${what}`, new Response(value));

sw.addEventListener('message', (e) => {
  const m = e.data as { type?: string; language?: unknown; person?: unknown; installed?: unknown } | null;
  if (m?.type === 'take-over') e.waitUntil(sw.skipWaiting());
  if (m?.type === 'sign-out') e.waitUntil(inTurn(forget));
  if (m?.type === 'person' && m.person) e.waitUntil(inTurn(() => is(String(m.person))));
  if (m?.type === 'language' && typeof m.language === 'string') e.waitUntil(speak(m.language));
  // There is an icon, which shows a number (src/lib/utils/pwa.svelte.ts).
  if (m?.installed) e.waitUntil(remember('installed', 'yes'));
});

async function speak(language: string) {
  if (!words[language]) return;
  await remember('language', language);
  const path = languages[language];
  const cache = await caches.open(APP);
  if (path && !(await cache.match(path, EXACT))) await keep(cache, path);
}

/** Somebody else at this browser sees nothing of the person before. */
async function is(person: string) {
  if ((await recall('person')) === person) return;
  await forget();
  await remember('person', person);
}

async function forget() {
  await (await caches.open(NOTES)).delete('/person');
  for (const note of await sw.registration.getNotifications()) note.close();
  if (await recall('installed')) await (sw.navigator as Navigator & { clearAppBadge?: () => Promise<void> }).clearAppBadge?.().catch(() => {});
}

// ----- notifications ---------------------------------------------------------------------
// The same words and buttons as on the desktop (src-tauri/src/notify.rs).

/** What the server pushes (crates/envelope-rooms/ROUTES.md). */
type Push = { silent?: boolean; at?: number; gone?: string[] } & (
  | { type: 'newMail'; accountId: number; count: number; threads: { id: number; from: string; subject: string; snippet?: string | null }[] }
  | { type: 'followUp'; threadId: number; subject: string }
  | { type: 'taskDue'; taskId: number; title: string; dueAt: number }
  | { type: 'reminder'; eventId: number; title: string; start: number; location?: string | null }
  | { type: 'sendFailed'; outboxId: number; error: string }
  | { type: 'sendUnclear'; outboxId: number; subject: string }
);

/** What a click shows; the page reads it in src/lib/utils/launch.ts. */
interface Place {
  kind: 'thread' | 'task' | 'event' | 'mail';
  id?: number;
  start?: number;
}

interface Note {
  title: string;
  body?: string;
  /** A later one about the same takes its place. */
  tag?: string;
  place: Place;
  buttons?: Button[];
  /** Of several messages: how many, and what about. */
  count?: number;
  subjects?: string[];
}

type Button = 'archive' | 'read' | 'complete';
/** What a button says, and the command it is. */
const BUTTONS: Record<Button, { word: string; command: string; args: (id: number) => object }> = {
  archive: { word: 'native.notify.archive', command: 'archive_from_inbox', args: (id) => ({ threadIds: [id] }) },
  read: {
    word: 'native.notify.markRead',
    command: 'set_flags',
    args: (id) => ({ threadIds: [id], messageIds: [], change: { seen: true } }),
  },
  complete: { word: 'native.task.complete', command: 'task_complete', args: (id) => ({ id, completed: true }) },
};

/**
 * What has to do with notifications happens one after another. Two at the same moment would not count each other in, and
 * one on its way to the screen while others are asked for is lost to the browser: it shows, but a click on it does nothing.
 */
let last: Promise<unknown> = Promise.resolve();
function inTurn(work: () => Promise<void>): Promise<void> {
  const done = last.then(work);
  last = done.catch(() => {});
  return done;
}

sw.addEventListener('push', (e) => e.waitUntil(inTurn(() => show(e.data))));
sw.addEventListener('notificationclick', (e) => {
  e.notification.close();
  e.waitUntil(clicked(e.action, e.notification.data as Shown | null));
});

interface Shown extends Pick<Note, 'place' | 'count' | 'subjects'> {
  person?: string;
}

async function show(data: Pushed['data']) {
  const [language = 'en', person] = await Promise.all([recall('language'), recall('person')]);
  const say = (key: string, params: Record<string, string | number> = {}) =>
    (words[language]?.[key] ?? words.en[key] ?? '').replace(/\{(\w+)\}/g, (_, name: string) => String(params[name] ?? ''));
  let push: Push | null = null;
  let note: Note | null = null;
  try {
    push = data?.json() as Push;
    note = await written(push, say, language);
  } catch (e) {
    console.error('A notification that this version cannot read', e);
  }
  // Something is shown for every push, also one from a newer server: browsers take the permission away otherwise.
  note ??= { title: 'Envelope', place: { kind: 'mail' } };
  const { title, body, tag, place, buttons, count, subjects } = note;
  if (push?.gone) await takeBack(push.gone.map(tagOf), push.at ?? 0, tag);
  await sw.registration.showNotification(title, {
    body,
    tag,
    lang: language,
    icon: '/icons/icon-192.png',
    badge: '/icons/badge-96.png',
    silent: !!push?.silent,
    // One that takes another's place is heard as well.
    renotify: !!tag && !push?.silent,
    timestamp: push?.at,
    actions: buttons?.map((action) => ({ action, title: say(BUTTONS[action].word) })),
    data: { place, count, subjects, person } satisfies Shown,
  } as NotificationOptions);
}

/** Takes back what nobody needs any more: it was read on another device, or is done. What came later than `at` stays. */
async function takeBack(gone: RegExp[], at: number, besides?: string) {
  for (const note of await sw.registration.getNotifications()) {
    const { timestamp = 0 } = note as Notification & { timestamp?: number };
    if (note.tag !== besides && timestamp <= at && gone.some((tag) => tag.test(note.tag))) note.close();
  }
}

/** The tag of what the server knows by this name (`About` in src-tauri/src/notify.rs). */
function tagOf(name: string): RegExp {
  const { mail, task, followUp } = JSON.parse(name) as { mail?: number | null; task?: number; followUp?: number };
  // Several together have one for each account here.
  if (mail === null) return /^mail-\d+$/;
  const tag = mail !== undefined ? `thread-${mail}` : task !== undefined ? `task-${task}` : `follow-up-${followUp}`;
  return new RegExp(`^${tag}$`);
}

type Say = (key: string, params?: Record<string, string | number>) => string;

async function written(push: Push, say: Say, language: string): Promise<Note | null> {
  switch (push.type) {
    case 'newMail': {
      const [first] = push.threads;
      if (!first) return null;
      if (push.count === 1) {
        const body = [first.subject, first.snippet?.trim()].filter(Boolean).join('\n');
        return { title: first.from, body, tag: `thread-${first.id}`, place: { kind: 'thread', id: first.id }, buttons: ['archive', 'read'] };
      }
      // Those of a moment ago that nobody looked at yet are counted in.
      const tag = `mail-${push.accountId}`;
      const there = (await sw.registration.getNotifications({ tag }))[0]?.data as Shown | undefined;
      const before = push.gone?.some((name) => tagOf(name).test(tag)) ? undefined : there;
      const count = push.count + (before?.count ?? 0);
      const subjects = [...push.threads.map((t) => t.subject), ...(before?.subjects ?? [])].slice(0, 4);
      const body = subjects.map((s) => `• ${s}`).join('\n');
      return { title: say('native.notify.newMessages', { count }), body, tag, place: { kind: 'mail' }, count, subjects };
    }
    case 'followUp':
      return {
        title: say('native.notify.noReply'),
        body: `${push.subject}\n${say('native.notify.followUp')}`,
        tag: `follow-up-${push.threadId}`,
        place: { kind: 'thread', id: push.threadId },
      };
    case 'taskDue': {
      const minutes = Math.floor((Date.now() - push.dueAt) / 60_000);
      return {
        title: push.title,
        body: minutes < 1 ? say('native.task.dueNow') : say('native.task.overdue', { minutes }),
        tag: `task-${push.taskId}`,
        place: { kind: 'task', id: push.taskId },
        buttons: ['complete'],
      };
    }
    case 'reminder':
      return {
        title: push.title,
        body: [until(push.start, say, language), push.location].filter(Boolean).join(' · '),
        tag: `event-${push.eventId}-${push.start}`,
        place: { kind: 'event', id: push.eventId, start: push.start },
      };
    case 'sendFailed':
      return { title: say('native.notify.notSent'), body: push.error, tag: `outbox-${push.outboxId}`, place: { kind: 'mail' } };
    case 'sendUnclear':
      return {
        title: say('native.notify.unclear'),
        body: [push.subject.trim(), say('native.notify.unclearText')].filter(Boolean).join('\n'),
        tag: `outbox-${push.outboxId}`,
        place: { kind: 'mail' },
      };
    default:
      return null;
  }
}

function until(start: number, say: Say, language: string): string {
  // It was on its way for a moment: of ten minutes, nine and a bit are left.
  const minutes = Math.round((start - Date.now()) / 60_000);
  // It came late, to a phone that was off: when it began, not "now".
  if (minutes < -5) return new Intl.DateTimeFormat(language, { timeStyle: 'short' }).format(start);
  if (minutes <= 0) return say('native.reminder.now');
  if (minutes === 1) return say('native.reminder.inOneMinute');
  if (minutes < 60) return say('native.reminder.inMinutes', { minutes });
  const hours = Math.floor(minutes / 60);
  return minutes % 60 ? say('native.reminder.inHours', { hours, minutes: minutes % 60 }) : say('native.reminder.inWholeHours', { hours });
}

async function clicked(action: string, shown: Shown | null) {
  // Ids are those of one mailbox: in another person's, this one would be some other conversation.
  if (!shown || shown.person !== (await recall('person'))) return open({ kind: 'mail' });
  const button = BUTTONS[action as Button];
  if (button && shown.place.id && (await call(button.command, button.args(shown.place.id)))) return;
  await open(shown.place);
}

/** Whether the server did it. If not (signed out, no network), the app is opened at the place instead. */
async function call(command: string, args: object): Promise<boolean> {
  try {
    const res = await fetch(`/api/call/${command}`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify(args),
      credentials: 'same-origin',
      cache: 'no-store',
    });
    return res.ok && !(await res.json()).err;
  } catch {
    return false;
  }
}

async function open({ kind, id, start }: Place) {
  const windows = (await sw.clients.matchAll({ type: 'window', includeUncontrolled: true })).filter((w) => {
    // The app itself: not a sign-in under way, and not a message in a window of its own.
    const url = new URL(w.url);
    return url.pathname === '/' && !url.searchParams.has('window');
  });
  const window = windows.find((w) => w.focused) ?? windows.find((w) => w.visibilityState === 'visible') ?? windows[0];
  if (window) {
    try {
      const front = await window.focus();
      front.postMessage({ type: 'open', kind, id, start });
      return;
    } catch {
      /* it went away, or may not come to the front: a new one */
    }
  }
  const place = new URLSearchParams({ open: kind });
  if (id) place.set('id', String(id));
  if (start) place.set('start', String(start));
  await sw.clients.openWindow(`/?${place}`);
}

// The browser changed the address that pushes go to: without telling the server, they would just stop.
sw.addEventListener('pushsubscriptionchange', (e) => {
  const renew = async () => {
    const key = e.oldSubscription?.options.applicationServerKey ?? ((await (await fetch('/api/push/key')).json()) as { key: string | null }).key;
    if (!key) return;
    const next = e.newSubscription ?? (await sw.registration.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key }));
    const body = JSON.stringify(next.toJSON());
    await fetch('/api/push', { method: 'POST', headers: { 'content-type': 'application/json' }, body, credentials: 'same-origin' });
  };
  e.waitUntil(renew());
});
