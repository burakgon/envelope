// What a hand does in the calendar: it moves things, makes them longer, and draws new ones. What is already there makes
// room meanwhile, so that one sees how it will be.
import { coming, takeAhead } from '../../lib/utils/ahead';
import * as app from '../app';
import { h, thumb } from '../kit/dom';
import { faces } from '../kit/face';
import { run } from '../kit/clock';
import { clamp } from '../kit/spring';
import { NOW, brief, clock, listed, onDay, people, span, t, when, type Id } from '../world';
import { splash } from '../kit/splash';
import { DAWN, set } from '../set';
import { calendarFor, type Note } from './book';
import type { Slip } from './time';

const { time } = app;
const round = (m: number, by = 15) => Math.round(m / by) * by;
let made = 0;
/** Whom a sentence is about, if one writes with them. A name alone doesn't invite anybody. */
export const named = (s: string): Id[] => {
  const w = new Set(s.toLocaleLowerCase().split(/[^\p{L}]+/u).filter((x) => x.length > 2));
  const by = new Map<string, Id>();
  for (const p of Object.values(people)) {
    if (p.machine || p.fresh || p.id === 'you' || p.id === 'us') continue;
    const first = brief(p.id).toLocaleLowerCase();
    // Of two with the same name it could be either of them: the whole name says which.
    if (w.has(first)) by.set(first, by.has(first) && !p.name.toLocaleLowerCase().split(/\s+/).every((x) => w.has(x)) ? by.get(first)! : p.id);
  }
  return [...by.values()].slice(0, 6);
};
/** One can't change it, and it says so. */
const holds = (e: Note) => (e.fixed || e.theirs) && !e.rest && !e.task;
/** What has become of it, in a few words. */
export const moves = (was: Note, now: Note, size = was.day === now.day && was.from === now.from && !was.allDay === !now.allDay) =>
  now.allDay && !now.hours ? t(was.allDay ? 'look.moved.to' : 'look.moved.all', { when: onDay(now.day) }) : size ? t('look.moved.until', { time: clock(now.to) }) : t('look.moved.to', { when: now.day === was.day ? clock(now.from) : when(now.day, now.from) });
type Mode = 'move' | 'size' | 'draw';
export let onpress = (_: Note, __: HTMLElement) => {};
export const pressed = (f: typeof onpress) => (onpress = f);

/** As soon as it is to be seen. The day it is on may still be on its way, and nobody can write in what isn't there yet. */
const drawn = (id: Id) => new Promise<Slip | null>((there) => {
  const since = performance.now();
  const look = () => {
    const s = time.slip(id);
    if (s && s.frame.style.visibility !== 'hidden') there(s);
    else if (performance.now() - since < 1500) requestAnimationFrame(look);
    else there(null);
  };
  requestAnimationFrame(look);
});

/** What lies there. */
const found = (el: HTMLElement): Note | null => (time.book.ghost?.id === el.dataset.id ? time.book.ghost : time.book.get(el.dataset.id!));

class Hand {
  private ev: Note | null = null;
  private was: Note | null = null;
  private back = () => {};
  private mode: Mode = 'move';
  private on = false;
  private off = 0;
  /** On which of its days one has taken hold of it. */
  private far = 0;
  private x = 0;
  private y = 0;
  private px = 0;
  private py = 0;
  private id = -1;
  private el: HTMLElement | null = null;
  private tick: HTMLElement | null = null;
  constructor() {
    const down = (e: PointerEvent) => {
      // A finger has to lie still for a moment first, see phone/day.ts.
      if (app.at.phone || thumb(e) || e.button || (e.target as Element).closest('input, .crease')) return;
      this.begin(e.target as Element, e.clientX, e.clientY, e.pointerId);
    };
    time.field.addEventListener('pointerdown', down);
    time.long.addEventListener('pointerdown', down);
    addEventListener('pointermove', (e) => e.pointerId === this.id && this.move(e));
    addEventListener('pointerup', (e) => e.pointerId === this.id && this.up());
    addEventListener('pointercancel', (e) => e.pointerId === this.id && this.cancel());
    addEventListener('keydown', (e) => this.on && e.key === 'Escape' && (e.stopPropagation(), this.cancel()), true);
    time.field.addEventListener('dblclick', (e) => {
      if ((e.target as Element).closest('.ev, input')) return;
      this.at(e.clientX, e.clientY);
    });
    // The keys get to everything as well: what they are at comes into sight, and Enter presses it.
    time.el.addEventListener('focusin', (e) => {
      const el = (e.target as Element).closest<HTMLElement>('.ev');
      if (el?.matches(':focus-visible')) time.sees(el);
    });
    time.el.addEventListener('click', (e) => {
      const el = e.detail ? null : (e.target as Element).closest<HTMLElement>('.ev');
      const ev = el && found(el);
      if (ev) onpress(ev, el);
    });
    // In the row above the hours it takes all day.
    time.long.addEventListener('dblclick', (e) => {
      const u = (e.target as Element).closest('.ev, button') ? null : time.under(e.clientX, e.clientY, false, true);
      if (u) this.fresh({ id: `n${++made}`, day: u.day, from: 0, to: 1440, title: '', who: ['you'], cal: calendarFor(app.lens), allDay: true });
    });
  }
  private begin(target: Element, x: number, y: number, id: number) {
    const el = target.closest<HTMLElement>('.ev');
    // In the list one only presses on things.
    const u = time.under(x, y, false, true) ?? (time.listed && el ? { day: 0, min: 0, y: 0 } : null);
    if (!u) return;
    this.el = el;
    this.tick = target.closest<HTMLElement>('.tick');
    [this.x, this.y, this.px, this.py, this.id, this.on] = [x, y, x, y, id, false];
    this.ev = this.was = el ? found(el) : null;
    this.mode = !el ? 'draw' : target.closest('.grip') ? 'size' : 'move';
    this.off = el && this.ev ? u.min - this.ev.from : u.min;
    this.far = this.ev ? clamp(u.day - this.ev.day, 0, (this.ev.until ?? this.ev.day) - this.ev.day) : 0;
  }
  /** Pressed and let go of at the same place. */
  press(target: Element, x: number, y: number) {
    this.begin(target, x, y, -7);
    this.up();
  }
  /** A finger has taken hold of something, or of an hour with nothing in it. It has it at once. */
  take(x: number, y: number, target: Element) {
    const el = target.closest<HTMLElement>('.ev');
    const u = time.under(x, y, false, true);
    const ev = el ? found(el) : null;
    if (!u || (el && (!ev || ev.ghost || holds(ev))) || (!el && time.month)) return null;
    this.el = el;
    this.tick = null;
    [this.x, this.y, this.px, this.py, this.id, this.on] = [x, y, x, y, -7, false];
    this.ev = this.was = ev ?? null;
    this.mode = !el ? 'draw' : target.closest('.grip') || (el.offsetHeight > 54 && y > el.getBoundingClientRect().bottom - 18) ? 'size' : 'move';
    this.off = ev ? u.min - ev.from : u.min;
    this.far = ev ? clamp(u.day - ev.day, 0, (ev.until ?? ev.day) - ev.day) : 0;
    this.move({ clientX: x, clientY: y, pointerId: -7 } as PointerEvent, true);
    return {
      move: (f: { x: number; y: number }) => this.on && this.move({ clientX: f.x, clientY: f.y, pointerId: -7 } as PointerEvent),
      end: () => this.up(),
      stop: () => this.cancel(),
    };
  }
  /** A finger has only touched something. */
  tap(target: Element, x: number, y: number) {
    const el = target.closest<HTMLElement>('.ev');
    const ev = el ? found(el) : null;
    if (ev && el) return onpress(ev, (ev.task && target.closest<HTMLElement>('.tick')) || el);
    // From far away one goes nearer to the day one touches.
    const u = time.wideNow ? time.under(x, y) : null;
    if (!u) return;
    time.show(u.day);
    if (time.month) time.look_(0), time.scale.go(0);
  }
  private get slip() {
    return this.ev ? time.slip(this.ev.id) ?? undefined : undefined;
  }
  private move(e: PointerEvent, now = false) {
    [this.px, this.py] = [e.clientX, e.clientY];
    if (!this.on) {
      if (!now && Math.hypot(e.clientX - this.x, e.clientY - this.y) < 4) return;
      if (time.listed) return this.done();
      if (this.mode === 'draw' && (time.month || time.under(this.x, this.y, false, true)!.y < 0)) return this.done();
      if (this.mode !== 'draw' && (!this.ev || this.ev.ghost)) return this.done();
      if (this.mode !== 'draw' && holds(this.ev!)) return this.slip?.nod(), this.done();
      this.on = true;
      this.back = time.book.mark();
      document.documentElement.classList.add(this.mode === 'move' ? 'moving' : 'sizing');
      if (this.mode === 'draw') {
        // A finger covers a quarter of an hour. So it begins with a whole one.
        const from = now ? round(this.off - 30) : round(this.off - 7);
        this.ev = { id: `n${++made}`, day: time.under(this.x, this.y)!.day, from, to: from + (now ? 60 : 15), title: '', who: ['you'], cal: calendarFor(app.lens) };
        time.book.put(this.ev);
        app.at.phone ? app.film() : time.draw(time.x, time.y, time.w, app.at.H - app.EDGE - time.y);
      }
      const s = this.slip;
      if (s) {
        s.held = this.mode === 'move';
        s.up.go(1);
        s.el.classList.add('held');
        s.above(3);
      }
      run(this.edge);
      if (now && this.mode === 'draw') return;
    }
    this.follow();
  }
  private follow() {
    const ev = this.ev;
    const u = time.under(this.px, this.py, false, true);
    if (!ev || !u) return;
    const s = this.slip;
    // Something to do has no hour. Pulled down into the day it gets one, pulled up it loses it, and so does an appointment.
    const free = this.mode === 'move' && !time.month && !ev.rest && u.y < 4;
    if (this.mode === 'move') {
      const was = this.was!;
      const days = (was.until ?? was.day) - was.day;
      // What lasts for days stays in the hand on the day on which one has taken hold of it.
      const band = !time.month && (!!ev.task || !!ev.allDay || free);
      const keeps = time.month || free;
      const day = u.day - (keeps ? this.far : 0);
      const long = !band ? ev.to - ev.from : ev.task ? 30 : was.allDay ? 60 : was.to - was.from;
      const raw = u.min - (band && (ev.task || was.allDay) ? 12 : this.off);
      const from = time.month ? ev.from : free ? (ev.task ? 0 : ev.from) : clamp(round(raw), 0, 1440 - long);
      if (s) {
        s.day.go(day, [34, 0.86]);
        s.till.go(day + (keeps ? days : 0) + 1, [34, 0.86]);
        if (!keeps) {
          // Out of the row above it is under the hand at once.
          if (ev.allDay) s.from.jump(raw), s.to.jump(raw + long);
          // It follows the hand and still clicks into the quarters.
          const at = from + clamp(raw - from, -15, 15) * 0.3;
          s.from.go(at, [58, 1]);
          s.to.go(at + long, [58, 1]);
          s.tell(from);
        }
      }
      if ((band && free !== !!ev.allDay) || day !== ev.day || from !== ev.from) this.change({ ...ev, day, from, to: from + long, ...(days ? { until: keeps ? day + days : undefined } : {}), ...(band ? { allDay: free } : {}) });
    } else if (this.mode === 'size') {
      const to = clamp(round(u.min), ev.from + 15, 1440);
      if (to !== ev.to) this.change({ ...ev, to });
    } else {
      const a = round(this.off - 7);
      const b = round(u.min);
      const [from, to] = b > a ? [a, Math.max(a + 15, b)] : [Math.min(b, a - 15), a];
      if (from !== ev.from || to !== ev.to) this.change({ ...ev, from: clamp(from, 0, 1425), to: clamp(to, 15, 1440) });
    }
    app.wake();
  }
  private change(ev: Note) {
    this.ev = ev;
    time.book.put(ev, false);
  }
  /** At the edge the day scrolls on while something is held there. */
  private edge = (dt: number) => {
    if (!this.on) return false;
    if (time.month || (this.mode === 'move' && this.ev?.allDay)) return true;
    const y = this.py - time.y - (app.at.phone ? 58 + time.weekH + time.band.x : 118);
    const view = time.view - time.under_;
    const by = y < 26 ? y - 26 : y > view - 26 ? y - view + 26 : 0;
    if (by) {
      time.sy.jump(clamp(time.sy.x + clamp(by, -40, 40) * dt * 14, 0, time.max));
      this.follow();
    }
    return true;
  };
  private up() {
    if (!this.on) {
      if (this.ev?.task && this.tick) onpress(this.ev, this.tick);
      else if (this.ev && this.el) onpress(this.ev, this.el);
      return this.done();
    }
    const [ev, was, mode] = [this.ev!, this.was, this.mode];
    this.release();
    if (mode === 'draw') this.fresh(ev);
    // A letter that lies here comes back at another time now.
    else if (was && ev.rest) {
      if (was.day !== ev.day || was.from !== ev.from) this.back(), app.later(app.list.rows.find((x) => x.letter === ev.rest && !x.gone) ?? null, { day: ev.day, min: ev.from, name: '' }, undefined, ev.rest);
    }
    else if (was && (was.day !== ev.day || was.from !== ev.from || was.to !== ev.to || !!was.allDay !== !!ev.allDay)) this.moved(was, ev, mode === 'size');
    this.done();
  }
  /** It lies somewhere else now, and its calendar hears of it. Of a series only this one, unless one says otherwise. */
  private moved(was: Note, ev: Note, size: boolean) {
    // What lasts for days keeps its days.
    const now = was.until !== undefined ? { ...ev, until: ev.allDay ? was.until + ev.day - was.day : undefined } : ev;
    const says = moves(was, now, size);
    let back = time.book.save(was, now, was.series ? 'this' : 'all');
    app.did('event', () => says, () => back(), was.series ? { name: t('calendar.scope.allEvents'), says, does: () => {
      back();
      back = () => {};
      time.book.put(now, false);
      return time.book.save(was, now, 'all');
    } } : undefined);
  }
  private release() {
    const s = this.slip;
    if (s) {
      s.held = false;
      s.up.go(0);
      s.el.classList.remove('held');
      s.above(0);
    }
    document.documentElement.classList.remove('moving', 'sizing');
    this.on = false;
    app.wake();
  }
  private cancel() {
    if (this.on) {
      const { ev, was } = this;
      this.release();
      if (was) ev?.task ? time.book.put(was, false) : this.back();
      else if (ev) time.book.drop(ev.id);
    }
    this.done();
  }
  private done() {
    this.ev = this.was = null;
    this.id = -1;
    this.on = false;
  }
  /** The next hour in which there is nothing, among the days one sees. */
  add() {
    const first = Math.max(0, time.month ? time.day : Math.round(time.at.to));
    let at = [first, 9 * 60];
    find: for (let d = first; d < first + (time.month ? 1 : time.n.to); d++)
      for (let m = d ? DAWN * 60 : Math.ceil(NOW / 30) * 30; m <= 18 * 60; m += 30)
        if (!time.book.clash(d, m, m + 60).length) {
          at = [d, m];
          break find;
        }
    time.show(at[0]);
    time.see(at[1], at[1] + 60);
    this.fresh({ id: `n${++made}`, day: at[0], from: at[1], to: at[1] + set.long, title: '', who: ['you'], cal: calendarFor(app.lens) });
  }
  /** A new one where the pointer is. */
  at(x: number, y: number) {
    const u = time.under(x, y);
    if (!u) return;
    const from = time.month ? 9 * 60 : clamp(round(u.min - 15, 30), 0, 1380);
    this.fresh({ id: `n${++made}`, day: u.day, from, to: from + set.long, title: '', who: ['you'], cal: calendarFor(app.lens) });
  }
  /** Something new. It gets its name right where it is. Whoever is in that name is shown beside it: they can be invited right after. */
  fresh(ev: Note) {
    if (!ev.cal) return time.book.drop(ev.id), app.toast.say('event', () => t('calendar.toast.noWritableCalendar'), false, 3600);
    if (!time.book.get(ev.id)) time.book.put(ev);
    app.wake();
    void coming(() => drawn(ev.id).then((s) => (s ? this.names(ev, s) : time.book.drop(ev.id))));
  }
  private names(ev: Note, s: Slip) {
    let who: Id[] = [];
    let over = false;
    const with_ = h('span.with');
    const input = h<HTMLInputElement>('input', { placeholder: t('calendar.editor.titlePlaceholder'), spellcheck: false, autocomplete: 'off' });
    const end = (keep: boolean) => {
      if (over) return;
      over = true;
      const title = input.value.trim();
      s.el.classList.remove('names');
      s.above(0);
      if (!keep || !title) time.book.drop(ev.id);
      else {
        const real = { ...ev, title };
        time.book.put(real, false);
        s.fill();
        const back = time.book.save(null, real);
        app.did('event', () => t('look.cal.added'), back, !who.length ? undefined : {
          name: t('look.cal.invite', { name: listed(who.map(brief)) }),
          says: t('look.cal.invited', { names: listed(who.map(brief)) }),
          does: () => {
            const was = time.book.get(ev.id) ?? real;
            const now = { ...was, who, says: Object.fromEntries(who.map((x) => [x, 'asked' as const])) };
            time.book.put(now, false);
            splash(time.slip(ev.id)?.el);
            return time.book.save(was, now);
          },
        });
      }
      app.wake();
    };
    input.addEventListener('input', () => {
      const next = named(input.value);
      if (next.join() === who.join()) return;
      who = next;
      with_.replaceChildren(...(who.length ? [faces(who, 18, 3)] : []));
      with_.firstElementChild?.animate([{ transform: 'scale(0)' }, { transform: 'scale(1.2)', offset: 0.6 }, { transform: 'none' }], { duration: 300, easing: 'ease-out' });
    });
    input.addEventListener('keydown', (e) => {
      e.stopPropagation();
      if (e.isComposing) return;
      if (e.key === 'Enter') end(true);
      else if (e.key === 'Escape') end(false);
    });
    input.addEventListener('blur', () => end(true));
    s.el.classList.add('names');
    s.above(4);
    s.el.replaceChildren(input, ev.allDay ? '' : h('small', null, span(ev.from, ev.to)), with_);
    input.focus({ preventScroll: true });
    // What was typed while it was on its way.
    const [words, ...more] = takeAhead().split('\n');
    if (words) (input.value = words), input.dispatchEvent(new Event('input'));
    if (words && more.length) end(true);
  }
}
export const hand = new Hand();
time.onnew = () => hand.add();
