// The window. First what it is about has to be there (real/ready), then its parts draw themselves.
import './real/ready';
import './style/base.css';
import './style/phone.css';
import './style/finger.css';
import { api, type AskedOfLetter } from '../lib/api';
import { mail } from '../lib/stores/mail.svelte';
import { pgp } from '../lib/stores/pgp.svelte';
import * as a from './app';
import './empty';
import { settle, propose } from './mail/bridge';
import { answers } from './mail/desks';
import { ask as later } from './mail/later';
import './mail/carry';
import { folders, more, print, puts } from './mail/more';
import './mail/pick';
import { glaze } from './kit/glass';
import { tags } from './kit/tag';
import { isOfLetter, keys, ofLetter } from './keys';
import * as boxes from './mail/boxes';
import './mail/find';
import './mail/gist';
import './mail/sieve';
import './mail/again';
import { connect } from './real/live.svelte';
import './time/edge';
import './time/hand';
import * as me from './me';
import { does, letter } from './time/note';
import './time/which';
import { follow as folk } from './people';
import * as start from './start';
import { follow } from './todo';
import { open as given } from './given';
import './notice';
import './glance';
import './spot';
import './finger';
import './phone';
import { alone } from './alone';
import { dayOf, t, type Letter } from './world';

export const element = a.app;

a.page.onact = (what, el) => {
  const r = a.list.cur;
  const l = a.page.letter;
  if (what === 'close') a.shut();
  else if (what === 'archive') a.archive(r);
  else if (what === 'trash') a.archive(r, 'trash');
  else if (what === 'star') a.star(r);
  else if (what === 'move') r?.letter && folders(el, (s) => puts(r, s), [r.letter]);
  else if (what === 'later') r && later(el, r);
  else if (what === 'more') r && more(el, r);
  // What repeats has no other time one could propose. There one writes when one would have time.
  else if (what === 'other') l && (l.asks?.info.canPropose ? propose(l) : void answers.other(l));
  else if (what === 'yes' || what === 'no') l && void settle(l, what === 'yes');
  else if (what === 'forget') l && void forget(l);
};
/** What was called off doesn't lie in the calendar any more. */
async function forget(l: Letter) {
  const v = l.asks!;
  const e = a.time.book.of(v.uid, v.day);
  if (e) a.time.book.drop(e.id);
  if (!(await a.time.book.asks(e ? [e.id] : [], () => api.calendar.remove(v.info.eventId!, null, 'all')))) return;
  v.info.eventId = null;
  a.toast.say('event', () => t('invite.removed'), false, 2600);
  if (a.page.letter === l) a.page.again();
}
a.list.onact = (what, r, el) => {
  if (what === 'archive') a.archive(r);
  else if (what === 'trash') a.archive(r, 'trash');
  else if (what === 'star') a.star(r);
  else if (what === 'later') later(el, r);
  else if (what === 'more') more(el, r);
};
a.page.onasks = (l) => a.open.to && a.page.letter === l && a.about(l);
does.write = answers.to;
a.time.onday = (d) => a.time.show(d);
/** A page of the settings, by the name the rest of the app has for it. */
export const settings = me.settings;
export const { absent, adds, news_, subscribe } = me;
export const { came } = start;
export { meant, returns } from './stay';
export const goes = (what: AskedOfLetter | 'mail' | 'calendar' | 'contacts' | 'tasks' | 'find') => isOfLetter(what) ? ofLetter(what) : a.go(({ mail: 'inbox', calendar: 'calendar', contacts: 'people', tasks: 'todo', find: 'find' } as const)[what]);
/** The letter that is open, on paper. */
export const prints = () => void (a.open.to && a.page.letter && !a.other && print());
/** The window is another now: larger, or with another frame. */
export const { size } = a;

/** A file somebody opens with this app. */
export { given };

/** A conversation from a notification, or without one the inbox. */
export async function openThread(id: number | null) {
  const l = id === null ? null : await boxes.fetch(id);
  if (!l) return a.go('inbox');
  await letter(l);
}
/** An appointment that was reminded of: one sees it in its day. */
export function openEvent(e: { id: number; start: number }) {
  a.go('calendar');
  const day = dayOf(e.start);
  a.time.show(day);
  // Its day may still be on its way.
  let tries = 0;
  const look = () => {
    const n = a.time.book.day(day).all.find((x) => x.real?.eventId === e.id && (!x.real.start || x.real.start === e.start)) ?? a.time.book.day(day).all.find((x) => x.real?.eventId === e.id);
    if (n) a.time.point(n);
    else if (tries++ < 20) setTimeout(look, 150);
  };
  look();
}
/** Something to do whose hour has come. */
export const openTask = (id: number) => a.ontask(id);
/** Letters of another alphabet have come: words are as wide as they are in their own type. */
const anew = () => {
  for (const r of a.list.rows) r.measure();
  a.size();
};
/** A button pressed with the mouse or a finger doesn't keep the keys: the next one is for what one sees. (Safari never
    gave them to it.) With the keys one comes by again, and there they stay. */
const lets = (e: MouseEvent) => {
  const b = document.activeElement;
  if (e.detail && b instanceof HTMLButtonElement && b.contains(e.target as Node)) b.blur();
};
/** What every window has. */
function lives() {
  glaze();
  tags();
  addEventListener('resize', a.size);
  addEventListener('keydown', keys);
  addEventListener('click', lets);
  // The one event for all of them (`loadingdone`) never comes in Safari's engine, whichever app it is in.
  document.fonts.forEach((face) => face.status !== 'loaded' && void face.loaded.then(anew, () => {}));
  return () => {
    removeEventListener('resize', a.size);
    removeEventListener('keydown', keys);
    removeEventListener('click', lets);
  };
}
/** A window of its own: a conversation, or a letter one writes. */
export async function beginAlone(id: number | null) {
  a.single();
  const ends = [connect(), lives()];
  await alone(id);
  return () => ends.forEach((f) => f());
}
/** It is in the page now, and begins. Gives back how it ends. */
export function begin(back = false) {
  a.start(() => {});
  const ends = [connect(), follow(), folk(), lives()];
  me.begins();
  start.opens(back);
  return () => {
    for (const f of ends) f();
    a.app.remove();
  };
}
// Only for looking at it while it is being made.
if (import.meta.env.DEV) Object.assign(window, { __app: a, __boxes: boxes, __start: start, __api: api, __mail: mail, __open: given, __pgp: pgp, __subscribe: me.subscribe });
