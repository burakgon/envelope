// Acceptance test of the updates on macOS: Envelope.app replaces itself with a newer version and starts again as that
// one, by itself where nobody would notice; it comes back when the newer one does not run; and one that was opened in
// its disk image moves to where apps are (scripts/mac/app.mjs says how all that is done and seen).
//
//   bunx tauri signer generate --ci -p test -w /tmp/test.key
//   ENVELOPE_UPDATE_KEY=$(base64 -d -i /tmp/test.key.pub | tail -1) bunx tauri build --debug --bundles app
//   KEY=/tmp/test.key bun scripts/mac-update-e2e.mjs
//
//   # a release before it is out: whether an older Envelope takes it. FOLDER is what scripts/release-mac.sh has made;
//   # with KEY it goes through all that release.yml does, with the same app, signed by somebody made up.
//   RELEASE=FOLDER bun scripts/mac-update-e2e.mjs
//
// The key is one for tests, with the password `test`: what is signed here must never pass for a release. The newer
// versions are the same app with another number in it. All of them are signed by somebody made up, as those of a release
// are all signed by the same: by that the keychain knows whom it gives the session to.
import { randomUUID } from 'node:crypto';
import { createServer } from 'node:http';
import { chmodSync, existsSync, mkdirSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { APP, ID, begin, choose, ended, equal, front, hand, js, labels, log, look, main, out, processes, put, repo, root, run, signIn, sleep, start, ui, until, walk, windows } from './mac/app.mjs';

const PORT = 18640;
const NAME = 'Envelope-macOS.app.tar.gz';
const [KEY, RELEASE] = [process.env.KEY, process.env.RELEASE].map((it) => it && resolve(it));
if (!KEY && !RELEASE) throw new Error('KEY: the key for tests that the app was built for');

// ----- somebody who signs apps -------------------------------------------------------

const made = join(root, 'made');
mkdirSync(made);
const keychain = join(root, `test-${process.pid}.keychain-db`);
const at = (name) => join(made, name);
writeFileSync(at('who.conf'), '[req]\ndistinguished_name=who\nx509_extensions=may\nprompt=no\n[who]\nCN=Envelope Test\n[may]\nbasicConstraints=critical,CA:false\nkeyUsage=critical,digitalSignature\nextendedKeyUsage=critical,codeSigning\n');
await run('/usr/bin/openssl', 'req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '2', '-config', at('who.conf'), '-keyout', at('who.key'), '-out', at('who.crt'));
await run('/usr/bin/openssl', 'pkcs12', '-export', '-inkey', at('who.key'), '-in', at('who.crt'), '-out', at('who.p12'), '-passout', 'pass:test');
await run('security', 'create-keychain', '-p', 'test', keychain);
await run('security', 'set-keychain-settings', keychain);
await run('security', 'unlock-keychain', '-p', 'test', keychain);
await run('security', 'import', at('who.p12'), '-k', keychain, '-f', 'pkcs12', '-P', 'test', '-T', '/usr/bin/codesign');
await run('security', 'set-key-partition-list', '-S', 'apple-tool:,apple:', '-s', '-k', 'test', keychain);
const known = (await run('security', 'list-keychains', '-d', 'user')).split('\n').map((line) => line.trim().replaceAll('"', '')).filter((it) => it && existsSync(it));
await run('security', 'list-keychains', '-d', 'user', '-s', keychain, ...known);
// What the app keeps goes there as well, where the password is known.
await run('security', 'default-keychain', '-d', 'user', '-s', keychain);
const signs = (app) => run('codesign', '--force', '--options', 'runtime', '--sign', 'Envelope Test', '--keychain', keychain, app);

// ----- the versions ------------------------------------------------------------------

let BUNDLE = resolve(process.env.APP ?? join(repo, 'target/debug/bundle/macos/Envelope.app'));
if (RELEASE && KEY) {
  const given = { APPLE_CERTIFICATE: readFileSync(at('who.p12')).toString('base64'), APPLE_CERTIFICATE_PASSWORD: 'test', APPLE_SIGNING_IDENTITY: 'Envelope Test', TAURI_SIGNING_PRIVATE_KEY: readFileSync(KEY, 'utf8'), TAURI_SIGNING_PRIVATE_KEY_PASSWORD: 'test' };
  console.log(await run('env', ...Object.entries(given).map(([k, v]) => `${k}=${v}`), join(repo, 'scripts/release-mac.sh'), BUNDLE, RELEASE));
  // As release.yml does, before an older one takes it.
  console.log(await run(join(repo, 'scripts/mac/opens.sh'), join(RELEASE, 'Envelope-macOS.dmg'), out));
}
if (RELEASE) {
  await run('tar', '-xzf', join(RELEASE, NAME), '-C', root);
  BUNDLE = join(root, 'Envelope.app');
}
const built = await run('plutil', '-extract', 'CFBundleShortVersionString', 'raw', join(BUNDLE, 'Contents/Info.plist'));
/** Another number, as long as the one it takes the place of in the program. */
function changed(by) {
  const [major, minor, patch] = built.split('.');
  const others = [[major, +minor + 1], [+major + 1, '0'.repeat(minor.length)]].map((v) => [...v, String(by).padStart(patch.length, '0')].join('.'));
  return others.find((v) => v.length === built.length);
}
/** One before it, as long: 0.10.9 for 0.11.0, and 0.9.99 for 0.10.0. */
function older() {
  const v = built.split('.').map(Number);
  for (const i of [2, 1, 0].filter((i) => v[i])) {
    const before = v.map((n, at) => (at < i ? n : at === i ? n - 1 : 9)).join('.');
    if (i < 2 || before.length === built.length) return before.padEnd(built.length, '9');
  }
}
/** The app with another number in it. `inside` changes what else is in it. */
async function version(number, inside = () => {}) {
  mkdirSync(at(number));
  const app = join(at(number), 'Envelope.app');
  await run('ditto', BUNDLE, app);
  const program = join(app, 'Contents/MacOS/envelope');
  const bytes = readFileSync(program);
  for (let i = -1; number !== built && (i = bytes.indexOf(built, i + 1, 'latin1')) >= 0; ) bytes.write(number, i, 'latin1');
  writeFileSync(program, bytes);
  await run('plutil', '-replace', 'CFBundleShortVersionString', '-string', number, join(app, 'Contents/Info.plist'));
  inside(program);
  await signs(app);
  return app;
}
/** What a release says of itself (`latest.json`), signed as that version. */
async function offer(number, app) {
  const file = join(at(number), NAME);
  await run('env', 'COPYFILE_DISABLE=1', 'tar', '-czf', file, '-C', at(number), 'Envelope.app');
  await run('env', `TAURI_SIGNING_PRIVATE_KEY_PATH=${KEY}`, 'TAURI_SIGNING_PRIVATE_KEY_PASSWORD=test', 'bun', 'tauri', 'signer', 'sign', '--app-version', number, file);
  const signature = Buffer.from(readFileSync(`${file}.sig`, 'utf8'), 'base64').toString();
  // What is at the top is for Linux.
  return { version: number, app, file, says: { version: number, size: 1, signature: 'of the AppImage', macos: { size: statSync(file).size, signature, needs: '13.3' } } };
}
/** Says what it is, and does nothing else. */
const doesNotRun = (program) => {
  writeFileSync(`${program}.good`, readFileSync(program));
  chmodSync(`${program}.good`, 0o755);
  writeFileSync(program, '#!/bin/sh\n[ "$1" = --version ] && exec "$0.good" "$@"\necho "this one does not run" >&2\nexit 1\n');
};
const [first, next, later, broken] = await Promise.all(
  RELEASE
    ? [version(older())]
    : [version(built), ...[changed(1), changed(2)].map((n) => version(n).then((app) => offer(n, app))), version(changed(3), doesNotRun).then((app) => offer(changed(3), app))],
);

let latest = null;
let fetched = 0;
createServer((ask, answer) => {
  if (latest && ask.url === '/latest/download/latest.json') return void answer.end(JSON.stringify(latest.says));
  if (latest && ask.url === `/download/v${latest.version}/${NAME}`) return void (fetched++, answer.end(readFileSync(latest.file)));
  answer.statusCode = 404;
  answer.end();
}).listen(PORT, '127.0.0.1');

// ----- what is seen of it --------------------------------------------------------------

const data = join(homedir(), 'Library/Application Support/io.github.burakgon.Envelope');
const kept = () => {
  try {
    return JSON.parse(readFileSync(join(data, 'update.json'), 'utf8'));
  } catch {
    return {};
  }
};
const says = (app = APP) => run(join(app, 'Contents/MacOS/envelope'), '--version');
const beside = () => readdirSync('/Applications').filter((name) => name.includes('Envelope') && name !== 'Envelope.app');
/** What somebody has kept in the keychain is there for everything that the same people have signed, as Apple knows them.
 * It does not know this one, and would ask for a password: so each version is named. */
async function nameThem() {
  const said = await Promise.all([first, next.app, later.app].map((app) => run('/bin/sh', '-c', 'codesign -dvvv "$0" 2>&1', app)));
  const names = said.map((text) => `cdhash:${/^CDHash=(\w+)/m.exec(text)[1]}`);
  await run('security', 'set-generic-password-partition-list', '-S', names.join(), '-s', ID, '-k', 'test', keychain);
}
/** Nothing runs, and nothing is known of other versions. */
async function anew() {
  for (const pid of (await run('pgrep', '-f', 'Envelope.app[^ ]*/Contents/MacOS/envelope').catch(() => '')).split('\n').filter(Boolean)) process.kill(Number(pid), 'SIGKILL');
  await run('rm', '-rf', join(data, 'update.json'), ...beside().map((name) => join('/Applications', name)));
}
/** What the app knows of a newer version. */
const newer = () => js('main', () => window.__TAURI_INTERNALS__.invoke('newer_release', { look: 'known' }));
/** The version that started last, as the log has it. Everything else in it says the number that it was built with. */
const started = () => [...readFileSync(log, 'utf8').matchAll(/envelope_app\S*:? Envelope (\S+)/g)].at(-1)?.[1];
/** Waits for another program than `old`, alone. */
const another = (old, seconds = 40) =>
  until(async () => {
    const now = await processes();
    return now.length === 1 && !old.includes(now[0]) && now;
  }, async () => `it did not start again: ${await processes()}`, seconds);
const over = () => until(() => !kept().trial && !beside().length, () => `still on trial: ${JSON.stringify(kept())}, ${beside()}`, 40);
/** macOS asks before it gives a password to an app that it does not know. */
const isAsked = () => ui('get name of window 1', 'SecurityAgent').then(() => true, () => false);

/**
 * A browser has marked it as a download, somebody has let macOS open it, and nobody has moved it with the Finder: so it
 * runs from a place that macOS makes for this one start (App Translocation).
 */
async function lent(there) {
  latest = null;
  await anew();
  await run('sudo', 'rm', '-rf', APP);
  mkdirSync(dirname(there), { recursive: true });
  await run('ditto', first, there);
  await run('xattr', '-w', 'com.apple.quarantine', `00c3;${Math.floor(Date.now() / 1000).toString(16)};Safari;${randomUUID().toUpperCase()}`, there);
  await start(paces, there);
  equal((await run('pgrep', '-f', 'AppTranslocation/.*/Envelope.app/').catch(() => '')) !== '', true, 'that macOS runs it from elsewhere');
  await until(() => ui('get exists sheet 1 of window 1').then((s) => s === 'true', () => false), 'it does not offer to move', 30);
  await sleep(1000);
  await look('it offers to move');
  await ui('click button "Move to Applications" of sheet 1 of window 1');
  await until(async () => (await processes()).length === 1, 'it does not start from there', 40);
  await until(async () => (await windows()).length, 'its window does not come');
  await sleep(2500);
  await look('moved');
  equal(await run('xattr', '-p', 'com.apple.quarantine', APP).catch(() => 'none'), 'none', 'the mark of a download');
  equal(beside().join(), '', 'beside it');
}

const paces = { ENVELOPE_RELEASES: `http://127.0.0.1:${PORT}`, ENVELOPE_RELEASE_AFTER: '2' };
// One may be open still.
await anew();
await put(first);
let old = [];
if (RELEASE) {
  await walk([
    ['an older Envelope makes place for this one', async () => {
      equal(await says(), `Envelope ${older()}`, 'what is there');
      // Of a session that is over it would tell, and wait until somebody can have seen that.
      await run('rm', '-rf', data, join(homedir(), 'Library/Caches', ID));
      await begin(paces, APP, '--minimized');
      old = await until(async () => ((await processes()).length === 1 && (await processes())) || null, 'it does not start');
      latest = { version: built, file: join(RELEASE, NAME), says: { version: built, size: 1, signature: 'of the AppImage', macos: JSON.parse(readFileSync(join(RELEASE, 'macos.json'), 'utf8')) } };
      await another(old, 90).catch(async (e) => {
        throw new Error(`${e.message}\nits windows: ${await labels().catch((e) => e.message)}\n${await js('main', () => document.body.innerText).catch((e) => e.message)}`);
      });
      equal(await says(), `Envelope ${built}`, 'what is there now');
      await until(() => !kept().trial, () => `still on trial: ${JSON.stringify(kept())}`, 40);
      await run('codesign', '--verify', '--strict', APP);
      console.log(`     beside it: ${beside().join() || 'nothing'}`);
      console.log(`     ${await run('spctl', '--assess', '--type', 'execute', '--verbose=2', APP).then(() => 'macOS lets it be opened', (e) => e.message)}`);
      await run('open', APP);
      await until(async () => (await windows()).length, 'its window does not come');
      await sleep(5000);
      await look('the new one');
    }],
  ]);
}
await walk([
  ['a newer version takes its place while it runs, by itself', async () => {
    await start(paces);
    await main.sees('button', 'Sign in');
    await signIn();
    await nameThem();
    await run('open', APP);
    old = await processes();
    // Somebody is there, and works.
    const busy = setInterval(() => void hand('move', 400 + Math.random() * 60, 400).catch(() => {}), 1000);
    try {
      latest = next;
      await until(async () => (await newer())?.installed, async () => `it did not come: ${JSON.stringify(await newer())}`, 40);
      equal(await says(), `Envelope ${next.version}`, 'what is there now');
      equal(beside().join(), '.Envelope.app.before', 'beside it');
      equal(await says('/Applications/.Envelope.app.before'), `Envelope ${built}`, 'the one before');
      await run('codesign', '--verify', '--strict', APP);
      await sleep(5000);
      equal(fetched, 1, 'times it was fetched');
      equal(String(await processes()), String(old), 'the one that runs goes on');
      await look('a newer one waits');
    } finally {
      clearInterval(busy);
    }
  }],
  ['with its window closed, it takes over', async () => {
    await run('open', APP);
    await sleep(500);
    await hand('key', 'cmd+w');
    await until(async () => !(await windows()).length, 'the window stays');
    old = await another(old);
    await sleep(1500);
    equal((await windows()).length, 0, 'windows on the screen');
    if (await isAsked()) {
      await look('the keychain asks');
      throw new Error('the keychain does not know the new version');
    }
    await over();
    await run('open', APP);
    await until(async () => (await windows()).length, 'its window does not come');
    await main.sees('.row.letter .sub');
    equal(started(), next.version, 'the version that runs');
    await sleep(800);
    await look('the newer one');
  }],
  ['in front, with nobody there, the next one takes over and shows the same', async () => {
    await hand('key', 'cmd+2');
    await sleep(1500);
    const place = () => js('main', () => document.querySelector('[aria-current], .on.way')?.textContent ?? document.body.className);
    const was = await place();
    latest = later;
    old = await another(old, 60);
    equal(await says(), `Envelope ${later.version}`, 'what is there now');
    await until(async () => (await windows()).length, 'its window does not come');
    await sleep(3000);
    await look('the next one');
    equal(await place().catch((e) => e.message), was, 'where it is');
    if (!/envelope/i.test(await front())) throw new Error(`${await front()} is in front`);
    await over();
  }],
  ['one that does not run makes place for the one before, and does not come again', async () => {
    await run('open', APP);
    await sleep(400);
    await hand('key', 'cmd+w');
    fetched = 0;
    latest = broken;
    old = await another(old, 60);
    equal(await says(), `Envelope ${later.version}`, 'what is there now');
    equal(kept().refused, broken.version, 'what is not taken again');
    await sleep(8000);
    equal(fetched, 1, 'times it was fetched');
    equal(String(await processes()), String(old), 'it keeps running');
    equal(beside().join(), '', 'beside it');
    for (const pid of await processes()) process.kill(pid, 'SIGTERM');
    await ended();
  }],
  ['what somebody else has put there is only spoken of', async () => {
    latest = null;
    await anew();
    await put(first);
    await run('sudo', 'chown', '-R', 'root:wheel', APP);
    await start(paces);
    await run('open', APP);
    await main.sees('.row.letter .sub', undefined, 30);
    latest = next;
    const found = await until(newer, 'nothing is known of a newer one', 20);
    equal(found.installs, false, 'whether it can be replaced');
    await sleep(4000);
    equal(await says(), `Envelope ${built}`, 'what is there');
    await choose('Envelope', 'Check for Updates…');
    await sleep(2500);
    await look('a newer one to fetch');
    for (const pid of await processes()) process.kill(pid, 'SIGTERM');
    await ended();
    await run('sudo', 'rm', '-rf', APP);
  }],
  ['opened in its disk image, it moves to where apps are', async () => {
    latest = null;
    await anew();
    await run('sudo', 'rm', '-rf', APP);
    const image = at('image');
    mkdirSync(image);
    await run('ditto', first, join(image, 'Envelope.app'));
    await run('hdiutil', 'create', '-quiet', '-volname', 'Envelope', '-srcfolder', image, '-fs', 'HFS+', '-format', 'UDZO', at('Envelope.dmg'));
    await run('hdiutil', 'attach', '-quiet', at('Envelope.dmg'));
    await start(paces, '/Volumes/Envelope/Envelope.app');
    await until(() => ui('get exists sheet 1 of window 1').then((s) => s === 'true', () => false), 'it does not offer to move', 30);
    await sleep(1000);
    await look('it offers to move');
    await ui('click button "Move to Applications" of sheet 1 of window 1');
    await until(async () => (await processes()).length === 1, 'it does not start from there', 40);
    equal(existsSync(APP), true, 'the app is there');
    await until(async () => (await windows()).length, 'its window does not come');
    await sleep(2500);
    await look('moved');
    await until(() => run('hdiutil', 'detach', '-quiet', '/Volumes/Envelope').then(() => true, () => false), 'the image is still in use', 20);
    equal(beside().join(), '', 'beside it');
  }],
  ['unpacked and never moved, it moves there as well', () => lent(join(at('Downloads'), 'Envelope.app'))],
  ['put there by a program, it is asked about only once', () => lent(APP)],
]);
