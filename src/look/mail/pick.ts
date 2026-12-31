// Several at once. One presses on a face and it turns over; whoever goes on over the next ones without letting go takes
// them along, and below them the drops run together into one. What one then does happens to all of them, and Undo brings
// all of them back.
import { formatCount } from '../../lib/i18n';
import { chord, ctrl, mac } from '../../lib/utils/keys';
import * as app from '../app';
import { h, own, thumb, type Own } from '../kit/dom';
import { hears } from '../kit/ears';
import { I } from '../kit/icons';
import { after, calm } from '../kit/clock';
import type { Box } from '../kit/liquid';
import { t, type Letter } from '../world';
import * as boxes from './boxes';
import { ask, pull } from './later';
import { folders, labelled, labels } from './more';
import type { Row } from './list';

const { list } = app;
const CHECK = own('<svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="m3.500 8.400 3 3 6-6.700"/></svg>');
const all = new Set<Row>();
/** Everything there is in this place, not only what the list has come to so far. */
let whole = false;
/** One has said that one wants several of them. Until one has taken the first, and also when one has let go of all of them. */
let begun = false;
export const picked = () => [...list.rows].filter((r) => all.has(r) && !r.gone);
/** Whether a press on one of them takes it instead of opening it. */
export const picks = () => begun || picked().length > 0;
/** One takes several from now on, this one first. */
export function begin(r?: Row) {
  begun = true;
  if (r) turn(r, true), (last = r);
  tell();
}
export const written = () => picked().map((r) => r.letter!);
const words = h('button.how-many', { type: 'button', title: `${t('threadList.selectAll')}  ${chord('Ctrl A')}`, onclick: () => everything() });
const rest = h('button.how-many.rest', { type: 'button', hidden: true, onclick: () => (picked().length ? ((whole = true), tell()) : everything()) });
const act = (id: string, icon: Own, name: string, key: string, f: (el: HTMLElement) => void) => h('button.icon', { type: 'button', 'data-act': id, title: `${name}  ${key}`, 'aria-label': name, html: icon, onclick: (e: Event) => f(e.currentTarget as HTMLElement) });
const read = act('read', I.dot, t('threadList.markRead'), 'U', () => void unread());
const label = act('label', I.tagged, t('threadList.labelMenu'), 'L', (el) => label_(el));
const bar = h('div.pill.several', { role: 'toolbar' }, words, rest, act('archive', I.archive, t('threadList.archive'), 'E', () => archive()), act('later', I.later, t('look.later'), 'H', (el) => later(el)), act('move', I.shelf, t('threadList.move'), 'V', (el) => move(el)), label, read, act('trash', I.trash, t('common.delete'), '#', () => archive('trash')), act('close', I.close, t('threadList.clearSelection'), 'Esc', () => clear()));
const button = (id: string) => bar.querySelector<HTMLElement>(`[data-act="${id}"]`)!;
app.pane.append(bar);

function turn(r: Row, on: boolean) {
  if (all.has(r) === on || !r.letter) return;
  whole = false;
  on ? all.add(r) : all.delete(r);
  r.pick.go(on ? 1 : 0);
  r.el.classList.toggle('picked', on);
  r.el.setAttribute('aria-selected', String(on));
  const f = r.face!;
  const put = () => {
    on ? f.append(h('i.checked', { html: CHECK })) : f.querySelector('.checked')?.remove();
    f.classList.toggle('turned', on);
  };
  if (calm() || !r.here) put();
  else {
    f.animate([{ scale: '1 1' }, { scale: '0 1.06' }], { duration: 80, easing: 'ease-in' }).onfinish = () => {
      put();
      f.animate([{ scale: '0 1.06' }, { scale: '1.1 1', offset: 0.6 }, { scale: '1 1' }], { duration: 230, easing: 'ease-out' });
    };
  }
  tell();
}
const shown = () => app.kind(app.mailbox());
function tell() {
  const some = picked();
  const n = whole ? boxes.many(shown()) : some.length;
  const on = n > 0 || begun;
  if (on) {
    const s = t('threadList.selectedCount', { count: n });
    if (words.textContent !== s) {
      const up = n > parseInt(words.dataset.n || '0');
      words.textContent = s;
      words.dataset.n = String(n);
      if (bar.classList.contains('on') && !calm()) words.animate([{ transform: `translateY(${up ? 6 : -6}px)`, opacity: 0.2 }, { transform: 'none', opacity: 1 }], { duration: 190, easing: 'cubic-bezier(.2,.9,.25,1)' });
    }
    const wait = some.some((r) => r.letter!.unread);
    read.title = `${t(wait ? 'threadList.markRead' : 'message.markUnread')}  U`;
    // Labels are something of one account.
    label.hidden = whole || !n || !labelled(some[0].letter!) || some.some((r) => r.letter!.to !== some[0].letter!.to);
    button('later').hidden = whole;
    app.putter(button('archive'), some.map((r) => r.letter!));
    // The list has come only so far, and one has taken all of that.
    const more = !whole && app.isMail(app.box()) && some.length === letters().length ? boxes.many(shown()) : 0;
    rest.hidden = !!n && more <= some.length;
    rest.textContent = n ? t('look.pick.all', { count: formatCount(more) }) : t('threadList.selectAll');
    app.toast.shut();
  }
  bar.classList.toggle('on', on);
  bar.classList.toggle('none', !n);
  app.app.classList.toggle('picks', on);
  app.wake();
}
export function clear() {
  turning++;
  for (const r of [...all]) turn(r, false);
  all.clear();
  whole = begun = false;
  tell();
}
/** The same for each of them, one shortly after the other, and as one deed. */
function each(f: (r: Row) => void) {
  const rows = picked();
  clear();
  app.together(rows, f);
}
/** All of them, seen or not. */
async function wholly(to: 'archive' | 'trash' | 'spam' | 'inbox' | 'folder', s?: boxes.Shelf) {
  const b = shown();
  clear();
  const x = await boxes.wholly(b, to, s);
  app.renewed();
  if (!x) return;
  const say = { archive: 'look.done.archive', trash: 'look.done.trash', spam: 'look.done.spam', inbox: 'look.done.inbox' } as const;
  app.did('all', () => (to === 'folder' ? t('look.done.folder', { count: x.n, folder: s!.name }) : t(say[to], { count: x.n })), () => (x.back(), app.renewed()));
}
export function archive(to: 'archive' | 'inbox' | 'trash' | 'spam' = written().every((l) => app.puts(l) === 'inbox') ? 'inbox' : 'archive') {
  if (to === 'trash' && picked().every((r) => r.letter!.box === 'trash')) {
    const rows = picked();
    // For good, and however many there are: the folder itself is emptied.
    return void app.destroy(rows).then(() => rows.some((r) => r.gone) && clear());
  }
  if (whole) return void wholly(to);
  each((r) => app.archive(r, to));
}
export const later = (el: HTMLElement, align?: 'start' | 'end') => ask(el, picked()[0], (w) => each((r) => app.later(r, w)), align);
export const waits = () => picked().some((r) => r.letter!.unread);
export function put(s: boxes.Shelf) {
  const to = s.folder ? 'folder' : (s.key as 'inbox');
  if (whole) return void wholly(to, s.folder ? s : undefined);
  each((r) => app.archive(r, to, s.folder ? s : undefined));
}
export const move = (el: HTMLElement) => folders(el, put, written());
const label_ = (el: HTMLElement) => labels(el, written());
export async function unread() {
  const some: Letter[] = written();
  const wait = some.some((l) => l.unread);
  if (whole && wait) return clear(), app.quiet();
  for (const r of picked()) r.read(wait);
  app.count();
  clear();
}

// ---------- With the hand ----------

pull.group = (r) => {
  const some = picked();
  if (some.length < 2 || !some.includes(r)) return null;
  return { later: (w) => each((x) => app.later(x, w)), goes: (to) => (to === 'inbox' ? put({ key: 'inbox', name: '' }) : archive(to)) };
};

let from: Row | null = null;
let on = true;
let before = new Set<Row>();
let last: Row | null = null;
const letters = () => list.rows.filter((r) => r.letter && !r.gone);
/** Everything between the two, and the rest as it was. */
function range(a: Row, b: Row) {
  const rows = letters();
  const [i, j] = [rows.indexOf(a), rows.indexOf(b)].sort((x, y) => x - y);
  rows.forEach((r, n) => turn(r, n >= i && n <= j ? on : before.has(r)));
}
list.el.addEventListener('pointerdown', (e) => {
  if (app.at.phone || thumb(e)) return;
  const face = (e.target as Element).closest('.face');
  const r = list.find(e.clientY);
  if (e.button || !r?.letter || (!face && !begun && !(e.shiftKey || ctrl(e)))) return;
  e.stopImmediatePropagation();
  list.busy = true;
  if (e.shiftKey && last && !last.gone) {
    on = true;
    before = new Set(all);
    range(last, r);
  } else {
    on = !all.has(r);
    before = new Set(all);
    turn(r, on);
    from = r;
  }
  last = r;
  hears('pointerup', () => ((from = null), setTimeout(() => ((list.busy = false), list.point()))), true);
}, true);
addEventListener('pointermove', (e) => {
  if (!from) return;
  const y = Math.max(list.y + 2, Math.min(list.y + list.view - 2, e.clientY));
  // At the edge the list goes along.
  const by = e.clientY < list.y + 30 ? e.clientY - list.y - 30 : e.clientY > list.y + list.view - 30 ? e.clientY - list.y - list.view + 30 : 0;
  if (by) list.sy.jump(Math.max(0, Math.min(list.max, list.sy.x + by * 0.4)));
  const r = list.find(y);
  if (r?.letter) range(from, r);
});
/** With a finger: this one, or from this one on. */
export const tap = (r: Row) => (turn(r, !all.has(r)), (last = r));
export function paint(r: Row) {
  on = !all.has(r);
  before = new Set(all);
  turn(r, on);
  from = last = r;
  return { move: () => {}, end: () => void (from = null) };
}
/** With the keys: X takes the one one is at, and with Shift one goes on. */
export function key(e: KeyboardEvent): boolean {
  const k = mac && e.key === 'Backspace' ? 'delete' : e.key.toLowerCase();
  const r = list.cur && !list.cur.gone && list.flap.on.to ? list.cur : null;
  if (k === 'x' && r?.letter) return turn(r, !all.has(r)), (last = r), true;
  if (e.shiftKey && (k === 'j' || k === 'k' || k === 'arrowdown' || k === 'arrowup') && r?.letter) {
    turn(r, true);
    const n = list.move(k === 'j' || k === 'arrowdown' ? 1 : -1);
    if (n?.letter) turn(n, true), (last = n);
    return true;
  }
  if (k === 'escape' && picks()) return clear(), true;
  if (!picked().length) return false;
  if (k === 'e') archive();
  else if (k === '#' || k === 'delete') archive('trash');
  else if (k === '!') archive(written().every((l) => l.box === 'spam') ? 'inbox' : 'spam');
  else if (k === 'h') whole || later(button('later'));
  else if (k === 'v') move(button('move'));
  else if (k === 'l') label.hidden || label_(label);
  else if (k === 'u') void unread();
  else if (k === 's') each((x) => app.star(x));
  else if (k === 'm') each((x) => app.mute(x));
  else if (k === 't') each((x) => void app.todo(x));
  else return false;
  return true;
}
/** They are still turning over. Whoever lets go of all of them meanwhile means those as well. */
let turning = 0;
export const everything = () => {
  const rows = letters();
  const yes = rows.some((r) => !all.has(r));
  const one = ++turning;
  // One sees the first of them turn over one after the other.
  rows.forEach((r, i) => after(calm() ? 0 : i < 40 ? Math.min(260, i * 14) : 280, () => one === turning && turn(r, yes)));
};
app.onplaces.push(() => (all.size || begun) && clear());

/** What lies below them: those next to each other are one drop. */
app.drops.push(() => {
  const out: Box[][] = [];
  let run: Box[] | null = null;
  const top = list.sy.x;
  for (const r of list.rows) {
    const k = r.pick.x;
    if (k < 0.004 || r.there.x < 0.02 || r.y + r.full < top || r.y > top + list.view) {
      if (r.there.x > 0.02) run = null;
      continue;
    }
    const b = list.box(r);
    const high = b.h * k;
    const box = { x: b.x, y: b.y + (b.h - high) / 2, w: b.w, h: high, r: Math.min(11, high / 2) };
    if (!run) out.push((run = []));
    const was = run.at(-1);
    // What has settled is one piece.
    if (was && k > 0.985 && Math.abs(was.y + was.h - box.y) < 1.5) was.h = box.y + box.h - was.y;
    else run.push(box);
  }
  // Nothing of it goes over the edge of the list.
  const [lo, hi] = [list.y + 1, list.y + list.view - 3];
  for (const g of out) for (const b of g) {
    const y = Math.max(lo, b.y);
    b.h = Math.max(1, Math.min(hi, b.y + b.h) - y);
    b.y = y;
  }
  return out;
});
app.also.push(() => {
  bar.style.translate = `${(list.x + list.w / 2).toFixed(1)}px 0`;
});
