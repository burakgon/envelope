// The day. Folded it is the drop in the middle: what comes next, and below it the whole day as a small ruler. It is the
// calendar all the time, only seen from far away. Pulled up it is half a page, and the mail stays above it. Pulled up
// further it is the calendar, with everything that belongs to it.
import * as app from '../app';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { Seg } from '../kit/seg';
import { calm, now, run } from '../kit/clock';
import { Spring, clamp, mix, smooth } from '../kit/spring';
import type { Box } from '../kit/liquid';
import { face } from '../kit/face';
import { intlLocale } from '../../lib/i18n';
import { NOW, clock, dated, people, t, today } from '../world';
import { colourOf, mine, type Note } from '../time/book';
import { WEEK } from '../time/time';
import { SIZE, deck } from './deck';
import { tip, tips } from './tip';
import { safe } from './safe';
import { rubber, type Finger, type Grip } from './touch';
import { join } from '../time/note';

const { time, at } = app;
/** What the ruler shows of a day. The night isn't in it. */
const [DAWN, DUSK] = [7 * 60, 22 * 60];
const pct = (m: number) => clamp((m - DAWN) / (DUSK - DAWN)) * 100;

class Day {
  /** 0: folded, 1: half a page, 2: all of it. */
  readonly k = new Spring(0, [21, 0.9]);
  /** What is on the ruler swings after it, as something that weighs a little. */
  readonly q = new Spring(0, [21, 0.9]);
  private pulled = false;
  readonly scales = new Seg([t('calendar.view.day'), t('look.cal.three'), t('calendar.view.week'), t('calendar.view.month')], (i) => (app.at.place === 'calendar' || app.go('calendar'), time.look_(i)), 0);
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
    return Math.round(Math.max(safe.top + 236, at.H * 0.45));
  }
  open(k: 0 | 1 | 2, v = 0) {
    // It opens fast and is there at once, it doesn't come driving in.
    this.k.go(k, k ? [k > 1 && this.k.x < 0.5 ? 17 : 21, 0.88] : [24, 0.94]);
    if (v) this.k.v = v;
    if (k === 1 && time.own) time.wide(1, false);
    if (k) time.half = k === 1;
    if (k) this.seen();
    app.wake();
  }
  /** What one sees first is now, not the night. */
  private seen() {
    if (this.k.x > 0.02) return;
    time.view = at.H - (this.k.to > 1 ? safe.top : this.mid) - 130;
    time.under_ = at.H - deck.y + 6 - (this.k.to > 1 ? 0 : 6);
    // Or what the letter above it is about.
    const it = time.it ? time.book.get(time.it) ?? time.book.ghost : null;
    if (it && it.day === time.day && !it.allDay) time.see(it.from, it.to, true);
    else if (!it) time.see(NOW - 60, NOW + 90, true);
    time.sy.jump(time.sy.to);
  }
  box(): Box {
    const m = deck.middle();
    const k = this.k.x;
    const a = clamp(k, -0.2, 1);
    const c = clamp(k - 1, 0, 1.2);
    const wide = smooth(0, 0.62, a);
    const top = mix(mix(m.y, this.mid, a), 0, c);
    const low = mix(mix(m.y + m.h, at.H - 6, smooth(0.1, 0.9, a)), at.H, clamp(c));
    const x = mix(mix(m.x, 6, wide), 0, clamp(c));
    const right = mix(mix(m.x + m.w, at.W - 6, wide), at.W, clamp(c));
    return { x, y: top, w: right - x, h: low - top, r: mix(mix(SIZE / 2, 34, clamp(a)), 0, smooth(0.82, 1, c)) };
  }
  /** How far it is open when its upper edge is there. */
  private of = (y: number) => {
    const m = deck.middle().y;
    return y > this.mid ? 1 - (y - this.mid) / (m - this.mid) : 1 + (this.mid - y) / this.mid;
  };
  pull(): Grip {
    const from = this.box().y;
    this.seen();
    this.pulled = true;
    return {
      move: (f) => {
        const y = from + f.dy;
        const m = deck.middle().y;
        this.k.jump(this.of(y > m ? m + rubber(y - m, 60) : Math.max(0, y)));
        time.half = this.k.x < (time.half ? 1.35 : 1.2);
        app.wake();
      },
      end: (f) => this.let(f),
      stop: (f) => this.let(f),
    };
  }
  private let(f: Finger) {
    this.pulled = false;
    const k = this.k.x;
    const v = -f.vy;
    const to = v > 1500 ? 2 : v < -1300 ? 0 : v > 260 ? Math.min(2, Math.floor(k + 0.06) + 1) : v < -260 ? Math.max(0, Math.ceil(k - 0.06) - 1) : k < 0.42 ? 0 : k < 1.42 ? 1 : 2;
    const speed = v / Math.max(1, k > 1 ? this.mid : deck.middle().y - this.mid);
    this.to(to as 0 | 1 | 2, clamp(speed, -14, 14));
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
      return [e.title, m <= 0 ? t('look.moved.until', { time: clock(e.to) }) : m < 60 ? new Intl.RelativeTimeFormat(intlLocale(), { numeric: 'always', style: 'short' }).format(m, 'minute') : clock(e.from), 0];
    }
    for (let d = 1; d < 8; d++) {
      const f = time.book.day(d).all.find((x) => !x.allDay && !x.ghost && !x.rest && !x.task && !x.offer && !x.no);
      if (f) return [f.title, `${dated(d)} ${clock(f.from)}`, 0];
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
  private wind() {
    const x = this.d.x;
    const g = time.book.ghost;
    const near = new Set([Math.floor(x), Math.ceil(x), 0]);
    for (const d of near) {
      const all = time.book.day(d).all.filter((e) => !e.allDay && !(e.task && !e.from));
      const some: Note[] = g && g.day === d && !all.includes(g) ? [...all, g] : all;
      const id = `${NOW} ${some.map((e) => `${e.id}${e.from}${e.to}${e.who[0]}${e.maybe}${e.ghost}`).join()}`;
      let el = this.days.get(d);
      if (!el) this.days.set(d, (el = h('div.reel-day', { style: { left: `${d * 100}%` } }))), this.reel.append(el), this.marks.delete(d);
      if (this.marks.get(d) === id) continue;
      this.marks.set(d, id);
      const had = new Map([...el.children].map((c) => [(c as HTMLElement).dataset.id, c as HTMLElement]));
      const out: HTMLElement[] = some.map((e) => {
        const own = mine(e) || e.task;
        const colour = colourOf(e);
        const c = had.get(e.id) ?? h('i', { 'data-id': e.id });
        const dot = !!e.rest;
        c.className = `${own && !colour ? 'own' : ''}${dot ? ' dot' : ''}${e.ghost ? ' ghost' : ''}${e.maybe ? ' maybe' : ''}${d < 0 || (d === 0 && e.to <= NOW) ? ' past' : ''}`;
        c.style.cssText = `left:${pct(e.from).toFixed(2)}%;width:${dot ? '' : `${Math.max(2.4, pct(e.to) - pct(e.from)).toFixed(2)}%`};--c:${colour || 'rgb(var(--ink) / .42)'}`;
        if (dot && !c.firstChild && people[e.who[0]]) c.append(face(e.who[0], 16));
        return c;
      });
      if (d === 0) out.push(had.get('now') ?? h('u', { 'data-id': 'now' }));
      el.replaceChildren(...out);
      const u = el.querySelector('u');
      if (u) u.style.left = `${pct(NOW).toFixed(2)}%`;
    }
    for (const [d, el] of this.days) if (!near.has(d)) el.remove(), this.days.delete(d), this.marks.delete(d);
    this.reel.style.transform = `translate3d(${(-x * 100).toFixed(3)}%,0,0)`;
  }
  /** Where on the ruler something lies, and it stays there until it has arrived. */
  spot(d: number, min: number) {
    this.stay = { d, min, until: now() + 1500, says: `${dated(d)} ${clock(min)}` };
    run(this.back);
    const b = this.strip.querySelector('.ruler')!.getBoundingClientRect();
    return () => ({ x: b.left + (b.width * pct(min)) / 100 + (d - this.d.x) * b.width * 0.12, y: b.top + b.height / 2, s: 0.4 });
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
    this.d.step(dt);
    // Under the finger it is where the finger is. Let go, it swings by itself.
    this.pulled ? this.q.go(clamp(this.k.x), [46, 1]) : this.q.go(this.k.to ? 1 : 0, this.k.to ? [17, 0.88] : [20, 0.96]);
    if (calm()) this.q.jump(this.q.to);
    this.q.step(dt);
    return ![this.k.still(0.0006), this.d.still(0.001), this.q.still(0.0008)].every(Boolean);
  }
  /** The window has just become a phone, or it isn't one any more: then nothing moves, it is as it is. */
  fresh(on: boolean, open = false) {
    this.k.jump(open ? 2 : 0);
    this.q.jump(open ? 1 : 0);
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
  place(): Box {
    const b = this.box();
    const k = this.k.x;
    const s = this.el.style;
    const on = Math.max(this.shown.x, clamp(k * 20));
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
    this.solid.style.opacity = String(smooth(0.05, 0.8, k) * mix(0.72, 1, smooth(1, 1.7, k)));
    const id = `${k > 0.004} ${k > 1.985} ${k > 0.5}`;
    if (id !== this.was) {
      this.was = id;
      this.el.classList.toggle('opened-up', k > 0.004);
      this.el.classList.toggle('whole', k > 1.985);
    }
    if (strip > 0) this.tell(), this.wind();
    const c = clamp(k - 1);
    time.off = { x: b.x, y: b.y };
    time.weekH = mix(0, WEEK, c);
    time.under_ = at.H - deck.y + 6 - (at.H - b.y - b.h);
    const pad = mix(12, safe.top, c);
    time.el.style.pointerEvents = k > 0.6 ? '' : 'none';
    const q = this.q.x;
    this.moves = Math.max(k, q) > 0.004 ? time.draw(b.x, b.y + pad, Math.max(at.W - 12, b.w), mix(at.H - this.mid - 6, at.H, c) - pad) : (time.el.style.visibility = 'hidden', false);
    // On the ruler lies the day one is on. From anywhere else it only fades.
    const d = Math.round(this.d.x);
    const tips_ = !calm() && !this.strip.classList.contains('calls') && time.n.to === 1 && !time.month && d === time.day && q > 0.004 && q < 0.985;
    this.strip.classList.toggle('tips-over', tips_);
    if (tips_ || this.tipped) {
      const g = time.book.ghost;
      const all = tips_ ? time.book.day(d).all.filter((e) => !e.allDay && !(e.task && !e.from)) : [];
      tip(tips_ ? q : 0, { x: 51, y: 38.5, w: deck.middle().w - 71, from: DAWN, to: DUSK }, g && g.day === d && tips_ && !all.includes(g) ? [...all, g] : all, d ? null : this.on, this.what, deck.middle().w - 79 - this.when.offsetWidth, pad + time.above);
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
      time.long.style.opacity = between ? String(smooth(1.36, 1.84, k)) : '';
    }
    return b;
  }
  /** Whether the calendar has something that has only begun to move. */
  moves = false;
  /** 0: something else is in the middle. */
  readonly shown = new Spring(1, [34, 0.9]);
}
export const day = new Day();
