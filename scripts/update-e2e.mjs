// Acceptance test of the AppImage: it puts itself into the menu, replaces itself with a newer version
// and starts again as that one, by itself where nobody would notice; and it comes back when the newer
// one does not run.
//
//   bun tauri signer generate --ci -p test -w /tmp/test.key
//   ENVELOPE_UPDATE_KEY=$(base64 -d /tmp/test.key.pub | tail -1) bun run tauri build
//   KEY=/tmp/test.key dbus-run-session -- bun scripts/update-e2e.mjs
//
// The key is one for tests, with the password `test`: what is signed here must never pass for a
// release. The newer versions are the same AppImage with another number in it. APP names another
// AppImage than the one just built, OUT a directory for pictures. It needs WebKitWebDriver, Xvfb,
// xwd and ImageMagick, and mksquashfs, in the PATH or as MKSQUASHFS.
//
//   gh release download v1.2.3 --dir /tmp/draft
//   RELEASE=/tmp/draft dbus-run-session -- bun scripts/update-e2e.mjs
//
// This is for a draft, before it is published: whether an earlier Envelope takes the file as it was
// signed. The earlier one is the same AppImage too, with a lower number, or, with EARLIER, the one
// that people have: a directory with the files of the release before. The WebDriver has to be of
// the WebKit that is in the file, so this wants the system that the release is built on.
import { execFile, execFileSync, spawn, spawnSync } from 'node:child_process';
import { chmodSync, copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, readlinkSync, renameSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';

const repo = new URL('..', import.meta.url).pathname;
const files = (at) => at && { ...JSON.parse(readFileSync(join(at, 'latest.json'), 'utf8')), file: join(at, 'Envelope-x86_64.AppImage') };
const release = files(process.env.RELEASE);
const earlier = files(process.env.EARLIER);
const built = release?.version ?? JSON.parse(readFileSync(join(repo, 'src-tauri/tauri.conf.json'), 'utf8')).version;
const target = process.env.CARGO_TARGET_DIR ?? join(repo, 'target');
const APP = release?.file ?? process.env.APP ?? join(target, `release/bundle/appimage/Envelope_${built}_amd64.AppImage`);
const KEY = process.env.KEY;
const PORT = Number(process.env.PORT ?? 19300);
if (!KEY && !release) throw new Error('KEY: the key for tests that the AppImage was built for');
if (earlier && !release) throw new Error('EARLIER: the release that comes after it goes into RELEASE');
/** Another number, as long as the one it takes the place of in the program. */
function changed(by) {
  const [major, minor, patch] = built.split('.');
  const others = by > 0
    ? [[major, +minor + 1], [+major + 1, '0'.repeat(minor.length)]].map((v) => [...v, String(by).padStart(patch.length, '0')])
    : [[major, minor - 1, patch], [major, minor, patch - 1], [major - 1, '9'.repeat(minor.length), patch]];
  return others.map((v) => v.join('.')).find((v) => v.length === built.length && !v.includes('-'));
}
// Up to 0.7 a newer version came only when the interface asked for it.
const byItself = !earlier || !/^0\.[0-7]\./.test(earlier.version);
const root = mkdtempSync(join(tmpdir(), 'envelope-update-e2e-'));
const out = process.env.OUT ?? join(root, 'out');
mkdirSync(out, { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const run = promisify(execFile);
const env = { ...process.env, TAURI_SIGNING_PRIVATE_KEY_PATH: KEY, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: 'test' };

async function until(check, what, seconds = 30) {
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(100)) {
    const value = await check();
    if (value) return value;
  }
  throw new Error(`${typeof what === 'function' ? what() : what} (after ${seconds} s)`);
}
let failed = 0;
async function step(name, run) {
  const since = Date.now();
  try {
    await run();
    console.log(`ok   ${name} (${((Date.now() - since) / 1000).toFixed(1)} s)`);
  } catch (e) {
    failed++;
    console.log(`FAIL ${name}\n     ${e.message}`);
  }
}
const equal = (a, b, what) => {
  if (a !== b) throw new Error(`${what}: ${a}, not ${b}`);
};

// ----- the versions ----------------------------------------------------------------

const home = join(root, 'home');
const share = join(home, '.local/share');
// Wherever people put it, with whatever is in the path.
const folder = join(home, 'My $Apps');
const file = join(folder, 'Envelope 100%.AppImage');
mkdirSync(folder, { recursive: true });
chmodSync(APP, 0o755);
const runtime = Number(execFileSync(APP, ['--appimage-offset'], { encoding: 'utf8' }));

/**
 * The AppImage with another number in it. What the compiler has put into its code stays: `app_info` says
 * the old one. `inside` changes what else is in it.
 */
async function renumbered(number, inside = () => {}) {
  const at = join(root, number);
  mkdirSync(at);
  await run(APP, ['--appimage-extract'], { cwd: at, maxBuffer: 1 << 26 });
  const tree = join(at, 'squashfs-root');
  const program = join(tree, 'usr/bin/envelope');
  const bytes = readFileSync(program);
  for (let at = -1; (at = bytes.indexOf(built, at + 1, 'latin1')) >= 0; ) bytes.write(number, at, 'latin1');
  writeFileSync(program, bytes);
  inside(tree);
  const squashfs = join(at, 'squashfs');
  await run(process.env.MKSQUASHFS ?? 'mksquashfs', [tree, squashfs, '-comp', 'zstd', '-Xcompression-level', '1', '-root-owned', '-noappend', '-quiet', '-no-progress']);
  const image = join(at, 'Envelope-x86_64.AppImage');
  writeFileSync(image, Buffer.concat([readFileSync(APP).subarray(0, runtime), readFileSync(squashfs)]));
  chmodSync(image, 0o755);
  rmSync(tree, { recursive: true });
  rmSync(squashfs);
  return image;
}

/** What a release says of itself (`latest.json`), signed as that version. */
async function offer(version, file) {
  await run('bun', ['tauri', 'signer', 'sign', '--app-version', version, file], { cwd: repo, env });
  return { version, size: statSync(file).size, signature: Buffer.from(readFileSync(`${file}.sig`, 'utf8'), 'base64').toString(), file };
}

/** Says what it is, and does nothing else. */
const doesNotRun = (tree) => {
  renameSync(join(tree, 'AppRun'), join(tree, 'AppRun.good'));
  writeFileSync(join(tree, 'AppRun'), '#!/bin/sh\n[ "$1" = --version ] && exec "$(dirname "$0")/AppRun.good" "$@"\necho "this one does not run" >&2\nexit 1\n', { mode: 0o755 });
};
const text = join(root, 'text');
writeFileSync(text, 'no program');
/** The version that runs, the one after it, and what comes after that. */
const [version, next, later, broken, noProgram] = release
  ? [earlier?.version ?? changed(-1), { ...release }]
  : await Promise.all([
      built,
      renumbered(changed(1)).then((at) => offer(changed(1), at)),
      renumbered(changed(2)).then((at) => offer(changed(2), at)),
      renumbered(changed(3), doesNotRun).then((at) => offer(changed(3), at)),
      offer(changed(9), text),
    ]);
copyFileSync(earlier?.file ?? (release ? await renumbered(version) : APP), file);
chmodSync(file, 0o755);

let latest = null;
let fetched = 0;
const releases = createServer((ask, answer) => {
  if (latest && ask.url === '/latest/download/latest.json') return void answer.end(JSON.stringify({ ...latest, file: undefined }));
  if (latest && ask.url === `/download/v${latest.version}/Envelope-x86_64.AppImage`) return void (fetched++, answer.end(readFileSync(latest.file)));
  answer.statusCode = 404;
  answer.end();
}).listen(PORT, '127.0.0.1');

// ----- the app ---------------------------------------------------------------------

// A screen in memory: Xvfb takes the first free one, and says which.
const said = join(root, 'screen');
const display = spawn('sh', ['-c', `exec Xvfb -displayfd 3 -screen 0 1300x850x24 -nolisten tcp 3>'${said}'`], { stdio: 'ignore' });
const screen = `:${await until(() => existsSync(said) && readFileSync(said, 'utf8').trim(), 'no screen')}`;
mkdirSync(join(root, 'runtime'), { mode: 0o700 });
const theirs = {
  ...process.env,
  HOME: home, XDG_DATA_HOME: share, XDG_CONFIG_HOME: join(home, '.config'), XDG_CACHE_HOME: join(home, '.cache'), XDG_STATE_HOME: join(home, '.state'), XDG_RUNTIME_DIR: join(root, 'runtime'),
  ENVELOPE_SECRETS: 'file',
  // It looks there every few seconds, and does not wait for hours either.
  ENVELOPE_RELEASES: `http://127.0.0.1:${PORT}`,
  // Nobody signs in here.
  ENVELOPE_SERVER: `http://localhost:${PORT + 1}`,
  DISPLAY: screen, GDK_BACKEND: 'x11', LIBGL_ALWAYS_SOFTWARE: '1', NO_AT_BRIDGE: '1', GSETTINGS_BACKEND: 'memory', LANG: 'en_US.UTF-8',
  ENVELOPE_LOG: 'info', TAURI_AUTOMATION: 'true', TAURI_WEBVIEW_AUTOMATION: 'true',
};
/** The programs that run from the file: which one, and since when. */
const running = () =>
  readdirSync('/proc').filter((pid) => /^\d+$/.test(pid)).flatMap((pid) => {
    try {
      if (!readlinkSync(`/proc/${pid}/exe`).endsWith('/usr/bin/envelope')) return [];
      return readFileSync(`/proc/${pid}/environ`, 'utf8').split('\0').includes(`APPIMAGE=${file}`) ? [Number(pid)] : [];
    } catch {
      return [];
    }
  });
/** How many AppImages are mounted: each has a process that sees to it, also one whose file nobody can see any more. */
const mounted = () =>
  readdirSync('/proc').filter((pid) => {
    try {
      return /^\d+$/.test(pid) && readlinkSync(`/proc/${pid}/exe`).startsWith(file);
    } catch {
      return false;
    }
  }).length;
const drivers = [];
class App {
  async open() {
    const port = PORT + 2 + drivers.length;
    this.log = '';
    this.driver = spawn('WebKitWebDriver', [`--port=${port}`, '--host=127.0.0.1'], { env: theirs, stdio: ['ignore', 'pipe', 'pipe'] });
    drivers.push(this.driver);
    for (const stream of [this.driver.stdout, this.driver.stderr]) stream.on('data', (d) => (this.log += d));
    this.url = `http://127.0.0.1:${port}`;
    await until(async () => (await fetch(`${this.url}/status`).catch(() => null))?.ok, () => `no WebDriver\n${this.log}`);
    const browser = { 'webkitgtk:browserOptions': { binary: file, args: [] } };
    const { sessionId } = await this.wire('POST', '/session', { capabilities: { alwaysMatch: browser } });
    this.session = `/session/${sessionId}`;
    await this.wire('POST', `${this.session}/timeouts`, { script: 60_000 });
  }

  async wire(method, path, body) {
    const r = await fetch(this.url + path, { method, body: body === undefined ? undefined : JSON.stringify(body) });
    const { value } = await r.json();
    if (!r.ok) throw new Error(`WebDriver: ${value.error}: ${value.message}\n${this.log.slice(-1500)}`);
    return value;
  }

  async invoke(command, args = {}) {
    const script = 'const done = arguments[2]; window.__TAURI_INTERNALS__.invoke(arguments[0], arguments[1]).then((ok) => done({ ok }), (e) => done({ err: String(e?.message ?? e) }));';
    const value = await this.wire('POST', `${this.session}/execute/async`, { script, args: [command, args] });
    if (value?.err) throw new Error(value.err);
    return value?.ok;
  }
}
/** One that starts as when somebody logs in, in the tray. */
class InTray {
  log = '';
  constructor() {
    this.process = spawn(file, ['--minimized'], { env: theirs, stdio: ['ignore', 'pipe', 'pipe'] });
    for (const stream of [this.process.stdout, this.process.stderr]) stream.on('data', (d) => (this.log += d));
  }
}
const picture = (name) => spawnSync('sh', ['-c', `xwd -root -display ${screen} -silent | magick xwd:- '${join(out, name)}.png'`]);
const content = (of = file) => execFileSync('sha256sum', [of], { encoding: 'utf8' }).split(' ')[0].replace('\\', '');
const kept = () => {
  try {
    return JSON.parse(readFileSync(join(share, 'envelope/update.json'), 'utf8'));
  } catch {
    return {};
  }
};
/** Waits for another program than `old` that runs from the file, alone. */
const another = (old, log, seconds = 30) =>
  until(() => {
    const pids = running();
    return pids.length === 1 && !old.includes(pids[0]) && pids[0];
  }, () => `it did not start again: ${running()}\n${log().slice(-3000)}`, seconds);
async function end(pid) {
  process.kill(pid);
  await until(() => !running().length, 'it did not end');
}

const app = new App();
const entry = join(share, 'applications/io.github.burakgon.Envelope.desktop');
// Where Envelope is installed as a package, the menu has it.
const packaged = existsSync('/usr/share/applications/io.github.burakgon.Envelope.desktop');
try {
  if (packaged) await step('an AppImage starts, and leaves the menu to the package that is installed', async () => {
    await app.open();
    if (!app.log.includes(`Envelope ${version}`)) throw new Error(`not that version\n${app.log}`);
    await sleep(1000);
    if (existsSync(entry)) throw new Error(readFileSync(entry, 'utf8'));
  });
  else await step('an AppImage starts, and is in the menu', async () => {
    await app.open();
    if (!app.log.includes(`Envelope ${version}`)) throw new Error(`not that version\n${app.log}`);
    const text = await until(() => existsSync(entry) && readFileSync(entry, 'utf8'), () => `no entry\n${app.log}`, 10);
    const check = spawnSync('desktop-file-validate', [entry], { encoding: 'utf8' });
    if (/error|warning/i.test(check.stdout)) throw new Error(check.stdout);
    // As a desktop starts it.
    const parsed = spawnSync('python3', ['-c', 'import gi,sys\ngi.require_version("Gio","2.0")\nfrom gi.repository import Gio\ntry:\n from gi.repository import GioUnix\n I=GioUnix.DesktopAppInfo\nexcept Exception: I=Gio.DesktopAppInfo\na=I.new_from_filename(sys.argv[1]); print(a.get_executable() if a else None)', entry], { encoding: 'utf8' });
    if (parsed.status === 0) equal(parsed.stdout.trim(), file, 'what the entry starts');
    if (!text.includes('Name=Envelope\n')) throw new Error(text);
    picture('before');
  });

  await step('what is not signed as what it is said to be does not replace it, nor what does not start', async () => {
    const before = content();
    // Nothing comes by itself meanwhile.
    await app.invoke('setting_here', { key: 'checkUpdates', value: false });
    await sleep(500);
    for (const [what, wrong] of [
      ['an older version passed off as a newer one', { ...next, version: '9.0.0' }],
      ['a signature of something else', { ...next, signature: next.signature.replace(/^RU../m, 'RUQA') }],
      ['another length', { ...next, size: next.size - 1 }],
      ...(noProgram ? [['what is no program', noProgram]] : []),
    ]) {
      latest = wrong;
      equal((await app.invoke('newer_release', { look: 'now' })).installs, true, 'it can be replaced');
      const error = await app.invoke('release_install', { asked: true }).then(() => null, (e) => e.message);
      if (!error) throw new Error(`${what} was installed`);
      if (wrong === noProgram && !error.includes('does not start here')) throw new Error(error);
      equal(content(), before, what);
    }
    equal(readdirSync(folder).length, 1, 'files beside it');
  });

  const expected = content(next.file);
  let old;
  await step(`a newer version takes its place while it runs${byItself ? ', by itself' : ''}`, async () => {
    latest = next;
    fetched = 0;
    if (byItself) {
      await app.invoke('setting_here', { key: 'checkUpdates', value: true });
      await until(async () => (await app.invoke('newer_release', { look: 'known' }))?.installed, () => `it did not come\n${app.log.slice(-3000)}`);
    } else {
      const found = await app.invoke('newer_release', { look: 'now' });
      equal(JSON.stringify([found.version, found.installs, found.installed]), JSON.stringify([next.version, true, false]), 'what is found');
      equal((await app.invoke('release_install', { asked: false })).installed, true, 'it is there');
    }
    equal(content(), expected, 'the file');
    equal(statSync(file).mode & 0o777, 0o755, 'who may run it');
    // Nothing is fetched twice, and the one that runs goes on, as somebody sees it.
    await app.invoke('release_install', { asked: true });
    await sleep(byItself ? 4000 : 0);
    equal(fetched, 1, 'times it was fetched');
    old = running();
    equal(old.length, 1, 'programs that run');
  });

  await step('a restart brings it, and the one before goes once it runs', async () => {
    await app.invoke('restart', { view: { view: 'mail' } }).catch(() => {});
    const now = await another(old, () => app.log);
    await until(() => app.log.includes(`Envelope ${next.version}`), () => `the log does not say so\n${app.log.slice(-3000)}`, 10);
    if (/already running|does not start|error retrieving|has ended/i.test(app.log)) throw new Error(app.log.slice(-3000));
    await sleep(2500);
    equal(String(running()), String(now), 'it keeps running');
    equal(existsSync(join(share, 'envelope/again.json')), false, 'where the old one was is still to be read');
    picture('after');
    await until(() => !kept().trial && readdirSync(folder).length === 1, () => `still on trial: ${JSON.stringify(kept())}, ${readdirSync(folder)}`, 15);
    await end(now);
  });

  if (!release) {
    await step('in the tray, where nobody sees it, the next one takes over by itself', async () => {
      const tray = new InTray();
      const [first] = await until(() => running().length && running(), () => tray.log);
      latest = later;
      const now = await another([first], () => tray.log);
      await until(() => tray.log.includes(`Envelope ${later.version}`), () => tray.log.slice(-3000), 10);
      if (!readFileSync(`/proc/${now}/cmdline`, 'utf8').includes('--minimized')) throw new Error('it is not in the tray');
      equal(content(), content(later.file), 'the file');
      await until(() => mounted() === 1, () => `${mounted()} are mounted`, 10);
      await until(() => !kept().trial, () => `still on trial: ${JSON.stringify(kept())}`, 15);
      await end(now);
    });

    await step('one that does not run makes place for the one before, and does not come again', async () => {
      const tray = new InTray();
      const [first] = await until(() => running().length && running(), () => tray.log);
      latest = broken;
      fetched = 0;
      const now = await another([first], () => tray.log);
      equal(tray.log.split('this one does not run').length - 1, 2, 'times it was tried');
      equal(content(), content(later.file), 'the file');
      equal(kept().refused, broken.version, 'what is not taken again');
      await sleep(8000);
      equal(fetched, 1, 'times it was fetched');
      equal(String(running()), String(now), 'it keeps running');
      equal(readdirSync(folder).length, 1, 'files beside it');
      await end(now);
    });
  }

  await step('and so it is from then on', async () => {
    const again = new App();
    await again.open();
    const now = release ? next : later;
    if (!again.log.includes(`Envelope ${now.version}`)) throw new Error(`not the newer one\n${again.log}`);
    latest = now;
    equal(await again.invoke('newer_release', { look: 'now' }), null, 'anything newer');
  });
} finally {
  for (const pid of running()) process.kill(pid, 'SIGKILL');
  for (const driver of drivers) driver.kill();
  display.kill();
  releases.close();
  if (!failed) rmSync(root, { recursive: true, force: true });
}
console.log(failed ? `${failed} failed; see ${root}` : 'all steps passed');
process.exit(failed ? 1 : 0);
