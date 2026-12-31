// A finger, and what it may do. Whatever lies below it says which way it can be pulled. As soon as the finger has gone a
// little in one direction it belongs to whoever wants that one, until it lets go. A mouse counts as a finger here.
import { touch } from '../../lib/native';
import { at } from '../app';
import { after, run } from '../kit/clock';
import { thumb } from '../kit/dom';
import { hears } from '../kit/ears';
import { Spring, clamp, type Feel } from '../kit/spring';

export interface Finger {
  id: number;
  x: number; y: number;
  /** Where it began, and how far it has gone from there. */
  x0: number; y0: number; dx: number; dy: number;
  /** How fast, in pixels a second. */
  vx: number; vy: number;
  el: Element;
  at: number;
}
export interface Grip { move: (f: Finger) => void; end: (f: Finger) => void; /** It was taken away. */ stop?: (f: Finger) => void }
export interface Zone {
  on: string | ((el: Element, f: Finger) => unknown);
  /** It has come down. What says `true` was moving, and is only stopped by it. */
  down?: (f: Finger) => boolean | void;
  pull?: (f: Finger, way: 'x' | 'y') => Grip | null | void | false;
  /** It lies still for a moment. */
  hold?: (f: Finger) => Grip | null | void | false;
  /** Two of them. */
  pinch?: (a: Finger, b: Finger) => { move: (by: number, a: Finger, b: Finger) => void; end: () => void } | null | void | false;
}
/** The first one that wants it has it. */
export const zones: Zone[] = [];
/** The ones for a large screen (finger.ts). There a mouse is a mouse. */
export const wide: Zone[] = [];
const counts = (e: PointerEvent) => at.phone || thumb(e);
export const tick = touch;

const SLOP = 7;
const HOLD = 360;
const fingers = new Map<number, Finger>();
const trail = new Map<number, { x: number; y: number; t: number }[]>();
let grip: Grip | null = null;
let owner = -1;
let two: { move: (by: number, a: Finger, b: Finger) => void; end: () => void } | null = null;
let far = 1;
let mine: Zone[] = [];
let timer = () => {};
/** Until then a click is not meant. */
let deaf = 0;
/** Until then the click of the browser comes too late: it has been made up for (`owe`). */
let paid = 0;
export const quiet = (ms = 320) => (deaf = performance.now() + ms);
export const held = () => !!grip;

const speed = (f: Finger, t: number) => {
  const all = trail.get(f.id)!.filter((p) => t - p.t < 90);
  const a = all[0];
  const b = all.at(-1);
  const dt = a && b ? (b.t - a.t) / 1000 : 0;
  // Whoever stops before letting go doesn't throw.
  if (!a || !b || dt < 0.004 || t - b.t > 60) return [f.vx, f.vy] = [0, 0];
  [f.vx, f.vy] = [(b.x - a.x) / dt, (b.y - a.y) / dt];
};
const begin = (g: Grip, f: Finger) => {
  grip = g;
  owner = f.id;
  quiet(1e6);
  g.move(f);
};
const go = (e: PointerEvent, f: Finger) => {
  [f.x, f.y] = [e.clientX, e.clientY];
  [f.dx, f.dy] = [f.x - f.x0, f.y - f.y0];
  const all = trail.get(f.id)!;
  for (const c of e.getCoalescedEvents?.() ?? [e]) all.push({ x: c.clientX, y: c.clientY, t: c.timeStamp || e.timeStamp });
  if (all.length > 24) all.splice(0, all.length - 24);
};
const over = (f: Finger, taken = false) => {
  timer();
  fingers.delete(f.id);
  if (two) {
    two.end();
    two = null;
    quiet();
    // The one that is left does nothing any more.
    owner = -2;
    return;
  }
  if (grip && owner === f.id) {
    const g = grip;
    grip = null;
    quiet();
    taken ? (g.stop ?? g.end)(f) : g.end(f);
  }
};
/** What waits until no finger lies on anything any more. */
const waiting = new Set<() => void>();
const lifted = () => {
  if (fingers.size) return;
  const all = [...waiting];
  waiting.clear();
  for (const f of all) f();
};
/** Whoever has only a mouse gets a second finger with Alt. It is always as far on the other side of the middle. */
let twin: { x: number; y: number } | null = null;
const other = (x: number, y: number) => ({ x: at.W - x, y: at.H - y });
const alt = (e: PointerEvent) => {
  const it = other(e.clientX, e.clientY);
  const make = (id: number, x: number, y: number, el: Element): Finger => ({ id, x, y, x0: x, y0: y, dx: 0, dy: 0, vx: 0, vy: 0, el, at: e.timeStamp });
  const a = make(e.pointerId, e.clientX, e.clientY, e.target as Element);
  const b = make(-99, it.x, it.y, document.elementFromPoint(it.x, it.y) ?? (e.target as Element));
  const on = (z: Zone, f: Finger) => (typeof z.on === 'string' ? f.el.closest(z.on) : z.on(f.el, f));
  const p = zones.find((z) => z.pinch && on(z, a) && on(z, b))?.pinch!(a, b);
  if (!p) return;
  for (const f of [a, b]) fingers.set(f.id, f), trail.set(f.id, []);
  two = p;
  twin = it;
  far = Math.hypot(a.x - b.x, a.y - b.y) || 1;
  quiet(1e6);
};
// Whoever begins to listen later hears of it after this: a card that a press beside it shuts has the last word on what the
// rest of that press does.
hears('pointerdown', (e) => {
  if (!counts(e) || e.button) return void (fingers.size || (deaf = 0));
  if (at.phone && e.altKey && e.pointerType === 'mouse' && !fingers.size) return alt(e);
  const el = e.target as Element;
  // What belongs to a finger is nobody's else. A click that was paid out already belonged to the one before.
  if (fingers.size === 0) (owner = -1), (deaf = paid = 0);
  const f: Finger = { id: e.pointerId, x: e.clientX, y: e.clientY, x0: e.clientX, y0: e.clientY, dx: 0, dy: 0, vx: 0, vy: 0, el, at: e.timeStamp };
  fingers.set(f.id, f);
  trail.set(f.id, [{ x: f.x, y: f.y, t: e.timeStamp }]);
  const fits = (z: Zone, g = f) => (typeof z.on === 'string' ? g.el.closest(z.on) : z.on(g.el, g));
  const all = at.phone ? zones : wide;
  if (fingers.size === 2) {
    timer();
    const [a, b] = [...fingers.values()];
    const z = all.find((x) => x.pinch && fits(x, a) && fits(x, b));
    const p = z?.pinch!(a, b);
    if (!p) return;
    if (grip) (grip.stop ?? grip.end)(a), (grip = null);
    two = p;
    far = Math.hypot(a.x - b.x, a.y - b.y) || 1;
    quiet(1e6);
    return;
  }
  if (fingers.size > 1) return;
  mine = all.filter((z) => fits(z));
  for (const z of mine) if (z.down?.(f)) quiet(400);
  timer();
  const lies = (late: boolean) => {
    if (grip || two || !fingers.has(f.id) || owner === -2) return;
    // A page that had much to do hears late of everything, also that the finger has long gone again.
    if (late) return void (timer = after(40, () => lies(false)));
    for (const z of mine) {
      const g = z.hold?.(f);
      if (g) return tick(12), begin(g, f);
    }
  };
  timer = after(HOLD, () => lies(performance.now() - f.at > HOLD + 80));
});
addEventListener('pointermove', (e) => {
  const f = fingers.get(e.pointerId);
  if (!f) return;
  go(e, f);
  if (twin) Object.assign(fingers.get(-99)!, (twin = other(e.clientX, e.clientY)));
  if (two) {
    const [a, b] = [...fingers.values()];
    if (b) two.move(Math.hypot(a.x - b.x, a.y - b.y) / far, a, b);
    return;
  }
  if (grip) return void (owner === f.id && grip.move(f));
  if (owner !== -1) return;
  const [ax, ay] = [Math.abs(f.dx), Math.abs(f.dy)];
  if (Math.max(ax, ay) < SLOP) return;
  timer();
  const way = ax > ay ? 'x' : 'y';
  owner = -2;
  for (const z of mine) {
    const g = z.pull?.(f, way);
    if (!g) continue;
    // It doesn't jump by what it took to make up one's mind.
    way === 'x' ? (f.x0 += Math.sign(f.dx) * SLOP) : (f.y0 += Math.sign(f.dy) * SLOP);
    [f.dx, f.dy] = [f.x - f.x0, f.y - f.y0];
    return begin(g, f);
  }
}, { capture: true, passive: true });
// Right after something was thrown a browser takes the next touch for the hand that stops it, and the click that belongs
// to it never comes. Here it is only a list that goes on by itself: so whoever presses a button meanwhile has pressed it.
let owed: Finger | null = null;
const owe = (f: Finger) => {
  owed = f;
  setTimeout(() => {
    if (owed !== f) return;
    owed = null;
    if (!f.el.isConnected) return;
    paid = performance.now() + 500;
    f.el.closest<HTMLElement>('input, textarea, [contenteditable]')?.focus();
    f.el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, composed: true, view: window, detail: 1, clientX: f.x, clientY: f.y }));
  }, 70);
};
addEventListener('pointerup', (e) => {
  const f = fingers.get(e.pointerId);
  if (!f) return;
  if (e.pointerType === 'touch' && (at.phone || mine.some((z) => z.pull)) && !grip && !two && owner === -1 && fingers.size === 1 && e.timeStamp - f.at < 600 && performance.now() > deaf) owe(f);
  if (twin) (twin = null), fingers.delete(-99);
  speed(f, e.timeStamp);
  over(f);
  lifted();
}, true);
addEventListener('pointercancel', (e) => {
  const f = fingers.get(e.pointerId);
  if (f) over(f, true), lifted();
}, true);
// Where that comes after all, what was pressed has happened. It takes the keys from nobody.
addEventListener('mousedown', (e) => {
  if (!e.isTrusted || performance.now() > paid || (e.target as Element).closest('input, textarea, [contenteditable]')) return;
  e.stopPropagation();
  e.preventDefault();
}, true);
// The click that belongs to letting go opens nothing.
addEventListener('click', (e) => {
  if (e.isTrusted) {
    owed = null;
    if (performance.now() < paid) {
      // An iPhone shows its keyboard only for a click of its own.
      const on = document.activeElement as HTMLElement | null;
      if (on?.matches('input, textarea, [contenteditable]')) on.focus({ preventScroll: true });
      return e.stopPropagation(), e.preventDefault();
    }
  }
  if (performance.now() > deaf) return;
  if (!e.isTrusted && !e.detail) return;
  e.stopPropagation();
  e.preventDefault();
}, true);
// The browser has a menu of its own for a long touch. Ours is there already.
addEventListener('contextmenu', (e) => {
  if (!e.isTrusted || !counts(e as PointerEvent) || !thumb(e) || (e.target as Element).closest('input, textarea, [contenteditable], .selectable')) return;
  e.preventDefault();
  e.stopImmediatePropagation();
}, true);
/** Whoever lies still asks for the menu of what is below. The finger goes on into it. Where there is none, nothing happens. */
export function asks(f: Finger): Grip | null {
  if (f.el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: f.x, clientY: f.y }))) return null;
  const y0 = f.y;
  let on: HTMLElement | null = null;
  return {
    move: (p) => {
      if (Math.abs(p.y - y0) < 14 && !on) return;
      const it = document.elementFromPoint(p.x, p.y)?.closest<HTMLElement>('.card .item, .card [data-slide]') ?? null;
      if (it === on) return;
      on = it;
      it?.dispatchEvent(new PointerEvent('pointermove'));
    },
    end: () => on?.click(),
  };
}
/** How fast it is while it is still being held. */
export const pace = (f: Finger) => (speed(f, trail.get(f.id)!.at(-1)!.t), f);

/** What can be pushed with a finger and goes on by itself when one lets go. Beyond its ends it resists and comes back. */
export class Glide {
  /** Where it is, also beyond its ends. */
  y = 0;
  private v = 0;
  private how: 'still' | 'held' | 'runs' | 'home' = 'still';
  private back = new Spring(0, [13, 1]);
  constructor(readonly s: { get: () => number; set: (y: number, over: number) => void; max: () => number; /** Something else has sent it somewhere while it was on its way back from beyond an end. */ leaves?: () => void; /** What happens to it beyond its ends when one lets go. `true`: that was it. */ let?: (over: number, v: number) => boolean | void; /** Where it is being sent, when others can send it somewhere, too. */ to?: () => number; feel?: Feel }) {
    if (s.feel) this.back.feel = s.feel;
  }
  get over() {
    const m = this.s.max();
    return this.y < 0 ? this.y : this.y > m ? this.y - m : 0;
  }
  private put() {
    this.s.set(clamp(this.y, 0, this.s.max()), this.over);
    this.left = this.s.to?.() ?? 0;
  }
  /** Where it was going when it was last pushed. */
  private left = 0;
  /** A finger lies on it. Says whether it was moving. */
  hold() {
    const was = this.how === 'runs' && Math.abs(this.v) > 60;
    const comes = this.how === 'home';
    const beyond = comes && Math.abs(this.over) >= 0.5;
    if (!beyond) this.y = this.s.get();
    this.how = 'still';
    this.v = 0;
    // On its way back it stops below the finger, and goes on as soon as that is gone. A press that pushes nothing would
    // leave it there otherwise, a little out of its place.
    if (beyond) waiting.add(() => this.how === 'still' && this.over && (this.home(0), run(this.step)));
    else if (comes) this.put();
    return was;
  }
  grip(done = () => {}): Grip {
    const from = this.y + 0;
    this.how = 'held';
    return {
      move: (f) => ((this.how = 'held'), (this.y = from - f.dy), this.put()),
      end: (f) => (this.let(-f.vy), done()),
      stop: () => (this.let(0), done()),
    };
  }
  let(v: number) {
    const { over } = this;
    if (over && this.s.let?.(over, v)) {
      this.y = this.s.get();
      this.how = 'still';
      return;
    }
    this.v = v;
    if (over) this.home(v);
    else this.how = Math.abs(v) > 30 ? 'runs' : 'still';
    run(this.step);
  }
  private home(v: number) {
    this.how = 'home';
    this.back.jump(this.y);
    this.back.v = clamp(v, -3200, 3200);
    this.back.go(this.y < 0 ? 0 : this.s.max());
  }
  /** Whatever it was doing, it is somewhere else now. */
  stop() {
    this.how = 'still';
    this.v = 0;
    if (this.over) (this.y = clamp(this.y, 0, this.s.max())), this.put();
  }
  get busy() {
    return this.how !== 'still';
  }
  private step = (dt: number) => {
    // Something else has sent it somewhere meanwhile, and that is what one wants now.
    if (this.s.to && this.how !== 'held' && Math.abs(this.s.to() - this.left) > 0.5) {
      if (this.over) this.s.leaves?.();
      this.how = 'still';
    }
    if (this.how === 'runs') {
      // As on the phones everybody knows: after a second an eighth of the speed is left.
      const k = 2.05;
      const e = Math.exp(-k * dt);
      this.y += (this.v * (1 - e)) / k;
      this.v *= e;
      if (this.over) this.home(this.v);
      else if (Math.abs(this.v) < 9) this.how = 'still';
      this.put();
      return true;
    }
    if (this.how === 'home') {
      this.y = this.back.step(dt);
      if (this.back.still(0.1)) (this.y = this.back.to), (this.how = 'still');
      this.put();
      return true;
    }
    return false;
  };
}
/** The further, the harder it gets. `d`: how far it could go at all. */
export const rubber = (x: number, d: number, c = 0.55) => Math.sign(x) * (1 - 1 / ((Math.abs(x) * c) / d + 1)) * d;
