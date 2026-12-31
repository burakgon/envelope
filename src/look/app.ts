// The window: what there is, where it stands, and how it goes from one state to the other. Everything that can be pressed
// ends up in here.
import { h, mark, type Own } from './kit/dom';
import { say } from './kit/bed';
import { I } from './kit/icons';
import { after, calm, film, run } from './kit/clock';
import { Liquid, lamp, ring, type Body, type Box as Shape } from './kit/liquid';
import { Spring, clamp, mix, smooth } from './kit/spring';
import { face } from './kit/face';
import { fly, middle, sky, type Spot } from './kit/fly';
import { Toast } from './kit/toast';
import { carded, mount, room, type Card } from './kit/card';
import { roof, roofed } from './roof';
import { ORDER, Side, type Place } from './side';
import { faces, geo, List, Row } from './mail/list';
import { Page } from './mail/letter';
import * as boxes from './mail/boxes';
import type { When } from './mail/boxes';
import { Time } from './time/time';
import { keep as remember, set } from './set';
import type { Note } from './time/book';
import { lay as linings } from './kit/lining';
import { account, accounts, clock, dateOf, dated, onDay, people, t, when, type Id, type Letter } from './world';
import { formatCount, type MessageKey } from '../lib/i18n';
import { api } from '../lib/api';
import type { ToastStep } from '../lib/api/types';
import { windows } from '../lib/stores/windows.svelte';
import { ymd } from '../lib/stores/calendar.svelte';
import { mail as mailStore } from '../lib/stores/mail.svelte';
import { tasks } from '../lib/stores/tasks.svelte';
import { errorMessage, toasts } from '../lib/stores/toasts.svelte';
import { ui } from '../lib/stores/ui.svelte';
import { look as edges, onshape, shape } from '../lib/stores/shape.svelte';
import { win } from './kit/win';
import { safe } from './phone/safe';

export const EDGE = 8;
/** Its own place in the page, so that nothing of it touches anything else there. */
export const app = h('div.look');
export const liquid = new Liquid(true);
export const side = new Side();
/** Whoever asked for less motion: so many more pictures, once everything is where it belongs. */
let rest = 0;
export const wake = () => ((rest = 2), run(tick));
liquid.onlost = wake;
export const list = new List(wake);
export const page = new Page();
export const time = new Time(wake);
export const toast = new Toast();
export const name = h('b.title', { id: 'place' });
export const tally = h('span.tally');
export const write = h('button.write', { type: 'button', title: `${t('aiCompose.write')}  C`, 'aria-label': t('aiCompose.write') }, h('i', { html: I.pen }), h('span', null, t('aiCompose.write')));
export const head = h('header.head', null, h('div.names', null, name, tally), write);
/** How wide the list has to be for all the words above it. Next to a page the buttons have only their signs where it isn't. */
let said_ = 0;
/** … and for the name of the place alone, beside three signs. */
let named_ = 0;
const worded = () => {
  if (said_) return said_;
  const was = head.className;
  head.classList.remove('slim', 'thin', 'less');
  const [names, ...others] = [...head.children] as HTMLElement[];
  const long = (all: Element[]) => (all as HTMLElement[]).reduce((n, el) => n + (el.offsetWidth ? el.offsetWidth + 9 : 0), 0);
  named_ = long([...names.children].filter((x) => !x.matches('.sieved'))) + 22 + 3 * 32 + 2 * 9 + 16;
  said_ = long([...names.children, ...others]);
  head.className = was;
  // Its margins are 22 and 16, and the list is 16 narrower.
  return (said_ += 14);
};
new MutationObserver(() => (said_ = 0)).observe(head, { childList: true, characterData: true, subtree: true });
export const empty = h('div.empty');
/** Everything in the pane of the mail. When the pane gets narrow, it is cut off there. */
export const pane = h('main.mail', null, head, list.el, empty, page.el);
app.append(liquid.el, liquid.plain, side.el, pane, time.el, toast.el, sky);
mount(app), app.append(roof);

/** 0: only the list, 1: a page next to it. */
export const open = new Spring(0, [22, 0.92]);
/** The sheet of that page: its edges are on the row at 0 and on the pane at 1. */
export const tall = new Spring(0, [27, 0.86]);
/** How wide the calendar is. */
export const wide = new Spring(0, [20, 0.94]);
export const at = { W: 0, H: 0, /** What lies above everything where the frame of the window is ours. */ roof: 0, phone: false, /** A finger on a large screen. */ broad: false, /** A window of its own: there is one sheet in it, and nothing else. */ alone: false, side: 216, strip: 0, slim: 368, full: 0, place: 'inbox' as Place, pane: { x: 0, y: 0, w: 0, h: 0, r: 14 } as Shape, sheet: { x: 0, y: 0, w: 0, h: 0, r: 12 } as Shape };
/** Where there is only room for one thing at a time, phone/ says where everything stands. */
export const small = { size: () => {}, draw: () => false as boolean, /** How long the line below a letter is once everything has come to rest. */ long: () => 0, calendar: (_: boolean) => {}, /** Whether one sees the calendar. */ seen: () => false, /** One presses on any hour there. */ choose: (_: Note, __: (w: When) => void, ___: () => void) => {}, /** Days and hours that are rolled along with a finger. */ roll: null as null | ((now: () => Note, put: (n: Partial<Note>) => void) => { el: HTMLElement; tell: () => void }), /** Where something will lie in it, as long as it is on its way there. */ spot: (_: number, __: number): (() => Spot) => () => ({ x: 0, y: 0, s: 1 }), /** It lies there. */ gulp: () => {}, turn: (_: Row, __: number) => {}, /** What is at the bottom goes with where one is, right now. */ tell: () => {}, /** Where one writes from. */ pen: (): Shape => ({ x: 0, y: 0, w: 0, h: 0, r: 0 }), /** Shows the day a letter speaks of. `true`: one hasn't seen it before. */ ask: (_: HTMLElement): boolean => false, /** The appointment in the letter that asks for it. */ mine: (): HTMLElement | null => null, /** A letter that has just come and says so goes back. */ hush: () => {} };
/** What is on the sheet when it is not a letter. */
export let other: { el: HTMLElement; of?: () => Id | null; row?: boolean; place: (s: Shape, full: number, clear: number, tall?: number) => void; shut: () => void } | null = null;
export const put = (o: typeof other) => {
  if (other && other !== o) (other.el.style.visibility = 'hidden'), other.el.classList.add('out-of-sight');
  other = o;
};
/** The sheet is somewhere else at the moment: it flies. */
export const veil = { on: false };
/** Others that are drawn along with everything. */
export const also: ((dt: number) => boolean | void)[] = [];
/** How far up the last thing one did is told, so that it covers nothing one could press. */
export const rise = new Spring(64, [26, 0.92]);
also.push((dt) => (rise.step(dt), !rise.still(0.05)));
/** Drops below rows, besides the one the sheet lies on. */
export const drops: (() => Shape[][])[] = [];
/** Whoever wants to know that one is somewhere else now. */
export const onplaces: ((p: Place, was: Place) => void)[] = [];
export const mail = () => at.place !== 'calendar';

/** How wide the list is when only the faces are left. */
const FACES = 56;
/** How wide the calendar is beside the mail when it shows so many days. */
const one = () => clamp(at.W * 0.088, 112, 150);
export const widthOf = (n: number) => (n < 1 ? 0 : n === 1 ? clamp(at.W * 0.19, 236, 330) : 58 + n * one());
/** How many days belong into so much room. */
export const daysIn = (w: number) => {
  let n = 1;
  while (n < 7 && widthOf(n + 1) - one() * 0.42 <= w) n++;
  return n;
};
/** As much as the mail can spare: a letter needs more than the list alone. */
export const spare = () => at.W - at.side - 2 * EDGE - (open.to ? FACES + 420 : 330);
/** How many days there are beside the mail now. */
export function days() {
  if (at.alone) return +out;
  if (set.days < 0 || (!set.days && at.W < 820)) return 0;
  let n = set.days || (at.W >= 2080 ? 7 : 1);
  while (n > 1 && widthOf(n) > spare()) n--;
  return n;
}
/** Gives the calendar beside the mail its width. */
export function strip(now = false) {
  const n = at.phone ? 0 : days();
  at.strip = widthOf(n);
  if (at.phone) return;
  if (!mail()) return;
  now ? wide.jump(at.strip) : wide.go(at.strip, [20, 0.94]);
  if (time.own || (n && time.n.to !== n)) time.wide(Math.max(1, n), false, now);
}
/** One presses with a finger here, not with a pointer. */
const fingers = matchMedia('(pointer: coarse)');
fingers.addEventListener('change', () => size());
// The phone itself is another one now: open, shut, turned around.
onshape((again) => at.W && (again ? size() : wake()));
/** What of a tablet's screen is the system's at the lower edge: its line, for which the edge of a sheet has room enough, or
    its buttons. And all that the keyboard lies on. */
const foot = () => (ui.phone ? 0 : Math.max(0, shape.bottom - EDGE));
const under = (keys = safe.keys.to) => (ui.phone ? 0 : Math.round(Math.max(keys, foot())));
/** The window ends above that. Its lower edge comes up together with the keyboard, and goes down with it. */
export function ends() {
  at.H = win.h - under(safe.keys.x);
  if (ui.phone || room.low === 10 + under()) return;
  room.low = 10 + under();
  app.style.setProperty('--covered', `${under()}px`);
  carded()?.fit();
}
export function size() {
  edges();
  at.W = win.w;
  at.phone = ui.phone;
  at.broad = fingers.matches && !at.phone;
  app.classList.toggle('broad', at.broad);
  const [top, round] = at.phone ? [0, -1] : roofed();
  // On a tablet it is the clock that stands up there.
  const high = at.phone ? 0 : Math.max(top, shape.top);
  at.roof = high, room.top = 10 + high, room.low = 10 + under(), liquid.round = round;
  app.style.setProperty('--roof', `${high}px`), app.style.setProperty('--round', `${Math.max(0, round)}px`);
  app.style.setProperty('--shelf', `${foot()}px`), app.style.setProperty('--covered', `${under()}px`);
  ends();
  const rail = !at.phone && at.W < 1180;
  at.side = at.phone ? 0 : at.alone ? EDGE : rail ? 70 : at.W > 1900 ? 236 : 220 + side.lens.wants();
  small.size();
  side.size(rail, at.side);
  liquid.size(at.W, win.h - foot());
  strip(true);
  if (!mail()) wide.jump(at.W - at.side - EDGE);
  side.go(side.on, true);
  if (!at.phone) carded()?.fit();
  wake();
}

/** The light goes after the pointer. */
const glow = new Spring(0, [9, 1]);
const lx = new Spring(-999, [34, 1]);
const ly = new Spring(-999, [34, 1]);
addEventListener('pointermove', (e) => {
  if (e.pointerType !== 'mouse') return;
  if (glow.x < 0.01) lx.jump(e.clientX), ly.jump(e.clientY);
  lx.go(e.clientX), ly.go(e.clientY), glow.go(1), wake();
}, { passive: true });
document.documentElement.addEventListener('pointerleave', () => (glow.go(0), wake()));
/** Something goes through the whole window from here: `of` is what one sees in the front, `next` what stays behind it. */
let far = 1;
export function wave(from: Element, of: number, next = ring.next, strong = 1) {
  const b = from.getBoundingClientRect();
  ring.was = ring.next;
  Object.assign(ring, { x: b.left + b.width / 2, y: b.top + b.height / 2, r: 0, on: calm() ? 0 : strong, next, of });
  much = strong;
  far = Math.hypot(Math.max(ring.x, at.W - ring.x), Math.max(ring.y, at.H - ring.y)) + 120;
  if (calm()) ring.was = next;
  wake();
}
let much = 1;
function light(dt: number) {
  for (const s of [glow, lx, ly]) s.step(dt);
  lamp.x = lx.x, lamp.y = ly.x, lamp.on = glow.x;
  if (ring.on) {
    ring.r += dt * mix(3600, 1500, clamp(ring.r / far));
    ring.on = much * clamp((far - ring.r) / (far * 0.5));
    if (ring.r >= far) (ring.on = 0), (ring.was = ring.next);
  }
  return ![glow.still(0.004), lx.still(0.2), ly.still(0.2)].every(Boolean) || ring.on > 0;
}

/** Through which account one looks. `null`: all of them. */
export let lens: Id | null = null;
export const liningOf = (id: Id | null) => (id ? account(id).lining : 0);
export function through(id: Id | null) {
  if (id === lens) return;
  lens = id;
  // Where that is, is asked before anything changes.
  wave(side.lens.at(id), liningOf(id), liningOf(id));
  boxes.through(id);
  side.lens.go(id);
  app.classList.toggle('lensed', !!id);
  if (open.to && page.letter && id && page.letter.to !== id && page.letter.who !== 'us') shut();
  if (lies === 'find') search.again();
  else list.turn(() => rowsOf(lies));
  time.through(id);
  count();
}
/** Everything comes in for the first time: the letters fall into their places one after another. */
export function arrive() {
  if (calm()) return;
  list.fill(rowsOf(lies), 0);
  list.rows.slice(0, 18).forEach((r, i) => {
    if (r.words) r.falls(180 + i * 34);
  });
  wave(side.lens.el, 0, 0, 1);
}
/** Where others see something go to its place, whoever asked for less motion sees it fade in there. */
const seen = { mail: '', time: '' };
function fades() {
  const mail = `${open.to} ${other ? 'other' : page.letter?.id} ${lies}`;
  const hours = `${time.n.to} ${time.month} ${Math.round(time.at.to)} ${at.place === 'calendar'} ${small.seen()}`;
  for (const [k, id, el] of [['mail', mail, pane], ['time', hours, time.el]] as const) {
    if (seen[k] && seen[k] !== id) el.animate([{ opacity: 0.2 }, { opacity: 1 }], { duration: 190, easing: 'ease-out' });
    seen[k] = id;
  }
}
function tick(dt: number) {
  const less = calm();
  if (less) fades();
  for (const s of [open, tall, wide, paper.k]) s.step(dt);
  let live = ![open.still(0.0004), tall.still(0.0004), wide.still(0.05), paper.k.still(0.004)].every(Boolean);
  live = light(dt) || live;
  live = side.flap.step(dt) || live;
  live = list.step(dt) || live;
  live = time.step(dt) || live;
  live = draw() || live;
  for (const f of also) live = f(dt) || live;
  // By now everything stands where it is in this picture.
  carded()?.along();
  // What gets somewhere in one step is often what something else waits for, and is painted where it had been before.
  if (less) live = (rest = live ? 2 : rest - 1) > 0;
  return live;
}
/** The lining the sheet lies on. From one letter to the next it goes over softly. */
const paper = { was: 0, now: 0, k: new Spring(1, [21, 1]) };
export function relined(kind: number) {
  if (kind !== paper.now) {
    if (paper.k.x > 0) paper.was = paper.now;
    paper.now = kind;
    if (open.x < 0.12 || calm()) paper.k.jump(1);
    else paper.k.jump(-Math.abs(paper.k.x)).go(1);
  }
  return { kind: paper.k.x < 0 ? paper.was : paper.now, on: smooth(0.1, 0.8, open.x) * Math.abs(paper.k.x) };
}
/** A letter needs its room. If there isn't enough for both, the list folds down to the faces. */
const tight = (full: number) => full < 676;
const slimmed = (full: number) => clamp(full * 0.42, 286, 368);
/** Where the sheet will lie once it is open, whatever is still moving. */
export const opened = (): Shape => {
  const { x, y, w, h } = at.pane;
  const s = tight(w - 16) ? FACES : slimmed(w - 16);
  return { x: x + 8 + s, y: y + 8, w: w - 16 - s, h: h - 16, r: 12 };
};
/** In a window of its own the sheet is all there is, and the calendar beside it if one has asked for something that lies there. */
function alone() {
  const top = at.roof + EDGE;
  const high = at.H - EDGE - top;
  const tw = wide.x;
  const tx = at.W - EDGE - tw;
  const s = (at.pane = at.sheet = { x: EDGE, y: top, w: Math.max(0, tx - (tw > 1 ? EDGE : 0) - EDGE), h: high, r: 14 });
  say(pane, 'clipPath', wide.v ? `inset(0px ${(at.W - s.x - s.w).toFixed(1)}px 0px 0px)` : '');
  const of = other ? (other.of?.() ?? null) : (page.letter?.to ?? null);
  const bodies: Body[] = [];
  if (tw > 1) bodies.push({ boxes: [{ x: tx, y: top, w: tw, h: high, r: 14 }], join: 10, fill: '--pane', lift: -1 });
  if (!veil.on && open.x > 0.01) bodies.push({ boxes: [s], join: 1, fill: '--env', lining: { x: s.x, y: s.y, ...relined(liningOf(of)) }, lift: 0.25, alpha: clamp(open.x) });
  const clear = veil.on ? 0 : smooth(0.05, 0.6, open.x);
  if (other) other.place(s, s.w, clear, high), page.place(s.x, s.y, 0, 0, s.w);
  else page.place(s.x, s.y, s.w, s.h, s.w, clear, high);
  // What was there before can be come back to.
  app.classList.toggle('second', !!other && lies === 'alone' && list.rows.length > 0);
  rooms(s.w);
  toast.el.style.translate = `${(s.x + s.w / 2).toFixed(1)}px ${(-(other ? 64 : rise.x)).toFixed(1)}px`;
  liquid.draw(bodies);
  return time.draw(tx, top, Math.max(tw, 1), high);
}
let room_ = 0;
/** What is said lies above the list or the page, and never reaches beyond it. */
function rooms(w: number) {
  const n = Math.max(300, Math.min(620, Math.round(w) - 24));
  if (n !== room_) toast.el.style.setProperty('--room', `${(room_ = n)}px`);
}
function draw() {
  if (at.phone) return small.draw();
  if (at.alone) return alone();
  const top = at.roof + EDGE;
  const high = at.H - EDGE - top;
  const L = at.side;
  // The calendar takes its room from the right, the mail has what is left.
  const tw = wide.x;
  const tx = at.W - EDGE - tw;
  const mr = Math.max(L, tx - (tw > 1 ? EDGE : 0));
  const p = (at.pane = { x: L, y: top, w: mr - L, h: high, r: 14 });
  say(pane, 'clipPath', mail() && !wide.v ? '' : `inset(0px ${(at.W - mr).toFixed(1)}px 0px 0px)`);
  const inset = 8;
  const full = Math.max(0, (at.W - EDGE - at.strip - (at.strip ? EDGE : 0) - L) - 2 * inset);
  const now = p.w - 2 * inset;
  // The whole calendar goes over the mail like a sheet over another: what lies below it stays as it is.
  const under = wide.x > at.strip + 1 ? full : now;
  const thin = tight(full);
  list.thin(thin && open.to > 0.5);
  list.narrow(full < 420);
  const slim = (at.slim = mix(slimmed(full), FACES, faces.x));
  const lw = mix(Math.max(under, slim), slim, open.x);
  const lx = L + inset;
  const ly = top + 58;
  const view = high - 58 - 1;
  const there = clamp((p.w - 60) / 160);
  head.style.transform = `translate3d(${L}px,${top}px,0)`;
  head.style.width = `${(lw + inset * 2).toFixed(1)}px`;
  // What one looks for needs room to be read.
  const short = !thin && open.to > 0.5 && slim < (lies === 'find' ? 460 : Math.max(330, worded()));
  head.classList.toggle('slim', short);
  head.classList.toggle('less', short && slim + inset * 2 < named_);
  head.classList.toggle('thin', thin && open.to > 0.5);
  head.style.opacity = list.el.style.opacity = String(there);
  // Beside an answer nobody says any more that there is nothing.
  const says = other?.el.classList.contains('answer') ? 1 - clamp(open.x * 2) : 1;
  empty.style.opacity = String(there * says);
  say(empty, 'visibility', says ? '' : 'hidden');
  head.style.visibility = list.el.style.visibility = p.w > 60 || at.place !== 'calendar' ? 'visible' : 'hidden';
  list.draw(lx, ly, lw, view);
  empty.style.transform = `translate3d(${lx}px,${ly}px,0)`;
  empty.style.width = `${lw.toFixed(1)}px`;
  empty.style.height = `${view}px`;
  // Where the list is only faces it stands in front of the letter, above the line one answers in.
  const q = faces.x * open.x;
  rooms(mix(lw, at.sheet.w, q));
  toast.el.style.translate = `${mix(lx + lw / 2, at.sheet.x + at.sheet.w / 2, q).toFixed(1)}px ${(-(other ? 64 : rise.x) * q).toFixed(1)}px`;

  const bodies: Body[] = [];
  // The flap of the page that is open lies on its place, whichever of the two it is.
  const both = p.w > 24;
  const cal: Shape = { x: tx, y: top, w: tw, h: high, r: 14 };
  bodies.push({ boxes: [both ? p : cal, side.flap.box()], join: 10, fill: '--pane', lift: -1 });
  if (both && tw > 1) bodies.push({ boxes: [cal], join: 10, fill: '--pane', lift: -1 });
  if (both) for (const f of drops) {
    // Those far from each other share one body, as long as they don't touch.
    const groups = under === now ? f() : f().map((g) => g.map((s) => ({ ...s, w: Math.max(0, Math.min(s.w, lx + now - s.x)) })));
    const some: Shape[] = groups.filter((x) => x.length === 1).flat();
    for (const x of groups.filter((x) => x.length > 1).slice(0, 2)) bodies.push({ boxes: x.slice(-8), join: 13, fill: '--env', lift: 0.12, alpha: there });
    for (let i = 0; i < Math.min(16, some.length); i += 8) bodies.push({ boxes: some.slice(i, i + 8), join: 1, fill: '--env', lift: 0.12, alpha: there });
  }
  const g = list.flap;
  const f = at.full = full - slim;
  if (g.on.x > 0.01 && both) {
    const b = g.box();
    // A row that is scrolled away leaves a small piece of its flap at the edge.
    const lo = clamp(b.y, ly + 2, ly + view - 16);
    const hi = clamp(b.y + b.h, lo + 12, ly + view - 4);
    const row: Shape = { x: b.x, y: other && !other.row ? b.y : lo, w: Math.min(b.w, lx + now - b.x) + (open.x > 0.002 ? 1 : 0), h: other && !other.row ? b.h : hi - lo, r: Math.min(b.r, (hi - lo) / 2) };
    // From the first moment on there is something of it: what is hidden loses the field one is about to type in.
    const sw = open.to ? Math.max(3, now - lw) : now - lw;
    if (sw > 1) {
      const st = mix(row.y, top + inset, tall.x);
      const sb = mix(row.y + row.h, top + high - inset, tall.x);
      const s = (at.sheet = { x: lx + lw, y: st, w: sw, h: sb - st, r: Math.min(12, (sb - st) / 2) });
      if (!veil.on) bodies.push({ boxes: [s, row], join: Math.min(12, sw), fill: '--env', lining: { x: s.x, y: s.y, ...relined(liningOf(other ? other.of?.() ?? null : page.letter?.to ?? null)) }, lift: 0.25 + 0.75 * Math.min(1, Math.abs(tall.v) / 12) });
      // While it shuts nobody reads any more: only the sheet is left.
      const clear = veil.on ? 0 : there * (open.to ? smooth(0.05, 0.4, open.x) : smooth(0.55, 0.95, open.x));
      if (other) other.place(s, f, clear, high - 2 * inset), page.place(s.x, s.y, 0, 0, f);
      else page.place(s.x, s.y, s.w, s.h, f, clear, high - 2 * inset);
    } else {
      page.place(0, 0, 0, 0, f);
      if (other && !open.to) put(null), list.leave();
      if (!veil.on) bodies.push({ boxes: [row], join: 1, fill: '--env', lift: 0.12, alpha: clamp(g.on.x * 1.6) * there });
    }
  } else {
    page.place(0, 0, 0, 0, f);
    other?.place({ x: 0, y: 0, w: 0, h: 0, r: 0 }, f, 0);
    // It has gone at once, as something else.
    if (other && !open.to) put(null);
  }
  liquid.draw(bodies);
  return time.draw(tx, top, Math.max(tw, 1), high);
}

// ---------- Places ----------

const NAMES: Partial<Record<Place, MessageKey>> = { inbox: 'mailbox.inbox', later: 'look.later', starred: 'mailbox.starred', drafts: 'mailbox.drafts', sent: 'mailbox.sent', archive: 'mailbox.archive', spam: 'mailbox.junk', trash: 'mailbox.trash' };
export type Mails = 'inbox' | 'later' | 'starred' | 'drafts' | 'sent' | 'archive' | 'spam' | 'trash' | 'folder';
/** Places that have no letters in them, but people, things to do, settings. Each says for itself what is in it. */
export interface Where { name: string; rows: () => Row[]; n: () => number; /** There is nothing at all in it, and nothing one could have asked for. */ bare?: () => boolean; /** What its title says, if that is another number. */ many?: () => number; open: (r: Row, way: number) => void; shut?: () => void; /** What one can narrow it down to, what one has chosen, and all of it again. */ ask?: (from: HTMLElement) => Card; chosen?: () => { id: string; name: string; look?: HTMLElement; off: () => void }[]; clear?: () => void; /** What of that one finds again when one comes back (stay.ts). */ stays?: () => unknown; returns?: (part: unknown) => void }
export const wheres = new Map<Place, Where>();
export const isMail = (p: Place): p is Mails => p in NAMES || p === 'folder';
export const nameOf = (p: Place) => wheres.get(p)?.name ?? (p === 'folder' ? boxes.shelf.name : NAMES[p] ? t(NAMES[p]) : '');
/** The mail one was in before the calendar or the search. */
let mailed: Mails = 'inbox';
/** Whose rows are in the list. */
let lies: Place = 'inbox';
export const box = () => lies;
export const mailbox = () => mailed;
/** What is in the search is said by find.ts. */
let search = { rows: (): Row[] => [], open: () => {}, shut: () => {}, add: () => {}, lead: (_: Row) => {}, again: () => {}, renewed: () => {}, n: () => 0, /** Everything was looked through, and it isn't here. */ none: () => false };
export const finds = (s: typeof search) => (search = s);
export const nowhere = () => search.none();
/** The letter that lies open, or that is marked. */
export const last = (): Letter | null => (open.to && !other ? page.letter : list.cur && !list.cur.gone ? list.cur.letter : null) ?? null;
/** Looks for something, from wherever one is. */
export let seek = (_: string) => {};
export const sought = (f: typeof seek) => (seek = f);
/** The list anew, with what one has asked for now. */
export const again = () => (lies === 'find' ? search.again() : list.turn(() => rowsOf(lies)), count());
export const rowsOf = (p: Place) => (p === 'find' ? search.rows() : wheres.get(p)?.rows() ?? rows(p as Mails));
/** What is in it, in the order one sees it. What one is reading stays, whatever one asks for. */
const inOrder = (b: Mails) => {
  const all = boxes.of(kind(b));
  const l = open.to && !other ? page.letter : null;
  if (!l || all.includes(l) || !(boxes.sifts() || boxes.belongs(l, kind(b))) || !list.rows.some((r) => r.letter === l && !r.gone && !r.parent)) return all;
  const i = all.findIndex((x) => x.row.lastDate < l.row.lastDate);
  return [...all.slice(0, i < 0 ? all.length : i), l, ...(i < 0 ? [] : all.slice(i))];
};
/** Some of the folders are none: all there is, those that matter to one. */
export const kind = (b: Mails): boxes.Box => (b === 'folder' && !boxes.shelf.folder ? (boxes.shelf.key as boxes.Box) : b);
/** Between which rows a letter belongs that comes back. */
function placeOf(l: Letter, b: Mails) {
  const day = (x: Letter) => (b === 'later' ? boxes.back.get(x)?.day : x.day);
  const all = inOrder(b);
  const after = new Set(all.includes(l) ? all.slice(all.indexOf(l) + 1) : all.filter((x) => x.row.lastDate < l.row.lastDate));
  const { rows } = list;
  let k = rows.findIndex((r) => !r.gone && !r.parent && r.letter && after.has(r.letter));
  if (k < 0) k = rows.length;
  const own = b === 'later' ? `b${day(l)}` : List.group(day(l) ?? 0);
  const next = rows[k]?.letter;
  // Above the name of the next day, and what comes in bundles is below everything of today.
  const over = (r: Row) => !!r.parent || (r.kind === 'bundle' && day(l) === 0) || (r.kind === 'label' && r.key !== own && (!next || List.group(day(next) ?? 0) !== List.group(day(l) ?? 0)));
  while (k > 0 && over(rows[k - 1])) k--;
  return k;
}
/** What a place says about itself, above and below what is in it. */
let abouts = (all: Row[], _: boxes.Box) => all;
export const shelved = (f: typeof abouts) => (abouts = f);
/** A row that is no letter, but something of its own. */
export const free = (key: string, el: HTMLElement, tall: number) => new Row('free', key, undefined, '', [], el, tall);
export function rows(b: Mails): Row[] {
  const all = abouts(letters_(b), kind(b));
  const { known, away } = boxes.here(b);
  if (away && !known && all.length) all.unshift(List.device());
  const here = guests.filter((g) => !g.look?.only || g.look.only === b);
  return here.length ? [...here, ...all] : all;
}
/** What was brought along from outside. It lies on top until one has looked at it. */
export const guests: Row[] = [];
function letters_(b: Mails): Row[] {
  if (b !== 'later') {
    const { sort } = boxes.sieve;
    if (sort === 'sender') return inOrder(b).map((l) => List.row(l));
    return List.rows(inOrder(b), sort === 'newest' && b === 'inbox' && !boxes.sifts(), sort === 'oldest');
  }
  const out: Row[] = [];
  let day = NaN;
  for (const l of inOrder(b)) {
    const w = boxes.back.get(l) ?? { day: 0, min: 0 };
    if (w.day !== day) out.push(new Row('label', `b${w.day}`, undefined, (day = w.day) < 0 ? t('look.later.due') : dated(day)));
    out.push(List.row(l, clock(w.min)));
  }
  return out;
}
/** Who says something about how much there is. */
export const oncount: (() => void)[] = [];
export function count() {
  // Where a letter lies now, its button may lead somewhere else.
  if (page.letter) page.putter(page.letter);
  list.onover(list.over);
  if (at.alone) return;
  const its = wheres.get(lies);
  const own = lies === 'find' ? search.n() : (its?.many ?? its?.n)?.();
  const u = boxes.unread('inbox');
  const n = own ?? (list.rows.some((r) => r.kind === 'bundle' && !r.gone) ? 1 : inOrder(mailed).length);
  const all = own ?? boxes.many(kind(mailed));
  const said = lies === 'inbox' && !boxes.sifts() ? u : all;
  // Of thousands one doesn't want to know how many.
  tally.textContent = said && said < 1000 ? formatCount(said) : '';
  side.count('inbox', u);
  document.title = u ? `(${formatCount(u)}) Envelope` : 'Envelope';
  side.count('later', boxes.many('later'));
  side.count('drafts', boxes.many('drafts'));
  side.count('todo', wheres.get('todo')?.n() ?? 0);
  for (const id of [null, ...accounts.map((x) => x.id)]) side.lens.count(id, boxes.waiting(id));
  // As long as nobody knows what is in there, nobody says that there is nothing.
  const here = own === undefined ? boxes.here(kind(mailed)) : null;
  fillEmpty(here && !here.known && !here.away ? 1 : n);
  for (const f of oncount) f();
}
/** Another answer about the mail has come. Whoever is reading isn't disturbed by it. */
export function renewed() {
  if (at.alone) return;
  if (lies === 'find') return search.renewed();
  if (!isMail(lies)) return count();
  if (list.busy) return void after(400, renewed);
  const had = new Set(list.rows.map((r) => r.key));
  const first = !list.rows.length;
  const top = list.rows.find((r) => r.letter && !r.gone)?.letter;
  if (first) list.fill(rowsOf(lies));
  else list.turn(() => rowsOf(lies), true);
  for (const r of list.rows) if (r.letter) r.fresh();
  if (!first && lies === 'inbox') {
    // Somebody has written: their colour drops in from above.
    const fresh = list.rows.filter((r) => r.letter && !had.has(r.key) && !r.gone && r.letter.unread && (!top || r.letter.row.lastDate > top.row.lastDate));
    for (const r of fresh.slice(0, 4)) r.falls();
  }
  if (page.letter && open.to) page.renew();
  count();
}
/** A letter one has come to from somewhere else. The list may not go back that far, but it lies between those around it. */
export function lends(l: Letter): Row {
  const r = List.row(l);
  list.back(r, placeOf(l, mailed));
  return r;
}
/** What there is when there is nothing. */
export let fillEmpty = (_: number) => {};
export const onEmpty = (f: (n: number) => void) => (fillEmpty = f);

/** One can write only where a field is: beside a page there may be only the faces left of the list, and below the whole calendar nothing is there at all. */
const seeks = () => {
  if (head.classList.contains('thin')) shut(), head.classList.toggle('thin', !!open.to);
  head.style.visibility = 'visible';
  search.open();
};
export function go(p: Place) {
  // There is no other place here.
  if (at.alone) return;
  if (p === at.place) return void (p === 'find' && seeks());
  const was = at.place;
  const way = Math.sign(ORDER.indexOf(p) - ORDER.indexOf(was === 'calendar' ? lies : was));
  at.place = p;
  side.go(p);
  if (at.phone && (p === 'calendar') !== (was === 'calendar')) small.calendar(p === 'calendar');
  if (p === 'calendar') {
    if (!at.phone) wide.go(at.W - at.side - EDGE, [20, 0.94]);
    time.point(null, false);
    time.wide(at.phone ? set.few : set.views, true);
  } else {
    if (was === 'calendar') strip(), about(page.letter && open.to ? page.letter : null);
    if (p !== lies) {
      shut(true);
      boxes.unsift();
      if (lies === 'find') search.shut();
      wheres.get(lies)?.shut?.();
      lies = p;
      if (isMail(p)) mailed = p;
      if (p !== 'folder') side.name('folder', !at.phone && side.row(p) === 'folder' ? nameOf(p) : t('sidebar.folders'));
      if (isMail(p) || p === 'find') boxes.standing(isMail(p) ? kind(p) : 'find');
      list.fill(rowsOf(p), way);
      head.classList.toggle('finds', p === 'find');
      if (p !== 'find' || at.phone) {
        name.textContent = p === 'find' ? t('common.search') : nameOf(p);
        if (!calm()) name.animate([{ transform: `translateY(${way * 12}px)`, opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 240, easing: 'cubic-bezier(.2,.9,.25,1)' });
      }
      count();
    }
    if (p === 'find') seeks();
  }
  for (const f of onplaces) f(p, was);
  wake();
}
/** Opens one of the folders. */
export function goShelf(s: boxes.Shelf) {
  if (at.alone) return;
  if (s.key in NAMES) return go(s.key as Place);
  const same = boxes.shelf.key === s.key;
  Object.assign(boxes.shelf, { to: undefined, folder: undefined }, s);
  if (at.place === 'folder') {
    if (same) return;
    shut(true);
    boxes.unsift();
    boxes.standing(kind('folder'));
    list.fill(rows('folder'), 1);
    name.textContent = s.name;
    count();
    for (const f of onplaces) f('folder', 'folder');
  } else {
    if (lies === 'folder' && !same) lies = 'find';
    go('folder');
  }
  side.name('folder', s.name);
}

// ---------- Letters ----------

/** The calendar goes to what a letter is about. */
export function about(l: Letter | null) {
  if (!l) return time.point(null);
  // Where it lies until its hour has come.
  const lain = l.box === 'later' ? time.book.get(`r${l.id}`) : null;
  if (lain) return time.point(lain);
  const inv = l.asks ?? null;
  const got = inv ? time.book.of(inv.uid, inv.day) : l.about ? time.book.find(l.about.day, l.about.title) : null;
  if (got && !got.ghost) return time.point(got);
  const keep = () => onagree(l);
  if (inv) return inv.no || inv.gone ? time.point(null) : time.point({ ...inv, ghost: true, keep });
  if (l.about) return time.point({ id: `g${l.id}`, day: l.about.day, from: l.about.from, to: l.about.to, title: l.about.title, who: [l.who], letter: l.id, ghost: true, keep });
  time.point(null);
}
export function show(r: Row, way = 0) {
  if (r.kind === 'bundle') return list.fan(r);
  if (r.kind === 'add') return search.add();
  if (r.kind === 'goes-to') return search.lead(r);
  if (r.look?.opens) return r.look.opens(r, way);
  const w = wheres.get(lies);
  if (!r.letter) return w?.open(r, way);
  if (r.letter.box === 'drafts') return ondraft(r.letter);
  if (other) other.shut(), put(null);
  if (!open.to) list.flap.on.jump(1);
  list.take(r, !open.to && list.cur !== r);
  if (at.phone && open.to) small.turn(r, way);
  page.show(r.letter, open.to ? way : 0);
  // From the first moment on: what can't be seen can't be written in, and one may have opened it to answer it.
  if (!at.phone) page.el.style.visibility = 'visible';
  if (!open.to) unfold(r);
  about(r.letter);
  reads(r);
  wake();
}
/** How long one has to look at a letter until it counts as read is in the settings. What is new in it has to be known first. */
let reading = () => {};
function reads(r: Row) {
  reading();
  const l = r.letter!;
  const ms = ui.settings.markReadDelayMs;
  const read = () => {
    if (open.to && !other && page.letter === l) r.read(), count();
  };
  if (l.unread && ms >= 0) ms ? (reading = after(ms, read)) : void boxes.read(l).then(read);
  // Meanwhile the ones next to it come, so that going there takes no time.
  setTimeout(() => page.letter === l && boxes.ahead([list.next(r, 1)?.letter, list.next(r, -1)?.letter]), 300);
}
/** One agrees to the time a letter is about. */
let onagree = (_: Letter) => {};
export const agreed = (f: typeof onagree) => (onagree = f);
/** In a window of its own the calendar is only there when one needs it. */
let out = false;
/** The calendar comes out from where it was put away. */
export function peek(on = true) {
  out = on;
  if (!at.alone) set.days = 1, remember();
  strip();
  wake();
}
export let ondraft = (_: Letter) => {};
export const drafted = (f: typeof ondraft) => (ondraft = f);
/** Puts something else on the sheet, with its flap on this row. */
export function lay(o: NonNullable<typeof other>, r: Row) {
  o.row = true;
  if (other && other !== o) other.shut();
  if (!open.to) list.flap.on.jump(1);
  list.take(r, !open.to && list.cur !== r);
  put(o);
  o.el.style.visibility = 'visible';
  if (!open.to) unfold(r);
  wake();
}
export function unfold(from: Row | null) {
  list.slim(true, from);
  open.go(1, [22, 0.92]);
  strip();
  tall.go(1, [27, 0.86]);
  // It fills the window, and is there as soon as that is.
  if (at.alone) open.jump(1), tall.jump(1);
  wake();
}
/** The other way round. `now`: the sheet itself is gone at once, because it goes on as something else. */
/** Whoever has something to do with the letter that was open. */
export const onfold: (() => void)[] = [];
export function fold(now = false) {
  if (open.to) for (const f of onfold) f();
  list.slim(false);
  open.go(0, [26, 1]);
  strip();
  tall.go(0, [36, 1]);
  if (now) open.jump(0), tall.jump(0), list.flap.on.jump(0);
  wake();
}
export function shut(quiet = false) {
  if (!open.to) return;
  if (other) {
    other.shut();
    // Whoever goes somewhere else doesn't want back the letter from before.
    if (quiet && open.to) fold();
    return;
  }
  fold();
  if (!quiet) about(null);
  wake();
}

// ---------- What one does with them, and the way back ----------

interface Deed { kind: string; back: () => void; words: (n: number) => string; of: number }
const deeds: Deed[] = [];
let inside: (() => void)[] | null = null;
/** What is done to several at once is one deed. */
let of = 0;
let ofs = 0;
export function together<T>(all: T[], f: (x: T) => void, gap = 34) {
  const id = ++ofs;
  all.forEach((x, i) => {
    const go = () => {
      of = id;
      f(x);
      of = 0;
    };
    i && !calm() ? after(Math.min(i * gap, 420), go) : go();
  });
}
/** `more`: the same for all the others, too. It gives back how one undoes that. */
export function did(kind: string, words: (n: number) => string, back: () => void, more?: { name: string; does: () => () => void; says: string }, step?: () => Promise<ToastStep | null>) {
  if (inside) return void inside.push(back);
  // A window of its own shuts with what was in it. So the main window says it, and there one can still take it back.
  if (at.alone && step) return void windows.hold(async () => {
    const s = await step();
    if (s) await windows.toast(words(1), s, toast.ms);
  });
  const d: Deed = { kind, back, words, of };
  deeds.push(d);
  toast.say(kind, words, true, more ? toast.ms + 1800 : toast.ms, more && [more.name, () => {
    const all = more.does();
    d.back = () => (all(), back());
    toast.say(`${kind} all`, () => more.says);
  }]);
}
/** Something that belongs to something else is done: nothing is said about it. Gives back how it is undone. */
export function within(f: () => void): () => void {
  const before = inside;
  const all: (() => void)[] = (inside = []);
  f();
  inside = before;
  return () => all.reverse().forEach((back) => back());
}
export function undo() {
  const d = deeds.pop();
  if (!d) return;
  d.back();
  let n = 0;
  while (d.of && deeds.at(-1)?.of === d.of) {
    const x = deeds.pop()!;
    calm() ? x.back() : after(++n * 26, x.back);
    toast.less(x.words);
  }
  const next = deeds.at(-1);
  if (d.of) toast.shut();
  else if (next && next.kind === d.kind) toast.less(next.words);
  else toast.shut();
}
toast.onundo = undo;

export const faceAt = (r: Row): Spot => {
  if (r.held) return r.held;
  const b = list.box(r);
  // Pulled out of the picture it is still seen at its edge.
  return { x: Math.max(at.phone ? 28 : -1e4, list.x + r.dx.x + geo.fx + geo.f / 2), y: b.y + mix((r.full - geo.f) / 2, geo.fy, r.k.x) + geo.f / 2, s: geo.f / 32 };
};
/** Where one goes on when a row leaves. If it was open, that is the letter that has opened in its place. */
function leaves(r: Row): Letter | null {
  // What was found is still found.
  if (lies === 'find') return null;
  const next = list.next(r);
  const was = list.cur === r;
  list.drop(r);
  if (r.parent) {
    const rest = r.parent.inside.filter((l) => l !== r.letter);
    rest.length ? r.parent.holds(rest) : list.drop(r.parent);
  }
  if (!was) return null;
  // Another one lies open, and stays so.
  const reads = open.to && !other && page.letter !== r.letter && list.rows.find((x) => x.letter === page.letter && !x.gone);
  if (reads) return list.take(reads), null;
  if (next && open.to && !other && set.after === 'next') return show(next, 1), next.letter ?? null;
  if (open.to && !other) shut();
  else if (next) list.take(next);
  else if (open.to) shut();
  else list.leave();
  return null;
}
/** `after`: what one has been reading since then, because this one had gone. */
const returns = (r: Row, n: number, b: Place, from: Spot, after_: Letter | null = null) => {
  if (b === 'find') return count();
  if (at.place !== b) go(b);
  let row = list.rows.find((x) => x.letter === r.letter) ?? null;
  const l = r.letter!;
  if (l.bundle && b === 'inbox' && List.bundles && !boxes.sifts() && boxes.sieve.sort === 'newest') {
    list.turn(() => rowsOf(b), true);
    row = list.rows.find((x) => x.letter === l && !x.gone) ?? list.rows.find((x) => x.kind === 'bundle' && !x.gone && x.inside.includes(l)) ?? null;
  } else if (!row) list.back((row = r), wheres.has(b) || b === 'folder' ? n : placeOf(l, b as Mails));
  else if (row.gone) list.back(row, 0);
  const it = row;
  count();
  // One is back in it, as if nothing had happened.
  const reads = !!it?.letter && !!after_ && !!open.to && !other && page.letter === after_;
  if (reads) show(it!, -1);
  if (calm() || !it || (reads && at.phone)) return;
  // Into a bundle that is shut it goes as small as those that are in it.
  if (it.kind === 'bundle') return void fly(face(l.who, 32), from, () => ({ ...faceAt(it), s: 0.47 }), { bend: -40, feel: [17, 1] });
  it.face!.style.visibility = 'hidden';
  fly(face(it.letter!.who, 32), from, () => faceAt(it), { bend: -40, feel: [17, 1], land: () => (it.face!.style.visibility = '') });
};
const leave = (r: Row, to: () => Spot, opt: Parameters<typeof fly>[3] = {}, at_ = faceAt(r)) => {
  if (at.alone) return;
  const f = face(r.letter!.who, 32);
  if (!r.letter!.unread) f.classList.add('pale');
  r.face!.style.visibility = 'hidden';
  after(400, () => (r.face!.style.visibility = ''));
  return fly(f, at_, to, opt);
};
const GOES = { archive: 'look.done.archive', trash: 'look.done.trash', spam: 'look.done.spam', inbox: 'look.done.inbox', folder: 'look.done.folder' } as const;
/** It lies in the calendar no longer. Gives back how it gets there again. */
export function rises(l: Letter) {
  const note = time.book.get(`r${l.id}`);
  if (note) time.book.drop(note.id);
  return () => note && time.book.put(note);
}
/** Where the button that puts a letter away takes it. What has been put away already comes back with the same one. */
export const puts = (l: Letter): 'archive' | 'inbox' => (l.box === 'archive' || l.box === 'trash' || l.box === 'spam' ? 'inbox' : 'archive');
/** Which sign it has for that, and what it is called. */
export const putsAs = (some: Letter[]): [Own, string] =>
  some.length && some.every((l) => puts(l) === 'inbox') ? [I.tray, t(some.every((l) => l.box === 'spam') ? 'threadList.notSpam' : 'look.lead.inbox')] : [I.archive, t('threadList.archive')];
/** That button is about these from now on. */
export function putter(el: HTMLElement, some: Letter[]) {
  const [icon, says] = putsAs(some);
  if (el.getAttribute('aria-label') === says) return;
  el.setAttribute('aria-label', says);
  if (el.title) el.title = `${says}  E`;
  el.querySelector('svg')!.replaceWith(mark(icon));
}
/** Into the archive, or into another box. `shelf`: into which folder. */
export function archive(r: Row | null = list.cur, to: keyof typeof GOES = r?.letter ? puts(r.letter) : 'archive', shelf?: boxes.Shelf) {
  if (r?.kind === 'bundle' && to === 'archive') return sweep(r);
  if (!r?.letter || r.gone) return;
  const l = r.letter;
  if (to === 'trash' && l.box === 'trash') return void destroy([r]);
  const from = lies;
  const n = list.rows.indexOf(r);
  const before = l.shelf ?? (l.row.folderIds.length ? `f${boxes.folderOf(l)?.id}` : '');
  if (l.box === to && (to !== 'folder' || before === shelf?.key)) return;
  const again = l.box === 'later' ? rises(l) : () => {};
  const { back, step } = boxes.move(l, to, shelf);
  const into: Place = to;
  const goal = middle(side.icon(into), 0.3);
  side.gape(into);
  // Whoever has thrown it to the left sees it go on to the left, and fall down there.
  const thrown = at.phone && r.dx.x < -40;
  leave(r, () => goal, thrown ? { bend: 58, feel: [13, 1], land: () => side.gulp(into) } : { bend: at.phone ? 40 : -34, land: () => side.gulp(into) });
  if (thrown) r.dx.go(-list.w - 40, [22, 1]);
  const next = leaves(r);
  // What was found stays, and says where it lies now.
  const tells = () => page.letter === l && open.to && page.restate();
  tells();
  count();
  did(`${to}${shelf?.key ?? ''}`, (n) => (to === 'folder' ? t('look.done.folder', { count: n, folder: shelf!.name }) : t(GOES[to], { count: n })), () => {
    back();
    again();
    side.gape(into), after(120, () => side.gulp(into));
    returns(r, n, from, goal, next);
    tells();
  }, undefined, step);
}
/** From the trash nothing comes back, so one is asked first. */
export async function destroy(rows: Row[]) {
  const some = rows.filter((r) => r.letter && !r.gone);
  if (!some.length || !(await mailStore.confirmDeleteForever(some.length, !ui.settings.conversationView))) return;
  void boxes.destroy(some.map((r) => r.letter!));
  for (const r of some) r.gone || leaves(r);
  count();
  toast.say('gone', () => (some.length > 1 ? t('mail.deletedCount', { count: some.length }) : t('mail.deletedForever')), false, 2600);
}
/** One doesn't want to hear of a conversation any more: what is still said in it goes past the inbox. */
export function mute(r: Row | null = list.cur) {
  if (!r?.letter || r.gone || r.letter.outbox) return;
  const l = r.letter;
  const on = !l.mute;
  const from = lies;
  const n = list.rows.indexOf(r);
  const was = l.box;
  const { back, step } = boxes.mute(l, on);
  const gone = on && (from === 'inbox' || (at.alone && was === 'inbox')) && l.box !== 'inbox';
  const goal = middle(side.icon('archive'), 0.3);
  if (gone) side.gape('archive'), leave(r, () => goal, { bend: -34, land: () => side.gulp('archive') });
  else r.fresh();
  const next = gone ? leaves(r) : null;
  count();
  did(on ? 'mute' : 'heard', (many) => (!on ? t('mail.unmuted') : many > 1 ? t('mail.mutedCount', { count: many }) : t('mail.muted')), () => {
    back();
    r.fresh();
    if (gone) returns(r, n, from, goal, next);
    count();
  }, undefined, gone ? step : undefined);
}
/** It becomes something to do, and keeps lying behind it. When it speaks of a day, it is for that day. */
export async function todo(r: Row | null = list.cur) {
  const l = r?.letter;
  if (!l || l.outbox || l.row.id < 0) return;
  const had = tasks.linked.get(l.row.threadId ?? l.row.id);
  const open = (id: number): [string, () => void] => [t('common.open'), () => ontask(id)];
  if (had) return toast.say('todo had', () => t('tasks.toast.alreadyAdded'), false, 3200, open(had.id));
  await tasks.init();
  const into = tasks.listFor(+l.to);
  if (!into) return void toasts.error(t('tasks.toast.noList'));
  if (r!.face?.isConnected) fly(face(l.who, 32), faceAt(r!), () => middle(side.icon('todo'), 0.3), { bend: -30, land: () => side.gulp('todo') });
  const day = Math.max(0, l.about?.day ?? 0);
  // Without the "Re:" and "Fwd:" (and their translations) that answers put in front.
  const title = l.row.subject.replace(/^((re|fwd?|aw|wg|tr|rv|enc|odp|ynt)\s*:\s*)+/i, '').trim() || t('common.noSubject');
  try {
    if (!l.messages) await boxes.read(l);
    const made = await api.tasks.create({ listId: into.id, title, dueDate: ymd(dateOf(day)), fromMessage: l.messages?.findLast((m) => !m.flags.draft)?.id ?? null });
    time.book.stale();
    count();
    did('todo', () => t('look.done.todo', { when: onDay(day) }), () => void api.tasks.remove(made.id).then(() => (time.book.stale(), count()), (e) => toasts.error(errorMessage(e))), { name: t('common.open'), does: () => (ontask(made.id), () => {}), says: '' });
  } catch (e) {
    toasts.error(errorMessage(e));
  }
}
/** Shows one of the things to do. */
export let ontask = (_: number) => {};
export const tasked = (f: typeof ontask) => (ontask = f);
/** Everything in a bundle at once. The small faces go one after the other. */
export function sweep(b: Row) {
  const inside = [...b.inside];
  if (!inside.length || b.gone) return;
  // Whoever puts these away has seen that nobody answered.
  if (b.key === 'waits') {
    const back = inside.map((l) => boxes.remind(l, null));
    if (open.to && !other && inside.includes(page.letter!)) shut();
    list.turn(() => rowsOf(lies), true);
    return did('waits', () => t('mail.followUpDone', { count: inside.length }), () => (back.forEach((f) => f()), list.turn(() => rowsOf(lies), true)));
  }
  const from = list.box(b);
  const goal = middle(side.icon('archive'), 0.3);
  side.gape('archive');
  inside.slice(0, 8).forEach((l, i) => after(i * 38, () => fly(face(l.who, 32), { x: from.x + 28 + ((i % 2) - 0.5) * 17, y: from.y + from.h / 2 + ((Math.floor(i / 2) % 2) - 0.5) * 17, s: 0.47 }, () => goal, { bend: -34, land: () => i === Math.min(7, inside.length - 1) && side.gulp('archive') })));
  const { n, back } = boxes.sweep(b.key as keyof typeof boxes.BUNDLES, inside, b.many);
  if (open.to && !other && inside.includes(page.letter!)) shut();
  list.turn(() => rowsOf(lies), true);
  count();
  did(`sweep ${b.key}`, () => t('look.done.archive', { count: n }), () => {
    back();
    list.turn(() => rowsOf(lies), true);
    count();
  });
}
/** Something that says how many wait has to say it anew. */
export const onquiet: (() => void)[] = [];
/** Nothing waits any more: of these, or of everything in the place one looks at. */
export async function quiet(all?: Letter[], of = kind(mailed)) {
  const back = all ? boxes.readThese(all) : await boxes.readAll(of);
  if (!back) return;
  renewed();
  if (boxes.sifts()) for (const f of onquiet) f();
  did('read', () => t('mail.markedReadCount', { count: back.n }), () => {
    back.back();
    renewed();
    if (boxes.sifts()) for (const f of onquiet) f();
  });
}
/** `at`: where it is right now, when somebody has it in the hand. */
export function later(r: Row | null, w: When, at_?: Spot, only: Letter | null = r?.letter ?? null) {
  if (!only || r?.gone) return;
  const l = only;
  const from = lies;
  const before = boxes.back.get(l);
  const id = `r${l.id}`;
  const note: Note = { id, day: w.day, from: w.min, to: w.min + 25, title: people[l.who].name, who: [l.who], rest: l };
  const seen = at.phone ? small.seen() : at.strip > 0;
  const words = (many: number) => (many > 1 ? t('look.done.later', { count: many }) : t(l.goes ? 'look.done.goes' : 'look.done.back', { when: when(w.day, w.min) }));
  time.book.haunt(null);
  time.it = null;
  // It lies there already, and only gets another hour.
  if (before && (from === 'later' || !r)) {
    const was = time.book.get(id);
    const says = (e: Note | null) => {
      if (e) time.book.put(e);
      else time.book.drop(id);
      if (at.place === 'later') list.turn(() => rows('later'));
      if (page.letter === l && open.to) page.restate(), about(l);
      else if (seen && e) time.show(e.day), time.see(e.from, e.to);
    };
    const { back } = boxes.rest(l, w);
    says(note);
    return did('later', words, () => (back(), says(was)));
  }
  if (!r) return;
  const n = list.rows.indexOf(r);
  time.book.onway.add(id);
  const { back, step } = boxes.rest(l, w);
  if (seen) time.show(w.day), time.see(w.min, w.min + 25);
  const goes = !seen && at.phone ? small.spot(w.day, w.min) : null;
  const goal = goes ? goes() : seen ? time.spot(w.day, w.min) : middle(side.icon('later'), 0.4);
  leave(r, goes ?? (() => goal), { feel: [14, 1], land: () => (time.book.onway.delete(id) && time.book.put(note), goes ? small.gulp() : seen || side.gulp('later')) }, at_);
  const next = leaves(r);
  count();
  if (open.to && list.cur && seen) after(700, () => page.letter && open.to && about(page.letter));
  did('later', words, () => {
    back();
    time.book.onway.delete(id);
    time.book.drop(id);
    // The calendar goes back to what one was looking at.
    if (seen) open.to && !other ? about(page.letter) : time.show(0);
    returns(r, n, from, goal, next);
  }, undefined, step);
}
/** Nobody needs to answer any more, or one is told again then. */
export function waits(r: Row | null, w: When | null) {
  const l = r?.letter ?? page.letter;
  if (!l) return;
  const again = () => {
    list.turn(() => rowsOf(lies), true);
    if (page.letter === l && open.to) page.restate();
    count();
  };
  const back = boxes.remind(l, w);
  again();
  did('waits', () => (w ? t('mail.followUpLater', { when: when(w.day, w.min) }) : t('mail.followUpDone', { count: 1 })), () => (back(), again()));
}
export function star(r: Row | null = list.cur) {
  if (!r?.letter) return;
  const l = r.letter;
  const on = !l.ear;
  r.star(on);
  if (page.letter === l) page.starred(on);
  if (on) side.gulp('starred');
  if (lies === 'starred' && !on) leaves(r), count();
}
export function unreadAgain(r: Row | null = list.cur) {
  if (!r?.letter) return;
  if (open.to) shut();
  r.read(!!r.letter.unread);
  count();
}
/** Somebody has written. The row comes with the next answer about the inbox; here it is told. */
export function comes(l: Letter) {
  side.gulp('inbox');
  stirs(l);
  for (const f of comers) f(l);
  wake();
}
/** The light that goes through everything when somebody writes. */
export function stirs(l: Letter) {
  side.lens.nod(l.to);
  if (l.row.category === 'people') wave(side.icon('inbox'), liningOf(l.to), ring.next, 0.8);
}
/** Opens somebody in the place of the people. */
export let whom = (_: Id) => {};
export const whoms = (f: typeof whom) => (whom = f);
export let onfolder = (_: HTMLElement) => {};
export const foldered = (f: typeof onfolder) => (onfolder = f);
const comers: ((l: Letter) => void)[] = [];
export const came = (f: (l: Letter) => void) => void comers.push(f);

/** Paints at once, also when nobody has asked for a picture yet. */
export { draw as film };
film.ends.push(() => at.W && (draw(), carded()?.along()));
side.onmail = () => go(mailed);
side.onplace = (p) => (p === 'folder' ? onfolder(side.ways.get('folder')!) : go(p));
page.putter = (l) => putter(page.bar.querySelector<HTMLElement>('.archive')!, [l]);
list.onover = (r) => r && putter(list.tools.querySelector<HTMLElement>('.archive')!, r.letter ? [r.letter] : []);
list.onopen = (r) => show(r, list.cur && r !== list.cur ? Math.sign(r.y - list.cur.y) : 0);
/** The same for a window of its own: whoever begins it says what lies in it (alone.ts). */
export function single() {
  at.alone = true;
  lies = 'alone';
  app.classList.add('alone');
  linings();
  liquid.theme();
  boxes.changed(renewed);
  size();
  time.wide(1, false, true);
  time.draw(0, 0, 300, at.H);
  time.sy.jump(clamp(((9.25 * time.hh) | 0) + 0.5, 0, time.max));
}
export function start(theme: () => void) {
  linings();
  liquid.theme();
  theme();
  boxes.changed(renewed);
  list.onend = () => (lies === 'find' || isMail(lies)) && void boxes.further(isMail(lies) ? kind(mailed) : 'find');
  side.lens.onpick = through;
  name.textContent = nameOf('inbox');
  list.fill(rows('inbox'));
  size();
  time.wide(Math.max(1, days()), false, true);
  side.go('inbox', true);
  count();
  side.lens.go(null, true);
  time.draw(0, 0, 300, at.H);
  time.sy.jump(clamp(((9.25 * time.hh) | 0) + 0.5, 0, time.max));
  boxes.renew();
  wake();
}
