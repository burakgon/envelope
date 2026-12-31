// Acceptance test of the desktop app and an Envelope account: the app itself, driven through WebKit's
// WebDriver, with the real service, a browser to sign in with and a mail server.
//
//   bun run build:web && cargo build -p envelope-server && bun run tauri build --no-bundle
//   dbus-run-session -- bun scripts/desktop-e2e.mjs
//   ENVELOPE_URL=https://envelope.example.com ENVELOPE_INVITE_FILE=/path dbus-run-session -- bun scripts/desktop-e2e.mjs
//
// The second form makes an account on a running server, tries the app with it, and deletes the
// account again. The file has an invitation in it, and is deleted. ENVELOPE_MAILBOX_FILE is a file
// with a mailbox to try mail with ({ user, pass, imap: { host, port }, smtp: { host, port } }), and
// is deleted too.
//
// SCREEN=session has the app on the Wayland screen that this is started on, drawn by the graphics
// card, as people have it: then it is measured how smoothly it scrolls, too. That screen is KWin's
// (scripts/hidden-kwin.sh makes one that nobody sees).
//
// It needs WebKitWebDriver, Xvfb, xwd and ImageMagick, dbus-monitor, and what scripts/cloud-e2e.mjs does. Everything it
// starts has directories, a display and a bus of its own. APP and ENVELOPE_SERVER_BIN name other
// programs than the ones just built, OUT a directory for pictures of the app, REST the seconds for
// which the app is watched at rest.
import { execFile, spawn } from 'node:child_process';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, rmSync, writeFileSync } from 'node:fs';
import { connect } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { chromium } from 'playwright';

const repo = new URL('..', import.meta.url).pathname;
const target = process.env.CARGO_TARGET_DIR ?? join(repo, 'target');
const APP = process.env.APP ?? join(target, 'release/envelope');
const SERVER = process.env.ENVELOPE_SERVER_BIN ?? join(target, 'debug/envelope-server');
const PORT = Number(process.env.PORT ?? 19000);
const remote = process.env.ENVELOPE_URL?.replace(/\/$/, '') ?? null;
const base = remote ?? `http://localhost:${PORT}`;
let invite = 'dev';
if (process.env.ENVELOPE_INVITE_FILE) {
  invite = readFileSync(process.env.ENVELOPE_INVITE_FILE, 'utf8').trim();
  rmSync(process.env.ENVELOPE_INVITE_FILE);
}
let elsewhere = null;
if (process.env.ENVELOPE_MAILBOX_FILE) {
  elsewhere = JSON.parse(readFileSync(process.env.ENVELOPE_MAILBOX_FILE, 'utf8'));
  rmSync(process.env.ENVELOPE_MAILBOX_FILE);
}
const onSession = process.env.SCREEN === 'session';
const ports = { IMAP_PORT: PORT + 10, IMAPS_PORT: PORT + 11, SMTP_PORT: PORT + 12, DAV_PORT: PORT + 13, SIEVE_PORT: PORT + 14 };
const root = mkdtempSync(join(tmpdir(), 'envelope-desktop-e2e-'));
const out = process.env.OUT ?? join(root, 'out');
mkdirSync(out, { recursive: true });
const texts = JSON.parse(readFileSync(join(repo, 'src/lib/i18n/locales/en.json'), 'utf8'));
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ----- programs --------------------------------------------------------------------

const running = new Set();
function start(command, args, env = {}) {
  const child = spawn(command, args, { cwd: repo, env: { ...process.env, ...env }, stdio: ['ignore', 'pipe', 'pipe'] });
  child.output = '';
  for (const stream of [child.stdout, child.stderr]) {
    stream.on('data', (d) => {
      child.output = (child.output + d).slice(-200_000);
      if (process.env.VERBOSE) process.stderr.write(d);
    });
  }
  child.on('error', (e) => (child.output += `${command}: ${e.message}\n`));
  child.ended = new Promise((r) => child.on('exit', (code) => (running.delete(child), r(code))));
  running.add(child);
  return child;
}
/** Runs a program to its end. */
const run = (command, args, env = {}) =>
  new Promise((resolve, reject) =>
    execFile(command, args, { env: { ...process.env, ...env } }, (e, stdout, stderr) => (e && e.code === 'ENOENT' ? reject(e) : resolve({ stdout, stderr }))),
  );
async function stop(child, signal = 'SIGTERM') {
  if (!running.has(child)) return;
  child.kill(signal);
  const late = setTimeout(() => child.kill('SIGKILL'), 30_000);
  await child.ended;
  clearTimeout(late);
}
async function until(check, what, seconds = 30, every = 100) {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(every)) {
    const value = await check();
    if (value) return value;
  }
  throw new Error(`${typeof what === 'function' ? await what() : what} (after ${seconds} s)`);
}

const startCloud = () =>
  start('scripts/devserver/cloud.sh', [], { PORT: String(PORT), ENVELOPE_LISTEN: `127.0.0.1:${PORT}`, ENVELOPE_CLOUD_DIR: join(root, 'cloud'), ENVELOPE_SERVER_BIN: SERVER });
const ready = () => until(async () => (await fetch(`${base}/readyz`).catch(() => null))?.ok, () => `the service did not come up\n${cloud?.output.slice(-3000)}`, 60);

mkdirSync(join(root, 'mail'));
if (!remote) start('scripts/devserver/run.sh', [], { ...Object.fromEntries(Object.entries(ports).map(([k, v]) => [k, String(v)])), ENVELOPE_DEVSERVER_DIR: join(root, 'mail') });
let cloud = remote ? null : startCloud();
/** A screen in memory: Xvfb takes the first free one, and says which. */
let screen = null;
if (!onSession) {
  const said = join(root, 'screen');
  start('sh', ['-c', `exec Xvfb -displayfd 3 -screen 0 1500x950x24 -nolisten tcp 3>'${said}'`]);
  screen = `:${await until(() => existsSync(said) && readFileSync(said, 'utf8').trim(), 'no screen')}`;
}
/** What the app shows as notifications, as it is said on the bus. */
const bus = start('dbus-monitor', ["interface='org.freedesktop.Notifications',member='Notify'"]);
// Somebody has to take them: where Plasma is installed, the bus would wait for it to start otherwise.
start('dbus-test-tool', ['echo', '--name=org.freedesktop.Notifications']);

/** Has KWin do something with its windows. */
async function kwin(script) {
  const file = join(root, `kwin-${performance.now()}.js`);
  writeFileSync(file, script);
  const { stdout } = await run('qdbus6', ['org.kde.KWin', '/Scripting', 'org.kde.kwin.Scripting.loadScript', file, file]);
  await run('qdbus6', ['org.kde.KWin', `/Scripting/Script${stdout.trim()}`, 'org.kde.kwin.Script.run']);
}
/** The windows of the app, each with its title in it. */
async function windowsOf(title) {
  if (onSession) return (await run('gdbus', ['call', '--session', '--dest', 'org.kde.KWin', '--object-path', '/WindowsRunner', '--method', 'org.kde.krunner1.Match', title])).stdout.split('), (');
  // By the name with which the desktop finds the entry of the menu, and the icon.
  const entry = readFileSync(join(repo, 'packaging/linux/io.github.burakgon.Envelope.desktop'), 'utf8');
  const name = `("${/^StartupWMClass=(.+)$/m.exec(entry)[1]}" `;
  return (await run('xwininfo', ['-root', '-tree'], { DISPLAY: screen })).stdout.split('\n').filter((line) => line.includes(name));
}

// ----- the app ---------------------------------------------------------------------

let drivers = 0;
/** Somebody's computer: the app with directories of its own. */
class Computer {
  constructor(name) {
    this.name = name;
    this.dir = join(root, name);
    const at = (...path) => join(this.dir, ...path);
    for (const d of ['data', 'cache', 'config', 'share/applications', 'runtime', 'home']) mkdirSync(at(d), { recursive: true });
    chmodSync(at('runtime'), 0o700);
    // Its browser: it only keeps the addresses it is given.
    this.opened = at('opened');
    writeFileSync(at('browser'), `#!/bin/sh\nprintf '%s\\n' "$1" >>'${this.opened}'\n`, { mode: 0o755 });
    writeFileSync(at('share/applications/browser.desktop'), `[Desktop Entry]\nType=Application\nName=Browser\nExec=${at('browser')} %u\nMimeType=x-scheme-handler/http;x-scheme-handler/https;\n`);
    writeFileSync(at('config/mimeapps.list'), '[Default Applications]\nx-scheme-handler/http=browser.desktop\nx-scheme-handler/https=browser.desktop\n');
    // The driver kills what it started: that takes the app along, and how the app ended is in the log.
    writeFileSync(at('app'), `#!/bin/sh\nsetpriv --pdeathsig KILL '${APP}' "$@"\necho "the app ended: $?"\n`, { mode: 0o755 });
    this.env = {
      HOME: at('home'), XDG_CONFIG_HOME: at('config'), XDG_DATA_HOME: at('share'), XDG_CACHE_HOME: at('cache/xdg'), XDG_STATE_HOME: at('home/state'), XDG_RUNTIME_DIR: at('runtime'),
      ENVELOPE_DATA_DIR: at('data'), ENVELOPE_CACHE_DIR: at('cache/envelope'), ENVELOPE_SECRETS: 'file',
      // The live one is what the app has by itself.
      ...(remote ? {} : { ENVELOPE_SERVER: base }),
      ...(onSession ? { WAYLAND_DISPLAY: join(process.env.XDG_RUNTIME_DIR, process.env.WAYLAND_DISPLAY), GDK_BACKEND: 'wayland' } : { DISPLAY: screen, GDK_BACKEND: 'x11', LIBGL_ALWAYS_SOFTWARE: '1' }),
      NO_AT_BRIDGE: '1', GSETTINGS_BACKEND: 'memory', LANG: 'en_US.UTF-8', TZ: 'Europe/Istanbul',
      ENVELOPE_LOG: process.env.ENVELOPE_LOG ?? 'info,envelope=debug,envelope_client=debug',
      // The view lets itself be driven only so.
      TAURI_AUTOMATION: 'true', TAURI_WEBVIEW_AUTOMATION: 'true',
    };
  }

  file = (...path) => join(this.dir, ...path);

  /** The app as it runs here, also one that nobody drives; `all`: with its views, and with what keeps an AppImage mounted. */
  processes = (all = false) =>
    readdirSync('/proc').filter((pid) => /^\d+$/.test(pid)).flatMap((pid) => {
      try {
        const mine = (all || readlinkSync(`/proc/${pid}/exe`).endsWith('/envelope')) && readFileSync(`/proc/${pid}/environ`, 'utf8').split('\0').includes(`ENVELOPE_DATA_DIR=${this.file('data')}`);
        return mine ? [Number(pid)] : [];
      } catch {
        return [];
      }
    });

  async open() {
    const port = PORT + 40 + drivers++;
    this.driver = start('WebKitWebDriver', [`--port=${port}`, '--host=127.0.0.1'], this.env);
    this.url = `http://127.0.0.1:${port}`;
    await until(async () => (await fetch(`${this.url}/status`).catch(() => null))?.ok, () => `no WebDriver\n${this.driver.output}`);
    const browser = { 'webkitgtk:browserOptions': { binary: this.file('app'), args: [] } };
    this.began = performance.now();
    const { sessionId } = await this.wire('POST', '/session', { capabilities: { alwaysMatch: browser } });
    this.session = `/session/${sessionId}`;
    await this.wire('POST', `${this.session}/timeouts`, { script: 120_000 });
  }

  async wire(method, path, body) {
    const r = await fetch(this.url + path, { method, body: body === undefined ? undefined : JSON.stringify(body) });
    const { value } = await r.json();
    if (!r.ok) throw new Error(`WebDriver: ${value.error}: ${value.message}\n${this.driver.output.slice(-1500)}`);
    return value;
  }

  /** Runs a function in the page and answers with what it does. */
  async js(run, ...args) {
    const script = `const done = arguments[arguments.length - 1]; (async () => (${run})(...arguments[0]))().then((ok) => done({ ok }), (e) => done({ err: e && typeof e === 'object' && 'message' in e ? { message: String(e.message), kind: e.kind } : { message: String(e) } }));`;
    const value = await this.wire('POST', `${this.session}/execute/async`, { script, args: [args] });
    if (value?.err) throw Object.assign(new Error(value.err.message), value.err);
    return value?.ok;
  }

  invoke = (command, args = {}) => this.js((command, args) => window.__TAURI_INTERNALS__.invoke(command, args), command, args);
  /** A command of the engine, as the interface asks it. */
  call = (command, args = {}) => this.invoke('call', { command, args: JSON.stringify(args) });
  text = () => this.js(() => document.body.innerText);
  /** The first of these that one can see, with this text in it: where it lies, and where it ends. */
  place = (selector, text = '') =>
    this.js((s, text) => {
      for (const el of document.querySelectorAll(s)) {
        if (!el.checkVisibility({ opacityProperty: true, visibilityProperty: true }) || !el.textContent.includes(text) || el.disabled) continue;
        const r = el.getBoundingClientRect();
        if (r.width && r.height && r.bottom > 0 && r.top < innerHeight) return { x: r.x + r.width / 2, y: r.y + r.height / 2, top: r.top, bottom: r.bottom };
      }
      return null;
    }, selector, text);
  /** What stands in it, as one reads it. */
  words = (selector) => this.js((s) => [...document.querySelectorAll(s)].find((el) => el.checkVisibility({ visibilityProperty: true }))?.innerText.trim(), selector);
  shows = async (what) => `${what}; the page says: ${(await this.text().catch(String)).slice(0, 900)}\n${this.log().slice(-1500)}`;
  /** Waits until one sees something, and says what the page shows if it does not come. */
  sees = (selector, text = '', seconds = 30) => until(() => this.place(selector, text).catch(() => null), () => this.shows(`no ${selector} “${text}”`), seconds);
  gone = (selector, text = '', seconds = 10) => until(async () => !(await this.place(selector, text)), () => this.shows(`${selector} “${text}” is still there`), seconds);
  says = (text, seconds = 30) => until(() => this.js((s) => document.body.innerText.includes(s), text).catch(() => false), () => this.shows(`it does not say “${text}”`), seconds);

  /** Presses something with the mouse as soon as it is there and lies still. */
  async tap(selector, text = '', seconds = 15) {
    let last = '';
    const at = await until(async () => {
      const now = await this.place(selector, text).catch(() => null);
      const still = now && last === JSON.stringify(now);
      last = JSON.stringify(now);
      return still && now;
    }, () => this.shows(`no ${selector} “${text}”`), seconds);
    await this.drag(at);
  }

  /** Presses the button that says this. */
  press = (text, seconds) => this.tap('button, a, [role="tab"]', text, seconds);

  /** Keys that are held down together, like `Control+,`. */
  async key(combo) {
    const names = { Enter: '\uE007', Escape: '\uE00C', Shift: '\uE008', Control: '\uE009', Tab: '\uE004', End: '\uE010', Home: '\uE011' };
    const keys = combo.split('+').map((k) => names[k] ?? k);
    await this.wire('POST', `${this.session}/actions`, {
      actions: [{ type: 'key', id: 'keys', actions: [...keys.map((value) => ({ type: 'keyDown', value })), ...keys.toReversed().map((value) => ({ type: 'keyUp', value }))] }],
    });
  }

  /** Types where one is, as a keyboard does. */
  async type(text) {
    const id = Object.values(await this.wire('GET', `${this.session}/element/active`))[0];
    await this.wire('POST', `${this.session}/element/${id}/value`, { text });
  }

  /** Opens a page of the settings. `title`: what stands above it, where that is something else. */
  async settings(name, title = name) {
    await this.key('Control+,');
    await this.sees('.row.set .who');
    // The last ones lie further down.
    await this.tap('.row.set .who, .row.set b', name, 3).catch(async () => {
      await this.key('End');
      await this.tap('.row.set .who, .row.set b', name);
    });
    await this.sees('.page.sets h1', title);
    await sleep(400);
  }

  /** Opens a conversation. */
  async read(subject) {
    await this.tap('.row.letter .sub', subject);
    await this.sees('.page:not(.writer) h1', subject);
    await sleep(500);
  }

  /** Begins a letter, and writes it. */
  async write(to, about, words) {
    await this.tap('.head .write');
    await this.sees('.writer .about');
    await until(() => this.js(() => document.activeElement?.closest('.writer .to') !== null), 'one is not asked for whom it is', 5);
    await sleep(400);
    if (to) {
      await this.type(to);
      await this.key('Enter');
      // Whom one knows is there by name.
      await this.sees('.writer .to .chip');
    }
    await this.tap('.writer .about');
    await this.type(about);
    if (words) {
      await this.tap('.writer .words');
      await this.type(words);
    }
  }
  /** What the letter that is being written says, as its page shows it. */
  written = async () => [await this.words('.writer .about'), (await this.words('.writer .own-words'))?.split('\n')[0]];
  /** Throws the letter away that is being written. */
  async discard() {
    await this.tap('.writer .trash');
    await this.gone('.writer .about');
  }

  /** Presses the mouse at one place, and lets go at another or right there. */
  async drag(from, to = from) {
    const move = (x, y, duration = 0) => ({ type: 'pointerMove', duration, x: Math.round(x), y: Math.round(y), origin: 'viewport' });
    const way = to === from ? [] : [1, 2, 3, 4, 5, 6].map((n) => move(from.x + ((to.x - from.x) * n) / 6, from.y + ((to.y - from.y) * n) / 6, 30));
    const actions = [move(from.x, from.y), { type: 'pointerDown', button: 0 }, ...way, { type: 'pointerUp', button: 0 }];
    await this.wire('POST', `${this.session}/actions`, { actions: [{ type: 'pointer', id: 'mouse', parameters: { pointerType: 'mouse' }, actions }] });
    await this.wire('DELETE', `${this.session}/actions`);
  }

  /** What is on the screen. The driver is not asked for it: that of the WebKit in our AppImage never answers. */
  async shot(name) {
    if (onSession) return void (await run('hidden-picture', [join(out, `${name}.png`)]));
    await run('sh', ['-c', `xwd -root -display ${screen} -silent | magick xwd:- '${join(out, name)}.png'`]);
  }

  log = () => this.driver.output;

  /** The person turns to something else: the window of the app stays, without the focus. */
  async lookAway() {
    if (onSession) {
      await kwin('workspace.activeWindow = null;');
      return void (await until(() => this.js(() => !document.hasFocus()), 'the window keeps the focus', 5));
    }
    const { stdout } = await run('xwininfo', ['-root', '-int'], { DISPLAY: screen });
    // And the pointer goes, to above the window: with the focus on no window, the one below it has it.
    const { stderr } = await run('xdotool', ['mousemove', '700', '3', 'windowfocus', /Window id: (\d+)/.exec(stdout)[1]], { DISPLAY: screen });
    if (stderr) throw new Error(stderr);
    await until(() => this.js(() => !document.hasFocus()), 'the window keeps the focus', 5).catch(async (e) => {
      const { stdout } = await run('xwininfo', ['-root', '-tree'], { DISPLAY: screen });
      throw new Error(`${e.message}: ${stdout}`);
    });
  }

  /** The page that was opened in its browser last. */
  async page() {
    const pages = await until(() => existsSync(this.opened) && readFileSync(this.opened, 'utf8').trim(), () => `no page was opened\n${this.log().slice(-1500)}`);
    rmSync(this.opened);
    return pages.split('\n').at(-1);
  }

  async close() {
    // The app is a child of the driver, and ends with its session. Where a page crashes as it ends, which
    // NVIDIA's driver does now and then, the answer never comes.
    await Promise.race([this.wire('DELETE', this.session).catch(() => {}), sleep(10_000)]);
    await sleep(300);
    await stop(this.driver);
    // Only what belongs to this computer: another walk may be under way with the same file.
    const gone = () => !this.processes(true).length;
    await until(gone, 'the app goes on', 4).catch(async (e) => {
      if (process.env.VERBOSE) console.log(`     ${e.message}: ${this.log().slice(-1500)}`);
      for (const pid of this.processes(true)) {
        try {
          process.kill(pid, 'SIGKILL');
        } catch {} // It went by itself.
      }
      await until(gone, 'the app cannot be killed', 10);
    });
  }
}

// ----- the browser of a person -------------------------------------------------------

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined });

/** Somebody with an account, in a browser with a passkey. */
async function person(name) {
  const context = await browser.newContext({ bypassCSP: true });
  const page = await context.newPage();
  const cdp = await context.newCDPSession(page);
  await cdp.send('WebAuthn.enable');
  await cdp.send('WebAuthn.addVirtualAuthenticator', { options: { protocol: 'ctap2', transport: 'internal', hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true } });
  await page.goto(`${base}/privacy`);
  const session = await page.evaluate(async ([name, invite]) => {
    const post = async (path, body) => {
      const r = await fetch(path, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(body) });
      if (!r.ok) throw new Error(`${path}: ${r.status} ${await r.text()}`);
      return r.json();
    };
    const { id, options } = await post('/api/passkeys/sign-up/start', { name, invite });
    const credential = await navigator.credentials.create({ publicKey: PublicKeyCredential.parseCreationOptionsFromJSON(options.publicKey) });
    return post('/api/passkeys/sign-up/finish', { id, credential: credential.toJSON() });
  }, [name, invite]);
  /** One of the server's own routes: its status, and JSON if it has some. */
  const ask = (method, path, body) =>
    page.evaluate(
      async ([method, path, body]) => {
        const r = await fetch(path, { method, headers: body ? { 'content-type': 'application/json' } : {}, body: body && JSON.stringify(body) });
        return { status: r.status, json: await r.json().catch(() => null) };
      },
      [method, path, body],
    );
  const call = (command, args = {}) =>
    page.evaluate(
      async ([command, args]) => {
        const r = await fetch(`/api/call/${command}`, { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(args) });
        const answer = JSON.parse(await r.text());
        if (!r.ok || answer.err) throw new Error(`${command}: ${r.status} ${JSON.stringify(answer.err ?? answer)}`);
        return answer.ok;
      },
      [command, args],
    );
  /** Lets the app in at the page it opened. */
  async function allow(url) {
    const tab = await context.newPage();
    await tab.goto(url);
    await tab.bringToFront();
    await tab.getByRole('button', { name: texts['cloud.consent.signIn'] }).click();
    await tab.waitForURL(/^http:\/\/127\.0\.0\.1:/, { timeout: 20_000 });
    const said = await tab.locator('body').innerText();
    await tab.close();
    if (!said.includes(texts['native.signIn.doneTitle'])) throw new Error(`the last page says: ${said}`);
    return said;
  }
  return { session, context, page, call, ask, allow };
}

const at = (port, security) => ({ host: '127.0.0.1', port, security, username: '' });
const mailbox = (email) => ({
  email, name: 'Alex Morgan', provider: 'generic', password: 'password',
  config: { auth: 'password', imap: at(ports.IMAPS_PORT, 'tls'), smtp: at(ports.SMTP_PORT, 'none'), caldavUrl: `http://127.0.0.1:${ports.DAV_PORT}/`, carddavUrl: `http://127.0.0.1:${ports.DAV_PORT}/`, acceptInvalidCerts: true, saveSentCopy: null, bodySyncDays: null },
});

/** Somebody writes to Alex. */
async function arrives(subject) {
  const lines = [`HELO x`, `MAIL FROM:<sam@envelope.test>`, `RCPT TO:<alex@envelope.test>`, `DATA`];
  const socket = connect({ host: '127.0.0.1', port: ports.SMTP_PORT });
  const answers = [];
  socket.on('data', (d) => answers.push(String(d)));
  const answered = (n) => until(() => answers.join('').split('\r\n').length > n, () => `SMTP: ${answers.join('')}`, 10);
  await answered(1);
  for (const [i, line] of lines.entries()) {
    socket.write(`${line}\r\n`);
    await answered(i + 2);
  }
  socket.write(`From: Sam Lee <sam@envelope.test>\r\nTo: alex@envelope.test\r\nSubject: ${subject}\r\nMessage-ID: <${Date.now()}@envelope.test>\r\nDate: ${new Date().toUTCString()}\r\n\r\nHello Alex\r\n.\r\n`);
  await answered(lines.length + 2);
  socket.end('QUIT\r\n');
}

// ----- the test --------------------------------------------------------------------

let failed = 0;
const times = {};
async function step(name, run) {
  const began = performance.now();
  try {
    await run();
    console.log(`ok   ${name}  (${Math.round(performance.now() - began)} ms)`);
  } catch (e) {
    failed++;
    console.log(`FAIL ${name}\n     ${String(e.stack ?? e).split('\n').slice(0, 30).join('\n     ')}`);
  }
}
function same(actual, expected, what) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) throw new Error(`${what}: ${JSON.stringify(actual)}, not ${JSON.stringify(expected)}`);
}
function truth(value, what) {
  if (!value) throw new Error(what);
}
/** The conversations in the list, as the page shows them. */
const listed = (app) => app.js(() => [...document.querySelectorAll('.row.letter')].map((r) => r.innerText).filter(Boolean));
/** Whether the rows of the list lie closer together. */
const dense = (app) => app.js(() => {
  const all = [...document.querySelectorAll('.row.letter .sub')].filter((el) => el.checkVisibility({ visibilityProperty: true })).map((el) => el.getBoundingClientRect().y).filter((y) => y > 0 && y < innerHeight).sort((a, b) => a - b);
  return Math.min(...all.slice(1).map((y, i) => y - all[i])) < 43;
});

const inbox = { mailbox: { kind: 'unified', role: 'inbox' }, offset: 0, limit: 50 };
const everything = { ...inbox, mailbox: { kind: 'everything' } };

/** Processor time and memory of the app and its web processes, for as long as nobody does anything. */
async function atRest(app, what, seconds) {
  const all = app.processes();
  for (let i = 0; i < all.length; i++) all.push(...(await run('pgrep', ['-P', String(all[i])])).stdout.split('\n').filter(Boolean).map(Number));
  // Ticks of 10 ms: in the program, and for it in the kernel.
  const spent = (pid) => readFileSync(`/proc/${pid}/stat`, 'utf8').replace(/^.*\) /, '').split(' ').slice(11, 13).reduce((a, b) => a + Number(b), 0) * 10;
  const size = (pid) => Number(/^Pss:\s+(\d+)/m.exec(readFileSync(`/proc/${pid}/smaps_rollup`, 'utf8'))[1]) / 1024;
  const before = all.map(spent);
  await sleep(seconds * 1000);
  const parts = all.map((pid, i) => ({ name: readFileSync(`/proc/${pid}/comm`, 'utf8').trim(), cpu: ((spent(pid) - before[i]) * 60) / seconds, mb: size(pid) }));
  const sum = (of) => parts.reduce((all, part) => all + part[of], 0);
  console.log(`     at rest, ${what}: ${sum('mb').toFixed(0)} MB, ${sum('cpu').toFixed(0)} ms of processor time a minute (${parts.map((p) => `${p.name} ${p.mb.toFixed(0)} MB, ${p.cpu.toFixed(0)} ms`).join('; ')})`);
}

/** Somebody writes to the mailbox elsewhere, by its own mail server. */
async function arrivesElsewhere(subject) {
  const script = `import json, smtplib, sys
b = json.load(sys.stdin)
s = smtplib.SMTP(b['host'], b['port'], timeout=30)
s.starttls()
s.login(b['user'], b['pass'])
s.sendmail('sam@example.com', [b['user']], b['text'])
s.quit()`;
  const child = spawn('python3', ['-c', script], { stdio: ['pipe', 'ignore', 'pipe'] });
  let said = '';
  child.stderr.on('data', (d) => (said += d));
  const text = `From: Sam Lee <sam@example.com>\r\nTo: ${elsewhere.user}\r\nSubject: ${subject}\r\nMessage-ID: <${Date.now()}@example.com>\r\nDate: ${new Date().toUTCString()}\r\n\r\nHello from Sam\r\n`;
  child.stdin.end(JSON.stringify({ ...elsewhere.smtp, user: elsewhere.user, pass: elsewhere.pass, text }));
  const code = await new Promise((r) => child.on('exit', r));
  if (code) throw new Error(`the mail server does not take it: ${said.trim().split('\n').at(-1)}`);
}

/** On a server that runs, whose mailbox has no mail in it. */
async function live() {
  const app = new Computer('live');
  let alex = null;
  try {
    await step('the app signs in to the service, by the address it has', async () => {
      await app.open();
      await app.says(texts['cloud.signIn.title']);
      alex = await person('Desktop test');
      await app.press(texts['cloud.signIn.title']);
      const url = await app.page();
      truth(url.startsWith(`${base}/`), `the page is ${url.split('?')[0]}`);
      await alex.allow(url);
      await until(async () => (await app.invoke('account_state')).signedIn, 'the app is not signed in');
      truth(!existsSync(app.file('data/envelope.db')), 'an engine was started');
      await app.sees('.first input[type="email"]');
      await app.press(texts['cloud.newPasskey.later']);
      await app.gone('.first');
      await app.shot('live-1-signed-in');
    });

    await step('each hears at once what the other does', async () => {
      await until(async () => (await app.invoke('account_state')).live, 'nothing is heard of the server', 30);
      const theme = () => app.js(() => document.documentElement.dataset.theme);
      const other = (await theme()) === 'dark' ? 'light' : 'dark';
      const began = performance.now();
      await alex.call('settings_set', { key: 'theme', value: other });
      await until(async () => (await theme()) === other, 'the setting did not arrive', 10);
      times['a setting made in the browser shows in the app'] = performance.now() - began;
      await app.call('settings_set', { key: 'theme', value: 'dark' });
      same((await alex.call('settings_get')).theme, 'dark', 'the theme');
    });

    await step('tasks and the calendar are the same', async () => {
      const [list] = await alex.call('task_lists');
      await alex.call('task_create', { input: { listId: list.id, title: 'Water the plants', important: true } });
      await app.tap('.way[data-way="todo"]');
      await app.sees('.row.task .who', 'Water the plants', 10);
      await app.shot('live-2-tasks');
      const calendar = (await app.call('calendars')).find((c) => c.kind === 'local');
      const start = Date.now() + 90_000;
      await app.call('event_create', { input: { calendarId: calendar.id, summary: 'Stand-up meeting', allDay: false, start, end: start + 1_800_000, timezone: 'Europe/Istanbul', attendees: [], alarms: [1] } });
      same((await alex.call('occurrences', { from: start - 1000, to: start + 1000 })).map((o) => o.title), ['Stand-up meeting'], 'the calendar in the browser');
      // A minute before it begins.
      await until(() => bus.output.includes('Stand-up meeting'), () => `no reminder: ${bus.output.slice(-600)}\n${app.log().slice(-1500)}`, 60);
    });

    if (elsewhere) {
      await step('a mail account elsewhere is added in the app, and its mail shows', async () => {
        await app.tap('.way[data-way="inbox"]');
        const config = {
          auth: 'password',
          imap: { host: elsewhere.imap.host, port: elsewhere.imap.port, security: 'tls', username: '' },
          smtp: { host: elsewhere.smtp.host, port: elsewhere.smtp.port, security: 'startTls', username: '' },
          caldavUrl: null, carddavUrl: null, acceptInvalidCerts: false, saveSentCopy: null, bodySyncDays: null,
        };
        await app.call('account_add_password', { input: { email: elsewhere.user, name: 'Desktop Test', provider: 'generic', password: elsewhere.pass, config } });
        await until(async () => (await app.call('folders')).length, 'no folders', 60);
        truth(!existsSync(app.file('data/envelope.db')), 'an engine was started');
      });

      await step('a message written in its window is sent, and arrives', async () => {
        const subject = `Written in the app ${Date.now()}`;
        await app.write(elsewhere.user, subject, 'A line from the app, ü ş ğ.');
        await app.shot('live-4-written');
        const began = performance.now();
        await app.tap('.writer .send');
        await until(async () => (await listed(app)).some((row) => row.includes(subject)), async () => `it did not arrive; outbox: ${JSON.stringify((await app.call('outbox')).map((m) => [m.subject, m.state, m.error]))}`, 90);
        times['a message is sent (after 5 s to undo it) and back in the list'] = performance.now() - began;
        // Opened at once, before the server has fetched its text.
        const opened = performance.now();
        await app.tap('.row.letter .sub', subject);
        await app.sees('.page:not(.writer) .said .what', 'A line from the app, ü ş ğ.', 20);
        times['its text, opened as it arrived'] = performance.now() - opened;
        await sleep(500);
        await app.shot('live-5-arrived');
      });

      await step('new mail shows at once, and as a notification', async () => {
        const subject = `Hello from Sam ${Date.now()}`;
        await app.lookAway();
        await arrivesElsewhere(subject);
        const began = performance.now();
        await until(async () => (await listed(app)).some((row) => row.includes(subject)), 'the mail is not in the list', 90);
        times['new mail in the list'] = performance.now() - began;
        await until(() => bus.output.includes(subject), () => `no notification: ${bus.output.slice(-600)}\n${app.log().slice(-1500)}`, 15);
        times['its notification'] = performance.now() - began;
        await app.shot('live-6-new-mail');
      });
    }

    await step('files go there, and come back', async () => {
      const people = Array.from({ length: 300 }, (_, i) => `BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Person ${i}\r\nEMAIL:person${i}@example.com\r\nNOTE:${'long '.repeat(500)}\r\nEND:VCARD\r\n`).join('');
      writeFileSync(app.file('home/people.vcf'), people);
      const books = await app.call('contact_books');
      await app.call('file_import_contacts', { path: app.file('home/people.vcf'), bookId: books[0].id }).catch(async (e) => {
        throw new Error(`${e.message} (${JSON.stringify(books[0])})`);
      });
      await app.call('contacts_export', { bookId: books[0].id, path: app.file('home/back.vcf') });
      same(readFileSync(app.file('home/back.vcf'), 'utf8').split('BEGIN:VCARD').length - 1, 300, 'contacts that came back');
    });

    await step('an agent works, shows in the app, and is removed there', async () => {
      const made = await alex.ask('POST', '/api/agents/tokens', { name: 'Script', scopes: ['calendar.read'], accounts: null, expiresInDays: 1 });
      truth(made.json?.token, `no token: ${made.status} ${JSON.stringify(made.json)}`);
      const mcp = (method, params = {}) =>
        fetch(`${base}/mcp`, {
          method: 'POST',
          headers: { 'content-type': 'application/json', accept: 'application/json, text/event-stream', 'mcp-protocol-version': '2025-11-25', authorization: `Bearer ${made.json.token}` },
          body: JSON.stringify({ jsonrpc: '2.0', id: 1, method, params }),
        }).then(async (r) => ({ status: r.status, text: await r.text() }));
      const tools = await mcp('tools/list');
      same(tools.status, 200, 'the tools');
      truth(tools.text.includes('calendar') || tools.text.includes('event'), tools.text.slice(0, 300));
      const agents = await app.invoke('account_request', { method: 'GET', path: '/api/agents', body: null });
      const script = agents.find((a) => a.name === 'Script');
      truth(script, `the app sees ${JSON.stringify(agents)}`);
      await app.settings(texts['look.set.assistant']);
      await app.sees('.page.sets .fold-head', 'Script', 10);
      await app.shot('live-3-agents');
      await app.invoke('account_request', { method: 'DELETE', path: `/api/agents/${script.id}`, body: null });
      same((await mcp('tools/list')).status, 401, 'the agent after that');
      await app.key('Escape');
    });

    await step('it starts again, signed in', async () => {
      await app.close();
      await app.open();
      await until(async () => (await app.invoke('account_state').catch(() => null))?.live, 'nothing is heard of the server', 30);
      times['heard of the server after a start'] = performance.now() - app.began;
      if (process.env.REST) await atRest(app, 'signed in to the service', Number(process.env.REST));
    });

    await step('signing out leaves nothing', async () => {
      await app.settings(texts['cloud.account.title']);
      await app.tap('.page.sets .opt button', texts['cloud.account.signOut']);
      await app.says(texts['cloud.signIn.title'], 20);
      same((await alex.ask('GET', '/api/devices')).json.length, 1, 'devices');
      await app.close();
    });
  } finally {
    if (alex) console.log(`     the account is deleted: ${(await alex.ask('DELETE', '/api/account', { confirm: 'delete' })).status}`);
  }
}

async function withAnAccount() {
  const app = new Computer('account');
  let alex;

  // A mailbox that an older version left here is none of its business.
  const old = 'SQLite format 3\0 of an older version';
  writeFileSync(app.file('data/envelope.db'), old);
  const untouched = () => {
    same(readFileSync(app.file('data/envelope.db'), 'utf8'), old, 'the old mailbox');
    same(readdirSync(app.file('data')).filter((f) => /^envelope\.db./.test(f)), [], 'files beside the old mailbox');
  };

  await step('the first start asks to sign in, and for nothing else', async () => {
    await app.open();
    await app.says(texts['cloud.signIn.title']);
    await app.shot('1-welcome');
    untouched();
  });

  await step('signing in goes through the browser', async () => {
    alex = await person('Alex Morgan');
    await app.press(texts['cloud.signIn.title']);
    await app.says(texts['desktop.browser.title']);
    await app.shot('2-browser');
    const url = new URL(await app.page());
    same([url.origin, url.searchParams.get('client_id'), url.searchParams.get('code_challenge_method')], [base, 'envelope-desktop', 'S256'], 'the page');
    await alex.allow(url.href);
    await until(async () => (await app.invoke('account_state')).signedIn, 'the app is not signed in');
    await app.sees('.first input[type="email"]');
    await sleep(500);
    await app.shot('3-signed-in');
  });

  await step('mail of the account shows as it arrives there', async () => {
    const began = performance.now();
    await alex.call('account_add_password', { input: mailbox('alex@envelope.test') });
    // What asked for an account goes by itself, also when that was added somewhere else.
    await app.sees('.row.letter .sub', '', 60);
    times['first mail in the app after the account was added'] = performance.now() - began;
    await app.gone('.first');
    await sleep(1500);
    await app.shot('4-mailbox');
  });

  await step('a message opens, with its pictures and files', async () => {
    const { items } = await until(async () => {
      const page = await alex.call('threads', { query: { ...everything, search: 'has:attachment' } });
      return page.items.length ? page : null;
    }, 'no message with a file');
    const detail = await alex.call('thread', { id: items[0].id });
    const message = detail.messages.find((m) => m.attachments.length);
    const got = await app.js(async (id) => {
      const r = await fetch(`att://localhost/file/${id}`).catch((e) => ({ status: String(e) }));
      return { status: r.status, size: r.arrayBuffer ? (await r.arrayBuffer()).byteLength : 0 };
    }, message.attachments[0].id);
    same(got.status, 200, `the file ${JSON.stringify(got)}`);
    truth(got.size > 0, 'the file is empty');
    // Maya's has a picture in it.
    await app.read('New onboarding flow');
    /** In the message itself, and in one that brought its own layout. */
    const pictures = () => app.js(() => [document, ...[...document.querySelectorAll('.page:not(.writer) iframe')].map((f) => f.contentDocument)].flatMap((d) => [...(d?.images ?? [])].map((i) => [i.src.slice(0, 60), i.naturalWidth])));
    await until(
      async () => (await pictures()).some(([src, width]) => src.startsWith('att:') && width > 100),
      async () => `no picture in the message: ${JSON.stringify(await pictures())}`,
      15,
    );
    await app.shot('5-message');
  });

  await step('new mail shows at once, and as a notification', async () => {
    const subject = `Hello ${Date.now()}`;
    // Nobody is told of what they look at.
    await app.lookAway();
    const began = performance.now();
    await arrives(subject);
    await until(async () => (await listed(app)).some((row) => row.includes(subject)), 'the mail is not in the list', 45);
    times['new mail in the list'] = performance.now() - began;
    await until(() => bus.output.includes(subject), () => `no notification: ${bus.output.slice(-600)}\n${app.log().slice(-1500)}`, 10);
  });

  await step('a message is written in the app, with a file, and arrives', async () => {
    const [account] = await app.call('accounts');
    writeFileSync(app.file('home/plan.txt'), 'the plan');
    const [file] = await app.call('file_info', { paths: [app.file('home/plan.txt')] });
    truth(file.path.startsWith('upload:'), `the file is at ${file.path}`);
    const subject = `From the app ${Date.now()}`;
    const data = { accountId: account.id, to: [{ name: null, email: 'alex@envelope.test' }], cc: [], bcc: [], subject, html: '<p>Written here</p>', attachments: [{ filename: file.filename, mimeType: file.mimeType, size: file.size, path: file.path }] };
    const began = performance.now();
    await app.call('send', { draftId: null, data, delayMs: 0, sendAt: null });
    await until(async () => (await listed(app)).some((row) => row.includes(subject)), 'the message did not come back', 45);
    times['a message sent to oneself is in the list'] = performance.now() - began;
    let why;
    await until(async () => {
      // The copy among the sent ones gets another number when the mail server has it.
      const { items } = await app.call('threads', { query: { ...everything, search: `subject:"${subject}"` } });
      const { messages } = await app.call('thread', { id: items[0].id });
      const file = messages.findLast((m) => m.attachments.length)?.attachments[0];
      return file && app.call('attachment_save', { id: file.id, target: app.file('home/back.txt') }).then(() => true, (e) => ((why = e.message), false));
    }, () => `the file cannot be saved: ${why}`, 10);
    same(readFileSync(app.file('home/back.txt'), 'utf8'), 'the plan', 'the file that was saved');
  });

  await step('a link to an address, clicked elsewhere, begins a message here', async () => {
    const again = start(APP, ['mailto:sam@envelope.test?subject=Dinner%20on%20Friday'], app.env);
    same(await again.ended, 0, `the second start ended with\n${again.output.slice(-800)}\n`);
    await until(
      // Whom one knows is there by name.
      async () => (await app.words('.writer .about')) === 'Dinner on Friday' && !!(await app.place('.writer .to .chip', 'Sam Lee')),
      async () => `no message was begun: ${(await app.text()).slice(0, 600)}`,
      10,
    );
    await sleep(400);
    await app.shot('5b-mailto');
    await app.discard();
  });

  await step('a conversation opens in a window of its own', async () => {
    const subject = 'New onboarding flow';
    if (!(await app.place('.page:not(.writer) h1', subject))) await app.read(subject);
    await app.tap('.page:not(.writer) .bar .more');
    await app.tap('.card .item', texts['view.openInWindow']);
    const there = async () => (await windowsOf(subject)).some((line) => line.includes(subject));
    await until(there, async () => `no such window:\n${(await windowsOf(subject)).join('\n')}`, 10);
    await sleep(500);
    await app.shot('5c-own-window');
  });

  if (onSession)
    await step('it scrolls smoothly', async () => {
      const measured = await app.js(async () => {
        const frame = () => new Promise(requestAnimationFrame);
        const during = async (go) => {
          const start = performance.now();
          let frames = 0;
          for (; performance.now() - start < 1500; frames++) {
            go(frames);
            await frame();
          }
          return Math.round((frames / (performance.now() - start)) * 1000);
        };
        // The list goes where the wheel says, down and up again.
        const list = document.querySelector('.list');
        const inList = await during((n) => list.dispatchEvent(new WheelEvent('wheel', { deltaY: n % 80 < 40 ? 31 : -31, bubbles: true, cancelable: true })));
        // As tall as somebody has them who gets newsletters.
        const message = document.querySelector('.page:not(.writer) .body');
        const long = document.createElement('div');
        for (let i = 0; i < 40; i++) {
          const picture = document.createElement('div');
          picture.style.cssText = `height:110px;margin:12px;border-radius:8px;background:linear-gradient(90deg,hsl(${i * 31} 70% 75%),hsl(${i * 61} 70% 55%))`;
          const words = document.createElement('p');
          words.textContent = 'What stands in a long message, line after line, and goes on for a while. '.repeat(6);
          long.append(picture, words);
        }
        message.append(long);
        const inMessage = await during((n) => (message.scrollTop = (n * 31) % Math.max(1, message.scrollHeight - message.clientHeight)));
        long.remove();
        return { inList, inMessage, size: `${innerWidth}x${innerHeight} at ${devicePixelRatio}` };
      });
      console.log(`     frames a second: ${measured.inList} in the list, ${measured.inMessage} in a message (${measured.size})`);
      truth(measured.inList >= 50 && measured.inMessage >= 50, 'it stutters');
    });

  await step('a change made here is there', async () => {
    const { items } = await alex.call('threads', { query: inbox });
    const id = items.find((t) => !t.flagged).id;
    await app.call('set_flags', { threadIds: [id], messageIds: [], change: { flagged: true } });
    same((await alex.call('thread', { id })).thread.flagged, true, 'star');
    await app.key('Escape');
    await app.gone('.page:not(.writer) h1');
    truth(!(await dense(app)), 'the rows are close together already');
    await alex.call('settings_set', { key: 'density', value: 'compact' });
    await until(() => dense(app), 'the setting did not arrive', 8);
  });

  await step('a task goes to an hour by dragging, gets longer, and opens with a click', async () => {
    const [list] = await alex.call('task_lists');
    const day = await app.js(() => new Date().toLocaleDateString('sv'));
    const { id } = await alex.call('task_create', { input: { listId: list.id, title: 'Water the plants', dueDate: day } });
    const due = async () => (await alex.call('tasks_due', { from: Date.now() - 2 * 86_400_000, to: Date.now() + 2 * 86_400_000 })).find((t) => t.id === id);
    await app.tap('.two-ways button', texts['sidebar.modeCalendar']);
    await app.sees('.cal .seg button', texts['calendar.view.week']);
    await sleep(900);
    const task = () => app.place('.cal .ev', 'Water the plants');
    const lies = await app.sees('.cal .ev', 'Water the plants', 10);
    await app.drag(lies, { x: lies.x, y: lies.y + 330 });
    await until(async () => (await due()).dueAt != null, 'the server has no time for it', 10);
    const { dueAt } = await due();
    same(await app.js((at) => new Date(at).getMinutes() % 15, dueAt), 0, 'a quarter of an hour');
    await until(async () => (await task()).y > lies.y + 150, 'it does not lie in the day', 5);
    await sleep(700);
    // Pulled down by its lower edge it takes longer, in steps of a quarter of an hour.
    const tile = await task();
    await app.drag({ x: tile.x, y: tile.bottom - 3 }, { x: tile.x, y: tile.bottom + 48 });
    await until(async () => (await due()).minutes > 45, async () => `it takes ${(await due()).minutes} minutes`, 10);
    same([(await due()).minutes % 15, (await due()).dueAt], [0, dueAt], 'how long it takes, and when it begins');
    await sleep(500);
    await app.shot('5c-task');
    const now = await task();
    await app.drag({ x: now.x, y: now.top + 10 });
    await app.sees('.card .note', '', 10);
    await app.key('Escape');
    await app.gone('.card .note');
    await app.tap('.two-ways button', texts['sidebar.modeMail']);
    await app.sees('.row.letter .sub');
  });

  await step('what this version brought is there to read', async () => {
    await app.settings(texts['settings.tab.about'], 'Envelope');
    await app.tap('.page.sets .fold-head', texts['updates.news']);
    await app.sees('.page.sets .of-version li', '', 10);
    const { version } = await app.invoke('app_info');
    await app.sees('.page.sets .of-app', version, 10);
    await app.shot('5d-news');
    await app.key('Escape');
    await app.tap('.way[data-way="inbox"]');
    await app.sees('.row.letter .sub');
  });

  await step('without the server everything is still there, and what is done waits', async () => {
    await app.tap('.way[data-way="inbox"]');
    await stop(cloud);
    await until(async () => !(await app.invoke('account_state')).online, 'the app does not notice', 60);
    await app.sees('.lens', texts['look.lens.noNet'], 10);
    await sleep(500);
    await app.shot('6-offline');
    truth((await listed(app)).length > 3, 'the list is empty');
  });

  const offline = `Written without the server ${Date.now()}`;
  await step('what is written and sent then is kept, and it says why it did not go', async () => {
    await app.write('sam@envelope.test', offline, 'Nobody shall lose this.');
    await app.tap('.writer .send');
    await app.says(texts['cloud.needsNetwork'], 30);
    await until(async () => JSON.stringify(await app.written()) === JSON.stringify([offline, 'Nobody shall lose this.']), async () => `it shows ${JSON.stringify(await app.written())}`, 10);
    await app.shot('6b-not-sent');
  });

  await step('it starts without the server, and at once', async () => {
    await app.close();
    await app.open();
    await app.sees('.row.letter .sub');
    times['the list after a start without the server'] = performance.now() - app.began;
    await app.shot('7-start-offline');
    cloud = startCloud();
    await ready();
    await until(async () => (await app.invoke('account_state')).live, 'the app does not come back', 90);
    const subject = `Back ${Date.now()}`;
    await arrives(subject);
    await until(async () => (await listed(app)).some((row) => row.includes(subject)), 'the mail is not in the list', 60);
  });

  await step('what was written without the server is a draft there now, and goes when it is sent', async () => {
    const draft = await until(async () => (await alex.call('drafts')).find((d) => d.data.subject === offline), 'the draft did not reach the server', 30);
    truth(draft.data.html.includes('Nobody shall lose this.'), `it says ${draft.data.html}`);
    await app.js(() => window.dispatchEvent(new Event('focus')));
    await app.call('send', { draftId: draft.id, data: draft.data, delayMs: 0, sendAt: null });
    await until(async () => !(await alex.call('outbox')).length, 'it stays in the outbox', 30);
    same((await alex.call('drafts')).filter((d) => d.data.subject === offline).length, 0, 'the draft after it was sent');
  });

  await step('it starts fast with the server', async () => {
    await app.close();
    await app.open();
    await app.sees('.row.letter .sub');
    times['the list after a start'] = performance.now() - app.began;
    if (process.env.REST) {
      await sleep(3_000);
      await atRest(app, 'the same mailbox in an account', Number(process.env.REST));
    }
  });

  await step('it starts anew where it was, with what was being written', async () => {
    const [subject, title] = ['New onboarding flow', 'Written before the update'];
    await app.read(subject);
    await app.write(null, title);
    // As if a newer version had come: a click is all that is left.
    const release = { version: '9.0.0', url: base, installs: true, installed: true, fetching: false, refused: false };
    await app.invoke('plugin:event|emit', { event: 'newer-release', payload: release });
    const [old] = app.processes();
    await app.tap('.side .anew .way', texts['updates.restart']);
    // The one that comes takes it from there at once: so it is looked for all the time.
    const read = () => {
      try {
        const text = readFileSync(app.file('data/again.json'), 'utf8');
        return JSON.parse(text) && text;
      } catch {
        return null; // Not there yet, or not whole.
      }
    };
    const left = await until(read, () => `it does not end\n${app.log().slice(-1500)}`, 15, 1);
    await until(() => app.processes().some((pid) => pid !== old) && !existsSync(app.file('data/again.json')), () => `it did not start again\n${app.log().slice(-1500)}`, 15);
    await sleep(3000);
    await app.shot('7b-started-anew');
    const pids = app.processes();
    truth(pids.length === 1 && pids[0] !== old, `these run: ${pids}, and before ${old}`);
    process.kill(pids[0], 'SIGKILL');
    await app.close();
    // Nobody can look into that one. This one takes the same from there.
    writeFileSync(app.file('data/again.json'), left);
    await app.open();
    await until(async () => (await app.words('.writer .about')) === title, () => `what was written is not open: ${left}`, 20);
    await sleep(500);
    await app.discard();
    // Below it lies what one was reading.
    await app.sees('.page:not(.writer) h1', subject, 10);
  });

  if (process.env.KEEP) {
    // For whoever measures the app at rest afterwards.
    await app.close();
    return;
  }

  if (!remote) {
    await step('whoever may invite makes a link in the app, too', async () => {
      const { id } = (await alex.ask('GET', '/api/session')).json.user;
      // What whoever runs the server does, beside it and with its environment.
      const pid = Number(readFileSync(join(root, 'cloud/run/server.pid'), 'utf8'));
      const env = Object.fromEntries(readFileSync(`/proc/${pid}/environ`, 'utf8').split('\0').filter(Boolean).map((v) => [v.slice(0, v.indexOf('=')), v.slice(v.indexOf('=') + 1)]));
      const said = await run(SERVER, ['may-invite', id, 'yes'], env);
      truth(said.stdout.includes('may invite'), `may-invite: ${said.stdout}${said.stderr}`);
      await app.settings(texts['look.invite.title']);
      await app.tap('.makes', texts['look.invite.make']);
      // Until the server has answered there are only zeros, behind the glass.
      const code = await until(async () => /^(?!0000-0000)[0-9a-z]{4}(-[0-9a-z]{4}){2}$/.exec(await app.words('.invites code'))?.[0], 'no link', 10);
      await sleep(900);
      await app.shot('8-invite');
      const start = (invite) => alex.ask('POST', '/api/passkeys/sign-up/start', { name: 'Ben Guest', invite });
      same([(await start(code)).status, (await start('nonsense')).status], [200, 403], 'what the link opens');
      await app.tap('.takes-back', texts['look.invite.back']);
      await app.tap('.question .push', texts['look.invite.back']);
      await app.sees('.makes', texts['look.invite.make']);
      same((await start(code)).status, 403, 'the link after that');
    });
  }

  await step('signing out leaves nothing of the person', async () => {
    await app.settings(texts['cloud.account.title']);
    await sleep(500);
    await app.shot('8-account');
    await app.tap('.page.sets .opt button', texts['cloud.account.signOut']);
    await until(async () => !(await app.invoke('account_state')).signedIn, 'still signed in');
    await app.says(texts['cloud.signIn.title'], 20);
    await app.shot('9-signed-out');
    const secrets = existsSync(app.file('data/secrets.json')) ? readFileSync(app.file('data/secrets.json'), 'utf8') : '';
    truth(!secrets.includes('refresh'), 'the session is still in the keyring');
    same(await app.js(async () => (await indexedDB.databases()).map((d) => d.name).filter((n) => n.startsWith('envelope-cloud-'))), [], 'what is kept on the disk');
    await until(async () => (await alex.page.evaluate(async () => (await fetch('/api/devices')).json())).length === 1, 'the device is still in the list', 10);
    await app.close();
    untouched();
  });
}

try {
  await ready();
  const answers = (port) =>
    new Promise((r) => {
      const socket = connect({ host: '127.0.0.1', port }, () => (socket.destroy(), r(true)));
      socket.on('error', () => r(false));
    });
  if (!remote) for (const name of ['IMAPS_PORT', 'SMTP_PORT', 'DAV_PORT']) await until(() => answers(ports[name]), `the mail server does not answer at ${name}`, 60);
  await (remote ? live() : withAnAccount());
} catch (e) {
  failed++;
  console.log(`FAIL ${e.stack ?? e}`);
} finally {
  for (const [what, ms] of Object.entries(times)) console.log(`     ${what}: ${Math.round(ms)} ms`);
  await browser.close();
  for (const child of [...running]) child.kill('SIGTERM');
  await Promise.race([Promise.all([...running].map((c) => c.ended)), sleep(15_000)]);
  if (process.env.KEEP) console.log(`kept in ${root}`);
  else rmSync(root, { recursive: true, force: true });
}
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
