// What is in the calendar. A month is asked for once and kept, and asked for again when something in it has changed. What
// one does is seen at once: until its calendar has answered, it is held against whatever an older answer still says.
import { api } from '../../lib/api';
import type { Birthday, CalendarInfo, EditScope, EventDetail, EventInput, Occurrence, PartStat, Task as RealTask, TaskInput } from '../../lib/api/types';
import { t } from '../../lib/i18n';
import { cal as store, calendarName, ymd } from '../../lib/stores/calendar.svelte';
import { errorMessage, outOfReach, toasts } from '../../lib/stores/toasts.svelte';
import { ui } from '../../lib/stores/ui.svelte';
import { birthdayOccurrences } from '../../lib/utils/birthdays';
import { localZone, sameZone } from '../../lib/utils/timezone';
import { set } from '../set';
import { taskOf, ticked } from '../real/tasks';
import { dateOf, dayOf, minOf, moment, people, person, type Ev, type Id, type Letter, type Task } from '../world';

/** `offer`: a time one has suggested to somebody. `keep`: what happens when one presses on what is only outlined. */
export interface Note extends Ev { rest?: Letter; task?: Task; offer?: { sent?: boolean; tell: (e: Note) => void; drop: () => void }; keep?: () => void }
export interface Lay { ev: Note; lane: number; many: number }
/** `rows`: in which line each of them is, where several days lie side by side. */
export interface Day { all: Note[]; lay: Lay[]; rows: number[] }

// ---------- The calendars ----------

/** One of the calendars. An account has one, or several of them. */
export interface Calendar { id: Id; name: string; to: Id; colour: string; fixed: boolean; real: CalendarInfo | null }
export const BIRTHDAYS = 'birthdays';
export const calendars: Calendar[] = [];
export const calendar = (id: Id | undefined) => calendars.find((c) => c.id === id);
/** Somewhere else their colours are loud. Here they are as quiet as those of people. */
const tones = new Map<string, string>();
export const tone = (hex: string) => {
  let c = tones.get(hex);
  if (c) return c;
  const n = parseInt(hex.slice(1, 7), 16) || 0;
  const [r, g, b] = [n >> 16, (n >> 8) & 255, n & 255].map((x) => x / 255);
  const [max, min] = [Math.max(r, g, b), Math.min(r, g, b)];
  const d = max - min;
  const hue = !d ? 0 : max === r ? ((g - b) / d + 6) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  tones.set(hex, (c = d < 0.09 ? '' : `hsl(${Math.round(hue * 60)} ${Math.round(56 + 24 * Math.min(1, d))}% 74%)`));
  return c;
};
export function syncCalendars() {
  calendars.splice(0, calendars.length, ...store.calendars.map((c) => ({ id: String(c.id), name: calendarName(c), to: c.accountId === null ? '' : String(c.accountId), colour: tone(c.color), fixed: c.readOnly, real: c })));
  if (births.length) calendars.push({ id: BIRTHDAYS, name: t('birthdays.calendar'), to: '', colour: '', fixed: true, real: null });
}
/** Where something new goes that has to do with this account: into its own calendar, or into one's first. */
export function calendarFor(id: Id | null = null): Id | undefined {
  const first = store.defaultCalendar();
  if (id && String(first?.accountId) !== id) {
    const own = store.writable.filter((c) => String(c.accountId) === id && c.visible);
    const c = own.find((x) => x.isDefault) ?? own[0];
    if (c) return String(c.id);
  }
  return first && String(first.id);
}
let births: Birthday[] = [];
/** To which account something belongs. */
export const accountOf = (e: Note): Id => e.task?.to ?? e.rest?.to ?? calendar(e.cal)?.to ?? '';
export const mine = (e: Note) => !e.who.length || e.who[0] === 'you';
/** Whoever it is with gives it their colour. What is in a calendar that isn't one's first has the one of that calendar, and
 *  what is only one's own has none. */
export function colourOf(e: Note): string {
  if (!mine(e)) return people[e.who[0]].colour;
  if (e.task || e.rest || e.offer) return '';
  const c = calendar(e.cal);
  // An event may have been given one of its own.
  if (e.colour && c && e.colour !== c.real?.color) return tone(e.colour);
  return c?.real && !c.real.isDefault ? c.colour : '';
}

// ---------- What happens at the same time lies side by side ----------

export function lay(all: Note[]): Lay[] {
  const out: Lay[] = [];
  let group: Note[] = [];
  let end = -1;
  const high = (e: Note) => Math.max(e.to, e.from + 25);
  const close = () => {
    const cols: number[] = [];
    const at = group.map((e) => {
      let i = cols.findIndex((t) => t <= e.from);
      if (i < 0) i = cols.push(0) - 1;
      cols[i] = high(e);
      return i;
    });
    group.forEach((ev, i) => out.push({ ev, lane: at[i], many: cols.length }));
    group = [];
  };
  for (const e of all.filter((x) => !x.allDay)) {
    if (group.length && e.from >= end) close(), (end = -1);
    group.push(e);
    end = Math.max(end, high(e));
  }
  close();
  return out;
}

// ---------- What there is ----------

/** One may see a slip in several pieces: one for each week it goes through, and one after midnight. */
/** The days one is away, as one slip. */
export const AWAY = 'away';
export const whole = (id: Id) => id.replace(/[|+].*$/, '');
const keyOf = (o: Occurrence) => `${o.calendarId}/${o.uid}/${o.recurrenceId ? JSON.stringify(o.recurrenceId) : ''}`;
const SAYS: Record<PartStat, 'asked' | 'yes' | 'maybe' | 'no'> = { needsAction: 'asked', accepted: 'yes', tentative: 'maybe', declined: 'no', delegated: 'no' };
const covers = (e: Note, d: number) => (e.until === undefined ? e.day === d : e.day <= d && d <= e.until);
interface Month { from: number; to: number; events: Occurrence[]; tasks: RealTask[]; notes: Note[]; got: number; stale: boolean; used: number; says: string }
/** `done`: when the answer to it came. Before that no other answer counts. */
interface Held { note: Note | null; done: number }

export class Book {
  /** Calendars one doesn't want to see. The server knows it already, or will in a moment. */
  readonly hidden = new Set<Id>();
  private months = new Map<number, Month>();
  private late: RealTask[] = [];
  private notes = new Map<Id, Note>();
  private was = new Map<Id, string>();
  private names = new Map<string, Id>();
  private born = new Map<number, Id>();
  private own = new Map<Id, Held>();
  /** Letters that come back, and times one has suggested. No calendar knows about them. */
  private slips = new Map<Id, Note>();
  private known = new Map<number, Day>();
  private lanes = new Map<number, Map<Id, number>>();
  /** What isn't agreed yet: it is shown, but it isn't there. */
  ghost: Note | null = null;
  /** What has just come. It is seen to arrive. */
  readonly fresh = new Set<Id>();
  /** What was taken away. It is seen to leave. */
  readonly left = new Set<Id>();
  private tick = 0;
  private wants = new Set<number>();
  private count = 0;
  onchange = () => {};
  private changed() {
    this.known.clear();
    this.lanes.clear();
    this.onchange();
  }
  renew = () => this.changed();

  // ----- Asking for it

  private keyAt = (d: number) => {
    const x = dateOf(d);
    return x.getFullYear() * 12 + x.getMonth();
  };
  private month(key: number): Month | undefined {
    const m = this.months.get(key);
    if (m) m.used = ++this.count;
    if (!m || m.stale) this.want(key);
    return m;
  }
  private want(key: number) {
    if (this.wants.has(key)) return;
    if (!this.wants.size) queueMicrotask(() => void (this.loads = this.load()));
    this.wants.add(key);
  }
  private loads: Promise<void> = Promise.resolve();
  /** Once everything between two days is known, or nobody can say it right now. */
  async sure(from: number, to: number) {
    for (let k = this.keyAt(from); k <= this.keyAt(to); k++) this.month(k);
    await null;
    await this.loads;
  }
  knows = (d: number) => this.months.has(this.keyAt(d));
  /** Asks for the months one looks at, those next to each other at once. */
  private async load() {
    const keys = [...this.wants].sort((a, b) => a - b);
    this.wants.clear();
    if (!keys.length) return;
    const asked = ++this.tick;
    for (const k of keys) {
      const m = this.months.get(k);
      if (m) m.stale = false;
    }
    const groups: number[][] = [];
    for (const k of keys) (groups.at(-1)?.at(-1) === k - 1 ? groups.at(-1)! : groups[groups.push([]) - 1]).push(k);
    const begins = (k: number) => new Date(Math.floor(k / 12), k % 12, 1).getTime();
    let news = false;
    await Promise.all(groups.map(async (g) => {
      const [from, to] = [begins(g[0]), begins(g.at(-1)! + 1)];
      try {
        const [events, tasks] = await Promise.all([api.calendar.occurrences(from - 864e5, to + 864e5), set.jobs ? api.tasks.due(from, to) : []]);
        const all = events.filter((o) => o.taskId == null).concat(ui.settings.calendarBirthdays ? birthdayOccurrences(births, from - 864e5, to) : []);
        for (const k of g) {
          const [a, b] = [begins(k), begins(k + 1)];
          const m = this.months.get(k);
          if (m && m.got > asked) continue;
          // An event may last into the month, or begin before it.
          const some = all.filter((o) => o.start < b + 864e5 && o.end > a - 864e5);
          const due = tasks.filter((x) => { const at = x.dueAt ?? (x.dueDate ? new Date(`${x.dueDate}T00:00:00`).getTime() : 0); return at >= a && at < b; });
          const says = JSON.stringify([some, due]);
          if (m?.says === says) {
            m.got = asked;
            continue;
          }
          const next: Month = { from: a, to: b, events: some, tasks: due, notes: [], got: asked, stale: false, used: m?.used ?? this.count, says };
          this.fill(next, m);
          this.months.set(k, next);
          news = true;
        }
      } catch (e) {
        for (const k of g) { const m = this.months.get(k); if (m) m.stale = true; }
        if (!outOfReach(e)) toasts.error(errorMessage(e));
      }
    }));
    news = this.settle(asked) || news;
    if (this.months.size > 30) for (const [k] of [...this.months].sort((a, b) => a[1].used - b[1].used).slice(0, 8)) this.months.delete(k);
    if (news) this.changed();
  }
  /** What the calendars have answered is true now, and need no longer be held. */
  private settle(asked: number) {
    let some = false;
    for (const [id, h] of this.own) if (h.done < asked) this.own.delete(id), (some = true);
    return some;
  }
  private fill(m: Month, before?: Month) {
    m.notes = [...m.events.filter((o) => ui.settings.showDeclined || o.myStatus !== 'declined').map((o) => this.noteOf(o)), ...m.tasks.map((x) => this.due(x))];
    if (!before) return;
    // Something has come from somewhere else while one looks at it: it is seen to come, and to go.
    const [had, has] = [new Set(before.notes.map((n) => n.id)), new Set(m.notes.map((n) => n.id))];
    for (const id of has) if (!had.has(id) && !this.own.has(id)) this.fresh.add(id);
    for (const id of had) if (!has.has(id) && !this.own.has(id)) this.left.add(id);
  }
  /** Something in it is different: whatever one looks at is asked for again, the rest when one comes to it. */
  stale() {
    for (const m of this.months.values()) m.stale = true;
    for (const [k] of [...this.months].sort((a, b) => b[1].used - a[1].used).slice(0, 7)) this.want(k);
    void this.overdue();
  }
  /** What should have been done already lies in today. */
  async overdue() {
    try {
      const late = set.jobs ? await api.tasks.due(0, moment(0, 0)) : [];
      if (JSON.stringify(late) === JSON.stringify(this.late)) return;
      this.late = late;
      this.changed();
    } catch { /* then one sees it a little later */ }
  }
  /** The calendars, and the birthdays. */
  async calendars() {
    const [bs] = await Promise.all([api.calendar.birthdays().catch(() => births), store.loadCalendars()]);
    births = bs;
    syncCalendars();
    this.hidden.clear();
    for (const c of calendars) if (c.real && !c.real.visible) this.hidden.add(c.id);
    if (!ui.settings.calendarBirthdays) this.hidden.add(BIRTHDAYS);
    this.stale();
    this.changed();
  }
  /** Shows a calendar, or puts it away. */
  show(id: Id, on: boolean) {
    on ? this.hidden.delete(id) : this.hidden.add(id);
    const c = calendar(id);
    if (id === BIRTHDAYS) ui.set('calendarBirthdays', on);
    else if (c?.real) c.real.visible = on;
    const told = c?.real ? api.calendar.setVisible(c.real.id, on) : Promise.resolve();
    told.then(() => this.stale(), (e) => toasts.error(errorMessage(e)));
    this.changed();
  }
  /** Midnight has gone by. */
  shift(days: number) {
    this.notes.clear();
    this.was.clear();
    for (const h of this.own.values()) if (h.note) h.note = { ...h.note, day: h.note.day - days, until: h.note.until === undefined ? undefined : h.note.until - days };
    for (const [id, n] of this.slips) this.slips.set(id, { ...n, day: n.day - days });
    for (const m of this.months.values()) this.fill(m);
    void this.overdue();
    this.changed();
  }

  // ----- An appointment

  private idOf(o: Occurrence): Id {
    const key = keyOf(o);
    let id = this.names.get(key);
    if (id) return id;
    // What one has agreed to in a letter is the same one in the calendar.
    const agreed = this.own.get(`i${o.uid}`)?.note;
    id = this.born.get(o.eventId) ?? (agreed && agreed.day === dayOf(o.start) ? agreed.id : `e${this.names.size}`);
    this.names.set(key, id);
    this.born.delete(o.eventId);
    return id;
  }
  private noteOf(o: Occurrence): Note {
    const id = this.idOf(o);
    const says = JSON.stringify(o);
    const old = this.notes.get(id);
    if (old && this.was.get(id) === says) return old;
    this.was.set(id, says);
    const n = noteOf(o, id);
    this.notes.set(id, n);
    return n;
  }
  /** What is to be done lies in its day, too. */
  private due(real: RealTask): Note {
    const task = taskOf(real);
    const long = real.minutes || 30;
    const n: Note = { id: task.id, day: task.day ?? 0, from: task.min ?? 0, to: (task.min ?? 0) + long, allDay: task.min === undefined, title: task.title, who: task.who ? [task.who] : ['you'], cal: undefined, task };
    this.notes.set(n.id, n);
    return n;
  }

  // ----- A day

  private on(d: number): Note[] {
    const all = new Map<Id, Note>();
    const add = (e: Note) => {
      if (covers(e, d)) all.set(e.id, e);
      // It goes on after midnight.
      else if (!e.allDay && e.to > 1440 && e.day === d - 1) all.set(e.id, { ...e, id: `${e.id}+`, day: d, from: 0, to: e.to - 1440, tail: true });
    };
    // What should have been done by now lies in today, and isn't also where it should have been done.
    for (const e of this.month(this.keyAt(d))?.notes ?? []) if (!this.own.has(e.id) && !(e.task && d < 0)) add(e);
    for (const { note } of this.own.values()) if (note) add(note);
    if (!d && set.jobs) for (const x of this.late) { const e = this.due(x); if (!this.own.has(e.id)) all.set(e.id, { ...e, day: 0, allDay: true, from: 0, to: 0 }); }
    for (const x of ticked.values()) if (x.day === d && set.jobs) all.set(x.id, { ...this.due(x.real), day: d });
    for (const e of this.slips.values()) add(e);
    if (this.gone) add(this.gone);
    if (this.ghost?.day === d) all.set(this.ghost.id, this.ghost);
    return this.hidden.size ? [...all.values()].filter((e) => !e.cal || !this.hidden.has(e.cal)) : [...all.values()];
  }
  /** What lasts for days keeps its line through the week. */
  private lanesOf(d: number) {
    const first = d - ((dateOf(d).getDay() + 6 - set.starts + 7) % 7);
    let lanes = this.lanes.get(first);
    if (lanes) return lanes;
    this.lanes.set(first, (lanes = new Map()));
    const all = new Map<Id, Note>();
    for (let i = 0; i < 7; i++) for (const e of this.on(first + i)) if (e.allDay && !all.has(e.id)) all.set(e.id, e);
    const long = (e: Note) => Math.min(6, (e.until ?? e.day) - first) - Math.max(0, e.day - first);
    const taken: boolean[][] = [];
    for (const e of [...all.values()].sort((a, b) => long(b) - long(a) || a.day - b.day || +!!a.task - +!!b.task || a.title.localeCompare(b.title))) {
      const [a, b] = [Math.max(0, e.day - first), Math.min(6, (e.until ?? e.day) - first)];
      let n = 0;
      while (taken[n]?.slice(a, b + 1).some(Boolean)) n++;
      taken[n] ??= Array(7).fill(false);
      taken[n].fill(true, a, b + 1);
      lanes.set(e.id, n);
    }
    return lanes;
  }
  day(d: number): Day {
    let k = this.known.get(d);
    if (k) return k;
    const all = this.on(d);
    const lanes = all.some((e) => e.allDay) ? this.lanesOf(d) : null;
    const lane = (e: Note) => lanes?.get(e.id) ?? 0;
    all.sort((a, b) => +!!b.allDay - +!!a.allDay || (a.allDay ? lane(a) - lane(b) : 0) || a.from - b.from || b.to - a.to || (a.id < b.id ? -1 : 1));
    // Whatever has an hour lies in the lines that are left.
    const taken = new Set(all.filter((e) => e.allDay).map(lane));
    let next = -1;
    const rows = all.map((e) => {
      if (e.allDay) return lane(e);
      do next++; while (taken.has(next));
      return next;
    });
    this.known.set(d, (k = { all, lay: lay(all), rows }));
    return k;
  }

  // ----- Changing it

  /** Everything one has in the hand, as it is now. Gives back how one comes back to it. */
  mark() {
    const [own, slips] = [new Map(this.own), new Map(this.slips)];
    return () => {
      for (const id of [...this.own.keys(), ...this.slips.keys()]) if (!own.has(id) && !slips.has(id) && !this.notes.has(id)) this.left.add(id);
      [this.own, this.slips] = [new Map(own), new Map(slips)];
      this.changed();
    };
  }
  /** How it looks from now on. That is only here, until it is told to its calendar. */
  put(e: Note, fresh = true) {
    e = { ...e, id: whole(e.id) };
    if (fresh) this.fresh.add(e.id);
    this.left.delete(e.id);
    if (e.rest || e.offer) this.slips.set(e.id, e);
    else this.slips.delete(e.id), this.own.set(e.id, { note: e, done: Infinity });
    this.changed();
    e.offer?.tell(e);
  }
  drop(id: Id) {
    id = whole(id);
    this.left.add(id);
    if (!this.slips.delete(id)) this.own.set(id, { note: null, done: Infinity });
    this.changed();
  }
  haunt(e: Note | null) {
    if (e === this.ghost) return;
    this.ghost = e;
    if (e) this.fresh.add(e.id);
    this.changed();
  }
  /** The letters that come back, each at its hour. Those that are still on their way there come by themselves. */
  readonly onway = new Set<Id>();
  rests(all: Note[]) {
    const now = new Map(all.map((n) => [n.id, n]));
    let some = false;
    for (const [id, n] of this.slips) if (n.rest && !now.has(id)) this.slips.delete(id), this.left.add(id), (some = true);
    for (const [id, n] of now) {
      const old = this.slips.get(id);
      if (old && old.day === n.day && old.from === n.from && old.title === n.title) {
        old.rest = n.rest;
        continue;
      }
      if (!old && this.months.size) this.fresh.add(id);
      this.slips.set(id, n);
      some = true;
    }
    if (some) this.changed();
  }
  /** The days on which one isn't there. They lie over the calendar, nothing of it is written into it. */
  private gone: Note | null = null;
  absent(at: { day: number; until: number } | null) {
    if (at?.day === this.gone?.day && at?.until === (this.gone?.until ?? this.gone?.day)) return;
    if (!at) this.left.add(AWAY);
    else if (!this.gone) this.fresh.add(AWAY);
    this.gone = at && { id: AWAY, day: at.day, until: at.until > at.day ? at.until : undefined, from: 0, to: 1440, allDay: true, title: t('look.away.title'), who: ['you'], fixed: true };
    this.changed();
  }
  find(day: number, title: string) {
    return this.day(day).all.find((e) => e.title === title && !e.ghost) ?? null;
  }
  get(id: Id): Note | null {
    id = whole(id);
    const h = this.own.get(id);
    return h ? h.note : (this.slips.get(id) ?? this.notes.get(id) ?? (id === AWAY ? this.gone : null));
  }
  /** The appointment an invitation is for, if it is in a calendar already. Of a series it is the one on that day. */
  of(uid: string, day: number): Note | null {
    const all = [...this.day(day).all, ...this.notes.values()].filter((e) => e.real?.uid === uid);
    const e = all.find((x) => x.day === day) ?? all.find((x) => !x.real!.isRecurring);
    return e ? this.get(e.id) : null;
  }
  /** What else there is at that time. */
  clash(day: number, from: number, to: number, not = '') {
    return this.day(day).all.filter((e) => !e.allDay && !e.ghost && !e.rest && !e.task && !e.offer && !e.no && !e.free && !e.gone && e.title !== not && whole(e.id) !== not && e.from < to && e.to > from);
  }

  // ----- Telling it

  private details = new Map<Id, Promise<EventDetail>>();
  /** Everything about it: whoever is invited, what is written there. */
  detail(e: Note): Promise<EventDetail> | null {
    const o = e.real;
    if (!o || o.eventId < 0) return null;
    const p = api.calendar.detail(o.eventId, o.recurrenceId);
    this.details.set(e.id, p);
    p.catch(() => this.details.delete(e.id));
    return p;
  }
  private made = new Map<Id, Promise<number>>();
  /** What waits until one can't take it back any more: others hear of it. */
  private waits = new Map<() => void, number>();
  private heard(ids: Id[]) {
    this.tick++;
    for (const id of ids) {
      const h = this.own.get(id);
      if (h) h.done = this.tick;
      this.details.delete(id);
    }
    this.stale();
  }
  /** Lets it be known. Gives back how one takes it back: before anybody has heard of it, nobody ever will. */
  private tell(ids: Id[], wait: number, run: () => Promise<() => Promise<unknown>>, restore: () => void) {
    let state: 'waits' | 'told' | 'back' = 'waits';
    let undo: Promise<() => Promise<unknown>> | null = null;
    const failed = (e: unknown) => {
      for (const id of ids) this.own.delete(id);
      this.changed();
      this.stale();
      toasts.error(errorMessage(e));
    };
    const go = () => {
      if (state !== 'waits') return;
      state = 'told';
      clearTimeout(this.waits.get(go));
      this.waits.delete(go);
      undo = run();
      undo.then(() => this.heard(ids), failed);
    };
    if (wait) this.waits.set(go, window.setTimeout(go, wait));
    else go();
    return () => {
      if (state === 'back') return;
      const was = state;
      state = 'back';
      restore();
      if (was === 'waits') {
        clearTimeout(this.waits.get(go));
        this.waits.delete(go);
        for (const id of ids) { const h = this.own.get(id); if (h) h.done = this.tick; }
        return;
      }
      undo!.then((f) => f()).then(() => this.heard(ids), failed);
    };
  }
  /** The window goes away: whatever still waits is told now. */
  flush() {
    for (const go of [...this.waits.keys()]) go();
  }
  /** Whether others are told when it changes. */
  private heeds = (e: Note | null) => !!e && !e.task && (!mine(e) || !!e.real?.hasAttendees);
  /** One of them is different now, and its calendar is told. `was`: how it was, if it was. Gives back the way back.
   *  `scope`: whether it is only this one of a series. */
  save(was: Note | null, now: Note, scope: EditScope = 'all', more: Partial<EventInput> = {}): () => void {
    const id = whole(now.id);
    const back = () => {
      if (was) this.put(was, false);
      else this.drop(id);
    };
    if (now.task) return this.tell([id], 0, () => this.saveTask(was!, now), back);
    if (!was) return this.tell([id], this.heeds(now) ? this.wait : 0, async () => {
      const p = api.calendar.create({ ...inputOf(now), ...more });
      this.made.set(id, p);
      const made = await p;
      this.born.set(made, id);
      return () => api.calendar.remove(made, null, 'all');
    }, back);
    const others = scope === 'this' ? [] : this.alike(was, scope);
    if (others.length) for (const e of others) this.own.set(e.id, { note: { ...e, ...shifted(e, was, now), title: now.title, place: now.place }, done: Infinity });
    if (others.length) this.changed();
    const restore = () => {
      for (const e of others) this.own.set(e.id, { note: e, done: Infinity });
      back();
    };
    return this.tell([id, ...others.map((e) => e.id)], was.series || this.heeds(was) || this.heeds(now) ? this.wait : 0, async () => {
      const at = await this.where(was);
      const [a, b] = [timesOf(was), timesOf(now)];
      const moved = !Object.keys(more).length && same(was, now) && !!was.allDay === !!now.allDay;
      if (moved) {
        await api.calendar.move(at.eventId, at.recurrenceId, scope, b.start, b.end);
        return () => api.calendar.move(at.eventId, at.recurrenceId, scope, a.start, a.end);
      }
      const d = await (this.details.get(id) ?? api.calendar.detail(at.eventId, at.recurrenceId));
      const before = { ...detailInput(d), start: a.start, end: a.end, startDate: a.startDate, endDate: a.endDate };
      await api.calendar.update(at.eventId, at.recurrenceId, scope, { ...before, ...changes(was, now, before), ...more });
      return () => api.calendar.update(at.eventId, at.recurrenceId, scope, before);
    }, restore);
  }
  /** It isn't there any more. */
  remove(e: Note, scope: EditScope = 'all'): () => void {
    e = this.get(e.id) ?? e;
    if (e.task) {
      const { real } = e.task;
      this.drop(e.id);
      return this.tell([e.id], 0, async () => {
        await api.tasks.remove(real.id);
        return () => api.tasks.restore(real.id);
      }, () => this.put(e, false));
    }
    const others = scope === 'this' ? [] : this.alike(e, scope);
    for (const x of [e, ...others]) this.drop(x.id);
    return this.tell([e.id, ...others.map((x) => x.id)], this.wait, async () => {
      const at = await this.where(e);
      const d = await api.calendar.detail(at.eventId, at.recurrenceId).catch(() => null);
      await api.calendar.remove(at.eventId, at.recurrenceId, scope);
      return async () => {
        if (!d) return;
        const made = await api.calendar.create({ ...detailInput(d), ...(scope === 'this' ? { rrule: null } : {}) });
        this.born.set(made, e.id);
      };
    }, () => { for (const x of [e, ...others]) this.put(x, false); });
  }
  /** One says whether one comes. `invite`: by the message one was invited with. It is said of all of a series. */
  answer(e: Note, status: PartStat, invite?: number): () => void {
    const had = this.get(e.id);
    e = had ?? e;
    const was = e.real?.myStatus ?? 'needsAction';
    const others = e.series ? this.alike(e, 'all') : [];
    const hides = status === 'declined' && !ui.settings.showDeclined;
    for (const x of [e, ...others]) hides ? this.drop(x.id) : this.put({ ...x, ghost: undefined, keep: undefined, ...statusOf(status) }, !had);
    const say = async (s: PartStat) => {
      if (invite !== undefined) return api.calendar.respondInvite(invite, s);
      await api.calendar.respond((await this.where(e)).eventId, s);
    };
    return this.tell([e, ...others].map((x) => x.id), this.wait, async () => {
      await say(status);
      return () => (was === 'needsAction' ? Promise.resolve() : say(was));
    }, () => {
      for (const x of others) this.put(x, false);
      had ? this.put(had, false) : this.drop(e.id);
    });
  }
  /** Something happens to one of them that only its calendar can do: whatever it says then is asked for again. */
  async asks(ids: Id[], f: () => Promise<unknown>): Promise<boolean> {
    try {
      await f();
      this.heard(ids);
      return true;
    } catch (e) {
      for (const id of ids) this.own.delete(id);
      this.changed();
      this.stale();
      toasts.error(errorMessage(e));
      return false;
    }
  }
  /** Its place in the calendar, also if it has only just been made. */
  private async where(e: Note): Promise<{ eventId: number; recurrenceId: Occurrence['recurrenceId'] }> {
    const o = e.real ?? this.notes.get(whole(e.id))?.real;
    if (o) return o;
    const made = await this.made.get(whole(e.id));
    if (made === undefined) throw { kind: 'notFound', message: '' };
    return { eventId: made, recurrenceId: null };
  }
  /** The others of its series that one knows of. */
  private alike(e: Note, scope: EditScope): Note[] {
    if (!e.series) return [];
    const all = new Map<Id, Note>();
    for (const m of this.months.values()) for (const x of m.notes) if (x.series === e.series && x.id !== e.id && (scope === 'all' || x.day > e.day)) all.set(x.id, x);
    return [...all.values()];
  }
  private async saveTask(was: Note, now: Note): Promise<() => Promise<unknown>> {
    const { real } = now.task!;
    const input = (n: Note): TaskInput => ({
      listId: real.listId, parentId: real.parentId, title: n.title, notes: real.notes, important: real.important,
      dueDate: ymd(dateOf(n.day)), dueAt: n.allDay ? null : moment(n.day, n.from), minutes: n.allDay ? null : n.to - n.from === 30 && !real.minutes ? null : n.to - n.from,
    });
    // Whoever changes it elsewhere right after that goes on from there.
    const write = async (id: number, n: Note) => taskOf(await api.tasks.update(id, input(n)), true).real.id;
    let id = await write(real.id, now);
    return async () => (id = await write(id, was));
  }
  /** How long one can take something back that others would hear of. */
  wait = 6000;
}

// ---------- From the calendar's words to ours, and back ----------

const statusOf = (s: PartStat | null) => ({ maybe: s === 'tentative' || undefined, no: s === 'declined' || undefined, open: s === 'needsAction' || undefined });
export function noteOf(o: Occurrence, id: Id): Note {
  const who = (o.guests ?? []).filter((g) => g.email).map((g) => person({ name: g.name ?? '', email: g.email })).filter((x) => x !== 'you');
  const long = !o.allDay && o.end - o.start >= 864e5;
  const day = o.allDay && o.startDate ? dayOf(new Date(`${o.startDate}T00:00:00`)) : dayOf(o.start);
  const last = o.allDay && o.endDate ? dayOf(new Date(`${o.endDate}T00:00:00`)) - 1 : dayOf(o.end - 1);
  const from = minOf(o.start);
  return {
    id, day, real: o,
    from: o.allDay ? 0 : from,
    // As the clocks say it, also in the night in which they are changed.
    to: o.allDay ? 1440 : Math.max(from, (dayOf(o.end) - day) * 1440 + minOf(o.end)),
    allDay: o.allDay || long || undefined,
    hours: long || undefined,
    until: (o.allDay || long) && last > day ? last : undefined,
    title: (o.calendarId < 0 ? o.title.replace(/^\p{Extended_Pictographic}\s*/u, '') : o.title) || t('fileViewer.noTitle'),
    who: o.calendarId < 0 ? [birthdayOf(o)] : who.length ? who : ['you'],
    place: o.location ?? undefined,
    link: o.conferenceUrl ?? undefined,
    cal: o.calendarId < 0 ? BIRTHDAYS : String(o.calendarId),
    colour: (o.calendarId >= 0 && o.color) || undefined,
    series: o.isRecurring ? `${o.calendarId}/${o.uid}` : undefined,
    fixed: o.readOnly || undefined,
    theirs: o.invited || undefined,
    free: o.transparent || undefined,
    gone: o.status === 'cancelled' || undefined,
    ...(o.hasAttendees ? statusOf(o.myStatus) : {}),
    says: o.guests?.length ? Object.fromEntries(o.guests.map((g) => [g.email.toLowerCase(), SAYS[g.partstat]])) : undefined,
  };
}
/** Whose birthday it is: an address book has their address, too, if one has written to them. */
const birthdayOf = (o: Occurrence): Id => {
  const name = o.title.replace(/^\p{Extended_Pictographic}\s*/u, '');
  return Object.values(people).find((p) => p.name === name && p.id !== 'you')?.id ?? person({ name, email: '' }, 'people');
};
/** When it begins and ends, as a calendar keeps it. */
export function timesOf(n: Note): Pick<EventInput, 'allDay' | 'start' | 'end' | 'startDate' | 'endDate'> {
  if (!n.allDay || n.hours) return { allDay: false, start: moment(n.day, n.from), end: moment(n.day, n.to), startDate: null, endDate: null };
  const last = (n.until ?? n.day) + 1;
  return { allDay: true, start: moment(n.day, 0), end: moment(last, 0), startDate: ymd(dateOf(n.day)), endDate: ymd(dateOf(last)) };
}
const guestsOf = (n: Note) => n.who.filter((x) => x !== 'you').map((x) => ({ email: people[x].mail, name: people[x].name === people[x].mail ? null : people[x].name }));
/** A new one, as a calendar wants to have it. */
export const inputOf = (n: Note): EventInput => ({
  calendarId: Number(n.cal ?? store.defaultCalendar()?.id),
  summary: n.title, description: n.note ?? '', location: n.place ?? '',
  ...timesOf(n),
  ...(n.zone && !sameZone(n.zone, localZone()) ? { timezone: n.zone } : {}),
  rrule: n.rule ?? null, attendees: guestsOf(n), transparent: !!n.free, addConference: !!n.calls,
  alarms: n.alarms ?? usual(),
});
/** When one is told, if one hasn't said anything about it. */
export const usual = () => (set.before >= 0 ? [set.before] : []);
export const detailInput = (d: EventDetail): EventInput => ({
  calendarId: d.calendar.id,
  summary: d.event.summary, description: d.event.description ?? '', location: d.event.location ?? '',
  allDay: d.occurrence.allDay, start: d.occurrence.start, end: d.occurrence.end, startDate: d.occurrence.startDate, endDate: d.occurrence.endDate,
  timezone: d.timezone, rrule: d.event.rrule,
  attendees: d.event.attendees.map((a) => ({ email: a.email, name: a.name })),
  alarms: d.event.alarms.map((a) => a.minutesBefore),
  color: d.event.color, transparent: d.event.transparency === 'transparent', addConference: false,
});
/** Whether only its time is another one. */
const same = (a: Note, b: Note) => a.title === b.title && a.place === b.place && a.note === b.note && a.cal === b.cal && a.rule === b.rule && a.zone === b.zone && !a.calls === !b.calls && !a.free === !b.free && a.who.join() === b.who.join() && a.alarms?.join() === b.alarms?.join();
/** Only what is different: the rest stays as whoever made it wrote it down. */
function changes(was: Note, now: Note, has: EventInput): Partial<EventInput> {
  const out: Partial<EventInput> = timesOf(now);
  if (now.title !== was.title) out.summary = now.title;
  if (now.place !== was.place) out.location = now.place ?? '';
  if (now.note !== was.note) out.description = now.note ?? '';
  if (now.cal !== was.cal && now.cal) out.calendarId = Number(now.cal);
  if (now.rule !== was.rule) out.rrule = now.rule ?? null;
  if (now.alarms?.join() !== was.alarms?.join()) out.alarms = now.alarms ?? usual();
  if (now.zone !== was.zone) out.timezone = now.zone ?? localZone();
  if (now.calls && !was.calls) out.addConference = true;
  if (!!now.free !== !!was.free) out.transparent = !!now.free;
  if (now.who.join() !== was.who.join()) {
    // Whoever is in the list and can't be seen here stays in it: oneself, too.
    const [had, left] = [new Set(was.who), new Set(now.who)];
    const stay = has.attendees.filter((a) => { const id = person(a); return !had.has(id) || left.has(id); });
    out.attendees = [...stay, ...guestsOf({ ...now, who: now.who.filter((x) => !had.has(x)) })];
  }
  return out;
}
/** The same way for another one of the series. */
const shifted = (e: Note, was: Note, now: Note) => ({
  day: e.day + now.day - was.day, from: now.from, to: now.to, allDay: now.allDay,
  until: e.until === undefined ? undefined : e.until + now.day - was.day + ((now.until ?? now.day) - now.day) - ((was.until ?? was.day) - was.day),
});
addEventListener('pagehide', () => flushAll());
document.addEventListener('visibilitychange', () => document.hidden && flushAll());
/** Every book that waits. There is one. */
const books: Book[] = [];
export const kept = (b: Book) => (books.push(b), b);
const flushAll = () => books.forEach((b) => b.flush());
