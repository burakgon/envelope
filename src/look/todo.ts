// What is to be done. It has a day, and in the calendar it lies there too. What comes from a letter keeps the letter.
// All of it is on one page, by its days: whoever wants to see only one list, or what matters most, narrows it down like
// the mail.
import { api } from '../lib/api';
import type { TaskInput, TaskList } from '../lib/api/types';
import { formatCount, intlLocale, type MessageKey } from '../lib/i18n';
import { dialogs } from '../lib/stores/dialogs.svelte';
import { listName, maxLengths, tasks as store } from '../lib/stores/tasks.svelte';
import { errorMessage, toasts } from '../lib/stores/toasts.svelte';
import { ui } from '../lib/stores/ui.svelte';
import { dayDate, dayKey } from '../lib/utils/due';
import { composing, messageDate } from '../lib/utils/format';
import { parseQuickAdd } from '../lib/utils/quickadd';
import * as app from './app';
import { h, lay } from './kit/dom';
import { I } from './kit/icons';
import { after, calm, run } from './kit/clock';
import { Spring, clamp } from './kit/spring';
import { face } from './kit/face';
import { Card, closer, grown, menu, type Item, widest } from './kit/card';
import { Seg } from './kit/seg';
import { Sheet } from './kit/sheet';
import { sign } from './kit/lens';
import { drawn } from './kit/signs';
import { Extras, type Choice } from './kit/extras';
import { Folds } from './kit/folds';
import { sight } from './kit/sight';
import * as boxes from './mail/boxes';
import { others, type Lead } from './mail/leads';
import { List, Row } from './mail/list';
import { chosen } from './mail/sieve';
import { field, fill } from './mail/text';
import { watch } from './real/borrow.svelte';
import { change, taskOf, ticked } from './real/tasks';
import { set } from './set';
import { choose } from './time/choose';
import { jobs, letter as opens } from './time/note';
import { TICK } from './time/time';
import { NOW, account, accounts, big, clock, dateOf, dayOf as numberOf, dated, dayName, fullDate, moment, onDay, people, span, t, weekday, when, beside, timed, type Id, type Task } from './world';

const { list, time } = app;
const SOME = 1e6;
const day = (d: number) => dayKey(dateOf(d));
/** What one sees of it: one list, only what is important, what is done as well, or a list as one has put it in order. */
const sieve = { list: null as number | null, high: false, done: false, own: false };
/** Ticked off a moment ago. It stays until one has seen that. */
const goes = new Set<Task>();
let places = new Map<Task, number>();
/** On its way out, and nobody else knows yet. */
const gone = new Set<Id>();
/** What was done, where one wants to see it. */
let past: Task[] = [];

const listOf = (x: Task): TaskList | undefined => store.listById.get(x.real.listId);
const locked = (x: Task) => !!listOf(x)?.readOnly;
/** Lists of the account one is in, or all of them. What only lies in Envelope belongs to no account. */
const lists = () => store.lists.filter((l) => !app.lens || String(l.accountId) === app.lens);
const seen = () => {
  const all = [...new Map([...store.all, ...store.dated].map((x) => [x.id, taskOf(x)])).values()];
  // What was only just ticked off keeps its place among the others.
  for (const x of [...goes].reverse()) if (!all.includes(x)) all.splice(places.get(x) ?? all.length, 0, x);
  if (!goes.size) places = new Map(all.map((x, i) => [x, i]));
  return all.filter((x) => !gone.has(x.id) && (!x.done || goes.has(x)) && (!app.lens || x.to === app.lens));
};
const passes = (x: Task) => (sieve.list === null || x.real.listId === sieve.list) && (!sieve.high || x.real.important);
const own = () => sieve.own && !!(sieve.list !== null && store.listById.get(sieve.list)?.reorder);
const group = (x: Task) => (x.done && !goes.has(x) ? SOME + 1 : own() ? SOME : x.day === null ? SOME : x.day < 0 ? -1 : x.day);
const called = (g: number) => (g > SOME ? t('tasks.completedCount', { count: past.filter(passes).length }) : g === SOME ? t('look.todo.some') : g < 0 ? t('tasks.group.overdue') : g < 7 ? dayName(g) : fullDate(g));
const key = (x: Task) => `${x.id} ${group(x)}`;
const above = (x: Task) => (x.real.parentId === null ? undefined : store.all.find((y) => y.id === x.real.parentId));
/** What else there is to say about it, in a few words. */
const where = (x: Task) => (x.real.parentId !== null ? t('tasks.detail.inTask', { task: above(x)?.title ?? '' }) : x.who && x.who !== 'you' ? people[x.who].name : (x.note ?? '').split('\n')[0]);

/** The ring in front of it. In a row it is as large as a face there. */
const tick = (x: Task, size?: number) => h('button.tick', {
  type: 'button', role: 'checkbox', 'aria-checked': String(!!x.done), 'aria-label': x.title, style: size ? { width: `${size}px`, height: `${size}px` } : null, html: TICK,
  onclick: (e: Event) => (e.stopPropagation(), void check(x)),
});

// ---------- The rows ----------

const says = new WeakMap<Row, string>();
/** Its signs, whose list it is in, and its hour. */
function signs(x: Task) {
  const { real } = x;
  const l = listOf(x);
  const own_ = group(x);
  const says = own_ >= SOME && x.day !== null ? (x.min === undefined ? dated(x.day) : timed(dated(x.day), clock(x.min))) : x.min === undefined ? '' : own_ < 0 ? timed(dated(x.day!), clock(x.min)) : clock(x.min);
  const some = sieve.list === null && lists().length > 1 && l;
  return h('span.at-in', null, [
    real.error ? h('i.has.wrong', { html: I.bang, title: t('tasks.row.notSaved', { error: real.error }) }) : null,
    real.important ? h('i.has.weighs', { html: I.starred, title: t('tasks.row.important') }) : null,
    real.repeats ? h('i.has', { html: I.again, title: t('tasks.row.repeats') }) : null,
    real.source ? h('i.has', { html: I.letter, title: t('tasks.detail.fromMessage') }) : null,
    real.subtaskCount ? h('small.of', { title: t('tasks.row.subtasks', { done: real.subtasksDone, count: real.subtaskCount }) }, `${real.subtasksDone}/${real.subtaskCount}`) : null,
    some ? h('small.in-list', { title: beside(listName(l), l.accountId !== null && account(String(l.accountId)).name) }, l.accountId === null ? null : sign(String(l.accountId), 13), l.isDefault ? null : listName(l)) : null,
    own_ < 0 && x.min === undefined ? dated(x.day!) : says,
  ].filter(Boolean) as (HTMLElement | string)[]);
}
function row(x: Task): Row {
  const at = signs(x);
  const sig = [x.title, where(x), at.innerHTML, x.done].join('\n');
  const r = List.same(key(x), () => {
    const r = new Row('task', key(x), undefined, '', [], undefined, 48, { face: tick(x), who: x.title, sub: where(x), at, item: x, cls: x.done ? '.done' : '' });
    says.set(r, sig);
    return r;
  });
  if (says.get(r) !== sig) {
    r.say({ who: x.title, sub: where(x), at });
    if (r.here) marks(x);
    ticks(r.el, x);
    says.set(r, sig);
  }
  return r;
}
function rows() {
  const out: Row[] = [top];
  top.gone = false;
  top.there.jump(1);
  hint();
  const all = [...seen(), ...(sieve.done ? past.filter((x) => x.done && !goes.has(x) && !gone.has(x.id) && (!app.lens || x.to === app.lens)) : [])].filter(passes);
  const mine = own();
  // In its own order what lies in another task isn't there: it goes along with that one.
  const some = mine ? all.filter((x) => x.real.parentId === null) : all;
  let g = -2;
  for (const x of some.map((x, i) => [x, i] as const).sort(([a, i], [b, j]) => group(a) - group(b) || (mine || group(a) > SOME ? 0 : (a.day ?? 0) - (b.day ?? 0) || (a.min ?? -1) - (b.min ?? -1) || +b.real.important - +a.real.important) || i - j).map(([x]) => x)) {
    if (group(x) !== g) {
      g = group(x);
      const name = called(g);
      if (!mine || g > SOME) out.push(g > SOME ? List.same(`g ${name}`, () => new Row('label', `g ${name}`, undefined, name, [], ends(name), 38)) : List.same(`g${g}`, () => new Row('label', `g${g}`, undefined, name)));
    }
    out.push(row(x));
  }
  return out;
}
/** Below everything lies what is done. Of one list one can throw it away. */
const ends = (name: string) => h('span.ends', null, h('span', null, name), sieve.list !== null && !store.listById.get(sieve.list)?.readOnly ? h('button.soft', { type: 'button', onclick: () => void sweeps(store.listById.get(sieve.list!)!) }, t('tasks.listMenu.clearCompleted')) : null);
/** The row in which it is now, wherever that is. */
const at_ = (x: Task) => list.rows.find((r) => r.item === x && !r.gone);
export function again(keep = true, below: Row | null = null) {
  if (app.box() === 'todo') {
    const cur = list.cur?.item as Task | undefined;
    list.turn(rows, keep);
    const r = cur && at_(cur);
    // It has gone to another day: one goes along, as soon as the others have made room.
    if (r && r !== list.cur && app.open.to) list.take(r), after(calm() ? 0 : 240, () => list.cur === r && !r.gone && list.reveal(r));
    list.moves(below ?? r ?? null);
  }
  app.count();
}
app.wheres.set('todo', {
  name: t('look.todo'), rows, n: () => seen().filter((x) => x.day !== null && x.day <= 0 && !x.done).length,
  bare: () => !rows().some((r) => r.kind === 'task'),
  many: () => (sieve.list !== null || sieve.high ? seen().filter((x) => passes(x) && !x.done && (x.real.parentId === null || !own())).length : app.wheres.get('todo')!.n()),
  open: (r, way) => r.item && open(r, way), shut: () => (add.blur(), leave()),
  ask: narrow, clear: () => Object.assign(sieve, { list: null, high: false, done: false, own: false }),
  stays: () => ({ ...sieve }), returns: (part) => (Object.assign(sieve, part), sieve.done && void bygone().then(chosen)),
  chosen: () => [
    ...(sieve.high ? [{ id: 'high', name: t('tasks.view.important'), off: () => (sieve.high = false) }] : []),
    ...(sieve.list !== null && store.listById.has(sieve.list) ? [{ id: `list ${sieve.list}`, name: listName(store.listById.get(sieve.list)), off: () => ((sieve.list = null), (sieve.own = false)) }] : []),
  ],
});

const ticks = (el: HTMLElement | null | undefined, x: Task) => {
  el?.classList.toggle('done', !!x.done);
  el?.querySelector('.tick')?.setAttribute('aria-checked', String(!!x.done));
};
/** What it looks like when it is done, wherever it is to be seen. */
function marks(x: Task) {
  const r = at_(x);
  // It looks different from what was written down about it: when it has gone and comes back, one looks again.
  if (r) says.delete(r);
  for (const el of [r?.el, shown === x ? sheet.inner : null, small?.of === x ? small.el : null]) ticks(el, x);
}
/** Where one goes on when this one leaves. */
const follows = (r: Row) => {
  const all = list.rows.filter((y) => y === r || (y.kind === 'task' && !y.gone));
  const i = all.indexOf(r);
  return all[i + 1] ?? all[i - 1] ?? null;
};
const refused = (x: Task) => toasts.show(t('tasks.toast.readOnly', { list: listName(listOf(x)) }));

// ---------- Done ----------

export async function check(x: Task) {
  if (locked(x)) return refused(x);
  const { real } = x;
  const done = !x.done;
  const was = { dueDate: real.dueDate, dueAt: real.dueAt, minutes: real.minutes };
  x.done = done;
  if (done) ticked.set(real.id, x), goes.add(x);
  else ticked.delete(real.id), goes.delete(x);
  marks(x);
  time.book.renew();
  app.count();
  const told = api.tasks.complete(real.id, done);
  // What is there again and again comes back on its next day.
  const back = async () => {
    const now = await told.catch(() => null);
    if (!now) return;
    ticked.delete(real.id);
    goes.delete(x);
    x.done = false;
    try {
      taskOf(now.completedAt === null ? await api.tasks.update(real.id, { listId: real.listId, title: x.title, ...was }) : await api.tasks.complete(real.id, false));
    } catch (e) {
      toasts.error(errorMessage(e));
    }
    marks(x);
    time.book.stale();
    again();
  };
  if (done && !real.repeats) app.did('done', (n) => t('look.todo.done', { count: n }), () => void back());
  // It stays for a moment, so that one sees what one has done.
  if (done) after(calm() ? 0 : real.repeats ? 460 : 640, () => {
    if (!goes.delete(x)) return;
    const r = at_(x);
    if (!r || !x.done) return void again();
    if (list.cur === r && app.open.to) {
      const to = follows(r);
      to ? open(to, 1) : app.shut();
    }
    again(true, follows(r));
  });
  try {
    const now = await told;
    if (done && now.completedAt === null) {
      ticked.delete(real.id);
      after(calm() ? 0 : 470, () => {
        taskOf(now);
        marks(x);
        time.book.stale();
        again();
        const d = x.day;
        app.did('done', () => (d === null ? t('look.todo.done', { count: 1 }) : t('look.todo.again', { when: onDay(d) })), () => void back());
      });
    } else taskOf(now);
  } catch (e) {
    ticked.delete(real.id);
    goes.delete(x);
    x.done = !done;
    marks(x);
    again();
    toasts.error(errorMessage(e));
  }
}
/** It matters more than the others. Not every service knows that. */
export async function star(x: Task) {
  const l = listOf(x);
  if (l && !l.importance) return void toasts.show(t('tasks.toast.noImportance', { list: listName(l) }));
  await put(x, { important: !x.real.important });
}
/** It is different now, everywhere at once. */
async function put(x: Task, patch: Partial<TaskInput>) {
  if (locked(x)) return refused(x);
  const going = change(x, patch);
  const everywhere = () => (time.book.stale(), again(), live?.of === x && live.tell(), small?.of === x && small.tell());
  everywhere();
  if (patch.dueDate !== undefined || patch.dueAt !== undefined) x.day !== null && time.show(Math.max(0, x.day));
  await going;
  everywhere();
}
export const remove = (x: Task) => {
  if (locked(x)) return refused(x);
  const r = at_(x);
  const next = r && list.cur === r && app.open.to ? follows(r) : null;
  gone.add(x.id);
  const back = time.book.remove({ id: x.id, day: x.day ?? 0, from: x.min ?? 0, to: (x.min ?? 0) + 30, title: x.title, who: ['you'], task: x }, 'this');
  if (r && app.open.to && app.box() === 'todo') next ? open(next, 1) : app.shut();
  again(true, r && follows(r));
  app.did('gone', () => t('tasks.toast.deleted'), () => (gone.delete(x.id), back(), again()));
};

// ---------- One more ----------

const add = h<HTMLInputElement>('input', { placeholder: t('look.todo.add'), spellcheck: false, autocomplete: 'off', 'aria-label': t('tasks.quickAdd.label'), 'data-esc': '' });
/** What it has understood of the time. Pressed, the words mean what they say. */
const heard = h('button.small.means', { type: 'button', title: t('tasks.quickAdd.removeDue'), onpointerdown: (e: Event) => e.preventDefault(), onclick: () => ((plainly = true), hint(), add.focus()) });
let plainly = false;
const into = h('button.extra.into', { type: 'button', title: t('tasks.quickAdd.chooseList'), onpointerdown: (e: Event) => e.preventDefault(), onclick: () => menu(into, store.writable.map((l) => ({
  label: listName(l), icon: I.todo, hint: l.accountId === null ? '' : account(String(l.accountId)).name, on: l.id === aim()?.id, does: () => (ui.set('defaultTaskListId', l.id), hint(), add.focus()),
})), { w: 236, align: 'end' }) });
const top = new Row('free', 'add', undefined, '', [], h('label.add', null, h('i', { html: I.plus }), add, heard, into), 48);
/** In which list it will be: the one that is open, that of the account one is in, or the one one took last. */
const aim = (): TaskList | null => (sieve.list !== null ? store.listById.get(sieve.list) ?? null : app.lens ? store.listFor(+app.lens) : store.defaultList);
const said = (key: MessageKey) => t(key).split(',').map((w) => w.trim()).filter(Boolean);
/** What has been typed: when, whether it matters, and what is left of it. */
function read() {
  const l = aim();
  const s = add.value.trim();
  if (!s) plainly = false;
  const c = parseQuickAdd(s, {
    locale: intlLocale(), times: true, importance: !!l?.importance, ignore: { due: plainly }, weekStart: ui.settings.weekStart,
    fillers: said('tasks.quickAdd.fillers'), hours: said('tasks.quickAdd.hours'), timeWords: said('tasks.quickAdd.timeWords'),
    weekdays: said('tasks.quickAdd.weekdays'), thisWeekday: said('tasks.quickAdd.thisWeekday'), nextWeekday: said('tasks.quickAdd.nextWeekday'),
  });
  return { title: big(c.title.trim()) || s, day: c.due ? numberOf(dayDate(c.due.date).getTime()) : null, min: c.due?.minutes ?? undefined, high: c.important || (sieve.high && !!l?.importance) };
}
/** What it has understood so far. */
function hint() {
  const l = aim();
  add.disabled = !l || l.readOnly;
  add.placeholder = l?.readOnly ? t('tasks.quickAdd.readOnly', { list: listName(l) }) : t('look.todo.add');
  const c = add.value.trim() ? read() : null;
  const s = `${c?.high ? '★  ' : ''}${c && c.day !== null ? `${dated(c.day)}${c.min !== undefined ? ` ${clock(c.min)}` : ''}` : ''}`.trim();
  into.hidden = sieve.list !== null || store.writable.length < 2 || !!app.lens;
  if (l) into.replaceChildren(l.accountId === null ? h('i', { html: I.todo }) : sign(String(l.accountId), 14), h('span', null, listName(l)));
  if (heard.textContent !== s) {
    heard.textContent = s;
    if (s) comes(heard, 'translateX(8px)');
  }
  below();
}
const comes = (el: HTMLElement, from: string) => calm() || el.animate([{ transform: from, opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 220, easing: 'cubic-bezier(.2,1.2,.35,1)' });
/** On a phone the words have the line for themselves. When it is and where it will be lie below them. */
function below() {
  const two = app.at.phone && document.activeElement === add && !(into.hidden && !heard.textContent);
  const tall = two ? 94 : 48;
  if (top.tall === tall) return;
  top.tall = tall;
  add.parentElement!.classList.toggle('and-below', two);
  top.el.classList.toggle('of-two', two);
  if (two) comes(into, 'translateY(-10px)');
  again();
}
add.addEventListener('input', hint);
add.addEventListener('focus', hint);
add.addEventListener('blur', () => after(60, below));
add.addEventListener('keydown', (e) => {
  if (composing(e)) return;
  if (e.key === 'Escape' || e.key === 'Enter' || !(e.ctrlKey || e.metaKey)) e.stopPropagation();
  if (e.key === 'Escape') return add.value ? ((add.value = ''), hint()) : add.blur();
  if (e.key === 'ArrowDown') return e.preventDefault(), add.blur(), void list.move(1);
  if (e.key !== 'Enter' || !add.value.trim()) return;
  e.preventDefault();
  void adds();
});
async function adds() {
  const l = aim();
  if (!l) return void toasts.error(t('tasks.toast.noList'));
  const c = read();
  const typed = add.value;
  add.value = '';
  plainly = false;
  hint();
  try {
    const made = await api.tasks.create({ listId: l.id, title: c.title, important: c.high, dueDate: c.day === null ? null : day(c.day), dueAt: c.day === null || c.min === undefined ? null : moment(c.day, c.min) });
    const x = taskOf(made);
    if (!store.all.some((y) => y.id === made.id)) store.all = [...store.all, made];
    time.book.fresh.add(x.id);
    time.book.stale();
    if (x.day !== null) time.show(x.day);
    again();
    // One sees where it went.
    const r = at_(x);
    if (r) list.reveal(r), r.falls();
    app.did('todo', () => t('look.todo.added'), () => void (gone.add(x.id), again(), api.tasks.remove(made.id).then(() => time.book.stale(), (e) => (gone.delete(x.id), again(), toasts.error(errorMessage(e))))));
  } catch (e) {
    if (!add.value) (add.value = typed), hint();
    toasts.error(errorMessage(e));
  }
}
/** Something new to do, from wherever one is. */
export function begin() {
  app.go('todo');
  if (app.open.to) app.shut();
  list.sy.go(0, [26, 1]);
  add.focus({ preventScroll: true });
}

// ---------- Only some of them ----------

function narrow(from: HTMLElement): Card {
  const n = (f: (x: Task) => boolean) => formatCount(seen().filter((x) => !x.done && f(x)).length).replace(/^0$/, '');
  const turn = () => chosen();
  const ofList = (l: TaskList): Item => ({
    label: listName(l), icon: l.readOnly ? I.lock : I.todo, hint: n((x) => x.real.listId === l.id && x.real.parentId === null), is: () => sieve.list === l.id,
    does: () => ((sieve.list = sieve.list === l.id ? null : l.id), sieve.list === null && (sieve.own = false), turn()), more: () => listMenu(from, l),
  });
  const adds = { name: t('tasks.listMenu.newList'), title: t('tasks.listMenu.newList'), icon: I.todo };
  const local = store.lists.filter((l) => l.accountId === null);
  const items: Item[] = [
    { label: t('tasks.view.important'), icon: I.star, hint: n((x) => x.real.important), is: () => sieve.high, none: () => !store.lists.some((l) => l.importance), does: () => ((sieve.high = !sieve.high), turn()) },
    { label: t('tasks.listMenu.showCompleted'), icon: I.tick, is: () => sieve.done, does: () => ((sieve.done = !sieve.done), void bygone().then(turn)) },
    { label: t('look.todo.own'), icon: I.rows, is: () => sieve.own, none: () => sieve.list === null || !store.listById.get(sieve.list)?.reorder, does: () => sieve.list !== null && store.listById.get(sieve.list)?.reorder && ((sieve.own = !sieve.own), turn()) },
    ...(app.lens ? [] : [{ label: t('tasks.sidebar.inEnvelope'), head: h('i.head-sign', { html: I.todo }), adds, add: (name: string) => void makes(null, name) }, ...local.map(ofList)]),
    ...accounts.filter((a) => (!app.lens || a.id === app.lens) && store.lists.some((l) => String(l.accountId) === a.id)).flatMap((a): Item[] => [
      { label: a.name, head: sign(a.id, 12), adds: { ...adds, title: t('tasks.listMenu.newListIn', { account: a.name }) }, add: (name) => void makes(+a.id, name) },
      ...store.lists.filter((l) => String(l.accountId) === a.id).map(ofList),
    ]),
  ];
  return menu(from, items, { w: 272, align: 'end', way: ['down'], r: 16 });
}
async function makes(to: number | null, name: string) {
  try {
    const l = await api.tasks.createList(to, name);
    store.lists = [...store.lists, l];
    sieve.list = l.id;
    chosen();
    add.focus({ preventScroll: true });
  } catch (e) {
    toasts.error(errorMessage(e));
  }
}
/** What one can do with a list. The one in Envelope itself is always there. */
function listMenu(from: HTMLElement, l: TaskList) {
  const mine = !l.readOnly && !(l.kind === 'local' && l.isDefault);
  const items: Item[] = [
    ...(mine ? [{ label: t('tasks.listMenu.rename'), icon: I.pen, does: () => void renames(l) }] : []),
    ...(!l.readOnly && l.completedCount ? [{ label: t('tasks.listMenu.clearCompleted'), icon: I.trash, does: () => void sweeps(l) }] : []),
    ...(!l.readOnly && !l.isDefault ? [{ label: t('tasks.listMenu.delete'), icon: I.trash, line: true, does: () => void drops(l) }] : []),
  ];
  if (!items.length) return void toasts.show(l.readOnly ? t('tasks.listMenu.readOnly') : t('tasks.listMenu.defaultNote', { account: l.accountId === null ? t('tasks.sidebar.inEnvelope') : account(String(l.accountId)).name }));
  menu(from, items, { w: 220, align: 'end', way: ['down'] });
}
async function renames(l: TaskList) {
  const name = await dialogs.prompt({ title: t('tasks.listMenu.rename'), value: l.name, confirmLabel: t('common.save') });
  if (name?.trim() && name.trim() !== l.name) await store.renameList(l, name);
  chosen();
}
async function sweeps(l: TaskList) {
  if (!(await dialogs.confirm({ title: t('tasks.listMenu.clearAsk', { count: l.completedCount }), confirmLabel: t('tasks.listMenu.clearConfirm'), danger: true }))) return;
  await store.clearCompleted(l);
  past = past.filter((x) => x.real.listId !== l.id);
  again();
}
async function drops(l: TaskList) {
  const name = listName(l);
  const ask = l.accountId === null ? t('tasks.listMenu.deleteAsk', { list: name }) : t('tasks.listMenu.deleteAskAccount', { list: name, account: account(String(l.accountId)).name });
  if (!(await dialogs.confirm({ title: ask, confirmLabel: t('tasks.listMenu.deleteConfirm'), danger: true }))) return;
  if (sieve.list === l.id) (sieve.list = null), (sieve.own = false);
  await store.removeList(l);
  chosen();
}
/** What was done, of the lists one sees. */
async function bygone() {
  if (!sieve.done) return;
  const some = await Promise.all(lists().map((l) => api.tasks.query({ list: l.id }, true).catch(() => [])));
  past = some.flat().filter((x) => x.completedAt !== null).sort((a, b) => b.completedAt! - a.completedAt!).map((y) => taskOf(y));
}

// ---------- One of them ----------

/** What it shows is told anew when it has changed, and what was typed is kept when one leaves. */
interface Live { of: Task; el: HTMLElement; tell: () => void; leave: () => void }
const sheet = new Sheet('job', app.pane);
sheet.onclose = () => app.shut();
let shown: Task | null = null;
let live: Live | null = null;
let small: Live | null = null;
const leave = () => (live?.leave(), (live = null), (shown = null));

const HOURS = [540, 720, 900, 1080, 1200];
const LONG = [15, 30, 45, 60, 90, 120];
/** The first day of next week. */
const next = () => 7 - ((weekday(0) - set.starts + 7) % 7);
const whens = (): [string, number | null][] => [[dayName(0), 0], [dayName(1), 1], [t('tasks.detail.nextWeek'), next()], [t('look.todo.some'), null]];
function details(x: Task, tiny: boolean, root: () => HTMLElement, fit = () => {}) {
  const l = listOf(x);
  const no = locked(x);
  const max = maxLengths(l);
  // Of a point on a checklist one only knows what it says and whether it is done.
  const bare = x.real.parentId !== null && l?.kind === 'graph';
  const title = h(tiny ? 'div.name' : 'h1.name', { contentEditable: no ? 'false' : 'plaintext-only', spellcheck: false, 'data-esc': '', 'data-kept': '', role: 'textbox', 'aria-label': t('tasks.detail.title') }, h('span', null, x.title));
  const typed = () => title.textContent!.replace(/\s+/g, ' ').trim().slice(0, max?.title);
  title.addEventListener('keydown', (e) => {
    if (composing(e)) return;
    e.stopPropagation();
    if (e.key === 'Enter' || e.key === 'Escape') e.preventDefault(), title.blur();
  });
  const named = () => {
    const s = typed();
    if (s && s !== x.title) void put(x, { title: s });
    // What is typed doesn't always stay in there, and the line through it lies in there.
    title.replaceChildren(h('span', null, s || x.title));
  };
  title.addEventListener('blur', named);

  // When
  const word = h('b');
  /** `min`: null for any time. Without it the hour stays as it is. */
  const to = (d: number | null, min: number | null = x.min ?? null) => void put(x, d === null ? { dueDate: null } : min === null ? { dueDate: day(d) } : { dueAt: moment(d, min), minutes: x.real.minutes });
  const days = whens();
  const seg = new Seg(days.map((w) => w[0]), (i) => to(days[i][1]), days.findIndex((w) => w[1] === x.day));
  const picks = (then: (d: number, min: number) => void, allDay: boolean) => {
    const from = x.min ?? Math.max(540, Math.ceil((NOW + 5) / 30) * 30);
    choose({ id: 'later', day: Math.max(0, x.day ?? 0), from: allDay ? 0 : Math.min(from, 1410), to: allDay ? 0 : Math.min(from, 1410) + (x.real.minutes ?? 30), allDay, title: x.title, who: ['you'], task: x }, (w) => (time.book.haunt(null), then(w.day, w.min)));
  };
  const times = (): Choice[] => [
    { name: t('look.todo.any'), on: x.min === undefined, does: () => to(x.day, null) },
    ...[...new Set([...HOURS, ...(x.min === undefined ? [] : [x.min])])].sort((a, b) => a - b).map((m) => ({ name: clock(m), on: x.min === m, does: () => to(x.day ?? (m > NOW ? 0 : 1), m) })),
    { name: t('look.when.choose'), does: () => picks((d, m) => to(d, m), false) },
  ];
  /** Some services only keep the day. Then the hour is only known here. */
  const service = l && !l.dueTimes ? ({ google: 'Google Tasks', graph: 'Microsoft To Do', ews: 'Exchange' } as Record<string, string>)[l.kind] : undefined;
  const extras: Extras = new Extras(no || bare ? [] : [
    { id: 'day', icon: I.days, says: t('tasks.detail.pickDate'), does: () => picks((d) => to(d), true) },
    { id: 'min', icon: I.later, says: () => (x.min === undefined ? t('tasks.detail.addTime') : clock(x.min)), of: times },
    { id: 'long', icon: I.free, when: () => x.min !== undefined, says: () => (x.real.minutes ? span(x.min!, x.min! + x.real.minutes) : t('tasks.detail.addEnd')), of: () => [
      { name: t('look.todo.open'), on: !x.real.minutes, does: () => void put(x, { dueAt: x.real.dueAt, minutes: null }) },
      ...LONG.map((m) => ({ name: clock(x.min! + m), on: x.real.minutes === m, does: () => void put(x, { dueAt: x.real.dueAt, minutes: m }) })),
    ] },
    ...(x.real.parentId === null && store.writable.length > 1 ? [{
      id: 'list', icon: () => (x.to ? drawn(account(x.to).sign) : I.todo), says: () => listName(listOf(x)),
      of: () => store.writable.map((y) => ({ name: beside(listName(y), y.accountId !== null && store.writable.filter((z) => listName(z) === listName(y)).length > 1 && account(String(y.accountId)).name), on: y.id === x.real.listId, does: () => void put(x, { listId: y.id }) })),
    }] : []),
  ], () => (folds ??= new Folds(root(), fit)));
  let folds: Folds | null = null;
  const about = h('p.about-it');
  const whens_ = h('div.whens', { 'data-parts': '' }, h('p', null, word), no || bare ? null : seg.el, extras.row, about);
  const tell = () => {
    if (document.activeElement !== title && typed() !== x.title) title.replaceChildren(h('span', null, x.title));
    const day_ = x.day === null ? '' : x.day > -7 && x.day < 7 ? dayName(x.day) : fullDate(x.day);
    word.textContent = !day_ ? t('look.todo.some') : x.min === undefined ? day_ : timed(day_, x.real.minutes ? span(x.min, x.min + x.real.minutes) : clock(x.min));
    seg.go(days.findIndex((w) => w[1] === x.day));
    extras.renew();
    const says = [
      no ? t('tasks.detail.readOnly', { list: listName(l) }) : '',
      x.real.error ? t('tasks.detail.notSaved', { error: x.real.error }) : '',
      x.real.repeats ? (l?.kind === 'caldav' && x.day !== null ? t('tasks.detail.repeatsHint') : t('tasks.detail.repeats')) : '',
      service && x.min !== undefined && !x.real.inCalendar ? t('tasks.detail.timeStays', { service }) : '',
    ].filter(Boolean);
    about.replaceChildren(...says.map((s) => h('span', null, s)));
    about.hidden = !about.children.length;
    for (const b of high) b.classList.toggle('on', x.real.important), b.setAttribute('aria-pressed', String(x.real.important));
    marks(x);
    fit();
  };

  // Step by step
  const steps = h('div.steps');
  const more = h<HTMLInputElement>('input', { placeholder: t('look.todo.step'), spellcheck: false, autocomplete: 'off', 'aria-label': t('tasks.detail.addSubtask'), maxLength: max?.title ?? 4000, 'data-esc': '' });
  const lines = new Map<Id, HTMLElement>();
  let subs: Task[] = [];
  const step = (s: Task) => {
    const name = h('span', { contentEditable: no ? 'false' : 'plaintext-only', spellcheck: false, 'data-esc': '', 'data-kept': '', role: 'textbox', 'aria-label': t('tasks.detail.subtaskTitle') }, h('span', null, s.title));
    const el = h('div.step', { 'data-id': s.id }, h('button.tick', { type: 'button', role: 'checkbox', 'aria-label': s.title, html: TICK, onclick: () => ticks() }), name, h('small'), no ? null : h('button.icon', { type: 'button', title: t('tasks.detail.removeSubtask'), 'aria-label': t('tasks.detail.removeSubtask'), html: I.close, onclick: () => less(s) }));
    const is = () => (el.classList.toggle('done', !!s.done), el.firstElementChild!.setAttribute('aria-checked', String(!!s.done)), (el.querySelector('small')!.textContent = s.day === null ? '' : dated(s.day)));
    const ticks = async () => {
      if (no) return refused(x);
      s.done = !s.done;
      is();
      try {
        taskOf(await api.tasks.complete(s.real.id, s.done));
      } catch (e) {
        s.done = !s.done;
        is();
        toasts.error(errorMessage(e));
      }
    };
    name.addEventListener('keydown', (e) => composing(e) || (e.stopPropagation(), (e.key === 'Enter' || e.key === 'Escape') && (e.preventDefault(), name.blur())));
    name.addEventListener('blur', () => {
      const v = name.textContent!.trim();
      if (v && v !== s.title) void change(s, { title: v });
      name.replaceChildren(h('span', null, v || s.title));
    });
    is();
    return el;
  };
  const less = async (s: Task) => {
    const was = subs;
    (folds ??= new Folds(root(), fit)).change(() => ((subs = subs.filter((y) => y !== s)), fillSteps()));
    try {
      await api.tasks.remove(s.real.id);
      app.did('step', () => t('tasks.toast.deleted'), () => void api.tasks.restore(s.real.id).then(() => ((subs = was), fillSteps(), fit()), (e) => toasts.error(errorMessage(e))));
    } catch (e) {
      (subs = was), fillSteps(), fit();
      toasts.error(errorMessage(e));
    }
  };
  function fillSteps() {
    for (const s of subs) if (!lines.has(s.id)) lines.set(s.id, step(s));
    lay(steps, [...subs.map((s) => lines.get(s.id)!), ...(no ? [] : [more])]);
  }
  more.addEventListener('keydown', (e) => {
    if (composing(e)) return;
    e.stopPropagation();
    if (e.key === 'Escape') more.blur();
    if (e.key !== 'Enter' || !more.value.trim()) return;
    e.preventDefault();
    const says = more.value.trim();
    more.value = '';
    void api.tasks.create({ listId: x.real.listId, parentId: x.real.id, title: says }).then((made) => {
      const writes = document.activeElement === more;
      subs = [...subs, taskOf(made)];
      fillSteps();
      fit();
      // Whoever writes somewhere else by now goes on there.
      if (!writes) return;
      more.focus({ preventScroll: true });
      sight(more, 'near', false);
    }, (e) => ((more.value ||= says), toasts.error(errorMessage(e))));
  });
  const stepped = x.real.parentId === null && !!l?.subtasks;
  if (stepped) {
    fillSteps();
    void api.tasks.subtasks(x.real.id).then((all) => all.length && ((subs = all.map((y) => taskOf(y))), fillSteps(), fit()), () => {});
  }

  // What else there is to know
  const note = field('says', t('tasks.detail.notesPlaceholder'), () => fit());
  if (x.note) fill(note, x.note);
  if (no) note.contentEditable = 'false';
  const noted = () => {
    const s = note.innerText.replace(/\n$/, '').slice(0, max?.notes);
    if (s !== (x.real.notes ?? '')) void put(x, { notes: s });
  };
  note.addEventListener('keydown', (e) => composing(e) || (e.stopPropagation(), e.key === 'Escape' && (e.preventDefault(), note.blur())));
  note.addEventListener('blur', noted);
  note.setAttribute('data-esc', '');
  note.dataset.kept = '';

  const { source } = x.real;
  const by = x.who && x.who !== 'you' ? x.who : null;
  const wrote = source && h('div.wrote', null, h('small', null, t('tasks.detail.fromMessage')), h('button', { type: 'button', title: t('tasks.detail.openMessage'), onclick: () => void from(source.threadId, source.subject) }, by ? face(by, 28) : h('i', { html: I.letter }), h('span', null, h('b', null, source.subject || t('common.noSubject')), by ? h('small', null, people[by].name) : null)));
  const over = above(x);
  const inside = over && h('button.link.over-it', { type: 'button', onclick: () => show(taskOf(over)) }, h('i', { html: I.back }), h('span', null, t('tasks.detail.inTask', { task: over.title })));
  const high = l?.importance && !no ? [h('button.icon.star', { type: 'button', title: `${t('tasks.row.important')}  S`, 'aria-label': t('tasks.row.important'), html: I.star, onclick: () => void star(x) })] : [];
  const rid = no ? null : h('button.icon', { type: 'button', title: `${t('tasks.detail.delete')}  #`, 'aria-label': t('tasks.detail.delete'), html: I.trash, onclick: () => (tiny && small?.of === x && shuts(), remove(x)) });
  const foot = h('footer.when-made', null, x.real.completedAt !== null ? h('span', null, t('tasks.detail.completedAt', { when: messageDate(x.real.completedAt) })) : null, h('span', null, t('tasks.detail.createdAt', { when: messageDate(x.real.createdAt) })), x.real.url ? h('button.link', { type: 'button', onclick: () => void api.openUrl(x.real.url!) }, t('tasks.detail.openGoogle')) : null);
  tell();
  return { title, when: whens_, steps: stepped ? steps : null, note: bare ? null : note, wrote, inside, high, rid, foot, live: { of: x, el: root(), tell, leave: () => (named(), noted()) } };
}
/** To the conversation it was made from. If the letter is gone, one looks for others like it. */
async function from(thread: number | null, subject: string) {
  const l = thread === null ? null : await boxes.fetch(thread);
  l ? opens(l) : app.seek(subject);
}
let shuts = () => {};
function open(r: Row, way = 0) {
  const x = r.item as Task;
  live?.leave();
  shown = x;
  sheet.el.dataset.id = x.id;
  const d = details(x, false, () => sheet.inner);
  live = d.live;
  sheet.inner.classList.toggle('done', !!x.done);
  sheet.fill([d.inside, h('header.job-head', null, tick(x, 34), d.title), d.when, d.steps, d.note, d.wrote && h('div.origin', null, d.wrote), d.foot], [...d.high, ...(d.rid ? [d.rid] : [])], app.open.to ? way : 0);
  app.lay({ el: sheet.el, of: () => shown?.to || null, place: sheet.place, shut: () => (live === d.live && leave(), app.fold()) }, r);
  if (x.day !== null) time.show(Math.max(0, x.day));
  if (x.min !== undefined) time.see(x.min, x.min + 30);
}
/** Goes to one of them, wherever it is. */
export function show(x: Task) {
  app.go('todo');
  if (!passes(x)) Object.assign(sieve, { list: null, high: false, own: false }), chosen();
  if (x.done && !sieve.done) return void ((sieve.done = true), bygone().then(() => (chosen(), at_(x) && app.show(at_(x)!))));
  again();
  const r = at_(x);
  if (r) list.reveal(r), app.show(r);
}
/** In the calendar it is a small sheet beside it. */
export function card(x: Task, el: HTMLElement) {
  let c: Card | null = null;
  const box = h('div.note.job');
  const d = details(x, true, () => box, () => c?.fit());
  box.append(...[h('header', null, tick(x, 26), d.title, ...d.high, d.rid, app.at.phone ? closer() : null), d.when, d.steps, d.note, d.wrote].filter((y): y is HTMLElement => !!y));
  box.classList.toggle('done', !!x.done);
  small = d.live;
  c = new Card(el, box, app.at.phone ? grown(Math.min(widest(), 340)) : { w: 352, way: ['left', 'right'], align: 'start', pad: 0, r: 16 });
  shuts = () => c!.shut();
  const { onshut } = c;
  c.onshut = () => (d.live.leave(), small === d.live && (small = null), onshut());
}
jobs((x) => void check(x), card);
app.tasked((id) => void api.tasks.get(id).then((x) => show(taskOf(x)), (e) => toasts.error(errorMessage(e))));

// ---------- With the hand ----------

const [WIDE, HIGH] = [236, 42];
/** It is taken out of its row, and hangs on the pointer. In the list it goes to another day, or to another place in the
    order. Over the calendar it already lies where it will be, as long and as wide as it is there: one only lets go. */
export function carry(r: Row, x0: number, y0: number) {
  const x = r.item as Task;
  const b = list.box(r);
  const word = h('small');
  const el = h('div.lifted.job-lifted', null, h('i.tick', { html: TICK }), h('span', null, h('b', null, x.title), word));
  app.app.append(el);
  r.el.classList.add('lifts');
  list.busy = true;
  document.documentElement.classList.add('carries');
  const [px, py] = [new Spring(b.x + b.w / 2, [46, 0.9]), new Spring(b.y + b.h / 2, [46, 0.9])];
  const [pw, ph] = [new Spring(calm() ? WIDE : b.w, [34, 0.86]), new Spring(calm() ? HIGH : b.h, [34, 0.86])];
  const all = [px, py, pw, ph];
  // It hangs where one has taken hold of it, but never so that the pointer is outside of it.
  const off = clamp(b.x + 62 - x0, -WIDE / 2 + 26, 30) + WIDE / 2 - 62;
  const above = app.at.phone ? -50 : 0;
  const behind = list.rows[list.rows.indexOf(r) + 1] ?? null;
  let [hx, hy] = [x0, y0];
  let to: { day: number; min?: number } | null = null;
  /** Over which day of the week strip it is held, and since when. */
  let on: { day: number; since: number } | null = null;
  let over = false;
  const place = () => {
    el.style.width = `${pw.x.toFixed(1)}px`;
    el.style.height = `${ph.x.toFixed(1)}px`;
    el.style.transform = `translate3d(${(px.x - pw.x / 2).toFixed(2)}px,${(py.x - ph.x / 2).toFixed(2)}px,0) rotate(${(to ? 0 : clamp(px.v / 1100, -0.07, 0.07)).toFixed(4)}rad)`;
  };
  const tell = (n: typeof to) => {
    if (n?.day === to?.day && n?.min === to?.min) return;
    to = n;
    word.textContent = n ? (n.min === undefined ? dated(n.day) : time.slip('later') || !app.at.phone ? clock(n.min) : timed(dated(n.day), clock(n.min))) : '';
    const long = x.real.minutes ?? 30;
    time.book.haunt(n ? { id: 'later', day: n.day, from: n.min ?? 0, to: (n.min ?? 0) + long, allDay: n.min === undefined, title: x.title, who: ['you'], task: x, ghost: true } : null);
    app.wake();
  };
  /** Where it lies in the calendar, if one sees that. */
  const slot = () => {
    const f = to && time.slip('later')?.frame;
    const q = f && f.isConnected ? f.getBoundingClientRect() : null;
    return q && q.width > 30 && q.height > 12 && q.right > time.x && q.top > time.y ? q : null;
  };
  const step = (dt: number) => {
    if (over) return false;
    const q = slot();
    if (q) px.go(q.left + q.width / 2, [58, 0.92]), py.go(q.top + q.height / 2, [58, 0.92]), pw.go(q.width), ph.go(q.height);
    else {
      px.go(clamp(app.at.phone || on ? hx : hx + off, WIDE / 2 + 8, app.at.W - WIDE / 2 - 8), [46, 0.9]);
      // Over the days of the week it hangs below them, so that one sees them.
      py.go(hy + above + (on ? 44 : 0), [46, 0.9]);
      pw.go(WIDE), ph.go(HIGH);
    }
    el.classList.toggle('lands', !!q);
    all.forEach((s) => s.step(dt));
    place();
    // Whoever stays over a day sees it, and can go down to its hours.
    if (on && performance.now() - on.since > 380 && time.day !== on.day) time.show(on.day);
    // At its edges the list goes on.
    const by = hx < list.x + list.w && hx > list.x ? (hy < list.y + 34 ? hy - list.y - 34 : hy > list.y + list.view - 34 ? hy - list.y - list.view + 34 : 0) : 0;
    if (by) list.sy.jump(clamp(list.sy.x + clamp(by, -40, 40) * dt * 11, 0, list.max)), app.wake();
    return true;
  };
  const move = (mx: number, my: number) => {
    [hx, hy] = [mx, my];
    const day = time.dayAt(mx, my + above);
    if (day === null) on = null;
    else if (on?.day !== day) on = day < 0 ? null : { day, since: performance.now() };
    const u = day === null && mx > time.x && (app.at.phone ? my > time.y : true) ? time.under(mx, my + above, true) : null;
    // Above the hours lies what lasts all day.
    if (day !== null) tell(day < 0 ? null : { day });
    else if (u) tell(u.day < 0 ? null : { day: u.day, min: time.month || u.min < 0 ? undefined : clamp(Math.round((u.min - 12) / 15) * 15, 0, 1425) });
    else tell(null);
    // In the list the others make room for it. Whoever is somewhere else with it leaves its own place empty.
    if (!to && mx > list.x && mx < list.x + list.w && my > list.y - 20) list.sets(r, Math.max(1, list.gap(my, r)));
    else list.sets(r, behind ? list.rows.indexOf(behind) : list.rows.length);
  };
  place();
  run(step);
  const down = (home: boolean) => {
    document.documentElement.classList.remove('carries');
    setTimeout(() => ((list.busy = false), list.point()));
    const ends = () => (el.remove(), r.el.classList.remove('lifts'));
    over = true;
    if (calm()) return ends();
    if (!home) {
      // It is there already. What one had in the hand becomes what lies there.
      r.el.classList.remove('lifts');
      return void (el.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 160, easing: 'ease-out', fill: 'forwards' }).onfinish = ends);
    }
    el.classList.remove('lands');
    const lies = list.box(r);
    for (const [s, v] of [[px, lies.x + lies.w / 2], [py, lies.y + lies.h / 2], [pw, lies.w], [ph, lies.h]] as const) s.go(v, [34, 1]);
    run((dt) => {
      all.forEach((s) => s.step(dt));
      place();
      if (!all.every((s) => s.still(1.5))) return true;
      ends();
      return false;
    });
  };
  /** To which day the row belongs where it lies now. */
  const lies = () => {
    for (let i = list.rows.indexOf(r) - 1; i > 0; i--) if (list.rows[i].kind === 'label' && !list.rows[i].gone) return +list.rows[i].key.slice(1);
    return NaN;
  };
  return {
    move,
    end: () => {
      if (to) {
        const w = to;
        const [d, m] = [x.day, x.min];
        time.book.haunt(null);
        time.lay(x.id);
        down(false);
        void put(x, w.min === undefined ? { dueDate: day(w.day) } : { dueAt: moment(w.day, w.min), minutes: x.real.minutes });
        return app.did('moved', () => t('look.done.todo', { when: w.min === undefined ? onDay(w.day) : when(w.day, w.min) }), () => void put(x, d === null ? { dueDate: null } : m === undefined ? { dueDate: day(d) } : { dueAt: moment(d, m), minutes: x.real.minutes }));
      }
      down(true);
      if (own()) {
        const rest = list.rows.slice(list.rows.indexOf(r) + 1).find((y) => y.kind === 'task' && !y.gone);
        const y = rest?.item as Task | undefined;
        return void before(x, y && !y.done ? y : null);
      }
      const g = lies();
      if (Number.isNaN(g) || g === group(x) || g > SOME || (g < 0 && x.day !== null && x.day < 0)) return again();
      const [d, m] = [x.day, x.min];
      const n = g === SOME ? null : Math.max(g, g < 0 ? -1 : 0);
      const at = (d: number | null, m?: number): Partial<TaskInput> => (d === null ? { dueDate: null } : m === undefined ? { dueDate: day(d) } : { dueAt: moment(d, m), minutes: x.real.minutes });
      void put(x, at(n, m));
      app.did('moved', () => (n === null ? t('look.todo.some') : t('look.done.todo', { when: onDay(n) })), () => void put(x, at(d, m)));
    },
    stop: () => (tell(null), down(true), again()),
  };
}
let hand: { id: number; x: number; y: number; r: Row; on: ReturnType<typeof carry> | null } | null = null;
list.el.addEventListener('pointerdown', (e) => {
  if (e.button || app.at.phone || e.pointerType === 'touch' || app.box() !== 'todo' || (e.target as Element).closest('.tick, input, button')) return;
  const r = list.find(e.clientY);
  if (r?.kind === 'task' && !(r.item as Task).done && !locked(r.item as Task)) hand = { id: e.pointerId, x: e.clientX, y: e.clientY, r, on: null };
});
addEventListener('pointermove', (e) => {
  if (!hand || e.pointerId !== hand.id) return;
  if (!hand.on) {
    if (Math.hypot(e.clientX - hand.x, e.clientY - hand.y) < 7) return;
    hand.on = carry(hand.r, hand.x, hand.y);
  }
  hand.on.move(e.clientX, e.clientY);
});
const lets = (yes: boolean) => (e: PointerEvent) => {
  if (!hand || e.pointerId !== hand.id) return;
  const { on } = hand;
  hand = null;
  if (on) yes ? on.end() : on.stop();
};
addEventListener('pointerup', lets(true));
addEventListener('pointercancel', lets(false));
addEventListener('keydown', (e) => {
  if (e.key !== 'Escape' || !hand?.on) return;
  e.stopPropagation();
  hand.on.stop();
  hand = null;
}, true);

// ---------- What the keys do here ----------

export function key_(e: KeyboardEvent, k: string): boolean {
  const x = list.cur && !list.cur.gone ? (list.cur.item as Task | undefined) : undefined;
  if (k === 'n') return begin(), true;
  if (!x || !x.real || (!list.flap.on.to && !app.open.to)) return false;
  if (k === ' ' || k === 'e') void check(x);
  else if (k === 's') void star(x);
  else if (k === '#' || k === 'Delete') remove(x);
  else return false;
  return true;
}
/** Up and down in the order of its list. */
export function nudge(by: 1 | -1): boolean {
  const x = list.cur?.item as Task | undefined;
  if (!x || !own() || locked(x) || x.done) return false;
  const all = list.rows.filter((r) => r.kind === 'task' && !r.gone && !(r.item as Task).done).map((r) => r.item as Task);
  const i = all.indexOf(x);
  if (i + by < 0 || i + by >= all.length) return true;
  void before(x, by < 0 ? all[i - 1] : all[i + 2] ?? null);
  return true;
}
/** It lies in front of this one now, or at the end. */
async function before(x: Task, y: Task | null) {
  const was = store.all;
  const rest = was.filter((z) => z.id !== x.real.id);
  const at = y ? rest.findIndex((z) => z.id === y.real.id) : rest.findLastIndex((z) => z.listId === x.real.listId) + 1;
  store.all = [...rest.slice(0, at), x.real, ...rest.slice(at)];
  again();
  try {
    await api.tasks.reorder(x.real.id, y?.real.id ?? null);
  } catch (e) {
    store.all = was;
    again();
    toasts.error(errorMessage(e));
  }
}

// ---------- What the search finds of it ----------

others.push((): Lead[] => [
  { id: 'new task', name: t('tasks.palette.newTask'), sub: t('look.todo'), look: () => h('span.face.what', { style: { '--s': '32px' }, html: I.plus }), key: 'G K  N', words: `${t('tasks.palette.kwNewTask')} new task to do add`, go: begin },
  ...store.lists.filter((l) => !l.isDefault).map((l): Lead => ({
    id: `list ${l.id}`, name: listName(l), sub: t('look.todo'), look: () => h('span.face.what', { style: { '--s': '32px' }, html: I.todo }), words: `${listName(l)} list tasks`,
    go: () => (app.go('todo'), app.shut(true), Object.assign(sieve, { list: l.id, high: false, own: false }), chosen()),
  })),
]);

/** Whatever changes them, here or elsewhere, is seen at once. */
export const follow = () => watch(() => {
  void [store.all, store.dated, store.lists];
  queueMicrotask(() => {
    if (sieve.done) void bygone().then(() => again());
    if (sieve.list !== null && store.lists.length && !store.listById.has(sieve.list)) (sieve.list = null), (sieve.own = false), chosen();
    else again();
    // The one that lies open isn't there any more.
    if (shown && live && !goes.has(shown) && !shown.done && gone.has(shown.id) && app.open.to && app.box() === 'todo') app.shut();
    live?.tell();
    small?.tell();
  });
});
