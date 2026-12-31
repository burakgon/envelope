// The service worker of the web app (src/service-worker.ts) in Chromium: opens offline, keeps nothing that
// is anybody's mail, takes a new version when told to, and shows and answers what the server pushes.
//
//   bun run build:web && bun scripts/worker-test.mjs            # or: bun scripts/worker-test.mjs <folder>
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { chromium } from 'playwright';

const root = process.argv[2] ?? new URL('../dist-web', import.meta.url).pathname;
let failed = 0;
const check = (what, ok, more = '') => {
  if (!ok) failed++;
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${what}${ok || !more ? '' : `: ${more}`}`);
};
const until = async (test, ms = 5000) => {
  for (const end = Date.now() + ms; Date.now() < end; await Bun.sleep(50)) {
    const found = await test();
    if (found) return found;
  }
  return null;
};

// ----- a server with the app's files, and answers that name who they are for ------------

let person = 'anna';
let away = false;
/** A second version: the same files under a new name, as a release makes them. */
let next = false;
/** That version half rolled out: its worker is there, the page is still the first one's. */
let torn = false;
const asked = [];
const calls = [];
const PRIVATE = ['/api/threads', '/auth/me', '/oauth/authorize', '/connect/callback', '/mcp', '/.well-known/openid-configuration'];
const renamed = (text) => text.replaceAll(/\/assets\/index-/g, '/assets/v2-index-');
const server = Bun.serve({
  port: Number(process.env.PORT ?? 18720),
  hostname: '127.0.0.1',
  async fetch(req) {
    const { pathname } = new URL(req.url);
    asked.push(pathname);
    if (away) return new Response('away', { status: 503 });
    if (pathname.startsWith('/api/call/')) {
      calls.push([pathname.slice(10), await req.json()]);
      // As the server does while a command takes long: spaces first.
      return new Response('   {"ok":null}', { headers: { 'content-type': 'application/json' } });
    }
    if (PRIVATE.some((p) => pathname.startsWith(p))) return Response.json({ person });
    if (pathname.startsWith('/api')) return Response.json({ message: 'Sign in.', kind: 'signedOut' }, { status: 401 });
    const name = pathname.replace('/assets/v2-', '/assets/');
    const file = Bun.file(join(root, name.includes('.') ? name : 'index.html'));
    if (!(await file.exists())) return new Response('none', { status: 404 });
    const headers = {
      'content-type': file.type,
      'cache-control': pathname.startsWith('/assets/') ? 'public, max-age=31536000, immutable' : 'no-cache',
      vary: 'accept-encoding',
    };
    const page = !name.includes('.');
    if ((next && page) || ((next || torn) && name === '/service-worker.js')) {
      const text = renamed(await file.text());
      return new Response(name === '/service-worker.js' ? text.replace(/version:([`"'])/, 'version:$1v2') : text, { headers });
    }
    return new Response(file, { headers });
  },
});
const base = `http://127.0.0.1:${server.port}`;

const profile = mkdtempSync(join(tmpdir(), 'envelope-worker-'));
process.on('exit', () => rmSync(profile, { recursive: true, force: true }));
const context = await chromium.launchPersistentContext(profile, {
  // The whole browser, without a window: Playwright's small one shows no notifications.
  ...(process.env.CHROMIUM ? { executablePath: process.env.CHROMIUM } : { channel: 'chromium' }),
  // Without the desktop's bus the notifications stay in the browser: nobody at this computer is bothered
  // with them, and no desktop closes them while they are looked for.
  env: { ...process.env, DBUS_SESSION_BUS_ADDRESS: 'disabled:' },
  viewport: { width: 390, height: 844 },
  permissions: ['notifications'],
});
await context.grantPermissions(['notifications'], { origin: base });
const page = await context.newPage();
const errors = [];
page.on('pageerror', (e) => errors.push(e.message));

/** The page itself, with nothing of the app that would send messages of its own. */
const plain = async (path = '/') => {
  await page.goto(base + path);
  await page.evaluate(() => navigator.serviceWorker.getRegistration().then((r) => r ?? navigator.serviceWorker.register('/service-worker.js')));
  await page.evaluate(() => navigator.serviceWorker.ready.then(() => {}));
};
const worker = () => context.serviceWorkers().at(-1);
const kept = () =>
  page.evaluate(async () => {
    const all = {};
    for (const name of await caches.keys()) all[name] = (await (await caches.open(name)).keys()).map((r) => new URL(r.url).pathname);
    return all;
  });
const tell = (message) => page.evaluate((m) => navigator.serviceWorker.ready.then((r) => r.active.postMessage(m)), message);
const shown = () =>
  page.evaluate(async () =>
    (await (await navigator.serviceWorker.ready).getNotifications()).map(({ title, body, tag, silent, data }) => ({ title, body, tag, silent, data })),
  );

// ----- the app's files ---------------------------------------------------------------------

await plain();
await until(() => page.evaluate(() => !!navigator.serviceWorker.controller));
check('the first page is under its care at once', await page.evaluate(() => !!navigator.serviceWorker.controller));
const first = await kept();
const app = Object.keys(first).find((name) => name.startsWith('envelope-app-'));
check('the page, its script and its styles are kept', ['/', '/favicon-night.svg', '/favicon-day.svg'].every((p) => first[app]?.includes(p)) && first[app].some((p) => p.endsWith('.js')) && first[app].some((p) => p.endsWith('.css')));
check('other languages are not loaded for nothing', !first[app].some((p) => /\/(de|fr|ja|pl)-/.test(p)), first[app].join(' '));

for (const path of PRIVATE) {
  await page.evaluate((p) => fetch(p, { credentials: 'same-origin' }).then((r) => r.text()), path);
}
person = 'bert';
const answers = await page.evaluate((paths) => Promise.all(paths.map((p) => fetch(p).then((r) => r.text()))), PRIVATE);
check('answers for one person never reach the next', answers.every((a) => a.includes('bert')), answers.join(' '));
const everywhere = Object.values(await kept()).flat();
check('nothing private is in a cache', !everywhere.some((p) => /^\/(api|auth|oauth|connect|mcp|\.well-known|healthz|readyz|privacy|terms|changelog)/.test(p)), everywhere.join(' '));

asked.length = 0;
await page.goto(`${base}/oauth/authorize?client_id=x`);
check('a page of the sign-in comes from the server', asked.includes('/oauth/authorize'));
asked.length = 0;
await page.goto(`${base}/privacy`);
check('other pages come from the server', asked.includes('/privacy'));

await tell({ type: 'language', language: 'tr' });
check('the language in use is kept', await until(async () => Object.values(await kept()).flat().some((p) => /\/tr-/.test(p))));

away = true;
asked.length = 0;
const opened = await page.goto(`${base}/?open=thread&id=12`);
check('it opens without a server', opened?.ok() && opened.fromServiceWorker() && (await page.locator('#app').count()) === 1);
check('and asked for none of its files', !asked.some((p) => p === '/' || p.startsWith('/assets/') || p.endsWith('.svg')), asked.join(' '));
away = false;

// ----- notifications -------------------------------------------------------------------------

await plain('/privacy');
const cdp = await context.newCDPSession(page);
const registered = new Promise((resolve) => {
  cdp.on('ServiceWorker.workerRegistrationUpdated', ({ registrations }) => registrations[0] && resolve(registrations[0].registrationId));
});
await cdp.send('ServiceWorker.enable');
const registration = await registered;
const sent = (data) =>
  cdp.send('ServiceWorker.deliverPushMessage', { origin: base, registrationId: registration, data: typeof data === 'string' ? data : JSON.stringify(data) });
/** How many the worker has shown. Of one that is on its way to the screen, the browser knows nothing any more once somebody asks for all of them. */
const shows = () =>
  worker().evaluate(() => {
    if (self.shows === undefined) {
      self.shows = 0;
      const show = self.registration.showNotification.bind(self.registration);
      self.registration.showNotification = (...note) => show(...note).finally(() => self.shows++);
    }
    return self.shows;
  });
/** They reach the worker at the same moment, and are on the screen afterwards. */
const push = async (...all) => {
  const before = await shows();
  await Promise.all(all.map(sent));
  await until(async () => (await shows()) >= before + all.length);
};
const at = Date.now();
const mail = (id, more = {}) => ({ type: 'newMail', accountId: 1, count: 1, threads: [{ id, from: 'Maya Chen', subject: 'New flow', snippet: 'Have a look' }], silent: false, at, ...more });
const find = (tag) => until(async () => (await shown()).find((n) => n.tag === tag));

await tell({ type: 'person', person: 'anna' });
await until(async () => (await kept())['envelope-worker']?.includes('/person'));
await push(mail(812));
const one = await find('thread-812');
check('a message is shown', one?.title === 'Maya Chen' && one.body === 'New flow\nHave a look' && one.data.place.id === 812, JSON.stringify(one));
await push({ ...mail(1), count: 3, threads: [1, 2, 3].map((id) => ({ id, from: 'A', subject: `Subject ${id}`, snippet: null })) });
await find('mail-1');
await push({ ...mail(1), count: 2, threads: [4, 5].map((id) => ({ id, from: 'A', subject: `Subject ${id}`, snippet: null })) });
const many = await until(async () => (await shown()).find((n) => n.tag === 'mail-1' && n.data.count === 5));
check('several are counted together, in the language of the app', many?.title === '5 yeni ileti' || many?.title.startsWith('5 '), JSON.stringify(many));
check('with the newest four', many?.body === '• Subject 4\n• Subject 5\n• Subject 1\n• Subject 2', many?.body);
await push(...[1, 2].map((n) => ({ ...mail(2), accountId: 2, count: n + 1, threads: [{ id: 20 + n, from: 'A', subject: `Subject ${n}`, snippet: null }] })));
const both = (await shown()).find((n) => n.tag === 'mail-2');
check('two at the same moment are counted together as well', both?.data.count === 5 && both.data.subjects.length === 2, JSON.stringify(both));
await push({ type: 'reminder', eventId: 3, title: 'Product sync', start: Date.now() + 10 * 60_000 + 5000, location: 'Room 4', silent: false, at });
const soon = await until(async () => (await shown()).find((n) => n.tag?.startsWith('event-3-')));
check('a reminder says when and where', soon?.title === 'Product sync' && /10.* · Room 4$/.test(soon.body), soon?.body);
await push({ type: 'reminder', eventId: 4, title: 'Long ago', start: Date.now() - 3 * 3_600_000, location: null, silent: false, at });
const late = await until(async () => (await shown()).find((n) => n.tag?.startsWith('event-4-')));
check('one that comes late says when it began', /\d/.test(late?.body ?? '') && !late.body.includes('·'), late?.body);
await push({ type: 'taskDue', taskId: 7, title: 'Water the plants', dueAt: Date.now() - 1000, silent: true, at });
check('a task is due, without a sound', (await find('task-7'))?.silent === true);
await push({ type: 'followUp', threadId: 9, subject: 'Offer', silent: true, at });
check('a follow-up', (await find('follow-up-9'))?.body.startsWith('Offer\n'));
await push({ type: 'sendFailed', outboxId: 4, error: 'Refused.', silent: true, at });
check('a message that was not sent', (await find('outbox-4'))?.body === 'Refused.');
await push({ type: 'sendUnclear', outboxId: 5, subject: 'Offer', silent: true, at });
check('one that may have been sent', (await find('outbox-5'))?.body.startsWith('Offer\n'));
const before = (await shown()).length;
await push({ type: 'fromTomorrow', at });
await push('not json');
check('one it does not know is shown all the same', await until(async () => (await shown()).length > before));

// What was read on another device or is done goes with the next one that is shown.
await push(mail(820), mail(821, { at: at + 9000 }), { type: 'taskDue', taskId: 8, title: 'Call', dueAt: at, silent: true, at });
for (const tag of ['thread-820', 'thread-821', 'task-8']) await find(tag);
const names = [{ mail: 820 }, { mail: 821 }, { mail: null }, { task: 8 }, { followUp: 9 }].map((name) => JSON.stringify(name));
await push({ ...mail(1, { gone: names, at: at + 5000 }), count: 2, threads: [6, 7].map((id) => ({ id, from: 'A', subject: `Subject ${id}`, snippet: null })) });
const left = await until(async () => {
  const tags = (await shown()).map((n) => n.tag);
  return !tags.some((tag) => ['thread-820', 'task-8', 'follow-up-9', 'mail-2'].includes(tag)) && tags;
});
check('what nobody needs any more goes', !!left, JSON.stringify((await shown()).map((n) => n.tag)));
check('what came later stays, and the rest', ['thread-821', 'thread-812', 'task-7', 'outbox-4'].every((tag) => left?.includes(tag)), JSON.stringify(left));
const anew = (await shown()).find((n) => n.tag === 'mail-1');
check('those that are gone are not counted in', anew?.data.count === 2 && anew.body === '• Subject 6\n• Subject 7', JSON.stringify(anew));

/** A click on a notification, as the browser tells the worker of it. */
const click = (tag, action = '') =>
  worker().evaluate(
    async ([tag, action]) => {
      const [notification] = await self.registration.getNotifications({ tag });
      if (!notification) return 'none';
      // openWindow needs a real click: what it was asked is enough here.
      self.clients.openWindow = async (url) => ((self.opened = url), null);
      self.opened = null;
      const e = new NotificationEvent('notificationclick', { notification, action });
      const waits = [];
      e.waitUntil = (work) => waits.push(work);
      self.dispatchEvent(e);
      await Promise.all(waits);
      return self.opened;
    },
    [tag, action],
  );
calls.length = 0;
await click('thread-812', 'archive');
check('Archive on a notification archives', JSON.stringify(calls) === '[["archive_from_inbox",{"threadIds":[812]}]]', JSON.stringify(calls));
calls.length = 0;
await click('task-7', 'complete');
check('Mark as Done on a task does it', JSON.stringify(calls) === '[["task_complete",{"id":7,"completed":true}]]', JSON.stringify(calls));
await push(mail(813));
await find('thread-813');
check('a click opens the conversation', (await click('thread-813')) === '/?open=thread&id=813');
const start = soon.data.place.start;
check('a click on a reminder opens the event', (await click(soon.tag)) === `/?open=event&id=3&start=${start}`);
away = true;
await push(mail(814));
await find('thread-814');
const instead = await click('thread-814', 'archive');
check('a button without a server opens the conversation instead', instead === '/?open=thread&id=814', instead);
away = false;

await push(mail(815));
await find('thread-815');
await tell({ type: 'person', person: 'bert' });
check('the next person sees nothing of the one before', await until(async () => (await shown()).length === 0));
await push(mail(816));
await find('thread-816');
await tell({ type: 'sign-out' });
check('signing out takes them away', await until(async () => (await shown()).length === 0));
check('and who it was', !(await kept())['envelope-worker'].includes('/person'));

// ----- a new version ---------------------------------------------------------------------------

const update = () => page.evaluate(() => navigator.serviceWorker.getRegistration().then((r) => r.update().then(() => true, () => false)));
const waiting = () => page.evaluate(() => navigator.serviceWorker.getRegistration().then((r) => !!r.waiting));
const settled = () => page.evaluate(() => navigator.serviceWorker.getRegistration().then((r) => !r.installing));
torn = true;
asked.length = 0;
await update();
await until(settled);
check('a release half rolled out is looked at', asked.includes('/service-worker.js') && asked.includes('/'), asked.join(' '));
check('and not taken: its page would be of another version', !(await waiting()));
torn = false;
next = true;
asked.length = 0;
await update();
check('a new version waits', await until(waiting));
const again = asked.filter((p) => p.endsWith('.woff2'));
check('what did not change is not loaded again', again.length === 0, again.join(' '));
const old = await page.goto(`${base}/`);
check('the old one still opens the app', old.fromServiceWorker() && !(await old.text()).includes('/assets/v2-index-'));
// The browser lets the one before go once it is idle. Asked while that is still busy with the page, it waits for half
// a minute, and with a debugger at the worker, as here, for ever: then the next page never opens. People have none.
await page.waitForTimeout(1500);
await page.evaluate(() => navigator.serviceWorker.getRegistration().then((r) => r.waiting.postMessage({ type: 'take-over' })));
const taken = await until(async () => !(await waiting()), 20000);
const fresh = await page.goto(`${base}/`);
const isNew = (await fresh.text()).includes('/assets/v2-index-');
check('until it is told to take over', taken && fresh.fromServiceWorker() && isNew, JSON.stringify({ taken, worker: fresh.fromServiceWorker(), isNew }));
const caches = Object.keys(await kept()).filter((name) => name.startsWith('envelope-app-'));
check('the version before is still there for its windows', caches.length === 2, caches.join(' '));

// One of Svelte's is known: of the version made up here only the first file has another name, so what that
// loads brings the app along a second time. A real one has other names for everything that changed.
if (errors.length) console.log(`(page errors: ${[...new Set(errors)].join('; ').slice(0, 300)})`);
await context.close();
server.stop(true);
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
