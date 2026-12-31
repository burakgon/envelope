// Free times. The calendar goes through the next days, and what is free in them flies over into the letter. As long as they
// are in there both are one: whoever moves one of them in the calendar rewrites the letter, and whoever takes one out of the
// letter has that hour again. When the letter goes out they leave the calendar: nobody has promised anything yet.
import { Node as Block, type Editor } from '@tiptap/core';
import type { Node } from '@tiptap/pm/model';
import { signatureRange } from './signature';
import { mail } from '../../lib/stores/mail.svelte';
import * as app from '../app';
import { after, calm } from '../kit/clock';
import { h } from '../kit/dom';
import { fly, middle, type Spot } from '../kit/fly';
import { I } from '../kit/icons';
import { DAWN, set } from '../set';
import type { Note } from '../time/book';
import { brief, dayOf, fullDate, minOf, moment, people, span, t, timed, weekday, type Id } from '../world';
import type { Pen } from './pen';
import { atHome } from './to';

const { time } = app;
/** One of them as it is written down: when it begins and ends, wherever it is read. */
interface Slot { id: Id; from: number; to: number }
interface View { el: HTMLElement; at: () => number | undefined; slots: Slot[] }
const long = (s: Slot) => Math.round((s.to - s.from) / 6e4);
const day = (s: Slot) => fullDate(dayOf(s.from));
const hours = (s: Slot) => span(minOf(s.from), minOf(s.from) + long(s));
let seq = 0;
const born = (from: number, to: number): Slot => ({ id: `o${++seq}`, from, to });
const sorted = (all: Slot[]) => [...all].sort((a, b) => a.from - b.from);

/** When one has nothing: one hour a day, on the next days there is one. During work, or in the evening and at the weekend
 *  if it is between two people who write from home. */
export async function free(home: boolean, not: Slot[] = [], n = 3, min = set.long): Promise<Slot[]> {
  await time.book.sure(1, 21);
  const out: Slot[] = [];
  for (let d = 1; d < 21 && out.length < n; d++) {
    if (!time.book.knows(d)) break;
    const end = weekday(d) > 4;
    const [a, b] = home ? (end ? [660, 1020] : [1080, 1260]) : end ? [0, 0] : [DAWN * 60 + 60, DAWN * 60 + 480];
    const all = time.book.day(d).all;
    // Away for the whole day is away. A birthday isn't.
    if (all.some((e) => e.allDay && !e.task && !e.free && !e.no && !e.gone && e.title && e.cal && !e.fixed)) continue;
    const taken = (x: number, y: number) => time.book.clash(d, x, y).length > 0 || not.some((s) => dayOf(s.from) === d && minOf(s.from) < y && minOf(s.from) + long(s) > x);
    const from: number[] = [];
    for (let m = a; m + min <= b; m += 30) if (!taken(m, m + min)) from.push(m);
    if (!from.length) continue;
    // Not every day at the same hour: that would say nothing to somebody who never can at ten.
    const m = from[Math.floor([0.25, 0.6, 0.9][out.length % 3] * (from.length - 1))];
    out.push(born(moment(d, m), moment(d, m + min)));
  }
  return out;
}

export class Offers {
  private views = new Set<View>();
  private flying = new Set<Id>();
  readonly button = h('button.icon.big.free-times', { type: 'button', title: t('look.offer.name'), 'aria-label': t('look.offer.name'), html: I.free, onpointerdown: (e: Event) => e.preventDefault(), onclick: () => void this.find() });
  /** How they lie between the words. For everybody else it is a list. */
  readonly block = this.make();
  constructor(private pen: () => Pen, private who: () => Id[], private change: () => void) {}
  private make() {
    return Block.create({
      name: 'times',
      group: 'block',
      atom: true,
      addAttributes: () => ({ slots: { default: [] as Slot[], rendered: false, parseHTML: (el: HTMLElement) => [...el.querySelectorAll<HTMLElement>('li')].map((li) => born(Number(li.dataset.from), Number(li.dataset.to))).filter((s) => s.from > 0 && s.to > s.from) } }),
      parseHTML: () => [{ tag: 'ul.envelope-times', priority: 60 }],
      renderHTML: ({ node }) => ['ul', { class: 'envelope-times' }, ...(node.attrs.slots as Slot[]).map((s) => ['li', { 'data-from': String(s.from), 'data-to': String(s.to) }, timed(day(s), hours(s))])],
      renderText: ({ node }) => (node.attrs.slots as Slot[]).map((s) => `- ${timed(day(s), hours(s))}`).join('\n'),
      addNodeView: () => ({ node, getPos }) => this.view(node, getPos),
    });
  }
  /** Whether there are any in the letter. */
  get some() {
    return [...this.views].some((v) => v.slots.length > 0);
  }
  get slots() {
    return [...this.views].flatMap((v) => v.slots);
  }
  private view(node: Node, at: () => number | undefined) {
    const v: View = { el: h('div.times', { contentEditable: 'false' }), at, slots: [] };
    this.views.add(v);
    this.sync(v, node.attrs.slots as Slot[]);
    return {
      dom: v.el,
      update: (n: Node) => n.type.name === 'times' && (this.sync(v, n.attrs.slots as Slot[]), true),
      destroy: () => (this.sync(v, []), this.views.delete(v)),
      stopEvent: () => true,
      ignoreMutation: () => true,
    };
  }
  /** What stands in the letter lies in the calendar, too, and the other way round. */
  private sync(v: View, now: Slot[]) {
    const was = new Map(v.slots.map((s) => [s.id, s]));
    v.slots = now;
    for (const [id] of was) if (!now.some((s) => s.id === id)) time.book.drop(id), v.el.querySelector(`[data-id="${id}"]`)?.remove();
    for (const s of now) {
      const old = was.get(s.id);
      if (!old) v.el.append(this.line(s)), this.lies(s);
      else if (old.from !== s.from || old.to !== s.to) this.turns(v, s);
    }
    // They stand in the order in which they come.
    sorted(now).forEach((s, i) => {
      const el = v.el.querySelector(`[data-id="${s.id}"]`);
      if (el && v.el.children[i] !== el) v.el.insertBefore(el, v.el.children[i] ?? null);
    });
  }
  private line(s: Slot) {
    const el = h('span.slot', { 'data-id': s.id, onpointerenter: () => time.point(time.book.get(s.id)) }, h('i', { html: I.days }), h('span', null, h('em', null, `${day(s)},`), ' ', h('em', null, hours(s))),
      h('button.icon', { type: 'button', title: t('common.remove'), 'aria-label': `${t('common.remove')}: ${timed(day(s), hours(s))}`, html: I.close, onpointerdown: (e: Event) => e.preventDefault(), onclick: () => this.out(s.id) }));
    if (this.flying.delete(s.id)) this.comes(s, el);
    return el;
  }
  private lies(s: Slot, fresh = true) {
    if (s.from < Date.now()) return;
    const who = this.who();
    const [d, m] = [dayOf(s.from), minOf(s.from)];
    const note: Note = { id: s.id, day: d, from: m, to: m + long(s), title: who.length ? t('look.offer.asked', { name: brief(who[0]) }) : t('look.offer.open'), who: who.length ? who : ['you'], offer: { tell: (e) => this.tell(e), drop: () => this.out(s.id) } };
    time.book.put(note, fresh);
  }
  /** It was moved in the calendar. */
  private tell(e: Note) {
    const to: Slot = { id: e.id, from: moment(e.day, e.from), to: moment(e.day, e.to) };
    const v = [...this.views].find((x) => x.slots.some((s) => s.id === e.id));
    const old = v?.slots.find((s) => s.id === e.id);
    if (!v || !old || (old.from === to.from && old.to === to.to)) return;
    this.writes(v, v.slots.map((s) => (s.id === e.id ? to : s)));
  }
  /** Only what is different turns. */
  private turns(v: View, s: Slot) {
    const all = v.el.querySelectorAll(`[data-id="${s.id}"] em`);
    [`${day(s)},`, hours(s)].forEach((x, i) => {
      if (all[i].textContent === x) return;
      all[i].textContent = x;
      if (!calm()) all[i].animate([{ transform: 'translateY(7px)', opacity: 0.2 }, { transform: 'none', opacity: 1 }], { duration: 190, easing: 'cubic-bezier(.2,1.2,.4,1)' });
    });
  }
  /** Into the letter itself. Nobody wants to take back every quarter of an hour of it one by one. */
  private writes(v: View, slots: Slot[], undo = false) {
    const [e, at] = [this.pen().editor, v.at()];
    if (at === undefined) return;
    const tr = e.state.tr;
    if (slots.length) tr.setNodeMarkup(at, undefined, { slots });
    else tr.delete(at, at + 1);
    e.view.dispatch(tr.setMeta('addToHistory', undo));
    this.change();
  }
  out(id: Id) {
    const v = [...this.views].find((x) => x.slots.some((s) => s.id === id));
    if (v) this.writes(v, v.slots.filter((s) => s.id !== id), true);
    if (!this.some) time.point(null);
  }
  /** One more, wherever it comes from. */
  add(from: number, to: number, slot = born(from, to)) {
    const e = this.pen().editor;
    this.flying.add(slot.id);
    const v = [...this.views][0];
    if (v) this.writes(v, [...v.slots, slot], true);
    else {
      // After the line one is in, and below them one can go on writing.
      const end = signatureRange(e)?.from ?? e.state.doc.content.size;
      const { $from } = e.state.selection;
      const at = Math.min(end, $from.depth ? $from.after(1) : end);
      const last = at >= end || !e.state.doc.resolve(at).nodeAfter;
      e.chain().insertContentAt(at, [{ type: 'times', attrs: { slots: [slot] } }, ...(last ? [{ type: 'paragraph' }] : [])], { updateSelection: false }).run();
      this.under(e);
    }
    return slot;
  }
  /** One goes on below them. */
  private under(e: Editor) {
    const at = [...this.views][0]?.at();
    if (at !== undefined) e.commands.setTextSelection(at + 2);
  }
  /** It comes out of the calendar, where it lies already. */
  private comes(s: Slot, el: HTMLElement) {
    if (calm()) return;
    el.style.visibility = 'hidden';
    after(120, () => {
      const b = app.at.phone ? undefined : time.slip(s.id)?.el.getBoundingClientRect();
      const from: Spot = b?.width ? { x: b.left + b.width / 2, y: b.top + b.height / 2, s: 0.7 } : middle(this.button, 0.5);
      const copy = h('div.words-fly', null, el.cloneNode(true) as HTMLElement);
      (copy.firstElementChild as HTMLElement).style.visibility = '';
      const goal = () => (el.isConnected ? middle(el) : from);
      fly(copy, from, goal, { bend: 44, feel: [19, 0.95], long: 0.4, land: () => (el.style.visibility = '') });
    });
  }
  private busy = false;
  async find() {
    if (this.busy) return;
    this.busy = true;
    const who = this.who();
    const home = who.length > 0 && atHome(people[who[0]].mail) && atHome(mail.accounts[0]?.email ?? '');
    const some = await free(home, this.slots).finally(() => (this.busy = false));
    if (!some.length) return app.toast.say('offer', () => t('look.offer.none'), false, 2600);
    if (!app.at.phone && !app.at.strip) app.peek();
    const pen = this.pen();
    pen.focus();
    if (!pen.some) pen.editor.commands.insertContent({ type: 'text', text: t('look.offer.ask') });
    some.forEach((s, i) => after(calm() ? 0 : i * 210, () => this.add(s.from, s.to, s)));
    after(some.length * 210 + 420, () => { const n = time.book.get(some[0].id); if (n) time.point(n); });
  }
  /** One sees the letter, or it is put away: then its times are nobody's business in the calendar. */
  lie(on: boolean) {
    for (const s of this.slots) on ? this.lies(s, false) : time.book.drop(s.id);
  }
  /** Somebody else gets it now. */
  whom() {
    for (const s of this.slots) if (time.book.get(s.id)) this.lies(s, false);
  }
}
