// A sheet above everything else, for what one looks at shortly: a menu, an appointment. It has a flap like every other
// sheet, and the flap lies on what it belongs to. It runs out of there and goes back into it.
import { lies } from './above';
import { h, type Own } from './dom';
import { hears } from './ears';
import { t } from '../../lib/i18n';
import { after, calm, film, run } from './clock';
import { I } from './icons';
import { Liquid, type Box } from './liquid';
import { Folds, place } from './folds';
import { Spring, clamp, mix, smooth, type Feel } from './spring';
import { sight } from './sight';
import { win } from './win';

const FAR: Feel = [31, 0.8];
const NEAR: Feel = [38, 0.92];
const HOME: Feel = [44, 1];
/** So much of a long menu one should see. */
const ENOUGH = 240;
/** `over`: it grows where it is, and what one pressed becomes a part of it. */
type Way = 'down' | 'up' | 'left' | 'right' | 'over';

export const over = h('div.topmost');
const liquid = new Liquid();
liquid.el.className = 'liquid high';
liquid.plain.classList.add('high');
liquid.onlost = () => paint();
export const floats: { box: () => Box[]; join: number; alpha?: number; lift?: number; glass?: boolean; was?: [string, number] }[] = [];
/** What makes the glass soft lies below it: one piece for the sheet and one for its flap. */
const below = h('div.frosts');
/** At its edge a blur sees nothing any more. So it goes on beyond the glass and is cut off there. */
const MORE = 64;
const frost = () => [h('i.frost'), h('i.frost')];
/** What is held up by which card. The next one may hang on the same thing while the last one is still going. */
const held = new Map<HTMLElement, Card>();
export let card: Card | null = null;
export const carded = () => card;
/** Below a card on a phone there is little left to press for leaving it, so what one reads there has a button for that. */
export const closer = () => h('button.icon', { type: 'button', 'aria-label': t('common.close'), html: I.close, onclick: () => card?.shut() });
/** What the last one has grown out of. Something that comes right after it belongs there, too. */
export let source: HTMLElement | null = null;
let sized = '';
let shown = false;
/** How much of it is body and how much one sees through. */
let clear = 0.72;
/** Draws what is above everything. Without anything there it isn't there either. */
export function paint() {
  const bodies = floats.map((f) => ({ boxes: f.box(), join: f.join, fill: '--card', was: f.was, lift: f.lift ?? 0.7, alpha: (f.alpha ?? 1) * (f.glass ? clear : 1) }));
  if (shown !== !!bodies.length) {
    shown = !shown;
    liquid.el.style.display = liquid.plain.style.display = shown ? 'block' : 'none';
    // What it held before may be gone by now.
    liquid.anew();
  }
  if (!shown) return;
  const id = `${win.w} ${win.h} ${devicePixelRatio} ${document.documentElement.dataset.theme}`;
  if (id !== sized) (sized = id), liquid.size(win.w, win.h), liquid.theme(), (clear = +getComputedStyle(document.documentElement).getPropertyValue('--through') || 0.72);
  liquid.draw(bodies);
}
export const mount = (app: HTMLElement) => (app.append(below, liquid.el, liquid.plain, over), void film.ends.push(paint));

/** Whether what one did last was done with the keys. */
let keyed = false;
addEventListener('keydown', (e) => void (/^(Shift|Control|Alt|Meta)$/.test(e.key) || (keyed = true)), true);
addEventListener('pointerdown', () => void (keyed = false), true);
/** Everything in there that Tab can go to. */
const stops = (el: HTMLElement) => [...el.querySelectorAll<HTMLElement>('a[href], button, input, select, textarea, [tabindex], [contenteditable]')]
  .filter((x) => x.tabIndex >= 0 && !(x as HTMLButtonElement).disabled && x.getClientRects().length && getComputedStyle(x).visibility === 'visible');

/** On a phone what one touches grows into what there is to know about it. */
export const grown = (w: number, home?: () => HTMLElement | null) => ({ w, way: ['over'] as Way[], grows: true, pad: 0, r: 9, home });
/** Where it is, whatever size it has just now. */
const middle = (b: DOMRect): [number, number] => [b.left + b.width / 2, b.top + b.height / 2];
/** Whether one sees it there. It may be scrolled away below something else. */
const seen = (el: HTMLElement, b: DOMRect) => {
  let p = el.parentElement;
  while (p && getComputedStyle(p).overflowY === 'visible') p = p.parentElement;
  const [y, at] = [middle(b)[1], p?.getBoundingClientRect()];
  return el.isConnected && b.width > 2 && y > Math.max(0, at?.top ?? 0) && y < Math.min(win.h, at?.bottom ?? win.h);
};
/** What of the window isn't there for a card. */
export const room = {
  top: 10, low: 10, left: 0, right: 0,
  /** One has pressed beside it. */
  beside: () => {},
  /** Where it has to go, if what was pressed says so. */
  way: (_: HTMLElement): Way[] | null => null,
  /** Where one can't look across the whole screen: what of it isn't there, above and below, for a card out of this height. */
  part: (_: number): [number, number] | null => null,
};
/** From where to where a card has room that comes out of something at this height. */
export const rooms = (y: number): [number, number] => room.part(y) ?? [room.top, room.low];
/** The widest there can be on a phone. */
export const widest = () => win.w - room.left - room.right - 24;
/** Much of how something looks comes from where it stands. A copy that lies somewhere else has to be told. */
const LOOKS = ['display', 'gap', 'alignItems', 'justifyContent', 'padding', 'fontSize', 'fontWeight', 'lineHeight', 'letterSpacing', 'textAlign'] as const;
const alike = (it: Element, copy: HTMLElement | SVGElement) => {
  const [a, b] = [getComputedStyle(it), getComputedStyle(copy)];
  for (const k of LOOKS) if (a[k] !== b[k]) copy.style[k] = a[k];
  if (it.localName === 'svg') for (const k of ['width', 'height'] as const) if (a[k] !== b[k]) copy.style[k] = a[k];
};
export class Card {
  readonly el: HTMLElement;
  private keep: HTMLElement | null = null;
  private home?: () => HTMLElement | null;
  private l: Spring;
  private t: Spring;
  private r: Spring;
  private b: Spring;
  private k = new Spring(0, [30, 1]);
  /** Where what is in it begins. It hangs on its upper edge. */
  private c: Spring;
  /** Where it would lie if there were always room. */
  private wish = 0;
  private flap: Box;
  /** Where the thing it hangs on has its middle. */
  private at: [number, number];
  private goal: Box;
  private gone = false;
  private float: (typeof floats)[number];
  private solid: boolean;
  /** It lies above what was pressed: when it gets higher, it does so at its upper edge. */
  private up: boolean;
  /** It has taken the place of what was pressed, and hangs on nothing. */
  readonly free: boolean;
  /** It lies exactly on what was pressed, and so it may begin where that does. */
  private on: boolean;
  private frost = frost();
  private was: HTMLElement | null = null;
  /** What it belongs to lies somewhere else now. 1: it still hangs on where it was, 0: it has let go. */
  private hold = new Spring(1, [34, 0.96]);
  private loosed = false;
  /** It was opened with a pointer: the ring around what the keys are at would say something else. */
  private pointed: boolean;
  /** What had the focus before. */
  private had: HTMLElement | null;
  onshut = () => {};
  private off = () => {};
  /** There may be more or less room for it than before. */
  onfit = () => {};
  /** One has left it with Escape. */
  escaped = false;
  /** What is always at its lower edge, whatever of the rest is in sight: `.framed`. */
  private tail: HTMLElement | null = null;
  /** What of it goes up and down, if there is more than there is room for. */
  private rolls: HTMLElement;
  constructor(private from: HTMLElement, readonly content: HTMLElement, opt: { way?: Way[]; w: number; pad?: number; r?: number; copy?: boolean; align?: 'start' | 'end' | 'middle'; solid?: boolean; shift?: [number, number]; /** What was pressed isn't there meanwhile: it has become this. */ grows?: boolean; /** Where that is now. */ home?: () => HTMLElement | null; /** It only says something, and takes nothing from anybody. */ quiet?: boolean }) {
    if (!opt.quiet) card?.shut(), (card = this), (source = from), (this.off = lies(() => this.shut()));
    this.pointed = !keyed;
    this.had = document.activeElement as HTMLElement | null;
    const framed = content.matches('.framed');
    this.rolls = framed ? (content.firstElementChild as HTMLElement) : content;
    if (framed) this.tail = content.lastElementChild as HTMLElement;
    const b = from.getBoundingClientRect();
    this.at = middle(b);
    const pad = opt.pad ?? 0;
    this.flap = { x: b.left - pad, y: b.top - pad, w: b.width + 2 * pad, h: b.height + 2 * pad, r: opt.r ?? Math.min(b.height / 2 + pad, 18) };
    const f = this.flap;
    this.el = h('div.card', { role: 'dialog', tabIndex: -1, 'aria-label': (from.getAttribute('aria-label') || from.title || from.textContent || '').trim().slice(0, 80) }, content);
    content.style.width = `${opt.w}px`;
    over.append(this.el);
    if (opt.copy !== false) {
      this.keep = from.cloneNode(true) as HTMLElement;
      this.keep.classList.add('kept');
      // Its own menu may just be on its way back into it.
      this.keep.classList.remove('open', 'lent');
      this.keep.style.opacity = '';
      held.set(from, this);
      // What can't be seen down there can't be seen up here either, whatever else the styles say.
      const [a, b_] = [from.querySelectorAll<HTMLElement>('*'), this.keep.querySelectorAll<HTMLElement>('*')];
      a.forEach((x, i) => getComputedStyle(x).display === 'none' && (b_[i].style.display = 'none'));
      Object.assign(this.keep.style, { left: `${b.left}px`, top: `${b.top}px`, width: `${b.width}px`, height: `${b.height}px`, transform: 'none' });
      // In the narrow sidebar it looks different, and up here it has to look the same.
      (from.closest('.rail') ? over.appendChild(h('div.rail.holds')) : over).append(this.keep);
      alike(from, this.keep);
      a.forEach((x, i) => b_[i].style.display === 'none' || alike(x, b_[i]));
      // The one below may look different by now: it is only seen again when this one is back on it.
      from.style.opacity = '0';
      from.classList.add('lent');
      if (opt.grows) {
        this.was = h('i.was-it', { style: { background: getComputedStyle(from).background } });
        this.el.prepend(this.was);
        from.classList.add('grows-now');
        // The card comes to lie on it. What one presses there is in the card.
        this.keep!.style.pointerEvents = 'none';
      }
    }
    let w = opt.w;
    let hh = this.high();
    // What a menu says can be read to its end, if there is room for that.
    const over_ = Math.max(0, ...[...content.querySelectorAll<HTMLElement>(':scope.menu :is(.item:not(.own) > span, .tops)')].map((x) => x.scrollWidth - x.clientWidth));
    if (over_) (w = Math.min(widest(), Math.round(w * 1.5), w + over_ + 1)), (content.style.width = `${w}px`), (hh = this.high());
    const [m, W] = [10 + room.left, win.w - room.right];
    const [top, low] = this.edges;
    const fits = (way: Way) => (way === 'over' ? true : way === 'down' ? f.y + f.h + hh < win.h - low : way === 'up' ? f.y - hh > top : way === 'left' ? f.x - w > m : f.x + f.w + w < W - 10);
    const aside = opt.way?.[0] !== 'over' && room.way(from);
    const ways = aside && aside.some(fits) ? aside : opt.way ?? ['down', 'up'];
    // Low on the page there is no room below, but there is above.
    const way = ways.find(fits) ?? (ways.includes('down') && fits('up') ? 'up' : ways[0]);
    if ((way === 'down' || way === 'up') && !fits(way) && content.matches('.menu')) (this.hangs = way), (hh = this.high());
    const along = (a: number, size: number, big: number, from: number, to: number) => clamp(opt.align === 'end' ? a + size - big : opt.align === 'middle' ? a + size / 2 - big / 2 : a, from, Math.max(from, to - big));
    this.solid = !!opt.solid;
    this.up = way === 'up';
    this.free = !!opt.grows;
    this.on = way === 'over' && !opt.grows;
    this.home = opt.home;
    this.float = { box: way === 'over' ? () => [this.sheet()] : () => (this.hold.x > 0.02 ? [this.sheet(), this.held()] : [this.sheet()]), join: 9, alpha: 1, glass: true };
    if (way === 'over') this.frost[1].hidden = true;
    this.goal =
      way === 'over'
        ? opt.grows
          ? { x: clamp(f.x + f.w / 2 - w / 2, m, Math.max(m, W - w - 10)), y: clamp(f.y, top, Math.max(top, win.h - hh - low)), w, h: hh, r: 24 }
          : { x: clamp(f.x - (opt.shift?.[0] ?? 0), m - 6, Math.max(m - 6, W - w - 4)), y: clamp(f.y - (opt.shift?.[1] ?? 0), 4, Math.max(4, win.h - hh - 4)), w, h: hh, r: 18 }
        : way === 'down' || way === 'up'
        ? { x: along(f.x, f.w, w, m, W - 10), y: way === 'down' ? Math.max(top, Math.min(f.y + f.h - 1, win.h - hh - low)) : Math.max(top, f.y - hh + 1), w, h: hh, r: over.closest('.phone') ? 22 : 14 }
        : { x: clamp(way === 'left' ? f.x - w + 1 : f.x + f.w - 1, m, Math.max(m, win.w - w - 10)), y: along(f.y, f.h, hh, top, win.h - low), w, h: hh, r: over.closest('.phone') ? 22 : 14 };
    const g = this.goal;
    if (room.part(f.y + f.h / 2)) g.y = Math.max(this.on ? Math.min(top, g.y) : top, Math.min(g.y, win.h - hh - low));
    this.wish = g.y;
    this.c = new Spring(g.y, NEAR);
    this.l = new Spring(f.x, way === 'left' ? FAR : NEAR).go(g.x);
    this.r = new Spring(f.x + f.w, way === 'right' || way === 'over' ? FAR : NEAR).go(g.x + g.w);
    this.t = new Spring(f.y, way === 'up' ? FAR : NEAR).go(g.y);
    this.b = new Spring(f.y + f.h, way === 'down' || way === 'over' ? FAR : NEAR).go(g.y + g.h);
    this.k.go(1);
    if (calm()) for (const s of this.all) s.jump(s.to);
    floats.push(this.float);
    below.append(...this.frost);
    // At once: whoever is told of a press is asked before anything on the page is, so the one that opened this is over.
    if (!opt.quiet) (this.deaf = hears('pointerdown', this.away)), addEventListener('keydown', this.key, true), addEventListener('keydown', this.tab);
    // Whoever works with the keys goes on in here.
    if (!opt.quiet && keyed) after(60, () => this.gone || (document.activeElement === this.had && this.el.focus({ preventScroll: true })));
    this.step(0);
    run(this.step);
    this.size.observe(content);
  }
  /** Some of what is in it comes later: who has time then, for example. */
  private size = new ResizeObserver(() => this.fit());
  private get all() {
    return [this.l, this.r, this.t, this.b, this.k, this.c];
  }
  private get edges() {
    return rooms(this.flap.y + this.flap.h / 2);
  }
  /** It is longer than there is room for on that side of what was pressed, and stays there all the same: over it one could read neither. */
  private hangs: 'down' | 'up' | '' = '';
  /** As high as what is in it, so long as there is room for that. */
  private high() {
    const c = this.content;
    const [top, low] = this.edges;
    const all = win.h - low - top;
    const beside = this.hangs === 'down' ? win.h - low - this.flap.y - this.flap.h + 1 : this.hangs ? this.flap.y + 1 - top : all;
    if (c.matches('.note, .menu, .framed')) c.style.maxHeight = `${beside > ENOUGH ? beside : all}px`;
    return c.offsetHeight;
  }
  /** What one is writing in stays in sight, together with whom it finds. */
  private sees() {
    const c = this.rolls;
    const a = document.activeElement as HTMLElement | null;
    if (!a || !c.contains(a) || c.scrollHeight <= c.clientHeight + 1) return;
    const el = a.closest<HTMLElement>('.guests') ?? a;
    const [top, low] = [place(a, c)[1] - 14, place(el, c)[1] + el.offsetHeight + 16];
    if (low > c.scrollTop + c.clientHeight) c.scrollTop = Math.min(top, low - c.clientHeight);
    else if (top < c.scrollTop) c.scrollTop = top;
  }
  /** Where its upper edge lies when it is so high. The drops of a phone keep above the keyboard, and with them what lies on them. */
  private upper(hh: number) {
    const [top, low] = this.edges;
    const y = this.up ? this.flap.y + 1 - hh : this.wish;
    return Math.max(this.on ? Math.min(top, this.wish) : top, this.up && this.from.closest('.deck') ? y : Math.min(y, win.h - hh - low));
  }
  /** What is in it got higher or lower, or there is less room for it. */
  fit = () => {
    if (this.gone) return;
    this.onfit();
    const hh = this.high();
    this.sees();
    const g = this.goal;
    const y = this.upper(hh);
    if (hh === g.h && Math.abs(y - g.y) < 0.5) return;
    this.goal = { ...g, y, h: hh };
    this.t.go(y, NEAR);
    this.c.go(y, NEAR);
    this.b.go(y + hh, NEAR);
    if (calm()) for (const s of [this.t, this.c, this.b]) s.jump(s.to);
    run(this.step);
  };
  /** What it hangs on lies somewhere else, as the buttons do that go down with the keyboard: it goes along. */
  along() {
    if (this.gone || this.loosed || this.free || !this.from.isConnected) return;
    const b = this.from.getBoundingClientRect();
    if (!b.width) return;
    const [x, y] = middle(b);
    const [dx, dy] = [x - this.at[0], y - this.at[1]];
    if (Math.abs(dx) + Math.abs(dy) < 0.2) return;
    this.at = [x, y];
    if (!seen(this.from, b)) return this.loose(() => this.from);
    this.flap = { ...this.flap, x: this.flap.x + dx, y: this.flap.y + dy };
    const k = this.keep?.style;
    if (k) (k.left = `${parseFloat(k.left) + dx}px`), (k.top = `${parseFloat(k.top) + dy}px`);
    this.wish += dy;
    const g = this.goal;
    const to = this.upper(g.h);
    for (const s of [this.t, this.c, this.b]) s.shift(to - g.y);
    for (const s of [this.l, this.r]) s.shift(dx);
    this.goal = { ...g, x: g.x + dx, y: to };
    this.step(0);
  }
  /** What it hangs on says something else by now, and so does its copy up here. */
  again() {
    const k = this.keep;
    if (!k || this.gone || this.loosed || this.free || !this.from.isConnected) return;
    const copy = this.from.cloneNode(true) as HTMLElement;
    k.className = copy.className;
    k.classList.add('kept');
    k.classList.remove('open', 'lent');
    for (const a of copy.attributes) if (!/^(style|class)$/.test(a.name)) k.setAttribute(a.name, a.value);
    for (const p of copy.style) if (p.startsWith('--')) k.style.setProperty(p, copy.style.getPropertyValue(p));
    // The colour that is just running through it goes on running.
    const wet = k.querySelector(':scope > .splash');
    k.replaceChildren(...[...copy.childNodes].filter((x) => !(x as Element).classList?.contains('splash')), ...(wet ? [wet] : []));
    const [a, b] = [this.from.querySelectorAll<HTMLElement>(':scope *:not(.splash)'), k.querySelectorAll<HTMLElement>(':scope *:not(.splash)')];
    a.forEach((x, i) => b[i] && alike(x, b[i]));
  }
  /** What one sees of what it hangs on: its copy, as long as it hangs there. */
  get seen() {
    return this.keep && !this.loosed && !this.free ? this.keep : (this.home?.() ?? this.from);
  }
  private sheet = (): Box => ({ x: this.l.x, y: this.t.x, w: Math.max(4, this.r.x - this.l.x), h: Math.max(4, this.b.x - this.t.x), r: mix(this.flap.r, this.goal.r, clamp(this.k.x)) });
  /** What it hangs on. When it lets go, that runs back into it. */
  private held = (): Box => {
    const [f, k] = [this.flap, clamp(this.hold.x)];
    if (k > 0.995) return f;
    const s = this.sheet();
    const y = clamp(f.y + f.h / 2, s.y + 20, s.y + s.h - 20);
    const left = f.x + f.w / 2 < s.x + s.w / 2;
    return { x: mix(left ? s.x + 4 : s.x + s.w - 30, f.x, k), y: mix(y - 6, f.y, k), w: mix(26, f.w, k), h: mix(12, f.h, k), r: mix(6, f.r, k) };
  };
  /** Somebody may be about to go back: so far of 1 it leans towards where it would go. */
  leans(k: number) {
    if (this.gone) return;
    const [f, g] = [this.flap, this.goal];
    const by = 0.09 * k;
    this.l.go(mix(g.x, f.x, by), NEAR);
    this.r.go(mix(g.x + g.w, f.x + f.w, by), NEAR);
    this.t.go(mix(g.y, f.y, by), NEAR);
    this.b.go(mix(g.y + g.h, f.y + f.h, by), NEAR);
    run(this.step);
  }
  /** What it belongs to has gone somewhere else, and one sees it there. When it shuts it goes there, too. */
  loose(home: () => HTMLElement | null) {
    this.home = home;
    if (this.loosed || this.free) return;
    this.loosed = true;
    this.lets();
    this.keep?.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 140, fill: 'forwards' });
    this.hold.go(0);
    if (calm()) this.hold.jump(0);
    run(this.step);
  }
  private deaf = () => {};
  private away = (e: Event) => {
    if (this.el.contains(e.target as Node)) return;
    // Pressing the same thing again only shuts it.
    if (this.from.contains(e.target as Node) || this.keep?.contains(e.target as Node)) e.stopPropagation(), addEventListener('click', (c) => c.stopPropagation(), { capture: true, once: true });
    room.beside();
    this.shut();
  };
  onkey = (_: KeyboardEvent): boolean => false;
  private key = (e: KeyboardEvent) => {
    const typing = (e.target as HTMLElement).closest?.('input, [contenteditable]');
    // What one is just writing there is let go of first.
    if (e.key === 'Escape' && typing?.hasAttribute('data-esc')) return;
    if (e.key === 'Escape') (this.escaped = true), this.shut();
    else if (typing) return;
    // A letter it doesn't know shuts it. It isn't meant for what lies below, which one doesn't see right now.
    else if (!this.onkey(e)) {
      if (e.key.length > 1 || e.ctrlKey || e.metaKey || e.altKey) return;
      // Space presses what has the focus.
      if (e.key === ' ' && (e.target as HTMLElement).closest('.card button, .card [role="button"], .card a, .card select')) return;
      this.shut();
    }
    e.preventDefault();
    e.stopPropagation();
  };
  /** Tab stays in here as long as it is open. */
  private tab = (e: KeyboardEvent) => {
    if (e.key !== 'Tab' || e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return;
    const all = stops(this.el);
    const i = all.indexOf(document.activeElement as HTMLElement);
    const next = i < 0 ? (e.shiftKey ? all.length - 1 : 0) : i + (e.shiftKey ? -1 : 1);
    // In between the browser knows its way.
    if (i >= 0 && all[next]) return;
    e.preventDefault();
    all[(next + all.length) % all.length]?.focus();
  };
  shut() {
    if (this.gone) return;
    this.gone = true;
    if (card === this) card = null;
    this.off();
    this.deaf();
    this.size.disconnect();
    removeEventListener('keydown', this.key, true);
    removeEventListener('keydown', this.tab);
    this.el.style.pointerEvents = 'none';
    const at = document.activeElement as HTMLElement | null;
    // With the keys one is back where one was. After a press the ring around it would only be in the way.
    if (at?.closest('.card')) this.pointed || !this.had?.isConnected || this.had === document.body ? at.blur() : this.had.focus({ preventScroll: true });
    else if (this.pointed && at === this.from) at.blur();
    this.moves();
    const f = this.flap;
    this.l.go(f.x, HOME);
    this.r.go(f.x + f.w, HOME);
    this.t.go(f.y, HOME);
    this.b.go(f.y + f.h, HOME);
    this.k.go(0, [48, 1]);
    if (calm()) for (const s of this.all) s.jump(s.to);
    this.onshut();
    run(this.step);
  }
  /** What it has grown out of may lie somewhere else by now. */
  private moves() {
    const to = this.home?.() ?? this.from;
    const b = to.getBoundingClientRect();
    if (this.loosed) {
      // It isn't there any more, or not to be seen: then it is over where it is.
      const s = this.sheet();
      this.flap = seen(to, b) ? { ...this.flap, x: b.left, y: b.top, w: b.width, h: b.height } : { ...this.flap, x: s.x + s.w * 0.12, y: s.y + s.h * 0.12, w: s.w * 0.76, h: s.h * 0.76 };
      return;
    }
    if (!this.was) return;
    if (!b.width || (to === this.from && Math.abs(b.left - this.flap.x) < 1 && Math.abs(b.top - this.flap.y) < 1 && Math.abs(b.height - this.flap.h) < 1)) return;
    if (to !== this.from) {
      this.from.classList.remove('grows-now');
      this.lets();
      this.from = to;
      held.set(to, this);
      to.classList.add('grows-now');
      to.style.opacity = '0';
      to.classList.add('lent');
    }
    const keep = to.cloneNode(true) as HTMLElement;
    keep.classList.add('kept');
    keep.classList.remove('grows-now', 'lent');
    Object.assign(keep.style, { left: `${b.left}px`, top: `${b.top}px`, width: `${b.width}px`, height: `${b.height}px`, transform: 'none', opacity: '0' });
    this.keep!.replaceWith(keep);
    this.keep = keep;
    this.flap = { ...this.flap, x: b.left, y: b.top, w: b.width, h: b.height };
  }
  /** What it hung on is seen again, if nothing else hangs on it by now. */
  private lets() {
    if (held.get(this.from) !== this) return;
    held.delete(this.from);
    this.from.style.opacity = '';
    this.from.classList.remove('lent');
  }
  private step = (dt: number) => {
    for (const s of this.all) s.step(dt);
    this.hold.step(dt);
    const b = this.sheet();
    const s = this.el.style;
    s.transform = `translate3d(${b.x.toFixed(2)}px,${b.y.toFixed(2)}px,0)`;
    s.width = `${b.w.toFixed(1)}px`;
    s.height = `${b.h.toFixed(1)}px`;
    this.content.style.transform = `translate3d(${(this.goal.x - b.x).toFixed(2)}px,${(this.c.x - b.y).toFixed(2)}px,0)`;
    if (this.tail) {
      this.tail.style.transform = `translate3d(0,${(b.y + b.h - this.c.x - this.goal.h).toFixed(2)}px,0)`;
      // On its way it lies over the rest: it comes last and goes first.
      this.tail.style.opacity = String(smooth(0.72, 0.98, this.k.x));
    }
    this.content.style.opacity = this.solid ? '1' : String(this.gone ? smooth(0.45, 0.95, this.k.x) : smooth(0.34, 0.86, this.k.x));
    const still = [this.l, this.r, this.t, this.b, this.c].every((q) => q.still(0.05)) && this.k.still(0.002) && this.hold.still(0.005);
    if (this.loosed && this.hold.x <= 0.02) this.frost[1].hidden = true;
    [b, this.held()].forEach((q, i) => {
      const f = this.frost[i].style;
      f.transform = `translate3d(${(q.x - MORE).toFixed(2)}px,${(q.y - MORE).toFixed(2)}px,0)`;
      f.width = `${(q.w + 2 * MORE).toFixed(1)}px`;
      f.height = `${(q.h + 2 * MORE).toFixed(1)}px`;
      f.clipPath = `inset(${MORE}px round ${q.r.toFixed(1)}px)`;
      f.opacity = this.gone ? String(clamp(this.k.x * 9)) : '1';
    });
    if (this.gone) this.float.alpha = clamp(this.k.x * 9);
    if (this.was) {
      this.was.style.opacity = String(1 - smooth(0.06, 0.6, this.k.x));
      this.keep!.style.opacity = String(1 - smooth(0.04, 0.4, this.k.x));
      this.float.alpha = clamp(this.k.x * 3);
    }
    if (this.gone && this.keep && this.k.x < 0.3) this.lets();
    if (this.gone && (still || this.k.x < 0.012)) {
      floats.splice(floats.indexOf(this.float), 1);
      this.el.remove();
      const in_ = this.keep?.parentElement;
      (in_?.classList.contains('holds') ? in_ : this.keep)?.remove();
      for (const f of this.frost) f.remove();
      this.from.classList.remove('grows-now');
      paint();
      return false;
    }
    paint();
    return !still;
  };
}

/** `body`: what is in its line, when that is more than a name. `line`: something else begins here. `add`: below this head there may be one more, and this is told its name. */
export interface Item {
  add?: (name: string) => void; body?: HTMLElement; line?: boolean; label: string; hint?: string; icon?: Own; does?: () => void; enter?: () => void; on?: boolean; head?: HTMLElement;
  /** What there is to know about it stands below it. */
  says?: string;
  /** It is turned on and off, and the menu stays open. `none`: right now it says nothing. */
  is?: () => boolean; none?: () => boolean;
  /** What a new one is called where one adds it. */
  adds?: { name: string; title: string; icon: Own };
  /** How far it lies inside another one, and what else it can be found by. */
  deep?: number; also?: string;
  /** A colour of its own, in the place of a drawing. */
  dot?: string;
  /** What else one can do with it: the right button, or a finger that stays on it. */
  more?: () => void;
}
/** Keys for a card full of things one turns on and off: arrows go through them, numbers take them, and it stays open. */
export function walk(rows: () => HTMLElement[]) {
  let cur = -1;
  return (e: KeyboardEvent) => {
    const all = rows();
    const mark = (i: number) => all.forEach((r, k) => r.classList.toggle('cur', k === (cur = (i + all.length) % all.length)));
    const n = /^[1-9]$/.test(e.key) ? +e.key - 1 : -1;
    if (e.key === 'ArrowDown' || e.key === 'j') mark(cur + 1);
    else if (e.key === 'ArrowUp' || e.key === 'k') mark(cur < 0 ? -1 : cur - 1);
    else if ((e.key === 'Enter' || e.key === ' ') && all[cur]) all[cur].click();
    else if (all[n]) mark(n), all[n].click();
    else return n >= 0;
    return true;
  };
}
interface MenuLook {
  /** What kind of a menu it is, for the styles. */
  kind?: string;
  w?: number; way?: Way[]; align?: 'start' | 'end' | 'middle'; pad?: number; r?: number; above?: HTMLElement; solid?: boolean; bare?: boolean; shift?: [number, number]; onshut?: (taken: boolean, i: number) => void;
  /** So many of them, from the first one on, stand in two columns. */
  pairs?: number;
  /** In how many columns, if not in two. */
  across?: number;
  /** `w` is what there is, also for a finger. */
  exact?: boolean;
  /** So many that one types what one looks for. `none`: what one can do with those words besides. */
  find?: { holder: string; none?: (q: string) => Item[] };
}
/** What only says which key does the same. */
const KEY = /^(?:[⇧⌃⌘⌥]|Ctrl |Alt )*[^\d\s]$/;
let menus = 0;
/** A few things to choose from. What one is at lies on a drop, which goes along. */
export function menu(from: HTMLElement, all: Item[], opt: MenuLook = {}) {
  const drop = h('i.drop');
  const id = `menu${++menus}`;
  let cur = -1;
  let taken = false;
  const a = new Spring(0, [46, 0.84]);
  const b = new Spring(0, [46, 0.84]);
  const o = new Spring(0, [40, 1]);
  /** Its two sides, where there are columns. */
  const x = opt.pairs ? [new Spring(0, [40, 0.9]), new Spring(0, [40, 0.9])] : [];
  const draw = () => {
    if (x.length) (drop.style.left = `${x[0].x.toFixed(1)}px`), (drop.style.right = 'auto'), (drop.style.width = `${Math.max(6, x[1].x - x[0].x).toFixed(1)}px`);
    drop.style.transform = `translate3d(0,${a.x.toFixed(2)}px,0)`;
    drop.style.height = `${Math.max(6, b.x - a.x).toFixed(1)}px`;
    drop.style.opacity = String(o.x);
  };
  const step = (dt: number) => {
    for (const s of [a, b, o, ...x]) s.step(dt);
    draw();
    return ![...[a, b, ...x].map((s) => s.still(0.05)), o.still(0.01)].every(Boolean);
  };
  const hand = !!over.closest('.phone');
  /** Whether a finger stayed on it so long that it was about something else. */
  let held = false;
  const items: Item[] = [];
  const rows: HTMLElement[] = [];
  /** The words of all of them begin in one column, also of those without a drawing before them. */
  const drawn = all.some((x) => !x.body && (x.head?.matches(':not(:empty)') || x.icon || x.dot));
  const row = (it: Item) => {
    const i = items.push(it) - 1;
    const more = (e: Event) => (e.preventDefault(), e.stopPropagation(), (held = taken = true), c.shut(), it.more!());
    const el = h(`button.item${it.body ? '.own' : drawn && !it.icon && !it.dot ? '.no-sign' : ''}${it.is ? '.sift' : ''}`, {
      type: 'button', id: `${id}-${i}`, role: it.is ? 'menuitemcheckbox' : 'menuitem', tabIndex: -1, style: it.deep ? { '--deep': it.deep } : null, onpointermove: () => mark(items.indexOf(it)), onclick: () => held || (mark(items.indexOf(it)), take()), oncontextmenu: it.more ? more : null,
      onpointerdown: it.more ? (e: PointerEvent) => {
        if (e.pointerType === 'mouse') return;
        const off = after(460, () => more(e));
        for (const k of ['pointerup', 'pointercancel', 'pointermove'] as const) hears(k, off, true);
      } : null,
    }, it.body ?? null, it.dot ? h('i.cal-dot', { style: { '--c': it.dot } }) : it.icon ? h('i', { html: it.icon }) : null, it.body ? null : h('span', null, it.label), it.hint && !(hand && KEY.test(it.hint)) ? h('small', null, it.hint) : null, it.is ? h('i.is', { html: I.tick }) : null);
    rows[i] = el;
    return el;
  };
  // What only names those below it can't be chosen.
  const head = (x: Item) => {
    const el = h('div.item-head', null, x.head!, h('b', null, x.label));
    if (!x.add) return el;
    const { name, title, icon } = x.adds ?? { name: t('folders.newFolder'), title: t('folders.newSubfolderIn', { parent: x.label }), icon: I.folder };
    const input = h<HTMLInputElement>('input', { placeholder: name, spellcheck: false, autocomplete: 'off', 'aria-label': name });
    const line = h('label.item.new-one', null, h('i', { html: icon }), input);
    let folds: Folds | null = null;
    const away = () => line.isConnected && folds!.change(() => line.remove());
    input.addEventListener('keydown', (e) => {
      if (e.key !== 'Enter' && e.key !== 'Escape') return;
      e.preventDefault();
      e.stopPropagation();
      const says = input.value.trim();
      if (e.key === 'Enter' && says) (taken = true), c.shut(), x.add!(says);
      else away();
    });
    input.setAttribute('data-esc', '');
    input.addEventListener('blur', () => after(150, () => input.value.trim() || away()));
    el.append(h('button.icon', { type: 'button', title: name, 'aria-label': title, html: I.plus, onclick: () => {
      mark(-1);
      // It stands where it will stand: after the last one there is.
      let last: Element = el;
      while (last.nextElementSibling?.matches('.item:not(.new-one)')) last = last.nextElementSibling;
      (folds ??= new Folds(body, () => c.fit())).change(() => last.after(line));
      input.focus({ preventScroll: true });
      sight(line, 'near', false);
    } }));
    return el;
  };
  /** What is on, and what says nothing right now. */
  const tell = () => items.forEach((it, i) => {
    if (!it.is) return;
    const on = it.is();
    rows[i].classList.toggle('on', on);
    rows[i].classList.toggle('none', !on && !!it.none?.());
    rows[i].setAttribute('aria-checked', String(on));
  });
  const parts = all.map((x) => (x.head ? [head(x)] : [...(x.line ? [h('div.item-line')] : []), row(x), ...(x.says ? [h('p.item-says', null, x.says)] : [])]));
  tell();
  const own = items.length;
  const two = opt.pairs ?? 0;
  const pairs = two ? h('div.pairs', { role: 'none', style: { '--rows': Math.ceil(two / (opt.across ?? 2)), '--across': opt.across ?? 2 } }, parts.slice(0, two)) : null;
  const body = h('div.items', { role: 'menu', tabIndex: -1 }, drop, pairs, parts.slice(two));
  // Of so many one only types a piece of the name.
  const field = opt.find ? h<HTMLInputElement>('input', { type: 'text', placeholder: opt.find.holder, 'aria-label': opt.find.holder, spellcheck: false, autocomplete: 'off' }) : null;
  const plain = (s: string) => s.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
  const sift = () => {
    const q = plain(field!.value.trim());
    const words = q.split(/\s+/).filter(Boolean);
    for (const el of rows.splice(own)) el.remove();
    items.length = own;
    let above: HTMLElement | null = null;
    all.forEach((x, n) => {
      const el = parts[n].at(x.says ? -2 : -1) as HTMLElement;
      if (x.head) return void ((above = el), (el.hidden = !!q));
      el.hidden = !words.every((w) => plain(`${x.label} ${x.also ?? ''}`).includes(w));
      if (parts[n].length > 1) (parts[n][0] as HTMLElement).hidden = !!q;
      // Whose it is stays above it.
      if (!el.hidden && above) above.hidden = false;
    });
    if (q) body.append(...(opt.find!.none?.(field!.value.trim()) ?? []).map(row));
    el.classList.toggle('found', !!q);
    mark(-1);
    if (q) mark(seen()[0] ?? -1);
    c.fit();
  };
  field?.addEventListener('input', () => sift());
  const el = h(`div.menu${own > 11 ? '.many' : ''}${opt.kind ?? ''}`, { onpointerleave: () => field?.value || mark(-1) }, opt.above ?? null, field ? h('label.city.finds-in', null, h('i', { html: I.search }), field) : null, body);
  const seen = () => rows.flatMap((r, i) => (r.hidden ? [] : [i]));
  const mark = (i: number) => {
    if (i === cur && (i < 0 || o.to)) return;
    const first = cur < 0;
    cur = i;
    rows.forEach((r, n) => r.classList.toggle('cur', n === i));
    i < 0 ? body.removeAttribute('aria-activedescendant') : body.setAttribute('aria-activedescendant', rows[i].id);
    if (i < 0) o.go(0);
    else {
      const [y, e] = [rows[i].offsetTop, rows[i].offsetTop + rows[i].offsetHeight];
      const sides = [rows[i].offsetLeft, rows[i].offsetLeft + rows[i].offsetWidth];
      if (first && o.x < 0.05) a.jump(y), b.jump(e), x.forEach((s, n) => s.jump(sides[n]));
      else {
        x.forEach((s, n) => s.go(sides[n]));
        const down = y > a.to;
        a.go(y, down ? [30, 0.94] : [48, 0.84]);
        b.go(e, down ? [48, 0.84] : [30, 0.94]);
      }
      o.go(1);
      items[i].enter?.();
    }
    run(step);
  };
  /** The next one there is to see. */
  const by = (n: number) => {
    const some = seen();
    if (!some.length) return;
    const k = some.indexOf(cur);
    mark(some[k < 0 ? (n > 0 ? 0 : some.length - 1) : (k + n + some.length) % some.length]);
    sight(rows[cur], 'near', false);
  };
  const take = () => {
    const it = items[cur];
    if (!it) return;
    if (it.is) return it.does?.(), tell();
    taken = true;
    c.shut();
    it.does?.();
  };
  const w = hand && !opt.solid && !opt.exact ? Math.min(widest(), Math.round((opt.w ?? 224) * 1.18)) : opt.w ?? 224;
  const c = new Card(from, el, { w, way: opt.way, align: opt.align, pad: opt.pad, r: opt.r, solid: opt.solid, shift: opt.shift, copy: !opt.solid && !opt.bare });
  // Whoever hears the page instead of seeing it is told what they are at. A text one is writing in keeps the caret.
  const had = document.activeElement as HTMLElement | null;
  const writes = !!had?.closest('input, textarea, [contenteditable]');
  if (!field && !writes) after(60, () => body.isConnected && document.activeElement === had && body.focus({ preventScroll: true }));
  c.onshut = () => opt.onshut?.(taken, cur);
  c.onkey = (e) => {
    if (e.key === 'ArrowDown' || e.key === 'j' || (e.key === 'Tab' && !e.shiftKey)) by(1);
    else if (e.key === 'ArrowUp' || e.key === 'k' || e.key === 'Tab') by(-1);
    else if (e.key === 'Home' || e.key === 'End') (cur = -1), by(e.key === 'Home' ? 1 : -1);
    else if (e.key === 'Enter' || e.key === ' ') mark(cur < 0 ? seen()[0] : cur), take();
    else if (/^[1-9]$/.test(e.key) && seen()[+e.key - 1] !== undefined) mark(seen()[+e.key - 1]), take();
    else return false;
    return true;
  };
  if (field) {
    field.addEventListener('keydown', (e) => {
      const to = { ArrowDown: 1, ArrowUp: -1 }[e.key];
      if (to) by(to);
      else if (e.key === 'Enter') cur < 0 || take();
      else return;
      e.preventDefault();
      e.stopPropagation();
    });
    if (!hand) field.focus({ preventScroll: true });
  }
  return c;
}
