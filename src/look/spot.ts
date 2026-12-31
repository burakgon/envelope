// The other button of the mouse. What can be done with something comes as a drop out of the point one pressed on.
import { nativeMenu } from '../lib/utils/contextmenu';
import * as app from './app';
import { h } from './kit/dom';
import { I } from './kit/icons';
import { after } from './kit/clock';
import { menu, type Item } from './kit/card';
import { drops, spot } from './kit/drop';
import * as boxes from './mail/boxes';
import { answers } from './mail/desks';
import type { Row } from './mail/list';
import { more, person, shelfItems } from './mail/more';
import * as pick from './mail/pick';
import { meet } from './people';
import { mine, usual, type Note } from './time/book';
import { hand } from './time/hand';
import { drop, show } from './time/note';
import { check, remove, star } from './todo';
import { brief, listed, onDay, people, t, type Person, type Task } from './world';

const { list, time, page } = app;

const several = (n: number, dot: HTMLElement): Item[] => [
  { label: t('threadList.selectedCount', { count: n }), head: h('i', { html: I.count }) },
  { label: app.putsAs(pick.written())[1], hint: 'E', icon: app.putsAs(pick.written())[0], does: () => pick.archive() },
  { label: t('look.later'), hint: 'H', icon: I.later, does: () => pick.later(dot, 'start') },
  { label: t('threadList.move'), hint: 'V', icon: I.shelf, does: () => void pick.move(dot) },
  { label: t(pick.waits() ? 'threadList.markRead' : 'message.markUnread'), hint: 'U', icon: I.dot, does: () => void pick.unread() },
  { label: t('mailbox.junk'), hint: '!', icon: I.shieldline, line: true, does: () => pick.archive('spam') },
  { label: t('common.delete'), hint: '#', icon: I.trash, does: () => pick.archive('trash') },
];
const bundle = (r: Row): Item[] => [
  { label: t(r.opened ? 'common.close' : 'common.open'), icon: r.opened ? I.up : I.down, does: () => list.fan(r) },
  ...(r.key === 'waits' ? [] : [{ label: t('look.spot.sweep'), hint: 'E', icon: I.archive, does: () => app.sweep(r) }]),
];
const human = (p: Person, dot: HTMLElement): Item[] => [
  ...(p.mail ? [
    { label: t('aiCompose.write'), icon: I.pen, does: () => answers.write(p.id) },
    { label: t('look.who.meet'), icon: I.days, does: () => void meet(p, dot) },
  ] : []),
  { label: t('look.about.person'), icon: I.humans, does: () => person(p.id, dot, null) },
];
const job = (x: Task): Item[] => [
  { label: t(x.done ? 'look.spot.undone' : 'look.spot.done'), hint: 'E', icon: I.check, does: () => void check(x) },
  { label: t('settings.rules.actionStar'), hint: 'S', icon: I.star, on: !!x.real.important, does: () => void star(x) },
  { label: t('common.delete'), hint: '#', icon: I.trash, line: true, does: () => void remove(x) },
];
function event(e: Note, el: HTMLElement, dot: HTMLElement): Item[] {
  if (e.task) return [{ label: t('common.open'), icon: I.todo, does: () => show(e, el) }, ...job(e.task)];
  if (e.rest || e.offer || e.id.startsWith('away')) return [{ label: t('common.open'), icon: e.rest ? I.letter : I.days, does: () => show(e, el) }];
  const who = e.who.filter((x) => x !== 'you' && x !== 'us' && people[x]?.mail);
  const goes = (scope: 'this' | 'following' | 'all') => drop(e, scope, mine(e) ? who : []);
  const scopes = () => menu(dot, [
    { label: t('calendar.scope.deleteTitle'), head: h('i', { html: I.trash }) },
    { label: t('calendar.scope.thisEvent'), does: () => goes('this') },
    { label: t('calendar.scope.thisAndFollowing'), does: () => goes('following') },
    { label: t('calendar.scope.allEvents'), does: () => goes('all') },
  ], { w: 236, align: 'start', bare: true });
  return [
    { label: t('common.open'), icon: I.days, does: () => show(e, el) },
    ...(who.length ? [{ label: who.length > 2 ? t('look.guest.write') : t('palette.writeTo', { name: listed(who.map(brief)) }), icon: I.pen, does: () => answers.to(who, e.title) }] : []),
    // Once more in a week, for oneself: nobody is invited by the way.
    ...(e.fixed || e.theirs ? [] : [{ label: t('look.spot.again'), icon: I.again, does: () => {
      const n: Note = { ...e, id: `n${Date.now()}`, day: e.day + 7, until: e.until === undefined ? undefined : e.until + 7, who: ['you'], says: undefined, series: undefined, real: undefined, every: undefined, link: undefined, alarms: e.alarms ?? usual() };
      time.book.put(n, false);
      const back = time.book.save(null, n);
      time.point(n);
      app.did('event', () => t('look.spot.also', { when: onDay(n.day) }), () => (back(), time.point(null)));
    } }]),
    ...(e.fixed ? [] : [{ label: t('common.delete'), icon: I.trash, line: true, does: () => (e.series ? void after(120, scopes) : goes('all')) }]),
  ];
}

addEventListener('contextmenu', (e) => {
  // The key for it says nothing about where one is. We do (keys.ts).
  if (e.isTrusted && !(e as PointerEvent).pointerType && e.button !== 2 && !e.ctrlKey && !nativeMenu(e)) return e.preventDefault();
  // A finger has its own way to ask for it, and that one comes from us (phone/).
  if (e.shiftKey || nativeMenu(e) || (app.at.phone && e.isTrusted && (e as PointerEvent).pointerType !== 'mouse')) return;
  const at = e.target as Element;
  // A link in a letter has its own (mail/link.ts).
  if (at.closest('.card, .topmost, .cover, .veil, .page .text a')) return;
  const dot = spot(e.clientX, e.clientY);
  const row = at.closest('.list') ? list.find(e.clientY) : null;
  const el = at.closest<HTMLElement>('.ev');
  const ev = el && (time.book.get(el.dataset.id!.replace(/[|+].*$/, '')) ?? time.book.get(el.dataset.id!) ?? null);
  const some = pick.picked();
  const way = at.closest('.way');
  const said = at.closest<HTMLElement>('.page .said[data-message]');
  let about: Element | null = null;
  // What has a menu already opens the same one here.
  const own = (f: () => void) => (e.preventDefault(), drops(dot, f, about));
  const items = (all: Item[]) => all.length && own(() => void menu(dot, all, { w: 226, align: 'start', bare: true }));
  about = row?.el ?? el ?? null;
  if (row && some.length > 1 && some.includes(row)) return void items(several(some.length, dot));
  if (row?.letter) return void own(() => more(dot, row));
  if (row?.kind === 'bundle') return void items(bundle(row));
  if (row?.kind === 'person') return void items(human(row.item as Person, dot));
  if (row?.kind === 'task') return void items(job(row.item as Task));
  if (row) return;
  if (ev && !ev.ghost && el) return void items(event(ev, el, dot));
  if (!el && at.closest('.field')) return void items([{ label: t('sidebar.newEvent'), hint: 'C', icon: I.plus, does: () => hand.at(e.clientX, e.clientY) }]);
  if (said && !app.other && page.letter) {
    const s = page.of(said);
    return void (s && !s.m.flags.draft && s.m.id > 0 && own(() => page.onmore(s, dot, page.letter!)));
  }
  // The same as beside the name of the place, once one is there. The folder one is in lies on the button for all of them.
  const place = way && [...app.side.ways].find(([, el]) => el === way)?.[0];
  if (!place || !app.isMail(place) || (place === 'folder' && (app.box() !== 'folder' || !boxes.shelf.folder))) return;
  const asks = shelfItems(place === 'folder' ? { ...boxes.shelf } : { key: app.kind(place), name: app.nameOf(place) }, way as HTMLElement);
  if (asks.items.length) own(() => void menu(dot, asks.items, { w: 232, align: 'start', bare: true, above: asks.above }));
}, true);
