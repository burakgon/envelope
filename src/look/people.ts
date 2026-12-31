// People. One line finds somebody, or adds them. Between you and somebody there are letters, appointments and files: all
// of it lies on their sheet, and whatever one writes down there about them is kept on their card.
import * as app from './app';
import { api } from '../lib/api';
import type { ContactBook, ContactGroup, ContactInput, ContactSummary, LabeledValue } from '../lib/api/types';
import { formatCount, intlLocale, type MessageKey } from '../lib/i18n';
import { bookName, fieldLabel, fold, groupsEditable, newGroupTitle } from '../lib/stores/contacts.svelte';
import { compose } from '../lib/stores/compose.svelte';
import { blockSender, isBlocked, unblock } from '../lib/stores/rules.svelte';
import { tasks } from '../lib/stores/tasks.svelte';
import { errorMessage, toasts } from '../lib/stores/toasts.svelte';
import { vips } from '../lib/stores/vips.svelte';
import { composing, dateFormat } from '../lib/utils/format';
import { draw, h, lay, type Own } from './kit/dom';
import { after, calm } from './kit/clock';
import { Card, grown, menu, widest, type Item } from './kit/card';
import { Extras, type Extra } from './kit/extras';
import { face, unlike } from './kit/face';
import { Folds } from './kit/folds';
import { I } from './kit/icons';
import { Sheet } from './kit/sheet';
import { sign } from './kit/lens';
import { drawn, square } from './kit/signs';
import { NOW, account, beside, brief, clock, dated, listed, people, person, t, type Id, type Letter, type Person } from './world';
import * as boxes from './mail/boxes';
import { keep } from './mail/bridge';
import { answers } from './mail/desks';
import { pieceOf, pieces } from './mail/files';
import { others, type Lead } from './mail/leads';
import { List, Row, flat } from './mail/list';
import { chosen } from './mail/sieve';
import { end, field, fill } from './mail/text';
import { born } from './mail/tongue';
import { watch } from './real/borrow.svelte';
import * as real from './real/people';
import { taskOf } from './real/tasks';
import { set } from './set';
import { calendarFor, type Note } from './time/book';
import { does, letter as opens, see } from './time/note';
import { ask as asksBusy, suits } from './time/others';

const { list, time } = app;
const { store } = real;
const fails = (e: unknown) => toasts.error(errorMessage(e));

// ---------- Who is here ----------

/** Only those that matter most, only one address book, or only one group. */
const sieve = { vip: false, book: null as number | null, group: null as number | null };
/** What one is looking for, and whom the engine knows by it: a number, another address. */
let q = '';
let found = new Set<number>();
/** Whom one writes with the most. */
let often: Id[] = [];
/** Somebody one has come to look at who isn't written down anywhere. */
let guest: Id | null = null;
/** Who has more than one card in the same address book. */
let twice: ContactSummary[][] = [];

const group = () => (sieve.group === null ? null : store.groups.find((g) => g.id === sieve.group) ?? null);
const words = new Intl.Collator(intlLocale(), { sensitivity: 'base', numeric: true });
const byName = (a: Id, b: Id) => words.compare(people[a].name, people[b].name) || (a < b ? -1 : 1);
const memberId = (m: ContactGroup['members'][number]): Id | null =>
  (m.contactId !== null ? real.ofCard(m.contactId) : m.email ? person({ name: m.name === m.email ? null : m.name, email: m.email }) : null) ?? null;
/** Through one account one sees whoever is in its address books, and whom one knows from there. */
const passes = (id: Id) => {
  if (!app.lens) return true;
  const cards = real.cardsOf(id);
  return cards.length ? cards.some((c) => String(real.bookOf(c)?.accountId) === app.lens) : people[id].by === app.lens;
};
const everybody = (): Id[] => {
  const known = real.known();
  if (sieve.book !== null) return known.filter((id) => real.cardsOf(id).some((c) => c.bookId === sieve.book));
  const more = [...real.important(), ...often, ...(guest ? [guest] : [])].filter((id) => id !== 'you' && !(people[id].machine && !people[id].vip));
  return [...new Set([...known, ...more])];
};
/** By any word of the name, by an address, a company or a number. */
function fits(id: Id): boolean {
  const p = people[id];
  if (real.cardsOf(id).some((c) => found.has(c.id))) return true;
  const said = `${flat(p.name)} ${flat(p.role ?? '')}`.split(/[\s,.()/-]+/);
  const mail = p.mail.toLowerCase();
  return flat(q).split(/\s+/).every((w) => said.some((s) => s.startsWith(w)) || mail.startsWith(w) || mail.split(/[@.]/).some((s) => s.startsWith(w)));
}
/** Those one sees, in the order of their names. In a group, while one types, it is those who could still come into it. */
function seen(): Id[] {
  const g = group();
  if (g) {
    const inside = new Set(g.members.map(memberId).filter((x): x is Id => !!x));
    return q ? everybody().filter((id) => !inside.has(id) && fits(id)).sort(nearest) : [...inside].sort(byName);
  }
  const all = everybody().filter((id) => passes(id) && (!sieve.vip || people[id].vip));
  return q ? all.filter(fits).sort(nearest) : all.sort(byName);
}
/** Whoever is called like that comes before whoever only works there. */
const nearest = (a: Id, b: Id) => {
  const s = flat(q).split(/\s+/)[0] ?? '';
  const at = (id: Id) => (flat(people[id].name).startsWith(s) ? 0 : flat(people[id].name).split(/\s+/).some((w) => w.startsWith(s)) ? 1 : 2);
  return at(a) - at(b) || byName(a, b);
};

// ---------- What there is between you ----------

const meets = (e: Note) => !e.ghost && !e.rest && !e.task && !e.no;
const later = (e: Note, d: number) => d > 0 || e.allDay || e.to > NOW;
/** When one meets each of them next, as far as one knows the days. */
function soon(): Map<Id, Note> {
  const out = new Map<Id, Note>();
  for (let d = 0; d < 31 && time.book.knows(d); d++) for (const e of time.book.day(d).all) if (meets(e) && later(e, d)) for (const id of e.who) if (!out.has(id)) out.set(id, e);
  return out;
}
/** What lies between you and somebody in the next weeks. Of what comes again and again it is the next one. */
function coming(p: Person, most = 3): Note[] {
  const mail = p.mail.toLowerCase();
  const out: Note[] = [];
  for (let d = 0; d < 62 && out.length < most && time.book.knows(d); d++)
    for (const e of time.book.day(d).all) if (meets(e) && later(e, d) && (e.who.includes(p.id) || (!!mail && e.who.includes(mail))) && !out.some((x) => x.title === e.title) && out.length < most) out.push(e);
  return out;
}
const at_ = (e: Note) => (e.allDay ? dated(e.day) : `${dated(e.day)} ${clock(e.from)}`);
/** The last word there was, out of what is here anyway. */
function wrote(): Map<Id, Letter> {
  const out = new Map<Id, Letter>();
  for (const l of boxes.seen(() => true)) for (const id of [l.who, ...(l.also ?? [])]) if (!out.has(id) || out.get(id)!.row.lastDate < l.row.lastDate) out.set(id, l);
  return out;
}

// ---------- The rows ----------

const line = h<HTMLInputElement>('input', { spellcheck: false, autocomplete: 'off', 'data-esc': '' });
const adds = h('button.extra.into', { type: 'button', hidden: true, onpointerdown: (e: Event) => e.preventDefault(), onclick: () => void add() });
const top = new Row('free', 'find', undefined, '', [], h('label.add.finds', null, h('i', { html: I.search }), line, adds), 48);
const none = h('p.nobody');
const nobody = new Row('free', 'nobody', undefined, '', [], none, 44);

/** What there is to say about a group: one writes to everybody in it at once. */
const all = h('button.soft', { type: 'button', onclick: () => group() && store.writeTo(group()!) }, h('i', { html: I.pen }), t('groups.write'));
const fixed = h('small');
const other = h<HTMLButtonElement>('button.icon', { type: 'button', title: t('common.more'), 'aria-label': t('common.more'), html: I.more, onclick: () => group() && groupMenu(other, group()!, true) });
const together = new Row('free', 'group', undefined, '', [], h('div.on-group', null, all, other, fixed), 46);

/** Somebody has more than one card. It says so once, and can be put away. */
const says = h('span');
const merges = h('button.soft', { type: 'button', onclick: () => tidy(merges) }, `${t('duplicates.merge')}…`);
const doubles = new Row('free', 'twice', undefined, '', [], h('div.is-twice', null, h('i', { html: I.humans }), says, merges, h('button.icon', { type: 'button', title: t('look.who.leave'), 'aria-label': t('look.who.leave'), html: I.close, onclick: () => (left(twiceKey()), again()) })), 46);
const LEFT = 'envelope.look.twice';
const twiceKey = () => twice.map((g) => g.map((c) => c.id).sort((a, b) => a - b).join('+')).sort().join(' ');
const left = (s: string) => { try { localStorage.setItem(LEFT, s); } catch { /* it is asked again next time */ } };
const isLeft = () => { try { return localStorage.getItem(LEFT) === twiceKey(); } catch { return false; } };

const told = new WeakMap<Row, string>();
function row(id: Id, next: Map<Id, Note>, last: Map<Id, Letter>): Row {
  const p = people[id];
  const e = next.get(id);
  const g = group();
  const goes = !!g && !!q;
  const at = h('span.at-in', null,
    ...(goes ? [h('i.has', { html: I.plus }), t('onboarding.foundAdd')] : e ? [h('i.has', { html: I.days, title: e.title }), at_(e)] : []),
    ...(g && !q && !g.readOnly ? [h('button.icon.takes-out', { type: 'button', title: t('groups.remove'), 'aria-label': t('groups.removeName', { name: p.name }), html: I.close, onclick: (ev: Event) => (ev.stopPropagation(), leaves(id)) })] : []));
  const look = { who: p.name, sub: p.role || (p.name === p.mail ? '' : p.mail), pre: last.get(id)?.subject ?? '', at };
  const sig = [look.who, look.sub, look.pre, at.innerHTML].join('\n');
  // A new picture is a new face.
  const r = List.same(`p ${id} ${p.photo?.length ?? 0}`, () => {
    const r = new Row('person', `p ${id} ${p.photo?.length ?? 0}`, undefined, '', [], undefined, 48, { face: face(id, 32), ...look, to: p.by || undefined, item: p });
    told.set(r, sig);
    return r;
  });
  if (told.get(r) !== sig) told.set(r, sig), r.say(look);
  return r;
}
const label = (key: string, name: string) => List.same(`g ${key}`, () => new Row('label', `g ${key}`, undefined, name));
/** Under which letter somebody is looked for. "É" is an E, unless it is a letter of its own in one's language. */
const initial = (id: Id) => {
  const c = [...people[id].name.trim()][0]?.toLocaleUpperCase(intlLocale()) ?? '';
  if (!/\p{L}/u.test(c)) return '#';
  const bare = c.normalize('NFD')[0];
  return words.compare(c, bare) ? c : bare;
};
function rows(): Row[] {
  const out: Row[] = [top];
  top.gone = false;
  top.there.jump(1);
  const g = group();
  const some = seen();
  hint(some);
  if (g && !q) {
    all.toggleAttribute('disabled', !g.members.some((m) => m.email));
    fixed.textContent = (other.hidden = g.readOnly) ? t('groups.readOnly') : '';
    out.push(together);
  } else if (!q && twice.length && !sieve.vip && !isLeft()) {
    says.textContent = twice.length === 1 ? t('look.who.twice', { name: twice[0][0].name }) : t('look.who.twiceMany', { count: twice.length });
    out.push(doubles);
  }
  const [next, last] = [soon(), wrote()];
  const put = (ids: Id[]) => out.push(...ids.map((id) => row(id, next, last)));
  if (!some.length && (q || g)) {
    none.textContent = q ? t('contacts.noMatches', { query: q }) : t('groups.empty');
    out.push(nobody);
  }
  if (q || g || sieve.vip || (sieve.book !== null && some.length < 40)) return put(some), out;
  const first = sieve.book !== null ? [] : some.filter((id) => people[id].vip);
  const usual = sieve.book !== null ? [] : often.filter((id) => !first.includes(id) && some.includes(id)).slice(0, 8);
  if (first.length) out.push(label('vip', t('vip.settingsTitle'))), put(first);
  if (usual.length) out.push(label('often', t('look.who.often'))), put(usual);
  const rest = some.filter((id) => !first.includes(id) && !usual.includes(id));
  // So many that one looks for them by their letter.
  if (rest.length > 40) {
    let was = '';
    for (const id of rest) {
      const c = initial(id);
      if (c !== was) out.push(label(`a ${(was = c)}`, c));
      put([id]);
    }
  } else if (rest.length) (first.length || usual.length) && out.push(label('rest', t('look.who.rest'))), put(rest);
  return out;
}
const rowOf = (id: Id | null | undefined) => (id ? list.rows.find((r) => !r.gone && (r.item as Person | undefined)?.id === id && r.kind === 'person') : undefined);
export function again(keep = true) {
  if (app.box() === 'people') {
    list.turn(rows, keep);
    if (live && app.open.to && app.other?.el === sheet.el) {
      // Whoever has got another first address is still the same.
      const id = live.card() !== null ? real.ofCard(live.card()!) ?? live.id : live.id;
      const r = rowOf(id);
      if (r && r !== list.cur) list.take(r), after(calm() ? 0 : 240, () => list.cur === r && !r.gone && list.reveal(r));
    } else list.moves(null);
  }
  app.count();
}
app.wheres.set('people', {
  name: t('search.people'), rows, n: () => 0, many: () => seen().length,
  open: (r, way) => {
    const g = group();
    // While one looks for somebody for a group, pressing them brings them in.
    if (g && q && r.item) return void joins(g, (r.item as Person).id);
    if (r.item) open(r, way);
  },
  shut: () => (leave(), line.blur(), (line.value = q = ''), (guest = null)),
  bare: () => !q && !group() && !seen().length,
  ask: narrow, clear: () => Object.assign(sieve, { vip: false, book: null, group: null }),
  stays: () => ({ ...sieve }), returns: (part) => void Object.assign(sieve, part),
  chosen: () => {
    const [g, b] = [group(), store.books.find((x) => x.id === sieve.book)];
    return [
      ...(sieve.vip ? [{ id: 'vip', name: t('vip.settingsTitle'), off: () => (sieve.vip = false) }] : []),
      ...(b ? [{ id: `b${b.id}`, name: bookName(b), look: signOf(b, 13), off: () => (sieve.book = null) }] : []),
      ...(g ? [{ id: `g${g.id}`, name: g.name, off: () => (sieve.group = null) }] : []),
    ];
  },
});
const signOf = (b: ContactBook, size: number) => (b.accountId === null ? h('i.head-sign', { html: I.humans }) : sign(String(b.accountId), size));

// ---------- The line that finds and adds ----------

const MAIL = /[^\s<>,;"]+@[^\s<>,;"]+\.[^\s<>,;"]+/;
/** What has been typed as a name and an address: "Joe Miller joe@example.com" is somebody already. */
function typed() {
  const mail = q.match(MAIL)?.[0] ?? '';
  return { mail, name: q.replace(mail, '').replace(/[<>,;"]/g, ' ').replace(/\s+/g, ' ').trim() };
}
/** Whether there is somebody exactly like that. */
const there = () => {
  const { mail, name } = typed();
  return everybody().find((id) => (mail ? people[id].mail.toLowerCase() === mail.toLowerCase() : fold(people[id].name) === fold(name)));
};
function hint(some: Id[]) {
  const g = group();
  line.placeholder = g ? (g.readOnly ? t('groups.readOnly') : t('look.who.join', { name: g.name })) : t(app.at.phone ? 'look.who.short' : 'look.who.find');
  line.setAttribute('aria-label', line.placeholder);
  line.disabled = !!g?.readOnly;
  const { mail, name } = typed();
  // One adds whoever has a whole name or an address and isn't there yet. Into a group come addresses, too.
  const goes = q && !there() && (g ? !!mail : !!mail || /\s\S/.test(name) || !some.length);
  adds.hidden = !goes;
  if (goes) adds.replaceChildren(h('i', { html: I.plus }), h('span', null, t('look.who.add', { name: name || mail })));
  adds.title = 'Shift Enter';
}
let asked = 0;
line.addEventListener('input', () => {
  q = line.value.trim();
  const n = ++asked;
  if (!q) found = new Set();
  again();
  list.sy.go(0, [26, 1]);
  if (q.length < 2) return;
  api.contacts.list(q, null, 0, 300).then((p) => n === asked && ((found = new Set(p.items.map((c) => c.id))), again()), () => {});
});
line.addEventListener('keydown', (e) => {
  if (composing(e)) return;
  if (e.key === 'Escape' || e.key === 'Enter' || !(e.ctrlKey || e.metaKey)) e.stopPropagation();
  if (e.key === 'Escape') return line.value ? clears() : line.blur();
  if (e.key === 'ArrowDown') return e.preventDefault(), line.blur(), void list.move(1);
  if (e.key !== 'Enter' || !q) return;
  e.preventDefault();
  const first = list.rows.find((r) => r.kind === 'person' && !r.gone);
  if (first && !e.shiftKey && !(typed().mail && !there())) return line.blur(), app.show(first);
  void add();
});
const clears = () => ((line.value = q = ''), (found = new Set()), asked++, again());
/** Somebody new. In a group it is one more in there. */
async function add() {
  const g = group();
  const { mail, name } = typed();
  const had = there();
  if (g) return had ? joins(g, had) : mail ? joins(g, person({ name: name || null, email: mail })) : undefined;
  if (had) return clears(), void visit(had);
  if (!store.books.length) await store.loadBooks();
  const book = real.usual(app.lens, sieve.book);
  if (!book) return void toasts.error(t('contacts.noWritableBook'));
  clears();
  line.blur();
  await saves(real.blank(book.id, name || mail, mail));
}
/** Goes to somebody, from wherever one is. */
export async function visit(id: Id) {
  begins();
  const known = people[id];
  if (!known) return;
  if (app.box() !== 'people' || app.at.place === 'calendar') app.go('people');
  if (q) clears();
  if (!rowOf(id)) {
    Object.assign(sieve, { vip: false, book: null, group: null });
    guest = id;
    known.fresh = undefined;
    chosen();
  }
  const r = rowOf(id);
  if (r) app.show(r), list.reveal(r);
}
app.whoms((id) => void visit(id));
// ---------- Somebody new ----------

/** What one knows of them, line by line. Everything else has its place on their sheet. */
let asks: Card | null = null;
function begins_(from: HTMLElement) {
  if (asks) return asks.shut();
  // The address books may still be on their way.
  if (!store.books.length) return void store.loadBooks().then(() => (store.books.length ? app.box() === 'people' && begins_(from) : toasts.error(t('contacts.noWritableBook'))));
  let book = real.usual(app.lens, sieve.book);
  if (!book) return void toasts.error(t('contacts.noWritableBook'));
  const g = group();
  const words = (el: HTMLElement) => el.innerText.replace(/\s+/g, ' ').trim();
  const name = field('name', t('look.who.name'), () => tells());
  const input = (type: string, label: string) => h<HTMLInputElement>('input', { type, placeholder: label, 'aria-label': label, autocomplete: 'off', autocapitalize: 'off', spellcheck: false, oninput: () => tells() });
  const [mail, phone] = [input('email', t('contacts.email')), input('tel', t('contacts.phone'))];
  const looks = h('span.new-face');
  const has = h('small.has-them');
  /** Who has this address already. */
  const known = () => everybody().find((id) => mail.value.trim() && people[id].mail.toLowerCase() === mail.value.trim().toLowerCase());
  const into = h('button.extra', { type: 'button', hidden: store.writable.length < 2, title: t('contacts.addressBook'), onclick: () => menu(into, store.writable.map((b): Item => ({
    label: bookName(b), head: signOf(b, 14), on: b.id === book!.id, does: () => ((book = b), which()),
  })), { w: 220, align: 'start' }) });
  const which = () => into.replaceChildren(signOf(book!, 14), h('span', null, bookName(book!)));
  const wrong = (on: boolean) => mail.parentElement!.classList.toggle('wrong', on);
  let drawn_ = '';
  /** Their face is there as soon as they have a name, in the colour it is going to have. */
  function tells() {
    const [n, m] = [words(name), mail.value.trim()];
    wrong(false);
    const says = `${n} ${m.toLowerCase()}`;
    if (says === drawn_) return;
    const first = !drawn_.trim() !== !says.trim();
    drawn_ = says;
    const el = n || m ? (known() ? face(known()!, 40) : unlike(n || m, m || n, 40)) : h('span.face.what', { style: { '--s': '40px' }, html: I.about });
    looks.replaceChildren(el);
    if (first && !calm()) el.animate([{ scale: '.6', opacity: 0.3 }, { scale: '1.08', opacity: 1, offset: 0.6 }, { scale: '1' }], { duration: 260, easing: 'ease-out' });
    has.textContent = known() ? t('look.who.there', { name: people[known()!].name }) : '';
  }
  let stays: boolean | null = null;
  const leave = (yes: boolean) => () => {
    if (yes && !words(name) && !mail.value.trim()) return end(name);
    if (yes && mail.value.trim() && !MAIL.test(mail.value)) return wrong(true), mail.focus();
    stays = yes;
    card.shut();
  };
  const goes = (e: KeyboardEvent, on: () => void) => {
    if (composing(e) || e.key !== 'Enter') return;
    e.preventDefault();
    e.stopPropagation();
    on();
  };
  name.addEventListener('keydown', (e) => goes(e, () => (mail.value ? leave(true)() : mail.focus())));
  for (const el of [mail, phone]) el.addEventListener('keydown', (e) => goes(e, leave(true)));
  const content = h('div.framed', null,
    h('div.note.newcomer', null, h('header', null, looks, name), h('div.facts', null, h('div.fact', null, h('i', { html: I.at }), mail), h('div.fact', null, h('i', { html: I.phone }), phone)), has, h('div.extras', null, into)),
    h('div.two', null, h('button.soft', { type: 'button', onclick: leave(false) }, t('common.discard')), h('button.soft.push', { type: 'button', onclick: leave(true) }, h('i', { html: I.check }), h('span', null, t('look.who.keep')))));
  which();
  tells();
  const card: Card = new Card(from, content, app.at.phone ? grown(Math.min(widest(), 372), () => from) : { w: 308, way: ['down'], align: 'end', pad: 4, r: 16 });
  asks = card;
  end(name);
  card.onshut = () => {
    asks = null;
    // As long as nobody has said otherwise somebody comes of it, if anything was said about them.
    const [n, m, tel] = [words(name), mail.value.trim(), phone.value.trim()];
    if (!(stays ?? !card.escaped) || !(n || m)) return;
    void saves({ ...real.blank(book!.id, n || m, m), phones: tel ? [{ value: tel, label: 'mobile' }] : [] }, known(), g);
  };
}
/** Somebody comes into an address book, and one sees them there. */
async function saves(c: ContactInput, had?: Id, g?: ContactGroup | null) {
  if (had) return g ? joins(g, had) : void visit(had);
  try {
    const id = await api.contacts.save(c);
    await real.again();
    const who = real.ofCard(id);
    if (!who) return;
    if (g && !g.readOnly) return joins(g, who);
    app.did('person', () => t('look.who.there', { name: people[who].name }), () => {
      if (live?.id === who) app.shut();
      void api.contacts.remove(id).then(real.again, fails);
    });
    void visit(who);
  } catch (e) {
    fails(e);
  }
}
const newcomer = h('button.pill.newcomes', { type: 'button', hidden: true, title: `${t('contacts.newContact')}  N`, 'aria-label': t('contacts.newContact'), onclick: () => begins_(newcomer) }, h('i', { html: I.plus }), h('span', null, t('contacts.newContact')));
app.head.insertBefore(newcomer, app.write);
app.onplaces.push((p) => p !== 'calendar' && (newcomer.hidden = p !== 'people'));
/** On a phone the drop on the right is there for it. */
export const drop = { is: null as HTMLElement | null };
/** Somebody new, from wherever one is. */
export function begin() {
  begins();
  const far = app.box() !== 'people' || app.at.place === 'calendar' || app.open.to > 0;
  if (app.box() !== 'people' || app.at.place === 'calendar') app.go('people');
  if (app.open.to) app.shut();
  after(calm() || !far ? 0 : 280, () => begins_(app.at.phone && drop.is ? drop.is : newcomer.getClientRects().length ? newcomer : line));
}

// ---------- Groups ----------

/** One more in a group. */
async function joins(g: ContactGroup, id: Id) {
  const c = real.cardsOf(id).find((c) => c.bookId === g.bookId);
  const [cards, mails] = c ? [[c.id], []] : [[], [people[id].mail]];
  clears();
  line.focus({ preventScroll: true });
  try {
    await api.contacts.addToGroup(g.id, cards, mails);
    await store.loadGroups();
    app.did('group', (n) => t('groups.added', { count: n, name: g.name }), () => void api.contacts.removeFromGroup(g.id, cards, mails).then(() => store.loadGroups(), fails));
  } catch (e) {
    fails(e);
  }
}
function leaves(id: Id) {
  const g = group();
  const m = g?.members.find((x) => memberId(x) === id);
  if (m) void store.removeFromGroup(g!, m);
}
async function makes(b: ContactBook, name: string) {
  try {
    sieve.group = await api.contacts.createGroup(b.id, name.trim(), []);
    Object.assign(sieve, { book: null, vip: false });
    await store.loadGroups();
    chosen();
    line.focus({ preventScroll: true });
  } catch (e) {
    fails(e);
  }
}
/** `here`: writing to it is offered beside it already. */
function groupMenu(from: HTMLElement, g: ContactGroup, here = false) {
  menu(from, [
    ...(here ? [] : [{ label: t('groups.write'), icon: I.pen, does: () => store.writeTo(g) }]),
    ...(g.readOnly ? [] : [
      { label: t('groups.renameItem'), icon: I.pen, does: () => void store.renameGroup(g).then(chosen) },
      { label: t('groups.deleteItem'), icon: I.trash, line: true, does: () => void store.deleteGroup(g).then(() => (store.groups.some((x) => x.id === sieve.group) || (sieve.group = null), chosen())) },
    ]),
  ], { w: 220, align: here ? 'start' : 'end', way: ['down'] });
}

// ---------- Only some of them ----------

function narrow(from: HTMLElement): Card {
  const turn = () => (clears(), chosen());
  const n = (x: number) => (x ? formatCount(x) : '');
  const books = store.books.filter((b) => !app.lens || String(b.accountId) === app.lens);
  const ofGroup = (g: ContactGroup): Item => ({
    label: g.name, icon: g.readOnly ? I.lock : I.humans, hint: n(g.members.length), is: () => sieve.group === g.id,
    does: () => ((sieve.group = sieve.group === g.id ? null : g.id), sieve.group !== null && Object.assign(sieve, { book: null, vip: false }), turn()), more: () => groupMenu(from, g),
  });
  const items: Item[] = [
    { label: t('vip.settingsTitle'), icon: I.star, hint: n(everybody().filter((id) => people[id].vip && passes(id)).length), is: () => sieve.vip, does: () => ((sieve.vip = !sieve.vip), sieve.vip && (sieve.group = null), turn()) },
    ...books.flatMap((b): Item[] => {
      const some = store.groups.filter((g) => g.bookId === b.id);
      const can = groupsEditable(b);
      // One address book alone, without groups, has nothing one could choose.
      if (books.length < 2 && !some.length && !can) return [];
      return [
        { label: bookName(b), head: signOf(b, 12), ...(can ? { adds: { name: t('groups.newGroupItem').replace(/\s*(?:…|\.{3})$/, ''), title: newGroupTitle(b), icon: I.humans }, add: (name: string) => void makes(b, name) } : {}) },
        ...(books.length > 1 ? [{ label: t('look.who.everybody'), icon: I.humans, hint: n(store.items.filter((c) => c.bookId === b.id).length), is: () => sieve.book === b.id, does: () => ((sieve.book = sieve.book === b.id ? null : b.id), sieve.book !== null && (sieve.group = null), turn()) }] : []),
        ...some.map(ofGroup),
      ];
    }),
  ];
  return menu(from, items, { w: 272, align: 'end', way: ['down'], r: 16 });
}

// ---------- Somebody is here twice ----------

function tidy(from: HTMLElement) {
  const groups = twice;
  const keeps = new Map(groups.map((g) => [g, 0]));
  const done = async (some: ContactSummary[][]) => {
    try {
      let count = 0;
      for (const g of some) {
        const kept = g[keeps.get(g) ?? 0];
        count += await api.contacts.merge([kept.id, ...g.filter((c) => c !== kept).map((c) => c.id)]);
      }
      card.shut();
      twice = twice.filter((g) => !some.includes(g));
      app.toast.say('merged', () => t('duplicates.merged', { count }), false, 2600);
      await real.again();
    } catch (e) {
      fails(e);
    }
  };
  const one = (g: ContactSummary[]) => {
    const rows: HTMLElement[] = g.map((c, i) => h('button.same-one', { type: 'button', role: 'radio', onclick: () => (keeps.set(g, i), tell()) },
      face(real.ofCard(c.id) ?? 'nobody', 30), h('span', null, h('b', null, c.name), h('small', null, [c.email, c.organization].filter(Boolean).join(', '))), h('i', { html: I.tick, title: t('duplicates.keep') })));
    const tell = () => rows.forEach((r, i) => (r.classList.toggle('on', keeps.get(g) === i), r.setAttribute('aria-checked', String(keeps.get(g) === i))));
    tell();
    return h('div.same-ones', { role: 'radiogroup' }, rows);
  };
  const content = h('div.note.question.tidies', null,
    h('b.asks-what', null, t('look.who.which')), h('p', null, t('look.who.merges')),
    h('div.all-same', null, groups.map(one)),
    h('div.two', null, h('button.soft', { type: 'button', onclick: () => card.shut() }, t('common.cancel')), h('button.soft.push', { type: 'button', onclick: () => void done(groups) }, t(groups.length > 1 ? 'duplicates.mergeAll' : 'duplicates.merge'))));
  const card: Card = new Card(from, content, { w: 336, way: ['down', 'left', 'up'], pad: 16, r: 22, align: 'start' });
}

// ---------- One of them ----------

type Kind = 'emails' | 'phones' | 'addresses' | 'urls';
/** What there can be several of, how it is called, and what one can do with it. */
const KINDS: Record<Kind, { icon: Own; name: MessageKey; hint: () => string; labels: string[]; kind?: MessageKey; does: [MessageKey, Own, (s: string, p: Person) => void] }> = {
  emails: { icon: I.at, name: 'contacts.email', hint: () => t('contacts.emailPlaceholder'), labels: ['work', 'home', 'other'], kind: 'contacts.emailKind', does: ['aiCompose.write', I.pen, (email, p) => compose.new({ to: [{ name: p.name === p.mail ? null : p.name, email }] })] },
  phones: { icon: I.phone, name: 'contacts.phone', hint: () => t('contacts.phonePlaceholder'), labels: ['mobile', 'work', 'home', 'other'], kind: 'contacts.phoneKind', does: ['contacts.call', I.phone, (s) => out(`tel:${s.replace(/[^\d+*#]/g, '')}`)] },
  addresses: { icon: I.place, name: 'contacts.address', hint: () => t('contacts.addressPlaceholder'), labels: ['home', 'work', 'other'], kind: 'contacts.addressKind', does: ['look.who.map', I.place, (s) => out(`https://www.openstreetmap.org/search?query=${encodeURIComponent(s.replace(/\n/g, ', '))}`)] },
  urls: { icon: I.link, name: 'contacts.website', hint: () => 'example.com', labels: [], does: ['common.open', I.link, (s) => out(/^\w+:/.test(s) ? s : `https://${s}`)] },
};
const ORDER = Object.keys(KINDS) as Kind[];
const out = (url: string) => void api.openUrl(url).catch(fails);
/** One line of those. It stays the same one, whatever is written in it. */
interface Slot { id: string; kind: Kind; value: string; label: string | null }
let nth = 0;

/** How one writes a birthday. */
const example = () => dateFormat({ day: 'numeric', month: 'long' }).format(new Date(2000, 2, 14));
/** How somebody's birthday reads, and how old they are. */
function birthday(s: string): { says: string; age: number | null; next: number } {
  const bare = s.startsWith('--');
  const d = new Date(bare ? `2000-${s.slice(2)}T00:00` : `${s}T00:00`);
  if (Number.isNaN(d.getTime())) return { says: s, age: null, next: 999 };
  const now = new Date();
  const over = now.getMonth() > d.getMonth() || (now.getMonth() === d.getMonth() && now.getDate() >= d.getDate());
  const at = new Date(now.getFullYear() + (over && !(now.getMonth() === d.getMonth() && now.getDate() === d.getDate()) ? 1 : 0), d.getMonth(), d.getDate());
  return {
    says: dateFormat({ day: 'numeric', month: 'long', ...(bare ? {} : { year: 'numeric' }) }).format(d),
    age: bare ? null : now.getFullYear() - d.getFullYear() - (over ? 0 : 1),
    next: Math.round((at.getTime() - new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime()) / 864e5),
  };
}

interface Live { id: Id; card: () => number | null; anew: () => Promise<void>; meets: () => void; star: () => void; remove: () => void; write: () => void }
const sheet = new Sheet('somebody', app.pane);
sheet.onclose = () => app.shut();
let live: Live | null = null;
/** What one is just writing there is kept. */
function leave() {
  if (sheet.el.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
  live = null;
}

function open(r: Row, way = 0) {
  const p = r.item as Person;
  leave();
  const all = real.cardsOf(p.id);
  /** Which of their cards one sees, and what is on it. */
  let n: number | null = all[0]?.id ?? null;
  let c: ContactInput | null = real.got(n) ?? null;
  const book = () => (c ? real.bookOf(c) : all[0] ? real.bookOf(all[0]) : real.usual(app.lens));
  const writes = () => !!book() && !book()!.readOnly;
  const now = (): ContactInput => c ?? real.blank(real.usual(app.lens)?.id ?? 0, p.name === p.mail ? '' : p.name, p.mail);
  const mails = () => [...new Set([p.mail, ...now().emails.map((e) => e.value)].map((s) => s.trim().toLowerCase()).filter(Boolean))];
  const folds: Folds = new Folds(sheet.inner);

  // ----- What is written down is kept at once -----

  let last: Promise<unknown> = Promise.resolve();
  function save(patch: Partial<ContactInput>, words = () => t('contacts.saved')) {
    const was = c && { ...c };
    const next = { ...now(), ...patch };
    if (!next.name.trim()) next.name = next.organization?.trim() || next.emails[0]?.value || p.mail;
    if (!next.name) return toasts.error(t('contacts.nameRequired'));
    if (!book()) return toasts.error(t('contacts.noWritableBook'));
    c = next;
    head();
    last = last.then(async () => {
      try {
        const id = await api.contacts.save({ ...next, id: n });
        n = id;
        if (c) c.id = id;
        await real.again();
        const mine = live === own;
        if (!was) {
          if (mine) await own.anew();
          app.did('person', () => t('look.who.there', { name: next.name }), () => void api.contacts.remove(id).then(real.again, fails).then(() => { live === own && app.shut(); }));
        } else app.did('person', words, () => void api.contacts.save({ ...was, id: n }).then((id) => ((n = id), real.again()), fails).then(() => void (live === own && own.anew())));
      } catch (e) {
        c = was;
        fails(e);
        if (live === own) folds.change(facts);
      }
    });
  }

  // ----- Who it is -----

  const one = (cls: string, hint: string, name: string) => {
    const f = field(cls, hint, () => {});
    f.setAttribute('aria-label', name);
    f.dataset.esc = f.dataset.kept = '';
    f.spellcheck = cls === 'says';
    f.addEventListener('keydown', (e) => {
      if (composing(e)) return;
      if (e.key === 'Escape' || !(e.ctrlKey || e.metaKey)) e.stopPropagation();
      if (e.key === 'Escape' || (e.key === 'Enter' && !(cls === 'says' && !(e.ctrlKey || e.metaKey)))) e.preventDefault(), f.blur();
    });
    return f;
  };
  const said = (f: HTMLElement) => f.innerText.replace(/ /g, ' ').trim();
  const looks = (f: HTMLElement, s: string) => document.activeElement !== f && said(f) !== s && fill(f, s);
  const name = one('name', t('look.who.name'), t('look.who.name'));
  const title = one('job-of', t('contacts.jobTitle'), t('contacts.jobTitle'));
  const firm = one('job-of', t('contacts.company'), t('contacts.company'));
  const job = h('p.job-is', null, title, firm);
  let jobs = false;
  name.addEventListener('blur', () => {
    const s = said(name).replace(/\s+/g, ' ');
    if (s && s !== now().name) save({ name: s, ...real.parts(s, now()) });
    else if (!s) fill(name, now().name);
  });
  for (const [f, k] of [[title, 'title'], [firm, 'organization']] as const) f.addEventListener('blur', () => {
    const s = said(f);
    if (s !== (now()[k] ?? '')) save({ [k]: s || null });
    // Nothing is said about that after all.
    after(160, () => jobs && !job.contains(document.activeElement) && !now().title && !now().organization && live === own && folds.change(() => ((jobs = false), head(), extras?.renew())));
  });
  const photo = h<HTMLInputElement>('input', { type: 'file', accept: 'image/*', hidden: true, onchange: () => {
    const f = photo.files?.[0];
    photo.value = '';
    if (f) void square(f).then((s) => save({ photo: s }), () => toasts.error(t('look.who.noPicture')));
  } });
  const looksLike = h<HTMLButtonElement>('button.their-face', { type: 'button', onclick: () => {
    if (!writes()) return;
    if (!now().photo) return photo.click();
    menu(looksLike, [{ label: t('contacts.changePhoto'), icon: I.picture, does: () => photo.click() }, { label: t('contacts.removePhoto'), icon: I.trash, does: () => save({ photo: null }) }], { w: 210 });
  } });
  let drawn_ = '';
  function head() {
    const x = now();
    const can = writes();
    for (const [f, s] of [[name, x.name || p.name], [title, x.title ?? ''], [firm, x.organization ?? '']] as const) looks(f, s), (f.contentEditable = can ? 'plaintext-only' : 'false');
    job.hidden = !jobs && !x.title && !x.organization;
    // What isn't said is only offered while one writes there.
    title.hidden = !jobs && !x.title && !can;
    firm.hidden = !jobs && !x.organization && !can;
    const sig = `${x.photo ?? p.photo ?? ''} ${x.name}`;
    if (sig === drawn_) return;
    drawn_ = sig;
    if (x.photo) p.photo = x.photo;
    else if (c) p.photo = undefined;
    looksLike.replaceChildren(face(p.id, 68), h('i.cam', { html: I.picture }));
    looksLike.disabled = !can;
    looksLike.title = can ? t('contacts.changePhoto') : '';
    looksLike.setAttribute('aria-label', t('contacts.changePhoto'));
  }

  // ----- What there is to know -----

  const holder = h('div.who-facts', { 'data-parts': '' });
  let extras: Extras | null = null;
  function facts() {
    const x = now();
    const can = writes();
    const most = (k: Kind) => (book()?.kind === 'ews' && (k === 'emails' || k === 'addresses') ? 3 : 24);
    const slots: Slot[] = ORDER.flatMap((k) => (k === 'urls' ? x.urls.map((value) => ({ value, label: null })) : x[k]).map((v) => ({ id: `${k}${nth++}`, kind: k, ...v })));
    const some: Extra[] = [];
    const keeps = (k: Kind) => {
      const mine = slots.filter((s) => s.kind === k && s.value);
      save(k === 'urls' ? { urls: mine.map((s) => s.value) } : { [k]: mine.map(({ value, label }): LabeledValue => ({ value, label })) });
    };
    const lineOf = (s: Slot) => {
      const k = KINDS[s.kind];
      const f = one(s.kind === 'addresses' ? 'says' : 'at', k.hint(), t(k.name));
      if (s.value) fill(f, s.value);
      if (!can) f.contentEditable = 'false';
      const kind: HTMLElement | null = !k.labels.length ? null : h(can ? 'button.is-kind' : 'small.is-kind', can ? { type: 'button', title: t(k.kind!), onclick: () => menu(kind!, [...new Set([...k.labels, ...(s.label ? [s.label] : [])])].map((l) => ({ label: fieldLabel(l), on: l === s.label, does: () => ((s.label = l), (kind!.textContent = fieldLabel(l)), s.value && keeps(s.kind)) })), { w: 168, align: 'end' }) } : null, fieldLabel(s.label));
      const goes = h('button.icon', { type: 'button', title: t(k.does[0]), 'aria-label': t(k.does[0]), html: k.does[1], onclick: () => s.value && k.does[2](s.value, p) });
      const el = h(`div.fact.fact-${s.kind === 'addresses' ? 'note' : 'at'}`, { 'data-lands': '', onclick: (e: Event) => can && !(e.target as Element).closest('button') && document.activeElement !== f && f.focus() }, h('i', { html: k.icon }), f, kind, goes);
      const bare = () => el.classList.toggle('bare', !s.value);
      bare();
      f.addEventListener('blur', () => {
        const v = said(f);
        const was = s.value;
        if (v === was) {
          if (!v) after(160, () => document.activeElement !== f && f.isConnected && !s.value && extras?.take(s.id));
          return;
        }
        s.value = v;
        bare();
        keeps(s.kind);
        if (!v) slots.splice(slots.indexOf(s), 1);
        folds.change(() => (arrange(), extras?.renew()));
      });
      return el;
    };
    const bornLine = () => {
      const f = one('at', example(), t('contacts.birthday'));
      const age = h('small.is-kind');
      const el = h('div.fact.fact-at', { 'data-lands': '', onclick: () => can && document.activeElement !== f && f.focus() }, h('i', { html: I.gift }), f, age);
      const tell = () => {
        const b = now().birthday ? birthday(now().birthday!) : null;
        fill(f, b?.says ?? '');
        age.textContent = !b ? '' : b.next < 31 ? beside(dated(b.next), b.age !== null && String(b.next ? b.age + 1 : b.age)) : b.age === null ? '' : String(b.age);
      };
      tell();
      if (!can) f.contentEditable = 'false';
      f.addEventListener('input', () => el.classList.remove('wrong'));
      f.addEventListener('blur', () => {
        const v = said(f);
        const was = now().birthday;
        const is = v ? born(v, intlLocale()) : null;
        if (v && !is) return void (el.classList.add('wrong'), (el.title = t('look.who.noDate', { when: example() })));
        el.title = '';
        if (v === (was ? birthday(was).says : '')) {
          if (!v) after(160, () => document.activeElement !== f && f.isConnected && !now().birthday && extras?.take('born'));
          return;
        }
        save({ birthday: is });
        tell();
        if (!is) extras?.take('born');
        time.book.stale();
      });
      return el;
    };
    const noteLine = () => {
      const f = one('says', t('look.who.noteHint'), t('contacts.notes'));
      if (now().notes) fill(f, now().notes!);
      if (!can) f.contentEditable = 'false';
      f.addEventListener('blur', () => {
        const v = said(f);
        if (v !== (now().notes ?? '')) save({ notes: v || null });
        if (!v) after(160, () => document.activeElement !== f && f.isConnected && !now().notes && extras?.take('note'));
      });
      return h('div.fact.fact-note', { 'data-lands': '', onclick: () => can && document.activeElement !== f && f.focus() }, h('i', { html: I.rows }), f);
    };
    const mine = () => (n === null ? [] : store.groupsOf(n));
    const here = () => store.groups.filter((g) => g.bookId === book()?.id);
    const plain = (icon: Own | HTMLElement, s: string) => h('div.fact.fact-said', null, icon instanceof HTMLElement ? icon : h('i', { html: icon }), h('span', null, s));
    const arrange = () => {
      some.length = 0;
      for (const k of ORDER) {
        const have = slots.filter((s) => s.kind === k);
        // One more can always be written down, once there is something in all the others.
        if (can && have.every((s) => s.value) && have.length < most(k)) {
          const s: Slot = { id: `${k}${nth++}`, kind: k, value: '', label: have.length ? KINDS[k].labels[1] ?? null : KINDS[k].labels[0] ?? null };
          slots.push(s);
          have.push(s);
        }
        for (const s of have) some.push({ id: s.id, icon: KINDS[k].icon, says: t(KINDS[k].name), has: () => !!s.value, line: () => lineOf(s) });
      }
      if (can || now().birthday) some.push({ id: 'born', icon: I.gift, says: t('contacts.birthday'), has: () => !!now().birthday, line: bornLine });
      if (can || now().notes) some.push({ id: 'note', icon: I.rows, says: t('look.who.note'), has: () => !!now().notes, line: noteLine });
      if (can) some.push({ id: 'job', icon: drawn('work'), says: t('look.who.job'), when: () => !jobs && !now().title && !now().organization, does: () => (folds.change(() => ((jobs = true), head(), extras!.renew())), title.focus({ preventScroll: true })) });
      const edits = groupsEditable(book());
      if (n !== null && (edits || mine().length)) some.push(edits ? {
        id: 'groups', icon: I.humans, says: () => (mine().length ? listed(mine().map((g) => g.name)) : t('look.who.group')), many: true,
        of: () => [
          ...here().map((g) => ({ name: g.name, on: mine().some((x) => x.id === g.id), does: () => void inOut(g) })),
          { name: t('groups.newGroupItem'), does: () => void store.newGroup(book()!.id).then(() => ((store.adding = null), extras?.close(), extras?.tell('groups'))) },
        ],
      } : { id: 'groups', icon: I.humans, says: '', has: () => true, fixed: true, line: () => plain(I.humans, listed(mine().map((g) => g.name))) });
      const cards = real.cardsOf(p.id);
      const icon = () => (book()?.accountId == null ? I.humans : drawn(account(String(book()!.accountId)).sign));
      // Whoever is in several address books has a card in each. Else one can put them into another one.
      if (cards.length > 1) some.push({ id: 'book', icon, says: () => (book() ? bookName(book()!) : ''), of: () => cards.map((x) => ({ name: bookName(real.bookOf(x)!), on: x.id === n, does: () => ((n = x.id), (c = real.got(n) ?? null), void own.anew()) })) });
      else if (n !== null && can && store.writable.length > 1) some.push({ id: 'book', icon, says: () => bookName(book()!), of: () => store.writable.map((b) => ({ name: bookName(b), on: b.id === book()?.id, does: () => b.id !== book()?.id && save({ bookId: b.id }) })) });
      else if (n !== null && !can && book()) some.push({ id: 'book', icon: I.lock, says: '', has: () => true, fixed: true, line: () => plain(I.lock, beside(t('contacts.inBook', { book: bookName(book()!) }), t('groups.readOnly'))) });
    };
    arrange();
    extras = new Extras(some, () => folds);
    lay(holder, [extras.facts, extras.row]);
  }
  async function inOut(g: ContactGroup) {
    const inside = g.members.some((m) => m.contactId === n);
    const id = [n!];
    await (inside ? api.contacts.removeFromGroup(g.id, id, []) : api.contacts.addToGroup(g.id, id)).then(() => store.loadGroups(), fails);
    extras?.tell('groups');
  }

  // ----- What there is between you -----

  const line_ = (icon: Own | HTMLElement, a: string, b: string, at: string, does: (el: HTMLElement) => void) =>
    h('button.line', { type: 'button', onclick: (e: Event) => does(e.currentTarget as HTMLElement) }, icon instanceof HTMLElement ? icon : h('i', { html: icon }), h('span', null, h('b', null, a), b ? h('small', null, b) : null), at ? h('small.at-in', null, at) : null);
  const part = () => h('section.part', { 'data-parts': '' });
  const [next, todo, letters, files] = [part(), part(), part(), part()];
  const heads = new Map<HTMLElement, HTMLElement>();
  const into = (el: HTMLElement, name: string, some: HTMLElement[]) => {
    if (!heads.has(el)) heads.set(el, h('small', null, name));
    lay(el, some.length ? [heads.get(el)!, ...some] : []);
  };
  // It is told again whenever the calendar has changed.
  const told = new Map<Id, [string, HTMLElement]>();
  const met = (id: Id) => told.get(id)?.[1] ?? null;
  const meets_ = () => {
    const some = coming(p).map((e) => {
      const as = [e.title, e.place, at_(e)].join('|');
      let el = told.get(e.id)?.[0] === as ? met(e.id)! : null;
      if (!el) (el = line_(I.days, e.title, e.place ?? '', at_(e), (x) => see(time.book.get(e.id) ?? e, x, () => met(e.id)))), (el.dataset.id = e.id);
      return [e.id, as, el] as const;
    });
    if (some.length === told.size && some.every(([id, as]) => told.get(id)?.[0] === as)) return false;
    told.clear();
    for (const [id, as, el] of some) told.set(id, [as, el]);
    return () => into(next, t('look.about.next'), some.map((x) => x[2]));
  };
  const tellMeets = () => {
    const f = meets_();
    if (f) folds.change(f);
  };
  /** What there is to do about one of their letters. Whoever it came from is there by their name or by their address. */
  const jobs_ = () => {
    const mine = new Set([...mails(), fold(now().name), fold(p.name)]);
    into(todo, t('look.todo'), tasks.all.filter((x) => !x.completedAt && x.source?.from && mine.has(fold(x.source.from))).slice(0, 4).map((x) => line_(I.todo, x.title, (x.notes ?? '').split('\n')[0], taskOf(x).day === null ? '' : dated(taskOf(x).day!), () => app.ontask(x.id))));
  };
  const lines = new Map<Id, HTMLElement>();
  const letters_ = (some: Letter[], total: number) => {
    const rows = some.slice(0, 6).map((l) => {
      let el = lines.get(l.id);
      if (!el) lines.set(l.id, (el = line_(l.mine ? I.reply : I.letter, l.subject, l.first, dated(l.day), () => opens(l))));
      return el;
    });
    into(letters, t('contacts.recentConversations'), [...rows, ...(total > rows.length && rows.length ? [h('button.link.all-of', { type: 'button', onclick: () => app.seek(mails()[0]) }, h('i', { html: I.search }), h('span', null, t('look.who.all', { count: total })))] : [])]);
  };
  async function between() {
    const mine = mails();
    if (!mine.length) return;
    const got = await boxes.between(mine).catch(() => null);
    if (!got || live !== own) return;
    folds.change(() => letters_(got.letters, got.total));
    const some = got.letters.filter((l) => l.row.hasAttachments).slice(0, 5);
    if (!some.length) return;
    const all = await Promise.all(some.map((l) => api.thread(l.row.threadId ?? l.row.id).catch(() => null)));
    if (live !== own) return;
    const seen = new Set<string>();
    const lies = all.flatMap((x) => x?.messages ?? []).sort((a, b) => b.date - a.date).flatMap((m) => m.attachments.filter((a) => !a.inline))
      .filter((a) => !seen.has(`${a.filename} ${a.size}`) && seen.add(`${a.filename} ${a.size}`)).slice(0, 6).map(pieceOf);
    if (lies.length) folds.change(() => into(files, t('look.who.files'), [pieces(lies)]));
  }

  // ----- All of it -----

  const vip = () => mails().some((m) => vips.has(m));
  const star = h('button.icon', { type: 'button', onclick: () => own.star() });
  const stars = () => {
    const on = (p.vip = vip());
    draw(star, on ? I.stars16 : I.star);
    star.title = `${t(on ? 'vip.remove' : 'vip.add')}  S`;
    star.setAttribute('aria-label', t(on ? 'vip.remove' : 'vip.add'));
    star.setAttribute('aria-pressed', String(on));
    star.classList.toggle('on', on);
  };
  const trash = h('button.icon', { type: 'button', title: `${t('contacts.deleteContact')}  #`, 'aria-label': t('contacts.deleteContact'), html: I.trash, onclick: () => own.remove() });
  const keeps = h('button.soft', { type: 'button', onclick: () => save({}) }, h('i', { html: I.plus }), t('look.who.keep'));
  const meet_ = h('button.soft', { type: 'button', onclick: () => void meet(p, meet_, met) }, h('i', { html: I.days }), t('look.who.meet'));
  const write = h('button.soft', { type: 'button', onclick: () => own.write() }, h('i', { html: I.pen }), t('aiCompose.write'));
  const block = h('button.link.away', { type: 'button', onclick: () => (isBlocked(p.mail) ? unblock(p.mail) : void blockSender({ name: p.name, email: p.mail }).then(blocks), blocks()) });
  const blocks = () => block.replaceChildren(h('i', { html: I.shieldline }), h('span', null, t(isBlocked(p.mail) ? 'message.unblockSender' : 'message.blockSender')));
  const buttons = () => {
    write.hidden = meet_.hidden = block.hidden = star.hidden = !mails().length;
    keeps.hidden = n !== null || !real.usual(app.lens);
    trash.hidden = n === null || !writes();
  };
  const own: Live = {
    id: p.id,
    card: () => n,
    anew: async () => {
      if (n !== null) {
        const was = n;
        const x = await real.card(n).catch((e) => (fails(e), null));
        if (!x || live !== own || n !== was) return;
        c = { ...x };
      } else c = null;
      folds.change(() => (head(), facts(), buttons(), stars(), jobs_()));
    },
    meets: tellMeets,
    star: () => void vips.setAll(p.name === p.mail ? '' : p.name, mails(), !vip()).then(stars),
    write: () => (group() || mails().length ? void answers.to([p.id]) : undefined),
    remove: () => {
      if (n === null || !writes() || !c) return;
      const was = { ...c };
      const inside = store.groupsOf(n);
      const id = n;
      const to = list.next(r, 1);
      to?.kind === 'person' && to !== r ? app.show(to, 1) : app.shut();
      void api.contacts.remove(id).then(real.again, fails);
      app.did('person', () => t('contacts.deleted', { name: was.name }), () => void api.contacts.save({ ...was, id: null }).then(async (id) => {
        for (const g of inside) if (!g.readOnly) await api.contacts.addToGroup(g.id, [id]);
        await real.again();
      }, fails));
    },
  };
  live = own;
  drawn_ = '';
  head();
  if (c || n === null) facts();
  buttons();
  stars();
  blocks();
  jobs_();
  const first = meets_();
  if (first) first();
  const here = boxes.seen((l) => l.who === p.id || !!l.also?.includes(p.id)).sort((a, b) => b.row.lastDate - a.row.lastDate);
  letters_(here, 0);
  sheet.fill([
    h('header.who-head', null, looksLike, photo, h('div', null, h('h1', null, name), job)),
    h('div.two', null, write, meet_, keeps),
    holder, next, todo, letters, files, block,
  ], [star, trash], app.open.to ? way : 0);
  app.lay({ el: sheet.el, of: () => p.by || null, place: sheet.place, shut: () => (live === own && leave(), app.fold()) }, r);
  // What isn't here yet unfolds as soon as it comes.
  if (!c && n !== null) void own.anew();
  void between();
  void time.book.sure(0, 61).then(() => live === own && tellMeets());
  time.point(coming(p, 1)[0] ?? null);
}
time.tells.push(() => {
  if (live && app.open.to && app.other?.el === sheet.el) live.meets();
  else if (app.box() === 'people' && !again_) again_ = after(120, () => ((again_ = 0), again()));
});
let again_: unknown = 0;

/** An hour with somebody: the next one in which you both have time, as far as one can see that. It lies there at once, and
 *  one only tells them about it if one says so. */
export async function meet(p: Person, el?: HTMLElement, home?: (id: Id) => HTMLElement | null) {
  const from = Math.ceil((NOW + 45) / 30) * 30;
  const g: Note = { id: 'meet', day: from > 1080 ? 1 : 0, from: from > 1080 ? 540 : from, to: (from > 1080 ? 540 : from) + set.long, title: listed([brief('you'), brief(p.id)]), who: [p.id] };
  await time.book.sure(0, 21);
  const by = p.by || app.lens;
  const cal = calendarFor(by || null);
  // Whoever lets one see when they have time is asked. One doesn't wait long for that.
  await new Promise<void>((done) => {
    if (cal) asksBusy({ ...g, cal }, done);
    setTimeout(done, cal ? 700 : 0);
  });
  const at = suits(g);
  if (!at) return;
  const made = keep({ ...g, day: at.day, from: at.from, to: at.from + set.long }, p.id, by || null);
  if (!made) return;
  if (el) see(made, el, () => home?.(made.id) ?? el);
  else time.point(made);
}

// ---------- What the keys do here ----------

export function key_(e: KeyboardEvent, k: string): boolean {
  if (k === 'n') return begin(), true;
  const r = list.cur && !list.cur.gone ? list.cur : null;
  const p = r?.kind === 'person' ? (r.item as Person) : undefined;
  if (!p || (!list.flap.on.to && !app.open.to)) return false;
  const here = live && app.open.to && live.id === p.id ? live : null;
  if (k === 's') here ? here.star() : void vips.setAll(p.name === p.mail ? '' : p.name, [p.mail], !vips.has(p.mail));
  else if (k === 'c') p.mail ? answers.write(p.id) : compose.new();
  else if ((k === '#' || k === 'Delete') && here) here.remove();
  else return false;
  return true;
}

// ---------- What the search finds of it ----------

others.push((): Lead[] => [
  { id: 'new contact', name: t('contacts.newContact'), sub: t('search.people'), look: () => h('span.face.what', { style: { '--s': '32px' }, html: I.plus }), key: 'G P  N', words: `${t('contacts.newContact')} ${t('palette.kw.contacts')} add somebody`, go: begin },
  ...store.groups.filter((g) => g.members.length).map((g): Lead => ({
    id: `group ${g.id}`, name: g.name, sub: t('groups.peopleCount', { count: g.members.length }), look: () => h('span.face.what', { style: { '--s': '32px' }, html: I.humans }), words: `${g.name} ${t('look.who.group')} group`,
    go: () => (begins(), app.go('people'), app.shut(true), Object.assign(sieve, { group: g.id, book: null, vip: false }), chosen()),
  })),
]);
does.born = (card) => void Promise.resolve(real.ofCard(card)).then(async (id) => id ?? (await store.init(), real.ofCard(card))).then((id) => { if (id) void visit(id); });

// ---------- What changes them ----------

let since = 0;
/** Whoever comes here sees who there is now. */
function begins() {
  void store.init();
  if (Date.now() - since < 60_000) return;
  since = Date.now();
  void api.suggestContacts('').then((all) => {
    often = all.map((s) => person({ name: s.name, email: s.email })).filter((id) => id !== 'you' && !people[id].machine);
    again();
  }, () => {});
  looks();
}
const looks = () => void api.contacts.duplicates().then((all) => ((twice = all), again()), () => {});
app.onplaces.push((p) => p === 'people' && begins());
let had: ContactSummary[] | null = null;
/** Whatever changes them, here or elsewhere, is seen at once. */
export const follow = () => watch(() => {
  void [store.books, store.groups, vips.list];
  const { items } = store;
  queueMicrotask(() => {
    if (sieve.group !== null && !group()) (sieve.group = null), chosen();
    if (sieve.book !== null && !store.books.some((b) => b.id === sieve.book)) (sieve.book = null), chosen();
    if (had && had !== items) looks();
    had = items;
    again();
  });
});
