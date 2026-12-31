// Envelope.app on a real screen, for scripts/mac-e2e.mjs and scripts/mac-update-e2e.mjs: how it is started, what it
// shows, and a person who points, clicks and types. There is no WebDriver for the views of an app on macOS. So a debug
// build can be looked into (src-tauri/src/mac/driver.rs), and what a person does is done with scripts/mac/hand.swift.
// The mail is the demo's (scripts/web-server.mjs).
//
// It takes the screen over and puts the app into /Applications: this is for a computer that nobody works at, as
// GitHub's are. OUT names the folder for the pictures, SCREEN how large the screen is to be (1600x900).
import { execFile, spawn } from 'node:child_process';
import { existsSync, mkdirSync, rmSync } from 'node:fs';
import { connect } from 'node:net';
import { join } from 'node:path';

export const repo = new URL('../..', import.meta.url).pathname;
export const APP = '/Applications/Envelope.app';
export const ID = 'io.github.burakgon.Envelope';
const PORT = Number(process.env.PORT ?? 18620);
export const base = `http://localhost:${PORT}`;
// A socket has a short name.
export const root = '/tmp/envelope-mac';
export const out = process.env.OUT ?? join(root, 'out');
rmSync(root, { recursive: true, force: true });
for (const dir of [root, out]) mkdirSync(dir, { recursive: true });

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** Runs a program to its end. */
export const run = (command, ...args) =>
  new Promise((resolve, reject) => execFile(command, args, { maxBuffer: 1 << 26 }, (e, stdout, stderr) => (e ? reject(new Error(`${command} ${args.join(' ')}: ${stderr || e.message}`)) : resolve(stdout.trim()))));
export async function until(check, what, seconds = 15) {
  // What cannot be asked right now, as a window on its way to the whole screen, can be a moment later.
  let why;
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(100)) {
    try {
      const last = await check();
      if (last) return last;
      why = undefined;
    } catch (e) {
      why = e;
    }
  }
  throw new Error(`${typeof what === 'function' ? await what() : what}${why ? ` (${why.message})` : ''}`);
}
export const equal = (a, b, what) => {
  if (a !== b) throw new Error(`${what}: ${JSON.stringify(a)}, not ${JSON.stringify(b)}`);
};

// ----- the service -------------------------------------------------------------------

// The stand-in knows browsers, which have a cookie. The app has a token instead, and gets it here.
const standIn = spawn('bun', [join(repo, 'scripts/web-server.mjs')], { env: { ...process.env, PORT: String(PORT + 1) }, stdio: ['ignore', 'ignore', 'inherit'] });
process.on('exit', () => standIn.kill());
const inside = `http://127.0.0.1:${PORT + 1}`;
const cookies = new Map();
export const service = {
  tokens: 0,
  /** What only tests ask of it. */
  tell: async (what, body = {}) => (await fetch(`${inside}/stand-in/${what}`, { method: 'POST', body: JSON.stringify(body) })).text().then((t) => (t ? JSON.parse(t) : null)),
  call: async (command, args = {}) => {
    const { ok, err } = await service.tell('call', { command, args });
    if (err) throw new Error(`${command}: ${err.message}`);
    return ok;
  },
};
async function pair() {
  const enter = await fetch(`${inside}/stand-in/enter`, { method: 'POST', body: '{}' });
  const [access, refresh] = [crypto.randomUUID(), crypto.randomUUID()];
  cookies.set(access, /^[^;]+/.exec(enter.headers.get('set-cookie'))[0]);
  service.tokens++;
  return Response.json({ access_token: access, refresh_token: refresh, expires_in: 3600, token_type: 'Bearer' });
}
Bun.serve({
  port: PORT,
  hostname: '127.0.0.1',
  idleTimeout: 0,
  development: false,
  async fetch(req) {
    const url = new URL(req.url);
    if (url.pathname === '/oauth/authorize') {
      const back = new URL(url.searchParams.get('redirect_uri'));
      for (const [k, v] of Object.entries({ code: crypto.randomUUID(), state: url.searchParams.get('state'), iss: base })) back.searchParams.set(k, v);
      return Response.redirect(back.href, 302);
    }
    if (url.pathname === '/oauth/token') return pair();
    if (url.pathname === '/oauth/revoke') return new Response();
    const headers = new Headers(req.headers);
    const token = /^Bearer (.+)$/.exec(headers.get('authorization') ?? '')?.[1];
    if (token) {
      if (!cookies.has(token)) return Response.json({ kind: 'signedOut', message: 'Nobody is signed in.' }, { status: 401 });
      headers.set('cookie', cookies.get(token));
      headers.set('sec-fetch-site', 'same-origin');
      headers.delete('authorization');
    }
    return fetch(inside + url.pathname + url.search, { method: req.method, headers, body: req.body, redirect: 'manual', signal: req.signal });
  },
});
await until(() => fetch(`${inside}/api/session/methods`).then((r) => r.ok, () => false), 'the service does not come up');

// ----- a person ----------------------------------------------------------------------

const HAND = join(root, 'hand');
await run('swiftc', '-O', join(repo, 'scripts/mac/hand.swift'), '-o', HAND);
export const hand = (...args) => run(HAND, ...args.map(String));
// On GitHub's Macs nothing moves, nothing is seen through, and there are no notifications.
if (process.env.CI) {
  for (const key of ['reduceMotion', 'reduceTransparency']) await run('defaults', 'write', 'com.apple.universalaccess', key, '-bool', 'false').catch((e) => console.log(e.message));
  const [agent, mine] = ['/System/Library/LaunchAgents/com.apple.notificationcenterui.plist', `gui/${process.getuid()}`];
  await run('launchctl', 'enable', `${mine}/com.apple.notificationcenterui.agent`).catch((e) => console.log(e.message));
  await run('launchctl', 'bootstrap', mine, agent).catch((e) => console.log(e.message));
}
if (process.env.SCREEN) await hand('mode', ...process.env.SCREEN.split('x')).catch((e) => console.log(e.message));

/** Asks the system about what is on the screen, of a program or of Envelope. */
export const ui = (what, of = 'Envelope') => run('osascript', '-e', `tell application "System Events" to tell process "${of}" to ${what}`);
/** Chooses something in the menu at the top. */
export const choose = (menu, item) => ui(`click menu item "${item}" of menu 1 of menu bar item "${menu}" of menu bar 1`);
/** macOS asks whether the app may do something, or whether something is to be so: the button that has one of these words
 * in its name. Gives which program asked, if one did. */
export async function agrees(words, seconds = 5) {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(300)) {
    for (const of of ['UserNotificationCenter', 'CoreServicesUIAgent', 'NotificationCenter']) {
      const names = await ui('get name of every button of window 1', of).catch(() => '');
      const name = names.split(', ').find((name) => words.some((w) => name === w || (w.endsWith('…') && name.startsWith(w.slice(0, -1)))));
      if (name && (await ui(`click button "${name}" of window 1`, of).then(() => true, () => false))) return `${of}: ${name}`;
    }
  }
  return null;
}
const CENTER = 'com.apple.notificationcenterui';
/** The notifications on the screen: what each says, where it is, and what can be done with it. */
export const notices = async () => JSON.parse(await hand('things', CENTER)).filter((it) => /NotificationCenter(Alert|Banner)/.test(it.role));
/** Does something with the one that says this: `AXPress` is a click on it. */
export const answer = (words, action) => hand('does', CENTER, words, action);
/** The app in front. */
export const front = () => run('osascript', '-e', 'tell application "System Events" to get name of first process whose frontmost is true');

let shots = 0;
/** What is on the screen now, or in one window. */
export async function look(name, window) {
  const file = join(out, `${String(++shots).padStart(2, '0')}-${name.replace(/[^\p{L}\d]+/gu, '-').slice(0, 60)}.png`);
  if (window) await run('screencapture', '-x', '-o', `-l${(await seen(window)).id}`, file);
  else await run('screencapture', '-x', file);
}
/** The windows of the app that are on the screen, the one in front first. */
export const windows = async () => JSON.parse(await hand('windows', 'Envelope')).filter((w) => w.layer === 0 && w.height > 60);
/** What there is for windows on the display: not what the menu bar and the Dock take. */
export const room = async () => JSON.parse(await hand('room'));
export async function seen(window) {
  const all = await windows();
  // By its shape, whatever the zoom: macOS does not tell everybody what windows are called.
  const [width, height] = await js(window, () => [innerWidth, innerHeight]).catch(() => [1, 1]);
  return all.find((w) => Math.abs((w.width / width) * height - w.height) < 2) ?? all[0];
}

// ----- the app -----------------------------------------------------------------------

const socket = join(root, 'driver');
export const log = join(out, 'log.txt');
/** Asks the app what a line of JavaScript comes to in one of its windows; without one, which windows it has. */
const ask = (window, js) =>
  new Promise((resolve, reject) => {
    const line = connect(socket);
    let said = '';
    const late = setTimeout(() => line.destroy(new Error('the page does not answer')), 10_000);
    line.on('connect', () => line.write(`${JSON.stringify({ window, js })}\n`));
    line.on('data', (d) => {
      said += d;
      if (said.endsWith('\n')) line.end();
    });
    line.on('error', reject);
    line.on('close', () => {
      clearTimeout(late);
      said ? resolve(JSON.parse(said)) : reject(new Error('the app has gone'));
    });
  });
export const labels = () => ask('', '');
let asked = 0;
/** Runs a function in the page, and waits for what it gives. */
export async function js(window, run, ...args) {
  const id = ++asked;
  await ask(window, `(() => { const all = (globalThis.__said ??= {}); new Promise((r) => r((${run})(...${JSON.stringify(args)}))).then((ok) => { all[${id}] = { ok: ok ?? null }; }, (e) => { all[${id}] = { err: String(e?.message ?? e) }; }); return 1; })()`);
  for (const end = Date.now() + 10_000; Date.now() < end; await sleep(30)) {
    const said = await ask(window, `JSON.stringify((globalThis.__said ?? {})[${id}] ?? null)`);
    const answer = said && JSON.parse(said);
    if (answer?.err) throw new Error(answer.err);
    if (answer) return answer.ok;
  }
  throw new Error(`no answer from ${window}`);
}
/** Where something is in a page, if it can be seen. */
const FIND = (selector, text) => {
  const is = (el) => el.checkVisibility({ opacityProperty: true, visibilityProperty: true }) && (text == null || el.textContent.includes(text));
  const el = [...document.querySelectorAll(selector)].find(is);
  if (!el) return null;
  const b = el.getBoundingClientRect();
  return { x: b.x + b.width / 2, y: b.y + b.height / 2, left: b.x, top: b.y, width: innerWidth, words: el.innerText?.trim() };
};
const shows = (window) => js(window, () => document.body.innerText.replace(/\s*\n\s*/g, ' · ').slice(0, 500)).catch((e) => e.message);
export const page = (window) => ({
  js: (run, ...args) => js(window, run, ...args),
  sees: (selector, text, seconds) => until(() => js(window, FIND, selector, text).catch(() => null), async () => `no ${selector} ${text ?? ''} in ${window}: ${await shows(window)}`, seconds),
  gone: (selector, text) => until(async () => !(await js(window, FIND, selector, text)), `${selector} ${text ?? ''} is still there`),
  words: async (selector, text) => (await page(window).sees(selector, text)).words,
  /** Where it is on the screen, once it lies still. */
  async at(selector, text) {
    let was = '';
    const found = await until(async () => {
      const f = await js(window, FIND, selector, text).catch(() => null);
      const now = JSON.stringify(f);
      const still = f && now === was;
      was = now;
      return still && f;
    }, async () => `no ${selector} ${text ?? ''} that lies still in ${window}: ${await shows(window)}`);
    const w = await seen(window);
    const k = w.width / found.width;
    return [w.x + found.x * k, w.y + found.y * k];
  },
  click: async (selector, text, times = 1) => hand('click', ...(await page(window).at(selector, text)), times),
  /** Brings it into view, and presses it as a program would. For what lies further down. */
  press: async (selector, text) => {
    await page(window).sees(selector, text);
    await js(window, (selector, text) => {
      const el = [...document.querySelectorAll(selector)].find((el) => el.checkVisibility() && (text == null || el.textContent.includes(text)));
      el.scrollIntoView({ block: 'center' });
      el.click();
    }, selector, text);
  },
});
export const main = page('main');

const env = { ENVELOPE_SERVER: base, ENVELOPE_DRIVER: socket, ENVELOPE_LOG: 'info,envelope=debug,envelope_app=debug,envelope_client=debug' };
export const processes = async () => (await run('pgrep', '-f', `^${APP}/Contents/MacOS/envelope`).catch(() => '')).split('\n').filter(Boolean).map(Number);
/** Opens the app as the Finder does. */
export async function begin(more = {}, app = APP, ...args) {
  rmSync(socket, { force: true });
  const given = Object.entries({ ...env, ...more }).flatMap(([k, v]) => ['--env', `${k}=${v}`]);
  await run('open', '-F', ...given, '--stdout', log, '--stderr', log, app, ...(args.length ? ['--args', ...args] : []));
}
/** The same, and waits until it can be asked: a debug build. */
export async function start(...how) {
  await begin(...how);
  await until(() => existsSync(socket), 'the app does not start', 30);
}
export const ended = (seconds = 15) => until(async () => !(await processes()).length, 'the app is still there', seconds);
export async function quit() {
  for (const pid of await processes()) process.kill(pid, 'SIGTERM');
  await ended();
}
/** Puts a bundle where apps are. */
export async function put(bundle) {
  await run('rm', '-rf', APP);
  await run('ditto', bundle, APP);
}
/** Signs in with the browser, as somebody new does. */
export async function signIn() {
  const before = service.tokens;
  await main.click('button', 'Sign in');
  await until(() => service.tokens > before, 'nobody came to the service', 40);
  await main.sees('.row.letter .sub', undefined, 40);
}

/** Goes through all of it, or what ONLY names: `ONLY="signs|menu"`. */
export async function walk(scenes) {
  const only = process.env.ONLY?.split('|');
  let failed = 0;
  for (const [name, scene] of scenes.filter(([name]) => !only || only.some((w) => name.includes(w)))) {
    const began = Date.now();
    try {
      await scene();
      console.log(`ok   ${name} (${((Date.now() - began) / 1000).toFixed(1)} s)`);
    } catch (e) {
      failed++;
      console.log(`FAIL ${name}\n     ${String(e.message ?? e).split('\n').join('\n     ')}`);
      await look(`failed ${name}`).catch(() => {});
    }
  }
  await quit().catch((e) => console.log(e.message));
  process.exit(failed ? 1 : 0);
}
