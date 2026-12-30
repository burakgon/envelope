// What the others have, as far as their calendars show it: when somebody has something, but not what it is. Of whoever
// doesn't share that one sees nothing, and it says nothing either.
import { api } from '../../lib/api';
import { time } from '../app';
import { minOf, moment, people, weekday, type Id } from '../world';
import type { Note } from './book';

export interface Hours { from: number; to: number }
/** For so many days one asks at once: the next time that suits everybody is among them. */
const DAYS = 14;
/** What somebody has now, they may not have any more a little later. */
const FRESH = 3e5;
interface Known { from: number; to: number; at: number; busy: { start: number; end: number }[] | null }
const known = new Map<Id, Known>();
/** Whether they let one see when they have time. */
export const shows = (id: Id) => !!known.get(id)?.busy;
/** Asks for the days from this one on, of whoever is invited. `then` hears of it when there is more to know. */
export function ask(e: Note, then: () => void) {
  if (!e.cal || !e.who.length) return;
  const [from, to, now] = [moment(e.day, 0), moment(e.day + DAYS, 0), Date.now()];
  const some = e.who.filter((id) => {
    const k = known.get(id);
    return id !== 'you' && people[id].mail.includes('@') && (!k || k.at < now - FRESH || from < k.from || moment(e.day + 1, 0) > k.to);
  });
  if (!some.length) return;
  for (const id of some) known.set(id, { from, to, at: now, busy: known.get(id)?.busy ?? null });
  api.calendar.freeBusy(Number(e.cal), some.map((id) => people[id].mail), from, to).then((all) => {
    for (const a of all) known.set(a.email.toLowerCase(), { from, to, at: now, busy: a.busy });
    then();
  }, () => { /* then nobody knows */ });
}
/** `not`: the one one is just thinking about. Whoever comes to it has that hour, too. */
export function busy(id: Id, day: number, not?: Note): Hours[] {
  const all = known.get(id)?.busy;
  if (!all) return [];
  const [a, b, own] = [moment(day, 0), moment(day + 1, 0), not?.real];
  return all.filter((x) => x.start < b && x.end > a && !(own && x.start === own.start && x.end === own.end))
    .map((x) => ({ from: x.start <= a ? 0 : minOf(x.start), to: x.end >= b ? 1440 : minOf(x.end) })).sort((x, y) => x.from - y.from);
}
const hits = (h: Hours, from: number, to: number) => h.from < to && h.to > from;
/** Who has something else then. */
export const taken = (e: Note): Id[] => (e.allDay ? [] : e.who.filter((id) => busy(id, e.day, e).some((h) => hits(h, e.from, e.to))));
/** The next time that suits everybody, oneself too. */
export function suits(e: Note): { day: number; from: number } | null {
  const long = e.to - e.from;
  const work = e.who.some(shows);
  const [first, last] = work ? [540, 1080] : [540, 1320];
  for (let d = Math.max(0, e.day); d < e.day + DAYS; d++) {
    if (work && weekday(d) > 4) continue;
    const all = e.who.map((id) => busy(id, d, e));
    for (let m = d === e.day ? Math.ceil(e.from / 15) * 15 : first; m + long <= last; m += 15)
      if (!all.some((x) => x.some((h) => hits(h, m, m + long))) && !time.book.clash(d, m, m + long, e.id).length) return { day: d, from: m };
  }
  return null;
}
