// What one writes with, on a sheet of its own as well as in the line below a letter: the words, what lies in the letter, the
// times one offers, and what else a letter can have. What stands here lies in the app's own drafts, which save it by
// themselves.
import type { DraftInput } from '../../lib/api/types';
import { compose, type ComposerState } from '../../lib/stores/compose.svelte';
import { dialogs } from '../../lib/stores/dialogs.svelte';
import { toasts } from '../../lib/stores/toasts.svelte';
import { ui, type Template } from '../../lib/stores/ui.svelte';
import { htmlToText } from '../../lib/utils/html';
import * as app from '../app';
import { menu, type Item } from '../kit/card';
import { after, calm } from '../kit/clock';
import { h, lay, type Own } from '../kit/dom';
import type { Folds } from '../kit/folds';
import type { Box } from '../kit/liquid';
import { I } from '../kit/icons';
import { choose } from '../time/choose';
import type { Note } from '../time/book';
import { brief, clock, date3, dated, moment, t, timed, type Id, type Letter } from '../world';
import type { When } from './boxes';
import { keep } from './bridge';
import { Crypt } from './crypt';
import { Files } from './files';
import { helper } from './helper';
import { look, stops, usual } from './later';
import { Offers } from './offer';
import { Pen, format } from './pen';
import { when, type Plan } from './read';

const { time } = app;
/** What an answer or a letter that is passed on brings along begins here. */
export const split = (html: string): [string, string] => {
  const i = html.search(/<div class="envelope-(?:quote|forward)"/);
  return i < 0 ? [html, ''] : [html.slice(0, i), html.slice(i)];
};
/** Without the "Re:" and "Fwd:" (and their translations) in front. */
export const bare = (subject: string) => subject.replace(/^((re|fwd?|aw|wg|tr|rv|enc|odp|ynt)\s*:\s*)+/i, '').trim();
const prevents = (e: Event) => e.preventDefault();
export const big = (id: string, name: string, icon: Own, does: (el: HTMLElement) => void) => h(`button.icon.big.${id}`, { type: 'button', title: name, 'aria-label': name, html: icon, onpointerdown: prevents, onclick: (e: Event) => does(e.currentTarget as HTMLElement) });

/** What one writes about a time is looked up in the calendar while one writes it. */
export class Ear {
  readonly el = h('div.heard', { role: 'status' });
  private was = '';
  plan: Plan | null = null;
  constructor(private desk: { who: () => Id[]; title: () => string; account: () => Id; quiet: () => void }) {}
  hear(s: string) {
    const p = when(s);
    const id = p ? `${p.d} ${p.from} ${p.to}` : '';
    if (id === this.was) return;
    this.was = id;
    this.plan = p;
    if (!p) return void (this.el.replaceChildren(), this.el.classList.remove('on'), this.desk.quiet());
    const who = this.desk.who();
    const title = this.desk.title() || (who.length ? brief(who[0]) : t('fileViewer.noTitle'));
    const clash = time.book.clash(p.d, p.from, p.to);
    time.point({ id: 'heard', day: p.d, from: p.from, to: p.to, title, who: who.length ? who : ['you'], ghost: true });
    const says = timed(dated(p.d), clock(p.from));
    this.el.replaceChildren(h('i', { html: I.days }), h('span', null, h('em', null, `${says} `), h('b', null, clash.length ? t('look.ear.taken', { event: clash[0].title }) : t('look.ear.free'))),
      h('button', { type: 'button', onpointerdown: prevents, onclick: () => this.keep({ id: '', day: p.d, from: p.from, to: p.to, title, who: ['you'] }) }, t('onboarding.foundAdd')));
    this.el.classList.add('on');
  }
  private keep(n: Note) {
    const real = keep(n, this.desk.who()[0], this.desk.account());
    if (!real) return;
    this.el.classList.remove('on');
    time.point(real);
  }
  stop() {
    this.was = '';
    this.plan = null;
    this.el.replaceChildren();
    this.el.classList.remove('on');
  }
}

/** Something that is set for this letter: it stands there as long as it is, and one takes it off where it stands. */
export interface Mark { id: string; icon: Own; says: string; wrong?: boolean; does?: (el: HTMLElement) => void; off: () => void }
type Maybe = Mark | null;

export abstract class Desk {
  /** The letter as the app keeps it. */
  c: ComposerState | null = null;
  /** What lies behind the words and isn't shown: what one answers to, or passes on. */
  protected tail = '';
  /** It is being laid out: nobody has changed anything. */
  protected lays = false;
  /** One has pressed Send, and it isn't gone yet. `w`: at this hour. */
  protected going: { key: number; w?: When } | null = null;

  /** Whom it goes to. */
  abstract who(): Id[];
  abstract hint(): string;
  /** The letter, also if nothing was written so far. */
  abstract ready(): Promise<ComposerState | null>;
  /** Whether it can go out as it is. If not, one is where something is missing. */
  protected abstract can(): boolean;
  /** One should look at whom it goes to again. */
  protected abstract corrects(): void;
  protected abstract folds: Folds;
  protected focused(_: boolean) {}
  /** Escape, while one writes. */
  protected escapes() {
    this.pen.blur();
  }

  readonly offers: Offers = new Offers(() => this.pen, () => this.who(), () => this.changed());
  readonly pen: Pen = new Pen({ hint: () => this.hint(), change: () => this.changed(), send: () => void this.send(), files: (f) => this.files.add(f), focus: (on) => this.focused(on), leave: () => this.escapes(), also: [this.offers.block] });
  readonly files: Files = new Files(() => this.changed(), () => this.folds);
  readonly crypt = new Crypt(() => this.c?.data ?? null, () => this.touch(), () => this.marked());
  readonly ear: Ear = new Ear({ who: () => this.who(), title: () => bare(this.c?.data.subject ?? ''), account: () => String(this.c?.data.accountId ?? ''), quiet: () => this.offers.some || this.quiet() });
  readonly marks = h('div.marks', { 'data-parts': 'pop' });
  readonly dots = big('dots', t('common.more'), I.more, (el) => this.more(el));
  readonly letters = big('letters', t('composer.formatting'), I.letters, (el) => void format(this.pen, el));
  readonly clock = big('clock', t('composer.sendLater'), I.later, (el) => this.later(el));
  /** The calendar goes back to what it was about. */
  protected quiet() {
    time.point(null);
  }

  /** Whether there is anything in it that would be missed. */
  get some() {
    return this.pen.some || this.files.some > 0 || this.offers.some;
  }
  /** Something about it is another one, but not the words. */
  protected touch() {
    if (this.c) compose.changed(this.c.key);
  }
  /** One has written something. */
  protected changed() {
    if (this.lays) return;
    if (this.c) this.writes(this.c.data), this.touch();
    this.shows();
  }
  private had: unknown = null;
  /** What stands here goes into the draft. */
  protected writes(d: DraftInput) {
    d.html = this.pen.html() + this.tail;
    if (this.files.all !== this.had) (d.attachments = this.files.all), (this.had = this.files.all);
  }
  /** Everything that says something about the letter says it anew. */
  protected shows() {
    if (this.offers.some) this.ear.stop();
    else this.ear.hear(this.pen.text());
    this.marked();
  }
  /** The files of a letter that is laid out here now. */
  protected filed(all: DraftInput['attachments']) {
    this.files.set(all);
    this.had = this.files.all;
  }
  private said = '';
  protected marked() {
    const d = this.c?.data;
    const set = (f: () => void) => () => (f(), this.touch(), this.marked());
    const lock = d ? this.crypt.says : null;
    const all = (!d ? [] : [
      d.importance ? { id: 'matters', icon: I.bang, says: t(d.importance > 0 ? 'importance.high' : 'importance.low'), off: set(() => (d.importance = 0)) } : null,
      d.requestReadReceipt ? { id: 'receipt', icon: I.receipt, says: t('look.write.receipt'), off: set(() => (d.requestReadReceipt = false)) } : null,
      d.followUpDays ? { id: 'waits', icon: I.waits, says: t('look.write.remind', { count: d.followUpDays }), does: (el: HTMLElement) => this.waits(el), off: set(() => (d.followUpDays = null)) } : null,
      lock ? { id: 'lock', icon: I.lock, says: lock.text, wrong: lock.wrong, does: (el: HTMLElement) => this.crypt.card(el), off: () => this.crypt.off() } : null,
    ] as Maybe[]).concat(d ? this.extra() : []).filter((x): x is Mark => !!x);
    const now = JSON.stringify(all.map((x) => [x.id, x.says, x.wrong]));
    if (now === this.said) return;
    this.said = now;
    const was = new Map([...this.marks.children].map((el) => [(el as HTMLElement).dataset.id, el as HTMLElement]));
    const f = () => lay(this.marks, all.map((x) => {
      const el = was.get(x.id);
      if (el?.querySelector('b')!.textContent === x.says && el.classList.contains('wrong') === !!x.wrong) return el;
      const name = h('button', { type: 'button', onpointerdown: prevents, onclick: (e: Event) => x.does?.((e.currentTarget as HTMLElement).parentElement!) }, h('i', { html: x.icon }), h('b', null, x.says));
      return h(`span.mark${x.wrong ? '.wrong' : ''}`, { 'data-id': x.id }, name, h('button.icon', { type: 'button', title: t('common.remove'), 'aria-label': `${t('common.remove')}: ${x.says}`, html: I.close, onpointerdown: prevents, onclick: x.off }));
    }));
    this.lays ? f() : this.folds.change(f);
  }

  /** What only this desk has to say about it. */
  protected extra(): Mark[] {
    return [];
  }

  // ---------- What else a letter can have ----------

  /** Sets something about it, also if nothing was written so far. */
  private async sets(f: (d: DraftInput) => void) {
    const c = await this.ready();
    if (!c) return;
    f(c.data);
    this.touch();
    this.marked();
  }
  /** What only this desk can do besides. */
  protected more_(): Item[] {
    return [];
  }
  protected more(from: HTMLElement) {
    const d = this.c?.data;
    const quoted = !!this.tail && d?.mode !== 'forward';
    menu(from, [
      // Between the drops of a phone there is no room for its button.
      ...(this.offers.button.getClientRects().length ? [] : [{ label: t('look.offer.name'), icon: I.free, does: () => void this.offers.find() }]),
      { label: t('composer.templates'), icon: I.sheet, does: () => this.texts(from) },
      ...(ui.settings.aiEnabled ? [{ label: t('composer.writeWithAi'), icon: I.spark, does: () => void this.helps(from) }] : []),
      { label: t('composer.importance'), icon: I.bang, line: true, hint: d?.importance ? t(d.importance > 0 ? 'importance.highShort' : 'importance.lowShort') : undefined, does: () => this.matters(from) },
      { label: t('composer.requestReadReceipt'), icon: I.receipt, on: !!d?.requestReadReceipt, does: () => void this.sets((x) => (x.requestReadReceipt = !x.requestReadReceipt)) },
      { label: t('composer.remindIfNoReply'), icon: I.waits, does: () => this.waits(from) },
      { label: t('crypto.composer.lockEncryption'), icon: I.lock, does: () => void this.ready().then((c) => c && this.crypt.card(from)) },
      ...(quoted ? [{ label: t('composer.showQuotedText'), icon: I.quote, line: true, does: () => this.quotes() }] : []),
      ...this.more_(),
    ], { w: 262, way: ['up', 'down'], align: 'start' });
  }
  private matters(from: HTMLElement) {
    const now = this.c?.data.importance ?? 0;
    menu(from, ([[1, 'importance.high'], [0, 'importance.normal'], [-1, 'importance.low']] as const).map(([v, name]) => ({ label: t(name), on: now === v, does: () => void this.sets((d) => (d.importance = v)) })), { w: 210, way: ['up', 'down'], align: 'start' });
  }
  /** One wants to know if nobody answers. */
  private waits(from: HTMLElement) {
    const now = this.c?.data.followUpDays ?? 0;
    const some = [1, 2, 3, 7, 14];
    menu(from, [
      { label: t('composer.remindIfNoReply'), head: h('i', { html: I.waits }) },
      ...some.map((n) => ({ label: n % 7 ? t('composer.followUpDays', { count: n }) : t('composer.followUpWeeks', { count: n / 7 }), on: n === now, does: () => void this.sets((d) => (d.followUpDays = n)) })),
      ...(now ? [{ label: t('look.write.noRemind'), icon: I.close, line: true, does: () => void this.sets((d) => (d.followUpDays = null)) }] : []),
    ], { w: 236, way: ['up', 'down'], align: 'start' });
  }
  /** What it answers to stands below the words from now on, and one can write in it. */
  quotes() {
    const { tail } = this;
    if (!tail) return;
    this.tail = '';
    this.folds.change(() => (this.pen.renew(this.pen.html() + tail), this.laid()));
    this.changed();
    this.pen.focus();
  }
  /** Something in it stands somewhere else now. */
  protected laid() {}
  private async helps(from: HTMLElement) {
    const c = await this.ready();
    if (!c) return;
    helper(from, { data: () => c.data, text: () => this.pen.text(), thread: () => c.threadId, subject: (s) => this.names(s), put: (html, instead) => (instead || !this.pen.some ? this.pen.instead(html) : this.pen.put(html)) });
  }
  /** What it is about, if nothing stands there. */
  protected names(_: string) {}
  /** What one says again and again. */
  texts(from: HTMLElement) {
    const all = ui.settings.templates;
    menu(from, [
      ...all.map((x) => ({ label: x.name, hint: (x.subject || htmlToText(x.html).trim()).slice(0, 34), icon: I.sheet, does: () => this.takesText(x) })),
      ...(all.length ? [] : [{ label: '', body: h('p.says-none', null, t('templates.empty')) }]),
      ...(this.pen.some ? [{ label: t('templates.saveDraftAsTemplate'), icon: I.plus, line: all.length > 0, does: () => void this.keepsText() }] : []),
      { label: t('templates.manage'), icon: I.gear, line: all.length > 0 && !this.pen.some, does: () => ui.open('settings', 'templates') },
    ], { w: 300, way: ['up', 'down'], align: 'start', find: all.length > 7 ? { holder: t('templates.findPlaceholder') } : undefined });
  }
  takesText(x: Template) {
    if (x.subject) this.names(x.subject);
    const first = !this.pen.some;
    first ? this.pen.instead(x.html) : this.pen.put(x.html);
    // It is written down line after line, only quicker than anybody could.
    if (first && !calm()) [...this.pen.editor.view.dom.children].slice(0, 14).forEach((p, i) => p.classList.contains('envelope-signature') || p.animate([{ clipPath: 'inset(0 100% 0 0)', opacity: 0.2 }, { clipPath: 'inset(0 -2% 0 0)', opacity: 1 }], { duration: 260, delay: i * 70, easing: 'cubic-bezier(.3,.6,.3,1)', fill: 'backwards' }));
  }
  private async keepsText() {
    const name = (await dialogs.prompt({ title: t('templates.saveAsTemplate'), message: t('templates.namePlaceholder'), confirmLabel: t('common.save') }))?.trim();
    if (!name) return;
    const html = this.pen.html();
    const end = html.indexOf('<div class="envelope-signature"');
    ui.set('templates', [...ui.settings.templates, { id: crypto.randomUUID(), name, subject: this.c?.data.subject ?? '', html: end < 0 ? html : html.slice(0, end) }]);
    toasts.show(t('templates.saved', { name }), { kind: 'success' });
  }

  // ---------- Out ----------

  /** The letter as it would lie in the calendar until it goes. */
  protected asLetter = (): Letter => ({ id: 'goes', who: this.who()[0] ?? 'nobody', to: String(this.c?.data.accountId ?? ''), subject: this.c?.data.subject ?? '', goes: true, mine: true, box: 'later' }) as Letter;
  /** When it goes out. The calendar shows where it would lie until then. */
  protected later(from: HTMLElement) {
    if (!this.can()) return;
    const l = this.asLetter();
    const none = () => (this.ear.plan ? undefined : look(l, null));
    const first = stops()[0];
    menu(from, [
      { label: t('composer.sendLater'), head: h('i', { html: I.send }) },
      ...usual().map((w) => ({ label: w.name, hint: w.day < 7 ? clock(w.min) : date3(w.day), does: () => void this.send(w), enter: () => look(l, w) })),
      { label: t('look.when.choose'), icon: I.days, line: true, does: () => choose({ id: 'later', day: first.day, from: first.min, to: first.min + 25, title: '', who: [l.who], rest: l, ghost: true }, (w) => void this.send(w), none), enter: () => look(l, null) },
    ], { w: 236, align: 'end', way: ['up', 'down'], onshut: (taken) => taken || none() });
  }
  async send(w?: When) {
    if (this.going) return;
    const c = await this.ready();
    if (!c || !this.can()) return;
    this.writes(c.data);
    if (!(await this.uploaded()) || this.c !== c) return;
    this.writes(c.data);
    this.going = { key: c.key, w };
    // Whatever goes wrong on the way: the next press sends it again.
    const out = await compose.send(c.key, w ? moment(w.day, w.min) : null, this.crypt.prepare).finally(() => this.going?.key === c.key && (this.going = null));
    if (out === 'attach') void this.files.pick();
    else if (out === 'edit') this.corrects();
  }
  /** What lies in it has to be where it goes out from. */
  private async uploaded() {
    const n = this.files.some;
    if (n === this.files.all.length) return true;
    this.pen.el.closest('.writer, .reply')?.classList.add('waits');
    await this.files.ready();
    this.pen.el.closest('.writer, .reply')?.classList.remove('waits');
    // One of them couldn't be taken along: that was said, and one decides anew.
    return this.files.all.length === n;
  }
  /** Is it in the app's list still? */
  protected there = (c: ComposerState) => !!compose.get(c.key);
}

// ---------- On its way ----------

/** A letter that has just gone out: how it flew there, and how it comes back. */
export interface Trip { w?: When; outbox?: number; landed?: boolean; /** It has to be seen coming back before it lies there again. */ flies?: boolean; /** What it answers, if that lies open. */ line?: Letter; /** It waits to go out under this number. */ sent?: (outbox: number) => void; /** It comes back. `onto`: where it lies then, if that isn't the sheet. */ back: (lands: () => void, onto?: Box) => void }
const trips = new Map<string, Trip>();
/** The same letter is the same to the last letter in it. */
const key = (d: DraftInput) => JSON.stringify([d.subject, d.html, d.to.map((a) => a.email), d.cc.map((a) => a.email), d.replyToMessageId ?? null]);
export function leaves(d: DraftInput, trip: Trip) {
  trips.set(key(d), trip);
  // Whoever hasn't taken it back by then doesn't any more.
  after(10 * 60_000, () => trips.get(key(d)) === trip && trips.delete(key(d)));
}
/** One of them is on its way to that hour. */
export const flying = (w: When) => [...trips.values()].some((x) => x.w && !x.landed && x.w.day === w.day && x.w.min === w.min);
export const tripOf = (d: DraftInput) => trips.get(key(d)) ?? null;
export function returned(d: DraftInput): Trip | null {
  const x = tripOf(d);
  trips.delete(key(d));
  return x;
}
