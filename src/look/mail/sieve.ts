// Only some of them. What doesn't fit leaves the list while one watches, the rest closes up, and beside the title it says
// what one is looking at.
import * as app from '../app';
import type { SortOrder } from '../../lib/api/types';
import { formatCount, type MessageKey } from '../../lib/i18n';
import { h, type Own } from '../kit/dom';
import { I } from '../kit/icons';
import { after, calm } from '../kit/clock';
import { Card, walk } from '../kit/card';
import { Seg } from '../kit/seg';
import { face } from '../kit/face';
import { brief, people, t, type Id, type Letter } from '../world';
import * as boxes from './boxes';
import { begin } from './pick';
import type { Sift } from './boxes';

const { sieve } = boxes;
const NAMES: Record<Sift, [MessageKey, Own]> = {
  unread: ['threadList.filterUnread', I.dot],
  humans: ['look.sieve.people', I.about],
  files: ['threadList.filterAttachments', I.clip],
  times: ['look.sieve.invites', I.days],
  starred: ['threadList.filterStarred', I.star],
};
const ORDER = Object.keys(NAMES) as Sift[];
const SORTS: [SortOrder, MessageKey][] = [['newest', 'look.sieve.newest'], ['oldest', 'look.sieve.oldest'], ['sender', 'look.sieve.name']];
const n = h('small');
export const button = h('button.pill.sieve', { type: 'button', title: `${t('threadList.filter')}  F`, 'aria-label': t('threadList.filter'), 'aria-haspopup': 'dialog', onclick: () => ask() }, h('i', { html: I.sieve }), h('span', null, t('threadList.filter')), n);
const chips = h('div.sieved');
app.head.insertBefore(button, app.write);
app.head.querySelector('.names')!.append(chips);

let tell = () => {};
/** Places without letters narrow down something else. */
const own = () => (app.isMail(app.box()) || app.box() === 'find' ? undefined : app.wheres.get(app.box()));
/** Everything that says what one has asked for. */
function say() {
  const asked = own()?.chosen?.();
  const some = asked ? asked.length : boxes.sifts();
  button.classList.toggle('on', some > 0);
  n.textContent = some ? String(some) : '';
  const want = new Map<string, [string, () => void]>(asked ? asked.map((x) => [x.id, [x.name, x.off]]) : [
    ...ORDER.filter((k) => sieve[k]).map((k) => [k, [t(NAMES[k][0]), () => (sieve[k] = false)]] as [string, [string, () => void]]),
    ...[...sieve.who].map((id) => [id, [brief(id), () => sieve.who.delete(id)]] as [string, [string, () => void]]),
    ...(app.mail() && sieve.sort !== 'newest' ? [['by', [t(SORTS.find(([by]) => by === sieve.sort)![1]), () => (sieve.sort = 'newest')]] as [string, [string, () => void]]] : []),
  ]);
  for (const el of [...chips.children] as HTMLElement[]) if (el !== seen && !want.has(el.dataset.id!)) el.remove();
  for (const [id, [name, off]] of want) {
    const there = ([...chips.children] as HTMLElement[]).find((x) => x.dataset.id === id);
    if (there) {
      // The same has another name by now: another order, a group that was renamed.
      const says = there.querySelector(':scope > span:not(.face)')!;
      if (says.textContent !== name) (says.textContent = name), there.setAttribute('aria-label', t('look.sieve.without', { name }));
      continue;
    }
    const sight = asked?.find((x) => x.id === id)?.look ?? (people[id] ? face(id, 18) : null);
    const el = h(`button.sieved-one${sight instanceof Element && sight.matches('.face') ? '.faced' : ''}`, { type: 'button', 'data-id': id, 'aria-label': t('look.sieve.without', { name }), onclick: () => (off(), apply()) }, sight, h('span', null, name), h('i', { html: I.close }));
    chips.append(el);
    if (!calm()) el.animate([{ transform: 'scale(.6)', opacity: 0 }, { transform: 'scale(1.05)', opacity: 1, offset: 0.6 }, { transform: 'none' }], { duration: 260, easing: 'ease-out' });
  }
  if (!asked && sieve.unread && app.mail() && app.box() !== 'find' && boxes.of(app.kind(app.mailbox())).some((l) => l.unread)) {
    if (!seen.isConnected && !calm()) seen.animate([{ opacity: 0, transform: 'scale(.8)' }, { opacity: 1, transform: 'none' }], { duration: 220, easing: 'cubic-bezier(.2,1.3,.4,1)' });
    chips.append(seen);
  } else seen.remove();
  tell();
}
/** Whoever looks at what is unread may be done with all of it. */
const seen = h('button.soft.all-read', { type: 'button', onclick: () => app.quiet() }, t('threadList.markAllRead'));
function apply() {
  app.again();
  say();
}
export const clear = () => (own()?.clear?.(), boxes.unsift(), apply());
/** Somewhere else something was chosen. */
export const chosen = () => apply();

/** While one looks for something one can also say whom it went to, how old it is and where it lies: that is written into the search. */
let narrow = (_: string) => {};
export const narrowed = (f: typeof narrow) => (narrow = f);
const SAYS: [string, MessageKey][] = [['from:', 'search.from'], ['to:', 'search.to'], ['subject:', 'search.subject'], ['newer_than:', 'search.date'], ['in:', 'sidebar.folders']];
let card: Card | null = null;
export function ask() {
  if (card) return card.shut();
  if (button.hidden || !app.mail()) return;
  // Beside a page there may be only the faces left of the list, and nothing that this could come out of: then the page goes.
  if (app.head.classList.contains('thin')) return app.shut(), after(calm() ? 60 : 260, () => app.head.classList.contains('thin') || ask());
  const asks = own()?.ask;
  if (asks) {
    const c = (card = asks(button));
    const { onshut } = c;
    c.onshut = () => ((card = null), onshut());
    return;
  }
  /** What there is to choose from, and whether that is all of it. Of a part one says no numbers. */
  const what = (): { letters: Letter[]; all: boolean } => (app.box() === 'find' ? { letters: app.list.rows.flatMap((r) => (r.letter && !r.gone ? [r.letter] : [])), all: false } : boxes.everything(app.kind(app.mailbox())));
  const rows = ORDER.map((k) => h('button.item.sift', { type: 'button', role: 'menuitemcheckbox', 'data-id': k, onclick: () => ((sieve[k] = !sieve[k]), apply()) }, h('i', { html: NAMES[k][1] }), h('span', null, t(NAMES[k][0])), h('small'), h('i.is', { html: I.tick })));
  const often = (letters: Letter[]) => {
    const n = new Map<Id, number>();
    for (const l of letters) if (!people[l.who].machine && l.who !== 'you') n.set(l.who, (n.get(l.who) ?? 0) + 1);
    for (const id of sieve.who) if (!n.has(id)) n.set(id, 0);
    return n;
  };
  const faces = (letters: Letter[]) => [...often(letters)].sort((a, b) => b[1] - a[1]).slice(0, 10).map(([id]) => h('button.sift-face', { type: 'button', 'aria-label': people[id].name, 'data-id': id, onclick: () => (sieve.who.has(id) ? sieve.who.delete(id) : sieve.who.add(id), apply()) }, face(id, 32), h('small', null, brief(id))));
  const sort = new Seg(SORTS.map(([, name]) => t(name)), (i) => ((sieve.sort = SORTS[i][0]), apply()), SORTS.findIndex(([by]) => by === sieve.sort));
  const off = h('button.item.all', { type: 'button', onclick: () => (clear(), card?.shut()) }, h('i', { html: I.close }), h('span', null, t('look.sieve.all')));
  const several = h('button.item.all', { type: 'button', 'data-id': 'several', onclick: () => (card?.shut(), begin()) }, h('i', { html: I.picks }), h('span', null, t('look.pick.several')));
  tell = () => {
    const { letters, all } = what();
    // Whoever writes often: from the beginning, or as soon as it is known.
    if (!whos.children.length) {
      const who = faces(letters);
      if (who.length > 1) whos.append(...who);
      above.hidden = whos.hidden = who.length < 2;
    }
    for (const r of rows) {
      const k = r.dataset.id as Sift;
      const some = letters.filter((l) => boxes.is(k, l) && boxes.passes(l, k)).length;
      r.classList.toggle('on', sieve[k]);
      r.classList.toggle('none', all && !some && !sieve[k]);
      r.setAttribute('aria-checked', String(sieve[k]));
      r.querySelector('small')!.textContent = all && some ? formatCount(some) : '';
    }
    for (const f of [...whos.children] as HTMLElement[]) f.classList.toggle('on', sieve.who.has(f.dataset.id!)), f.setAttribute('aria-pressed', String(sieve.who.has(f.dataset.id!)));
    whos.classList.toggle('some', sieve.who.size > 0);
    off.classList.toggle('none', !boxes.sifts());
    card?.fit();
  };
  const whos = h('div.sift-faces');
  const above = h('div.item-line');
  const says = app.box() === 'find' ? [h('div.item-line'), h('div.extras.sift-says', null, SAYS.map(([v, name]) => h('button.extra', { type: 'button', onclick: () => (card?.shut(), narrow(v)) }, h('span', null, t(name)))))] : [];
  const content = h('div.menu.sifts', null, h('div.items', null, rows), above, whos, ...says, ...(app.box() === 'later' ? [] : [h('div.item-line'), h('div.sift-sort', null, sort.el)]), off, h('div.item-line'), several);
  tell();
  card = new Card(button, content, { w: says.length ? 312 : 264, align: 'end', way: ['down'], r: 16 });
  card.onshut = () => ((card = null), (tell = () => {}));
  const keys = walk(() => [...rows, ...(boxes.sifts() ? [off] : []), several]);
  card.onkey = (e) => {
    if (keys(e)) return true;
    if (e.key === 'Enter') card?.shut();
    return e.key === 'Enter';
  };
}
app.onquiet.push(() => apply());
app.oncount.push(() => say());
// Somewhere else one sees everything again.
app.onplaces.push((p) => {
  if (p === 'calendar') return;
  button.hidden = p !== 'find' && !app.isMail(p) && !app.wheres.get(p)?.ask;
  say();
});
