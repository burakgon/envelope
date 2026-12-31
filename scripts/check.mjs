// Every check there is but those of the desktop app, as many at once as can be: they wait more than they work.
//
//   bun run check:all               all of them
//   bun run check:all rust types    only those with one of these words in their name, and what they need
//
// Says how long each took and what it said last; of one that failed, the end of what it said. All of it is in
// target/check/. The Rust tests are several times as fast with cargo-nextest (https://nexte.st).
import { spawn, spawnSync } from 'node:child_process';
import { createWriteStream, existsSync, mkdirSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { availableParallelism } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium, webkit } from 'playwright';

const repo = fileURLToPath(new URL('..', import.meta.url));
const target = process.env.CARGO_TARGET_DIR ?? join(repo, 'target');
const logs = join(target, 'check');
const has = (program, ...args) => spawnSync(program, args, { stdio: 'ignore' }).status === 0;

const nextest = has('cargo', 'nextest', '--version');
const postgres = has('initdb', '--version') || (existsSync('/usr/lib/postgresql') && readdirSync('/usr/lib/postgresql').length > 0);
const mail = has('dovecot', '--version') && has('radicale', '--version') && has('python3', '-c', 'import aiosmtpd');
const starts = (browser, options) => browser.launch(options).then((it) => it.close().then(() => true), () => false);
const [chrome, safari] = await Promise.all([starts(chromium, { executablePath: process.env.CHROMIUM || undefined }), starts(webkit)]);
const notes = [];
if (!nextest) notes.push('cargo-nextest is not installed: the Rust tests take several times as long.');
if (!postgres) notes.push("PostgreSQL's programs are not installed: most tests of envelope-accounts pass without trying anything.");
if (!safari) notes.push('WebKit does not start here: hostile mail and the walk are only tried in Chromium.');

const few = String(Math.max(2, Math.floor(availableParallelism() / 5)));

/** What there is: the command, what has to be done before, and what it needs in its environment. */
const checks = {
  // The desktop app has the interface in it.
  'app: built': { run: existsSync(join(repo, 'dist/index.html')) ? 'true' : 'bun run build' },
  'app: types': { run: 'bun run check' },
  'app: translations': { run: 'bun run i18n:check' },
  'app: nothing that makes it stutter': { run: 'bun run smooth:check' },
  'app: icons': { run: 'bun scripts/icons.mjs --check' },
  'app: quick add': { run: 'bun run test:quickadd' },
  'app: texts of mail': { run: 'bun run test:mail' },
  'app: times in mail': { run: 'bun run test:times' },
  'app: repeating events': { run: 'bun run test:rrule' },
  'app: hostile mail': { run: `bun run test:hostile quick chromium ${safari ? 'webkit' : ''}` },

  'demo: built': { run: 'bun run build:demo' },
  // A page that has to wait for a processor is slower than anybody has patience for: not all of these at once.
  'demo: walk': { run: 'bun run e2e', after: ['demo: built'], env: { JOBS: few } },
  'demo: walk on a phone': { run: 'bun run e2e:phone', after: ['demo: built'], env: { JOBS: few } },
  // The engine of Safari and of both desktop apps. With what the others leave of the computer: it draws without a graphics card.
  ...(safari ? { 'demo: walk in WebKit': { run: 'bun run e2e', after: ['demo: walk'], env: { JOBS: few, ENGINE: 'webkit' } } } : {}),

  'web: built': { run: 'bun run build:web' },
  'web: walk': { run: 'bun run e2e:web', after: ['web: built'], env: { JOBS: few } },
  'web: walk on a phone': { run: 'bun run e2e:web:phone', after: ['web: built'] },
  'web: offline, updates, notifications': { run: 'bun run test:worker', after: ['web: built'] },

  'rust: format': { run: 'cargo fmt --all --check' },
  // Beside the tests, which it would wait for in the same directory.
  'rust: lints': { run: 'cargo clippy --workspace --all-targets -- -D warnings', after: ['app: built'], env: { CARGO_TARGET_DIR: join(target, 'lints') } },
  'rust: server built': { run: 'cargo build -p envelope-server' },
  'rust: tests built': { run: `cargo ${nextest ? 'nextest run' : 'test'} --workspace --no-run`, after: ['app: built', 'rust: server built'] },
  // Many of them wait, so there can be more than there are processors.
  'rust: tests': {
    run: nextest ? `cargo nextest run --workspace --test-threads ${Math.ceil(availableParallelism() * 1.3)}` : 'cargo test --workspace --lib --bins --tests',
    after: ['rust: tests built'],
  },
  'rust: tests in the documentation': { run: 'cargo test --workspace --doc', after: ['rust: tests built'] },

  'service: everything together': {
    run: mail && postgres ? 'bun scripts/cloud-e2e.mjs' : 'echo "NOT TRIED: needs dovecot, radicale, aiosmtpd and PostgreSQL"',
    after: ['web: built', 'rust: server built'],
  },
};

if (!chrome) {
  console.error('Chromium does not start, which most of this is tried in: bunx playwright install chromium');
  process.exit(2);
}

const words = process.argv.slice(2);
const wanted = new Set();
const want = (name) => {
  wanted.add(name);
  for (const before of checks[name].after ?? []) want(before);
};
for (const name of Object.keys(checks)) if (!words.length || words.some((word) => name.includes(word))) want(name);
if (!wanted.size) {
  console.error(`None has ${words.join(' or ')} in its name. There are:\n  ${Object.keys(checks).join('\n  ')}`);
  process.exit(2);
}

rmSync(logs, { recursive: true, force: true });
mkdirSync(logs, { recursive: true });
for (const note of notes) console.log(note);
const began = performance.now();
const running = new Set();
const seconds = (since) => `${((performance.now() - since) / 1000).toFixed(1).padStart(6)} s`;
const plain = (text) => text.replace(/\x1b\[[0-9;]*m/g, '').trimEnd();

function start(name) {
  const { run, env } = checks[name];
  const since = performance.now();
  const log = join(logs, `${name.replace(/\W+/g, '-')}.log`);
  return new Promise((done) => {
    // A group of its own, so that all of it can be ended.
    const child = spawn('sh', ['-c', run], { cwd: repo, env: { ...process.env, CARGO_TARGET_DIR: target, ...env }, stdio: ['ignore', 'pipe', 'pipe'], detached: true });
    running.add(child);
    const file = createWriteStream(log);
    child.stdout.pipe(file, { end: false });
    child.stderr.pipe(file, { end: false });
    child.on('close', (code) => {
      running.delete(child);
      file.end(() => {
        const said = plain(readFileSync(log, 'utf8')).split('\n').filter((line) => line.trim());
        // After nextest's summary there may be the names of slow tests.
        const last = (said.findLast((line) => /^ *Summary \[/.test(line)) ?? said.at(-1) ?? '').trim().replace(/^Summary \[ *[\d.]+s\] /, '');
        if (stopped) console.log(`     ${seconds(since)}  ${name}: stopped`);
        else if (code === 0) console.log(`ok   ${seconds(since)}  ${name}${run === 'true' ? '' : `  · ${last.slice(0, 90)}`}`);
        else console.log(`FAIL ${seconds(since)}  ${name}\n${said.slice(-30).map((line) => `     ${line.slice(0, 220)}`).join('\n')}\n     (all of it: ${log})`);
        done(code === 0);
        if (stopped && !running.size) process.exit(130);
      });
    });
  });
}

// Stopped in the middle, nothing of it stays: each may clean up, and has some seconds for it.
let stopped = false;
for (const signal of ['SIGINT', 'SIGTERM']) {
  process.on(signal, () => {
    if (stopped) return;
    stopped = true;
    const end = (how) => {
      for (const child of running) {
        try {
          process.kill(-child.pid, how);
        } catch {
          /* it has ended */
        }
      }
    };
    end('SIGTERM');
    setTimeout(() => {
      end('SIGKILL');
      process.exit(130);
    }, 4000);
  });
}

const results = new Map();
/** Each one waits for what it needs, and is left out when that failed. */
const result = (name) => {
  if (!results.has(name)) {
    results.set(name, (async () => {
      const before = await Promise.all((checks[name].after ?? []).map(result));
      return before.every(Boolean) && !stopped ? start(name) : null;
    })());
  }
  return results.get(name);
};
const ended = await Promise.all([...wanted].map(async (name) => [name, await result(name)]));
const failed = ended.filter(([, ok]) => ok === false).length;
const left = ended.filter(([, ok]) => ok === null).map(([name]) => name);
if (left.length) console.log(`not tried, for what they need failed: ${left.join('; ')}`);
console.log(`\n${failed ? `${failed} of ${ended.length} failed` : `all ${ended.length} passed`}, after ${seconds(began).trim()}`);
process.exit(failed ? 1 : 0);
