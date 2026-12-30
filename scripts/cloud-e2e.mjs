// Acceptance test of Envelope Cloud: the real service with its database, its store and a mail
// server of its own, used the way browsers, a second device and AI agents use it.
//
//   bun run build:web && cargo build -p envelope-server && bun scripts/cloud-e2e.mjs
//   ENVELOPE_URL=https://envelope.example.com ENVELOPE_INVITE=code bun scripts/cloud-e2e.mjs
//
// The second form makes an account on a running server, checks what needs no mail server, and
// deletes the account again. Needs dovecot, radicale, python3 with aiosmtpd and PostgreSQL's
// programs; CHROMIUM=/path/to/chromium uses a system browser. JOBS=1 does everything one after
// the other, PART=2 only the second half.
import { spawn, spawnSync } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync } from 'node:fs';
import { connect } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { chromium, webkit } from 'playwright';
import { inParts } from './parts.mjs';
import { Hand } from './walk.mjs';

const repo = new URL('..', import.meta.url).pathname;
const remote = process.env.ENVELOPE_URL?.replace(/\/$/, '') ?? null;
const PORT = Number(process.env.PORT ?? 18900);

// Mail of agents waits for a while, and machines die meanwhile: that is the first half. The second is all the
// rest. They run at once, each with servers of its own.
const [WAITING, REST] = [1, 2];
if (!remote && !process.env.PART && process.env.JOBS !== '1') {
  await inParts(import.meta.url, [WAITING, REST], 2, (i) => ({ PORT: String(PORT + i * 200) }));
}
const part = Number(process.env.PART ?? 0);
const base = remote ?? `http://localhost:${PORT}`;
const invite = process.env.ENVELOPE_INVITE ?? 'dev';
const ports = { IMAP_PORT: PORT + 10, IMAPS_PORT: PORT + 11, SMTP_PORT: PORT + 12, DAV_PORT: PORT + 13, SIEVE_PORT: PORT + 14 };

// ----- the servers -----------------------------------------------------------------

const root = mkdtempSync(join(tmpdir(), 'envelope-cloud-e2e-'));
const running = new Set();
function start(command, args, env, log) {
  const child = spawn(command, args, { cwd: repo, env: { ...process.env, ...env }, stdio: ['ignore', 'pipe', 'pipe'] });
  child.output = '';
  for (const stream of [child.stdout, child.stderr]) {
    stream.on('data', (d) => {
      child.output = (child.output + d).slice(-20_000);
      if (process.env.VERBOSE) process.stderr.write(`[${log}] ${d}`);
    });
  }
  child.ended = new Promise((r) => child.on('exit', (code) => (running.delete(child), r(code))));
  running.add(child);
  return child;
}
const startCloud = () =>
  start('scripts/devserver/cloud.sh', [], {
    PORT: String(PORT),
    ENVELOPE_CLOUD_DIR: join(root, 'cloud'),
    ENVELOPE_SERVER_BIN: process.env.ENVELOPE_SERVER_BIN ?? join(process.env.CARGO_TARGET_DIR ?? join(repo, 'target'), 'debug/envelope-server'),
    // Attempts from one address are limited; this test makes many.
    ENVELOPE_LOG: process.env.ENVELOPE_LOG ?? 'info',
    // Instead of a minute. Only a server built for tests listens to it.
    ENVELOPE_TEST_AGENTS_MAIL_WAITS: '20',
    // Made up: enough to see where a sign-in would go, and that the secret stays here.
    ENVELOPE_GOOGLE_CLIENT_ID: 'test-client',
    ENVELOPE_GOOGLE_CLIENT_SECRET: 'test-secret',
  }, 'cloud');
async function stop(child) {
  child.kill('SIGTERM');
  const late = setTimeout(() => child.kill('SIGKILL'), 90_000);
  const code = await child.ended;
  clearTimeout(late);
  return code;
}
async function up(path = '/readyz', seconds = 40) {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(200)) {
    const r = await fetch(base + path).catch(() => null);
    if (r?.ok) return;
  }
  throw new Error(`${base}${path} did not come up\n${cloud?.output.slice(-3000) ?? ''}`);
}
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let cloud = null;
let mail = null;
if (!remote) {
  mkdirSync(join(root, 'mail'));
  mail = start('scripts/devserver/run.sh', [], { ...Object.fromEntries(Object.entries(ports).map(([k, v]) => [k, String(v)])), ENVELOPE_DEVSERVER_DIR: join(root, 'mail') }, 'mail');
  cloud = startCloud();
}

// Stopped in the middle, it leaves no servers and no files.
for (const signal of ['SIGINT', 'SIGTERM']) {
  process.on(signal, async () => {
    await Promise.race([Promise.all([...running].map(stop)), sleep(3_000)]);
    rmSync(root, { recursive: true, force: true });
    process.exit(130);
  });
}

// ----- the test --------------------------------------------------------------------

let failed = 0;
const times = {};
async function step(name, run, half) {
  if (part && half && part !== half) return;
  const began = performance.now();
  try {
    await run();
    console.log(`ok   ${name}  (${Math.round(performance.now() - began)} ms)`);
  } catch (e) {
    failed++;
    console.log(`FAIL ${name}\n     ${String(e.message ?? e).split('\n').slice(0, 6).join('\n     ')}`);
  }
}
function same(actual, expected, what) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) throw new Error(`${what}: ${JSON.stringify(actual)}, not ${JSON.stringify(expected)}`);
}
function truth(value, what) {
  if (!value) throw new Error(what);
}
async function until(check, what, seconds = 30) {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(150)) {
    const value = await check();
    if (value) return value;
  }
  throw new Error(`${typeof what === 'function' ? what() : what} (after ${seconds} s)`);
}

/** What there is of a person on the server's disk and in its store. */
function leftOf(id) {
  return ['cloud/data', 'cloud/store'].flatMap((dir) => {
    const names = existsSync(join(root, dir)) ? readdirSync(join(root, dir)) : [];
    // With what is in it, for whoever has to find out why.
    return names.filter((name) => name.includes(id)).map((name) => [`${dir}/${name}`, ...readdirSync(join(root, dir, name), { recursive: true })].join(' '));
  });
}

/** Where the accounts database listens. */
const socket = () => readFileSync(join(root, 'cloud/run/socket'), 'utf8').trim();

/** The rows of the accounts database that have one of these in them. */
function rowsOf(...words) {
  const dump = spawnSync('pg_dump', ['-h', socket(), '-U', 'envelope', '--data-only', 'envelope'], { maxBuffer: 1 << 28 });
  same(dump.status, 0, `pg_dump: ${dump.error ?? dump.stderr}`);
  return dump.stdout.toString().split('\n').filter((line) => words.some((word) => line.includes(word)));
}

/** The server's own process: what `cloud` started is the script around it. */
function serverPid() {
  const pid = Number(readFileSync(join(root, 'cloud/run/server.pid'), 'utf8'));
  truth(pid > 1, 'which process is the server?');
  return pid;
}

/** A command of whoever runs the server: beside it and with its environment, as on the machine. */
function operator(...args) {
  const pid = serverPid();
  const env = Object.fromEntries(readFileSync(`/proc/${pid}/environ`, 'utf8').split('\0').filter(Boolean).map((v) => [v.slice(0, v.indexOf('=')), v.slice(v.indexOf('=') + 1)]));
  const { status, stdout, stderr } = spawnSync(`/proc/${pid}/exe`, args, { env, encoding: 'utf8', timeout: 30_000 });
  return { status, says: stdout + stderr, of: (id) => stdout.split('\n').find((line) => line.startsWith(id)) };
}

/** How often Sam, whose mail nobody fetches, was given a message. */
function delivered(subject) {
  const dir = join(root, 'mail/home/sam@envelope.test/Maildir/new');
  return existsSync(dir) ? readdirSync(dir).filter((name) => readFileSync(join(dir, name), 'latin1').includes(`Subject: ${subject}`)).length : 0;
}

/** The store takes nothing more of a person, as if it were in trouble. Gives back what ends that. */
function trouble(id) {
  const place = join(root, 'cloud/store', id);
  const places = [place, ...readdirSync(place, { recursive: true }).map((name) => join(place, name))].filter((path) => statSync(path).isDirectory());
  for (const path of places) chmodSync(path, 0o500);
  return () => places.forEach((path) => existsSync(path) && chmodSync(path, 0o700));
}

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined });

/** A browser of its own (cookies, passkeys) at the server's origin, asking its routes as the app does. */
async function device(credentials = []) {
  // `/privacy` has the server's origin and none of the app, which would do things of its own. Its policy
  // lets it ask for nothing, though.
  const context = await browser.newContext({ bypassCSP: true, locale: 'en-US' });
  const page = await context.newPage();
  const cdp = await context.newCDPSession(page);
  await cdp.send('WebAuthn.enable');
  const { authenticatorId } = await cdp.send('WebAuthn.addVirtualAuthenticator', {
    options: { protocol: 'ctap2', transport: 'internal', hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true },
  });
  for (const credential of credentials) await cdp.send('WebAuthn.addCredential', { authenticatorId, credential });
  await page.goto(`${base}/privacy`);
  const ask = (method, path, body, headers = {}) =>
    page.evaluate(
      async ([method, path, body, headers]) => {
        const r = await fetch(path, { method, headers: body === undefined ? headers : { 'content-type': 'application/json', ...headers }, body: body === undefined ? undefined : JSON.stringify(body) });
        const text = await r.text();
        let json = null;
        try {
          json = JSON.parse(text);
        } catch {
          /* not JSON */
        }
        return { status: r.status, json, text: json ? '' : text.slice(0, 300) };
      },
      [method, path, body, headers],
    );
  const call = async (command, args = {}) => {
    const r = await ask('POST', `/api/call/${command}`, args);
    if (r.status !== 200) throw new Error(`${command}: ${r.status} ${JSON.stringify(r.json ?? r.text)}`);
    if (r.json.err) throw Object.assign(new Error(`${command}: ${r.json.err.message}`), r.json.err);
    return r.json.ok;
  };
  /** The two halves of a passkey ceremony, with the browser's own part in between. */
  const passkey = (kind, first = {}) =>
    page.evaluate(
      async ([kind, first]) => {
        const post = async (path, body) => {
          const r = await fetch(path, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
          const json = await r.json().catch(() => null);
          if (!r.ok) throw new Error(`${path}: ${r.status} ${JSON.stringify(json)}`);
          return json;
        };
        const { id, options } = await post(`/api/passkeys/${kind}/start`, first);
        const credential =
          kind === 'sign-in'
            ? await navigator.credentials.get({ publicKey: PublicKeyCredential.parseRequestOptionsFromJSON(options.publicKey) })
            : await navigator.credentials.create({ publicKey: PublicKeyCredential.parseCreationOptionsFromJSON(options.publicKey) });
        return post(`/api/passkeys/${kind}/finish`, { id, credential: credential.toJSON() });
      },
      [kind, first],
    );
  /** Collects the events of the mailbox in the page. */
  const listen = () =>
    page.evaluate(() => {
      window.heard = [];
      window.listening?.close();
      const source = (window.listening = new EventSource('/api/events?tz=Europe/Istanbul'));
      for (const kind of ['hello', 'engine', 'setting', 'reset', 'bye']) source.addEventListener(kind, (e) => window.heard.push({ kind, data: JSON.parse(e.data) }));
      return new Promise((ok, no) => {
        source.addEventListener('hello', ok, { once: true });
        setTimeout(() => no(new Error('no hello')), 15_000);
      });
    });
  const heard = (kind, type) => page.evaluate(([kind, type]) => window.heard.filter((e) => e.kind === kind && (!type || e.data.type === type)), [kind, type]);
  const credentialsHere = async () => (await cdp.send('WebAuthn.getCredentials', { authenticatorId })).credentials;
  return { context, page, ask, call, passkey, listen, heard, credentialsHere };
}

const inbox = { mailbox: { kind: 'unified', role: 'inbox' }, offset: 0, limit: 50 };
let first, second, other, account, session, draft;

try {
  await step('the service comes up', async () => {
    await up();
    if (remote) return;
    const answers = (port) =>
      new Promise((r) => {
        const socket = connect({ host: '127.0.0.1', port }, () => (socket.destroy(), r(true)));
        socket.on('error', () => r(false));
      });
    const itSaid = () => {
      const log = join(root, 'mail/dovecot.log');
      return `${existsSync(log) ? readFileSync(log, 'utf8') : ''}${mail.output}`.trim().split('\n').slice(-4).join('\n');
    };
    for (const name of ['IMAPS_PORT', 'SMTP_PORT', 'DAV_PORT']) await until(() => answers(ports[name]), () => `the mail server does not answer at ${name}\n${itSaid()}`, 60);
  });

  await step('nobody gets in without signing in, an invitation, or from another site', async () => {
    first = await device();
    same((await first.ask('GET', '/api/session')).status, 401, 'session');
    same((await first.ask('POST', '/api/call/threads', { query: inbox })).status, 401, 'threads');
    same((await first.ask('GET', '/api/devices')).status, 401, 'devices');
    for (const bad of [undefined, 'wrong']) {
      const r = await first.ask('POST', '/api/passkeys/sign-up/start', { name: 'Eve', invite: bad });
      same(r.status, 403, `sign-up with the invitation ${bad}`);
    }
    const cross = await fetch(`${base}/api/session/sign-out`, { method: 'POST', headers: { origin: 'https://evil.example', 'sec-fetch-site': 'cross-site' } });
    same(cross.status, 403, 'a request of another site');
  });

  await step('an account is made with a passkey', async () => {
    session = await first.passkey('sign-up', { name: 'Alex Morgan', invite });
    same(session.user.name, 'Alex Morgan', 'name');
    const cookies = await first.context.cookies();
    const cookie = cookies.find((c) => c.name.endsWith('envelope'));
    truth(cookie?.httpOnly && cookie.sameSite === 'Lax', 'the cookie is not protected');
    if (base.startsWith('https')) truth(cookie.name === '__Host-envelope' && cookie.secure, 'the cookie is not bound to the host');
    same((await first.ask('GET', '/api/session')).json.user.id, session.user.id, 'who is signed in');
    await first.listen();
  });

  await step('a new mailbox answers, and quickly', async () => {
    same(await first.call('accounts'), [], 'accounts');
    const ms = await first.page.evaluate(async () => {
      const out = [];
      for (let i = 0; i < 30; i++) {
        const began = performance.now();
        await (await fetch('/api/call/folders', { method: 'POST', body: '{}' })).text();
        out.push(performance.now() - began);
      }
      return out.sort((a, b) => a - b);
    });
    times['a call, median'] = ms[15];
    times['a call, slowest of 30'] = ms[29];
  });

  await step("Google's page is asked for with the server's client, whose secret stays here", async () => {
    if (remote) return;
    truth((await first.ask('GET', '/api/session/methods')).json.google, 'Google is not offered');
    const { json } = await first.ask('POST', '/api/connect/google', { hint: null });
    const url = new URL(json.url);
    same(
      [url.host, url.searchParams.get('client_id'), url.searchParams.get('redirect_uri')],
      ['accounts.google.com', 'test-client', `${base}/connect/callback`],
      'the page',
    );
    const told = [json, (await first.ask('POST', '/api/call/oauth_client_get', { provider: 'google' })).json];
    truth(!JSON.stringify(told).includes('test-secret'), `the secret is told: ${JSON.stringify(told)}`);
  }, REST);

  await step('the server does not reach into private networks', async () => {
    if (!remote) return; // here it may, for the mail server on this computer
    for (const host of ['127.0.0.1', '169.254.169.254', 'localhost', '10.0.0.1', '[::1]']) {
      const config = { auth: 'password', imap: { host, port: 993, security: 'tls', username: '' }, smtp: { host, port: 465, security: 'tls', username: '' }, caldavUrl: null, carddavUrl: null, acceptInvalidCerts: true, saveSentCopy: null, bodySyncDays: null };
      const began = Date.now();
      await first.call('account_add_password', { input: { email: 'x@example.com', name: 'x', provider: 'generic', password: 'x', config } }).then(
        () => { throw new Error(`${host} was reached`); },
        (e) => truth(e.kind, `${host}: ${e.message}`),
      );
      truth(Date.now() - began < 5000, `${host}: refused only after a while, as if it had been tried`);
    }
    await first.call('calendar_subscribe', { url: 'http://169.254.169.254/latest/meta-data/' }).then(
      () => { throw new Error('the metadata service was read'); },
      () => {},
    );
  });

  if (!remote) {
    await step('a mail account is added and its mail arrives', async () => {
      const server = (port, security) => ({ host: '127.0.0.1', port, security, username: '' });
      // The app is open meanwhile, and does not say that everything is read before anything is there,
      // though what it asks for is answered late, the list last.
      const app = await first.context.newPage();
      await app.route('**/api/call**', async (route) => {
        const asked = `${route.request().url()} ${route.request().postData()}`;
        const response = await route.fetch();
        await sleep(/\bthreads\b/.test(asked) ? 700 : /\baccounts\b/.test(asked) ? 400 : 0);
        await route.fulfill({ response });
      });
      await app.addInitScript(() => {
        window.saidNone = 0;
        new MutationObserver(() => (window.saidNone += /all caught up/i.test(document.body?.innerText) ? 1 : 0)).observe(document, { subtree: true, childList: true, characterData: true });
      });
      await app.goto(`${base}/`);
      await app.locator('.first input[type="email"]').waitFor();
      const began = performance.now();
      account = await first.call('account_add_password', {
        input: {
          email: 'alex@envelope.test', name: 'Alex Morgan', provider: 'generic', password: 'password',
          config: { auth: 'password', imap: server(ports.IMAPS_PORT, 'tls'), smtp: server(ports.SMTP_PORT, 'none'), caldavUrl: `http://127.0.0.1:${ports.DAV_PORT}/`, carddavUrl: `http://127.0.0.1:${ports.DAV_PORT}/`, acceptInvalidCerts: true, saveSentCopy: null, bodySyncDays: null },
        },
      });
      const page = await until(async () => {
        const page = await first.call('threads', { query: inbox });
        return page.items.length > 4 ? page : null;
      }, 'no mail in the inbox');
      times['first mail after adding the account'] = performance.now() - began;
      truth(page.items[0].subject, 'a conversation without a subject');
      truth((await first.heard('engine')).length > 0, 'no events were heard');
      await until(async () => (await first.call('calendars')).length > 0, 'no calendars');
      await app.locator('.row.letter .sub').first().waitFor();
      same(await app.evaluate(() => window.saidNone), 0, 'times it said that there is nothing to read');
      await app.unrouteAll({ behavior: 'ignoreErrors' });
      await app.close();
    });

    await step('a second device signs in and sees the same mailbox', async () => {
      second = await device(await first.credentialsHere());
      const s = await second.passkey('sign-in');
      same(s.user.id, session.user.id, 'person');
      truth(s.device !== session.device, 'the devices are one');
      await second.listen();
      const [a, b] = await Promise.all([first.call('threads', { query: inbox }), second.call('threads', { query: inbox })]);
      same(b.items.map((t) => t.id), a.items.map((t) => t.id), 'conversations');
      const devices = (await first.ask('GET', '/api/devices')).json;
      same(devices.length, 2, 'devices');
    });

    await step('what one device does, the other hears of at once', async () => {
      const { items } = await first.call('threads', { query: inbox });
      const began = performance.now();
      const thread = items.find((t) => t.unreadCount > 0) ?? items[0];
      await second.page.evaluate(() => (window.heard = []));
      await first.call('set_flags', { threadIds: [thread.id], messageIds: [], change: { flagged: !thread.flagged } });
      await until(async () => (await second.heard('engine', 'mailChanged')).some((e) => e.data.threadIds?.includes(thread.id) || !e.data.threadIds?.length), 'the other device heard nothing', 5);
      times['a change reaches the other device'] = performance.now() - began;
      same((await second.call('thread', { id: thread.id })).thread.flagged, !thread.flagged, 'star');
      await first.call('settings_set', { key: 'density', value: 'compact' });
      await until(async () => (await second.heard('setting')).some((e) => e.data.key === 'density' && e.data.from === session.device), 'the setting did not arrive', 5);
    });

    await step('a draft written on two devices at once loses no words', async () => {
      const text = (html, writer, seen) => ({ accountId: account.id, to: [], cc: [], bcc: [], subject: 'Two hands', html, attachments: [], writer, seen });
      const save = (device, id, data) => device.call('save_draft', { id, data, upload: false });
      await second.page.evaluate(() => (window.heard = []));
      const id = await save(first, null, text('<p>From the laptop</p>', 'laptop', 0));
      await until(async () => (await second.heard('engine', 'draftChanged')).some((e) => e.data.draftId === id && e.data.writer === 'laptop'), 'the other device heard nothing', 5);
      const { updatedAt } = await second.call('draft', { id });
      same(await save(second, id, text('<p>From the phone</p>', 'phone', updatedAt)), id, 'the draft written on');
      const own = await save(first, id, text('<p>From the laptop, too</p>', 'laptop', 0));
      const drafts = (await first.call('drafts')).filter((d) => d.data.subject === 'Two hands');
      same(drafts.map((d) => [d.id, d.data.html]).sort(), [[id, '<p>From the phone</p>'], [own, '<p>From the laptop, too</p>']].sort(), 'drafts');
      for (const d of drafts) await first.call('delete_draft', { id: d.id });
    }, REST);

    await step('mail with a file is written, sent and received', async () => {
      const file = await first.page.evaluate(async () => {
        const r = await fetch(`/api/files?name=${encodeURIComponent('../../etc/plan ✓.txt')}`, { method: 'POST', body: 'the plan' });
        return { status: r.status, ...(await r.json()) };
      });
      // The server takes no files when less than a tenth of its disk is free.
      same([file.status, file.message], [200, undefined], 'a file was not taken (is the disk of this computer full?)');
      // One name behind the id, whatever was sent as one, and none that leads anywhere.
      truth(/^upload:[\w-]+\/(?!\.\.?$)[^/\\]+$/.test(file.path), `path ${file.path}`);
      const data = { accountId: account.id, to: [{ name: 'Sam', email: 'sam@envelope.test' }, { name: 'Alex', email: 'alex@envelope.test' }], cc: [], bcc: [], subject: `Cloud ${Date.now()}`, html: '<p>From the cloud</p>', attachments: [{ filename: file.filename, mimeType: file.mimeType, size: file.size, path: file.path }] };
      await first.call('send', { draftId: null, data, delayMs: 0, sendAt: null });
      const thread = await until(async () => (await second.call('threads', { query: { ...inbox, mailbox: { kind: 'everything' }, search: `subject:"${data.subject}"` } })).items[0], 'the message did not come back', 45);
      const detail = await second.call('thread', { id: thread.id });
      const message = detail.messages.find((m) => m.attachments.length);
      truth(message, 'the file is missing');
      const got = await second.page.evaluate(async (id) => {
        const r = await fetch(`/api/attachments/${id}`);
        return { text: await r.text(), type: r.headers.get('content-type'), sniff: r.headers.get('x-content-type-options') };
      }, message.attachments[0].id);
      same(got.text, 'the plan', 'content');
      same(got.sniff, 'nosniff', 'sniffing');
    }, REST);

    // The app itself, whose pages have rules of their own (web.rs): what they stop is an error in here.
    for (const [name, start] of [['Chromium', async () => browser], ['WebKit', async () => webkit.launch()]]) {
      const engine = await start().catch(() => null);
      if (!engine) {
        console.log(`     (${name} is not installed: the app is not tested in it)`);
        continue;
      }
      await step(`the app opens a message and writes one, in ${name}`, async () => {
        const context = await engine.newContext({ storageState: await first.context.storageState(), locale: 'en-US' });
        const page = await context.newPage();
        const said = [];
        // WebKit does not know this part of the viewport, and says no when the app asks whether it may listen in a
        // frame without scripts (frames.ts). Sizes that change once more while they are looked at are told in the
        // next frame.
        const usual = /"interactive-widget" not recognized|Blocked script execution in 'about:blank'|^ResizeObserver loop /;
        page.on('pageerror', (e) => usual.test(e.message) || said.push(`error: ${e.message}`));
        page.on('console', (m) => (m.type() === 'error' || /content.security.policy|trusted/i.test(m.text())) && !usual.test(m.text()) && said.push(`${m.type()}: ${m.text()}`));
        try {
          const began = performance.now();
          const w = new Hand(page);
          page.setDefaultTimeout(12_000);
          await page.goto(`${base}/`);
          await page.locator('.row.letter .sub').first().waitFor();
          times[`the app shows the inbox, ${name}`] = performance.now() - began;
          await w.open((await w.subjects())[0]);
          await until(async () => (await w.words('.page:not(.writer) .said:last-of-type .what')).trim(), 'the message is empty', 10);
          await w.write('sam@envelope.test', `Written in ${name}`, 'A line from the app');
          const written = await until(
            async () => (await first.call('drafts')).find((d) => d.data.subject === `Written in ${name}` && d.data.html.includes('A line from the app')),
            'the draft did not reach the server',
          );
          await first.call('delete_draft', { id: written.id });
        } catch (e) {
          throw new Error([String(e.message).split('\n')[0], ...said].join('\n'));
        } finally {
          await context.close();
          if (engine !== browser) await engine.close();
        }
        same(said, [], 'what the browser complained about');
      }, REST);
    }

    await step("the server's own files are out of reach", async () => {
      for (const path of ['/etc/passwd', 'upload:../../etc/passwd', `${root}/cloud/key`, 'file:///etc/passwd']) {
        await first.call('file_open', { path }).then(
          () => { throw new Error(`${path} was opened`); },
          (e) => truth(e.kind === 'invalid' || e.kind === 'notFound', `${path}: ${e.kind}`),
        );
        await first.call('folder_export', { id: 1, path: '/tmp/envelope-escape.mbox' }).catch(() => {});
        truth(!existsSync('/tmp/envelope-escape.mbox'), 'a file was written outside');
      }
    }, REST);

    await step('somebody else reaches nothing of it', async () => {
      other = await device();
      const s = await other.passkey('sign-up', { name: 'Mallory', invite });
      truth(s.user.id !== session.user.id, 'one person for two');
      same(await other.call('accounts'), [], 'accounts');
      same((await other.call('threads', { query: inbox })).total, 0, 'conversations');
      const { items } = await first.call('threads', { query: { ...inbox, filter: { attachments: true } } });
      const detail = items.length ? await first.call('thread', { id: items[0].id }) : null;
      const attachment = detail?.messages.flatMap((m) => m.attachments)[0];
      if (attachment) same((await other.ask('GET', `/api/attachments/${attachment.id}`)).status, 404, 'an attachment by its id');
      const { json: devices } = await first.ask('GET', '/api/devices');
      same((await other.ask('DELETE', `/api/devices/${devices[0].id}`)).status, 404, "somebody else's device");
    }, REST);

    await step('a calendar with a sign-in of its own is connected in the app, where it is missing', async () => {
      const dav = `http://127.0.0.1:${ports.DAV_PORT}/`;
      const made = await fetch(`${dav}AB12345/kept-apart/`, {
        method: 'MKCALENDAR',
        headers: { authorization: `Basic ${btoa('AB12345:calendar')}`, 'content-type': 'application/xml' },
        body: '<C:mkcalendar xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav"><D:set><D:prop><D:displayname>Kept apart</D:displayname></D:prop></D:set></C:mkcalendar>',
      });
      same(made.status, 201, 'the calendar on the server');
      const server = (port, security) => ({ host: '127.0.0.1', port, security, username: '' });
      const config = { auth: 'password', imap: server(ports.IMAPS_PORT, 'tls'), smtp: server(ports.SMTP_PORT, 'none'), caldavUrl: dav, carddavUrl: null, acceptInvalidCerts: true, saveSentCopy: null, bodySyncDays: null };
      const { id } = await other.call('account_add_password', { input: { email: 'mia@envelope.test', name: 'Mia', provider: 'generic', password: 'password', config } });
      const app = await other.context.newPage();
      try {
        await app.goto(`${base}/`);
        app.setDefaultTimeout(12_000);
        const w = new Hand(app);
        await app.locator('.lens').first().waitFor();
        await w.calendar();
        await w.click('.cal .which');
        await w.click('.card button', 'Connect its calendar');
        await app.getByLabel('User name', { exact: true }).fill('AB12345');
        const password = app.locator('.acc.on input[type="password"]').first();
        await password.fill('password');
        await w.key('Enter');
        await w.sees('.acc.on', 'The calendar server didn’t accept this user name and password.');
        await password.fill('calendar');
        await w.key('Enter');
        await w.toast('are on their way');
        await until(async () => (await other.call('calendars')).some((c) => c.name === 'Kept apart'), 'its calendar has not come');
        await w.calendar();
        await w.click('.cal .which');
        await w.gone('.card button', 'Connect its calendar');
        // The only one of an account bears its name.
        await app.locator('.card .onoff', { hasText: 'Envelope' }).waitFor();
        const [mia] = await other.call('accounts');
        same([mia.config.davUsername, mia.hasCalendar, mia.hasContacts, mia.davRefused ?? false], ['AB12345', true, true, false], 'the account');
      } finally {
        await app.close();
        await other.call('account_remove', { id });
      }
    }, REST);
  }

  // ----- agents ----------------------------------------------------------------------

  const mcp = async (token, method, params = {}, version = '2025-11-25') => {
    const r = await fetch(`${base}/mcp`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', accept: 'application/json, text/event-stream', 'mcp-protocol-version': version, ...(token ? { authorization: `Bearer ${token}` } : {}) },
      body: JSON.stringify({ jsonrpc: '2.0', id: 1, method, params }),
    });
    const text = await r.text();
    const data = text.startsWith('{') ? text : text.split('\n').filter((l) => l.startsWith('data:')).map((l) => l.slice(5)).pop();
    let json = null;
    try {
      json = JSON.parse(data);
    } catch {
      /* an empty answer */
    }
    return { status: r.status, json, challenge: r.headers.get('www-authenticate') };
  };

  await step('an agent without a token is told where to get one', async () => {
    const r = await mcp(null, 'tools/list');
    same(r.status, 401, 'status');
    const where = /resource_metadata="([^"]+)"/.exec(r.challenge ?? '')?.[1];
    truth(where?.startsWith(base), `challenge: ${r.challenge}`);
    const resource = await (await fetch(where)).json();
    same(resource.resource, `${base}/mcp`, 'resource');
    const server = await (await fetch(`${resource.authorization_servers[0].replace(/\/$/, '')}/.well-known/oauth-authorization-server`)).json();
    truth(server.client_id_metadata_document_supported && server.registration_endpoint, 'no way to register');
    same(server.code_challenge_methods_supported, ['S256'], 'PKCE');
  }, REST);

  let agent;
  await step('an agent signs in with OAuth and is held to what was allowed', async () => {
    const redirect = `http://127.0.0.1:${PORT + 99}/callback`;
    const registered = await (await fetch(`${base}/oauth/register`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ client_name: 'Test agent', redirect_uris: [redirect], token_endpoint_auth_method: 'none' }) })).json();
    truth(registered.client_id, JSON.stringify(registered));
    const verifier = randomBytes(32).toString('base64url');
    const query = new URLSearchParams({ response_type: 'code', client_id: registered.client_id, redirect_uri: redirect, state: 'st4te', scope: 'mail.read mail.send calendar.read', code_challenge: createHash('sha256').update(verifier).digest('base64url'), code_challenge_method: 'S256', resource: `${base}/mcp` }).toString();
    const asked = await first.ask('GET', `/api/oauth/request?${query}`);
    same(asked.json.client.firstParty, false, 'first party');
    // The person leaves out sending.
    const decided = await first.ask('POST', '/api/oauth/decision', { request: query, allow: true, scopes: ['mail.read', 'calendar.read'], accounts: null });
    const back = new URL(decided.json.redirect);
    same([back.origin + back.pathname, back.searchParams.get('state'), back.searchParams.get('iss')], [redirect, 'st4te', base], 'redirect');
    const token = (form) => fetch(`${base}/oauth/token`, { method: 'POST', body: new URLSearchParams({ client_id: registered.client_id, ...form }) }).then(async (r) => ({ status: r.status, json: await r.json() }));
    const code = { grant_type: 'authorization_code', code: back.searchParams.get('code'), redirect_uri: redirect };
    same((await token({ ...code, code_verifier: 'x'.repeat(43) })).status, 400, 'a wrong verifier');
    // That attempt used the code up; ask again.
    const again = new URL((await first.ask('POST', '/api/oauth/decision', { request: query, allow: true, scopes: ['mail.read', 'calendar.read'], accounts: null })).json.redirect);
    const got = await token({ ...code, code: again.searchParams.get('code'), code_verifier: verifier });
    same(got.status, 200, JSON.stringify(got.json));
    truth(!got.json.scope.includes('mail.send'), `scope ${got.json.scope}`);
    agent = got.json.access_token;
    const tools = (await mcp(agent, 'tools/list')).json.result.tools;
    // What it may not do is listed with a word about it: calling it asks the person.
    const [may, notYet] = [false, true].map((not) => tools.filter((t) => t.description.startsWith('Not allowed yet') === not).map((t) => t.name));
    truth(may.length > 3 && !may.some((name) => /^(send|create|update)/.test(name)) && notYet.includes('send_draft'), `may: ${may}; may not: ${notYet}`);
    truth(tools.every((t) => t.annotations && 'readOnlyHint' in t.annotations), 'a tool does not say whether it changes things');
    same((await fetch(`${base}/api/devices`, { headers: { authorization: `Bearer ${agent}` } })).status, 403, "an agent on a person's route");
    same((await fetch(`${base}/api/call/threads`, { method: 'POST', headers: { authorization: `Bearer ${agent}` }, body: JSON.stringify({ query: inbox }) })).status, 403, 'an agent past MCP');
    const renewed = await token({ grant_type: 'refresh_token', refresh_token: got.json.refresh_token });
    same(renewed.status, 200, 'refresh');
    agent = renewed.json.access_token;
  }, REST);

  await step('an agent finds mail, its work is listed, and removing it ends it', async () => {
    const { tools } = (await mcp(agent, 'tools/list')).json.result;
    const search = tools.find((t) => /search.*mail|mail.*search|search_messages|search_threads/.test(t.name));
    truth(search, `no tool to search: ${tools.map((t) => t.name)}`);
    const r = await mcp(agent, 'tools/call', { name: search.name, arguments: { query: 'in:inbox' } });
    truth(r.json?.result && !r.json.result.isError, JSON.stringify(r.json).slice(0, 400));
    const log = (await first.ask('GET', '/api/agents/log?limit=10')).json;
    truth(log.some((e) => e.tool === search.name), 'the log does not have it');
    const agents = (await first.ask('GET', '/api/agents')).json;
    same(agents.length, 1, 'agents');
    same((await first.ask('DELETE', `/api/agents/${agents[0].id}`)).status, 204, 'removing it');
    same((await mcp(agent, 'tools/list')).status, 401, 'a removed agent');
  }, REST);

  await step('a token made by hand works for an agent', async () => {
    const made = (await first.ask('POST', '/api/agents/tokens', { name: 'Script', scopes: ['mail.read'], accounts: null, expiresInDays: 1 })).json;
    truth(made.token.startsWith('env_'), 'token');
    same((await mcp(made.token, 'tools/list')).status, 200, 'status');
  }, REST);

  if (!remote) {
    await step('an agent reads a PDF, fetches it, and sends one from its computer', async () => {
      const made = (await first.ask('POST', '/api/agents/tokens', { name: 'Files', scopes: ['mail.read', 'mail.draft'], accounts: null, expiresInDays: 1 })).json;
      const tool = async (name, args) => {
        const { status, json } = await mcp(made.token, 'tools/call', { name, arguments: args });
        truth(json?.result && !json.result.isError, `${name}: ${status} ${JSON.stringify(json).slice(0, 400)}`);
        return json.result.structuredContent;
      };
      const text = 'Total: 42 euro';
      const pdf = await browser.newPage().then(async (page) => {
        await page.setContent(`<h1>Invoice</h1><p>${text}</p>`);
        const pdf = await page.pdf();
        await page.close();
        return pdf;
      });
      const subject = `An invoice ${Date.now()}`;
      // A program of the agent's sends it, which has nothing but the address.
      const written = await tool('create_draft', { to: ['alex@envelope.test'], subject, body: 'Here it is.', files: [{ name: 'note.txt', text: 'By hand' }], upload_link: true });
      const at = `${written.upload.url}${encodeURIComponent('fatura ağustos.pdf')}`;
      const sent = await fetch(at, { method: 'PUT', body: pdf });
      const { attachments, error } = await sent.json();
      same([sent.status, error, attachments], [200, undefined, ['note.txt', 'fatura ağustos.pdf']], 'the file for the draft');
      // The person looks at the draft, and sends it.
      const draft = (await first.call('drafts')).find((d) => d.data.subject === subject);
      same(draft.data.attachments.map((a) => [a.filename, a.size]), [['note.txt', 7], ['fatura ağustos.pdf', pdf.length]], 'the draft');
      await first.call('send', { draftId: draft.id, data: draft.data, delayMs: 0, sendAt: null });
      const found = await until(async () => (await tool('search_mail', { query: `subject:"${subject}" to:alex`, mailbox: 'inbox', group_by: 'message' })).messages[0], 'the message did not come', 45);
      const { messages } = await tool('read_conversation', { id: found.id });
      const file = messages[0].attachments.find((a) => a.name.endsWith('.pdf'));
      const read = await tool('read_attachment', { id: file.id });
      truth(read.pages === 1 && read.text.includes(text), JSON.stringify(read).slice(0, 400));
      const got = await fetch(read.download.url);
      same([got.status, got.headers.get('cache-control'), got.headers.get('x-content-type-options')], [200, 'no-store', 'nosniff'], 'the file by its address');
      truth(Buffer.from(await got.arrayBuffer()).equals(pdf), 'another file came back');
      const { original } = await tool('read_conversation', { id: found.id, original: true });
      const eml = await (await fetch(original.download.url)).text();
      truth(original.headers.includes(subject) && eml.includes(`Subject: ${subject}`) && eml.includes('application/pdf'), 'the message as it came');
      const { accounts } = await tool('list_accounts', {});
      truth(accounts.every((a) => a.sync.status === 'healthy' && a.sync.last_success && a.sync.last_error == null), JSON.stringify(accounts.map((a) => a.sync)));
      const log = (await first.ask('GET', '/api/agents/log?limit=20')).json.map((e) => e.summary);
      truth(log.some((s) => s.includes('fatura ağustos.pdf ↓')) && log.some((s) => s.includes('fatura ağustos.pdf → ')), `the log: ${log}`);
      // Its access ends, and with it all addresses.
      const agents = (await first.ask('GET', '/api/agents')).json;
      same((await first.ask('DELETE', `/api/agents/${agents.find((a) => a.name === 'Files').id}`)).status, 204, 'removing it');
      same((await fetch(read.download.url)).status, 404, 'the address of a removed agent');
    }, REST);
  }

  // Sent by agents, one of which the person removes. What became of it is asked at the end: it takes a while.
  const [ofRemoved, ofCut, ofOther] = ['Of an agent that was removed', 'Of an agent cut off as the server died', 'Of an agent that stays'];
  let cut;
  let due = 0;
  if (!remote) {
    await step('removing an agent stops what it left to be sent', async () => {
      const tool = async (token, name, args) => {
        const { status, json } = await mcp(token, 'tools/call', { name, arguments: args });
        truth(json?.result && !json.result.isError, `${name}: ${status} ${JSON.stringify(json).slice(0, 400)}`);
        return json.result.structuredContent;
      };
      for (const subject of [ofRemoved, ofCut, ofOther]) {
        const made = (await first.ask('POST', '/api/agents/tokens', { name: subject, scopes: ['mail.read', 'mail.draft', 'mail.send'], accounts: null, expiresInDays: 1 })).json;
        const { draft } = await tool(made.token, 'create_draft', { to: ['sam@envelope.test'], subject, body: 'Written by an agent.' });
        await tool(made.token, 'send_draft', { draft: draft.id, version: draft.version, to: draft.to, subject: draft.subject });
        if (subject === ofCut) cut = made.token;
      }
      due = Math.max(...(await first.call('outbox')).map((m) => m.sendAt));
      const waiting = async () => (await first.call('outbox')).map((m) => m.subject).sort();
      same(await waiting(), [ofCut, ofOther, ofRemoved].sort(), 'the outbox');
      const agents = (await first.ask('GET', '/api/agents')).json;
      same((await first.ask('DELETE', `/api/agents/${agents.find((a) => a.name === ofRemoved).id}`)).status, 204, 'removing it');
      same(await waiting(), [ofCut, ofOther].sort(), 'the outbox after that');
      same((await first.call('drafts')).filter((d) => d.data.subject === ofRemoved).length, 1, 'drafts of it');
    }, WAITING);
  }

  if (!remote) {
    await step('mail of an agent whose access ends by itself is not sent either', async () => {
      const redirect = `http://127.0.0.1:${PORT + 99}/callback`;
      const json = (path, body) => fetch(base + path, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) }).then((r) => r.json());
      const { client_id } = await json('/oauth/register', { client_name: 'Test agent that sends', redirect_uris: [redirect], token_endpoint_auth_method: 'none' });
      const form = (path, fields) => fetch(base + path, { method: 'POST', body: new URLSearchParams({ client_id, ...fields }) });
      const scopes = ['mail.read', 'mail.draft', 'mail.send'];
      for (const subject of ['Its code came a second time', 'It gave its access back']) {
        const code_verifier = randomBytes(32).toString('base64url');
        const query = new URLSearchParams({ response_type: 'code', client_id, redirect_uri: redirect, scope: scopes.join(' '), code_challenge: createHash('sha256').update(code_verifier).digest('base64url'), code_challenge_method: 'S256' }).toString();
        const back = new URL((await first.ask('POST', '/api/oauth/decision', { request: query, allow: true, scopes, accounts: null })).json.redirect);
        const code = { grant_type: 'authorization_code', code: back.searchParams.get('code'), redirect_uri: redirect, code_verifier };
        const { access_token, refresh_token } = await (await form('/oauth/token', code)).json();
        const tool = async (name, args) => (await mcp(access_token, 'tools/call', { name, arguments: args })).json?.result?.structuredContent;
        const { draft } = await tool('create_draft', { to: ['sam@envelope.test'], subject, body: 'Written by an agent.' });
        await tool('send_draft', { draft: draft.id, version: draft.version, to: draft.to, subject });
        const waits = async () => (await first.call('outbox')).some((m) => m.subject === subject);
        truth(await waits(), `${subject}: it is not in the outbox`);
        const ends = subject.startsWith('Its code') ? await form('/oauth/token', code) : await form('/oauth/revoke', { token: refresh_token });
        same(ends.status, subject.startsWith('Its code') ? 400 : 200, subject);
        same((await mcp(access_token, 'tools/list')).status, 401, 'its token after that');
        await until(async () => !(await waits()), `${subject}: still in the outbox`, 10);
        same((await first.call('drafts')).filter((d) => d.data.subject === subject).length, 1, 'drafts of it');
      }
    }, WAITING);
  }

  // ----- a new machine ---------------------------------------------------------------

  if (!remote) {
    await step('a server that lost its disk brings every mailbox back', async () => {
      const data = { accountId: account.id, to: [], cc: [], bcc: [], subject: 'Not finished', html: '<p>…</p>', attachments: [] };
      draft = await first.call('save_draft', { id: null, data, upload: false });
      const before = await first.call('threads', { query: inbox });
      const code = await stop(cloud);
      truth(code === 0, `it did not stop in order: ${code}\n${cloud.output.slice(-1500)}`);
      rmSync(join(root, 'cloud', 'data'), { recursive: true, force: true });
      const began = performance.now();
      cloud = startCloud();
      await up();
      const after = await first.call('threads', { query: inbox });
      times['stopped to restored'] = performance.now() - began;
      same(after.items.map((t) => t.id).slice(0, 5), before.items.map((t) => t.id).slice(0, 5), 'conversations');
      same((await first.call('draft', { id: draft })).data?.subject ?? (await first.call('drafts')).find((d) => d.id === draft)?.data?.subject, 'Not finished', 'the draft');
      same((await first.call('settings_get')).density, 'compact', 'the setting');
      same((await first.call('accounts')).length, 1, 'accounts');
      // Still signed in at the mail server: a change goes through.
      await first.call('sync_now', { accountId: account.id });
    }, WAITING);

    await step('a server that dies loses nothing, and sends nothing twice or after it was stopped', async () => {
      await first.call('settings_set', { key: 'density', value: 'comfortable' });
      draft = await first.call('save_draft', { id: draft, data: { accountId: account.id, to: [], cc: [], bcc: [], subject: 'Changed since', html: '<p>…</p>', attachments: [] }, upload: false });
      const began = Date.now();
      const [once, never] = [`Once ${began}`, `Never ${began}`];
      const letter = (subject) => ({ accountId: account.id, to: [{ name: 'Sam', email: 'sam@envelope.test' }], cc: [], bcc: [], subject, html: '<p>To Sam</p>', attachments: [] });
      // Both wait long enough to be in the store when the server dies.
      await first.call('send', { draftId: null, data: letter(once), delayMs: 7_000, sendAt: null });
      const stopped = await first.call('send', { draftId: null, data: letter(never), delayMs: 13_000, sendAt: null });
      await until(() => delivered(once) === 1, 'the message did not leave', 20);
      await first.call('cancel_send', { outboxId: stopped });
      // An agent is removed, and that its mail is stopped does not reach the store any more.
      const agents = (await first.ask('GET', '/api/agents')).json;
      const over = trouble(session.user.id);
      void first.ask('DELETE', `/api/agents/${agents.find((a) => a.name === ofCut).id}`).catch(() => {});
      await until(async () => (await mcp(cut, 'tools/list')).status === 401, 'the agent still has access', 10);
      // The worst moment: one has just left, one was just stopped, and the machine is gone.
      process.kill(serverPid(), 'SIGKILL');
      same(await cloud.ended, 137, 'it did not die');
      over();
      rmSync(join(root, 'cloud', 'data'), { recursive: true, force: true });
      // The next machine takes longer than agents' mail waits, so all of it is due as the mailbox opens.
      await sleep(Math.max(0, due + 2_000 - Date.now()));
      cloud = startCloud();
      await up();
      same((await first.call('settings_get')).density, 'comfortable', 'the setting');
      same((await first.call('draft', { id: draft })).data?.subject, 'Changed since', 'the draft');
      same((await first.call('accounts')).length, 1, 'accounts');
      await sleep(Math.max(3_000, began + 16_000 - Date.now()));
      same([delivered(once), delivered(never)], [1, 0], 'how often Sam got the message that was sent, and the one that was stopped');
    }, WAITING);

    await step('nothing readable is in the store', async () => {
      const walk = (dir) => readdirSync(dir, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(join(dir, e.name)) : [join(dir, e.name)]));
      const files = walk(join(root, 'cloud', 'store'));
      truth(files.length > 0, 'the store is empty');
      for (const file of files) {
        const bytes = await Bun.file(file).bytes();
        const text = Buffer.from(bytes).toString('latin1');
        for (const word of ['SQLite format', 'alex@envelope.test', 'Not finished', 'password']) truth(!text.includes(word), `${file} contains "${word}"`);
      }
    }, WAITING);
  }

  await step('signing out ends a session, and only that one', async () => {
    const device2 = second ?? first;
    if (second) {
      await second.listen();
      same((await second.ask('POST', '/api/session/sign-out')).status, 204, 'sign-out');
      same((await second.ask('GET', '/api/session')).status, 401, 'after signing out');
      same((await second.ask('POST', '/api/call/folders', {})).status, 401, 'a call after signing out');
      same((await first.ask('GET', '/api/session')).status, 200, 'the other device');
      // Its stream ends with the next sign of life, of which there is one every 20 seconds.
      await until(async () => (await second.heard('bye')).length > 0, 'it still listens to the mailbox', 30);
      const before = (await second.heard('setting')).length;
      await first.call('settings_set', { key: 'density', value: 'compact' });
      await until(async () => (await first.heard('setting')).some((e) => e.data.key === 'density' && e.data.value === 'compact'), 'the other device hears nothing any more', 5);
      same((await second.heard('setting')).length, before, 'settings heard after signing out');
    } else truth(device2, 'no device');
  }, REST);

  /** Somebody new, with something in their mailbox. */
  const newcomer = async (name) => {
    const at = await device();
    const { user } = await at.passkey('sign-up', { name, invite });
    await at.call('settings_set', { key: 'density', value: 'comfortable' });
    return { name, id: user.id, at, credentials: await at.credentialsHere() };
  };
  /** Asks for the deletion and does not wait for its answer. */
  const askToLeave = async ({ page }) => {
    const asked = page.waitForRequest((r) => r.method() === 'DELETE');
    page.evaluate(() => fetch('/api/account', { method: 'DELETE', headers: { 'content-type': 'application/json' }, body: '{"confirm":"delete"}' }).then(() => {})).catch(() => {});
    await asked;
  };
  const signsIn = (at) => at.passkey('sign-in').then(() => true, () => false);
  /** Soon nothing is left of somebody, on the disk, in the store and in the database. */
  const nothingLeft = async ({ id, name }, what) => {
    if (remote) return;
    const left = () => [...leftOf(id), ...rowsOf(id, name)];
    await until(() => !left().length, '', 15).catch(() => {});
    same(left(), [], `${what}: what is left`);
  };

  await step('somebody who closes the page while leaving is gone, or still there with everything', async () => {
    const leave = async (what, meanwhile, before = () => {}) => {
      const who = await newcomer(`Kim Leaving, ${what}`);
      await before();
      await askToLeave(who.at);
      await meanwhile(who.at.context);
      const back = await device(who.credentials);
      if (await signsIn(back)) {
        same((await back.call('settings_get')).density, 'comfortable', `${what}: the account is still there, but its mailbox`);
        same((await back.ask('DELETE', '/api/account', { confirm: 'delete' })).status, 204, `${what}: leaving again`);
      }
      await nothingLeft(who, what);
      await back.context.close();
    };
    for (const after of [0, 10, 40, 120]) {
      await leave(`closed after ${after} ms`, async (context) => {
        await sleep(after);
        await context.close();
        await sleep(1_000);
      });
    }
    if (remote) return;
    // Its last part waits for this table, when the person is gone already.
    let lock;
    await leave(
      'closed while the database takes its time',
      async (context) => {
        await sleep(300);
        await context.close();
        same(await lock.ended, 0, `the lock: ${lock.output}`);
      },
      async () => {
        lock = start('psql', ['-h', socket(), '-U', 'envelope', 'envelope', '-c', 'LOCK TABLE codes; SELECT pg_sleep(2)'], {}, 'psql');
        await sleep(500);
      },
    );
    await leave('closed as the server stops', async (context) => {
      process.kill(serverPid(), 'SIGTERM');
      await context.close();
      same(await cloud.ended, 0, `the server ends badly\n${cloud.output.slice(-1500)}`);
      cloud = startCloud();
      await up();
    });
  }, REST);

  if (!remote) {
    await step('whoever a dying server was deleting is gone, and soon nothing is left of them', async () => {
      const [stuck, cut] = [await newcomer('Kim Stuck'), await newcomer('Kim Cut')];
      // Longer than what a person did may wait to be stored.
      await sleep(8_000);
      // One whose mailbox cannot be erased, for the store is in trouble…
      const over = trouble(stuck.id);
      same((await stuck.at.ask('DELETE', '/api/account', { confirm: 'delete' })).status, 204, 'leaving while the store is in trouble');
      truth(leftOf(stuck.id).length && rowsOf(stuck.id).length, 'it was erased after all, and this tests nothing');
      truth(!rowsOf(stuck.name).length, 'the database still has the name');
      const says = cloud.output.split('\n').find((line) => line.includes(stuck.id) && line.includes('something is left'));
      truth(/denied/.test(says), `the log does not say why it was not erased: ${says}`);
      // …and one who is just gone as the server dies.
      const cookie = (await cut.at.context.cookies()).map((c) => `${c.name}=${c.value}`).join('; ');
      await askToLeave(cut.at);
      await until(async () => (await fetch(`${base}/api/session`, { headers: { cookie } })).status === 401, 'the session goes on', 10);
      process.kill(serverPid(), 'SIGKILL');
      await cloud.ended;
      over();
      cloud = startCloud();
      await up();
      for (const who of [stuck, cut]) {
        await who.at.context.close();
        const back = await device(who.credentials);
        truth(!(await signsIn(back)), `${who.name} still signs in`);
        await back.context.close();
        await nothingLeft(who, who.name);
      }
    }, REST);
  }

  if (!remote) {
    await step('whoever runs the server sees who is there, and can delete an account', async () => {
      const who = await newcomer('Kim Removed');
      const people = operator('people');
      same(people.status, 0, people.says);
      truth(/ "Kim Removed" .* passkey  no agents$/.test(people.of(who.id)), `people: ${people.says}`);
      same(operator('start').status, 64, 'a command that there is not');
      same(operator('remove', who.id).status, 1, 'without anybody to ask');
      same((await who.at.ask('GET', '/api/session')).status, 200, 'the session after that');
      const removed = operator('remove', who.id, '--yes');
      same(removed.status, 0, removed.says);
      truth(operator('people').of(who.id).includes('deleted'), 'people do not say that it is deleted');
      same(operator('remove', who.id, '--yes').status, 1, 'once more');
      // The server looks for them every few minutes, and when it starts.
      same(await stop(cloud), 0, 'the server ends badly');
      cloud = startCloud();
      await up();
      same((await who.at.ask('GET', '/api/session')).status, 401, 'the session');
      await nothingLeft(who, who.name);
      await who.at.context.close();
    }, REST);
    await step('whoever may invite makes a link that lets one person in', async () => {
      const host = await newcomer('Ada Host');
      const may = async () => (await host.at.ask('GET', '/api/session')).json.user.mayInvite;
      const invite = () => host.at.ask('POST', '/api/invites', {});
      const [guest, late] = [await device(), await device()];
      same([await may(), (await invite()).status], [false, 403], 'inviting without leave');
      const given = operator('may-invite', host.id, 'yes');
      same([given.status, /  may invite$/.test(given.of(host.id))], [0, true], given.says);
      same(await may(), true, 'the session after that');
      const made = await invite();
      same(made.status, 200, JSON.stringify(made.json ?? made.text));
      const link = new URL(made.json.link);
      const code = link.searchParams.get('invite');
      same([link.origin, /^[0-9a-z]{4}(-[0-9a-z]{4}){2}$/.test(code)], [new URL(base).origin, true], 'the link');
      same(rowsOf(code, code.replaceAll('-', '')).length, 0, 'the code is in the database');
      const refused = await late.passkey('sign-up', { name: 'Kim Late', invite: `${code.slice(0, -1)}${code.endsWith('0') ? 1 : 0}` }).catch((e) => e.message);
      truth(/: 403 /.test(refused), `another code: ${refused}`);
      const { user } = await guest.passkey('sign-up', { name: 'Ben Guest', invite: ` ${code.toUpperCase()} ` });
      same(user.mayInvite, false, 'who was invited invites');
      const after = await late.passkey('sign-up', { name: 'Kim Late', invite: code }).catch((e) => e.message);
      truth(/: 403 /.test(after), `once more: ${after}`);
      const list = async () => (await host.at.ask('GET', '/api/invites')).json;
      same((await list()).map((i) => [i.id, i.joined?.name]), [[made.json.invite.id, 'Ben Guest']], 'who has come');
      // Whoever leaves is gone from there, and with the leave to invite go the links that nobody has used.
      same((await guest.ask('DELETE', '/api/account', { confirm: 'delete' })).status, 204, 'the guest leaves');
      same(await list(), [], 'the guest is still named');
      const open = new URL((await invite()).json.link).searchParams.get('invite');
      same(operator('may-invite', host.id, 'no').status, 0, 'taking it back');
      const useless = await late.passkey('sign-up', { name: 'Kim Late', invite: open }).catch((e) => e.message);
      truth(/: 403 /.test(useless), `a link of whoever may no longer: ${useless}`);
      same((await host.at.ask('DELETE', '/api/account', { confirm: 'delete' })).status, 204, 'the host leaves');
      for (const at of [guest, late, host.at]) await at.context.close();
    }, REST);
    await step('mail of an agent goes out after its time, and never once the agent was removed', async () => {
      await until(() => delivered(ofOther) > 0, 'that of the other agent did not go out', 90);
      same([ofOther, ofRemoved, ofCut].map(delivered), [1, 0, 0], 'what Sam has of the three');
      same((await first.call('drafts')).map((d) => d.data.subject).filter((subject) => [ofRemoved, ofCut].includes(subject)).sort(), [ofRemoved, ofCut].sort(), 'drafts of the two');
    }, WAITING);
  }

  await step('the account is deleted with everything in it', async () => {
    same((await first.ask('DELETE', '/api/account', { confirm: 'no' })).status, 400, 'without confirming');
    const r = await first.ask('DELETE', '/api/account', { confirm: 'delete' });
    same(r.status, 204, JSON.stringify(r.json ?? r.text));
    same((await first.ask('GET', '/api/session')).status, 401, 'the session');
    await nothingLeft({ id: session.user.id, name: session.user.name }, 'the account');
    await first.passkey('sign-in').then(
      () => { throw new Error('the passkey still signs in'); },
      () => {},
    );
  });
  if (other) await other.ask('DELETE', '/api/account', { confirm: 'delete' });
} finally {
  await browser.close();
  await Promise.all([...running].map(stop));
  if (failed && !process.env.KEEP) console.log(`     (KEEP=1 keeps ${root})`);
  if (!process.env.KEEP) rmSync(root, { recursive: true, force: true });
}

for (const [what, ms] of Object.entries(times)) console.log(`     ${what}: ${ms.toFixed(ms < 10 ? 1 : 0)} ms`);
console.log(failed ? `\n${failed} failed` : '\nall passed');
process.exit(failed ? 1 : 0);
