// The day. Folded it is the drop in the middle: what comes next, and below it the whole day as a small ruler. It is the
// calendar all the time, only seen from far away. Pulled up it is half a page, and the mail stays above it. Pulled up
// further it is the calendar, with everything that belongs to it. And where the phone itself unfolds it unfolds with it:
// then it has a page of its own beside the mail, until something is opened there.
import * as app from '../app';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { Seg } from '../kit/seg';
import { calm, now, run } from '../kit/clock';
import { Spring, clamp, mix, smooth } from '../kit/spring';
import type { Box } from '../kit/liquid';
import { face } from '../kit/face';
import { formatCount, intlLocale, type MessageKey } from '../../lib/i18n';
import { shape } from '../../lib/stores/shape.svelte';
import { NOW, clock, dated, people, t, today } from '../world';
import { colourOf, mine, type Note } from '../time/book';
import { WEEK } from '../time/time';
import { SIZE, deck } from './deck';
import { plan } from './plan';
import { tip, tips } from './tip';
import { safe } from './safe';
import { rubber, type Finger, type Grip } from './touch';
import { join } from '../time/note';

const { time, at } = app;
/** What the ruler shows of a day. The night isn't in it. */
const [DAWN, DUSK] = [7 * 60, 22 * 60];
/** Where the ruler begins in its column, and how far from its end it ends. */
const [TOP, LOW] = [66, 22];
/** Only the hour, without the half of the day it is in. */
const brief = (m: number) => clock(m).replace(/[^\p{Nd}:.]/gu, '');
const pct = (m: number) => clamp((m - DAWN) / (DUSK - DAWN)) * 100;

/** How many days one sees. In their column there is only room for the number. */
const SCALES: [MessageKey, number][] = [['calendar.view.day', 1], ['look.cal.three', 3], ['calendar.view.week', 7], ['calendar.view.month', 31]];

class Day {
  constructor() {
    SCALES.forEach(([name], i) => this.scales.button(i).setAttribute('aria-label', t(name)));
  }
  /** 0: folded, 1: half a page, 2: all of it. */
  readonly k = new Spring(0, [21, 0.9]);
  /** What is on the ruler swings after it, as something that weighs a little. */
  readonly q = new Spring(0, [21, 0.9]);
  private pulled = false;
  readonly scales = new Seg(SCALES.map(([name, n]) => [h('b', null, formatCount(n)), h('span', null, t(name))]), (i) => (app.at.place === 'calendar' || app.go('calendar'), time.look_(i)), 0);
  private icon = h('i.date-of', { html: I.calendar(today.getDate()) });
  private what = h('b');
  private when = h('small');
  /** One day after the other, as wide as the ruler each. */
  private reel = h('div.reel');
  private days = new Map<number, HTMLElement>();
  /** Which of them one sees. */
  readonly d = new Spring(0, [15, 0.94]);
  /** Whoever is about to be somewhere needs no calendar any more, only the door. */
  private door = h('button.join.push', { type: 'button', onclick: (e: Event) => (e.stopPropagation(), this.on?.link && join(this.on.link)) }, h('i', { html: I.video }), t('invite.join'));
  readonly strip = h('div.next-up', null, this.icon, h('div.next-words', null, this.what, this.when), h('div.ruler', null, this.reel), this.door);
  readonly solid = h('i.deepens');
  readonly el = h('section.day-sheet', { 'aria-label': t('sidebar.modeCalendar') }, this.solid, h('i.grab'), this.strip, tips);
  /** Something is just being put down on another day. So long it stays there. */
  private stay: { d: number; min: number; until: number; says: string } | null = null;
  private said = '';
  get half() {
    return this.k.to === 1;
  }
  /** Where it ends when half of the window is for the mail. */
  get mid() {
    return plan.mid;
  }
  /** 1: it has a page of its own. */
  readonly own = new Spring(0, [22, 0.94]);
  get rests() {
    return plan.stands || plan.pages > 2 || (plan.pages > 1 && !app.open.to);
  }
  /** Where it goes when nobody wants anything of it. */
  get home() {
    return this.rests ? 1 : 0;
  }
  /** Something has been opened on its page, or it has it back. */
  settles(now = false) {
    const own = this.rests;
    // Across two pages there is room for more than a day.
    const n = plan.pages > 2 && !app.open.to ? 3 : 1;
    if (own && at.place !== 'calendar' && time.n.to !== n) time.wide(n, false, now);
    if (own === !!this.own.to && !now) return;
    // Pulled up over a letter it stays when that is shut: then it gets the whole page.
    this.own.go(own ? 1 : 0);
    if (this.k.to < 2) this.open(own ? 1 : 0);
    time.half = this.k.to === 1 && !own;
    if (!now) return;
    this.own.jump(this.own.to), this.k.jump(this.k.to);
    if (this.k.to) this.seen(true);
    // It may be on its way still.
    this.unfolds(shape.angle);
    this.q.jump(clamp(this.k.x));
  }
  /** While the phone is being unfolded the day unfolds with it, and it folds with it again. As soon as the phone is held
      still it is there, however far that is. */
  unfolds(angle: number) {
    if (Number.isNaN(angle) || !this.rests || plan.stands || this.k.to > 1 || calm()) return;
    const k = smooth(26, 84, angle);
    if (k === this.k.x && !this.follows) return;
    if (!this.follows && k < 0.5) this.seen(true);
    this.follows = true;
    this.k.x - k > 0.5 || k - this.k.x > 0.5 ? this.k.jump(k) : this.k.go(k, [44, 1]);
    clearTimeout(this.still);
    this.still = window.setTimeout(() => ((this.follows = false), this.k.go(this.home, [21, 0.9]), app.wake()), 420);
    app.wake();
  }
  private follows = false;
  private still = 0;
  open(k: 0 | 1 | 2, v = 0) {
    // It opens fast and is there at once, it doesn't come driving in.
    this.k.go(k, k ? [k > 1 && this.k.x < 0.5 ? 17 : 21, 0.88] : [24, 0.94]);
    if (v) this.k.v = v;
    if (k === 1 && time.own) time.wide(1, false);
    if (k) time.half = k === 1 && !this.rests;
    if (k) this.seen();
    app.wake();
  }
  /** What one sees first is now, not the night. */
  private seen(sure = false) {
    if (this.k.x > 0.02 && !sure) return;
    const all = this.k.to > 1 || (this.rests && !plan.stands);
    time.view = at.H - (all ? safe.top : this.mid) - 130;
    time.under_ = at.H - deck.free('page') + 6 - (all ? 0 : 6);
    // Or what the letter above it is about.
    const it = time.it ? time.book.get(time.it) ?? time.book.ghost : null;
    if (it && it.day === time.day && !it.allDay) time.see(it.from, it.to, true);
    else if (!it) time.see(NOW - 60, NOW + 90, true);
    time.sy.jump(time.sy.to);
  }
  /** Half open: the lower half of the page, or all of the one that is its own. */
  private opened(): Box {
    const { page, last, mid, stands, pages } = plan;
    const { W, H } = at;
    const low: Box = { x: page.x + 6, y: mid, w: page.w - 12, h: H - 6 - mid, r: 34 };
    const k = this.own.x;
    if (k < 0.0005) return low;
    const x = stands ? 0 : pages > 2 ? mix(page.x, last.x, app.open.x) : page.x;
    const y = stands ? mid : 0;
    return { x: mix(low.x, x, k), y: mix(low.y, y, k), w: mix(low.w, W - x, k), h: mix(low.h, H - y, k), r: mix(34, 0, smooth(0.6, 1, k)) };
  }
  box(): Box {
    const m = deck.middle();
    const h = this.opened();
    const k = this.k.x;
    const a = clamp(k, -0.2, 1);
    const c = clamp(k - 1, 0, 1.2);
    const wide = smooth(0, 0.62, a);
    const top = mix(mix(m.y, h.y, a), 0, c);
    const low = mix(mix(m.y + m.h, h.y + h.h, smooth(0.1, 0.9, a)), at.H, clamp(c));
    const x = mix(mix(m.x, h.x, wide), 0, clamp(c));
    const right = mix(mix(m.x + m.w, h.x + h.w, wide), at.W, clamp(c));
    return { x, y: top, w: right - x, h: low - top, r: mix(mix(SIZE / 2, h.r ?? 0, clamp(a)), 0, smooth(0.82, 1, c)) };
  }
  /** How far it is open when its upper edge is there. */
  private of = (y: number) => {
    const m = this.shut;
    return y > this.mid ? 1 - (y - this.mid) / (m - this.mid) : 1 + (this.mid - y) / this.mid;
  };
  /** Where its upper edge is when one has pushed it down all the way. */
  private get shut() {
    return plan.side ? at.H - 60 : deck.middle().y;
  }
  /** From its column, and from its own page, it is pulled out to the side. So far one has to go for the next step. */
  private get reach() {
    return plan.pages > 1 ? plan.page.x * 0.8 : (plan.right - plan.left) * 0.46;
  }
  pull(way: 'x' | 'y' = 'y'): Grip {
    const aside = way === 'x';
    const k0 = this.k.x;
    const from = plan.mid + (1 - k0) * (k0 > 1 ? plan.mid : this.shut - plan.mid);
    const to = plan.side < 0 ? -1 : 1;
    this.seen();
    this.pulled = true;
    const half = () => {
      time.half = !this.rests && this.k.x < (time.half ? 1.35 : 1.2);
      app.wake();
    };
    return {
      move: (f) => {
        if (aside) {
          const k = k0 - (to * f.dx) / this.reach;
          const least = this.home;
          this.k.jump(k < least ? least + rubber(k - least, 0.24) : k > 2 ? 2 : k);
        } else {
          const y = from + f.dy;
          const m = this.shut;
          const k = this.of(y > m ? m + rubber(y - m, 60) : Math.max(0, y));
          this.k.jump(this.rests && k < 1 ? 1 - rubber(1 - k, 0.2) : k);
        }
        half();
      },
      end: (f) => this.let(f, aside),
      stop: (f) => this.let(f, aside),
    };
  }
  private let(f: Finger, aside = false) {
    this.pulled = false;
    const k = this.k.x;
    const v = aside ? (plan.side < 0 ? f.vx : -f.vx) : -f.vy;
    let to = v > 1500 ? 2 : v < -1300 ? 0 : v > 260 ? Math.min(2, Math.floor(k + 0.06) + 1) : v < -260 ? Math.max(0, Math.ceil(k - 0.06) - 1) : k < 0.42 ? 0 : k < 1.42 ? 1 : 2;
    // Where there is no half, it is all of it or nothing.
    if (to === 1 && !plan.halves && !this.rests) to = v > 0 || (!v && k > 0.8) ? 2 : 0;
    const speed = v / Math.max(1, aside ? this.reach : k > 1 ? this.mid : this.shut - this.mid);
    this.to(Math.max(to, this.home) as 0 | 1 | 2, clamp(speed, -14, 14));
  }
  to(k: 0 | 1 | 2, v = 0) {
    const all = at.place === 'calendar';
    if (k === 2 && !all) app.go('calendar');
    else if (k < 2 && all) app.go(app.box());
    this.open(k, v);
  }

  // ---------- What it says while it is folded ----------

  /** What stands above the ruler. */
  private on: Note | null = null;
  private next(): [string, string, number] {
    this.on = null;
    const g = time.book.ghost;
    if (this.stay && now() < this.stay.until) return [this.stay.says, '', this.stay.d];
    if (g && !app.open.to) return [dated(g.day), clock(g.from), g.day];
    const all = time.book.day(0).all.filter((e) => !e.allDay && !e.ghost && !e.rest && !e.task && !e.offer && !e.no);
    const on = all.find((e) => e.from <= NOW && e.to > NOW);
    const e = on && on.to - NOW > 10 ? on : all.find((x) => x.from > NOW) ?? on;
    if (e) {
      this.on = e;
      const m = e.from - NOW;
      // In its column there is only room for a number.
      const near = plan.side ? new Intl.NumberFormat(intlLocale(), { style: 'unit', unit: 'minute', unitDisplay: 'narrow' }) : null;
      return [e.title, m <= 0 ? (near ? brief(e.to) : t('look.moved.until', { time: clock(e.to) })) : m < 60 ? (near ? near.format(m) : new Intl.RelativeTimeFormat(intlLocale(), { numeric: 'always', style: 'short' }).format(m, 'minute')) : near ? brief(e.from) : clock(e.from), 0];
    }
    for (let d = 1; d < 8; d++) {
      const f = time.book.day(d).all.find((x) => !x.allDay && !x.ghost && !x.rest && !x.task && !x.offer && !x.no);
      if (f) return [f.title, plan.side ? '' : `${dated(d)} ${clock(f.from)}`, 0];
    }
    return [t('look.day.free'), '', 0];
  }
  private tell() {
    const [a, b, d] = this.next();
    const e = this.on;
    const soon = !!e?.link && e.from - NOW < 6 && e.to > NOW;
    if (soon !== this.strip.classList.contains('calls')) this.strip.classList.toggle('calls', soon), app.wake();
    if (d !== this.d.to) this.d.go(d, Math.abs(d - this.d.x) > 2 ? [11, 1] : [16, 0.94]);
    const id = `${a}|${b}`;
    if (id === this.said) return;
    const first = !this.said;
    this.said = id;
    this.what.textContent = a;
    this.when.textContent = b;
    if (first || calm()) return;
    const up = d >= this.d.x ? 1 : -1;
    for (const e of [this.what, this.when]) e.animate([{ transform: `translateY(${up * 8}px)`, opacity: 0.1 }, { transform: 'none', opacity: 1 }], { duration: 200, easing: 'cubic-bezier(.2,1.2,.4,1)' });
  }
  private marks = new Map<number, string>();
  /** In its column the ruler stands, as the hours do in the day. */
  private stood = false;
  private wind() {
    const x = this.d.x;
    const up = !!plan.side;
    if (up !== this.stood) (this.stood = up), this.marks.clear(), this.days.forEach((el) => el.remove()), this.days.clear();
    const g = time.book.ghost;
    const near = new Set([Math.floor(x), Math.ceil(x), 0]);
    for (const d of near) {
      const all = time.book.day(d).all.filter((e) => !e.allDay && !(e.task && !e.from));
      const some: Note[] = g && g.day === d && !all.includes(g) ? [...all, g] : all;
      const id = `${NOW} ${some.map((e) => `${e.id}${e.from}${e.to}${e.who[0]}${e.maybe}${e.ghost}`).join()}`;
      let el = this.days.get(d);
      if (!el) this.days.set(d, (el = h('div.reel-day', { style: { [up ? 'top' : 'left']: `${d * 100}%` } }))), this.reel.append(el), this.marks.delete(d);
      if (this.marks.get(d) === id) continue;
      this.marks.set(d, id);
      const had = new Map([...el.children].map((c) => [(c as HTMLElement).dataset.id, c as HTMLElement]));
      const out: HTMLElement[] = some.map((e) => {
        const own = mine(e) || e.task;
        const colour = colourOf(e);
        const c = had.get(e.id) ?? h('i', { 'data-id': e.id });
        const dot = !!e.rest;
        c.className = `${own && !colour ? 'own' : ''}${dot ? ' dot' : ''}${e.ghost ? ' ghost' : ''}${e.maybe ? ' maybe' : ''}${d < 0 || (d === 0 && e.to <= NOW) ? ' past' : ''}`;
        c.style.cssText = `${up ? 'top' : 'left'}:${pct(e.from).toFixed(2)}%;${up ? 'height' : 'width'}:${dot ? '' : `${Math.max(2.4, pct(e.to) - pct(e.from)).toFixed(2)}%`};--c:${colour || 'rgb(var(--ink) / .42)'}`;
        if (dot && !c.firstChild && people[e.who[0]]) c.append(face(e.who[0], 16));
        return c;
      });
      if (d === 0) out.push(had.get('now') ?? h('u', { 'data-id': 'now' }));
      el.replaceChildren(...out);
      const u = el.querySelector('u');
      if (u) u.style[up ? 'top' : 'left'] = `${pct(NOW).toFixed(2)}%`;
    }
    for (const [d, el] of this.days) if (!near.has(d)) el.remove(), this.days.delete(d), this.marks.delete(d);
    const by = `${(-x * 100).toFixed(3)}%`;
    this.reel.style.transform = up ? `translate3d(0,${by},0)` : `translate3d(${by},0,0)`;
  }
  /** Where on the ruler something lies, and it stays there until it has arrived. */
  spot(d: number, min: number) {
    this.stay = { d, min, until: now() + 1500, says: `${dated(d)} ${clock(min)}` };
    run(this.back);
    const b = this.strip.querySelector('.ruler')!.getBoundingClientRect();
    return () => plan.side
      ? { x: b.left + b.width / 2, y: b.top + (b.height * pct(min)) / 100 + (d - this.d.x) * b.height * 0.12, s: 0.4 }
      : { x: b.left + (b.width * pct(min)) / 100 + (d - this.d.x) * b.width * 0.12, y: b.top + b.height / 2, s: 0.4 };
  }
  private back = () => {
    if (this.stay && now() < this.stay.until) return true;
    this.stay = null;
    app.wake();
    return false;
  };
  gulp() {
    if (calm()) return;
    this.strip.animate([{ transform: 'none' }, { transform: 'translateY(2px) scale(1.012, .94)', offset: 0.3 }, { transform: 'translateY(-1px) scale(.995, 1.03)', offset: 0.62 }, { transform: 'none' }], { duration: 340, easing: 'ease-out' });
  }

  step(dt: number) {
    this.k.step(dt);
    this.own.step(dt);
    this.d.step(dt);
    // Under the finger it is where the finger is. Let go, it swings by itself.
    this.pulled || this.follows ? this.q.go(clamp(this.k.x), [46, 1]) : this.q.go(this.k.to ? 1 : 0, this.k.to ? [17, 0.88] : [20, 0.96]);
    if (calm()) this.q.jump(this.q.to);
    this.q.step(dt);
    return ![this.k.still(0.0006), this.own.still(0.0006), this.d.still(0.001), this.q.still(0.0008)].every(Boolean);
  }
  /** The window has just become a phone, or it isn't one any more: then nothing moves, it is as it is. */
  fresh(on: boolean, open = false) {
    this.own.jump(on && this.rests ? 1 : 0);
    this.k.jump(open ? 2 : on ? this.home : 0);
    this.q.jump(this.k.to ? 1 : 0);
    if (on && this.k.to) this.seen(true);
    this.between = true;
    this.was = '';
    if (on) return void (time.half = false);
    const top = time.top_el;
    for (const el of [time.hours, time.sheet, time.line, time.long, top]) el.style.opacity = '';
    top.style.transform = '';
    tip(0, { x: 0, y: 0, w: 0, from: DAWN, to: DUSK }, [], null, this.what, 0, 0);
  }
  private was = '';
  private tipped = false;
  private between = true;
  /** How wide the words at the end of the strip are. They are measured only when they are others. */
  private ends() {
    const says = this.when.textContent!;
    if (says !== this.end.says) this.end = { says, w: this.when.offsetWidth };
    return this.end.w;
  }
  private end = { says: '', w: 0 };
  place(): Box {
    const b = this.box();
    const k = this.k.x;
    const s = this.el.style;
    // Between the keyboard and the clock there may be no room for it.
    const on = Math.max(this.shown.x * (plan.side ? smooth(SIZE - 6, SIZE, deck.middle().h) : 1), clamp(k * 20));
    s.transform = `translate3d(${b.x.toFixed(2)}px,${b.y.toFixed(2)}px,0)${this.shown.x < 0.999 && k < 0.02 ? ` scale(${mix(0.9, 1, this.shown.x).toFixed(3)})` : ''}`;
    s.width = `${b.w.toFixed(1)}px`;
    s.height = `${b.h.toFixed(1)}px`;
    s.borderRadius = `${b.r.toFixed(1)}px`;
    s.opacity = on > 0.999 ? '' : String(clamp(on));
    s.visibility = on < 0.02 ? 'hidden' : '';
    const strip = 1 - smooth(0, 0.16, k);
    this.strip.style.opacity = String(strip);
    this.strip.style.visibility = strip < 0.01 ? 'hidden' : '';
    this.strip.style.transform = `translate3d(0,${(-14 * smooth(0, 0.4, k)).toFixed(1)}px,0)`;
    const own = this.own.x;
    this.solid.style.opacity = String(smooth(0.05, 0.8, k) * mix(0.72, 1, Math.max(own, smooth(1, 1.7, k))));
    const whole = k > 1.985 || (own > 0.985 && k > 0.985 && k < 1.004);
    const id = `${k > 0.004} ${whole} ${own > 0.5}`;
    if (id !== this.was) {
      this.was = id;
      this.el.classList.toggle('opened-up', k > 0.004);
      this.el.classList.toggle('whole', whole);
      this.el.classList.toggle('own-page', own > 0.5);
    }
    if (strip > 0) this.tell(), this.wind();
    const c = clamp(k - 1);
    // With a page of its own it has all of its height, as when it has the whole window.
    const all = Math.max(c, plan.stands ? 0 : own);
    time.off = { x: b.x, y: b.y };
    time.weekH = mix(0, WEEK, Math.max(c, own * smooth(0.3, 0.86, k)));
    time.under_ = Math.max(0, at.H - deck.free('page') + 6 - (at.H - b.y - b.h));
    // Its head stands as high as that of the list.
    const pad = mix(12, safe.top + 3, all);
    time.el.style.pointerEvents = k > 0.6 ? '' : 'none';
    const q = this.q.x;
    const o = this.opened();
    // What is written in it is as wide as its page from the beginning on. It only comes to light.
    const wide = mix(Math.min(o.w, plan.right - o.x), plan.right - plan.left, c);
    this.moves = Math.max(k, q) > 0.004 ? time.draw(b.x + plan.left * c, b.y + pad, Math.max(1, wide), mix(o.h, at.H, c) - pad) : (time.el.style.visibility = 'hidden', false);
    // On the ruler lies the day one is on. From anywhere else it only fades.
    const d = Math.round(this.d.x);
    const tips_ = !calm() && !this.strip.classList.contains('calls') && time.n.to === 1 && !time.month && d === time.day && q > 0.004 && q < 0.985;
    this.strip.classList.toggle('tips-over', tips_);
    if (tips_ || this.tipped) {
      const g = time.book.ghost;
      const all = tips_ ? time.book.day(d).all.filter((e) => !e.allDay && !(e.task && !e.from)) : [];
      const m = deck.middle();
      const ruler = plan.side ? { x: SIZE / 2, y: TOP, w: Math.max(20, m.h - TOP - LOW), up: true } : { x: 51, y: 38.5, w: m.w - 71 };
      tip(tips_ ? q : 0, { ...ruler, from: DAWN, to: DUSK }, g && g.day === d && tips_ && !all.includes(g) ? [...all, g] : all, d ? null : this.on, this.what, m.w - 79 - this.ends(), pad + time.above);
      this.tipped = tips_;
    }
    // First the ruler has the room, then come the hours, and what is on the day is written above it.
    // Whoever sees no way there gets there in one step: so the last word is always said.
    const between = (k > 0.004 && k < 1.86) || q < 0.985;
    if (between || this.between) {
      this.between = between;
      const hours = smooth(0.42, 0.78, q);
      time.hours.style.opacity = String(hours * time.free);
      if (!tips_) time.sheet.style.opacity = time.line.style.opacity = hours > 0.999 ? '' : String(hours);
      const top = time.top_el;
      const t = smooth(0.34, 0.74, Math.min(k, q + 0.1));
      top.style.opacity = t > 0.999 ? '' : String(t);
      top.style.transform = t > 0.999 ? '' : `translate3d(0,${((1 - t) * 14).toFixed(1)}px,0)`;
      time.long.style.opacity = between ? String(Math.max(smooth(1.36, 1.84, k), own * smooth(0.5, 0.95, k))) : '';
    }
    return b;
  }
  /** Whether the calendar has something that has only begun to move. */
  moves = false;
  /** 0: something else is in the middle. */
  readonly shown = new Spring(1, [34, 0.9]);
}
export const day = new Day();
