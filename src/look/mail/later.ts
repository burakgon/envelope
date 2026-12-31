// Not now. A row can be pulled to the right like a tape measure, and what it measures is time: the further, the later.
// The calendar beside it goes along and shows where the letter would lie. Whoever pulls on into the calendar puts it down
// exactly where they want it. To the left it goes into the archive, and out of there back into the inbox.
import * as app from '../app';
import * as boxes from './boxes';
import { draw, h, own, thumb, type Own } from '../kit/dom';
import { I } from '../kit/icons';
import { menu } from '../kit/card';
import { run } from '../kit/clock';
import { Spring, clamp, mix, smooth } from '../kit/spring';
import { set } from '../set';
import { DAYS, NOW, big, clock, date3, dayName, t, timed, weekday, when, type Letter } from '../world';
import { intlLocale } from '../../lib/i18n';
import { choose } from '../time/choose';
import type { When } from './boxes';
import type { Row } from './list';
import type { Note } from '../time/book';
import { woven } from '../kit/words';

const { list, time } = app;
/** "In 2 weeks", as each language says it. */
const ahead = (n: number, unit: 'week' | 'month') => big(new Intl.RelativeTimeFormat(intlLocale(), { numeric: 'auto' }).format(n, unit));
export function stops(): When[] {
  const all: When[] = [
    { name: t('look.when.afternoon'), day: 0, min: 14 * 60 },
    { name: t('snooze.thisEvening'), day: 0, min: 18 * 60 },
    { name: t('snooze.tomorrow'), day: 1, min: 8 * 60 },
    { name: t('look.when.nextEvening'), day: 1, min: 18 * 60 },
  ];
  for (let d = 2; d < 7; d++) all.push({ name: DAYS[weekday(d)], day: d, min: weekday(d) > 4 ? 10 * 60 : 8 * 60 });
  all.push({ name: t('snooze.nextWeek'), day: 7 - weekday(0) + (weekday(0) ? 0 : 7), min: 8 * 60 }, { name: ahead(2, 'week'), day: 14, min: 8 * 60 }, { name: ahead(1, 'month'), day: 31, min: 8 * 60 });
  return all.filter((w, i) => (w.day > 0 || w.min > NOW + 30) && all.findIndex((x) => x.day === w.day && x.min === w.min) === i);
}
const ghost = (l: Letter, w: When): Note => ({ id: 'later', day: w.day, from: w.min, to: w.min + 25, title: '', who: [l.who], rest: l, ghost: true });
export const look = (l: Letter, w: When | null) => (w ? time.point(ghost(l, w)) : app.about(app.open.to && !app.other ? app.page.letter : null));

/** What one chooses from most often: this evening, tomorrow, the weekend, next week. */
export const usual = (): When[] => {
  const all = stops();
  return [all.find((w) => w.day === 0 && w.min >= 18 * 60) ?? all[0], all.find((w) => w.day === 1), all.find((w) => weekday(w.day) === 5 && w.day > 1), all.find((w) => weekday(w.day) === 0 && w.day > 1)]
    .filter((w, i, some): w is When => !!w && some.indexOf(w) === i)
    .sort((a, b) => a.day - b.day || a.min - b.min);
};
const says = (w: When) => (w.day < 7 ? clock(w.min) : date3(w.day));
/** The same for whoever presses the button or H. The last one lets one press on any hour in the calendar. */
export function ask(from: HTMLElement, r: Row, then: (w: When) => void = (w) => app.later(r, w), align: 'start' | 'end' = 'end') {
  const l = r.letter;
  if (!l) return;
  menu(
    from,
    [
      ...usual().map((w) => ({ label: w.name, hint: says(w), does: () => then(w), enter: () => look(l, w) })),
      { label: t('look.when.choose'), line: true, does: () => choose(ghost(l, stops()[0]), then, () => look(l, null)), enter: () => look(l, null) },
    ],
    { w: 224, align, onshut: (taken) => taken || look(l, null) },
  );
}

/** What a letter that lies here is waiting for. The time itself is what one presses to change it. */
app.page.state = (l) => {
  const w = boxes.back.get(l);
  const row = () => list.rows.find((x) => x.letter === l && !x.gone) ?? null;
  const soft = (name: string, does: () => void) => h('button.soft', { type: 'button', onclick: does }, name);
  if (l.waits) return h('div.rests', null, h('i', { html: I.waits }), h('span', null, t('look.waits.none')), h('button.soft', { type: 'button', onclick: (e: Event) => { const r = row(); r && ask(e.currentTarget as HTMLElement, r, (to) => app.waits(r, to)); } }, t('reader.followUpLater')), soft(t('reader.followUpDone'), () => app.waits(row(), null)));
  if (l.outbox) {
    const { state, error } = l.outbox;
    const wrong = state === 'failed' || state === 'unsure';
    if (state === 'sending' || state === 'checking') return h('div.rests', null, h('i', { html: I.send }), h('span', null, t(state === 'sending' ? 'outbox.sending' : 'outbox.checking')));
    if (wrong || error) return h('div.rests.wrong', null, h('i', { html: wrong ? I.info : I.offline }), h('span', null, state === 'unsure' ? t('outbox.unsure') : wrong ? (l.first ? t('outbox.notSent', { error: l.first }) : t('outbox.notSentUnknown')) : t('outbox.waiting', { when: clock(l.min) })), soft(t('common.edit'), () => app.ondraft(l)), soft(t(state === 'unsure' ? 'outbox.sendAgain' : 'outbox.tryAgain'), () => void boxes.sendNow(l)));
  }
  // What lies where nobody looks for it says so, and leads out of there.
  if (l.box === 'spam' || l.box === 'trash') return h('div.rests.put-away', null, h('i', { html: l.box === 'spam' ? I.shieldline : I.trash }), h('span', null, t(l.box === 'spam' ? 'mailbox.junk' : 'mailbox.trash')), soft(app.putsAs([l])[1], () => app.archive(row(), 'inbox')));
  if (!w || l.box !== 'later') return null;
  // "Comes back tomorrow, 08:00": the time is where the language puts it.
  const time = h('button.at-when', { type: 'button', title: `${t('look.ask.other')}  H`, 'aria-label': t('look.ask.other'), onclick: (e: Event) => { const r = row(); r && ask(e.currentTarget as HTMLElement, r, undefined, 'start'); } }, when(w.day, w.min), h('i', { html: I.down }));
  return h('div.rests', null, h('i', { html: l.goes ? I.send : I.later }), h('span', null, woven(l.goes ? 'look.done.goes' : 'look.done.back', { when: time })), l.goes ? soft(t('common.edit'), () => app.ondraft(l)) : null, l.goes ? soft(t('outbox.sendNow'), () => void boxes.sendNow(l)) : soft(t('look.later.now'), () => app.archive(row(), 'inbox')));
};

/** What lies left of the list and may take a letter as well (carry.ts). */
interface Takes { over(r: Row, x: number, y: number): boolean; drop(): boolean; away(): void }
let takes: Takes | null = null;
export const taken = (it: Takes) => void (takes = it);

const large = (icon: Own) => own(icon.replace(/width="18" height="18"/, 'width="22" height="22"'));
const LEFT = { archive: large(I.box), inbox: large(I.inbox), trash: large(I.bin) };
const FIRST = 58;
const EACH = 40;
const OPEN = 172;
/** To the left. */
type Goes = 'archive' | 'inbox' | 'trash';
class Pull {
  private row: Row | null = null;
  private x0 = 0;
  private id = -1;
  private on = false;
  /** How far. */
  private d = 0;
  private stop: When | null = null;
  private all: When[] = [];
  private by: 'hand' | 'pad' = 'hand';
  private deaf = 0;
  private last: number[] = [];
  private idle = 0;
  private hand = h('i.hand', { html: own('<svg width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><circle cx="10" cy="10" r="7.6"/><path class="m" d="M10 10V5.4"/><path class="h" d="M10 10h3.1"/></svg>') });
  private box = h('i.lids');
  private words = h('b');
  private small = h('small');
  private said = h('div.said-when', null, this.words, this.small);
  private tape = h('div.tape', null, this.hand, this.said, h('i.ticks'));
  private left = h('div.tape.left', null, this.box);
  private show = new Spring(0, [34, 1]);
  private armed = false;
  /** To the left it is put away, or it comes back from there. What isn't sent yet does neither. */
  private goes: Goes | null = null;
  /** The day that lay open before, and whether the hand is over it now. */
  private lay = 0;
  private there = false;
  /** Whoever has hold of one of several that were picked has hold of all of them (pick.ts). */
  group: (r: Row) => { later(w: When): void; goes(to: Goes): void } | null = () => null;

  constructor() {
    list.el.prepend(this.tape, this.left);
    list.el.addEventListener('pointerdown', (e) => {
      if (e.button || (e.target as Element).closest('.tools') || app.at.phone || thumb(e)) return;
      const r = list.find(e.clientY);
      if (!r?.letter || this.on) return;
      [this.row, this.x0, this.id] = [r, e.clientX, e.pointerId];
    });
    addEventListener('pointermove', (e) => {
      if (!this.row || e.pointerId !== this.id || this.by === 'pad') return;
      const dx = e.clientX - this.x0;
      if (!this.on) {
        // Straight to an hour goes aslant, too, however steeply it begins.
        if (Math.abs(dx) < 7) return;
        this.begin('hand');
        this.x0 += Math.sign(dx) * 7;
      }
      this.pull(e.clientX - this.x0, e.clientX, e.clientY);
    });
    const end = (e: PointerEvent) => {
      if (this.on && this.by === 'hand') e.type === 'pointerup' ? this.end() : this.cancel();
      else if (!this.on) this.row = null;
    };
    addEventListener('pointerup', end);
    addEventListener('pointercancel', end);
    addEventListener('keydown', (e) => this.on && e.key === 'Escape' && (e.stopPropagation(), this.cancel()), true);
    list.onside = (e) => this.pad(e);
  }
  /** A finger pulls at this one. */
  grip(r: Row) {
    if (this.on || !r.letter) return null;
    this.row = r;
    this.id = -7;
    this.begin('hand');
    return { move: (f: { dx: number; x: number; y: number }) => this.on && (app.at.phone ? this.pull(f.dx) : this.pull(f.dx, f.x, f.y)), end: () => this.on && this.end(), stop: () => this.on && this.cancel() };
  }
  private begin(by: 'hand' | 'pad') {
    this.by = by;
    this.on = true;
    this.all = stops();
    this.stop = null;
    this.armed = this.there = false;
    this.lay = time.day;
    this.words.textContent = this.small.textContent = '';
    const l = this.row!.letter!;
    this.goes = l.outbox || l.row.id < 0 || l.box === 'drafts' ? null : app.puts(l) === 'inbox' && (l.box !== 'spam' || set.left === 'archive') ? 'inbox' : set.left;
    if (this.goes) draw(this.box, LEFT[this.goes]);
    list.busy = true;
    // While one reads, the letter that lies open keeps its flap.
    if (!app.open.to || app.other) list.take(this.row!);
    list.tools.classList.remove('on');
    this.row!.el.classList.add('pulled');
    document.documentElement.classList.toggle('pulling', by === 'hand');
    this.show.go(1);
    run(this.step);
  }
  private pull(d: number, px = -1, py = -1) {
    const r = this.row!;
    const w = list.w;
    this.d = d;
    if (d >= 0) {
      // First it resists a little. Then it clicks open so far that one can read what is written there.
      const most = Math.max(OPEN + 14, Math.min(w * 0.62, w - 120));
      const far = d > FIRST ? OPEN + (d - FIRST) * 0.5 : d * 0.9;
      r.dx.go(far < most ? far : most + (far - most) * 0.06, d > FIRST ? [40, 0.8] : [60, 1]);
      // Over the calendar it is the hand that says when.
      const there = px > time.x;
      const above = there ? time.dayAt(px, py) : null;
      // On the way there it went past all the days. Here it is about the one that lay open, or the one the hand goes over.
      if (above !== null && above >= 0 && above !== this.lay) this.lay = above;
      if (there && (!this.there || time.day !== this.lay)) time.n.to < 2 || !this.there ? time.show(this.lay) : 0;
      this.there = there;
      const u = there && above === null ? time.under(px, py, true) : null;
      let next: When | null = null;
      // It can't come back in the past.
      const at = (day: number, min: number): When | null => (day < 0 ? null : { day, min: clamp(Math.round(min / 15) * 15, day ? 0 : Math.ceil((NOW + 5) / 15) * 15, 1425), name: dayName(day) });
      if (above !== null) next = at(above, this.stop?.min ?? 480);
      else if (u && u.min >= 0) next = at(u.day, u.min);
      else if (d > FIRST) next = this.all[Math.min(this.all.length - 1, Math.floor((d - FIRST) / (app.at.phone ? 21 : EACH)))];
      if (next?.day !== this.stop?.day || next?.min !== this.stop?.min) this.at(next);
    } else {
      if (this.stop) this.at(null);
      const most = this.goes ? Math.min(150, w * 0.5) : 0;
      r.dx.go(-d < most ? d : -most + (d + most) * 0.12, [60, 1]);
      const held = !!takes?.over(r, px, py);
      this.left.classList.toggle('out', held);
      const armed = -d > 70 && !!this.goes && !held;
      if (armed !== this.armed) {
        this.armed = armed;
        this.left.classList.toggle('armed', armed);
      }
    }
    app.wake();
    run(this.step);
  }
  private at(w: When | null) {
    const was = this.stop;
    this.stop = w;
    this.tape.classList.toggle('armed', !!w);
    look(this.row!.letter!, w);
    if (!w) return;
    const later = !was || w.day * 1440 + w.min > was.day * 1440 + was.min;
    this.words.textContent = w.name;
    this.small.textContent = w.day < 2 || w.name === DAYS[weekday(w.day)] ? clock(w.min) : timed(date3(w.day), clock(w.min));
    this.said.animate([{ transform: `translateY(${later ? 9 : -9}px)`, opacity: 0.15 }, { transform: 'none', opacity: 1 }], { duration: 190, easing: 'cubic-bezier(.2,1.2,.4,1)' });
  }
  private end() {
    const [r, w, armed, goes] = [this.row!, this.stop, this.armed && this.d < 0, this.goes];
    this.over();
    const all = this.group(r);
    if (w) all ? all.later(w) : app.later(r, w);
    else if (takes?.drop()) r.gone || r.dx.go(0, [27, 0.62]);
    else if (armed) all ? all.goes(goes!) : app.archive(r, goes!);
    else r.dx.go(0, [27, 0.62]);
    app.wake();
  }
  private cancel() {
    const r = this.row!;
    if (this.stop) look(r.letter!, null);
    takes?.away();
    this.over();
    r.dx.go(0, [27, 0.62]);
    app.wake();
  }
  private over() {
    const r = this.row!;
    r.el.classList.remove('pulled');
    document.documentElement.classList.remove('pulling');
    this.on = false;
    this.row = null;
    this.by = 'hand';
    this.show.go(0);
    this.shown = r;
    // The click that belongs to letting go opens nothing.
    setTimeout(() => ((list.busy = false), list.point()));
    run(this.step);
  }
  private shown: Row | null = null;

  /** Two fingers on a pad. Whether they are still on it one doesn't get to know, so it goes by how they slow down. */
  private pad(e: WheelEvent) {
    const now = performance.now();
    if (now < this.deaf) return (this.deaf = now + 90), true;
    const side = Math.abs(e.deltaX) > Math.abs(e.deltaY) * 1.2;
    if (!this.on) {
      if (!side || Math.abs(e.deltaX) < 1.5) return false;
      const r = list.find(e.clientY);
      if (!r?.letter) return true;
      this.row = r;
      this.d = 0;
      this.last = [];
      this.begin('pad');
    } else if (this.by === 'hand') return true;
    this.pull(this.d - e.deltaX);
    this.last.push(Math.abs(e.deltaX));
    const l = this.last.slice(-6);
    const runs = l.length === 6 && l.every((v, i) => !i || v <= l[i - 1]) && l[5] < l[0] * 0.72 && l[5] > 0;
    clearTimeout(this.idle);
    if (runs && (this.stop || this.armed)) return (this.deaf = now + 140), this.end(), true;
    this.idle = window.setTimeout(() => this.on && this.by === 'pad' && this.end(), 380);
    return true;
  }
  private step = (dt: number) => {
    this.show.step(dt);
    const r = this.row ?? this.shown;
    if (!r) return false;
    const a = clamp(this.show.x);
    const x = r.dx.x;
    const y = r.y - list.sy.x;
    const hh = r.full * clamp(r.there.x);
    const s = this.tape.style;
    s.transform = this.left.style.transform = `translate3d(0,${y.toFixed(2)}px,0)`;
    s.height = this.left.style.height = `${hh.toFixed(1)}px`;
    s.width = `${Math.max(0, x).toFixed(1)}px`;
    s.opacity = String(a * smooth(8, 40, x));
    s.setProperty('--x', `${(x + Math.max(0, this.d - FIRST) * 0.8).toFixed(1)}px`);
    s.visibility = x > 2 ? 'visible' : 'hidden';
    this.left.style.width = `${Math.max(0, -x).toFixed(1)}px`;
    this.left.style.opacity = String(a * smooth(8, 40, -x));
    this.left.style.visibility = x < -2 ? 'visible' : 'hidden';
    if (x > 0) {
      const m = this.hand.querySelector<SVGElement>('.m')!;
      const hr = this.hand.querySelector<SVGElement>('.h')!;
      const turn = Math.max(0, this.d) * 2.6;
      m.style.transform = `rotate(${turn.toFixed(1)}deg)`;
      hr.style.transform = `rotate(${(turn / 12).toFixed(1)}deg)`;
    } else {
      const k = smooth(16, 74, -x);
      const lid = this.box.querySelector<SVGElement>('.lid');
      if (lid) lid.style.transform = `translate(${(-1.5 * k).toFixed(2)}px,${(-3.4 * k).toFixed(2)}px) rotate(${(-24 * k).toFixed(1)}deg)`;
      this.box.style.transform = `scale(${mix(0.86, this.armed ? 1.12 : 1, k).toFixed(3)})`;
    }
    if (this.row) return true;
    if (r.dx.still(0.05) || a < 0.002) return (s.visibility = this.left.style.visibility = 'hidden'), (this.shown = null), false;
    return true;
  };
}
export const pull = new Pull();
