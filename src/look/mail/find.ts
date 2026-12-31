// One search for everything. The list closes up while one types, what was found is marked, and the calendar goes to the
// next time it is about. Whoever writes down what and when sees it lying in the calendar already, and Enter keeps it.
import { api } from '../../lib/api';
import { deleteSearch, forgetSearch, rememberSearch, renameSearch } from '../../lib/stores/searches.svelte';
import { tasks } from '../../lib/stores/tasks.svelte';
import { ui } from '../../lib/stores/ui.svelte';
import * as app from '../app';
import { draw, h, type Own } from '../kit/dom';
import { I } from '../kit/icons';
import { menu } from '../kit/card';
import { after, calm } from '../kit/clock';
import { face } from '../kit/face';
import type { Place } from '../side';
import type { Note } from '../time/book';
import { named } from '../time/hand';
import { net } from '../net';
import { NOW, brief, dated, dayOf as dayAt, people, span, t, timed, type Id, type Letter } from '../world';
import { asked } from './asked';
import * as boxes from './boxes';
import { keep } from './bridge';
import { about, completes, glyph, isAsking, leads, starts, type Lead } from './leads';
import { List, Row, flat } from './list';
import { dayOf, plan, type Plan } from './read';
import * as sieve from './sieve';
import { seeker, type Found } from './whom';

const { list, time } = app;
/** The words the engine knows for something about a letter (crates/envelope-core/src/search.rs). */
const KEYS = /^(?:from|to|cc|bcc|subject|filename|has|is|in|label|account|before|after|older_than|newer_than|larger|smaller|older|newer)$/;
/** Its words that may stand in a letter, and the ones that say something about it. */
function parts(q: string) {
  const words: string[] = [];
  const says: string[] = [];
  for (const m of q.matchAll(/(-?)(?:(\w+):)?(?:"([^"]*)"?|(\S+))/g)) {
    const [whole, not, key, quoted, bare] = m;
    // "in:" alone says nothing yet.
    if (bare?.endsWith(':') && KEYS.test(bare.slice(0, -1).toLowerCase())) continue;
    if (not || (key && KEYS.test(key.toLowerCase()))) says.push(whole);
    else if (whole !== 'OR') words.push(quoted === undefined ? whole : `${key ? `${key} ` : ''}${quoted}`);
  }
  return { words, says };
}
const pieces = (words: string[]) => [...new Set(words.flatMap((w) => (/\s/.test(w) ? [flat(w).trim()] : flat(w).split(/[^\p{L}\p{N}]+/u))).filter(Boolean))];
const called = (id: Id) => `${people[id].name} ${people[id].mail}`;
/** What a list shows of a letter, so that it can be compared. */
const shows = (l: Letter) => flat(`${[l.who, ...(l.also ?? [])].map(called).join(' ')} ${l.subject} ${l.first}`);

class Finder {
  readonly input = h<HTMLInputElement>('input', { placeholder: t('look.find.holder'), spellcheck: false, autocomplete: 'off', enterkeyhint: 'search', 'aria-label': t('common.search'), 'data-kept': '' });
  private clear = h('button.icon', { type: 'button', title: `${t('look.find.clear')}  Esc`, 'aria-label': t('look.find.clear'), html: I.close, onclick: () => (this.lately(), this.set(''), this.input.focus()) });
  private star = h('button.icon.keeps', { type: 'button', title: t('search.save'), 'aria-label': t('search.save'), html: I.star, onclick: () => this.keep() });
  readonly el = h('div.finder', null, this.input, this.star, this.clear);
  /** With whom one writes, what one keeps, and what one looked for in the last days. */
  private often = h('div.often');
  private looked = h('div.looked');
  private starts = h('div.starts', null, this.often, this.looked);
  private faces = new Row('free', 'faces', undefined, '', [], this.starts, 92);
  private more = new Row('add', 'add');
  private plan: Plan | null = null;
  private led: Row[] = [];
  private before: Place = 'inbox';
  /** What was open, or marked, before one came here. */
  private at: Letter | null = null;
  /** What one has typed, what of it is asked, and what was asked last. */
  private q = '';
  private meant = '';
  private put = '';
  private words: string[] = [];
  private found: Found[] = [];
  private ends = false;
  private soon = 0;
  /** One has gone to a row oneself. */
  private chosen = false;
  /** Enter came before the answer. */
  private eager = false;
  private readonly people = seeker(() => [], (f) => ((this.found = f), this.turn(true)), 6);
  /** Further down in a letter: where it says that. */
  private says = new Map<Id, string>();
  private sought = new Set<Id>();
  constructor() {
    app.head.insertBefore(this.el, app.write);
    this.input.addEventListener('input', () => this.look());
    this.input.addEventListener('keydown', (e) => {
      e.stopPropagation();
      if (e.isComposing) return;
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        const by = e.key === 'ArrowDown' ? 1 : -1;
        const was = list.cur;
        const r = list.move(by);
        this.chosen = true;
        if (r && r !== was && app.open.to && r.letter) app.show(r, by);
      } else if (e.key === 'Enter') this.enter();
      else if (e.key === 'Escape') {
        if (app.open.to) app.shut();
        else if (this.input.value) this.set('');
        else app.go(this.before);
      } else if (e.key === 'Tab' && !e.shiftKey) {
        // What one has begun to say is said to its end.
        const says = this.led.find((r) => !r.gone && (r.item as Lead).id.startsWith('says '));
        if (!says) return;
        this.lead(says);
      } else return;
      e.preventDefault();
    });
    app.onplaces.push((p, was) => p === 'find' && was !== 'calendar' && was !== 'find' && (this.before = was));
    app.finds({
      rows: () => this.enters(), open: () => (app.small.tell(), this.input.focus({ preventScroll: true }), this.input.select()), shut: () => this.shut(), add: () => this.add(), lead: (r) => this.lead(r), again: () => this.look(true),
      renewed: () => this.turn(true), n: () => (this.q || boxes.sifts() ? boxes.many('find') : 0),
      none: () => !!(this.q || boxes.sifts()) && (this.answered || boxes.here('find').away) && !list.rows.some((r) => r.words && !r.gone && (r.item as Lead | undefined)?.id !== 'ask'),
    });
    sieve.narrowed((says) => this.narrow(says));
  }
  private enter() {
    const r = list.cur && !list.cur.gone && list.flap.on.to ? list.cur : list.letters[0];
    // Whoever is faster than the answer doesn't have to press again.
    if (!r) return void (this.eager = !!this.q && !this.answered);
    if (r.letter) this.lately(), this.input.blur();
    app.show(r);
  }
  /** Something about a letter is about to be said: who it is from, where it lies. */
  private narrow(says: string) {
    this.set(`${this.input.value.trim()} ${says}`.trimStart());
    this.input.focus();
  }

  // ---------- What one keeps ----------

  private get kept() { return ui.settings.savedSearches.find((s) => s.query === this.q); }
  /** This one again and again. It lies with the folders, too. */
  private keep() {
    const { q, kept } = this;
    if (!q) return;
    if (kept) return deleteSearch(kept), this.stars();
    const one = { id: crypto.randomUUID(), name: q, query: q };
    const all = () => ui.settings.savedSearches;
    ui.set('savedSearches', [...all(), one]);
    this.stars();
    if (!calm()) this.star.animate([{ transform: 'scale(.4) rotate(-60deg)' }, { transform: 'scale(1.25) rotate(8deg)', offset: 0.55 }, { transform: 'none' }], { duration: 380, easing: 'cubic-bezier(.2,.9,.3,1)' });
    app.toast.say('kept', () => t('look.find.kept'), false, 4600, [t('search.renameItem'), () => (app.toast.shut(), void renameSearch(one))]);
  }
  private stars() {
    const on = !!this.kept;
    draw(this.star, on ? I.stars16 : I.star);
    this.star.setAttribute('aria-pressed', String(on));
    this.star.title = on ? t('search.unsave', { name: this.kept!.name }) : t('search.save');
  }
  /** Whatever led somewhere is worth remembering for a while. */
  private lately() {
    const { q } = this;
    if (q.length < 3 || !this.answered || !boxes.many('find') || this.kept) return;
    // "off", "offs" and "offsite" are one search.
    for (const x of ui.settings.recentSearches) if (x !== q && q.startsWith(x)) forgetSearch(x);
    rememberSearch(q);
  }
  /** Whom one may be looking for, and what one looked for before. */
  private offer() {
    const n = new Map<Id, number>();
    for (const l of boxes.seen(() => true)) for (const id of [l.who, ...(l.also ?? [])]) if (!people[id].machine && id !== 'you' && id !== 'us') n.set(id, (n.get(id) ?? (people[id].vip ? 6 : 0)) + 1 / (1 + Math.max(0, -l.day) / 14));
    this.usual = [...n].sort((a, b) => b[1] - a[1]).slice(0, 12).map(([id]) => id);
    this.often.replaceChildren(...this.usual.map((id) => h('button', { type: 'button', title: people[id].name, onclick: () => (this.set(people[id].name), this.input.focus()) }, face(id, 40), h('small', null, brief(id)))));
    const one = (q: string, name: string, icon: Own, more?: (el: HTMLElement) => void) => h('button.looked-one', { type: 'button', title: name === q ? '' : q, onclick: () => (this.set(q), rememberSearch(q)), oncontextmenu: (e: MouseEvent) => more && (e.preventDefault(), more(e.currentTarget as HTMLElement)) }, h('i', { html: icon }), h('span', null, name));
    const { savedSearches: kept, recentSearches } = ui.settings;
    const old = recentSearches.filter((x) => !kept.some((s) => s.query === x));
    const own = (el: HTMLElement, s: (typeof kept)[number]) => menu(el, [{ label: t('search.renameItem'), icon: I.pen, does: () => void renameSearch(s).then(() => this.offers()) }, { label: t('common.delete'), icon: I.trash, does: () => (deleteSearch(s), this.offers()) }], { w: 190, align: 'start' });
    this.looked.replaceChildren(...kept.map((s) => one(s.query, s.name, I.stars16, (el) => void own(el, s))), ...old.map((q) => one(q, q, I.later)), ...(old.length ? [h('button.icon', { type: 'button', title: t('look.find.forget'), 'aria-label': t('look.find.forget'), html: I.close, onclick: () => {
      ui.set('recentSearches', []);
      this.offers();
      app.did('lately', () => t('look.find.forgotten'), () => (ui.set('recentSearches', recentSearches), this.offers()));
    } })] : []));
    this.faces.tall = (this.often.childElementCount ? 92 : 14) + (this.looked.childElementCount ? (app.at.phone ? 54 : 42) : 0);
  }
  private usual: Id[] = [];
  private offers() {
    this.offer();
    app.wake();
  }
  /** One of those one has kept. */
  open(q: string) {
    app.go('find');
    this.set(q);
    rememberSearch(q);
    this.input.blur();
  }

  // ---------- What is found ----------

  /** One comes in: everything is there still. */
  private enters() {
    this.at = app.last();
    this.input.value = this.q = '';
    this.found = [];
    this.words = [];
    this.plan = null;
    this.says.clear();
    this.sought.clear();
    this.el.classList.remove('some');
    this.stars();
    void time.book.sure(-30, 60).then(() => this.q && this.turn(true));
    this.ask('');
    this.offer();
    this.faces.gone = this.more.gone = false;
    this.faces.there.jump(1);
    return this.rows();
  }
  private shut() {
    this.lately();
    this.people.stop();
    window.clearTimeout(this.soon);
    this.input.blur();
    this.q = '';
    time.point(null);
  }
  set(s: string) {
    this.input.value = s;
    this.look();
  }
  /** An answer to what was asked is here. */
  private get answered() { return this.put === this.meant && boxes.here('find').known; }
  private ask(q = this.meant) {
    this.meant = this.put = q;
    boxes.seeks(q);
    boxes.of('find');
  }
  /** `again`: the same words, but only some of the letters, or those of another account. */
  private look(again = false) {
    const q = this.input.value.trim();
    // With a space behind it, what one has said about it is said.
    const ends = /\s$/.test(this.input.value);
    if (q === this.q && ends === this.ends && !again) return;
    this.ends = ends;
    const { words, says } = parts(q);
    // "When is my flight?" is about a flight.
    const only = about(words);
    this.q = q;
    this.words = pieces(only);
    this.meant = [...says, ...(only === words ? words.map((w) => (/\s/.test(w) ? `"${w}"` : w)) : only)].join(' ');
    this.chosen = this.eager = false;
    this.says.clear();
    this.sought.clear();
    if (app.open.to) app.shut(true);
    this.el.classList.toggle('some', !!q);
    this.stars();
    if (!q) this.offer();
    // Whom one means is asked for with what stands at the end: "from:ma", or the name itself.
    const who = (!ends && /(?:^|\s)-?(?:from|to|cc):"?([^\s"]*)$/i.exec(q)?.[1]) || (says.length ? '' : words.join(' '));
    if (!who) this.found = [], this.people.stop();
    else this.people.type(who);
    this.plan = q && !says.length ? plan(q, named) : null;
    this.show();
    // On this computer the answer is there at once. Another one is asked as soon as one stops for a moment.
    window.clearTimeout(this.soon);
    if (api.platform === 'web' && this.meant && !again) this.soon = window.setTimeout(() => (this.ask(), this.turn(true)), 70);
    else this.ask();
    this.turn();
  }
  /** The calendar goes to what it is about. */
  private show() {
    const { plan: p, q } = this;
    if (p) return time.point({ id: 'plan', day: p.d, from: p.from, to: p.to, title: p.title, who: p.who.length ? p.who : ['you'], ghost: true });
    const ev = this.words.length ? this.when(this.words) : null;
    const d = q && this.words.length ? dayOf(q) : null;
    if (ev) time.point(ev);
    else if (d !== null) time.point(null, false), time.show(d);
    else time.point(null);
  }
  /** What there is to see. As long as nobody has answered it is what one has here that says it, and of the last answer
   *  whatever may still be meant. */
  private letters(): Letter[] {
    if (this.answered) return this.still(boxes.of('find'));
    const last = this.put && this.meant.startsWith(this.put) && boxes.here('find').known ? boxes.of('find') : [];
    if (parts(this.meant).says.length) return last;
    const { words } = this;
    const had = new Set(last);
    return [...last, ...boxes.seen((l) => !had.has(l) && words.every((w) => starts(shows(l), w)))].sort((a, b) => b.row.lastDate - a.row.lastDate);
  }
  /** What lies open was found, and stays, also when it has just gone where nobody looks for it. */
  private still(some: Letter[]): Letter[] {
    const l = app.open.to && !app.other ? app.page.letter : null;
    const at = !l || some.includes(l) ? -1 : list.rows.filter((r) => r.letter && !r.gone).findIndex((r) => r.letter === l);
    return at < 0 ? some : [...some.slice(0, at), l!, ...some.slice(at)];
  }
  private rows(): Row[] {
    const letters = this.letters();
    const rows = letters.map((l) => List.row(l));
    for (const r of rows) r.mark(this.words, this.says.get(r.letter!.id));
    this.reads(letters);
    // Without a connection it is only what lies here.
    const only = this.q && rows.length && !this.answered && boxes.here('find').away ? [List.device()] : [];
    return [...(this.q ? [...(this.plan ? [this.more] : []), ...this.led] : [this.faces]), ...only, ...rows];
  }
  /** Where a letter says it, if one can't see that from here. */
  private reads(letters: Letter[]) {
    if (!this.words.length || !this.answered) return;
    const some = letters.slice(0, 100).filter((l) => !this.sought.has(l.id) && !this.words.some((w) => starts(shows(l), w)));
    if (!some.length) return;
    for (const l of some) this.sought.add(l.id);
    const asked = this.meant;
    void boxes.passages(asked, some).then((all) => {
      if (this.meant !== asked) return;
      for (const [id, text] of all) this.says.set(id, text);
      for (const r of list.rows) if (r.letter && all.has(r.letter.id)) r.mark(this.words, all.get(r.letter.id));
      app.wake();
    });
  }
  /** `keep`: somebody has answered, and whoever is reading stays where they are. */
  private turn(keep = false) {
    if (app.box() !== 'find') return;
    if (this.plan) this.tells(this.plan);
    this.lay(this.near());
    list.turn(() => this.rows(), keep && list.sy.x > 30);
    const { cur } = list;
    if (!app.open.to && !(this.chosen && cur && !cur.gone)) {
      // What begins like that is meant. Otherwise it is the first letter in which it says so.
      const near = this.led[0]?.item as Lead | undefined;
      const sure = near && (near.sure || /^(?:at|who|says) /.test(near.id) || flat(near.name).startsWith(this.words.join(' ')));
      const first = this.plan ? this.more : sure ? this.led[0] : list.letters.find((r) => r.letter) ?? this.led[0];
      if (this.q && first) list.take(first);
      else list.leave();
    }
    app.count();
    if (this.eager && this.answered) (this.eager = false), this.enter();
  }
  /** What is new, and when: that is a row of its own. */
  private tells(p: Plan) {
    const clash = time.book.clash(p.d, p.from, p.to)[0];
    this.more.tell(p.title, timed(dated(p.d), span(p.from, p.to)), clash ? t('invite.conflictsWith', { events: clash.title }) : '', p.who.length ? face(p.who[0], 32) : h('i', { html: I.plus }));
  }
  private near(): Lead[] {
    const { q, words } = this;
    if (!q) return [];
    const says = !this.ends && completes(q, this.found, this.usual, (s) => (this.set(s), this.input.focus()));
    if (says) return says;
    if (this.plan || !words.length) return [];
    const typed = q.split(/\s+/);
    const ask: Lead[] = asked.can() && net.on && typed.length > 1 && q.length > 6 ? [{ id: 'ask', name: t('look.lead.ask', { question: q }), sub: '', look: glyph(I.spark), words: q, sure: isAsking(flat(q).split(/\s+/)), go: (r) => asked.open(q, r) }] : [];
    return leads(words, q.length > 2 ? this.when(words) : null, this.found, this.at, [...this.chores(words), ...ask]);
  }
  /** What is to be done is found by its name. */
  private chores(words: string[]): Lead[] {
    if (words.join('').length < 3) return [];
    return tasks.all.filter((x) => words.every((w) => starts(flat(x.title), w))).slice(0, 2)
      .map((x) => ({ id: `job ${x.id}`, name: x.title, sub: x.dueDate ? dated(dayAt(new Date(`${x.dueDate}T00:00:00`))) : t('look.todo'), look: glyph(I.todo), words: '', go: () => app.ontask(x.id) }));
  }
  /** Where it leads stands above the letters. What stays while one types on stays where it is. */
  private lay(all: Lead[]) {
    const have = new Map(this.led.filter((r) => !r.gone).map((r) => [(r.item as Lead).id, r]));
    this.led = all.map((l) => {
      const r = have.get(l.id);
      if (!r) return new Row('goes-to', `lead ${l.id}`, undefined, '', [], undefined, 48, { face: l.look(), who: l.name, sub: l.sub, pre: l.pre, at: l.key ? h(/^(?:at|job)/.test(l.id) ? 'span' : 'kbd', null, l.key) : '', item: l });
      // It is the same, but it may be about more words now.
      Object.assign(r.item as Lead, l);
      if (l.id === 'ask') r.say({ who: l.name });
      return r;
    });
  }
  /** Nobody has said it like this. Whoever helps with the mail may know how one asks for what is meant. */
  get helps() {
    return asked.can() && net.on && !!this.q && this.q !== this.helped && /\s/.test(this.q) && !parts(this.q).says.length;
  }
  private helped = '';
  async help() {
    const { q } = this;
    const says = await asked.words(q);
    if (this.q !== q) return;
    // It is only asked once.
    this.helped = says || q;
    if (says && says !== q) return this.set(says);
    app.count();
  }
  private lead(r: Row) {
    const l = r.item as Lead;
    // An appointment is looked at from here. Everything else is somewhere else.
    if (l.id.startsWith('at ')) this.input.blur();
    l.go(r);
  }
  /** The next appointment it is about, or else the last one. */
  private when(words: string[]): Note | null {
    const is = (e: Note) => !e.ghost && !e.rest && !e.task && words.every((w) => starts(flat(`${e.title} ${e.who.map((x) => people[x].name).join(' ')} ${e.place ?? ''} ${e.note ?? ''}`), w));
    for (let d = 0; d < 60; d++) for (const e of time.book.day(d).all) if (is(e) && (d || e.allDay || e.to > NOW)) return e;
    for (let d = 0; d > -30; d--) for (const e of [...time.book.day(d).all].reverse()) if (is(e)) return e;
    return null;
  }
  private add() {
    const p = this.plan;
    if (!p) return;
    const note = keep({ id: 'plan', day: p.d, from: p.from, to: p.to, title: p.title, who: ['you'] }, p.who, app.lens);
    if (!note) return;
    this.set('');
    after(0, () => time.point(note));
  }
}
export const finder = new Finder();
app.sought((q) => finder.open(q));
