// The letters. With nothing open a letter is one line; next to an open one it is three, and every word goes to its new
// place by itself. The list has no lines and no boxes: what one is at lies on the one white sheet of the window.
import { say } from '../kit/bed';
import { anew, h, tell } from '../kit/dom';
import { I } from '../kit/icons';
import { face } from '../kit/face';
import { sign } from '../kit/lens';
import { Flap } from '../kit/flap';
import type { Box } from '../kit/liquid';
import { after, calm } from '../kit/clock';
import { Spring, clamp, mix, smooth, type Feel } from '../kit/spring';
import { notched } from '../kit/wheel';
import { DAY3, accounts, beside, brief, dayName, form, monthOf, people, t, weekday, you, type Id, type Letter } from '../world';
import { formatCount } from '../../lib/i18n';
import type { Own } from '../kit/dom';
import { win } from '../kit/win';
import { BUNDLES, ahead, bundle, flag, looks, waiters } from './boxes';

/** How wide what the rows lie on is. */
let BED = 0;
let LINE = 48;
let SLIM = 80;
let rows = 0;
const LABEL = 38;
/** Where everything stands in a row with three lines: the face, the words, and how high it is. */
export const geo = { f: 32, fx: 12, fy: 13, x: 58, y: [11, 31, 50], right: 18, slim: [80, 58], bundle: 60, free: 58 };
/** On a phone one holds it nearer, and takes hold of it with a finger. */
const HAND: typeof geo = { f: 40, fx: 14, fy: 14, x: 66, y: [13, 35, 55], right: 16, slim: [88, 66], bundle: 68, free: 64 };
const DESK = { ...geo };
/** Where there is no room beside a letter the list folds down to the faces. */
export const faces = new Spring(0, [24, 0.92]);
const MORPH: Feel = [24, 0.9];
const ROOM: Feel = [27, 0.95];
const SHUTS: Feel = [34, 1];

export type Kind = 'letter' | 'bundle' | 'label' | 'add' | 'free' | 'task' | 'person' | 'set' | 'goes-to' | 'outside';
/** How a row looks that is no letter. */
export interface Look { face: HTMLElement; who: string; sub?: string; pre?: string; at?: HTMLElement | string; to?: Id; item?: unknown; cls?: string; /** It knows itself what happens when one opens it. */ opens?: (r: Row, way: number) => void; /** It lies in this place and in no other. */ only?: string; /** One doesn't want to see it any more. */ leaves?: () => void }
/** Who a letter is from, or who it goes to. */
export const named = (l: Letter) => {
  const all = [l.who, ...(l.also ?? [])].filter((x) => x !== 'you');
  const some = all.length ? beside(...all.slice(0, 4).map((x) => (all.length > 1 ? brief(x) : people[x].name))) : you.name;
  return l.mine ? t('look.list.to', { names: some }) : some;
};
/** What a word is made of. */
export const LETTER = /[\p{L}\p{N}]/u;
/** The same letter in every way it can be written, one for one, so that what was found can be marked. */
export const flat = (s: string) => s.replace(/[^\x20-\x7e]|[A-Z]/g, (c) => (c === 'ı' ? 'i' : (c.normalize('NFD')[0] ?? c).toLowerCase()));
/** What it begins with. It ends softly, and that belongs to the words: on what moves, it would be worked out in every picture. */
const first = (says: string) => h('span.pre', null, h('span', null, says));
/** What a row is made of, as soon as somebody sees it. */
interface Parts { el: HTMLElement; face?: HTMLElement; who?: HTMLElement; sub?: HTMLElement; pre?: HTMLElement; time?: HTMLElement; /** To which account it came. */ sign?: HTMLElement }
/** Has the app go on. */
let wakes = () => {};
export class Row {
  /** 0: one line, 1: three of them. */
  readonly k = new Spring(0, MORPH);
  /** 0: takes no room. */
  readonly there = new Spring(1, ROOM);
  /** Its face is in the hand, and there it begins whatever comes next. */
  held: { x: number; y: number; s: number } | null = null;
  /** How far it is pulled to the side. */
  readonly dx = new Spring(0, [30, 0.72]);
  /** Out of a bundle: its face comes from the small one in there. */
  readonly born = new Spring(1, [21, 0.78]);
  /** Whether it is one of several one has taken. */
  readonly pick = new Spring(0, [38, 0.8]);
  /** How far it still is from its place, when it has another one now. */
  readonly slide = new Spring(0, [19, 0.88]);
  from: (() => { x: number; y: number; s: number }) | null = null;
  parent: Row | null = null;
  y = 0;
  gone = false;
  opened = false;
  private subW = 0;
  private whoW = 0;
  /** What it is about, if it is no letter. */
  readonly item?: unknown;
  /** Its first words have as much room as they need. */
  private readonly free: boolean = false;
  private fits = '';
  /** How much room the time needs, where it says more than an hour. */
  private timeW = 0;
  private quiet = false;
  shown = false;
  /** It has words, it isn't only the name of a day. */
  readonly words: boolean;
  /** Its elements. There are thousands of rows, and one sees twenty. */
  private made: Parts | null = null;
  /** Its words are measured. */
  private known = false;
  /** What a letter looked like when it was written down here. */
  private drawn = '';
  /** What one looks for in it, and what it says there. */
  private looked: { words: string[]; text: string } | null = null;
  constructor(
    readonly kind: Kind,
    readonly key: string,
    readonly letter?: Letter,
    public name = '',
    readonly inside: Letter[] = [],
    private own?: HTMLElement,
    public tall = LABEL,
    public look?: Look,
    private short_ = '',
    /** How many there are in a bundle: it only knows the last ones. */
    public many = inside.length,
  ) {
    this.words = kind !== 'label' && kind !== 'free';
    this.item = look?.item;
    this.free = !!look && kind !== 'person';
  }
  private get parts() {
    if (!this.made) {
      this.made = this.make();
      if (this.looked) this.lights();
    }
    return this.made;
  }
  get el() { return this.parts.el; }
  get face() { return this.parts.face; }
  get who() { return this.parts.who; }
  get sub() { return this.parts.sub; }
  get pre() { return this.parts.pre; }
  get time() { return this.parts.time; }
  get sign() { return this.parts.sign; }
  /** Whether it is in the page. */
  get here() { return !!this.made?.el.isConnected; }
  /** Nobody sees it: it leaves the page. What it is made of stays for a while. */
  hide() {
    if (!this.made) return;
    this.made.el.remove();
    this.shown = false;
  }
  private make(): Parts {
    const { kind, own, look, letter: l } = this;
    if (!this.words) return { el: h(`div.label${own ? (own.matches('.add') ? '.free.of-add' : '.free') : ''}`, { 'data-short': this.short_ || (this.name.length < 3 ? this.name : '') }, own ?? h('span', null, this.name)) };
    const frame = (p: Omit<Parts, 'el'>, cls = ''): Parts => ({ ...p, el: h(`div.row.${kind}${cls}`, { id: `row${++rows}`, role: 'option', 'data-key': this.key }, p.face, p.sign, p.who, p.sub, p.pre, p.time) });
    if (look) return frame({ face: look.face, who: h('b.who', null, h('span', null, look.who)), sub: h('span.sub', null, look.sub ?? ''), pre: first(look.pre ?? ''), time: h('span.at', null, look.at ?? ''), sign: look.to ? sign(look.to) : undefined }, look.cls);
    if (l) {
      this.drawn = looks(l);
      return frame({ face: face(l.who, 32), who: h('b.who', null, this.names(l)), sub: h('span.sub', null, l.subject), pre: first(l.first), time: h('span.at', null, this.signs(l)), sign: l.who !== 'us' && accounts.length > 1 ? sign(l.to) : undefined }, `${l.unread ? '.unread' : ''}${l.ear ? '.starred' : ''}`);
    }
    const { inside } = this;
    return frame({
      face: kind === 'add' ? h('span.face.plus', { style: { '--s': '32px' }, html: I.plus }) : h('span.bunch', null, inside.slice(0, 4).map((x) => face(x.who, 15))),
      who: h('b.who', null, h('span', null, this.name), kind === 'add' ? null : h('em', null, formatCount(this.many))),
      sub: h('span.sub', null, this.inner()),
      pre: first(''),
      time: h('span.at', null, kind === 'add' ? h('kbd', null, t('keys.enter')) : h('i.has.turn', { html: I.down })),
    });
  }
  /** Who has written here, or who it goes to. Who else got it is in the letter. */
  private names(l: Letter) {
    return [h('span', null, named(l)), l.many > 1 ? h('em', null, l.many) : null, h('i.st', { html: I.starred })];
  }
  private inner = () => beside(...[...new Set(this.inside.map((x) => people[x.who].name))].slice(0, 8));
  /** The letter says something else than it did: that is written anew, and nothing else is touched. */
  fresh() {
    const { letter: l, made } = this;
    if (!l || !made || this.drawn === looks(l)) return;
    this.drawn = looks(l);
    const f = face(l.who, 32);
    // One of several that are taken stays taken.
    const taken = made.face!.querySelector('.checked');
    if (taken) f.classList.add('turned');
    if (made.face!.className !== f.className || made.face!.textContent !== f.textContent || made.face!.style.getPropertyValue('--who') !== f.style.getPropertyValue('--who')) {
      f.style.transform = made.face!.style.transform;
      if (taken) f.append(taken);
      made.face!.replaceWith(f);
      made.face = f;
    }
    anew(made.who!, this.names(l).filter(Boolean) as HTMLElement[]);
    tell(made.sub!, l.subject);
    tell(made.pre!.firstElementChild!, l.first);
    anew(made.time!, this.signs(l).filter(Boolean) as (HTMLElement | string)[]);
    made.el.classList.toggle('unread', !!l.unread);
    made.el.classList.toggle('starred', !!l.ear);
    if (this.looked) this.lights();
    this.known = false;
    this.fits = '';
  }
  /** On a phone the first line of something to do is for its words. What there is to see about it lies below them. */
  private get low() {
    return geo.f > 32 && this.kind === 'task';
  }
  /** In a hand a row is only as high as what it says. */
  private get lines() {
    if (geo.f < 33) return 3;
    const { look, letter: l } = this;
    if (this.low) return look!.sub || (look!.at as HTMLElement | undefined)?.textContent || (look!.at as HTMLElement | undefined)?.childElementCount ? 2 : 1;
    if (this.free) return look!.sub ? 2 : 1;
    return this.kind === 'bundle' || SLIM < geo.slim[0] || !(l ? l.first : look?.pre) ? 2 : 3;
  }
  get full() {
    return !this.words ? this.tall : this.at(this.k.x);
  }
  /** How high it is with one line (0) and with three (1). */
  at = (k: number, f = faces.x) => mix(LINE, mix(this.kind === 'bundle' ? Math.min(geo.bundle, SLIM) : this.lines < 2 ? 54 : this.free ? geo.free : this.lines < 3 ? Math.min(geo.bundle, SLIM) : SLIM, Math.max(46, LINE), f), k);
  read(yes = true) {
    const l = this.letter;
    if (!l || !!l.unread === !yes) return;
    flag(l, { unread: !yes });
    this.fresh();
  }
  star(on: boolean) {
    if (this.letter) flag(this.letter, { ear: on }), (this.drawn = looks(this.letter));
    this.el.classList.toggle('starred', on);
    if (on && !calm()) this.who?.querySelector('.st')?.animate([{ transform: 'scale(0) rotate(-70deg)' }, { transform: 'scale(1.35) rotate(8deg)', offset: 0.55 }, { transform: 'none' }], { duration: 380, easing: 'cubic-bezier(.2,.8,.3,1)' });
  }
  /** It has just come: its colour falls in from above, and the words run out of it. */
  falls(wait = 0) {
    this.born.jump(0);
    this.from = () => ({ x: 12, y: this.y - 74, s: 0.8 });
    // By then nothing else may be moving any more.
    after(wait, () => (this.born.go(1, [17, 0.62]), wakes()));
  }
  /** What is in the bundle now. */
  holds(inside: Letter[], many = inside.length) {
    if (many === this.many && inside.length === this.inside.length && inside.every((l, i) => l === this.inside[i])) return;
    this.inside.splice(0, this.inside.length, ...inside);
    this.many = many;
    if (!this.made) return;
    this.face!.replaceChildren(...inside.slice(0, 4).map((x) => face(x.who, 15)));
    tell(this.who!.querySelector('em')!, formatCount(many));
    tell(this.sub!, this.inner());
    this.known = false;
    this.fits = '';
  }
  /** It lies here for another hour now. */
  hour(name: string) {
    this.name = name;
    if (!this.made) return;
    this.time!.lastChild!.textContent = name;
    this.measure();
    if (!calm() && faces.x < 0.5) this.time!.animate([{ opacity: 0 }, { opacity: 1 }], 260);
  }
  /** What it says, for the one that isn't there yet. */
  tell(name: string, sub: string, pre: string, look: HTMLElement) {
    this.who!.firstElementChild!.textContent = name;
    this.sub!.textContent = sub;
    this.pre!.firstElementChild!.textContent = pre;
    this.face!.replaceChildren(look);
    this.measure();
  }
  /** Marks what one looks for. If it is further down in the letter, that place is shown instead of the beginning. */
  mark(words: string[], text = '') {
    const was = this.looked;
    if (!was && !words.length) return;
    if (was && was.text === text && was.words.join(' ') === words.join(' ')) return;
    this.looked = { words, text };
    if (!this.made) return;
    this.lights();
    this.measure();
  }
  private lights() {
    const { letter: l, made } = this;
    if (!l || !made) return;
    const { words, text } = this.looked!;
    const cut = (el: HTMLElement, s: string) => {
      const f = flat(s);
      const at: [number, number][] = [];
      for (const w of words) for (let i = f.indexOf(w); i >= 0; i = f.indexOf(w, i + w.length)) if (!i || !LETTER.test(f[i - 1])) at.push([i, i + w.length]);
      at.sort((a, b) => a[0] - b[0]);
      const out: (string | HTMLElement)[] = [];
      let p = 0;
      for (const [a, b] of at) {
        if (a < p) continue;
        out.push(s.slice(p, a), h('mark', null, s.slice(a, b)));
        p = b;
      }
      out.push(s.slice(p));
      el.replaceChildren(...out);
    };
    const who = made.who!.firstElementChild as HTMLElement;
    cut(who, who.textContent!);
    cut(made.sub!, l.subject);
    cut(made.pre!.firstElementChild as HTMLElement, text || l.first);
  }
  /** How wide its words are. That is asked when it is in the page, for all that have come into it together. */
  measure() {
    this.known = false;
    this.fits = '';
  }
  get asks() { return this.words && !this.known; }
  /** So that it can be measured: as wide as it wants to be. */
  loose() {
    if (this.sub) this.sub.style.width = this.who!.style.width = '';
  }
  weigh() {
    if (!this.sub) return;
    this.known = true;
    if (this.free) this.whoW = Math.ceil(this.who!.getBoundingClientRect().width) + 1;
    this.subW = Math.ceil(this.sub.getBoundingClientRect().width) + 1;
    this.timeW = Math.ceil(this.time!.getBoundingClientRect().width);
    this.fits = '';
  }
  step(dt: number) {
    let live = false;
    for (const s of [this.k, this.there, this.dx, this.born, this.pick, this.slide]) {
      s.step(dt);
      if (!s.still(s === this.dx || s === this.slide ? 0.05 : 0.0008)) live = true;
    }
    return live;
  }
  put(y: number, w: number, seen: boolean) {
    if (seen !== this.shown && this.made) this.el.style.visibility = (this.shown = seen) ? 'inherit' : 'hidden';
    if (!seen || !this.made) return;
    const a = clamp(this.there.x);
    this.el.style.transform = `translate3d(${this.dx.x.toFixed(2)}px,${y.toFixed(2)}px,0)`;
    this.el.style.opacity = a < 0.999 ? String(clamp(a * 1.7 - 0.7)) : '';
    // Whoever listens to the page is told where a row is by its box. It has its last height at once, and so is not laid
    // out anew on the way there.
    if (this.words) say(this.el, 'height', `${this.at(this.k.to).toFixed(0)}px`);
    // What has something of its own in it needs to know how wide it is.
    if (!this.words) return void (this.own && say(this.el, 'width', `${w.toFixed(1)}px`));
    const k = this.k.x;
    const born = this.born.x;
    // As soon as the list gets too narrow for words they are gone, whatever the row itself is doing.
    const f = faces.x * Math.max(clamp(k), smooth(300, 150, w));
    const id = `${k.toFixed(4)} ${w.toFixed(1)} ${born.toFixed(3)} ${f.toFixed(3)} ${BED}`;
    if (id === this.fits) return;
    this.fits = id;
    const at = (el: HTMLElement, x: number, y: number, wide: number) => {
      el.style.transform = `translate3d(${x.toFixed(2)}px,${y.toFixed(2)}px,0)`;
      el.style.width = `${Math.max(0, wide).toFixed(1)}px`;
    };
    const name = this.free ? Math.min(this.whoW + 26, (w - 150) * 0.72) : w > 760 ? 190 : w > 600 ? 158 : 138;
    const x1 = 56 + name;
    const room = Math.max(0, w - x1 - Math.max(form.h12 ? 116 : 92, this.timeW + 30));
    const sub = Math.min(this.subW, room);
    // First every word drops into its own line, then it goes to the left: so they never run into each other.
    const down = smooth(0, 0.42, k) + (k > 1 ? k - 1 : 0);
    const left = smooth(0.2, 1, k);
    // On a phone two lines stand in the middle of their row, and a ring stands beside its first line.
    const hand = geo.f > 32;
    const few = hand && this.lines < 3;
    const drop = few ? (this.full - (this.lines - 1) * (geo.y[1] - geo.y[0]) - 20.5) / 2 - geo.y[0] : !hand && this.free && !this.look!.sub ? (geo.free - 20) / 2 - geo.y[0] : 0;
    const fy = mix((LINE - 32) / 2, mix(few ? (this.kind === 'task' ? geo.y[0] + drop - 9.5 : (this.full - geo.f) / 2) : geo.fy, (Math.max(46, LINE) - 32) / 2, faces.x), k);
    const ly = (LINE - 20) / 2;
    this.pre!.style.visibility = SLIM < 70 && k > 0.3 ? 'hidden' : '';
    const [fx, sx] = [geo.fx, geo.fx + geo.f - 12];
    if (this.from && born < 0.999) {
      const f = this.from();
      this.face!.style.transform = `translate3d(${mix(f.x, fx, born).toFixed(2)}px,${mix(f.y - y, fy, born).toFixed(2)}px,0) scale(${mix(f.s, 1, clamp(born)).toFixed(3)})`;
      // What hasn't started yet can't be seen yet.
      this.face!.style.opacity = String(smooth(0, 0.14, born));
      if (this.sign) this.sign.style.opacity = String(smooth(0.6, 1, born));
      if (this.sign) this.sign.style.transform = `translate3d(${(mix(f.x, fx, born) + sx - fx).toFixed(2)}px,${(mix(f.y - y, fy, born) + geo.f - 12).toFixed(2)}px,0)`;
      for (const e of [this.who!, this.sub!, this.pre!, this.time!]) e.style.opacity = String(smooth(0.35, 0.95, born));
    } else {
      this.face!.style.transform = `translate3d(${fx}px,${fy.toFixed(2)}px,0)`;
      if (this.sign) this.sign.style.transform = `translate3d(${sx}px,${(fy + geo.f - 12).toFixed(2)}px,0)`;
      if (this.from) for (const e of [this.face!, this.who!, this.sub!, this.pre!, this.time!, ...(this.sign ? [this.sign] : [])]) e.style.opacity = '';
    }
    if (f > 0 || this.quiet) for (const e of [this.who!, this.sub!, this.pre!, this.time!]) e.style.opacity = (this.quiet = f > 0) ? String(1 - smooth(0, 0.4, f)) : '';
    const wide = w - geo.x - geo.right;
    at(this.who!, mix(56, geo.x, k), mix(ly, geo.y[0] + drop, down), mix(name - 14, w - geo.x - (this.low ? 14 : hand ? Math.max(70, this.timeW + 26) : Math.max(this.free ? 40 : 64, this.timeW + 22)), k));
    at(this.sub!, mix(x1, geo.x, left), mix(ly, geo.y[1] + drop, down), mix(sub, Math.min(this.subW, this.low ? wide - this.timeW - 12 : wide), left));
    at(this.pre!, mix(x1 + sub + 10, geo.x, left), mix(ly, geo.y[2], down), mix(Math.max(0, room - sub - 10), wide, left));
    const [tx, ty] = this.low ? [geo.x + (this.look!.sub ? Math.min(this.subW, wide - this.timeW - 12) + 12 : 0) + this.timeW + 14 - BED, 1] : [w - BED, 0];
    this.time!.style.transform = `translate3d(${tx.toFixed(2)}px,${mix(ly, geo.y[ty] + drop, k).toFixed(2)}px,0)`;
  }
  /** What there is to see about it at one glance, and when it came. */
  private signs(l: Letter) {
    const x = this.name && l.until ? [l.goes ? I.send : I.later, l.goes ? t('look.list.goes') : t('look.list.back')] : l.invite ? [I.days, t('invite.invitation')] : l.clip ? [I.clip, t('search.hasAttachment')] : null;
    return [l.high ? h('i.has.weighs', { title: t('importance.high') }, '!') : null, l.mute ? h('i.has', { html: I.mute, title: t('look.list.muted') }) : null, x ? h('i.has', { html: x[0] as Own, title: x[1] }) : null, this.name || l.at];
  }
  /** Something about it is different now. */
  say(look: Partial<Look>) {
    if (this.look) Object.assign(this.look, look);
    if (!this.made) return;
    if (look.who !== undefined) tell(this.who!.firstElementChild!, look.who);
    if (look.sub !== undefined) tell(this.sub!, look.sub);
    if (look.pre !== undefined) tell(this.pre!.firstElementChild!, look.pre);
    if (this.letter) anew(this.time!, this.signs(this.letter).filter(Boolean) as (HTMLElement | string)[]);
    else if (look.at !== undefined) this.time!.replaceChildren(look.at);
    this.measure();
  }
}

export class List {
  /** The rows lie on it. It is as wide as the window, however narrow the list gets. */
  private readonly bed = h('div.bed', { role: 'presentation' });
  readonly el = h('div.list', { role: 'listbox', tabIndex: 0, 'aria-multiselectable': 'true', 'aria-labelledby': 'place' }, this.bed);
  readonly tools = h('div.tools');
  readonly flap = new Flap();
  readonly sy = new Spring(0, [30, 1]);
  rows: Row[] = [];
  /** What the white sheet lies on. */
  cur: Row | null = null;
  over: Row | null = null;
  open = false;
  /** There is no room for a letter in one line. */
  private tight = false;
  get small() {
    return this.open || this.tight;
  }
  /** Somebody pulls at a row. */
  busy = false;
  x = 0;
  y = 0;
  w = 0;
  view = 0;
  total = 0;
  /** While it changes shape, this one stays where it is on the screen. */
  private hold: { row: Row; at: number; to?: number; from?: number } | null = null;
  private px = -1;
  private py = -1;
  /** What one has pressed, and at which height. */
  private down: { row: Row; y: number } | null = null;
  /** Whoever works with the keys doesn't mean what the pointer happens to lie on. */
  private keys = false;
  onopen = (_: Row) => {};
  /** The pointer is over that one now. */
  onover = (_: Row | null) => {};
  onact = (_: string, __: Row, ___: HTMLElement) => {};

  constructor(readonly wake: () => void) {
    wakes = wake;
    for (const [id, name, key, icon] of [['archive', t('threadList.archive'), 'E', I.archive], ['trash', t('common.delete'), '#', I.trash], ['later', t('look.later'), 'H', I.later], ['star', t('threadList.star'), 'S', I.star]] as const)
      this.tools.append(h(`button.icon.${id}`, { type: 'button', tabIndex: -1, title: `${name}  ${key}`, 'aria-label': name, html: icon, onclick: (e: Event) => (e.stopPropagation(), this.over && this.onact(id, this.over, e.currentTarget as HTMLElement)) }));
    this.el.append(this.tools);
    // Tab leads here: then one is at the first one of them.
    this.el.addEventListener('focus', () => this.cur || !this.el.matches(':focus-visible') || this.move(1));
    this.el.addEventListener('focusin', (e) => {
      const el = e.target as HTMLElement;
      const r = el !== this.el && el.matches(':focus-visible') ? this.rows.find((r) => r.here && r.el.contains(el)) : null;
      if (r) this.reveal(r);
    });
    this.el.addEventListener('wheel', (e) => this.wheel(e), { passive: false });
    this.el.addEventListener('pointermove', (e) => this.fingers || ((this.keys = false), (this.px = e.clientX), (this.py = e.clientY), this.point()));
    addEventListener('keydown', (e) => !/^(Shift|Control|Alt|Meta)$/.test(e.key) && !this.keys && ((this.keys = true), this.point()), true);
    this.el.addEventListener('pointerleave', () => ((this.px = -1), this.point()));
    this.el.addEventListener('pointerdown', (e) => {
      const row = this.find(e.clientY);
      this.down = row && { row, y: e.clientY };
    });
    this.el.addEventListener('click', (e) => {
      const { down } = this;
      this.down = null;
      if ((e.target as Element).closest('.tools, .tick, input') || this.busy || e.shiftKey || e.ctrlKey || e.metaKey) return;
      this.py = e.clientY;
      // A letter can come in above it before one has let go. One means the one that lay there.
      const r = down && !down.row.gone && Math.abs(down.y - e.clientY) < 6 ? down.row : this.find();
      if (r) this.onopen(r);
    });
  }

  /** Letters by their days, and what machines write in two bundles below today's. */
  /** Whether what machines write comes in bundles. */
  static bundles = true;
  /** More rows at once, with less in each of them. */
  static dense(yes: boolean, list?: List) {
    List.tightly = yes;
    LINE = yes ? 38 : 48;
    SLIM = geo.slim[yes ? 1 : 0];
    if (list) for (const r of list.rows) r.measure();
    list?.wake();
  }
  private static tightly = false;
  /** With a finger: always three lines, nothing below a pointer, and one can pull it beyond its ends. */
  hand(yes: boolean) {
    if (this.fingers === yes) return;
    this.fingers = yes;
    Object.assign(geo, yes ? HAND : DESK);
    List.dense(List.tightly, this);
    this.px = -1;
    if (yes) this.tight = true;
    for (const r of this.rows) r.k.jump(this.small ? 1 : 0), r.measure();
  }
  fingers = false;
  /** While one letter is open in it, everything above it stands so much higher, and everything below so much lower. */
  part: { row: Row; up: number; down: number; slow: number; /** What lies on that side is below something else right now. */ hides?: number; /** So much of the row itself is there again. */ shows?: number } | null = null;
  /** How much of it is below something else at the bottom, so that one can pull the last one up from there. */
  under = 0;
  /** The rows that are here already: the same thing keeps its row. */
  private static had: Map<string, Row> | null = null;
  /** The row that is there already for this, or a new one. */
  static same = (key: string, make: () => Row): Row => List.had?.get(key) ?? make();
  static row(l: Letter, name = '') {
    const old = List.had?.get(l.id);
    if (!old || old.letter !== l) return new Row('letter', l.id, l, name);
    if (old.name !== name) old.hour(name);
    old.fresh();
    return old;
  }
  /** The last days each have a name. What is older lies together by its month. */
  static group = (day: number) => (day > -7 ? `d${Math.min(day, 0)}` : `m${monthOf(day)}`);
  static label(day: number) {
    const key = List.group(day);
    const name = day > -7 ? dayName(Math.min(day, 0)) : monthOf(day);
    return List.had?.get(key) ?? new Row('label', key, undefined, name, [], undefined, LABEL, undefined, day > -7 ? DAY3[weekday(Math.min(day, 0))] : name.slice(0, 3));
  }
  /** Without a connection: below it is only what lies here, not everything there is. */
  static device = () => List.same('on-device', () => new Row('label', 'on-device', undefined, t('look.find.onDevice')));
  /** `up`: the oldest is first. */
  static rows(letters: Letter[], bundles = true, up = false): Row[] {
    const shown = bundles;
    bundles &&= List.bundles;
    const out: Row[] = [];
    const add = (id: keyof typeof BUNDLES, name: string) => {
      const { letters: inside, total } = bundle(id);
      if (!inside.length) return;
      const old = List.had?.get(id);
      if (old) old.holds(inside, total), out.push(old);
      else out.push(new Row('bundle', id, undefined, name, [...inside], undefined, undefined, undefined, '', total));
    };
    const all = () => (add('news', t('threadList.tabNewsletters')), add('notices', t('threadList.tabNotifications')));
    // Above everything else: nobody has answered these, and that is what one wanted to know.
    const quiet = shown ? waiters() : [];
    if (quiet.length) {
      const old = List.had?.get('waits');
      if (old) old.holds(quiet), out.push(old);
      else out.push(new Row('bundle', 'waits', undefined, t('mailbox.followUp'), quiet));
    }
    let group = 'd0';
    let added = !bundles;
    for (const l of letters) {
      const g = List.group(l.day);
      if (g !== group || (up && !out.length)) {
        if (g !== 'd0' && !added) all(), (added = true);
        if (g !== 'd0' || up) out.push(List.label(l.day));
        group = g;
      }
      out.push(List.row(l));
    }
    if (!added) all();
    return out;
  }
  /** Another place: what was there goes one way, what comes follows it. */
  fill(rows: Row[], way = 0) {
    const old = this.rows;
    for (const r of old) {
      if (!r.here) continue;
      const { el } = r;
      if (!way || calm() || !r.shown) {
        el.remove();
        continue;
      }
      const goes = el.animate([{ translate: '0 0', opacity: 1 }, { translate: `0 ${-way * 26}px`, opacity: 0 }], { duration: 110, easing: 'cubic-bezier(.4,0,.8,.5)', fill: 'forwards' });
      // It may be the same one that lies there again as soon as one is back.
      goes.onfinish = () => (this.rows.includes(r) || el.remove(), goes.cancel());
    }
    this.rows = rows;
    this.over = null;
    // What one was at is in another place.
    if (this.cur && !rows.includes(this.cur)) this.leave();
    this.tools.classList.remove('on');
    for (const r of rows) r.k.jump(this.small ? 1 : 0), r.measure();
    this.sy.jump(0);
    this.hold = null;
    if (way && !calm()) rows.slice(0, 26).forEach((r, i) => r.el.animate([{ translate: `0 ${way * (18 + i * 2.5)}px`, opacity: 0 }, { translate: '0 0', opacity: 1 }], { duration: 300, delay: 26 + i * 7, easing: 'cubic-bezier(.16,.95,.25,1)', fill: 'backwards' }));
    this.wake();
  }
  get letters() {
    return this.rows.filter((r) => r.words && !r.gone);
  }
  find(y = this.py): Row | null {
    const at = y - this.y + this.sy.x;
    if (y < this.y || y > this.y + this.view) return null;
    return this.rows.find((r) => r.words && !r.gone && at >= r.y && at < r.y + r.full * r.there.x) ?? null;
  }
  /** Where a row is in the window. */
  box = (r: Row): Box => ({ x: this.x + Math.max(0, r.dx.x), y: this.y + r.y - this.sy.x, w: this.w - Math.abs(r.dx.x), h: r.full * clamp(r.there.x, 0.02, 1.2), r: 11 });
  /** Where the pointer is, also when the list moves below it. */
  point() {
    if (this.busy) return;
    const r = this.px < 0 || this.keys ? null : this.find();
    if (r === this.over) return;
    this.over?.el.classList.remove('over');
    this.over = r;
    r?.el.classList.add('over');
    this.onover(r);
    this.tools.classList.toggle('on', !!r && (r.kind === 'letter' || r.kind === 'bundle'));
    this.nears(r);
    // Of a bundle one can only put away all of it.
    this.tools.classList.toggle('one', r?.kind === 'bundle');
    if (!this.open && !this.keys) r ? this.take(r) : this.leave();
    this.wake();
  }
  /** Puts the white sheet onto a row. */
  take(r: Row, now = false) {
    if (r === this.cur && this.flap.on.to) return;
    this.flap.go(() => this.box(r), now);
    this.cur?.el.classList.remove('cur');
    this.cur = r;
    r.el.classList.add('cur');
    this.el.setAttribute('aria-activedescendant', r.el.id);
    this.wake();
  }
  /** What one was at has gone. The sheet lies on what is below the pointer now, or on the next one. */
  moves(next: Row | null) {
    if (!this.cur?.gone) return;
    if (this.open) return;
    if (!this.keys && this.px >= 0) (this.over = null), this.point(), this.over || this.leave();
    else next && !next.gone && next.words ? this.take(next) : this.leave();
  }
  leave() {
    this.flap.shut();
    this.cur?.el.classList.remove('cur');
    this.el.removeAttribute('aria-activedescendant');
    this.wake();
  }
  next(r: Row, by = 1): Row | null {
    const all = this.letters.filter((x) => x === r || x.kind === 'letter');
    const i = all.indexOf(r);
    return all[i + by] ?? all[i - by] ?? null;
  }
  move(by: number): Row | null {
    const all = this.letters;
    const i = this.cur && !this.cur.gone ? all.indexOf(this.cur) : -1;
    const r = all[clamp(i < 0 ? (by > 0 ? 0 : all.length - 1) : i + by, 0, all.length - 1)] ?? null;
    if (r) this.take(r), this.reveal(r), this.nears(r);
    // Whoever hears the page instead of seeing it is told what they are at.
    // Whoever goes on with the keys after pressing on a place is in the list from now on.
    const at = document.activeElement;
    if (r && (at === document.body || at?.matches('.side *, .head :is(button, .title)'))) this.el.focus({ preventScroll: true });
    return r;
  }
  private nearing = 0;
  /** Whoever stays on a row for a moment may open it: what is in it comes meanwhile. */
  private nears(r: Row | null) {
    clearTimeout(this.nearing);
    if (r?.letter) this.nearing = window.setTimeout(() => ahead([r.letter]), 90);
  }
  reveal(r: Row) {
    const pad = Math.min(84, this.view / 5);
    const to = clamp(this.sy.to, r.y + r.full + pad - this.view, r.y - pad);
    this.sy.go(clamp(to, 0, this.max), [26, 1]);
    this.wake();
  }
  get max() {
    return Math.max(0, this.total + 20 + this.under - this.view);
  }
  /** Sideways it pulls at the row, see pull.ts. */
  onside = (_: WheelEvent) => false;
  private wheel(e: WheelEvent) {
    e.preventDefault();
    if (this.onside(e)) return;
    const by = e.deltaMode === 1 ? e.deltaY * 34 : e.deltaY;
    const to = clamp(this.sy.to + by, 0, this.max);
    if (notched(e)) this.sy.go(to, [27, 1]);
    else this.sy.jump(to);
    this.wake();
  }
  /** Where the row will stand when everything has its new height: so that no half of another one is left at the top. */
  private rest(row: Row, open: boolean) {
    const k = open ? 1 : 0;
    let y = 4;
    let own = 0;
    const tops: number[] = [0];
    for (const r of this.rows) {
      if (r === row) own = y;
      if (r.there.to > 0.5) tops.push(y - 4);
      y += (r.words ? r.at(k, faces.to) : r.full) * r.there.to;
    }
    // What was opened from somewhere else may lie beyond the edge: then it comes into sight.
    const at = clamp(row.y - this.sy.x, 4, Math.max(4, this.view - (row.words ? row.at(k, faces.to) : row.full) - 40));
    const top = clamp(own - at, 0, Math.max(0, y + 20 - this.view));
    const near = tops.reduce((a, b) => (Math.abs(b - top) < Math.abs(a - top) ? b : a), 0);
    return { to: own - near, from: row.k.x };
  }
  /** Three lines instead of one, also when nothing is open. */
  narrow(yes: boolean) {
    if (yes === this.tight) return;
    this.tight = yes;
    if (this.open) return;
    const r = this.find(this.y + 40);
    if (r) this.hold = { row: r, at: r.y - this.sy.x };
    for (const x of this.rows) x.k.go(yes ? 1 : 0);
    this.wake();
  }
  /** Down to the faces, and back. */
  thin(yes: boolean) {
    if (faces.to === +yes) return;
    if (calm()) return void faces.jump(+yes);
    faces.go(+yes);
    if (this.open && this.cur) this.hold = { row: this.cur, at: this.cur.y - this.sy.x, ...this.rest(this.cur, true) };
    this.wake();
  }
  /** One line or three. It begins at the row that was touched and goes on from there. */
  slim(yes: boolean, from: Row | null = this.cur) {
    this.open = yes;
    if (this.fingers) return this.wake();
    const i = from ? this.rows.indexOf(from) : 0;
    // One that has only just come doesn't know yet where it lies.
    this.places();
    if (from) this.hold = { row: from, at: from.y - this.sy.x, ...this.rest(from, this.small) };
    this.rows.forEach((r, n) => {
      const wait = Math.min(110, Math.abs(n - i) * 9);
      if (wait && !calm()) after(wait, () => (r.k.go(this.small ? 1 : 0), this.wake()));
      else r.k.go(this.small ? 1 : 0);
    });
    this.wake();
  }
  /** It stands where it stood: with all of its rows, as high as they were then. None of them is on its way. */
  stand(y: number) {
    for (const r of this.rows) r.k.jump(this.small ? 1 : 0), r.gone || r.there.jump(1);
    this.hold = null;
    this.places();
    this.sy.jump(clamp(y, 0, this.max));
    this.wake();
  }
  /** The faces of a bundle go to their own rows, and back. */
  fan(b: Row) {
    b.opened = !b.opened;
    b.el.classList.toggle('opened', b.opened);
    const i = this.rows.indexOf(b);
    if (b.opened) {
      const made = b.inside.map((l, n) => {
        const r = new Row('letter', l.id, l);
        const m = Math.min(n, 3);
        r.parent = b;
        r.k.jump(b.k.to);
        r.there.jump(0);
        r.born.jump(0);
        const [gap, off, s] = geo.f > 32 ? [21, 11, 18 / 40] : [17, 8.5, 15 / 32];
        r.from = () => ({ x: geo.fx + (m % 2) * gap - off, y: b.y - this.sy.x + mix((LINE - 32) / 2, geo.f > 32 ? (b.full - geo.f) / 2 : 13, b.k.x) + Math.floor(m / 2) * gap - off, s });
        after(n * 24, () => (r.there.go(1), r.born.go(1), this.wake()));
        return r;
      });
      this.rows.splice(i + 1, 0, ...made);
    } else {
      const own = this.rows.filter((r) => r.parent === b && !r.gone);
      own.forEach((r) => (r.there.go(0, SHUTS), r.born.go(0, [30, 1]), (r.gone = true)));
    }
    this.wake();
  }
  /** Something is coming in on top: whoever is reading further down stays where they are. */
  keep() {
    if (this.sy.x < 30) return;
    const r = this.open && this.cur && !this.cur.gone ? this.cur : this.find(this.y + 40);
    if (r) this.hold = { row: r, at: r.y - this.sy.x };
  }
  /** Takes a row away: the others close the gap. */
  drop(r: Row) {
    r.gone = true;
    r.there.go(0, SHUTS);
    if (r.here) r.el.classList.remove('over');
    if (this.over === r) (this.over = null), this.tools.classList.remove('on');
    this.tidy();
    this.wake();
  }
  /** The same place, but something else is in it: what stays closes up, what goes shuts, and what comes opens where it
      belongs. `keep`: whoever is reading further down stays where they are. */
  turn(what: () => Row[], keep = false) {
    // The one that is open has its row, also when it wasn't in here for a moment.
    const had = new Map([...this.rows.filter((r) => r === this.cur), ...this.rows.filter((r) => !r.gone)].map((r) => [r.key, r]));
    const was = new Map(this.rows.map((r) => [r, r.y]));
    if (keep) this.keep();
    List.had = had;
    const rows = what();
    const want = rows.flatMap((r) => {
      // A bundle that is open stays open, with what is in it now.
      if (r.kind !== 'bundle' || !r.opened) return r;
      return [r, ...r.inside.map((l) => List.row(l)).map((x) => ((x.parent = r), x))];
    });
    List.had = null;
    const stay = new Set(want);
    const out: Row[] = [];
    const old = this.rows;
    const at = new Map(old.map((r, i) => [r, i]));
    let n = 0;
    const leave = (r: Row) => {
      out.push(r);
      if (r.gone) return;
      r.gone = true;
      if (r.here) r.el.classList.remove('over');
      const y = r.y - this.sy.x;
      // What nobody sees is gone at once.
      if (calm() || y < -90 || y > this.view) return void (keep ? r.there.jump(0) : r.there.go(0, SHUTS));
      after(clamp(y / 9, 0, 70), () => r.gone && (r.there.go(0, SHUTS), this.wake()));
    };
    let far = 0;
    for (const r of want) {
      const i = at.get(r) ?? -1;
      // It was on its way out, and is wanted again.
      if (r.gone) (r.gone = false), r.there.go(1, ROOM), r.dx.go(0);
      if (i >= 0) {
        for (; n < i; n++) if (!stay.has(old[n])) leave(old[n]);
        n = Math.max(n, i + 1);
      } else {
        r.k.jump(this.small ? 1 : 0);
        // Whatever comes in below or above what one sees is simply there.
        const seen = far - this.sy.x > -90 && far - this.sy.x < this.view;
        if (seen && !calm()) r.there.jump(0), after(30 + Math.min(110, out.length * 9), () => r.gone || (r.there.go(1, ROOM), this.wake()));
        else r.there.jump(1);
        r.measure();
      }
      out.push(r);
      far += r.full * r.there.to;
    }
    for (; n < old.length; n++) if (!stay.has(old[n])) leave(old[n]);
    this.rows = out;
    // Whoever has another place now goes there. Nobody jumps.
    let y = 4;
    for (const r of out) {
      const d = (was.get(r) ?? y) - y;
      if (Math.abs(d) > 0.5 && !calm() && (Math.abs(d) < this.view * 1.5 || !keep)) r.slide.jump(d).go(0);
      y += r.full * r.there.x;
    }
    if (this.over && !stay.has(this.over)) (this.over = null), this.tools.classList.remove('on');
    if (!keep) this.sy.go(0, [24, 1]);
    this.wake();
  }
  /** Before which row somebody lets go of one at this height. The one in the hand doesn't count. */
  gap(y: number, held: Row): number {
    const at = y - this.y + this.sy.x;
    let i = 0;
    for (; i < this.rows.length; i++) {
      const r = this.rows[i];
      if (r === held || r.gone) continue;
      if (at < r.y + (r.words ? r.full / 2 : r.full * 0.75)) break;
    }
    return i;
  }
  /** It lies in front of that one now, and the others make room. */
  sets(r: Row, i: number) {
    const from = this.rows.indexOf(r);
    if (from < 0 || i === from || i === from + 1) return false;
    const was = new Map(this.rows.map((x) => [x, x.y]));
    this.rows.splice(from, 1);
    this.rows.splice(i > from ? i - 1 : i, 0, r);
    let y = 4;
    for (const x of this.rows) {
      const d = (was.get(x) ?? y) - y;
      if (Math.abs(d) > 0.5 && !calm()) x.slide.jump(d + x.slide.x).go(0);
      y += x.full * x.there.x;
    }
    this.wake();
    return true;
  }
  /** One more on top. */
  top(r: Row) {
    if (this.rows.includes(r)) (r.gone = false), r.there.go(1, ROOM);
    else {
      r.k.jump(this.small ? 1 : 0);
      r.there.jump(0).go(1, ROOM);
      this.rows.unshift(r);
    }
    this.wake();
  }
  back(r: Row, at: number) {
    r.gone = false;
    if (!this.rows.includes(r)) {
      this.rows.splice(clamp(at, 0, this.rows.length), 0, r);
    }
    r.dx.go(0);
    r.k.jump(this.small ? 1 : 0);
    r.there.go(1, ROOM);
    r.measure();
    this.places();
    this.tidy();
    this.wake();
  }
  /** A day without letters needs no name. */
  tidy() {
    let label: Row | null = null;
    let some = false;
    const end = () => label && label.there.go(some ? 1 : 0, some ? ROOM : SHUTS);
    for (const r of this.rows) {
      if (r.kind === 'label') end(), (label = r), (some = false);
      else if (!r.gone && r.there.to > 0) some = true;
    }
    end();
  }
  step(dt: number) {
    let live = this.flap.step(dt);
    faces.step(dt);
    if (!faces.still(0.001)) live = true;
    this.el.classList.toggle('thin', this.open && faces.to > 0);
    let left = false;
    for (const r of this.rows) {
      if (r.step(dt)) live = true;
      else if (r.gone && r.there.x === 0) left = true;
    }
    if (left)
      this.rows = this.rows.filter((r) => {
        const go = r.gone && r.there.x === 0 && r !== this.cur;
        if (go) r.hide();
        return !go;
      });
    this.sy.step(dt);
    if (!this.sy.still(0.05)) live = true;
    this.places();
    if (this.hold) {
      const { row, at, to, from } = this.hold;
      // It may have been on its way to the other form when it was sent back.
      const way = to === undefined ? 0 : Math.abs(row.k.to - from!);
      const go = way < 0.001 ? 0 : Math.abs(row.k.x - from!) / way;
      this.sy.jump(clamp(row.y - mix(at, to ?? at, clamp(go)), 0, this.max));
      if (!this.rows.some((r) => r.k.x !== r.k.to || r.there.x !== r.there.to)) this.hold = null;
    } else if (this.sy.to > this.max && !this.fingers) this.sy.go(this.max);
    return live;
  }
  /** Where each of them lies right now. */
  private places() {
    let y = 4;
    for (const r of this.rows) {
      r.y = y + r.slide.x;
      y += r.full * r.there.x;
    }
    this.total = y;
  }
  /** The rows one sees, and those just beyond, are in the page. The others are only in here. */
  private attend(top: number, view: number, part: List['part']) {
    const reach = part ? view : 160;
    const come: Row[] = [];
    let next: Element | null = null;
    for (let i = this.rows.length - 1; i >= 0; i--) {
      const r = this.rows[i];
      const y = r.y - top;
      const near = y + Math.max(r.full, 40) > -reach && y < view + reach && (r.there.x > 0.004 || r.there.to > 0);
      if (near) {
        if (!r.here) this.bed.insertBefore(r.el, next), (r.shown = false), (r.el.style.visibility = 'hidden');
        if (r.asks) come.push(r);
        next = r.el;
      } else if (r.here) {
        // It is kept as long as one could come back to it soon.
        if (y + r.full < -view * 1.5 || y > view * 2.5 || r.there.x <= 0.004) r.hide();
        else next = r.el;
      }
    }
    // All of them are made as wide as they like first, and measured after that.
    for (const r of come) r.loose();
    for (const r of come) r.weigh();
    if (!this.ends && this.rows.length > 20 && this.total - top - view < 1400) (this.ends = true), this.onend();
    else if (this.ends && this.rows.length !== this.ended) (this.ends = false), (this.ended = this.rows.length);
  }
  private ends = false;
  private ended = 0;
  /** One comes near its end: maybe there is more. */
  onend = () => {};
  draw(x: number, y: number, w: number, view: number) {
    this.x = x;
    this.y = y;
    this.w = w;
    this.view = view;
    const s = this.el.style;
    s.transform = `translate3d(${x.toFixed(2)}px,${y.toFixed(2)}px,0)`;
    say(this.el, 'width', `${w.toFixed(1)}px`);
    say(this.el, 'height', `${view.toFixed(1)}px`);
    if (BED !== win.w) (BED = win.w), say(this.bed, 'width', `${BED}px`);
    const top = this.sy.x;
    const { part } = this;
    const n = part ? this.rows.indexOf(part.row) : 0;
    this.attend(top, view, part);
    this.rows.forEach((r, i) => {
      // Those further away come a little later: so the list closes like something that was pulled apart.
      const by = !part ? 0 : i < n ? part.up - part.slow * (n - i) : i > n ? part.down + part.slow * (i - n) : 0;
      const y = r.y - top + by;
      r.put(y, w, (r !== part?.row || !!part.shows) && !(part?.hides && (i - n) * part.hides > 0) && r.there.x > 0.004 && y + r.full > -40 && y < view + 40);
      if (r === part?.row && part.shows) r.el.style.opacity = String(part.shows);
    });
    if (this.over) this.tools.style.transform = `translate3d(${this.over.dx.x.toFixed(1)}px,${(this.over.y - top + mix((LINE - 28) / 2, 5, this.over.k.x)).toFixed(2)}px,0)`;
    // What moved below a pointer that stands still
    if (this.px >= 0 && !this.busy) this.point();
  }
}
