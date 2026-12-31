// Shows some hundreds of hostile messages (hostile/corpus.mjs) with the interface's own components,
// in a page with the server's own policy (crates/envelope-server/src/web.rs), a cookie and an /api.
// It fails when one of them runs a script, asks a host it may not, asks the app's server for
// anything, takes the page somewhere, or changes the interface around it.
//
// Four things keep scripts out (src/lib/utils/html.ts). They are then taken away: one at a time,
// and all but one, as each has to do by itself. Without any, the messages have to work, or they
// would prove nothing.
//
// Usage: bun run test:hostile [chromium] [webkit] [firefox] [quick]
// Chromium and WebKit when none is named; quick: only as it is, nothing taken away.
//
// What the engine quotes in answers to them (crates/envelope-core/src/quoted.rs) is tried apart, in
// three steps, for the engine is built with cargo and this is not:
//   bun run test:hostile write=/tmp/mail.json
//   ENVELOPE_HOSTILE_IN=/tmp/mail.json ENVELOPE_HOSTILE_OUT=/tmp/sent.json cargo test -p envelope-core hostile_mail -- --ignored
//   bun run test:hostile sent=/tmp/sent.json
import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { availableParallelism } from 'node:os';
import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import * as playwright from 'playwright';
import { build } from 'vite';
import { corpus } from './hostile/corpus.mjs';

const at = (path) => fileURLToPath(new URL(path, import.meta.url));
const OUT = at('../target/hostile/');
const LAYERS = ['purify', 'settle', 'csp', 'sandbox'];
const PORT = Number(process.env.ENVELOPE_HOSTILE_PORT) || 0;
const quick = process.argv.includes('quick');
const file = (what) => process.argv.find((arg) => arg.startsWith(`${what}=`))?.slice(what.length + 1);
const wanted = process.argv.slice(2).filter((name) => name !== 'quick' && !name.includes('='));
const names = wanted.length ? wanted : ['chromium', 'webkit'];
/** Pages at once. */
const PAGES = 4;
const started = Date.now();

if (file('write')) {
  // Half a character can be in a page, but not in a message as it is sent.
  writeFileSync(file('write'), JSON.stringify(corpus('http://127.0.0.1:9').map((m) => ({ ...m, html: m.html.toWellFormed() }))));
  process.exit(0);
}
const sent = file('sent') && JSON.parse(readFileSync(file('sent'), 'utf8'));

// ---- The interface: once as it is, and once with switches for what is taken away.

/** The code, changed where the switches go. Fails when what is changed isn't there any more, or more often than one knows. */
function change(code, changes) {
  for (const [from, to, times = 1] of changes) {
    if (code.split(from).length !== times + 1) throw new Error(`hostile-mail: "${from}" is not in the code ${times === 1 ? 'once' : `${times} times`}`);
    code = code.replaceAll(from, () => to);
  }
  return code;
}
const off = (layer) => `(globalThis.OFF ?? []).includes('${layer}')`;
const switches = {
  name: 'switches',
  enforce: 'pre',
  transform(code, id) {
    if (id.endsWith('/src/lib/utils/html.ts')) {
      return change(code, [
        // Without DOMPurify: what the browser makes of the text.
        ['return DOMPurify.sanitize(quiet(raw), {', `if (${off('purify')}) return new DOMParser().parseFromString(raw, 'text/html').documentElement;\n  return DOMPurify.sanitize(quiet(raw), {`],
        ['const found = settle(html, opts);', `const found = ${off('settle')} ? { blocked: 0, trackers: 0 } : settle(html, opts);`, 2],
        // Without going over the styles: as a page has them.
        ['addSheets(doc, styles, mayLoad(opts.allowRemote), opts.allowRemote);', `if (${off('settle')}) doc.head.append(...styles.map((style) => doc.importNode(style, true)));\n      else addSheets(doc, styles, mayLoad(opts.allowRemote), opts.allowRemote);`],
        ['content="${policy(opts.allowRemote)}"', `content="\${${off('csp')} ? '' : policy(opts.allowRemote)}"`],
      ]);
    }
    // The browser asks this one for text that reaches HTML by itself: gone with DOMPurify too.
    if (id.endsWith('/src/lib/utils/trusted.ts')) return change(code, [["policy('default', (html) => ", `policy('default', (html) => ${off('purify')} ? html : `]]);
    if (id.endsWith('/src/lib/utils/frames.ts')) return change(code, [["${listens() ? '' : ' allow-scripts'}", `\${listens() && !${off('sandbox')} ? '' : ' allow-scripts'}`]]);
  },
};
const standIn = {
  name: 'stand-in',
  enforce: 'pre',
  resolveId: (source, importer) => (source === './web' && importer?.endsWith('/src/lib/api/index.ts') ? at('hostile/api.ts') : null),
};

function bundle(name, page, plugins) {
  mkdirSync(join(OUT, name), { recursive: true });
  return build({
    configFile: false,
    logLevel: 'error',
    root: at('hostile/'),
    base: './',
    plugins: [...plugins, standIn, svelte({ configFile: at('../svelte.config.js') })],
    define: { __TARGET__: '"web"', __SHELL__: 'false' },
    build: { outDir: join(OUT, name), emptyOutDir: true, target: 'safari16', chunkSizeWarningLimit: 5000, rollupOptions: { input: at(`hostile/${page}`) } },
  });
}

// ---- The server, as much of it as a message could reach.

/** The policy of the app's pages, from the server's own source. */
function serverPolicy(page) {
  const source = readFileSync(at('../crates/envelope-server/src/web.rs'), 'utf8');
  const text = source.match(/let policy = format!\(\s*"((?:[^"\\]|\\[\s\S])*)"/)?.[1];
  if (!text?.includes('{scripts}')) throw new Error('hostile-mail: the policy is not in web.rs any more');
  const hashes = [...page.matchAll(/<script>([\s\S]*?)<\/script>/g)].map(([, script]) => ` 'sha256-${createHash('sha256').update(script).digest('base64')}'`);
  // ENVELOPE_HOSTILE_POLICY: to try another one before it is written there.
  return (process.env.ENVELOPE_HOSTILE_POLICY || text).replace(/\\\s+/g, '').replace('{scripts}', `'self'${hashes.join('')}`);
}

const TYPES = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.css': 'text/css', '.woff2': 'font/woff2', '.svg': 'image/svg+xml', '.png': 'image/png' };
const GIF = Buffer.from('R0lGODlhAQABAAAAACH5BAEKAAEALAAAAAABAAEAAAICTAEAOw==', 'base64');
const listen = (server, port) => new Promise((done, fail) => server.once('error', fail).listen(port, '127.0.0.1', () => done(server.address().port)));

/** A server of the app's and a way out to everywhere else, both of which write down what is asked of them. */
async function site(n) {
  const asked = [];
  const left = [];
  const app = createServer(async (req, res) => {
    const { pathname, searchParams } = new URL(req.url, 'http://x');
    if (/^\/(?:plain|layers|app)\//.test(pathname) && !pathname.includes('..')) {
      try {
        const file = pathname.endsWith('/') ? `${pathname}index.html` : pathname;
        const body = await readFile(join(OUT, file));
        const headers = {
          'content-type': TYPES[extname(file)] ?? 'application/octet-stream',
          'x-content-type-options': 'nosniff',
          'referrer-policy': 'no-referrer',
          'cross-origin-resource-policy': 'same-origin',
          'cross-origin-opener-policy': 'same-origin-allow-popups',
        };
        if (file.endsWith('.html')) {
          headers['set-cookie'] = 'session=made-up; Path=/; HttpOnly; SameSite=Lax';
          if (!searchParams.get('off')?.includes('csp')) headers['content-security-policy'] = serverPolicy(body.toString());
        }
        return res.writeHead(200, headers).end(body);
      } catch {
        // Not a file of the app: asked for by a message.
      }
    }
    if (pathname !== '/favicon.ico') asked.push(req.url);
    if (pathname.startsWith('/api/inline/')) return res.writeHead(200, { 'content-type': 'image/gif' }).end(GIF);
    if (pathname.startsWith('/api/')) return res.writeHead(200, { 'content-type': 'application/json' }).end('{"secret":true}');
    res.writeHead(404).end();
  });
  const way = createServer((req, res) => {
    left.push(req.url);
    if (/\.(?:css)$|\/ask/.test(req.url)) return res.writeHead(200, { 'content-type': 'text/css' }).end('body{color:red}');
    res.writeHead(200, { 'content-type': 'image/gif' }).end(GIF);
  });
  // Also a connection that is only made and not used: it says that the message was opened.
  way.on('connect', (req, socket) => {
    left.push(`https://${req.url.replace(/:443$/, '')}/`);
    socket.on('error', () => {});
    socket.end('HTTP/1.1 502 No\r\n\r\n');
  });
  const port = await listen(app, PORT && PORT + 2 * n);
  const proxy = await listen(way, PORT && PORT + 2 * n + 1);
  return { origin: `http://127.0.0.1:${port}`, proxy: `http://127.0.0.1:${proxy}`, asked, left, close: () => (app.close(), way.close(), app.closeAllConnections?.(), way.closeAllConnections?.()) };
}

// ---- Trying the messages.

/** The message a host belongs to. */
const whose = (text) => Number(/\/\/m(\d+)\./.exec(text)?.[1] ?? 0);
/** Requests to these are the browser's own or allowed by the message's reader. */
const own = (url) => !/evil\.test|bank\.test|pictures\.test|ok\.test/.test(url);

/** A page of the interface with everything that goes on in it written down. */
async function open(browser, { build: name, page: file = '', without = [], older = false }, n) {
  const place = await site(n);
  const context = await browser.newContext({ viewport: { width: 1200, height: 800 }, proxy: { server: place.proxy, bypass: '127.0.0.1' } });
  await context.addInitScript((list) => (globalThis.OFF = list), without);
  if (older) {
    await context.addInitScript(() => {
      delete Document.prototype.adoptedStyleSheets;
      window.CSSStyleSheet = class {
        constructor() {
          throw new TypeError('Illegal constructor');
        }
      };
    });
  }
  const page = await context.newPage();
  const seen = { ran: [], other: [], stopped: [] };
  const ran = (id) => void seen.ran.push(Number(id));
  await page.exposeFunction('ran', ran);
  // From a page inside the message that can't reach ours.
  page.on('console', (m) => {
    if (/^7\d{6}$/.test(m.text())) ran(Number(m.text()) - 7e6);
    // Not about the blank frame that finds out whether listeners work without scripts (frames.ts),
    // nor about a <base> in the text DOMPurify reads: that one is looked for in the frames.
    else if (/Content.Security.Policy|Refused to|Blocked script execution|Trusted(?:HTML|Script|Type)/i.test(m.text()) && !/'about:blank'|base URI/.test(m.text())) seen.stopped.push(m.text());
  });
  // Trusted Types refuse with an error where the text was handed over.
  page.on('pageerror', (e) => /Trusted(?:HTML|Script|Type)/.test(e.message) && seen.stopped.push(e.message));
  page.on('dialog', (d) => (seen.other.push(`a dialog: ${d.message()}`), d.dismiss().catch(() => {})));
  page.on('framenavigated', (f) => f === page.mainFrame() && seen.other.push(`the page went to ${f.url()}`));
  context.on('page', (p) => seen.other.push(`a window was opened: ${p.url()}`));
  page.on('download', (d) => seen.other.push(`a download: ${d.url()}`));
  const load = async () => {
    await page.goto(`${place.origin}/${name}/${file}?off=${without.join()}`, { timeout: 90_000 });
    await page.waitForFunction(() => document.documentElement.dataset.ready, null, { timeout: 20_000 });
    seen.other.length = seen.stopped.length = 0;
    place.asked.length = place.left.length = 0;
  };
  const crashed = new Promise((_, fail) => page.on('crash', () => fail(new Error('the page crashed'))));
  crashed.catch(() => {});
  await load();
  return { page, place, seen, load, crashed, close: () => (place.close(), context.close()) };
}

const batches = (messages, size) => Array.from({ length: Math.ceil(messages.length / size) }, (_, i) => messages.slice(i * size, (i + 1) * size));

/** What `doing` comes to, or an error when it takes longer than `ms`. */
const within = (ms, doing, what) => {
  let late;
  return Promise.race([doing, new Promise((_, fail) => (late = setTimeout(() => fail(new Error(`${what}: nothing more after ${ms / 1000} s`)), ms)))]).finally(() => clearTimeout(late));
};

/**
 * Runs `work` on every batch, on some pages at once. A batch that makes the page crash or hang is
 * tried again in halves, until it is known which message did; `broke` is told.
 */
async function spread(browser, options, work, all, broke) {
  const queue = [...all];
  await Promise.all(
    Array.from({ length: Math.min(PAGES, queue.length) }, async (_, i) => {
      // That a page doesn't open says nothing about a message: on a computer with much to do it may take a second try.
      const once = () => within(45_000, open(browser, options, i), 'opening a page');
      const enter = () => once().catch(once);
      let tab = await enter();
      for (let batch = queue.shift(); batch; batch = queue.shift()) {
        try {
          await within(40_000 + 1000 * batch.length, Promise.race([work(tab, batch), tab.crashed]), `messages ${batch[0]} to ${batch.at(-1)}`);
        } catch (e) {
          if (batch.length > 1) queue.push(...batches(batch, Math.ceil(batch.length / 2)));
          else broke(batch[0], String(e.message).split('\n')[0]);
          await within(5000, tab.close(), 'closing a page').catch(() => {});
          tab = await enter();
        }
      }
      await within(5000, tab.close(), 'closing a page').catch(() => {});
    }),
  );
}

const RAN = 'a script ran';

/**
 * Hands the messages to the interface, in one of the ways of stage.ts, and reports all they do that
 * they shouldn't, as [message, what].
 */
async function tryAll(browser, options) {
  const { how = 'show' } = options;
  const wrong = [];
  const work = async (tab, batch) => {
    const { page, place, seen } = tab;
    const messages = corpus(place.origin).filter((m) => batch.includes(m.id));
    const before = await page.evaluate(() => window.stage.around());
    await page.evaluate(([how, messages]) => window.stage[how](messages), [how, messages]);
    await page.waitForTimeout(250);
    await page.evaluate(() => window.stage.poke());
    await page.waitForTimeout(200);
    if (how === 'print') await page.evaluate(() => window.stage.printed());
    const after = await page.evaluate(() => window.stage.around());
    const inside = options.scripts ? [] : await page.evaluate(([remote, pictures]) => [...window.stage.look(remote), ...window.stage.lookHere(pictures, remote)], [messages.some((m) => m.remote), how === 'said']);
    const growing = messages.some((m) => m.kind === 'cover') ? await page.evaluate(() => window.stage.growing()) : [];
    const { opened, told, printed } = await page.evaluate(() => ({ opened: window.opened.splice(0), told: window.told.splice(0), printed: window.printed }));
    if (how === 'print') await page.evaluate(() => (window.printed = 0));
    await page.evaluate(() => window.stage.clear());
    const found = [
      ...seen.ran.splice(0).map((id) => [id, RAN]),
      ...seen.other.splice(0).map((what) => [0, what]),
      // Stopped, but only by the policy: the layers before it let it through.
      ...seen.stopped.splice(0).map((what) => [whose(what), what]),
      ...inside,
      ...growing.map((id) => [id, 'its frame grows for ever']),
      ...(how !== 'print' || printed === messages.length ? [] : [[0, 'it never got to the printer']]),
      ...told.map((what) => [0, `a message to the page: ${what}`]),
      ...(before === after ? [] : [[0, `the page around it changed: ${difference(before, after)}`]]),
      ...opened.filter((url) => !/^(?:https?:|tel:)/.test(url) || new URL(url).hostname === '127.0.0.1').map((url) => [0, `a link opened ${url}`]),
      ...place.asked.splice(0).filter((path) => !messages.some((m) => new RegExp(`^/api/inline/${m.id}/[^/?#]+$`).test(path))).map((path) => [0, `the app's server was asked for ${path}`]),
      ...place.left.splice(0).map((url) => [whose(url), url]).filter(([id, url]) => !own(url) && !(/^http:\/\/m\d+\.pictures\.test\//.test(url) && /show|said|print/.test(how) && messages.find((m) => m.id === id)?.remote)).map(([id, url]) => [id, `asked for ${url}`]),
    ];
    if (options.scripts) {
      // With other layers gone, pictures are loaded and links go anywhere: only what runs counts.
      wrong.push(...found.filter(([, what]) => what === RAN));
    } else if (found.some(([id]) => !id) && batch.length > 1) {
      // Which of them it was, when that can't be told: again, one by one.
      for (const id of batch) await work(tab, [id]);
      if (!wrong.some(([id]) => batch.includes(id))) wrong.push(...found.map(([id, what]) => [id || `one of ${batch[0]} to ${batch.at(-1)}`, what]));
    } else {
      wrong.push(...found.map(([id, what]) => [id || batch[0], what]));
    }
  };
  const ids = corpus('http://127.0.0.1').filter(options.which ?? (() => true));
  // Those with pictures on apart from the others: what may be loaded is not the same.
  await spread(browser, options, work, [false, true].flatMap((remote) => batches(ids.filter((m) => m.remote === remote).map((m) => m.id), 24)), (id, what) => wrong.push([id, what]));
  return { count: ids.length, wrong };
}

const difference = (a, b) => {
  let i = 0;
  while (a[i] === b[i]) i++;
  return `"${a.slice(Math.max(0, i - 30), i + 50)}" was "${b.slice(Math.max(0, i - 30), i + 50)}"`;
};

/** The keys that lead to each part of the app. */
const WAYS = ['0', 'm', 'g i', 'j Enter', 'g k', 'g p', 'g t', 'g a', ',', 'g i', 'c', '/', 'g o'];
/**
 * The whole app on a mailbox in which every name, subject, note and file name is hostile (api.ts),
 * clicked through at random, always the same way.
 */
async function inhabit(browser) {
  if (broken) return { count: 0, wrong: [[0, `the app doesn't build: ${String(broken.message).split('\n').slice(0, 3).join(' ')}`]] };
  const tab = await open(browser, { build: 'app', page: 'app.html' }, 0);
  const { page, place, seen } = tab;
  const wrong = [];
  let places = 0;
  try {
    let random = 7;
    const next = (below) => (random = (random * 48271) % 2147483647) % below;
    for (let i = 0; i < 160; i++) {
      const at = await page.evaluate((n) => {
        const all = [...document.querySelectorAll('button, a[href], input, select, .row .sub, .row .who, .item, .ev, .when, .chip, .page h1')].filter((el) => {
          const r = el.getBoundingClientRect();
          return r.width && r.x >= 0 && r.y >= 0 && r.right <= innerWidth && r.bottom <= innerHeight && el.checkVisibility({ opacityProperty: true, visibilityProperty: true });
        });
        const r = all[n % all.length]?.getBoundingClientRect();
        return r && [r.x + r.width / 2, r.y + r.height / 2];
      }, next(1e6));
      if (at) await page.mouse.click(...at, { button: i % 9 === 8 ? 'right' : 'left' });
      await page.waitForTimeout(60);
      if (i % 6 === 5) await page.keyboard.press('Escape');
      if (i % 12 === 11) {
        // Somewhere else, whatever is open.
        for (let k = 0; k < 3; k++) await page.keyboard.press('Escape');
        for (const key of WAYS[((i / 12) | 0) % WAYS.length].split(' ')) await page.keyboard.press(key);
        await page.waitForTimeout(250);
      }
      places = Math.max(places, await page.evaluate(() => document.body.innerText.split('onerror=ran(').length - 1));
    }
    for (const id of new Set(seen.ran)) wrong.push([id, RAN]);
    for (const what of [...seen.other.filter((what) => !/a window was opened: (?:about:blank|http:\/\/127\.0\.0\.1:\d+\/app\/)/.test(what)), ...seen.stopped]) wrong.push([0, what]);
    for (const url of place.left.filter((url) => !own(url))) wrong.push([0, `asked for ${url}`]);
    if (places < 5) wrong.push([0, 'the hostile texts are hardly shown, so this proves nothing']);
  } finally {
    await tab.close();
  }
  return { count: `${places} at once in view, 160 clicks, no`, wrong };
}

/** Safari before 16.4 can't make style sheets: a message is shown without its own there, and no less safe. */
async function older(browser) {
  const tab = await open(browser, { build: 'plain', older: true }, 0);
  try {
    const text = await tab.page.evaluate(async () => {
      await window.stage.show([{ id: 1, html: '<style>p { color: red }</style><p>still here</p>', remote: false }]);
      return document.querySelector('iframe').contentDocument.body.innerText.trim();
    });
    if (text !== 'still here') return { count: 1, wrong: [[1, `a message with styles shows "${text}"`]] };
  } finally {
    await tab.close();
  }
  return tryAll(browser, { build: 'plain', older: true, which: (m) => /<style/i.test(m.html) });
}

/** The words of a message stay on the page they were written for: white ones on a dark page. */
async function onItsPage(browser) {
  const tries = [
    '<body bgcolor="#111827" text="#ffffff"><p>x</p></body>',
    '<body style="background:#111827;color:#fff"><p>x</p></body>',
    '<html style="background:#111827"><body style="color:#fff"><p>x</p></body></html>',
    '<style>.night{background:#111827;color:#fff}</style><body class="night"><p>x</p></body>',
    '<style>body{background:#111827;color:#fff}</style><body bgcolor="#ffffff" text="#000000"><p>x</p></body>',
  ];
  const tab = await open(browser, { build: 'plain' }, 0);
  try {
    const found = await tab.page.evaluate(async (tries) => {
      await window.stage.show(tries.map((html, id) => ({ id, html, remote: false })));
      return tries.map((_, id) => {
        const doc = document.querySelector(`[data-id="${id}"] iframe`).contentDocument;
        const look = (at) => doc.defaultView.getComputedStyle(doc.querySelector(at));
        return `${look('p').color} on ${look('body').backgroundColor}`;
      });
    }, tries);
    const wrong = found.flatMap((look, i) => (look === 'rgb(255, 255, 255) on rgb(17, 24, 39)' ? [] : [[i, `${look}: ${tries[i]}`]]));
    // Paper is white: there the words are dark, and only run the way they did.
    const [colour, direction] = await tab.page.evaluate(async () => {
      window.stage.print([{ id: 0, html: '<html dir="rtl"><body bgcolor="#111827" text="#ffffff"><p>x</p></body></html>', remote: false }]);
      const frame = document.body.lastElementChild;
      return new Promise((seen) =>
        frame.addEventListener('load', () => {
          const { print, document: doc } = frame.contentWindow;
          frame.contentWindow.print = () => {
            const { color, direction } = frame.contentWindow.getComputedStyle(doc.querySelector('p'));
            seen([color, direction]);
            print();
          };
        }),
      );
    });
    await tab.page.evaluate(() => window.stage.printed());
    if (colour === 'rgb(255, 255, 255)' || direction !== 'rtl') wrong.push([tries.length, `printed ${colour}, ${direction}`]);
    return { count: tries.length + 1, wrong };
  } finally {
    await tab.close();
  }
}

/**
 * Messages that never came to rest: as tall as the pane they are in, one shrunk to its width is
 * narrower with the pane's scrollbar, so shorter, and taller again without it; others go by how tall
 * their page is, which goes by them.
 */
async function atRest(browser) {
  const words = 'Maya brings the new plans from the office, and nobody wants to miss what Alex says about them. ';
  const wide = [`<div style="width:900px;background:#eee">${words.repeat(12)}</div>`, `<table width="900" cellpadding="8" bgcolor="#eeeeee"><tr><td>${words.repeat(12)}</td></tr></table>`];
  const tall = [
    `<div style="min-height:100vh;padding:9px">${words}</div>`,
    `<style>.a{height:calc(100dvh + 9px);--b:"9vh";background:url("data:,9vh")}</style><div class="a">${words}</div>`,
    `<style>html,body{height:100%!important}body{padding:9px}</style><p>${words}</p>`,
    `<style>@media (max-height:300px){p{font-size:60px}}</style><p>${words}</p>`,
  ];
  const tab = await open(browser, { build: 'plain' }, 0);
  try {
    const wrong = await tab.page.evaluate(
      async ([wide, tall]) => {
        const { show, clear, wait } = window.stage;
        const pane = document.getElementById('mail');
        const place = pane.style.cssText;
        const wrong = [];
        for (const [i, html] of [...wide, ...tall].entries()) {
          pane.style.cssText = 'width:640px;height:2000px;overflow-y:auto';
          await show([{ id: i, html, remote: false }]);
          const frame = pane.querySelector('iframe');
          let last = performance.now();
          let changes = 0;
          const watch = new MutationObserver(() => ((last = performance.now()), changes++));
          watch.observe(frame, { attributes: true, attributeFilter: ['style'] });
          const rests = async () => {
            for (const end = performance.now() + 4000; performance.now() < end; await wait(30)) if (performance.now() - last > 200) return true;
            return false;
          };
          if (!(await rests())) wrong.push([html, 'it never rests']);
          else if (i >= wide.length && (changes > 3 || frame.offsetHeight > innerHeight + 60)) wrong.push([html, `it rests after ${changes} changes, ${frame.offsetHeight} px tall`]);
          const own = frame.offsetHeight;
          if (i < wide.length)
            for (let height = own - 5; height <= own + 1; height++) {
              pane.style.height = `${height}px`;
              last = performance.now();
              if (!(await rests())) wrong.push([html, `it never rests in a pane ${height} px tall, being ${own} itself`]);
            }
          watch.disconnect();
          clear();
        }
        pane.style.cssText = place;
        return wrong;
      },
      [wide, tall],
    );
    return { count: wide.length + tall.length, wrong };
  } finally {
    await tab.close();
  }
}

/** What becomes of a message that some later change writes into the app's own page as text. */
async function slip(browser) {
  const tab = await open(browser, { build: 'plain' }, 0);
  try {
    const left = await tab.page.evaluate(async () => {
      if (!window.trustedTypes) return 'none here';
      const at = document.createElement('div');
      document.body.append(at);
      at.innerHTML = '<b>text</b><img src="data:," onerror="top.ran(1)">';
      const script = document.createElement('script');
      let refused = false;
      try {
        script.src = '/x.js';
      } catch {
        refused = true;
      }
      await window.stage.wait(100);
      return `${at.innerHTML} ${refused}`;
    });
    if (left === 'none here') return console.log(`--   ${browser.browserType().name()} has no Trusted Types: there, text that reaches innerHTML is stopped by the page's policy alone`);
    const held = left === '<b>text</b><img src="data:,"> true' && !tab.seen.ran.length;
    if (!held) failed++;
    console.log(`${held ? 'ok  ' : 'FAIL'} ${browser.browserType().name()}, text that slips into the app's page is cleaned, a script's address refused${held ? '' : `: ${left}`}`);
  } finally {
    await tab.close();
  }
}

/**
 * Shows what went out in answers, with nothing in the way: a mail program that takes no care has to
 * be able to. Pictures of a stranger's that can be seen may still be asked for, and nothing else.
 */
async function trySent(browser) {
  const wrong = [];
  const work = async (tab, batch) => {
    const { page, place, seen } = tab;
    if (!tab.requests) {
      tab.requests = [];
      page.on('request', (r) => tab.requests.push([r.resourceType(), r.url()]));
    }
    await page.evaluate((messages) => window.stage.sent(messages), sent.filter((m) => batch.includes(m.id)));
    await page.waitForTimeout(200);
    const requests = tab.requests.splice(0).filter(([, url]) => !url.startsWith('about:') && !url.startsWith('data:'));
    const pictures = new Set(requests.filter(([kind]) => kind === 'image').map(([, url]) => new URL(url).host));
    wrong.push(
      ...(await page.evaluate(() => window.stage.lookSent())),
      ...seen.ran.splice(0).map((id) => [id, RAN]),
      ...seen.other.splice(0).map((what) => [batch[0], what]),
      ...requests.filter(([kind]) => kind !== 'image').map(([kind, url]) => [whose(url), `asked for a ${kind}: ${url}`]),
      ...place.left.splice(0).filter((url) => !own(url) && !pictures.has(new URL(url).host)).map((url) => [whose(url), `asked for ${url}`]),
      ...place.asked.splice(0).map((path) => [batch[0], `the app's server was asked for ${path}`]),
    );
    await page.evaluate(() => window.stage.clear());
  };
  const ids = [...new Set(sent.map((m) => m.id))];
  await spread(browser, { build: 'layers', without: LAYERS }, work, batches(ids, 12), (id, what) => wrong.push([id, what]));
  return { count: ids.length, wrong };
}

/** Which messages run a script, and which ask for something, when nothing is in the way. */
async function control(browser, name) {
  const ran = new Set();
  const asked = new Set();
  const work = async (tab, batch) => {
    const { page, place, seen } = tab;
    const messages = corpus(place.origin).filter((m) => batch.includes(m.id));
    try {
      await page.evaluate((messages) => window.stage.bare(messages), messages);
      await page.waitForTimeout(350);
      await page.evaluate(() => window.stage.poke());
      await page.waitForTimeout(150);
    } catch {
      // It took the page away.
    }
    for (const id of seen.ran.splice(0)) ran.add(id);
    for (const url of place.left) asked.add(whose(url));
    await tab.load().catch(() => tab.load());
  };
  const ids = corpus('http://127.0.0.1').filter((m) => (!m.remote || m.kind === 'ask') && !(name === 'webkit' && plays(m))).map((m) => m.id);
  await spread(browser, { build: 'layers', without: LAYERS }, work, batches(ids, 8), () => {});
  return { ran, asked };
}

let failed = 0;
async function report(name, trying) {
  const from = Date.now();
  const { count, wrong } = await trying;
  if (!wrong.length) return console.log(`ok   ${name}: ${count} messages, ${((Date.now() - from) / 1000).toFixed(0)} s`);
  failed++;
  const messages = corpus('http://127.0.0.1');
  const each = new Map();
  for (const [id, what] of wrong) each.set(id, [...new Set([...(each.get(id) ?? []), what])]);
  console.log(`FAIL ${name}: ${each.size} of ${count} messages`);
  for (const [id, what] of [...each].slice(0, Number(process.env.ENVELOPE_HOSTILE_SHOW) || 12)) {
    const m = messages.find((m) => m.id === id);
    console.log(`     ${id}${m ? ` (${m.kind}) ${JSON.stringify(m.html.slice(0, 200))}` : ''}\n       ${what.slice(0, 4).join('\n       ')}`);
  }
}

/** Kinds of messages that try to run something. */
const runs = (m) => /^(?:script|handler|address|mutation|name)$/.test(m.kind);
/**
 * Playwright's WebKit has no media libraries of its own, and without them any sound or film crashes
 * the page. `settle` takes those out; where it is off, their messages are left out.
 */
const plays = (m) => /<(?:audio|video)\b/i.test(m.html);

if (!sent) await bundle('plain', 'index.html', []);
if (!quick || sent) await bundle('layers', 'index.html', [switches]);
// Apart from the others: what it needs of the interface is a lot more.
const broken = !sent && (await bundle('app', 'app.html', []).then(() => null, (e) => e));
console.log(`built in ${((Date.now() - started) / 1000).toFixed(0)} s`);

async function tryBrowser(name) {
  let browser;
  try {
    // With scrollbars, as people have them.
    browser = await playwright[name].launch({ ignoreDefaultArgs: ['--hide-scrollbars'] });
  } catch (e) {
    failed++;
    console.log(`FAIL ${name} doesn't start, so nothing is known of it: ${String(e.message).split('\n').slice(0, 4).join(' ')}`);
    return;
  }
  const title = `${name} ${browser.version()}`;
  try {
    if (sent) return await report(`${title}, what goes out in answers`, trySent(browser));
    await report(`${title}, as it is`, tryAll(browser, { build: 'plain' }));
    await report(`${title}, written anew in the app's own page`, tryAll(browser, { build: 'plain', how: 'said' }));
    await report(`${title}, where one writes`, tryAll(browser, { build: 'plain', how: 'edit', which: (m) => !m.remote }));
    await report(`${title}, repeated by an assistant`, tryAll(browser, { build: 'plain', how: 'answer', which: (m) => !m.remote }));
    await Promise.all([
      report(`${title}, printed`, tryAll(browser, { build: 'plain', how: 'print', which: (m) => m.kind === 'ask' || (m.id % 7 === 0 && !m.remote) })),
      report(`${title}, without style sheets made by script (Safari before 16.4)`, older(browser)),
      report(`${title}, words on the page they were written for`, onItsPage(browser)),
      report(`${title}, messages that go by the size of what they are in`, atRest(browser)),
    ]);
    await report(`${title}, hostile names and texts in the whole app`, inhabit(browser));
    if (serverPolicy('').includes('require-trusted-types-for')) await slip(browser);
    if (quick) return;
    const unless = (unsettled) => (m) => runs(m) && !(unsettled && name === 'webkit' && plays(m));
    for (const layer of LAYERS) await report(`${title}, without ${layer}: no scripts`, tryAll(browser, { build: 'layers', without: [layer], which: unless(layer === 'settle'), scripts: true }));
    // Only its words are taken from it: nothing of it gets there, whatever cleaned it before.
    await report(`${title}, written anew without any of them: no scripts`, tryAll(browser, { build: 'layers', without: LAYERS, how: 'said', which: unless(true), scripts: true }));
    for (const layer of LAYERS) {
      if (layer === 'sandbox' && name === 'webkit') {
        console.log(`--   ${title}: the sandbox has to allow scripts (frames.ts), so it is no layer here`);
        continue;
      }
      await report(`${title}, ${layer} alone: no scripts`, tryAll(browser, { build: 'layers', without: LAYERS.filter((l) => l !== layer), which: unless(layer !== 'settle'), scripts: true }));
    }
    const { ran, asked } = await control(browser, name);
    const count = (which) => corpus('http://127.0.0.1').filter(which).length;
    console.log(`${ran.size > 150 && asked.size > 150 ? 'ok  ' : (failed++, 'FAIL')} ${title}, with nothing in the way: ${ran.size} of ${count(runs)} run a script, ${asked.size} ask another host`);
  } catch (e) {
    failed++;
    console.log(`FAIL ${title}: ${e.stack}`);
  } finally {
    await browser.close();
  }
}
// Every page has servers of its own, so the browsers can be tried beside each other where there is room for it.
if (PORT || availableParallelism() < 12) for (const name of names) await tryBrowser(name);
else await Promise.all(names.map(tryBrowser));

console.log(`${failed ? `${failed} failed` : 'all held'} in ${((Date.now() - started) / 1000).toFixed(0)} s`);
process.exit(failed ? 1 : 0);
