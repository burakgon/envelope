// What there is to know about an appointment, on a sheet beside it. With what the others wrote last, because that is
// what one looks for before one goes there. Whatever one changes is seen in the calendar at once, and its calendar hears
// of it when the sheet shuts. Something new begins with the same sheet: it only has two buttons more.
import * as app from '../app';
import { h, lay } from '../kit/dom';
import { I } from '../kit/icons';
import { Card, carded, closer, grown, widest } from '../kit/card';
import { face } from '../kit/face';
import { after, run } from '../kit/clock';
import { Extras, type Choice, type Extra } from '../kit/extras';
import { Folds } from '../kit/folds';
import { drawn } from '../kit/signs';
import { Seg } from '../kit/seg';
import { splash } from '../kit/splash';
import { end, field, fill } from '../mail/text';
import { opens } from '../mail/plain';
import { means, seeker, type Found } from '../mail/whom';
import * as boxes from '../mail/boxes';
import { api } from '../../lib/api';
import type { EditScope, EventDetail } from '../../lib/api/types';
import { cal as store, ymd } from '../../lib/stores/calendar.svelte';
import { errorMessage, toasts } from '../../lib/stores/toasts.svelte';
import { ageIn } from '../../lib/utils/birthdays';
import { describeRule, firstDay, followStart, monthlyChoices, untilFor } from '../../lib/utils/rrule';
import { fromWallClock, localZone, sameZone, wallClock, zoneCity } from '../../lib/utils/timezone';
import { NOW, account, beside, brief, clock, date, date3, dateOf, dayName, dayOf, fullDate, fullDate3, intlLocale, listed, minOf, moment, people, person, stamp, t, weekday, DAYS, DAY3, type Id, type Letter, type Task } from '../world';
import { AWAY, BIRTHDAYS, calendar, calendars, usual, whole, type Note } from './book';
import { cities } from './city';
import { month } from './days';
import { hour } from './hours';
import { often } from './often';
import { ask, busy, shows, suits, taken } from './others';
import { begun, moves, named, pressed } from './hand';
import { answers } from '../mail/bridge';

const { time } = app;
/** The door to a call. */
export const join = (link: string) => void api.openUrl(link).catch((e) => toasts.error(errorMessage(e)));
const far = (n: number, unit: 'day' | 'hour' | 'minute') => new Intl.RelativeTimeFormat(intlLocale(), { numeric: 'auto' }).format(n, unit);
/** "in 3 days", "until 14:00", "in 25 minutes" */
const until = (e: Note) => {
  if (e.day <= 0 && (e.until ?? e.day) > 0) return t('look.moved.until', { time: dayName(e.until!) });
  if (e.allDay || e.day) return far(e.day, 'day');
  const by = e.from > NOW ? e.from - NOW : NOW - e.to;
  if (e.from <= NOW && e.to > NOW) return t('look.moved.until', { time: clock(e.to) });
  const n = (e.from > NOW ? 1 : -1) * by;
  return by < 60 ? far(n, 'minute') : far(Math.round(n / 60), 'hour');
};
/** Opens a letter, wherever it is. */
export async function letter(l: Letter) {
  if (app.lens && l.to && l.to !== app.lens) app.through(null);
  const b = l.box === 'later' || l.box === 'inbox' || l.box === 'archive' || l.box === 'sent' ? l.box : null;
  if (b && app.at.place !== b) app.go(b);
  else if (!b) {
    const f = boxes.folderOf(l);
    const s = boxes.shelves(l.to).find((x) => x.key === l.box || (f && x.key === `f${f.id}`));
    if (s) app.goShelf(s);
  }
  const { list } = app;
  const find = () => {
    let r = list.rows.find((x) => x.letter === l && !x.gone);
    const pack = !r && list.rows.find((x) => x.kind === 'bundle' && !x.gone && x.inside.includes(l));
    if (pack && !pack.opened) list.fan(pack), (r = list.rows.find((x) => x.letter === l && !x.gone));
    return r;
  };
  for (let i = 0; i < 12 && !find() && !boxes.here(app.kind(app.box() as app.Mails)).known; i++) await new Promise((f) => setTimeout(f, 60));
  const r = find() ?? app.lends(l);
  app.show(r);
  list.reveal(r);
}
let ontick = (_: Task) => {};
let onjob = (_: Task, __: HTMLElement) => {};
/** What todo.ts does with what is to be done. */
export const jobs = (a: typeof ontick, b: typeof onjob) => ((ontick = a), (onjob = b));
/** What people.ts does with somebody, and write.ts with a letter to all of them. */
export const does = { who: (_: Id, __: HTMLElement) => {}, write: null as ((to: Id[], subject: string) => void) | null, born: (_: number) => {}, away: () => {} };

const MIN = [0, 5, 10, 15, 30, 60, 120, 1440];
const before = (m: number) => (m <= 0 ? t('calendar.reminder.atStart') : m % 1440 === 0 ? t('calendar.reminder.daysBefore', { count: m / 1440 }) : m % 60 === 0 ? t('calendar.reminder.hoursBefore', { count: m / 60 }) : t('calendar.reminder.minutesBefore', { count: m }));
const SAYS = { asked: 'look.guest.asked', yes: 'look.guest.yes', maybe: 'look.guest.maybe', no: 'look.guest.no' } as const;
const SCOPES: [EditScope, 'calendar.scope.thisEvent' | 'calendar.scope.thisAndFollowing' | 'calendar.scope.allEvents'][] = [['this', 'calendar.scope.thisEvent'], ['following', 'calendar.scope.thisAndFollowing'], ['all', 'calendar.scope.allEvents']];
const CALLS: Record<string, string> = { google: 'Google Meet', graph: 'Microsoft Teams' };
const names = (ids: Id[]) => listed(ids.length > 3 ? [...ids.slice(0, 2).map(brief), t('look.ask.more', { count: ids.length - 2 })] : ids.map(brief));
/** More of them than one takes in at a glance wait below. */
const MANY = 8;
/** An appointment that is written about somewhere. Beside a calendar one is shown where it is. On a phone the calendar isn't
 *  there right now, so the line itself grows into it. `home`: where it goes back to, if the line is gone by then. */
export function see(ev: Note, el: HTMLElement, home?: () => HTMLElement | null) {
  if (app.at.phone) return show(ev, el, home ?? (() => el));
  if (!app.at.strip) app.peek();
  time.point(ev);
}
/** Words in which one can press on every address. */
function linked(s: string): (Node | string)[] {
  const out: (Node | string)[] = [];
  let at = 0;
  for (const m of s.matchAll(/\bhttps?:\/\/[^\s<>"]+|\bwww\.[^\s<>"]+\.[^\s<>"]+/gi)) {
    const href = m[0].replace(/[.,;:!?)\]}'’”]+$/, '');
    out.push(s.slice(at, m.index), h('a', { href: /^www/i.test(href) ? `https://${href}` : href, onclick: (e: MouseEvent) => (e.preventDefault(), e.stopPropagation(), opens((e.currentTarget as HTMLAnchorElement).href)) }, href.replace(/^https?:\/\/(?:www\.)?/i, '').replace(/^(.{42}).{6,}$/, '$1…')));
    at = m.index + href.length;
  }
  return [...out, s.slice(at)].filter((x) => x !== '');
}

/** `typed`: it isn't in a calendar yet, and this much of its name has been typed already. */
export function show(ev: Note, el: HTMLElement, home: () => HTMLElement | null = () => time.slip(ev.id)?.el ?? null, typed?: string) {
  if (ev.rest) return void letter(ev.rest);
  if (ev.ghost) return ev.keep?.();
  if (ev.task) return el.classList.contains('tick') ? ontick(ev.task) : onjob(ev.task, el);
  if (ev.id === AWAY) return does.away();
  if (ev.cal === BIRTHDAYS) return born(ev, el, home);
  const { book } = time;
  const id = whole(ev.id);
  /** How it was, and how it is now. */
  let was: Note = { ...(book.get(id) ?? ev), alarms: ev.alarms };
  let now = was;
  let detail: EventDetail | null = null;
  let changed = false;
  let scope: EditScope = 'this';
  /** One has said how often it is to be there: then it can't be only this one. */
  let ruled = false;
  /** One may change what it is, or only what it is for oneself. */
  const own = !ev.fixed && !ev.theirs;
  const others = (e = now) => e.who.filter((x) => x !== 'you');
  /** The colour of the first one runs through it, as soon as it has that colour. */
  const wets = () => run(() => (splash(card.seen), false));
  const zone = () => now.zone ?? detail?.timezone ?? localZone();
  const kind = () => calendar(now.cal)?.real?.kind ?? '';
  const put = (x: Partial<Note>) => {
    now = { ...now, ...x };
    book.put(now, false);
    changed = true;
    if (now.series && !which.isConnected) folds.change(() => (wrote.isConnected ? wrote.before(which) : content.append(which)));
  };
  const enter = (f: HTMLElement) => f.addEventListener('keydown', (e) => {
    e.stopPropagation();
    if (e.isComposing) return;
    if (e.key === 'Escape' || (e.key === 'Enter' && (e.ctrlKey || e.metaKey))) e.preventDefault(), f.blur(), card.shut();
    // Whoever has typed a name and presses Enter wants nothing else of it.
    else if (e.key === 'Enter' && !e.shiftKey) e.preventDefault(), f.blur(), fresh && f === title && now.title && card.shut();
  });
  const fresh = typed !== undefined;
  /** Who is in the name of something new. They can be invited with one press. */
  const heard = () => (fresh ? named(now.title).filter((x) => !now.who.includes(x)) : []);

  const title = fresh ? field('name', t('calendar.editor.titlePlaceholder'), () => (put({ title: plain() }), extras.tell('invite'))) : h(own ? 'div.name' : 'div.name.selectable', own ? { contentEditable: 'plaintext-only', spellcheck: false, role: 'textbox', 'aria-label': t('calendar.editor.titlePlaceholder') } : null, ev.title);
  const plain = () => title.textContent!.replace(/\s+/g, ' ').trim();
  if (own) enter(title);
  if (own && !fresh) {
    title.addEventListener('blur', () => {
      const s = plain();
      if (!s) title.textContent = now.title;
      else if (s !== now.title) put({ title: s });
    });
  }

  // ---------- When ----------
  // Its hours stand there twice if it was planned on other clocks than those here, and one can write over both.

  const says = h('div.suits');
  /** When it begins and ends there. */
  const on = (z: string) => [moment(now.day, now.from), moment(now.day, now.to)].map((ms) => wallClock(ms, z));
  const min = (s: string) => +s.slice(0, 2) * 60 + +s.slice(3);
  const at = (x: Partial<Note>) => {
    const n = { ...now, ...x };
    // What repeats on a certain day repeats on another one then.
    // Of a series that is there already its calendar takes care of that.
    const rule = now.rule && n.day !== now.day && (ruled || !was.series) ? followStart(now.rule, ymd(dateOf(now.day)), ymd(dateOf(n.day))) : now.rule;
    put({ ...x, ...(rule === now.rule ? {} : { rule }) });
    // It has gone somewhere else, and one sees it there.
    if (card.free || !time.slip(id)) { /* it isn't to be seen */ }
    else card.loose(home);
    if (n.day !== time.day && !time.month) time.show(n.day);
    if (!n.allDay) time.see(n.from, n.to);
    tells();
    ask(now, () => card.content.isConnected && (fills(), suit(), days?.tell()));
    fills();
    suit();
  };
  const begins = (m: number) => at({ from: m, to: m + now.to - now.from });
  const ends = (m: number) => {
    const last = now.hours ? ((now.until ?? now.day) - now.day) * 1440 + m : m;
    // After midnight, if that isn't too long. Otherwise all of it is earlier.
    if (last > now.from) at({ to: last });
    else if (last + 1440 - now.from <= 720) at({ to: last + 1440 });
    else at({ from: Math.max(0, last - (now.to - now.from)), to: Math.max(last, now.to - now.from) });
  };
  /** The two hours on the clocks of a place. */
  const pair = (z: string | null) => {
    const get = (i: number) => () => (z ? min(on(z)[i].time) : (i ? now.to : now.from) % 1440);
    const set_ = (i: number) => (m: number) => {
      if (!z) return i ? ends(m) : begins(m);
      const ms = fromWallClock(on(z)[i].date, stamp(m), z);
      const x = (dayOf(ms) - now.day) * 1440 + minOf(ms);
      if (i) ends(((x % 1440) + 1440) % 1440);
      else at({ day: now.day + Math.floor(x / 1440), from: ((x % 1440) + 1440) % 1440, to: (((x % 1440) + 1440) % 1440) + now.to - now.from, ...(now.until === undefined ? {} : { until: now.until + Math.floor(x / 1440) }) });
    };
    if (!own) {
      const [a, b] = [h('span', null, clock(get(0)())), h('span', null, clock(get(1)()))];
      return { el: h('span.pair', null, a, h('i', null, '–'), b), tell: () => ((a.textContent = clock(get(0)())), (b.textContent = clock(get(1)()))) };
    }
    const [a, b] = [hour(get(0), set_(0), t('look.when.begins')), hour(get(1), set_(1), t('look.when.ends'))];
    return { el: h('span.pair', null, a.el, h('i', null, '–'), b.el), tell: () => (a.tell(), b.tell()) };
  };
  const here = pair(null);
  let away: { z: string; el: HTMLElement; tell: () => void } | null = null;
  const words = () => h('span', null, now.until !== undefined ? `${fullDate3(now.day)} – ${fullDate3(now.until)}` : fullDate(now.day));
  const rel = h('small', null, until(ev));
  let days: { el: HTMLElement; tell: () => void } | null = null;
  const which_day = h(own ? 'button.on-day' : 'div.on-day', own ? { type: 'button', 'aria-expanded': 'false', onclick: () => folds.change(() => {
    if (days) days.el.remove(), (days = null);
    else (days = choose()), when.append(days.el);
    which_day.setAttribute('aria-expanded', String(!!days));
    suit();
  }) } : null, words(), rel, own ? h('i', { html: I.down }) : null);
  const when = h('div.time', { 'data-parts': '' });
  const tells = () => {
    here.tell();
    const z = zone();
    const far_ = !now.allDay && !sameZone(z, localZone()) ? z : null;
    if (away?.z !== far_) away = far_ ? ((p) => ({ z: far_!, el: h('div.elsewhere', null, p.el, h('span', null, zoneCity(far_!))), tell: p.tell }))(pair(far_)) : null;
    away?.tell();
    which_day.firstElementChild!.replaceWith(words());
    rel.textContent = until(now);
    lay(when, [...(now.allDay && !now.hours ? [] : [here.el]), which_day, ...(away ? [away.el] : []), ...(days ? [days.el] : [])]);
    days?.tell();
  };
  /** A small month below it. Pulled over several days it lasts for all of them. */
  const choose = () => {
    // With a finger one rolls the day below it. The month is there if one asks for it.
    const rolls = app.at.phone && app.small.roll ? app.small.roll(() => now, at) : null;
    const m = month({ day: now.day, until: now.until ?? now.day }, ({ day, until: last }) => {
      if (last > day) at({ day, until: last, allDay: true, hours: undefined });
      else if (now.until !== undefined && now.hours) at({ day, until: undefined, allDay: undefined, hours: undefined, to: Math.max(now.from + 15, now.to % 1440) });
      else at({ day, until: undefined });
    }, () => true);
    const all = h('button.extra', { type: 'button', onclick: () => folds.change(() => {
      const long = now.until !== undefined;
      if (!now.allDay || now.hours) at({ allDay: true, hours: undefined });
      else {
        const from = now.to - now.from > 720 ? 9 * 60 : now.from;
        at({ allDay: long || undefined, hours: long || undefined, from, to: from + 60 + (long ? (now.until! - now.day) * 1440 : 0) });
      }
    }) }, h('i', { html: I.sun }), h('span', null, t('calendar.editor.allDay')));
    let place: HTMLElement | null = null;
    const zones = h('button.extra', { type: 'button', 'aria-expanded': 'false', onclick: () => folds.change(() => {
      if (place) place.remove(), (place = null);
      else {
        const c = cities(() => (sameZone(zone(), localZone()) ? '' : zone()), t('calendar.timeZone.thisDevice'), (z) => {
          // What was written there stays, only it is on other clocks now.
          const [a, b] = on(zone());
          const to = z || localZone();
          const [x, y] = [fromWallClock(a.date, a.time, to), fromWallClock(b.date, b.time, to)];
          folds.change(() => {
            now = { ...now, zone: to };
            at({ day: dayOf(x), from: minOf(x), to: (dayOf(y) - dayOf(x)) * 1440 + minOf(y) });
          });
        }, () => place && card.fit());
        place = h('div.extra-picks.own', null, c.el);
        el_.append(place);
        requestAnimationFrame(() => c.input.focus({ preventScroll: true }));
      }
      zones.classList.toggle('on', !!place);
      zones.setAttribute('aria-expanded', String(!!place));
    }) }, h('i', { html: I.globe }), h('span'));
    const other: HTMLElement | null = rolls && h('button.extra', { type: 'button', 'aria-expanded': 'false', onclick: () => folds.change(() => {
      const open = !m.el.isConnected;
      open ? rolls.el.after(m.el) : m.el.remove();
      other!.classList.toggle('on', open);
      other!.setAttribute('aria-expanded', String(open));
    }) }, h('i', { html: I.days }), h('span', null, t('calendar.view.month')));
    const el_ = h('div.choose-day', { 'data-parts': '' }, rolls?.el ?? m.el, h('div.extras', null, other, all, zones));
    const tell = () => {
      rolls?.tell();
      m.again({ day: now.day, until: now.until ?? now.day });
      const whole_ = !!now.allDay && !now.hours;
      all.classList.toggle('is', whole_);
      all.setAttribute('aria-pressed', String(whole_));
      zones.hidden = whole_;
      zones.lastElementChild!.textContent = sameZone(zone(), localZone()) ? t('calendar.editor.timeZone') : zoneCity(zone());
    };
    tell();
    return { el: el_, tell };
  };
  /** Whether it suits everybody. Where it doesn't, it also says when it would. */
  const suit = () => {
    if (!own) return;
    const one = now.allDay ? undefined : book.clash(now.day, now.from, now.to, id)[0];
    const them = taken(now);
    const s = them.length ? t('look.suits.busy', { count: them.length, names: names(them) }) : one ? t('invite.conflictsWith', { events: one.title }) : now.allDay ? '' : others().some(shows) ? t('look.suits.all') : t('invite.free');
    const bad = !!them.length || (!!one && !!days);
    const to = bad ? suits(now) : null;
    if (!s || (!days && !them.length && !(fresh && one))) return says.remove();
    says.classList.toggle('taken', bad);
    says.replaceChildren(h('span', null, s), ...(to ? [h('button.suits-at', { type: 'button', title: t('calendar.availability.nextFreeTime'), onclick: () => folds.change(() => at({ day: to.day, from: to.from, to: to.from + now.to - now.from })) }, t('look.suits.at', { when: `${to.day === now.day ? '' : `${to.day < 2 ? dayName(to.day) : DAY3[weekday(to.day)]} `}${clock(to.from)}` }))] : []));
    if (!says.isConnected) when.after(says);
  };

  // ---------- Who ----------

  let fills = () => {};
  let organizer: Id | null = null;
  const guests = () => {
    const el = h('div.guests', { 'data-parts': '' });
    let all = false;
    let hits: Found[] = [];
    const input = h<HTMLInputElement>('input', { spellcheck: false, autocomplete: 'off', 'aria-label': t('look.guest.invite') });
    const asks = h('div.guest.asks', { 'data-lands': '', onclick: () => input.focus() }, h('i', { html: I.person }), input);
    const looks = seeker(() => now.who, (f) => {
      if (f.map((x) => x.ids.join()).join('|') !== hits.map((x) => x.ids.join()).join('|')) folds.change(() => ((hits = f), fill()));
    }, 4);
    const state = (x: Id): [string, boolean] => {
      const s = now.says?.[x];
      if (s !== 'no' && s !== 'yes' && taken(now).includes(x)) return [t('look.guest.busy'), true];
      return [x === organizer ? t('calendar.popover.organizer') : s ? t(SAYS[s]) : '', false];
    };
    const row = (x: Id) => {
      const [s, not] = state(x);
      const out = () => folds.change(() => {
        const left = now.who.filter((y) => y !== x);
        put({ who: left.length ? left : ['you'] });
        fill();
        suit();
      });
      const p = people[x];
      return h('div.guest', { 'data-sees': x, 'data-id': x, ...(own ? { 'data-takes': '', ontakes: out } : {}) },
        h('button.guest-who', { type: 'button', title: p.mail, onclick: (e: MouseEvent) => does.who(x, e.currentTarget as HTMLElement) }, face(x, 26), h('b', null, p.name)), h(`small${not ? '.not' : ''}`, null, s),
        own ? h('button.icon', { type: 'button', 'aria-label': t('look.sieve.without', { name: p.name }), title: t('common.remove'), html: I.close, onclick: out }) : null);
    };
    const may = (f: Found) => {
      const one = f.name ? null : f.ids[0];
      const hint = one ? (shows(one) ? (busy(one, now.day, now).some((x) => x.from < now.to && x.to > now.from) ? t('look.guest.busy') : '') || people[one].mail : people[one].mail === people[one].name ? '' : people[one].mail) : t('calendar.popover.guestCount', { count: f.ids.length });
      return h('button.guest.guest-may', { type: 'button', 'data-id': f.name ? `=${f.name}` : one!, onpointerdown: (e: Event) => e.preventDefault(), onclick: () => add(f.ids) }, one ? face(one, 26) : h('i.many', { html: I.humans }), h('b', null, f.name ?? people[one!].name), h('small', null, hint));
    };
    const fill = () => {
      const have = new Map([...el.querySelectorAll<HTMLElement>('.guest[data-id]')].map((x) => [`${x.classList.contains('guest-may')}${x.dataset.id}`, x]));
      const them = others();
      const seen = all || them.length <= MANY + 1 ? them : them.slice(0, MANY);
      const rows = seen.map((x) => {
        const old = have.get(`false${x}`);
        if (!old) return row(x);
        const [s, not] = state(x);
        const small = old.querySelector('small')!;
        if (small.textContent !== s) small.textContent = s;
        small.classList.toggle('not', not);
        return old;
      });
      const rest = them.length - seen.length;
      const more = rest ? h('button.guest.guest-more', { type: 'button', onclick: () => folds.change(() => ((all = true), fill())) }, t('calendar.popover.moreGuests', { count: rest })) : null;
      lay(el, [...rows, ...(more ? [more] : []), ...(own ? [asks] : []), ...hits.map((f) => have.get(`true${f.name ? `=${f.name}` : f.ids[0]}`) ?? may(f))]);
      input.placeholder = them.length ? t('look.guest.else') : t('look.guest.invite');
    };
    const add = (ids: Id[]) => {
      const some = ids.filter((x) => x !== 'you' && !now.who.includes(x));
      if (!some.length) return;
      folds.change(() => {
        const who = others();
        means(some);
        looks.stop();
        input.value = '';
        hits = [];
        put({ who: [...who, ...some], says: { ...now.says, ...Object.fromEntries(some.map((x) => [x, 'asked' as const])) } });
        fill();
        suit();
        // The first one gives it their colour, and it runs through it.
        if (!who.length) wets();
      });
      ask(now, () => el.isConnected && (fill(), suit(), days?.tell()));
    };
    input.addEventListener('input', () => {
      input.toggleAttribute('data-esc', !!input.value);
      // A list of addresses is a list of people.
      if (/[,;]\s*$/.test(input.value)) return void looks.first().then((f) => f && add(f.ids));
      looks.type(input.value);
    });
    input.addEventListener('paste', () => after(0, () => looks.type(input.value)));
    input.addEventListener('keydown', (e) => {
      e.stopPropagation();
      if (e.isComposing) return;
      if (e.key === 'Escape') {
        e.preventDefault();
        looks.stop();
        input.removeAttribute('data-esc');
        folds.change(() => ((hits = []), (input.value = ''), fill()));
      } else if (e.key === 'Enter' || (e.key === 'Tab' && input.value.trim())) {
        e.preventDefault();
        if (!input.value.trim()) return input.blur();
        // What is typed until one knows whom that means is the next one.
        const was = input.value;
        void looks.first().then((f) => {
          const now = input.value;
          if (!f || !now.startsWith(was)) return;
          add(f.ids);
          if (now === was) return;
          input.value = now.slice(was.length);
          looks.type(input.value);
        });
      } else if (e.key === 'Backspace' && !input.value && others().length) e.preventDefault(), (el.querySelector(`.guest[data-id="${CSS.escape(others().at(-1)!)}"] .icon`) as HTMLElement | null)?.click();
    });
    input.addEventListener('blur', () => after(160, () => {
      if (document.activeElement === input || !el.isConnected) return;
      looks.stop();
      if (hits.length || input.value) folds.change(() => ((hits = []), (input.value = ''), fill()));
      if (!others().length) extras.take('invite');
    }));
    fill();
    fills = fill;
    return el;
  };

  // ---------- Everything else ----------

  const text = (key: string, icon: typeof I.place, hint: string, k: 'place' | 'note') => {
    // A long one shows how it begins.
    const long = (s: string) => k === 'note' && (s.length > 420 || s.split('\n').length > 7);
    const whole_ = h('button.more-of', { type: 'button', onclick: () => folds.change(() => (line.classList.remove('long'), whole_.remove())) }, t('look.short.all'));
    if (!own) {
      const f = h(`div.${k === 'note' ? 'says' : 'at'}.selectable`, null, linked(now[k]!));
      const line = h(`div.fact.fact-${k}`, null, h('i', { html: icon }), f);
      if (long(now[k]!)) line.classList.add('long'), line.append(whole_);
      whole_.onclick = () => folds.change(() => (line.classList.remove('long'), whole_.remove()));
      return line;
    }
    const f = field(k === 'note' ? 'says' : 'at', hint, () => {});
    const fill = () => (f.replaceChildren(...linked(now[k] ?? '')), f.classList.toggle('blank', !now[k]));
    fill();
    enter(f);
    f.addEventListener('focus', () => {
      // One writes in plain words: an address is no link then.
      if (f.querySelector('a')) f.textContent = now[k] ?? '';
      if (line.classList.contains('long')) folds.change(() => (line.classList.remove('long'), whole_.remove()));
    });
    f.addEventListener('blur', () => {
      const s = f.innerText.replace(/\n$/, '').trim();
      if (s !== (now[k] ?? '')) put({ [k]: s || undefined });
      fill();
      if (!s) after(160, () => document.activeElement !== f && f.isConnected && extras.take(key));
    });
    const line: HTMLElement = h(`div.fact.fact-${k}`, { 'data-lands': '', 'data-takes': '', ontakes: () => (put({ [k]: undefined }), extras.take(key)), onclick: (e: MouseEvent) => !(e.target as Element).closest('a, button') && f.focus() }, h('i', { html: icon }), f);
    if (long(now[k] ?? '')) line.classList.add('long'), line.append(whole_);
    return line;
  };
  const call = () => {
    // It isn't there yet: its calendar makes it when it hears of it.
    if (!now.link) {
      if (!now.calls) put({ calls: true });
      const out = () => (put({ calls: undefined }), extras.take('call'));
      return h('div.fact', { 'data-lands': '', 'data-takes': '', ontakes: out }, h('i', { html: I.video }), h('span.called', null, h('span', null, CALLS[kind()] ?? '')), h('small', null, t('look.call.soon')), h('button.icon', { type: 'button', 'aria-label': t('common.remove'), title: t('common.remove'), html: I.close, onclick: out }));
    }
    const { link } = now;
    const soon = now.day === 0 && now.from - NOW < 11 && now.to > NOW;
    const b = h('button.called', { type: 'button', title: t('common.copy'), onclick: () => {
      navigator.clipboard?.writeText(link).catch(() => {});
      b.classList.add('copied');
      after(1400, () => b.classList.remove('copied'));
    } }, h('span', null, link.replace(/^https?:\/\/(?:www\.)?/i, '').split(/[/?#]/)[0]), h('small', null, t('common.copied')));
    return h('div.fact', null, h('i', { html: I.video }), b, h(`button.join${soon ? '.push' : ''}`, { type: 'button', onclick: () => (card.shut(), join(link)) }, t('invite.join')));
  };
  const said = (icon: typeof I.place, words_: string) => h('div.fact.fact-said', null, h('i', { html: icon }), h('span.selectable', null, words_));

  /** An account may have several calendars, and two of them a calendar with the same name. */
  const calls_ = (c: (typeof calendars)[number]) => (calendars.some((x) => x !== c && x.name === c.name) && c.to ? beside(c.name, account(c.to).name) : c.name);
  const signOf = (c?: (typeof calendars)[number]) => (c?.to ? drawn(account(c.to).sign) : I.calendar(dateOf(now.day).getDate()));
  const some = () => calendars.filter((c) => !c.fixed && c.real);
  const start = () => ymd(dateOf(now.day));
  const every = () => describeRule(now.rule ?? null, detail && now.rule === was.rule ? begin() : start(), zone()) ?? t('calendar.recurrence.none');
  /** The first day of all of them, where it was planned. */
  const begin = () => {
    const s = detail!.event.start;
    return s.kind === 'date' ? s.date : s.kind === 'utc' ? wallClock(Date.parse(s.at), zone()).date : s.local.slice(0, 10);
  };
  const repeat = (rule: string | null) => {
    if (rule && !now.allDay) rule = untilFor(rule, false, zone());
    // A week begins on the first of its days.
    const day = rule ? dayOf(new Date(`${firstDay(rule, start())}T00:00:00`)) : now.day;
    const by = day - now.day;
    ruled = true;
    if (scope === 'this') scope = 'following';
    scoped();
    put({ rule: rule ?? undefined, ...(by ? { day, until: now.until === undefined ? undefined : now.until + by } : {}) });
    if (by) tells();
  };
  const cadence = (): Choice[] => {
    const d = weekday(now.day);
    const code = ['MO', 'TU', 'WE', 'TH', 'FR', 'SA', 'SU'][d];
    const rules: [string | null, string][] = [
      [null, t('calendar.recurrence.none')],
      ['FREQ=DAILY', t('calendar.recurrence.everyDay')],
      ['FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR', t('calendar.recurrence.everyWeekday')],
      [`FREQ=WEEKLY;BYDAY=${code}`, t('calendar.recurrence.weeklyOn', { count: 1, days: DAYS[d] })],
      [`FREQ=WEEKLY;INTERVAL=2;BYDAY=${code}`, t('calendar.recurrence.weeklyOn', { count: 2, days: DAYS[d] })],
      ...monthlyChoices(start()).slice(0, 2).map((o): [string, string] => [o.value === 'day' ? 'FREQ=MONTHLY' : `FREQ=MONTHLY;BYDAY=${o.value}`, o.label]),
      ['FREQ=YEARLY', t('calendar.recurrence.yearlyOn', { count: 1, date: date(now.day).replace(/,? \d{4}$/, '') })],
    ];
    const same = (r: string | null) => (r ?? '') === (now.rule ?? '');
    const list = rules.map(([r, name]) => ({ name, on: same(r), does: () => repeat(r) }));
    return [...list, ...(now.rule && !rules.some(([r]) => same(r)) ? [{ name: every(), on: true, does: () => {} }] : []), { name: t('calendar.recurrence.custom'), opens: () => often(now.rule ?? null, now.day, zone(), kind, () => folds, (r) => (repeat(r), extras.tell('every'))).el }];
  };
  const alarms = () => now.alarms ?? usual();
  const tolds = () => {
    const [a, ...more] = [...alarms()].sort((x, y) => x - y);
    return a === undefined ? t('look.told.none') : more.length ? `${before(a)}, +${more.length}` : before(a);
  };
  const known = () => !!detail || !ev.real;
  /** They are asked with the first press, because they are in its name. */
  const calls = (who: Id[]) => {
    if (!who.length) return;
    if (!others().length) wets();
    put({ who: [...others(), ...who], says: { ...now.says, ...Object.fromEntries(who.map((x) => [x, 'asked' as const])) } });
    ask(now, () => card.content.isConnected && (fills(), suit(), days?.tell()));
  };
  const all: Extra[] = [
    { id: 'place', icon: I.place, says: t('look.fact.place'), fixed: !own, has: () => !!now.place && now.place.trim() !== now.link, line: () => text('place', I.place, t('calendar.editor.locationPlaceholder'), 'place') },
    { id: 'call', icon: I.video, says: t('look.fact.call'), fixed: !own, has: () => !!now.link || !!now.calls, when: () => !!now.link || (own && !!CALLS[kind()]), line: call },
    { id: 'invite', icon: I.person, says: () => (heard().length ? t('look.cal.invite', { name: listed(heard().map(brief)) }) : t('look.guest.invite')), fixed: !own, has: () => others().length > 0, line: () => (calls(heard()), guests()) },
    { id: 'note', icon: I.rows, says: t('look.fact.note'), fixed: !own, has: () => !!now.note, when: known, line: () => text('note', I.rows, t('calendar.editor.descriptionPlaceholder'), 'note') },
    // What somebody else has planned only says how often it is there, and where it lies.
    { id: 'said-every', icon: I.repeat, says: '', fixed: true, has: () => !own && !!now.rule, when: () => !own, line: () => said(I.repeat, every()) },
    { id: 'said-cal', icon: I.rows, says: '', fixed: true, has: () => !own && calendars.length > 1 && !!calendar(now.cal), when: () => !own, line: () => said(signOf(calendar(now.cal)), calls_(calendar(now.cal)!)) },
    { id: 'cal', icon: () => signOf(calendar(now.cal)), says: () => { const c = calendar(now.cal); return c ? calls_(c) : t('sidebar.modeCalendar'); }, when: () => own && some().length > 1, of: () => some().map((c) => ({ name: calls_(c), on: c.id === now.cal, does: () => {
      put({ cal: c.id, ...(now.calls && !CALLS[c.real!.kind] ? { calls: undefined } : {}) });
      folds.change(() => extras.renew());
    } })) },
    { id: 'told', icon: I.bells, says: tolds, many: true, when: () => !ev.fixed && known(), of: () => [...new Set([...MIN, ...alarms()])].sort((a, b) => a - b).map((m) => ({ name: before(m), on: alarms().includes(m), does: () => put({ alarms: alarms().includes(m) ? alarms().filter((x) => x !== m) : [...alarms(), m] }) })) },
    { id: 'every', icon: I.repeat, says: every, when: () => own && known(), of: cadence },
    { id: 'free', icon: () => (now.free ? I.free : I.both), says: () => t(now.free ? 'look.fact.free' : 'look.fact.busy'), when: () => !ev.fixed && known(), does: () => put({ free: !now.free || undefined }) },
  ];

  // ---------- Whether one comes ----------

  const asked = ev.theirs && !ev.fixed;
  const AT = () => (now.open ? -1 : now.maybe ? 1 : now.no ? 2 : 0);
  const reply = new Seg([t('calendar.rsvp.yes'), t('calendar.rsvp.maybe'), t('calendar.rsvp.no')], (i) => {
    answers(now, i, organizer ?? others()[0], () => reply.go(AT()));
    now = { ...(book.get(id) ?? now), alarms: now.alarms, rule: now.rule, note: now.note };
    was = { ...was, maybe: now.maybe, no: now.no, open: now.open };
    if (i === 0) splash(card.seen);
    else if (i === 2) after(260, () => card.shut());
  }, AT());
  const going = asked ? h('div.going', null, h('b', null, t('calendar.rsvp.going')), reply.el) : null;

  // ---------- All of it ----------

  /** Of a series: whether it is only this one. One is asked when there is something to ask. */
  const which = h('div.which-of', null, h('small', null, t('look.scope')), h('div.extra-picks', { role: 'radiogroup' }, SCOPES.map(([s, name], i) => h(`button.extra-pick${i ? '' : '.on'}`, { type: 'button', role: 'radio', 'aria-checked': String(!i), onclick: () => {
    scope = s;
    scoped();
  } }, t(name)))));
  const scoped = () => [...which.querySelectorAll<HTMLElement>('button')].forEach((b, i) => {
    const on = SCOPES[i][0] === scope;
    b.classList.toggle('on', on);
    b.setAttribute('aria-checked', String(on));
    b.hidden = !i && ruled;
  });
  const away_ = (s: EditScope) => {
    card.onshut = () => {};
    card.shut();
    drop(book.get(id) ?? was, s, others());
  };
  let gone: HTMLElement | null = null;
  const trash = ev.fixed || fresh ? null : h('button.icon', { type: 'button', title: t('common.delete'), 'aria-label': t('common.delete'), html: I.trash, onclick: () => {
    if (!now.series) return away_('all');
    folds.change(() => {
      if (gone) return gone.remove(), (gone = null);
      gone = h('div.which-of', null, h('small', null, t('calendar.scope.deleteTitle')), h('div.extra-picks', null, SCOPES.map(([s, name]) => h('button.extra-pick', { type: 'button', onclick: () => away_(s) }, t(name)))));
      head.after(gone);
    });
  } });
  const wrote = h('div.wrote');
  const head = h('header', null, title, does.write && others().length ? h('button.icon', { type: 'button', title: t('look.guest.write'), 'aria-label': t('look.guest.write'), html: I.mail, onclick: () => (card.shut(), does.write!(others(), now.title)) }) : null, trash, app.at.phone && !fresh ? closer() : null);
  const extras: Extras = new Extras(all, () => folds);
  const content: HTMLElement = h('div.note', null, head, when, going, extras.facts, extras.row);
  const folds: Folds = new Folds(content);
  /** Whether something new is to be there. As long as nobody has said so it is, if anything was said about it. */
  let stays: boolean | null = null;
  const leave = (yes: boolean) => () => ((stays = yes), card.shut());
  const body = !fresh ? content : h('div.framed', null, content, h('div.two', null,
    h('button.soft', { type: 'button', onclick: leave(false) }, t('common.discard')),
    h('button.soft.push', { type: 'button', onclick: leave(true) }, h('i', { html: I.check }), h('span', null, t('look.cal.keep')))));
  if (typed) fill(title, typed), put({ title: plain() });
  tells();
  suit();
  const card: Card = new Card(el, body, app.at.phone ? grown(Math.min(widest(), 372), home) : { w: 308, way: time.wideNow ? ['right', 'left', 'down'] : ['left', 'down'], pad: 4, r: 12 });
  folds.fit = card.fit;
  if (fresh) {
    end(title);
    // What is typed without a field is its name as well.
    card.onkey = (e) => {
      if (e.key === 'Enter') return card.shut(), true;
      if ([...e.key].length !== 1 || e.key === ' ' || e.ctrlKey || e.metaKey || e.altKey) return false;
      end(title);
      return document.execCommand('insertText', false, e.key);
    };
  }
  ask(now, () => content.isConnected && (fills(), suit(), days?.tell()));

  // What only its calendar knows: everybody who is invited, what is written there, how often it is there.
  book.detail(was)?.then((d) => {
    if (!content.isConnected) return;
    detail = d;
    const { event: e } = d;
    organizer = e.organizer && !d.organizerIsMe ? person(e.organizer) : null;
    const states = { needsAction: 'asked', accepted: 'yes', tentative: 'maybe', declined: 'no', delegated: 'no' } as const;
    const who = e.attendees.filter((a) => person(a) !== 'you');
    const ids = [...new Set([...(organizer ? [organizer] : []), ...who.map((a) => person(a))])];
    const more: Partial<Note> = {
      who: ids.length ? ids : ['you'], says: Object.fromEntries(who.map((a) => [person(a), states[a.partstat]])),
      note: e.description?.trim() || undefined, alarms: e.alarms.map((a) => a.minutesBefore), rule: e.rrule ?? undefined, free: e.transparency === 'transparent' || undefined,
      link: e.conferenceUrl ?? was.link,
    };
    // Somebody may have been quicker than their calendar.
    const mine = Object.fromEntries((Object.keys(more) as (keyof Note)[]).filter((k) => JSON.stringify(now[k]) !== JSON.stringify(was[k])).map((k) => [k, now[k]]));
    folds.change(() => {
      was = { ...was, ...more };
      now = { ...now, ...more, ...mine };
      extras.renew();
      fills();
      tells();
      suit();
    });
  }).catch((e) => toasts.error(errorMessage(e)));

  // What they wrote last.
  void Promise.all(others().slice(0, 2).map((x) => boxes.from(x, 3).catch(() => []))).then((found) => {
    const all_ = [...new Set(found.flat())].filter((l) => !l.mine).sort((a, b) => b.row.lastDate - a.row.lastDate).slice(0, 2);
    if (!all_.length || !content.isConnected) return;
    const them = others();
    wrote.append(h('small', null, them.length > 1 ? t('look.wrote.all') : t('look.wrote.one', { name: brief(them[0]) })), ...all_.map((l) => h('button', { type: 'button', onclick: () => (card.shut(), void letter(l)) }, face(l.who, 24), h('span', null, h('b', null, l.subject), h('small', null, l.first)))));
    folds.change(() => content.append(wrote));
  });

  /** Something new is in the calendar. Whoever is in its name can still be asked. */
  const comes = () => {
    book.put(now, false);
    const [back, made, who, them] = [book.save(null, now), now, heard(), others()];
    app.did('event', () => (them.length ? t('look.cal.invited', { names: names(them) }) : t('look.cal.added')), back, !who.length ? undefined : {
      name: t('look.cal.invite', { name: listed(who.map(brief)) }), says: t('look.cal.invited', { names: names([...them, ...who]) }),
      does: () => {
        const e = book.get(id) ?? made;
        const next = { ...e, who: [...e.who.filter((x) => x !== 'you'), ...who], says: { ...e.says, ...Object.fromEntries(who.map((x) => [x, 'asked' as const])) } };
        book.put(next, false);
        splash(time.slip(id)?.el);
        return book.save(e, next);
      },
    });
    app.wake();
  };
  /** Or it isn't. If something was said about it, one can still change one's mind. */
  const goes = () => {
    const was = now;
    book.drop(id);
    if (was.title || was.note || was.place || others(was).length) app.did('event', () => t('look.done.trash', { count: 1 }), () => (book.put(was, false), void book.save(null, was)));
    app.wake();
  };

  // Somebody may answer while one looks at it.
  const hears = () => {
    // As soon as the calendar has drawn it.
    run(() => (card.again(), false));
    const e = book.get(id);
    if (!e || changed || !e.says || e.says === was.says) return;
    was = { ...was, says: { ...was.says, ...e.says } };
    now = { ...now, says: { ...now.says, ...e.says } };
    fills();
  };
  time.tells.push(hears);
  card.onshut = () => {
    time.tells.splice(time.tells.indexOf(hears), 1);
    const f = document.activeElement as HTMLElement | null;
    if (f && content.contains(f)) f.blur();
    if (fresh) return stays ?? (changed && !card.escaped) ? comes() : goes();
    if (!changed) return;
    const asks = others().filter((x) => !was.who.includes(x));
    const moved = now.day !== was.day || now.from !== was.from || now.to !== was.to || !!now.allDay !== !!was.allDay || now.until !== was.until;
    const back = book.save(was, now, now.series ? scope : 'all');
    const day = time.day;
    app.did('event', () => (asks.length ? t('look.cal.invited', { names: names(asks) }) : moved ? moves(was, now) : t('look.cal.changed')), () => (back(), moved && !time.month && time.show(was.day === now.day ? day : was.day)));
  };
}
begun((ev, el, typed) => {
  const [words, ...more] = typed.split('\n');
  show(ev, el, undefined, words);
  // All of it was typed before one could see it, Enter as well.
  if (words && more.length) carded()?.shut();
});
addEventListener('pagehide', () => carded()?.shut());
/** It isn't there any more, neither here nor, if one says so, after it. */
export function drop(e: Note, scope: EditScope = 'all', told: Id[] = []) {
  const back = time.book.remove(e, scope);
  app.did('event', () => (told.length && !e.theirs ? t('look.cal.off', { names: names(told) }) : t('look.done.trash', { count: 1 })), back);
}

/** Somebody's birthday. */
function born(ev: Note, el: HTMLElement, home: () => HTMLElement | null) {
  const contact = -(ev.real?.eventId ?? 0);
  const b = store.birthdays.find((x) => x.contactId === contact);
  const age = b ? ageIn(b, dateOf(ev.day).getFullYear()) : null;
  const who = ev.who[0];
  const p = people[who];
  const content = h('div.note.born', null,
    h('header', null, face(who, 44), h('div', null, h('div.name', null, ev.title), h('small', null, age === null ? fullDate(ev.day) : t('birthdays.turns', { age })), h('small', null, beside(age !== null && date3(ev.day), far(ev.day, 'day')))), app.at.phone ? closer() : null),
    h('div.two', null,
      p.mail && does.write ? h('button.soft.push', { type: 'button', onclick: () => (card.shut(), does.write!([who], '')) }, h('i', { html: I.pen }), h('span', null, t('look.guest.write'))) : null,
      h('button.soft', { type: 'button', onclick: () => (card.shut(), does.born(contact)) }, h('i', { html: I.person }), h('span', null, t('birthdays.openContact')))));
  const card = new Card(el, content, app.at.phone ? grown(Math.min(widest(), 340), home) : { w: 272, way: time.wideNow ? ['right', 'left', 'down'] : ['left', 'down'], pad: 4, r: 12 });
}
pressed(show);
