// A walk through the interface: scenes, each in a window of its own and several of them at once.
import { createServer } from 'node:http';
import { readFile, mkdir } from 'node:fs/promises';
import { availableParallelism } from 'node:os';
import { extname, join, normalize } from 'node:path';
import { chromium, webkit } from 'playwright';
import { astray } from './frames.mjs';

const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.png': 'image/png', '.webp': 'image/webp', '.woff2': 'font/woff2', '.json': 'application/json', '.webmanifest': 'application/manifest+json' };
/** Gives out a folder with a build, on a port of its own. */
export async function serve(root) {
  const server = createServer(async (req, res) => {
    const path = normalize(decodeURIComponent(new URL(req.url, 'http://x').pathname)).replace(/^(\.\.[/\\])+/, '');
    try {
      const file = join(root, path.endsWith('/') ? `${path}index.html` : path);
      const body = await readFile(file);
      res.writeHead(200, { 'content-type': types[extname(file)] ?? 'application/octet-stream' });
      res.end(body);
    } catch {
      res.writeHead(404).end();
    }
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  return { url: `http://127.0.0.1:${server.address().port}/`, close: () => server.close() };
}

/**
 * What one can do in a scene. A selector is a CSS selector, and `text` words it has in it. Whatever is looked for may
 * take its time; what doesn't come within five seconds fails.
 */
export class Hand {
  constructor(page) {
    this.page = page;
  }
  /** What opens in a window of its own while `f` is done. */
  async window(f) {
    const [page] = await Promise.all([this.page.waitForEvent('popup'), f()]);
    page.setDefaultTimeout(5000);
    return new this.constructor(page);
  }
  $(selector, text) {
    return this.page.locator(selector, text === undefined ? undefined : { hasText: text }).filter({ visible: true }).first();
  }
  /** Further down in a list, which goes there with the wheel. */
  async find(selector, text) {
    const { height } = this.page.viewportSize();
    const list = await this.$('.list').boundingBox();
    await this.wait(150);
    await this.page.mouse.move(list.x + list.width / 2, list.y + list.height / 2);
    for (let i = 0, by = 160, last = ''; i < 60; i++) {
      const el = this.$(selector, text);
      const b = (await el.count()) ? await el.boundingBox() : null;
      if (b && b.y > list.y + 4 && b.y + b.height < height - 60) break;
      // At the end of it one looks for it further up.
      const now = await this.page.evaluate(() => [...document.querySelectorAll('.list .row')].map((r) => r.style.transform).join());
      if (now === last) by = -by;
      last = now;
      await this.page.mouse.wheel(0, b ? (b.y <= list.y + 4 ? -160 : 160) : by);
      await this.wait(60);
    }
    await this.wait(200);
    return this.$(selector, text);
  }
  wait(ms) {
    return this.page.waitForTimeout(ms);
  }
  /** Until something lies where it is going to lie. A computer with much to do takes its time for that. */
  async still(selector, text) {
    let last = '';
    let same = 0;
    await this.until(async () => {
      const b = await this.$(selector, text).boundingBox();
      const now = JSON.stringify(b && [b.x, b.y, b.width, b.height].map(Math.round));
      same = b && now === last ? same + 1 : 0;
      last = now;
      return same > 2;
    }, `${selector} does not come to rest`);
    return this.$(selector, text).boundingBox();
  }
  /** Until the rows of the list lie still. */
  async rests() {
    let last = '';
    let same = 0;
    await this.until(async () => {
      const now = await this.page.evaluate(() => [...document.querySelectorAll('.list .row')].map((r) => r.style.transform).join());
      same = now === last ? same + 1 : 0;
      last = now;
      return same > 2;
    }, 'the list does not come to rest');
  }
  async key(...keys) {
    for (const k of keys) await this.page.keyboard.press(k), await this.wait(60);
  }
  type(text) {
    return this.page.keyboard.type(text);
  }
  async click(selector, text, options) {
    await this.$(selector, text).click(options);
  }
  /** It is there to see. */
  sees(selector, text) {
    return this.$(selector, text).waitFor({ state: 'visible' });
  }
  async gone(selector, text) {
    const there = (el) => el.checkVisibility({ opacityProperty: true, visibilityProperty: true });
    await this.until(async () => !(await this.page.locator(selector, text === undefined ? undefined : { hasText: text }).evaluateAll((all, f) => all.some(new Function('return ' + f)()), String(there))), `${selector} ${text ?? ''} is still there`);
  }
  /** Where it lies and how large it is. */
  async box(selector, text) {
    await this.sees(selector, text);
    return this.$(selector, text).boundingBox();
  }
  count(selector, text) {
    return this.page.locator(selector, text === undefined ? undefined : { hasText: text }).count();
  }
  async words(selector, text) {
    return (await this.$(selector, text).innerText()).trim();
  }
  /** Waits for something that comes by itself. */
  async until(check, failure) {
    let last;
    for (const end = Date.now() + 5000; Date.now() < end; await this.wait(60)) if ((last = await check())) return last;
    throw new Error(typeof failure === 'function' ? await failure() : failure);
  }
  is(got, want, what = 'it') {
    if (JSON.stringify(got) !== JSON.stringify(want)) throw new Error(`${what}: ${JSON.stringify(got)}, not ${JSON.stringify(want)}`);
  }
  yes(it, what) {
    if (!it) throw new Error(what);
  }

  // ---------- What there is in Envelope ----------

  /** The rows one sees, by their subject. */
  subjects() {
    return this.page.evaluate(() => {
      const list = document.querySelector('.list')?.getBoundingClientRect();
      if (!list) return [];
      return [...document.querySelectorAll('.row.letter')].filter((el) => el.querySelector('.sub')?.checkVisibility({ opacityProperty: true, visibilityProperty: true })).map((el) => ({ el, y: el.querySelector('.sub')?.getBoundingClientRect().y ?? -1 })).filter((r) => r.y > list.top - 20 && r.y < list.bottom).sort((a, b) => a.y - b.y).map((r) => r.el.querySelector('.sub').textContent);
    });
  }
  row(subject) {
    return this.page.locator('.row.letter .sub', { hasText: subject }).first();
  }
  async rowSees(subject) {
    await this.row(subject).waitFor({ state: 'visible' });
  }
  async rowGone(subject) {
    await this.until(async () => !(await this.subjects()).some((s) => s.includes(subject)), `"${subject}" is still in the list`);
  }
  /** Opens a letter, and waits until one can read it. */
  async open(subject) {
    await this.row(subject).click();
    await this.sees('.page:not(.writer) h1', subject);
    await this.sees('.page:not(.writer) .said');
    await this.still('.page:not(.writer) h1');
  }
  async place(id) {
    await this.click(`.way[data-way="${id}"]`);
    await this.sees(`.way.on[data-way="${id}"]`);
    await this.wait(150);
    await this.rests();
  }
  /** One of the places behind Folders. */
  async folder(name) {
    await this.click('.way[data-way="folder"]');
    await this.item(name);
    await this.sees('.head .title', name);
    await this.wait(150);
    await this.rests();
  }
  async calendar() {
    await this.click('.two-ways button', 'Calendar');
    await this.sees('.cal.own .seg button', 'Week');
    await this.still('.cal');
    await this.wait(250);
  }
  /** One of the settings' pages. `title`: what stands above it, where that is something else. */
  async settings(name, title = name) {
    await this.key('Control+,');
    await this.sees('.row.set .who');
    await this.wait(150);
    await this.rests();
    await this.click('.row.set .who, .row.set b', name);
    await this.sees('.page h1', title);
    await this.wait(350);
  }
  async item(text) {
    await this.click('.card .item:not([hidden])', text);
  }
  async toast(text) {
    await this.sees('.toast', text);
  }
  /** What the white strip says is undone. */
  async undo() {
    await this.click('.toast button', 'Undo');
  }
  /** Begins a new letter and says whom it goes to. */
  /** Files from outside: `[name, type, content, how it is written]` each. */
  async drop(selector, files) {
    const data = await this.page.evaluateHandle((all) => {
      const d = new DataTransfer();
      for (const [name, type, content, how] of all) d.items.add(new File([how === 'base64' ? Uint8Array.from(atob(content), (c) => c.charCodeAt(0)) : content], name, { type }));
      return d;
    }, files);
    for (const type of ['dragenter', 'dragover', 'drop']) await this.$(selector).dispatchEvent(type, { dataTransfer: data });
  }
  async write(to, about, words) {
    await this.key('c');
    await this.sees('.writer .about');
    await this.wait(250);
    if (to) await this.type(to), await this.key('Enter');
    if (about !== undefined) await this.click('.writer .about'), await this.type(about);
    if (words !== undefined) await this.click('.writer .words'), await this.type(words);
  }
}

/**
 * A page of the demo as somebody has it who comes on a Wednesday morning in October: the same day for every run, or
 * something about tomorrow would fail on Sundays. The time goes on from there, unless it `stands`. `session` and
 * `local` are what the browser has kept, `set` are settings of Envelope's.
 */
export async function visit(browser, { size, lang = 'en-US', zone = 'Europe/Istanbul', theme = 'dark', touch = false, calm = false, sharp = touch ? 2 : 1, clock, stands = false, session = {}, local = {}, set }) {
  const context = await browser.newContext({ viewport: { width: size[0], height: size[1] }, locale: lang, timezoneId: zone, colorScheme: theme, reducedMotion: calm ? 'reduce' : 'no-preference', hasTouch: touch, isMobile: touch, deviceScaleFactor: sharp, acceptDownloads: true });
  const page = await context.newPage();
  page.setDefaultTimeout(5000);
  await context.addInitScript(([session, local, set]) => {
    // Only at the first time: what a scene changes stays through a reload.
    if (sessionStorage.getItem('walk')) return;
    sessionStorage.setItem('walk', '1');
    for (const [k, v] of Object.entries(session)) sessionStorage.setItem(k, v);
    for (const [k, v] of Object.entries(local)) localStorage.setItem(k, v);
    if (set) localStorage.setItem('envelope.demo.settings', JSON.stringify({ ...JSON.parse(localStorage.getItem('envelope.demo.settings') ?? '{}'), ...set }));
  }, [session, local, set]);
  await context.addInitScript(([at, stands]) => {
    const Real = Date;
    const began = Number(sessionStorage.getItem('walk.began')) || Real.now();
    sessionStorage.setItem('walk.began', String(began));
    const now = () => (stands ? at : Real.now() - began + at);
    globalThis.Date = new Proxy(Real, {
      construct: (d, args, as) => Reflect.construct(d, args.length ? args : [now()], as === globalThis.Date ? d : as),
      apply: () => new Real(now()).toString(),
      get: (d, k) => (k === 'now' ? now : Reflect.get(d, k)),
    });
  }, [Date.parse(clock ?? process.env.AT ?? '2026-10-14T08:50:00+03:00'), stands]);
  // Whoever is led to a field writes at once. One that is hidden at that moment doesn't take the cursor, and nobody hears of it.
  await context.addInitScript(() => {
    const { focus } = HTMLElement.prototype;
    HTMLElement.prototype.focus = function (...how) {
      focus.apply(this, how);
      if (this.matches('input, textarea, [contenteditable]') && this !== document.activeElement) console.error(`this can't be written in yet: ${this.parentElement?.className} > ${this.outerHTML.slice(0, 160)}`);
    };
  });
  // How often the page has asked for one more picture.
  await context.addInitScript(() => {
    const { requestAnimationFrame: ask } = window;
    window.__pictures = 0;
    window.requestAnimationFrame = (f) => (window.__pictures++, ask.call(window, f));
  });
  return { context, page };
}
/** Whether it goes on being drawn although nothing moves any more: one doesn't see that, but the battery does. */
const restless = (page) => page.evaluate(async () => {
  // The two of the house live as long as one sees them.
  const lives = () => [...document.querySelectorAll('canvas:is(.alive, .sealed)')].some((c) => c.checkVisibility({ visibilityProperty: true, opacityProperty: true }));
  for (let i = 0; i < 30; i++) {
    const was = window.__pictures;
    await new Promise((r) => setTimeout(r, 120));
    if (window.__pictures === was || lives()) return false;
  }
  return true;
}).catch(() => false);
/**
 * Without a graphics card, as where the walks mostly run, the surfaces are plain ones. `ENGINE=webkit` walks in the
 * engine of Safari and of the apps for Linux and macOS instead, where a scene does without what only Chromium can do.
 */
export const launch = (gl) => process.env.ENGINE === 'webkit' ? webkit.launch({ headless: !process.env.HEAD }) : chromium.launch({ executablePath: process.env.CHROMIUM || undefined, headless: !process.env.HEAD, args: gl ? ['--use-angle=gl-egl', '--enable-gpu', '--ignore-gpu-blocklist'] : ['--disable-3d-apis'] });

/** What Safari's engine says of every page: a word for others in `viewport`, and that a mail may not run anything. */
const USUAL = process.env.ENGINE === 'webkit' ? /"interactive-widget" not recognized|^Blocked script execution in 'about:blank'/ : /$^/;

/**
 * Runs scenes against `url`. `ONLY="words"` runs those with these words in their name, `JOBS` says how many at once,
 * `SHOTS=folder` keeps a picture of the end of each, of a second try as well, `SLOW=8` has the pages take eight times as long for everything,
 * `HEAD=1` shows them, `AT=2027-01-03T23:50` has them on another day.
 * A scene that is `chromium: true` asks for something only that one can do.
 * What fails is tried once more at the end, when there is nothing beside it, and only counts if it fails again.
 * `GL=1` uses the graphics card.
 */
export async function walk(url, scenes, { size = [1440, 900], lang = 'en-US', zone = 'Europe/Istanbul', session = {}, local = {}, touch = false, ready = '.row.letter .sub', hand = Hand } = {}) {
  const wanted = scenes.filter((s) => (!process.env.ONLY || process.env.ONLY.split('|').some((w) => s.name.includes(w))) && !(s.chromium && process.env.ENGINE === 'webkit'));
  if (!wanted.length) throw new Error(`no scene is called ${process.env.ONLY}`);
  const jobs = Number(process.env.JOBS) || Math.max(2, Math.min(10, Math.floor(availableParallelism() / 2)));
  const shots = process.env.SHOTS;
  if (shots) await mkdir(shots, { recursive: true });
  const browser = await launch(process.env.GL);
  const began = Date.now();
  let failed = 0;
  const again = [];
  const run = async (s, last, second = false) => {
    const o = { size, lang, zone, touch, theme: 'dark', ...s.with };
    const { context, page } = await visit(browser, { ...o, session: { ...session, ...o.session }, local: { ...local, ...o.local } });
    const problems = [];
    page.on('pageerror', (e) => problems.push(`page error: ${(e.stack ?? e.message).split('\n').slice(0, 3).join(' < ')}`));
    page.on('console', (m) => m.type() === 'error' && !USUAL.test(m.text()) && problems.push(`console: ${m.text().slice(0, 300)}`));
    page.on('dialog', (d) => (problems.push(`a dialog of the browser: ${d.message()}`), d.dismiss()));
    if (process.env.SLOW) await (await context.newCDPSession(page)).send('Emulation.setCPUThrottlingRate', { rate: Number(process.env.SLOW) });
    const w = new hand(page, context, { ...o, name: s.name, shots });
    const file = shots && join(shots, `${s.name.replace(/[^\p{L}\d]+/gu, '-').slice(0, 80)}${second ? '-again' : ''}.png`);
    try {
      await page.goto(url + (o.at ?? ''));
      if (o.ready ?? ready) await w.sees(o.ready ?? ready);
      await w.wait(300);
      await s.run(w);
      w.sound?.();
      if (await restless(page)) problems.push('nothing moves any more, and still it is drawn anew all the time');
      for (const f of await astray(page)) problems.push(`Safari has it read out in the wrong place: ${f}`);
      if (problems.length) throw new Error(problems.join('\n     '));
      console.log(`ok   ${s.name}${second ? ', at the second try' : ''}`);
    } catch (e) {
      last ? failed++ : again.push(s);
      console.log(`${last ? 'FAIL' : 'once more:'} ${s.name}\n     ${[String(e.message ?? e).split('\n').slice(0, e.whole ? 60 : 5).join('\n     '), ...problems].join('\n     ')}`);
    }
    if (file) await page.screenshot({ path: file }).catch(() => {});
    await context.close();
  };
  let next = 0;
  await Promise.all(Array.from({ length: Math.min(jobs, wanted.length) }, async () => {
    while (next < wanted.length) await run(wanted[next++], jobs === 1);
  }));
  for (const s of [...again]) await run(s, true, true);
  await browser.close();
  console.log(`\n${wanted.length} scenes in ${((Date.now() - began) / 1000).toFixed(0)} s${again.length ? `, ${again.length} tried twice` : ''}${failed ? `, ${failed} failed` : ''}`);
  return failed;
}
