// The calendar. There is only one, and one looks at it from nearer or from further away: next to the mail it is a single
// day, with more room it is the week, and from still further away it is the month. Nothing is switched, it is always the
// same days and the same slips. It goes by itself to the day a letter speaks of.
import { say } from '../kit/bed';
import { h, own } from '../kit/dom';
import { I } from '../kit/icons';
import { Seg } from '../kit/seg';
import { face, faces } from '../kit/face';
import { Spring, clamp, mix, smooth } from '../kit/spring';
import { notched } from '../kit/wheel';
import { win } from '../kit/win';
import { after, calm } from '../kit/clock';
import { keep, set } from '../set';
import { weekOfRow } from '../../lib/utils/weeks';
import { wallClock, zoneCity } from '../../lib/utils/timezone';
import { dateFormat } from '../../lib/utils/format';
import { DAY3, DAYS, MONTH3, MONTHS, NOW, account, clock, date3, dateOf, dayName, fullDate, moment, oclock, people, t, weekday, type Id } from '../world';
import { Agenda, type Line } from './agenda';
import { BIRTHDAYS, Book, accountOf, colourOf, kept, whole, type Lay, type Note } from './book';

export const HEAD = 58;
export const WEEK = 60;
const CHIP = 21;
/** How wide what is left of a weekend is when it is folded away. */
const CREASE = 18;
/** The list is never wider than one can read. */
const LIST = 660;
/** The day a week begins with. */
export const monday = (day: number) => day - ((weekday(day) - set.starts + 7) % 7);
const weekOf = (day: number) => Math.round((monday(day) - monday(0)) / 7);
const ends = (day: number) => weekday(day) > 4;

/** A piece of something that lasts for days: one of them in every week it goes through. */
interface Piece { key: Id; /** Its first day in that week, and the one after its last. */ from: number; till: number; }
const pieceOf = (ev: Note, d: number): Piece => {
  const first = monday(d);
  return { key: `${ev.id}|${weekOf(d)}`, from: Math.max(ev.day, first), till: Math.min(ev.until ?? ev.day, first + 6) + 1 };
};
/** The ring one ticks off. */
export const TICK = own('<svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle class="ring" cx="9" cy="9" r="7"/><circle class="full" cx="9" cy="9" r="7.750" fill="currentColor" stroke="none"/><path class="v" d="m5.700 9.300 2.300 2.300 4.300-4.900"/></svg>');
export class Slip {
  /** Which ones stand out now. */
  static only: ((e: Note) => boolean) | null = null;
  /** Through which account one looks. What is in another one is an envelope that is shut: one sees when, but not what. */
  static lens: Id | null = null;
  /** What one sees of it. */
  readonly el: HTMLElement;
  /** What goes about with it: only its place and its size. So what it looks like needn't be worked out again while it moves. */
  readonly frame: HTMLElement;
  readonly day: Spring;
  readonly from: Spring;
  readonly to: Spring;
  readonly lane: Spring;
  readonly part: Spring;
  readonly here: Spring;
  readonly up = new Spring(0, [30, 0.7]);
  /** Which one it is in its day, for the month. */
  readonly nth: Spring;
  /** The day after its last one. */
  readonly till: Spring;
  /** How far down its line is when only what there is lies there. */
  readonly line = new Spring(-1, [26, 0.9]);
  /** Where it was when everything was put down in another way. */
  was: { x: number; y: number; w: number; h: number; o: number } | null = null;
  /** It wasn't there before that. */
  comes = false;
  o = 1;
  private size = '';
  private done = '';
  held = false;
  box = { x: 0, y: 0, w: 0, h: 0 };
  /** While everything moves, what nobody can see waits where it is, and is put down when it is over. */
  static waits = false;
  /** Below that one sees nothing. */
  static low = 0;
  private waits = false;
  private stuck = 0;
  constructor(public ev: Note, public key: Id, l: Lay | null, nth: number, fresh: boolean, piece: Piece | null) {
    this.day = new Spring(piece?.from ?? ev.day, [26, 0.86]);
    this.till = new Spring(piece?.till ?? ev.day + 1, [26, 0.86]);
    this.from = new Spring(ev.from, [32, 0.84]);
    this.to = new Spring(ev.to, [32, 0.84]);
    this.lane = new Spring(l ? l.lane / l.many : 0, [26, 0.92]);
    this.part = new Spring(l ? 1 / l.many : 1, [26, 0.92]);
    this.nth = new Spring(nth, [26, 0.9]);
    this.here = new Spring(fresh ? 0 : 1, [27, 0.66]).go(1);
    this.el = h('button.ev', { type: 'button', 'data-id': key });
    this.frame = h('div.ev-at', null, this.el);
    this.fill();
  }
  fill() {
    const { ev, el } = this;
    // The colour that is just running through it goes on running.
    const wet = el.querySelector(':scope > .splash');
    const colour = colourOf(ev);
    const say = (c: string, on: unknown) => (on ? ` ${c}` : '');
    el.className = `ev${say('own', !colour)}${say('rest', ev.rest)}${say('ghost', ev.ghost)}${say('maybe', ev.maybe && !ev.ghost)}${say('allday', ev.allDay)}${say('task', ev.task)}${say('done', ev.task?.done)}${say('birthday', ev.cal === BIRTHDAYS)}${say('offer', ev.offer)}${say('sent', ev.offer?.sent)}${say('asked', ev.open && !ev.ghost)}${say('declined', ev.no)}${say('off', ev.gone)}${say('tail', ev.tail)}${say('splashing', wet)}`;
    const by = accountOf(ev);
    el.style.setProperty('--l', by ? `var(--lining-${account(by).lining})` : 'none');
    this.veil();
    el.style.setProperty('--c', colour || '#999');
    el.style.setProperty('--many', String(Math.min(3, ev.who.length)));
    const hour = h('small.hour', null, ev.until !== undefined ? `${date3(ev.day)} – ${date3(ev.until)}` : ev.allDay ? '' : clock(ev.from));
    // What is left of it after midnight says when it is over.
    const time = () => (ev.tail ? h('small', null, h('i.till', null, `– ${clock(ev.to)}`)) : h('small', null, h('span', null, clock(ev.from)), h('i.till', null, ` – ${clock(ev.to)}`), ev.place ? ` · ${ev.place}` : ''));
    /** What one is only just making has none yet. */
    const name = () => (ev.title ? h('b', null, ev.title) : h('b.unsaid', null, t('sidebar.newEvent')));
    if (ev.task) el.replaceChildren(h('i.tick', { html: TICK }), h('b', null, ev.title), hour, ev.allDay || ev.fixed || ev.ghost ? '' : h('u.grip'));
    else if (ev.rest) el.replaceChildren(face(ev.rest.who, 16), h('b', null, ev.rest.goes ? t('look.list.to', { names: people[ev.rest.who].name }) : people[ev.rest.who].name), ev.rest.goes || ev.rest.waits ? h('i.why', { html: ev.rest.goes ? I.send : I.waits }) : '', hour);
    else if (ev.cal === BIRTHDAYS) el.replaceChildren(face(ev.who[0], 15), h('b', null, ev.title));
    else if (ev.allDay) el.replaceChildren(name(), ev.ghost && ev.keep ? h('i.keeps', { html: I.plus, title: t('look.cal.keep') }) : '', hour, ev.fixed || ev.ghost ? '' : h('u.grip'));
    else if (ev.ghost && ev.keep) el.replaceChildren(h('b', null, ev.title), time(), h('i.keeps', { html: I.plus, title: t('look.cal.keep') }));
    else {
      const with_ = ev.who.length > 1 || (ev.who.length > 0 && ev.who[0] !== 'you');
      el.classList.toggle('peopled', with_);
      el.replaceChildren(name(), time(), with_ ? faces(ev.who.filter((x) => x !== 'you'), 18, 3) : '', ev.fixed ? '' : h('u.grip'));
    }
    if (wet) el.append(wet);
    this.size = this.done = '';
    this.stuck = 0;
  }
  veil() {
    const by = accountOf(this.ev);
    const other = !!Slip.lens && !!by && Slip.lens !== by && !this.ev.ghost;
    this.el.classList.toggle('aside', !!Slip.only && !Slip.only(this.ev));
    this.el.classList.toggle('else', other);
    this.el.title = other ? account(by).name : '';
  }
  /** Where it belongs from now on. Says whether that is somewhere else than before. */
  sit(ev: Note, l: Lay | null, nth: number, piece: Piece | null): boolean {
    const moves = this.ev !== ev || this.nth.to !== nth || (!!l && !this.held && (this.lane.to !== l.lane / l.many || this.part.to !== 1 / l.many)) || (!!piece && this.till.to !== piece.till);
    if (this.ev !== ev) (this.ev = ev), this.fill();
    this.nth.go(nth);
    if (this.held) return moves;
    this.day.go(piece?.from ?? ev.day);
    this.till.go(piece?.till ?? ev.day + 1);
    if (!l) return moves;
    this.from.go(ev.from);
    this.to.go(ev.to);
    this.lane.go(l.lane / l.many);
    this.part.go(1 / l.many);
    return moves;
  }
  /** Whoever put it there has carried it: it doesn't come from anywhere. */
  lies() {
    for (const s of [this.day, this.till, this.from, this.to, this.lane, this.part, this.nth, this.here]) s.jump(s.to);
  }
  /** What began before the first day one sees has its name where it comes into sight. */
  stick(by: number) {
    const x = Math.round(by);
    if (x === this.stuck) return;
    this.stuck = x;
    x ? this.el.style.setProperty('--stick', `${x}px`) : this.el.style.removeProperty('--stick');
  }
  /** It lies on top of the others, or where it belongs. */
  above(z: number) {
    this.frame.style.zIndex = z ? String(z) : '';
  }
  /** It says that it is the one. */
  nod() {
    this.up.v = 42;
  }
  /** It comes up a little, because one points at what belongs to it. */
  rise(on: boolean) {
    this.up.go(on ? 1.6 : 0);
  }
  /** The time that is written on it, while it is being moved. */
  tell(from: number) {
    const s = this.el.querySelector('small span');
    const t = clock(from);
    if (s && s.textContent !== t) s.textContent = t;
  }
  step(dt: number) {
    let live = false;
    for (const s of [this.day, this.till, this.from, this.to, this.lane, this.part, this.here, this.nth, this.up, this.line]) {
      s.step(dt);
      if (!s.still(s === this.from || s === this.to || s === this.line ? 0.05 : 0.0008)) live = true;
    }
    return live;
  }
  put(x: number, y: number, w: number, high: number, seen: number, chip: boolean) {
    this.box = { x, y, w, h: high };
    this.o = seen;
    const s = this.frame.style;
    const o = seen * clamp(this.here.x * 1.4);
    if (Slip.waits && !this.held && (o < 0.004 || y > Slip.low || y + high < -8)) {
      if (!this.waits) (this.waits = true), (s.transform = 'translate3d(-9999px,0,0)');
      return;
    }
    this.waits = false;
    const k = this.here.x;
    const up = this.up.x;
    const z = mix(0.86, 1, k) + up * 0.02;
    s.transform = `translate3d(${x.toFixed(2)}px,${y.toFixed(2)}px,0)${Math.abs(z - 1) > 0.0005 ? ` scale(${z.toFixed(4)})` : ''}`;
    s.width = `${Math.max(2, w).toFixed(1)}px`;
    s.height = `${high.toFixed(1)}px`;
    s.opacity = o < 0.999 ? o.toFixed(3) : '';
    s.visibility = o < 0.004 ? 'hidden' : '';
    // Where there is hardly any room beside each other its name runs along it, as on the back of a book.
    const slim = w < 30 && high > 38 && !chip && !this.ev.task && !this.ev.rest;
    const size = slim ? 'slim' : chip || high < 27 ? 'tiny' : high < 43 ? 'low' : high > 50 && (w > 158 || (w > 90 && high > 68)) ? (high < 66 ? 'large close' : 'large') : 'mid';
    if (size !== this.size) this.el.dataset.size = this.size = size;
    // What is over of it is pale already.
    const e = this.ev;
    const gone = (e.until ?? e.day) < 0 ? 1 : e.day > 0 || e.allDay ? 0 : clamp((NOW - e.from) / (e.to - e.from));
    const done = gone >= 1 ? 'past' : gone <= 0 || chip ? '' : `${(gone * 100).toFixed(1)}%`;
    if (done !== this.done) {
      this.done = done;
      this.el.classList.toggle('past', done === 'past');
      this.el.classList.toggle('runs', done.endsWith('%'));
      if (done.endsWith('%')) this.el.style.setProperty('--gone', done);
    }
  }
}

/** What goes from the head of the large calendar when a window is too small for all of it, first what one can do without: a word beside a sign, the year, the air around the words, the word on the button for something new, and the way back to today where one is there already. */
const GOES = ['some', 'undated', 'dense', 'tight', 'bare'] as const;

/** Which week of the year it is. */
const weekNo = (day: number) => weekOfRow(dateOf(monday(day)));
/** "1 Jan" */
const date1 = (day: number) => dateFormat({ day: 'numeric', month: 'short' }).format(dateOf(day));
export class Time {
  readonly book = kept(new Book());
  /** The first day one sees, and how many of them. */
  readonly at = new Spring(0, [19, 0.94]);
  readonly n = new Spring(1, [20, 0.96]);
  /** 0: one day with the week above it, 1: every day has a column. */
  private readonly col = new Spring(0, [20, 0.96]);
  /** It has the window for itself. */
  own = false;
  /** How far down one is, in pixels. */
  readonly sy = new Spring(0, [22, 1]);
  /** 0: a day or a week with its hours, 1: a month. */
  readonly z = new Spring(0, [17, 0.97]);
  /** The first week of the month one sees, counted from this one. */
  readonly top = new Spring(0, [20, 1]);
  /** The room for what lasts all day. */
  readonly band = new Spring(0, [24, 0.95]);
  /** 1: the weekend is folded away, so that the other days have its room. */
  private readonly shut = new Spring(0, [20, 0.96]);
  /** Only what there is, one below the other: the free hours are folded away. */
  listed = false;
  /** 0: there are the hours, 1: there is only what is in them. */
  readonly f = new Spring(0, [15, 1]);
  /** How far everything is on its way since it was last put down in another way. */
  private readonly way = new Spring(1, [15.5, 0.86]);
  /** How far down one is in it. */
  readonly ly = new Spring(0, [22, 1]);
  /** One is on the way to a certain day, and isn't at the ones in between. */
  private aims = false;
  private stale = true;
  readonly title = h('b.title');
  readonly sub = h('span.date');
  readonly home = h('button.pill.home', { type: 'button', title: `${t('time.today')}  T`, onclick: () => this.today() }, t('time.today'));
  readonly right: HTMLElement;
  readonly grow = h('button.icon.grow', { type: 'button', title: `${t('look.cal.large')}  0`, 'aria-label': t('look.cal.large'), html: I.grow, onclick: () => this.ongrow() });
  readonly new = h('button.write.new', { type: 'button', title: `${t('sidebar.newEvent')}  C`, 'aria-label': t('sidebar.newEvent'), onclick: () => this.onnew() }, h('i', { html: I.plus }), h('span', null, t('calendar.header.newEventButton')));
  readonly which = h('button.pill.which', { type: 'button', title: t('calendar.sidebar.calendars'), 'aria-label': t('calendar.sidebar.calendars'), onclick: () => this.onwhich(this.which) }, h('i', { html: I.layers }), h('span', null, t('calendar.sidebar.calendars')), h('i.down', { html: I.down }));
  ongrow = () => {};
  onnew = () => {};
  /** Who else wants to know when something in it has changed. */
  readonly tells: (() => void)[] = [];
  onwhich = (_: HTMLElement) => {};
  scale: Seg;
  /** How many days one can choose from there, before the month. */
  readonly steps: number[] = [1, 3, 7];
  /** What one has chosen on a phone isn't what one wants in a large window. */
  onphone = false;
  get views() {
    return this.onphone ? set.few : set.views;
  }
  /** What it lies in, when that is somewhere in the window and not the window itself. */
  off = { x: 0, y: 0 };
  /** How much of it is below something else at the bottom. */
  under_ = 0;
  /** Where the hours begin, from its upper edge. */
  above = 0;
  /** There is only half a page for it: then the hours are what counts. */
  half = false;
  /** How much room the days of the week have above a single day. */
  weekH = WEEK;
  readonly days = h('div.days');
  /** Another week, for whoever has nothing to push the days with. */
  private leaves = [-1, 1].map((by) => h(`button.a-week.${by < 0 ? 'before' : 'after'}`, { type: 'button', title: t(by < 0 ? 'calendar.header.previousPeriod' : 'calendar.header.nextPeriod'), 'aria-label': t(by < 0 ? 'calendar.header.previousPeriod' : 'calendar.header.nextPeriod'), html: by < 0 ? I.back : I.next, onclick: () => this.show(this.day + by * 7) }));
  readonly hours = h('div.hours');
  readonly sheet = h('div.slips');
  /** Above the hours: what lasts all day. */
  readonly long = h('div.long');
  /** All of what lasts all day, even if it is a lot. */
  private spread = false;
  private over = new Map<number, HTMLElement>();
  /** The name of the other clock, and which week it is. */
  private readonly there = h('small.there');
  private readonly wk = h('small.weekno');
  readonly line = h('div.now', null, h('b'));
  private gives: HTMLElement | null = null;
  readonly field = h('div.field', null, this.hours, this.sheet, this.line);
  readonly el: HTMLElement;
  /** What stands above the days. */
  readonly top_el: HTMLElement;
  private readonly bed: HTMLElement;
  private bedW = 0;
  hh = 54;
  x = 0;
  y = 0;
  w = 0;
  view = 600;
  /** The day it is about. */
  day = 0;
  /** What everything is about at the moment. */
  it: Id | null = null;
  month = false;
  readonly slips = new Map<Id, Slip>();
  private rules: HTMLElement[] = [];
  private cells: { el: HTMLElement; b: HTMLElement; day: number; w: number }[] = [];
  private lines: HTMLElement[] = [];
  private bars: HTMLElement[] = [];
  private nums = new Map<number, HTMLElement>();
  private rest = new Map<number, HTMLElement>();
  /** What is left to see of a weekend that is folded away. */
  private creases = new Map<number, { el: HTMLElement; says: string }>();
  private agenda = new Agenda(this.sheet, (e, d) => (e.allDay ? pieceOf(e, d).key : e.id));
  private head = '';
  private dim = (n: number) => n < 0;
  onday = (_: number) => {};

  constructor(private wake: () => void) {
    this.scale = new Seg([t('calendar.view.day'), t('look.cal.three'), t('calendar.view.week'), t('calendar.view.month'), t('look.cal.list')], (i) => this.look_(i), this.steps.indexOf(set.views));
    const b = (id: string, name: string, icon: typeof I.back, by: number) => h(`button.icon.${id}`, { type: 'button', title: name, 'aria-label': name, html: icon, onclick: () => this.go(by) });
    this.right = h('div.right', null, this.home, h('div.pill.arrows', null, b('back', t('calendar.header.previousPeriod'), I.back, -1), b('next', t('calendar.header.nextPeriod'), I.next, 1)), this.scale.el, this.which, this.new, this.grow);
    this.top_el = h('header', null, this.title, this.sub, this.right);
    this.bed = h('div.bed', null, this.top_el, this.days, ...this.leaves, this.there, this.wk, this.long, this.field);
    this.el = h('section.cal', null, this.bed);
    for (let i = 0; i < 25; i++) {
      const el = h('i', null, h('span', null, i && i < 24 ? oclock(i) : ''), h('small'));
      this.rules.push(el);
      this.hours.append(el);
    }
    for (let i = 0; i < 9; i++) {
      const el = h('u');
      this.lines.push(el);
      this.field.prepend(el);
    }
    for (let i = 0; i < 8; i++) {
      const el = h('s');
      this.bars.push(el);
      this.field.prepend(el);
    }
    this.field.addEventListener('wheel', (e) => this.wheel(e), { passive: false });
    this.days.addEventListener('wheel', (e) => this.leafs(e), { passive: false });
    this.book.onchange = () => ((this.stale = true), this.dots(), wake(), this.tells.forEach((f) => f()));
    this.week(0);
  }
  get wideNow() {
    return this.n.to > 1;
  }
  private side = 0;
  private calm = 0;
  /** Over the days of the week a wheel turns the weeks. */
  private leafs(e: WheelEvent) {
    if (this.wideNow) return this.wheel(e);
    e.preventDefault();
    const by = (Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY) * (e.deltaMode === 1 ? 34 : 1);
    this.side += by / (notched(e) ? Math.max(1, Math.abs(by)) : 110);
    if (Math.abs(this.side) >= 1) this.show(this.day + Math.sign(this.side) * 7), (this.side = notched(e) ? 0 : -Math.sign(this.side) * 0.9);
    clearTimeout(this.calm);
    this.calm = window.setTimeout(() => (this.side = 0), 160);
  }
  private wheel(e: WheelEvent) {
    e.preventDefault();
    const k = e.deltaMode === 1 ? 34 : 1;
    if (e.ctrlKey || e.metaKey) return this.pinch(e.deltaY * k);
    if (this.listed) {
      if (Math.abs(e.deltaX) > Math.abs(e.deltaY)) return;
      this.aims = false;
      const to = clamp(this.ly.to + e.deltaY * k, 0, this.max);
      notched(e) ? this.ly.go(to, [28, 1]) : this.ly.jump(to);
      return this.wake();
    }
    if (Math.abs(e.deltaX) > Math.abs(e.deltaY) && !this.month) {
      // Sideways one goes through the days, and it comes to rest on one of them.
      this.side += (e.deltaX * k) / Math.max(120, this.dw);
      if (Math.abs(this.side) > 0.42) this.go(Math.sign(this.side), true), (this.side = -Math.sign(this.side) * 0.9);
      clearTimeout(this.calm);
      this.calm = window.setTimeout(() => (this.side = 0), 160);
      return;
    }
    if (this.month) {
      const by = (e.deltaY * k) / this.rowH(1);
      if (notched(e)) this.top.go(Math.round(this.top.to) + Math.sign(by));
      else this.top.jump(this.top.x + by);
      clearTimeout(this.calm);
      this.calm = window.setTimeout(() => (this.top.go(Math.round(this.top.x)), this.wake()), 130);
      this.head = '';
      return this.wake();
    }
    const to = clamp(this.sy.to + e.deltaY * k, 0, this.max);
    if (notched(e)) this.sy.go(to, [28, 1]);
    else this.sy.jump(to);
    this.wake();
  }
  /** Two fingers: the calendar goes nearer or further away with them and stays at the one that is closer. */
  pinch(by: number) {
    clearTimeout(this.calm);
    if (!this.own || this.listed || this.n.to < 5 || (!this.month && this.z.x === 0 && by < 0)) {
      this.near += by;
      this.calm = window.setTimeout(() => (this.near = 0), 160);
      if (Math.abs(this.near) < 60) return;
      const far = this.near > 0;
      this.near = -this.near;
      if (!this.own) return void (far && this.ongrow());
      if (this.listed) return this.scale.pick(this.steps.indexOf(far ? 7 : 3));
      // One after the other, and from a single day back beside the mail.
      const i = this.steps.indexOf(this.views) + (far ? 1 : -1);
      return i < 0 ? this.ongrow() : this.scale.pick(i);
    }
    this.z.jump(clamp(this.z.x + by * 0.006));
    this.scale.between(this.z.x, this.steps.length - 1);
    // Once it is there it is there, also while the fingers go on: then they are about the next one.
    if (this.z.x === (this.month ? 0 : 1)) return this.far(!this.month);
    this.calm = window.setTimeout(() => this.far(this.z.x > (this.month ? 0.78 : 0.22)), 110);
    this.wake();
  }
  private near = 0;
  get max() {
    return Math.max(0, (this.listed ? this.agenda.high : this.hh * 24 + 14) + this.under_ - this.view);
  }
  get p() {
    return clamp(this.col.x);
  }
  /** What stands beside the hours: a second clock, and the numbers of the weeks. */
  readonly zone = new Spring(0, [24, 0.95]);
  readonly weeks = new Spring(0, [24, 0.95]);
  get gut() {
    return mix(46 + this.zone.x * 44, 8 + this.weeks.x * 22, smooth(0.1, 1, this.z.x));
  }
  get dw() {
    return (this.w - this.gut - mix(12, 8 * this.z.x, this.p) - CREASE * this.shut.x) / this.n.x;
  }
  /** How many columns a week has. Whoever is on a weekend sees it. */
  get many(): number {
    return set.ends || ends(this.day) ? 7 : 5;
  }
  /** The first day of a week that has a column. */
  private begin(day: number) {
    let d = monday(day);
    if (this.many < 7) while (ends(d)) d++;
    return d;
  }
  /** How many days go by when one goes on by one column. */
  get per() {
    return this.n.to > 4 ? 7 / this.n.to : 1;
  }
  /** How much of a column a day has. */
  private part = (d: number) => (this.shut.x > 0.0005 && ends(d) ? 1 - this.shut.x : 1);
  /** In which column a day stands, counted from the week it is about. */
  private C(d: number) {
    const from = monday(this.day);
    if (this.shut.x < 0.0005) return d - from;
    const k = Math.floor((d - from) / 7);
    const i = d - from - k * 7;
    let c = k * (7 - 2 * this.shut.x);
    for (let j = 0; j < Math.floor(i); j++) c += this.part(from + j);
    return c + (i % 1) * this.part(from + Math.floor(i));
  }
  /** Which column one sees first. A week goes by evenly, also when two of its days are folded away. */
  private get c() {
    const s = this.shut.x;
    if (s < 0.0005) return this.at.x - monday(this.day);
    const b = this.begin(this.day);
    return mix(this.C(this.at.x), this.C(b) + ((this.at.x - b) * (7 - 2 * s)) / 7, s);
  }
  rowH = (z = this.z.x) => mix(this.view, (this.view - this.under_) / this.rowsN, z);
  get rowsN() {
    return this.view - this.under_ > 620 ? 6 : 5;
  }
  /** Where a day begins, from the left edge of the calendar. */
  X = (d: number) => {
    // In the month every week lies below the other.
    const r = Math.round(d);
    const at = this.wideNow && this.z.x > 0.001 ? r - monday(r) + (d - r) + monday(this.day) : d;
    return this.gut + (this.C(at) - this.c) * (this.dw + mix(24, 0, this.p));
  };
  Y = (min: number) => (min / 60) * this.hh - this.sy.x + 8;
  /** Where a week begins, from the top of the field. */
  top_ = (week: number) => mix((week - weekOf(this.day)) * this.view, (week - this.top.x) * this.rowH(1), this.z.x);
  private week(day: number) {
    const from = monday(day);
    if (this.cells[0]?.day === from) return;
    const way = this.cells.length ? Math.sign(from - this.cells[0].day) : 0;
    const slide = way && this.z.x < 0.5;
    this.cells = Array.from({ length: 14 }, (_, i) => {
      const d = from + i;
      const b = h('b', null, dateOf(d).getDate());
      const el = h(`button.cell${d === 0 ? '.today' : ''}`, { type: 'button', title: fullDate(d), onclick: () => this.onday(d) }, h('small', null, DAY3[weekday(d)]), b, h('span'));
      if (slide) b.animate([{ translate: `${way * 16}px 0`, opacity: 0 }, { translate: '0 0', opacity: 1 }], { duration: 260, delay: (way > 0 ? i % 7 : 6 - (i % 7)) * 14, easing: 'cubic-bezier(.2,.9,.25,1)', fill: 'backwards' });
      return { el, b, day: d, w: 0 };
    });
    this.days.replaceChildren(...this.cells.map((c) => c.el));
    this.head = '';
    this.dots();
  }
  private dots() {
    for (const c of this.cells) {
      const some = this.book.day(c.day).all.filter((e) => !e.allDay && !e.ghost && !e.rest && !e.task && !e.no && !e.gone);
      const dots = [...new Set(some.map((e) => colourOf(e) || 'rgb(var(--ink) / .34)'))].slice(0, 3);
      c.el.lastElementChild!.replaceChildren(...dots.map((x) => h('i', { style: { '--c': x } })));
    }
  }
  /** Everything that says a time says it anew. */
  again() {
    for (const s of this.slips.values()) s.fill();
    this.rules.forEach((el, i) => (el.firstElementChild!.textContent = i && i < 24 ? oclock(i) : ''));
    this.zoned();
    this.head = '';
    this.wake();
  }
  /** What the clocks say somewhere else, beside one's own. */
  zoned() {
    this.zone.go(set.zone && this.own ? 1 : 0);
    this.weeks.go(set.weeks && this.own ? 1 : 0);
    if (set.zone) {
      this.there.textContent = zoneCity(set.zone);
      this.there.title = set.zone;
      this.rules.forEach((el, i) => {
        // Some of them are half an hour off.
        const [hh, mm] = wallClock(moment(this.day, i * 60), set.zone).time.split(':').map(Number);
        el.lastElementChild!.textContent = i && i < 24 ? (mm ? clock(hh * 60 + mm) : oclock(hh)) : '';
      });
    }
    this.wake();
  }
  /** Midnight has gone by, and every day has another number. One goes on looking at the same ones. */
  turnDay(by: number) {
    const first = (day: number) => day - ((weekday(day) - set.starts + 7) % 7);
    const weeks = Math.round((first(0) - first(-by)) / 7);
    // Whoever was looking at today still wants to.
    const here = !this.at.to && this.n.to < 2 && !this.month;
    for (const s of [this.at]) here || s.jump(s.x - by).go(s.to);
    this.top.jump(this.top.x - weeks);
    this.day = here ? 0 : this.day - by;
    for (const m of [this.over, this.nums, this.rest]) for (const [d, el] of m) el.remove(), m.delete(d);
    for (const [d, c] of this.creases) c.el.remove(), this.creases.delete(d);
    this.agenda.clear();
    this.cells = [];
    this.week(this.day);
    this.stale = true;
    this.wake();
  }
  /** Lets only some of them stand out, as long as one points at what they have in common. */
  among(f: ((e: Note) => boolean) | null) {
    Slip.only = f;
    for (const s of this.slips.values()) s.veil();
  }
  /** Shows a calendar or puts it away. One sees its appointments come and go. */
  turn(id: Id, on: boolean) {
    const { book } = this;
    if (!on) for (const [n, s] of this.slips) if (s.ev.cal === id) book.left.add(whole(n));
    const had = new Set([...this.slips.keys()].map(whole));
    book.show(id, on);
    const from = this.month ? monday(0) + Math.round(this.top.x) * 7 : this.listed ? this.day : Math.round(this.at.to);
    if (on) for (let d = from; d < from + (this.month ? this.rowsN * 7 : this.listed ? 14 : this.n.to); d++) for (const e of book.day(d).all) if (!had.has(whole(e.id)) && e.cal === id) book.fresh.add(whole(e.id));
    this.wake();
  }
  through(id: Id | null) {
    Slip.lens = id;
    for (const s of this.slips.values()) s.veil();
  }
  /** `always`: also when one sees it already, somewhere further down. */
  show(day: number, always = true) {
    if (this.listed && !always && this.seen(day)) return this.wake();
    this.day = day;
    this.week(day);
    const w = weekOf(day);
    if (this.n.to > 4) this.n.go(this.many), this.shut.go(this.many < 7 ? 1 : 0);
    if (this.month) {
      this.at.jump(this.begin(day));
      if (w < this.top.to || w > this.top.to + this.rowsN - 1) this.top.go(w - 1);
    } else this.at.go(this.first_(day));
    if (this.listed) (this.aims = true), this.ly.go(clamp(this.goal(day), 0, this.max), [17, 1]);
    this.head = '';
    this.wake();
  }
  /** Whether the list shows a day, or at least how it begins. */
  private seen(day: number) {
    const y = this.lines_.top(day) - this.ly.to;
    return y > -4 && y < this.view - this.under_ - 60;
  }
  /** How far down one is when the list is at a day. Of today one sees what comes, and a little of what was. */
  private goal(day: number) {
    const { top, blocks, now } = this.lines_;
    const y = top(day) - 8;
    const high = this.room();
    return !day && blocks.some((b) => !b.d) && now - y > high * 0.5 ? now - high * 0.3 : y;
  }
  /** The list, as things are now. More of it comes in above what one is looking at, and that stays where it is. */
  private get lines_() {
    const { agenda } = this;
    if (!this.stale && this.min === NOW) return agenda;
    // The day one is on the way to, or the first one sees.
    const d = this.aims ? this.day : agenda.day(this.ly.x + 12);
    const was = this.listed && agenda.blocks.length ? agenda.top(d) : null;
    agenda.plan(this.book);
    this.stale = false;
    this.min = NOW;
    if (was === null) return agenda;
    const by = agenda.top(d) - was;
    if (by) {
      for (const s of [this.ly, ...[...this.slips.values()].map((x) => x.line).filter((x) => x.x >= 0)]) (s.x += by), (s.to += by);
      agenda.shift(by);
    }
    const to = clamp(this.aims ? this.goal(d) : this.ly.to, 0, this.max);
    if (to !== this.ly.to) this.ly.go(to);
    return agenda;
  }
  private min = -1;
  /** The first day one sees, so that this one is among them. */
  private first_(day: number) {
    const n = this.n.to;
    const at = Math.round(this.at.to);
    return n < 2 ? day : n > 4 ? this.begin(day) : day >= at && day < at + n ? at : day;
  }
  today() {
    this.show(0);
    if (this.n.to > 1 && this.n.to < 5) this.at.go(0);
    if (this.month) this.top.go(this.first(0));
    else this.see(NOW - 30, NOW + 90, true);
    this.wake();
  }
  /** Earlier or later by what one sees at once. */
  go(by: number, one = false) {
    if (this.month) {
      const mid = dateOf(monday(0) + (Math.round(this.top.to) + 1) * 7 + 3);
      const to = new Date(mid.getFullYear(), mid.getMonth() + by, 1);
      const day = Math.round((to.getTime() - dateOf(0).getTime()) / 864e5);
      this.top.go(weekOf(day), [15, 1]);
      this.head = '';
      return this.wake();
    }
    const n = this.n.to;
    if (n < 2 || n > 4) return this.show(this.day + by * (n > 1 || this.listed ? 7 : 1));
    const at = Math.round(this.at.to) + by * (one ? 1 : n);
    this.at.go(at);
    this.show(clamp(this.day, at, at + n - 1));
  }
  /** The first of the month a date is in. */
  private one = (d: Date) => Math.round((new Date(d.getFullYear(), d.getMonth(), 1).getTime() - dateOf(0).getTime()) / 864e5);
  /** The week a month begins with, so that this one is well in sight. */
  private first(day: number) {
    const d = dateOf(day);
    const one = weekOf(day - d.getDate() + 1);
    const w = weekOf(day);
    return w - one > this.rowsN - 3 ? w - 1 : one;
  }
  /** The week or the month. */
  far(yes: boolean) {
    if (yes && this.n.to < 5) this.n.go(this.many), this.shut.go(this.many < 7 ? 1 : 0), this.col.go(1), this.at.go(this.begin(this.day)), this.el.classList.add('wide');
    if (yes && !this.month && this.z.x < 0.98) {
      if (this.z.x < 0.02) this.top.jump(this.first(this.day));
    } else if (!yes && this.month) {
      // One goes back to the week one was looking at, not to the one one came from.
      const w = weekOf(this.day);
      const [a, b] = [this.top.to, this.top.to + this.rowsN - 1];
      if (w < a || w > b) this.day = monday(0) + Math.round(a + 1) * 7, this.week(this.day);
      this.at.jump(this.begin(this.day));
    }
    this.month = yes;
    this.z.go(yes ? 1 : 0);
    this.scale.go(yes ? this.steps.length : this.steps.indexOf(this.views));
    this.head = '';
    // From the month to a few days one goes past the week.
    if (!yes && this.views < 7) after(calm() ? 0 : 200, () => this.own && !this.month && this.wide(this.views, true));
    this.wake();
  }
  look_(i: number): void {
    if (i > this.steps.length) return this.list(true);
    this.list(false, i);
    if (i === this.steps.length) return this.far(true);
    this.onphone ? (set.few = this.steps[i] as 1) : (set.views = this.steps[i] as 1);
    keep();
    this.month ? this.far(false) : this.wide(this.views, true);
  }
  /** Follows a finger to the side: the day it is about is the one that is nearest. */
  slide(x: number) {
    this.at.jump(x);
    const n = this.n.to;
    // In a week it stays the same day of it, so that nobody comes upon a weekend that is folded away.
    const day = n < 2 ? Math.round(x) : n > 4 ? this.day + 7 * Math.round((x - this.begin(this.day)) / 7) : clamp(this.day, Math.round(x), Math.round(x) + n - 1);
    if (day !== this.day) (this.day = day), this.week(day);
    this.head = '';
    this.wake();
  }
  /** Follows two fingers from a single day to the month: 0 one day, 1 three, 2 the week, 3 the month. */
  zoom(l: number) {
    const a = clamp(l);
    const b = clamp(l - 1);
    const z = clamp(l - 2);
    const { many } = this;
    this.n.jump(1 + 2 * a + (many - 3) * b);
    this.shut.jump(many < 7 ? b : 0);
    this.col.jump(a);
    if (z > 0 && this.z.x < 0.001) this.top.jump(this.first(this.day));
    if (z > 0) this.month = true;
    else if (this.month) (this.month = false), this.at.jump(this.begin(this.day));
    this.z.jump(z);
    this.at.jump(mix(this.day, this.begin(this.day), b));
    this.scale.between(l - Math.min(2, Math.floor(l)), Math.min(2, Math.floor(l)));
    this.head = '';
    this.wake();
  }
  /** So many days. `own`: it has the window for itself. */
  wide(days: number, own = false, now = false) {
    const was = this.n.to;
    const came = own && !this.own;
    const lists = own && set.list;
    if (lists) (this.month = false), (days = this.onphone ? 1 : 7);
    if (own && this.month) days = 7;
    if (days > 4) days = this.many;
    this.own = own;
    // Whoever doesn't see it yet doesn't have to see it turn.
    if (lists !== this.listed) this.turns(lists, now || this.el.style.visibility !== 'visible');
    this.n.go(days);
    this.shut.go(days === 5 ? 1 : 0);
    this.col.go(days > 1 ? 1 : 0);
    // A week begins with its first day, a few days with the one it is about.
    this.at.go(days > 4 ? this.begin(this.day) : days > 1 && was > 1 && was < 5 ? Math.round(this.at.to) : this.day);
    if (!own && this.month) (this.month = false), this.z.go(0);
    this.z.go(this.month ? 1 : 0);
    if (this.month) this.top.jump(this.first(this.day));
    if (now) for (const s of [this.n, this.at, this.col, this.shut]) s.jump(s.to);
    this.head = '';
    for (const [cls, on] of [['wide', days > 1], ['own', own], ['beside', !own]] as const) this.el.classList.toggle(cls, on);
    const says = own ? t('look.cal.beside') : t('look.cal.large');
    this.grow.title = `${says}  0`;
    this.grow.setAttribute('aria-label', says);
    delete this.grow.dataset.tag;
    this.zoned();
    if (came) this.scale.go(lists ? this.steps.length + 1 : this.month ? this.steps.length : this.steps.indexOf(this.views), true);
    this.wake();
  }
  /** How wide the head is with all there is in it, and then without one thing after the other. */
  private takes: number[] = [];
  private measures() {
    const { classList: c } = this.el;
    const parts = [this.title, this.sub, ...this.right.children] as HTMLElement[];
    // On its way out from beside the mail it is still narrow, and has only a few of them.
    const few = c.contains('few');
    c.remove('few', ...GOES);
    this.takes = GOES.map((k) => {
      const all = parts.map((el) => el.offsetWidth).filter(Boolean);
      const gap = parseFloat(getComputedStyle(this.right).columnGap);
      c.add(k);
      return all.reduce((a, b) => a + b + gap, 34 - gap);
    });
    c.toggle('few', few);
  }
  onlist = (_: boolean) => {};
  /** How high it will be when it has the window for itself. */
  room = () => this.view;
  /** One came into the list from the month. */
  private wasMonth = false;
  /** Only what there is, or the hours it is in. Whoever doesn't say where to goes back to where they were. */
  list(on: boolean, into?: number): void {
    if (on === this.listed) return;
    if (on) this.wasMonth = this.month;
    else if (into === undefined && this.wasMonth) return this.look_(this.steps.length);
    const to = into ?? this.steps.indexOf(this.views);
    set.list = on;
    keep();
    if (on && this.month) {
      this.z.go(0);
      // It goes on with the month one was looking at.
      const w = weekOf(this.day) - this.top.to;
      if (w < 0 || w > this.rowsN - 1) (this.day = this.one(dateOf(monday(0) + (Math.round(this.top.to) + 2) * 7 + 3))), this.week(this.day);
    }
    // To the month everything goes from its line right away.
    if (!on && to === this.steps.length) this.turns(false), this.n.go(this.many), this.col.go(1), this.at.jump(this.begin(this.day)), this.el.classList.add('wide');
    else this.wide(this.views, true);
    this.scale.go(on ? this.steps.length + 1 : to);
  }
  /** A finger, or the way it goes on after it. */
  roll(y: number) {
    this.aims = false;
    this.ly.jump(y);
    this.wake();
  }
  /** Everything goes from where it is just now to where it belongs from now on. */
  private turns(on: boolean, now = false) {
    this.listed = on;
    for (const s of this.slips.values()) (s.was = { ...s.box, y: s.box.y - (s.frame.parentElement === this.long ? this.band.x : 0), o: s.o }), this.stack(s);
    this.el.classList.add('en-route');
    this.way.jump(0).go(1);
    this.f.go(on ? 1 : 0);
    this.near_();
    if (on) {
      const { at } = this.lines_;
      for (const [id, s] of this.slips) s.line.jump(at.get(id)?.y ?? -1);
      this.ly.jump(Math.max(0, this.goal(this.day)));
      this.aims = true;
    } else if (!this.month) {
      const next = this.day ? this.book.day(this.day).all.find((e) => !e.allDay)?.from ?? 9 * 60 : NOW;
      this.see(next - 30, next + 90, true);
      this.sy.jump(this.sy.to);
    }
    if (now || calm()) this.way.jump(1), this.f.jump(on ? 1 : 0), this.lands();
    // What is taken out of it to be looked at says the same there.
    document.documentElement.classList.toggle('listed', on);
    this.onlist(on);
  }
  /** From far away its slips say less. On the way into the list they say everything from the start. */
  private near_() {
    this.el.classList.toggle('far-off', this.z.x > 0.5 && !this.listed);
    this.el.classList.toggle('seven', this.n.x > 4.6 && !this.listed);
  }
  /** On its way every slip is made of paper: the day one is at lies on top, the others come out from under it. */
  private stack(s: Slip) {
    s.above(9 - Math.min(8, Math.abs(s.ev.day - this.day)));
  }
  /** Everything is where it belongs. */
  private lands() {
    for (const s of this.slips.values()) (s.was = null), (s.comes = false), s.above(0);
    this.el.classList.remove('en-route');
  }
  /** A week begins with another day, or it has its weekend now, or not. */
  weekly() {
    this.cells = [];
    this.week(this.day);
    if (this.n.to > 4) this.n.go(this.many), this.shut.go(this.many < 7 ? 1 : 0), this.month ? this.at.jump(this.begin(this.day)) : this.at.go(this.begin(this.day));
    this.head = '';
    this.wake();
  }
  /** Goes to where something is, and lets everything else step back. */
  point(ev: Note | null, home = true) {
    this.it = ev ? whole(ev.id) : null;
    this.book.haunt(ev?.ghost ? ev : null);
    this.el.classList.toggle('points', !!ev);
    for (const [id, s] of this.slips) s.el.classList.toggle('it', whole(id) === this.it);
    if (ev) {
      this.show(ev.day, false);
      if (!ev.allDay) this.see(ev.from, ev.to);
    } else if (home && !this.own) this.show(0);
    this.wake();
  }
  /** Lets the appointments with somebody stand out, and the days they are on. */
  look(id: Id | null) {
    const with_ = (e: Note) => !e.rest && !e.task && !!id && e.who.includes(id);
    // With somebody one never meets, the calendar stays as it is.
    const some = !!id && this.cells.some((c) => this.book.day(c.day).all.some(with_));
    this.el.classList.toggle('looks', some);
    this.among(some ? with_ : null);
    if (!some) return;
    this.el.style.setProperty('--who', people[id!].colour);
    for (const c of this.cells) c.el.classList.toggle('theirs', this.book.day(c.day).all.some(with_));
  }
  see(from: number, to: number, always = false) {
    if (this.listed) {
      const l = this.it ? [...this.lines_.at.values()].find((x) => whole(x.key) === this.it) : null;
      const view = this.view - this.under_;
      if (l && (l.y < this.ly.to + 20 || l.y + l.h > this.ly.to + view - 20)) (this.aims = true), this.ly.go(clamp(l.y - view * 0.3, 0, this.max), [17, 1]);
      return this.wake();
    }
    const [a, b] = [(from / 60) * this.hh, (to / 60) * this.hh];
    const s = this.sy.to;
    // The night is only shown when something is in it.
    const dawn = 7 * this.hh - 12;
    const view = this.view - this.under_;
    const to_ = (a + b) / 2 - view * 0.42;
    if (always || a < s + 40 || b > s + view - 30) this.sy.go(clamp(to_ < dawn && a > dawn && b < dawn + view - 60 ? dawn : to_, 0, this.max), [17, 1]);
    this.wake();
  }
  /** The keys are at it: it comes into sight. */
  sees(el: HTMLElement) {
    if (this.long.contains(el)) return;
    const s = this.listed ? this.ly : this.sy;
    const goes = this.month ? 0 : s.to - s.x;
    const [a, b] = [el.getBoundingClientRect(), this.field.getBoundingClientRect()];
    const [up, low] = [a.top - goes - b.top - 40, a.bottom - goes - b.bottom + this.under_ + 18];
    const by = up < 0 ? up : low > 0 ? Math.min(low, up) : 0;
    if (!by) return;
    if (this.month) this.top.go(Math.round(this.top.to) + Math.sign(by));
    else (this.aims = false), s.go(clamp(s.to + by, 0, this.max), [26, 1]);
    this.wake();
  }
  private laid = new Set<Id>();
  /** Somebody has just put this one down with their own hand. */
  lay(id: Id) {
    this.laid.add(id);
    after(400, () => this.laid.delete(id));
    this.wake();
  }
  /** What one sees of an appointment. Of one that lasts for weeks it is the first piece in sight. */
  slip(id: Id | null | undefined): Slip | undefined {
    if (!id) return undefined;
    const s = this.slips.get(id);
    if (s) return s;
    const w = whole(id);
    let best: Slip | undefined;
    for (const [k, x] of this.slips) if (whole(k) === w && !x.ev.tail && (!best || x.o > best.o)) best = x;
    return best;
  }
  /** Where a slip will be in the window. */
  spot(day: number, from: number) {
    const at = Math.round(this.at.to);
    const p = this.n.to > 1 ? 1 : 0;
    const gut = 46 + this.zone.to * 44;
    const dw = (this.w - gut - mix(12, 0, p)) / this.n.to;
    return { x: this.x + gut + (day - at) * (dw + mix(24, 0, p)) + 20, y: this.y + HEAD + this.weekH + this.band.to + (from / 60) * this.hh - this.sy.to + 20, s: 0.5 };
  }
  /** Which day of the week above the hours is under a point of the window. */
  dayAt(px: number, py: number) {
    if (this.wideNow || py > this.y + HEAD + this.weekH || py < this.y + HEAD - 6) return null;
    return this.cells.find((c) => { const r = c.el.getBoundingClientRect(); return px >= r.left && px < r.right; })?.day ?? null;
  }
  /** Which day and which minute there is under a point of the window. `lies`: when it has stopped moving. */
  /** `up`: also where there is no hour, in the row for what takes all day. */
  under(px: number, py: number, lies = false, up = false) {
    // In the list nothing is at an hour.
    if (this.listed) return null;
    const x = px - this.x;
    const y = py - this.y - HEAD - mix(this.weekH, this.steps.length > 2 ? 26 : WEEK, this.steps.length > 2 ? this.z.x : 0) - this.band.x;
    if (x < 0 || x > this.w || y < -(up ? Math.max(20, this.band.x + 6) : 20) || y > this.view + 40) return null;
    const c = clamp((x - this.gut) / (this.dw + mix(24, 0, this.p)), 0, this.n.x - 0.001);
    if (this.month) return { day: this.begin(monday(0) + Math.floor(this.top.x + clamp(y, 0, this.view - 1) / this.rowH(1)) * 7) + Math.floor(c), min: 0, y };
    return { day: Math.floor((lies ? this.at.to : this.at.x) + c + 0.0001), min: ((y + this.sy.x - 8) / this.hh) * 60, y };
  }
  step(dt: number) {
    for (const s of [this.at, this.n, this.col, this.sy, this.z, this.top, this.band, this.zone, this.weeks, this.shut, this.f, this.way, this.ly]) s.step(dt);
    const lies = this.way.x === 1 && this.way.v === 0;
    let live = ![this.shut.still(0.0005), this.f.still(0.001), this.way.still(0.0008), this.ly.still(0.05), this.zone.still(0.001), this.weeks.still(0.001), this.col.still(0.0005), this.at.still(0.0005), this.n.still(0.0005), this.sy.still(0.05), this.z.still(0.0005), this.top.still(0.0005), this.band.still(0.05)].every(Boolean);
    if (!lies && this.way.x === 1 && this.way.v === 0) this.lands(), (live = true);
    for (const s of this.slips.values()) if (s.step(dt)) live = true;
    return (Slip.waits = this.agenda.step(dt) || live);
  }
  private text() {
    const day = this.day;
    const d = dateOf(day);
    // The list says beside everything which day it is, above it stands the month one is in.
    const { listed } = this;
    const wide = this.wideNow || listed;
    const tight = this.w < (this.el.closest('.phone') ? 350 : 300);
    const many = this.n.to;
    const at = Math.round(this.at.to);
    const mon = this.month && wide;
    const mid = dateOf(listed ? day : mon ? monday(0) + (Math.round(this.top.x) + 2) * 7 + 3 : many > 4 || !wide ? monday(day) + 3 : at + (many >> 1));
    // It begins with the week of the first: then it is this month. Otherwise it is the time around today.
    const own = !mon || weekOf(this.one(mid)) === Math.round(this.top.x);
    const low = dateOf(monday(0) + Math.round(this.top.x) * 7 + 6);
    const id = `${day} ${many} ${tight} ${mid.getTime()} ${own} ${at} ${this.listed}`;
    if (id === this.head) return;
    this.head = id;
    this.takes = [];
    const title = wide ? (own || low.getMonth() === mid.getMonth() ? MONTHS[mid.getMonth()] : this.w < 500 ? `${MONTH3[low.getMonth()]} – ${MONTH3[mid.getMonth()]}` : `${MONTHS[low.getMonth()]} – ${MONTHS[mid.getMonth()]}`) : day === 0 || day === 1 || day === -1 ? dayName(day) : tight ? (monday(day) !== monday(0) ? date1(day) : DAY3[weekday(day)]) : DAYS[weekday(day)];
    if (this.title.textContent !== title) this.title.textContent = title;
    const [y0, y1] = [own ? mid.getFullYear() : low.getFullYear(), mid.getFullYear()];
    this.sub.textContent = wide ? (y0 === y1 ? `${y1}` : this.w < 500 ? `${y0}–${String(y1).slice(-2)}` : `${y0}–${y1}`) : dateFormat({ day: 'numeric', month: tight ? 'short' : 'long' }).format(d);
    for (const c of this.cells) c.el.classList.toggle('on', (listed || !wide) && c.day === day);
    const away = listed ? Math.abs(day) > 2 : wide ? (this.month ? weekOf(0) < this.top.to || weekOf(0) > this.top.to + this.rowsN - 1 : at > 0 || at + many <= 0) : day !== 0;
    // Beside the mail and on a phone the days of the week lead back to today as well.
    const strays = wide || (this.own && !this.onphone) ? away : monday(day) !== monday(0);
    this.home.classList.toggle('on', strays);
    this.el.classList.toggle('strays', strays);
    this.el.classList.toggle('gone', !wide && (!this.own || this.onphone) && monday(day) !== monday(0));
    // The week below says which date it is, so the longest names may stand alone.
    this.el.classList.toggle('dateless', !wide && tight && (day === 1 || day === -1));
    this.dim = (n: number) => (own && mon ? dateOf(n).getMonth() !== mid.getMonth() : n < 0);
    for (const [n, el] of this.nums) el.classList.toggle('other', this.dim(n));
  }
  /** How much of the hours one sees. */
  free = 1;
  /** How far down the line for now is. */
  nowAt = 0;
  draw(x: number, y: number, w: number, high: number): boolean {
    this.x = x;
    this.y = y;
    this.w = w;
    const s = this.el.style;
    s.transform = `translate3d(${(x - this.off.x).toFixed(2)}px,${(y - this.off.y).toFixed(2)}px,0)`;
    say(this.el, 'width', `${w.toFixed(1)}px`);
    say(this.el, 'height', `${high.toFixed(1)}px`);
    say(this.el, 'visibility', w > 20 ? 'visible' : 'hidden');
    // Pushed to the side it goes before there is no room for it any more.
    say(this.el, 'opacity', w < 160 ? smooth(50, 160, w).toFixed(3) : '');
    if (w <= 20) return false;
    // Everything in it lies on something as large as the window: so the days can get wider without the hours being painted anew.
    if (this.bedW !== win.w) (this.bedW = win.w), (this.takes = []), say(this.bed, 'width', `${win.w}px`);
    say(this.bed, 'height', `${win.h}px`);
    say(this.top_el, 'width', `${w.toFixed(1)}px`);
    this.el.classList.toggle('few', w < 390);
    this.near_();
    const z = this.z.x;
    const p = smooth(0, 1, this.p);
    if (p < 1) this.leaves[1].style.translate = `${(w - 15).toFixed(1)}px 0`;
    // 0: every hour is there, 1: only what is in them.
    const f = this.f.x;
    // How far everything is on its way from where it was before.
    const go = this.way.x;
    const goes = go !== 1 || this.way.v !== 0;
    const first = Math.floor(this.at.x) - (this.shut.x > 0.0005 ? 2 : 0);
    let all = 0;
    // Side by side everything has a line of its own through the week. A day alone has no gaps.
    const alone = this.n.to < 2 && !this.month;
    const rowsOf = (d: number) => { const k = this.book.day(d); return alone ? k.all.map((_, i) => i) : k.rows; };
    const whole_ = (d: number) => { const k = this.book.day(d); const at = rowsOf(d); return k.all.reduce((n, e, i) => (e.allDay ? Math.max(n, at[i] + 1) : n), 0); };
    for (let d = Math.round(this.at.to); d < Math.round(this.at.to + this.n.to); d++) all = Math.max(all, whole_(d));
    // Half a page is for the hours.
    const lines = this.el.closest('.phone') ? 4 : 3;
    if (all <= lines) this.spread = false;
    const hand = this.steps.length > 2;
    this.band.go(this.month || this.half || this.listed ? 0 : Math.max(hand && this.zone.to ? 24 : 0, Math.min(this.spread ? 9 : lines, all) * 24 + (all ? 4 : 0)));
    const topY = HEAD + mix(mix(this.weekH, WEEK, p), 26, z) + this.band.x;
    const there = this.weekH < WEEK && p < 1 ? mix(smooth(0.45, 1, this.weekH / WEEK), 1, p) : 1;
    this.days.style.opacity = there < 1 ? String(there) : '';
    // What isn't seen isn't in anybody's way either.
    this.days.style.visibility = there < 0.02 ? 'hidden' : '';
    this.view = high - topY;
    Slip.low = this.view + this.band.x + 8;
    this.above = topY;
    this.field.style.transform = `translate3d(0,${topY.toFixed(2)}px,0)`;
    // As high as it can be: what is too much of it lies below the edge.
    say(this.field, 'height', `${win.h}px`);
    const { dw, X, Y } = this;
    // The list, where it begins, and which day one is at in it
    const some = this.listed || f > 0.001 ? this.lines_ : null;
    const span = Math.min(w - this.gut - 12, LIST);
    const left = Math.max(0, (w - this.gut - 12 - span) / 2);
    if (this.listed && !goes) {
      if (this.ly.x !== this.ly.to || this.ly.v) void 0;
      else this.aims = false;
      const d = this.aims ? this.day : some!.day(this.ly.x + 12);
      if (d !== this.day) (this.day = d), this.week(d), this.n.to > 4 && this.at.go(this.begin(d)), (this.head = '');
    }
    this.text();
    if (this.own && !this.onphone) {
      if (!this.takes.length) this.measures();
      GOES.forEach((k, i) => this.el.classList.toggle(k, w < this.takes[i]));
    } else for (const k of GOES) this.el.classList.toggle(k, k === 'some' ? w < 1080 : k === 'tight' && w < 800);
    const wk = weekOf(this.day);
    const settled = z > 0.999;
    this.cells.forEach((c, i) => {
      const pad = w < 240 ? 6 : 10;
      const cx = X(c.day);
      const part = this.part(c.day);
      // In the month every week lies below the other, and there the next one has its own numbers.
      const o = mix(i < 7 ? 1 : 0, cx > this.gut - dw * 0.55 && cx < w - dw * 0.45 && (i < 7 || z < 0.002) ? part : 0, p);
      c.el.style.opacity = o > 0.999 ? '' : o.toFixed(3);
      c.el.style.visibility = o < 0.01 ? 'hidden' : '';
      // What stands in the middle of a box that grows only has to be moved: the box itself grows in a few steps.
      const cw = mix((w - 2 * pad) / 7, dw * part, p);
      const box = Math.abs(cw - c.w) > 0.3 ? Math.ceil(cw / 64) * 64 : cw;
      c.w = cw;
      c.el.style.transform = `translate3d(${(mix(pad + (i * (w - 2 * pad)) / 7, cx, p) + (cw - box) / 2).toFixed(2)}px,0,0)`;
      c.el.style.width = `${box.toFixed(1)}px`;
      // From further away the numbers go down into their days.
      c.b.style.transform = z > 0.001 ? `translate3d(0,${(z * (topY - HEAD - 18 + this.top_(wk) + 4)).toFixed(2)}px,0)` : '';
      c.b.style.visibility = settled ? 'hidden' : '';
      if (dateOf(c.day).getDate() === 1) {
        const says = p > 0.5 && z > 0.3 ? date1(c.day) : '1';
        if (c.b.textContent !== says) c.b.textContent = says;
      }
    });
    this.days.style.setProperty('--dots', String(clamp(1 - p * 3)));
    this.long.style.transform = `translate3d(0,${(topY - this.band.x).toFixed(2)}px,0)`;
    this.long.style.height = `${this.band.x.toFixed(1)}px`;
    // Beyond the edge of the window nothing has to be cut off. A weekend that is folded away leaves a crease there.
    const crease = CREASE * this.shut.x * p;
    const edge = `${(crease > 0.05 ? this.bedW - w + crease : 0).toFixed(1)}px`;
    say(this.long, 'clipPath', goes ? 'inset(0px 0px -3000px)' : `inset(0px ${edge} 0px ${this.gut.toFixed(0)}px)`);
    say(this.sheet, 'clipPath', f > 0.001 ? '' : `inset(0px ${edge} 0px ${this.gut.toFixed(0)}px)`);
    // The other clock, and the numbers of the weeks
    const zo = this.zone.x;
    const we = this.weeks.x;
    const beside = clamp(1 - z * 2.6) * (1 - f);
    this.hours.style.setProperty('--gut', `${this.gut.toFixed(1)}px`);
    this.hours.style.setProperty('--zone', String(smooth(0.3, 1, zo)));
    this.there.style.opacity = String(smooth(0.3, 1, zo) * beside);
    // The other place stands right above its hours, the number of the week beside the days. Where nothing lasts all day they would meet.
    this.wk.style.transform = `translate3d(0,${(HEAD + mix(WEEK - 21, 40, p) - 15 * zo).toFixed(1)}px,0)`;
    this.there.style.transform = `translate3d(0,${(topY - 20).toFixed(1)}px,0)`;
    this.wk.style.opacity = String(we * p * beside * (this.n.to > 4 ? 1 : 0));
    this.wk.style.width = `${this.gut.toFixed(0)}px`;
    const no = we > 0.01 ? t('calendar.weekShort', { week: weekNo(this.day) }) : '';
    if (this.wk.textContent !== no) this.wk.textContent = no;
    // What is free goes into the creases between, hour by hour, and only then it is gone.
    const hours = clamp(1 - z * 2.6) * (1 - smooth(0.55, 0.97, f));
    this.free = hours;
    this.hours.style.opacity = String(hours);
    this.hours.style.visibility = hours < 0.01 ? 'hidden' : '';
    if (hours > 0)
      this.rules.forEach((el, i) => {
        const y = Y(i * 60) * mix(1, 0.72, z);
        el.style.transform = `translate3d(0,${(some ? mix(y, some.of(this.day, i * 60) - this.ly.x, f) : y).toFixed(2)}px,0)`;
      });
    this.lines.forEach((el, i) => {
      const at = X(first + i);
      const on = this.p > 0.02 && f < 0.6 && i > 0 && at > this.gut + 2 && at < w - 4 && this.part(first + i) > 0.5;
      el.style.visibility = on ? 'visible' : 'hidden';
      if (on) (el.style.transform = `translate3d(${at.toFixed(2)}px,0,0)`), (el.style.opacity = f > 0 ? String(1 - smooth(0, 0.5, f)) : '');
    });
    const low = Math.floor(this.top.x);
    this.bars.forEach((el, i) => {
      const at = this.top_(low + i);
      const on = z > 0.01 && at > 1 && at < this.view;
      el.style.visibility = on ? 'visible' : 'hidden';
      if (on) (el.style.transform = `translate3d(0,${at.toFixed(2)}px,0)`), (el.style.opacity = String(smooth(0, 0.5, z))), say(el, 'width', `${(w - 16).toFixed(1)}px`);
      if (on) (el.dataset.no = we > 0.5 ? String(weekNo(monday(0) + (low + i) * 7)) : '');
    });
    // The numbers of all the other weeks
    const kept = new Set<number>();
    if (z > 0.01)
      for (let k = low; k <= low + this.rowsN; k++) {
        const at = this.top_(k);
        if (at > this.view || at < -this.rowH() || (k === wk && !settled)) continue;
        for (let i = 0; i < 7; i++) {
          const d = monday(0) + k * 7 + i;
          const part = this.part(d);
          if (part < 0.05) continue;
          kept.add(d);
          let el = this.nums.get(d);
          if (!el) {
            const date = dateOf(d);
            el = h(`b.num${d === 0 ? '.today' : ''}`, { 'data-day': d }, h('span', null, date.getDate() === 1 ? date1(d) : date.getDate()));
            el.classList.toggle('other', this.dim(d));
            this.nums.set(d, el);
            this.sheet.append(el);
          }
          el.style.transform = `translate3d(${X(d).toFixed(2)}px,${(at + 4).toFixed(2)}px,0)`;
          el.style.width = `${(dw * part).toFixed(1)}px`;
          el.style.opacity = String((k === wk ? 1 : smooth(0.05, 0.5, z)) * part);
        }
      }
    for (const [d, el] of this.nums) if (!kept.has(d)) el.remove(), this.nums.delete(d);
    this.weekends(low, wk);
    // The slips
    const fits = Math.max(1, Math.floor((this.rowH(1) - 34) / CHIP));
    const seen = new Set<Id>();
    const more = new Set<number>();
    const over = new Set<number>();
    let made = false;
    const came = new Set<Id>();
    const get = (ev: Note, l: Lay | null, i: number, key = ev.id, piece: Piece | null = null) => {
      let t = this.slips.get(key);
      // In the hand it goes over into another week, or it gets an hour: it stays the same slip.
      if (!t) for (const [k, s] of this.slips) if (!seen.has(k) && whole(k) === whole(key) && !s.ev.tail && !ev.tail && (s.held || k.includes('|') !== key.includes('|'))) {
        this.slips.delete(k);
        s.key = key;
        s.el.dataset.id = key;
        this.slips.set(key, (t = s));
        break;
      }
      seen.add(key);
      if (!t) {
        const fresh = this.book.fresh.has(whole(key));
        if (fresh) came.add(whole(key));
        t = new Slip(ev, key, l, i, fresh, piece);
        t.comes = goes && !fresh;
        if (goes) this.stack(t);
        made = true;
        t.el.classList.toggle('it', whole(key) === this.it);
        this.sheet.append(t.frame);
        this.slips.set(key, t);
      } else if (t.sit(ev, l, i, piece)) made = true;
      if (this.laid.has(whole(key))) t.lies();
      return t;
    };
    /** It is put down there, or it is still on its way from where it was. */
    const sit = (t: Slip, x: number, y: number, wide: number, tall: number, o: number, chip: boolean) => {
      const a = t.was;
      if (a && goes) {
        const from = a.y + (t.frame.parentElement === this.long ? this.band.x : 0);
        // What was only counted all lies in one place: it is seen when it has spread out, and no longer when it gathers there.
        const seen = a.o < 0.05 ? o * smooth(0.35, 0.85, go) : o < 0.05 ? a.o * (1 - smooth(0, 0.4, go)) : mix(a.o, o, clamp(go));
        t.put(mix(a.x, x, go), mix(from, y, go), mix(a.w, wide, go), Math.max(18, mix(a.h, tall, go)), seen, chip);
      } else if (t.comes && goes) t.put(x, y + (1 - go) * 70, wide, tall, o * smooth(0.3, 0.95, go), chip);
      else t.put(x, y, wide, tall, o, chip);
    };
    /** How many lines of a day one sees in the month, and in the room for what lasts all day. */
    const rooms = new Map<number, [number, number]>();
    const roomIn = (d: number) => {
      let n = rooms.get(d);
      if (!n) {
        const all = whole_(d);
        rooms.set(d, (n = [Math.max(-1, ...rowsOf(d)) >= fits ? fits - 1 : fits, this.spread || all <= lines ? all : lines - 1]));
      }
      return n;
    };
    /** A bar is there only if it has room on each of its days. */
    const least = (from: number, till: number, which: 0 | 1) => {
      let n = Infinity;
      for (let d = from; d < till; d++) n = Math.min(n, roomIn(d)[which]);
      return n;
    };
    const put = (d: number, k: number) => {
      const part = this.part(d);
      if (part < 0.02) return;
      const at = this.top_(k);
      const day = this.book.day(d);
      const rows = rowsOf(d);
      const own = (k === wk ? 1 : smooth(0.05, 0.55, z)) * part;
      let [cut, long] = [0, 0];
      day.all.forEach((ev, i) => {
        const row = rows[i];
        const e = smooth(0, 0.86, z);
        const room = dw * part - 7;
        if (ev.allDay) {
          const piece = pieceOf(ev, d);
          const [inMonth, inBand] = [least(piece.from, piece.till, 0), least(piece.from, piece.till, 1)];
          if (row >= inMonth) cut++;
          if (row >= inBand) long++;
          // It is one piece, however many days it goes through.
          if (seen.has(piece.key)) return;
          const t = get(ev, null, row, piece.key, piece);
          t.el.classList.toggle('came', piece.from > ev.day);
          t.el.classList.toggle('goes-on', piece.till <= (ev.until ?? ev.day));
          const up = z < 0.5;
          const into = up ? this.long : this.sheet;
          if (t.frame.parentElement !== into) into.append(t.frame);
          const x0 = X(t.day.x) + 4;
          const last = t.till.x - 1;
          const wide = X(last) + dw * this.part(Math.round(last)) - x0;
          t.stick(up ? clamp(this.gut + 2 - x0, 0, Math.max(0, wide - 40)) : 0);
          if (up) sit(t, x0, t.nth.x * 24, wide - 5, 21, own * clamp(1 - z * 2.2) * (t.held ? 1 : clamp(inBand - t.nth.x)), true);
          else sit(t, x0, at + 32 + t.nth.x * CHIP, wide - 4, CHIP - 2, own * smooth(0.5, 0.9, z) * (row >= inMonth && !t.held ? 0 : 1), true);
          return;
        }
        const many = roomIn(d)[0];
        if (row >= many) cut++;
        const t = get(ev, day.lay.find((q) => q.ev === ev)!, row);
        // It has an hour now: it comes down from where the whole days lie.
        if (t.frame.parentElement !== this.sheet && !(goes && t.was)) this.sheet.append(t.frame);
        const tall = ev.rest ? 22 : Math.max(22, ((Math.min(1440, t.to.x) - t.from.x) / 60) * this.hh - 2);
        const x0 = X(t.day.x) + 4 + t.lane.x * room;
        const y0 = Y(t.from.x) + 1;
        const hid = row >= many ? 1 - smooth(0.35, 0.8, z) : 1;
        // While it is held it is where the hand is, also between two weeks.
        const line = t.held ? this.top_(weekOf(Math.round(t.day.x))) : at;
        // From further away what is left of the night before is only told once, where it began.
        sit(t, mix(x0, X(t.day.x) + 4, e), mix(line + y0, line + 32 + t.nth.x * CHIP, e), mix(Math.max(18, t.part.x * room - 2), dw * part - 8, e), mix(tall, CHIP - 2, e), own * hid, e > 0.6);
      });
      if (long && z < 0.4 && !goes) {
        over.add(d);
        let el = this.over.get(d);
        if (!el) this.over.set(d, (el = h('button.long-more', { type: 'button', onclick: () => ((this.spread = true), this.wake()) }))), this.long.append(el);
        const says = t('calendar.monthGrid.more', { count: long });
        if (el.textContent !== says) el.textContent = says;
        el.style.transform = `translate3d(${(X(d) + 4).toFixed(2)}px,${(lines - 1) * 24}px,0)`;
        el.style.opacity = String(own * clamp(1 - z * 2.6));
      }
      if (cut && z > 0.4) {
        more.add(d);
        let el = this.rest.get(d);
        if (!el) this.rest.set(d, (el = h('small.more', { 'data-day': d }))), this.sheet.append(el);
        const says = t('calendar.monthGrid.more', { count: cut });
        if (el.textContent !== says) el.textContent = says;
        el.style.transform = `translate3d(${(X(d) + 12).toFixed(2)}px,${(at + 32 + (fits - 1) * CHIP).toFixed(2)}px,0)`;
        el.style.opacity = String(smooth(0.6, 1, z) * part);
      }
    };
    if (this.listed) {
      const down = this.ly.x;
      const line = (l: Line) => {
        const t = get(l.ev, l.lay, l.i, l.key, l.ev.allDay ? pieceOf(l.ev, l.d) : null);
        t.stick(0);
        if (t.line.x < 0) t.line.jump(l.y);
        else if (t.line.to !== l.y) t.line.go(l.y), (made = true);
        // What lasts all day comes down out of its band, and only there it lies among the others.
        const up = goes && !!t.was && t.frame.parentElement === this.long;
        if (!up && t.frame.parentElement !== this.sheet) this.sheet.append(t.frame);
        sit(t, left + this.gut + 4, t.line.x - down + (up ? this.band.x : 0), span - 9, l.h, 1, l.h < 40);
      };
      for (const b of some!.seen(down - 70, down + this.view + 70)) b.lines.forEach(line);
      // Whatever was there before goes to its line, also if one doesn't see that from here.
      if (goes) for (const [id, t] of this.slips) if (t.was && !seen.has(id) && some!.at.has(id)) line(some!.at.get(id)!);
    } else if (z < 0.002 || !this.wideNow) {
      for (let d = first; d <= Math.ceil(this.at.x + this.n.x) + (this.shut.x > 0.0005 ? 2 : 0); d++) if (X(d) < w && X(d + 1) > this.gut) put(d, wk);
    } else
      for (let k = low; k <= low + this.rowsN; k++) {
        const at = this.top_(k);
        if (at > this.view || at < -this.rowH()) continue;
        for (let i = 0; i < 7; i++) put(monday(0) + k * 7 + i, k);
      }
    some ? some.draw(this.ly.x, this.view, left, this.gut, f) : this.agenda.draw(0, 0, 0, 0, 0);
    for (const id of came) this.book.fresh.delete(id);
    const parts = new Set<Id>();
    for (const [id, t] of this.slips)
      if (!seen.has(id) && !t.held) {
        // What has no place there any more goes out while the others go to theirs.
        if (goes && go < 0.98 && t.was && !this.book.left.has(whole(id))) {
          const a = t.was;
          t.put(a.x, a.y + (t.frame.parentElement === this.long ? this.band.x : 0) + go * 46, a.w, a.h, a.o * (1 - smooth(0, 0.5, go)), a.h < 27);
          continue;
        }
        // What was taken away gets small and is gone. What is only on another day just isn't there.
        if (this.book.left.has(whole(id)) && parts.add(whole(id)) && !calm()) t.frame.animate([{ scale: '1', opacity: 1 }, { scale: '.86', opacity: 0 }], { duration: 170, easing: 'ease-in', fill: 'forwards' }).onfinish = () => t.frame.remove();
        else t.frame.remove();
        this.slips.delete(id);
      }
    for (const id of parts) this.book.left.delete(id);
    for (const [d, el] of this.rest) if (!more.has(d)) el.remove(), this.rest.delete(d);
    for (const [d, el] of this.over) if (!over.has(d)) el.remove(), this.over.delete(d);
    // Now
    const nx = X(0);
    const here = nx + dw > this.gut && nx < w && (wk === 0 || z < 0.001);
    const on = f > 0.01 || (hours > 0 && here);
    this.nowAt = some ? mix(Y(NOW), some.now - this.ly.x, here ? f : 1) : Y(NOW);
    this.line.style.visibility = on ? 'visible' : 'hidden';
    if (on) {
      const [x0, w0] = [Math.max(this.gut, nx), Math.max(0, Math.min(w - 6, nx + dw) - Math.max(this.gut, nx))];
      const y1 = some ? some.now - this.ly.x : 0;
      const k = here ? f : 1;
      this.line.style.opacity = String(here ? mix(clamp(1 - z * 2.6), 1, f) : f);
      this.line.style.transform = `translate3d(${(left * k).toFixed(2)}px,${this.nowAt.toFixed(2)}px,0)`;
      this.line.style.setProperty('--x', `${mix(x0, this.gut + 4, k).toFixed(1)}px`);
      this.line.style.setProperty('--w', `${mix(w0, span - 9, k).toFixed(1)}px`);
      // Where the date stands there is no room for the time.
      this.line.firstElementChild!.classList.toggle('hid', f > 0.4 && !!some && Math.abs(y1 - some.date(this.ly.x) - 24) < 36);
      const says = clock(NOW).replace(/[\s\u202f][ap]\.?m\.?$/i, '');
      if (this.line.firstElementChild!.textContent !== says) this.line.firstElementChild!.textContent = says;
    }
    // An hour it would stand on gives way to it.
    const full = Math.round(NOW / 60);
    const gives = on && f < 0.4 && Math.abs(Y(full * 60) - this.nowAt) < 16 ? this.rules[full] : null;
    if (gives !== this.gives) {
      this.gives?.classList.remove('gives');
      gives?.classList.add('gives');
      this.gives = gives;
    }
    // Whether there is something that has only just begun to move
    return made || this.band.x !== this.band.to;
  }
  /** A weekend that is folded away leaves its edge, and on it one sees whether there is something. Pressed, it unfolds. */
  private weekends(low: number, wk: number) {
    const s = this.shut.x * this.p * (1 - smooth(0, 0.5, this.f.x));
    const z = this.z.x;
    const has = new Set<number>();
    if (s > 0.01)
      for (let k = z > 0.01 ? low : wk; k <= (z > 0.01 ? low + this.rowsN : wk); k++) {
        const at = z > 0.01 ? this.top_(k) : 0;
        if (at > this.view || at < -this.rowH()) continue;
        has.add(k);
        let c = this.creases.get(k);
        if (!c) {
          this.creases.set(k, (c = { el: h('button.crease', { type: 'button', title: t('look.cal.weekend'), 'aria-label': t('look.cal.weekend'), onclick: (e: Event) => { e.stopPropagation(); let d = monday(0) + k * 7 + 6; while (!ends(d)) d--; this.show(d - (set.starts ? 0 : 1)); } }), says: '' }));
          this.field.append(c.el);
        }
        const some = Array.from({ length: 7 }, (_, i) => monday(0) + k * 7 + i).filter(ends).flatMap((d) => this.book.day(d).all.filter((e) => !e.ghost));
        const says = some.map((e) => e.id).join();
        if (says !== c.says || !c.el.childElementCount) (c.says = says), c.el.replaceChildren(h('i', { html: I.back }), ...some.slice(0, 5).map((e) => h('u', { style: { '--c': e.who[0] === 'you' || !e.who.length || e.task ? 'rgb(var(--ink) / .4)' : people[e.who[0]].colour } })));
        const st = c.el.style;
        st.transform = `translate3d(${(this.w - (CREASE + 8 * z) * s).toFixed(2)}px,${at.toFixed(2)}px,0)`;
        st.height = `${this.rowH().toFixed(1)}px`;
        // While one goes from week to week it isn't there.
        st.opacity = String(s * (z > 0.01 ? (k === wk ? 1 : smooth(0.05, 0.55, z)) : 1 - clamp(Math.abs(this.c - this.C(this.begin(this.day))) * 4)));
      }
    for (const [k, c] of this.creases) if (!has.has(k)) c.el.remove(), this.creases.delete(k);
  }
}
