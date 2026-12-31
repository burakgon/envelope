// A finger in place of the mouse: what one can do in a scene on a phone (walk.mjs). Its touches come from the browser, as
// those of a screen do, and it makes of them whatever it makes of a hand's.
import { readFile, mkdir } from 'node:fs/promises';
import { join } from 'node:path';
import { small, taken, wide } from './fingers.mjs';
import { Hand } from './walk.mjs';

const texts = new Map();
const catalog = async (code) => {
  if (!texts.has(code)) texts.set(code, JSON.parse(await readFile(new URL(`../src/lib/i18n/locales/${code}.json`, import.meta.url), 'utf8')));
  return texts.get(code);
};

export class Thumb extends Hand {
  at = [0, 0];
  shown = 0;
  bad = new Map();
  constructor(page, context, o) {
    super(page);
    Object.assign(this, { context, o });
  }
  // ---------- The finger ----------
  /** What it does it does in time, however much the page has to do just then: it doesn't wait until that was seen. */
  touch(type, ...points) {
    this.cdp ??= this.context.newCDPSession(this.page);
    const one = this.cdp.then((cdp) => cdp.send('Input.dispatchTouchEvent', { type, touchPoints: points.map(([x, y], id) => ({ x, y, id })) }));
    this.seen = Promise.all([this.seen, one]);
    this.seen.catch(() => {});
  }
  async down(x, y) {
    this.at = [x, y];
    this.touch('touchStart', this.at);
    await this.wait(16);
  }
  /** On to there, and it stays down. */
  async to(x, y, ms = 220) {
    const [x0, y0] = this.at;
    const began = performance.now();
    const n = Math.max(2, Math.round(ms / 14));
    for (let i = 1; i <= n; i++) {
      this.at = [x0 + ((x - x0) * i) / n, y0 + ((y - y0) * i) / n];
      this.touch('touchMove', this.at);
      const rest = began + (ms * i) / n - performance.now();
      if (rest > 1) await this.wait(rest);
    }
    await this.seen;
  }
  async up() {
    this.touch('touchEnd');
    await this.seen;
    await this.wait(20);
  }
  async drag(from, to, ms) {
    await this.down(...from);
    await this.to(...to, ms);
    await this.up();
  }
  /** Two fingers around a point, first so far from each other and then so far. */
  async pinch(x, y, from, to, ms = 420) {
    const two = (d) => [[x - d / 2, y - d / 3], [x + d / 2, y + d / 3]];
    this.touch('touchStart', two(from)[0]);
    this.touch('touchStart', ...two(from));
    const n = Math.round(ms / 14);
    for (let i = 1; i <= n; i++) this.touch('touchMove', ...two(from + ((to - from) * i) / n)), await this.wait(12);
    await this.up();
  }
  /**
   * Where something is, once it lies still and nothing lies above it. Playwright's own way to find out (`trial`) is to
   * tap and to keep that from the page, but whoever listened before it hears it all the same, and that is the app.
   */
  async middle(selector, text) {
    const el = this.$(selector, text);
    let why = 'it was not there';
    // A row that has just come again is another one, and the one that was meant is gone.
    await el.scrollIntoViewIfNeeded().catch(async (e) => (/not attached/.test(e.message) ? el.scrollIntoViewIfNeeded() : Promise.reject(e)));
    for (const end = performance.now() + 12_000; performance.now() < end; ) {
      const at = await el.evaluate((el) => new Promise((done) => {
        const first = el.getBoundingClientRect();
        // Pictures stop in a page that nobody sees.
        const next = (f) => { const late = setTimeout(f, 200); requestAnimationFrame(() => (clearTimeout(late), f())); };
        next(() => next(() => {
          const b = el.getBoundingClientRect();
          const [x, y] = [b.x + b.width / 2, b.y + b.height / 2];
          if (!b.width || !b.height || Math.abs(b.x - first.x) + Math.abs(b.y - first.y) + Math.abs(b.width - first.width) + Math.abs(b.height - first.height) > 0.5) return done('it moves');
          const goal = el.matches('input, textarea') || el.isContentEditable ? el : el.closest('button, [role=button], a') ?? el;
          const top = document.elementFromPoint(x, y);
          done(goal.matches(':disabled') ? 'it can not be pressed' : goal.contains(top) ? [x, y] : `above it lies ${top?.tagName.toLowerCase()}.${top?.getAttribute('class')}`);
        }));
      }), null, { timeout: 5000 }).catch((e) => String(e.message).split('\n')[0]);
      if (Array.isArray(at)) return at;
      why = at;
      await this.wait(30);
    }
    throw new Error(`${selector}${text ? ` “${text}”` : ''} can not be tapped: ${why}`);
  }
  /** A tap. (Two of them at once would be a double tap.) */
  async click(selector, text) {
    const [x, y] = await this.middle(selector, text);
    await this.tap(x, y);
  }
  async tap(x, y) {
    const rest = 380 - (performance.now() - (this.tapped ?? -1e4));
    if (rest > 0) await this.wait(rest);
    await this.down(x, y);
    await this.wait(40);
    await this.up();
    this.tapped = performance.now();
  }
  /** It comes down there and stays, until it is taken `up`. */
  async hold(selector, text, ms = 620) {
    await this.down(...(Array.isArray(selector) ? selector : await this.middle(selector, text)));
    await this.wait(ms);
  }
  /** The row of a letter, pulled to the side. `at`: where it is taken, as a part of the width. */
  async swipe(subject, by, ms = 220) {
    const [, y] = await this.middle('.row.letter .sub', subject);
    const x = by > 0 ? 110 : this.o.size[0] - 60;
    await this.drag([x, y], [x + by, y + 2], ms);
  }
  /** The button of the phone, or its gesture from the edge of the screen. */
  async back() {
    await this.wait(180);
    await this.page.evaluate(() => history.back());
    await this.wait(120);
  }

  // ---------- What it looks for ----------
  async find(selector, text) {
    const { height } = this.page.viewportSize();
    const list = await this.$('.list').boundingBox();
    const x = list.x + list.width / 2;
    const [top, low] = [Math.max(list.y, 0) + 90, height - 150];
    for (let i = 0, way = -1, last = ''; i < 40; i++) {
      const b = (await this.$(selector, text).count()) ? await this.$(selector, text).boundingBox() : null;
      // Somewhere in the middle is best. Near the ends of a list it lies where it lies.
      if (b && b.y > top - 20 && b.y + b.height < low + 20) break;
      const now = await this.page.evaluate(() => [...document.querySelectorAll('.list .row')].map((r) => r.style.transform).join());
      if (now === last && b && b.y > list.y && b.y + b.height < height - 78) break;
      if (now === last) way = -way;
      last = now;
      const by = b ? Math.max(top - low, Math.min(low - top, (top + low) / 2 - b.y)) : way * (low - top);
      // It stops before it lets go, or the list would go on by itself.
      await this.down(x, by < 0 ? low : top);
      await this.to(x, (by < 0 ? low : top) + by, 220);
      await this.wait(90);
      await this.up();
      await this.rests();
    }
    return this.$(selector, text);
  }
  /** One of the places in the card that comes up out of the left drop. */
  async place(name) {
    await this.click('.knob.left .places');
    await this.click('.places-menu .item', name);
    await this.gone('.places-menu');
    await this.wait(150);
    await this.rests();
  }
  /** The day comes up out of the drop in the middle. */
  async day() {
    await this.click('.next-up');
    await this.sees('.knob.mid .seg button');
    await this.still('.day-sheet');
  }
  /** Back from the calendar. The drop on the right is then for a letter again, and no longer for an appointment. */
  async mail() {
    await this.click('.knob.left .to-mail');
    await this.sees('.next-up');
    await this.gone('.knob.right .new');
  }
  async view(i) {
    await this.page.locator('.knob.mid .seg button').nth(i).tap();
    await this.wait(700);
  }
  async settings(name, title = name) {
    await this.click('.knob.left .places');
    await this.click('.places-menu .me-line');
    await this.sees('.card .seg');
    await this.page.locator('.card .item').filter({ visible: true }).first().tap();
    await this.sees('.row.set .who');
    await this.gone('.card');
    await this.wait(150);
    await this.rests();
    if (name) await this.page_(name, title);
  }
  async page_(name, title = name) {
    await (await this.find('.row.set .who, .row.set b', name)).waitFor();
    await this.click('.row.set .who, .row.set b', name);
    await this.sees('.page h1', title);
    await this.wait(450);
  }
  async write(to, about, words) {
    await this.click('.knob.right .write');
    await this.sees('.writer .about');
    await this.wait(300);
    if (to) await this.type(to), await this.key('Enter');
    if (about !== undefined) await this.click('.writer .about'), await this.type(about);
    if (words !== undefined) await this.click('.writer .words'), await this.type(words);
  }
  /** The letter that is open. */
  async leaves() {
    await this.click('.knob.left .go-back');
    await this.gone('.page:not(.writer) h1');
    await this.rests();
  }

  // ---------- What it looks at ----------
  /** The words of the interface in the language of the scene, as far as they are there. */
  async t(key) {
    const [own, base] = [await catalog(this.o.lang.replace(/^(?!pt|zh)(..).*/, '$1')), await catalog('en')];
    return own[key] ?? base[key];
  }
  /** Nothing is wider than the screen, and whatever one presses is large enough for a finger. (`all`: also what one
   *  doesn't press now, because something else is in front.) */
  async look(what, all = true) {
    await this.wait(500);
    if (this.o.shots) {
      const dir = join(this.o.shots, 'looks');
      await mkdir(dir, { recursive: true });
      await this.page.screenshot({ path: join(dir, `${`${this.o.name} ${String(++this.shown).padStart(2, '0')} ${what}`.replace(/[^\p{L}\d]+/gu, '-').slice(0, 110)}.png`) });
    }
    const measured = async () => [...(await this.page.evaluate(wide)).map((x) => `sticks out: ${x}`), ...(await this.page.evaluate(taken)).map((x) => `taken: ${x}`), ...(this.o.size[0] < 340 || !all ? [] : await this.page.evaluate(small, this.o.size[0] > 700)).map((x) => `small: ${x}`)];
    let bad = await measured();
    // On a busy computer something may still be on its way. What is wrong is still wrong a moment later.
    if (bad.length) await this.wait(600), (bad = (await measured()).filter((x) => bad.includes(x)));
    for (const x of bad) {
      // The same thing in several places is told once.
      const id = x.replace(/ "[^]*"/, '');
      if (!this.bad.has(id)) this.bad.set(id, [x, new Set()]);
      this.bad.get(id)[1].add(what);
    }
  }
  /** Said at the end of a scene, all at once. */
  sound() {
    if (this.bad.size) throw Object.assign(new Error([...this.bad.values()].map(([x, where]) => `${x} (${[...where].slice(0, 3).join(', ')})`).join('\n')), { whole: true });
  }
}
