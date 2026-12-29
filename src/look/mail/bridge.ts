// What a letter says about a time, and that time in the calendar, are one thing. Pointing at the one lets the other
// rise. Pressing one of them agrees to it: the words leave the letter, grow on their way and are the appointment.
import * as app from '../app';
import { h } from '../kit/dom';
import { after, calm, run } from '../kit/clock';
import { sky } from '../kit/fly';
import { splash } from '../kit/splash';
import { Spring, clamp, mix, smooth } from '../kit/spring';
import { api } from '../../lib/api';
import { brief, clock, dayOf, listed, moment, people, t, type Ask, type Letter, type PartStat } from '../world';
import { calendarFor, type Note } from '../time/book';
import { choose } from '../time/choose';

const { page, time } = app;
const words = () => page.inner.querySelector<HTMLElement>('.when');
interface Rect { x: number; y: number; w: number; h: number }

/** Carries something from one place to another while it takes on the size of the other. */
export function carry(from: Rect, to: () => Rect, look: { says: string; then: string; small?: string; colour: string; like?: Element }, land: () => void) {
  const k = new Spring(0, [20, 0.86]).go(1);
  const grows = new Spring(0, [21, 0.84]);
  const a = h('span', null, look.says);
  const b = h('div', null, h('b', null, look.then), look.small ? h('small', null, look.small) : null);
  // On the first picture it is the very words one has pressed.
  if (look.like) for (const x of ['fontSize', 'fontWeight', 'letterSpacing', 'lineHeight'] as const) a.style[x] = getComputedStyle(look.like)[x];
  const el = h('div.carried', { style: { '--c': look.colour } }, a, b);
  sky.append(el);
  let last = to();
  const step = (dt: number) => {
    k.step(dt);
    if (k.x > 0.22) grows.go(1);
    grows.step(dt);
    const g = (last = to() ?? last);
    const [p, q] = [clamp(k.x), grows.x];
    const far = Math.hypot(g.x - from.x, g.y - from.y);
    const x = mix(from.x, g.x, p);
    const y = mix(from.y, g.y, p) - Math.sin(Math.PI * p) * Math.min(64, far * 0.16);
    const s = el.style;
    s.transform = `translate3d(${x.toFixed(2)}px,${y.toFixed(2)}px,0)`;
    s.width = `${Math.max(8, mix(from.w, g.w, q)).toFixed(1)}px`;
    s.height = `${Math.max(8, mix(from.h, g.h, q)).toFixed(1)}px`;
    s.setProperty('--on', smooth(0, 0.3, p).toFixed(3));
    a.style.opacity = String(1 - smooth(0.2, 0.6, p));
    b.style.opacity = String(smooth(0.4, 0.8, p));
    // Where there is only room for a name there is no time below it on the way either.
    if (b.children[1]) (b.children[1] as HTMLElement).style.visibility = g.h < 43 ? 'hidden' : '';
    if (p < 0.985) return true;
    el.remove();
    land();
    return false;
  };
  step(0.0001);
  run(step);
}

const STATUS: PartStat[] = ['accepted', 'tentative', 'declined'];
const HEARS = ['look.tells.yes', 'look.tells.maybe', 'look.tells.no'] as const;
/** The appointment it is about: the one in the calendar, or as it would be there. */
const noteOf = (v: Ask): Note => time.book.of(v.uid, v.day) ?? { ...v };
/** The slip of it, wherever one sees it. */
const slipOf = (id: string) => (app.at.phone && app.small.mine()) || time.slip(id)?.el || undefined;
const read = (l: Letter) => page.letter === l && !!app.open.to;

/** What one says to an invitation, and what becomes of it in the calendar. Whoever has invited one hears of it, and for a
 *  moment one can still take it back. */
function says(i: number, l: Letter) {
  const v = l.asks!;
  const e = noteOf(v);
  const was = { chosen: page.answers.get(l.id), maybe: v.maybe, no: v.no, open: v.open };
  const show = () => read(l) && page.show_(page.answers.get(l.id) ?? ({ accepted: 0, tentative: 1, declined: 2 } as Record<string, number>)[v.info.myStatus ?? ''] ?? -1);
  time.book.haunt(null);
  const back = time.book.answer(e, STATUS[i], v.message);
  page.answers.set(l.id, i);
  Object.assign(v, { maybe: i === 1, no: i === 2, open: false });
  show();
  // One stays on that day, and sees what is free again.
  if (read(l)) i === 2 ? time.point(null, false) : time.point(time.book.get(e.id));
  app.did('event', () => t(HEARS[i], { name: brief(v.who[0] ?? l.who) }), () => {
    back();
    const { chosen, ...rest } = was;
    chosen === undefined ? page.answers.delete(l.id) : page.answers.set(l.id, chosen);
    Object.assign(v, rest);
    show();
    if (read(l)) app.about(l);
  });
  return e.id;
}
/** One says it in the calendar itself. `who`: whoever is told. `show`: it is as it was again. */
export function answers(e: Note, i: number, who: string | undefined, show: () => void) {
  const l = page.letter?.asks && page.letter.asks.uid === e.real?.uid ? page.letter : null;
  const back = time.book.answer(e, STATUS[i], l?.asks?.message);
  if (l) page.answers.set(l.id, i), read(l) && page.show_(i);
  app.did('event', () => (who ? t(HEARS[i], { name: brief(who) }) : t((['calendar.toast.rsvpAccepted', 'calendar.toast.rsvpTentative', 'calendar.toast.rsvpDeclined'] as const)[i])), () => {
    back();
    if (l) page.answers.delete(l.id), read(l) && page.show_(-1);
    show();
  });
}
page.onreply = (i, l, from) => {
  const got = time.book.of(l.asks!.uid, l.asks!.day);
  if (i === 0 && (!got || got.open || got.no)) return agree(l, from);
  const id = says(i, l);
  if (i < 2) time.slip(id)?.nod();
  if (i === 0) splash(slipOf(id));
};
page.clash = (l) => {
  const v = l.asks!;
  if (v.allDay) return '';
  const some = time.book.clash(v.day, v.from, v.to).filter((e) => e.real?.uid !== v.uid);
  if (!some.length) return t('invite.free');
  const events = listed(some.slice(0, 2).map((e) => e.title));
  return some.length > 2 ? t('invite.conflictsWithMore', { events, count: some.length - 2 }) : t('invite.conflictsWith', { events });
};

/** Another time would be better. One presses on it in the calendar, and whoever has invited one is asked. */
export function propose(l: Letter) {
  const v = l.asks!;
  const name = brief(v.who[0] ?? l.who);
  choose({ ...noteOf(v), id: 'other', ghost: true }, (w) => {
    const start = moment(w.day, w.min);
    const n: Note = { ...noteOf(v), id: 'other', day: w.day, from: w.min, to: w.min + v.to - v.from, ghost: true };
    let off = false;
    // It goes out as one can no longer take it back.
    const go = after(time.book.wait, () => void time.book.asks([], () => api.calendar.proposeTime(v.message, 'tentative', start, start + v.info.end - v.info.start)).then((ok) => {
      if (!ok || off) return;
      page.answers.set(l.id, 1);
      v.open = false;
      if (read(l)) page.again();
    }));
    app.did('event', () => t('invite.proposeSent', { name }), () => ((off = true), go(), time.book.haunt(null), read(l) && app.about(l)));
    time.point(n);
  }, () => read(l) && app.about(l));
}
/** The answer to somebody who would rather have it at another time. */
export async function settle(l: Letter, yes: boolean) {
  const v = l.asks!;
  const { counter } = v;
  if (!counter) return;
  const e = counter.eventId === null ? null : time.book.of(v.uid, dayOf(counter.currentStart ?? counter.start));
  // It goes there at once.
  if (yes && e) time.book.haunt(null), time.book.put({ ...e, day: v.day, from: v.from, to: v.to }, false), time.point(time.book.get(e.id));
  const ok = await time.book.asks(e ? [e.id] : [], () => (yes ? api.calendar.acceptProposal(v.message) : api.calendar.declineProposal(v.message)));
  if (!ok) return;
  app.toast.say('event', () => (yes ? t('invite.proposalAccepted') : t('invite.proposalDeclined', { name: brief(v.who[0]) })), false, 3200);
  v.counter = { ...counter, state: yes ? 'current' : 'gone' };
  v.open = false;
  if (read(l)) page.again();
  if (!yes && read(l)) time.point(null, false);
  if (yes && e) splash(slipOf(e.id));
}

/** What was only spoken of lies in the calendar from now on. It is one's own: nobody is invited to it as long as one doesn't
 *  say so, and that is asked in the same breath. */
export function keep(g: Note, other: string | string[] | undefined, account: string | null, undone: () => void = () => {}): Note | null {
  const them = [other ?? []].flat().filter((id) => id !== 'you' && !people[id]?.machine);
  const real: Note = { ...g, id: `n${Date.now()}`, ghost: undefined, keep: undefined, who: ['you'], cal: calendarFor(account) };
  if (!real.cal) return app.toast.say('event', () => t('calendar.toast.noWritableCalendar'), false, 3600), null;
  time.book.haunt(null);
  time.book.put(real, false);
  const back = time.book.save(null, real);
  app.did('event', () => t('look.cal.added'), () => (back(), undone()), !them.length ? undefined : {
    name: t('look.cal.invite', { name: listed(them.map(brief)) }),
    says: t('look.cal.invited', { names: listed(them.map(brief)) }),
    does: () => {
      const was = time.book.get(real.id)!;
      const now = { ...was, who: them, says: Object.fromEntries(them.map((id) => [id, 'asked' as const])) };
      time.book.put(now, false);
      splash(slipOf(real.id));
      return time.book.save(was, now);
    },
  });
  return real;
}
let busy: string | null = null;
/** Agrees to what a letter says about a time. */
export function agree(l: Letter, from: HTMLElement | null = words()) {
  if (busy === l.id) return;
  const v = l.asks ?? null;
  if (v?.counter) return void settle(l, true);
  const here = app.at.phone ? app.small.mine() : null;
  if (!app.at.strip && !app.at.phone) app.peek();
  app.about(l);
  const got = v ? time.book.of(v.uid, v.day) : l.about ? time.book.find(l.about.day, l.about.title) : null;
  // It is there already: then it only says where.
  if (got && !got.open && !got.no) {
    time.slip(got.id)?.nod();
    return splash(here ?? time.slip(got.id)?.el ?? undefined, 0.5);
  }
  const g: Note | null = got ?? time.book.ghost;
  if (!g) return;
  const land = () => {
    busy = null;
    let id = g.id;
    if (v) id = says(0, l);
    else {
      const real = keep(g, g.who[0], l.to, () => read(l) && app.about(l));
      if (!real) return;
      id = real.id;
      if (read(l)) time.point(real);
    }
    time.slip(id)?.nod();
    splash(slipOf(id));
  };
  if (calm() || !from?.isConnected) return land();
  busy = l.id;
  const r = from.getBoundingClientRect();
  from.classList.add('leaves-now');
  after(240, () => from.classList.remove('leaves-now'));
  if (v) page.show_(0);
  carry({ x: r.left - 4, y: r.top - 1, w: r.width + 8, h: r.height + 2 }, () => {
    const b = (here ?? time.slip(g.id)?.el)?.getBoundingClientRect();
    if (b?.width) return { x: b.left, y: b.top, w: b.width, h: b.height };
    const s = time.spot(g.day, g.from);
    return { x: s.x - 20, y: s.y - 20, w: 160, h: 36 };
  }, { says: from.textContent ?? '', then: g.title, small: g.allDay ? '' : clock(g.from), colour: v ? people[g.who[0]]?.colour ?? 'var(--strong)' : 'var(--strong)', like: from }, land);
}
// On a phone one first sees where it would lie, and agrees there.
page.onwhen = (l, el) => (app.at.phone && app.small.ask(el)) || agree(l, el);
app.agreed((l) => agree(l));

// Both know of each other.
let linked = false;
const link = (on: boolean) => {
  if (on === linked) return;
  linked = on;
  words()?.classList.toggle('linked', on);
  const s = time.it ? time.slip(time.it) : null;
  s?.el.classList.toggle('linked', on);
  s?.rise(on);
  app.wake();
};
page.inner.addEventListener('pointerover', (e) => link(!!(e.target as Element).closest('.when')));
page.inner.addEventListener('pointerleave', () => link(false));
time.el.addEventListener('pointerover', (e) => link(!!(e.target as Element).closest('.ev.it') && !!app.open.to));
time.el.addEventListener('pointerleave', () => link(false));
