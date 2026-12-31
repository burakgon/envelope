// Writing. The sheet runs out of the button one pressed, as the letter runs out of its row, and its flap stays on the
// button. When it is sent, it gets small, shuts and is an envelope, and that flies to what was sent, or into the
// calendar if it is to go out later. Whoever takes it back sees all of it the other way round.
import { api } from '../../lib/api';
import type { Address, DraftInput, Identity, MessageView } from '../../lib/api/types';
import { compose, type ComposerState } from '../../lib/stores/compose.svelte';
import { ui } from '../../lib/stores/ui.svelte';
import { takeAhead } from '../../lib/utils/ahead';
import { parseAddresses } from '../../lib/utils/compose';
import { composing } from '../../lib/utils/format';
import { written } from '../../lib/utils/html';
import { chord } from '../../lib/utils/keys';
import { quotes } from '../../lib/utils/pictures';
import { quiet } from '../../lib/utils/trusted';
import * as app from '../app';
import { after, calm } from '../kit/clock';
import { lies } from '../kit/bed';
import { begins, h } from '../kit/dom';
import { face } from '../kit/face';
import { middle } from '../kit/fly';
import { Folds, place } from '../kit/folds';
import type { Item } from '../kit/card';
import { I } from '../kit/icons';
import type { Box } from '../kit/liquid';
import { clamp } from '../kit/spring';
import { net } from '../net';
import { frame } from '../real/borrow.svelte';
import { person, people, t, beside, type Id, type Letter } from '../world';
import type { When } from './boxes';
import { Desk, big, leaves, returned, split, type Trip } from './desk';
import { Files, lets } from './files';
import { look } from './later';
import { rebuild } from './plain';
import { pictured, post } from './post';
import { end, field, fill } from './text';
import { From, To, remarks } from './to';

const { list, page, side, time, at } = app;

/** How far the button begins from the right end of what stands above the list. That stays the same however narrow the list
    gets, and is measured only when it looks different: it is asked for in every picture. */
let stands = { as: '', by: 0, y: 0, h: 0 };
const button = (): Box => {
  if (at.phone) return app.small.pen();
  const [w, head] = [app.write, app.head];
  const p = at.pane;
  const as = `${head.className} ${w.className}`;
  if (as !== stands.as) stands = { as, by: head.offsetWidth - w.offsetLeft, y: w.offsetTop, h: w.offsetHeight };
  const wide = list.w + 16;
  // Above the faces it stands in the middle.
  const x = head.classList.contains('thin') ? (wide - 32) / 2 : wide - stands.by;
  // It goes on under the sheet, so that the upper edges of both are one line.
  return { x: p.x + x - 5, y: p.y + stands.y - 5, w: list.w + 13 - x + Math.min(46, app.open.x * 200), h: stands.h + 10, r: 14 };
};

/** A letter that goes on to somebody else, as it stands in the new one: whose it is, when it came, and what it says. */
export function passed(tail: string, d: DraftInput): { el: HTMLElement; end: () => void } {
  const box = new DOMParser().parseFromString(quiet(tail), 'text/html').querySelector('.envelope-forward');
  const lines = [''];
  const rest = document.implementation.createHTMLDocument('').createElement('div');
  let head = true;
  for (const n of [...(box?.childNodes ?? [])]) {
    if (!head) rest.append(n);
    else if (n.nodeName !== 'BR') lines[lines.length - 1] += n.textContent ?? '';
    else if (lines.at(-1)!.trim()) lines.push('');
    else head = false;
  }
  // "From: Maya Chen <maya@lumen.dev>", whatever the language calls it.
  const says = (i: number) => (lines[i] ?? '').replace(/^[^:：]*[:：]\s*/, '').trim();
  const by = parseAddresses(says(1))[0];
  const who = by ? person(by) : 'nobody';
  const remote = quotes(d, by && { from: by, crypto: null });
  const w = written(rest.innerHTML, { allowRemote: remote, inlineUrl: () => '', dark: ui.isDark, darkenDesigned: false, collapseQuotes: true });
  const top = h('header', null, by ? face(who, 24) : null, h('b', null, who === 'you' ? t('message.senderMe') : by ? people[who].name : says(1)), h('small', null, says(2)));
  if (!w.designed) return { el: h('div.passed', null, top, h('div.text', null, rebuild(w.body))), end: () => {} };
  const sheet = h('div.framed');
  const it = frame(sheet, { id: d.replyToMessageId ?? 0, accountId: d.accountId, from: by ?? null, attachments: [], body: { html: rest.innerHTML, text: null } } as unknown as MessageView, remote, { stats: () => {}, image: () => {} });
  return { el: h('div.passed', null, top, sheet), end: () => it.end() };
}

export class Writer extends Desk {
  on = false;
  /** The letter that was open before. */
  private before: Letter | null = null;
  /** The letter that is there again when one puts the writing away. */
  get over() {
    return this.on ? this.before : null;
  }
  private seen = { focus: 0, anew: 0 };
  /** One that is on its way back here. */
  private flying = 0;
  readonly to = new To(() => this.whose(), () => this.about.focus(), undefined, (f) => this.eases(f));
  readonly cc = new To(() => this.whose(), () => this.bcc.input.focus(), t('composer.cc'), (f) => this.eases(f));
  readonly bcc = new To(() => this.whose(), () => this.about.focus(), t('composer.bcc'), (f) => this.eases(f));
  /** Others may know of it. That is asked for seldom, so there is only a word for it. */
  private others = h('button.copies', { type: 'button', title: beside(t('composer.cc'), t('composer.bcc')), onpointerdown: (e: Event) => e.preventDefault(), onclick: (e: Event) => (e.stopPropagation(), this.copies()) }, t('composer.cc'));
  private lines = [h('div.whose', { 'data-id': 'cc' }, this.cc.el), h('div.whose', { 'data-id': 'bcc' }, this.bcc.el)];
  /** What one says again and again. It is offered so long as nothing is written yet. */
  private given = h('div.texts');
  private below = h('div.along');
  private below_ = () => {};
  private remark = h('p.remark.whence');
  private peeks = h('button.tail', { type: 'button', title: t('composer.showQuotedText'), 'aria-label': t('composer.showQuotedText'), html: I.more, onpointerdown: (e: Event) => e.preventDefault(), onclick: () => this.quotes() });
  readonly about = field('about', t('composer.subject'), () => this.changed());
  readonly go = h('button.send', { type: 'button', title: `${t('common.send')}  ${chord('Ctrl Enter')}`, 'aria-label': t('common.send'), onclick: () => void this.send() }, h('span', null, t('common.send')), h('i', { html: I.up }));
  readonly from = new From(() => this.c?.data ?? null, (i) => this.as(i));
  private top = h('div.whose', null, this.to.el, this.others, this.from.el);
  readonly inner = h('div.inner', null, this.top, this.remark, this.about, this.marks, this.pen.el, this.peeks, this.given, this.below, this.files.el);
  protected folds = new Folds(this.inner);
  readonly body = h('div.body', null, this.inner);
  readonly bar = h('div.bar', null, h('button.round', { type: 'button', title: `${t('common.close')}  Esc`, 'aria-label': t('common.close'), html: I.close, onclick: () => this.puts() }));
  readonly acts = h('div.acts', null, big('trash', t('composer.discardDraft'), I.trash, () => this.throws()), this.files.button, this.letters, this.offers.button, this.dots, this.ear.el, this.clock, this.go);
  readonly foot = h('div.foot', null, this.acts);
  private readonly bed = h('div.bed', null, this.body, this.bar, this.foot);
  readonly el = h('article.page.writer.out-of-sight', { role: 'dialog', 'aria-label': t('composer.titleNewMessage') }, this.bed, lets());

  constructor() {
    super();
    app.pane.append(this.el);
    const all = [this.to, this.cc, this.bcc];
    for (const x of all) {
      x.not = () => all.filter((o) => o !== x).flatMap((o) => o.all);
      x.others = () => all.filter((o) => o !== x);
    }
    for (const x of [this.cc, this.bcc]) x.input.addEventListener('blur', () => after(200, () => this.lines.some((l) => l.contains(document.activeElement)) || this.copies(false)));
    Files.over(this.el, () => (this.c ? this.files : null));
    // Below what is written one writes on.
    begins(this.body, (e) => {
      if (e.button || (e.target as Element).closest('.whose, .about, .own-words, .file, .guess, .texts, .along, .marks, .tail')) return;
      e.preventDefault();
      this.pen.focus(true);
    });
    this.about.addEventListener('keydown', (e) => (e.key === 'Enter' || (e.key === 'Tab' && !e.shiftKey)) && !(e.ctrlKey || e.metaKey) && !composing(e) && (e.preventDefault(), this.pen.focus()));
    this.el.addEventListener('keydown', (e) => {
      if (e.defaultPrevented || composing(e)) return;
      if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) void this.send();
      else if (e.key === 'Escape') this.puts();
      else return;
      e.preventDefault();
      e.stopPropagation();
    });
  }
  who(): Id[] {
    return (this.to?.all ?? []).map((a) => person(a));
  }
  hint() {
    return t('composer.messagePlaceholder');
  }
  ready() {
    return Promise.resolve(this.c);
  }
  /** Whether it says anything at all. */
  private get says() {
    return this.some || !!this.tail || !!this.about.textContent?.trim();
  }
  protected can() {
    for (const x of [this.to, this.cc, this.bcc]) x.flush();
    if (![this.to, this.cc, this.bcc].some((x) => x.all.length)) return this.to.input.focus(), false;
    return this.says || (this.about.focus(), false);
  }
  protected corrects() {
    this.to.input.focus();
  }
  private known: Address[][] = [];
  protected writes(d: DraftInput) {
    super.writes(d);
    const now = [this.to.all, this.cc.all, this.bcc.all];
    (['to', 'cc', 'bcc'] as const).forEach((k, i) => now[i] !== this.known[i] && (d[k] = now[i]));
    this.known = now;
    const about = (this.about.textContent ?? '').replace(/\s+/g, ' ');
    if (d.subject !== about) d.subject = about;
  }
  /** Somebody else gets it now. */
  private whose() {
    if (this.lays) return;
    this.changed();
    this.from.guess(this.to.all);
    this.offers.whom();
    this.crypt.whom();
  }
  /** It comes from another address: its signature takes the place of the old one. */
  private as(i: Identity) {
    const d = this.c?.data;
    if (!d) return;
    d.identityId = i.id;
    d.accountId = i.accountId;
    // An address kept from a draft that was written elsewhere gives way to it.
    d.from = null;
    this.lays = true;
    this.pen.sign(compose.signatureOf(d));
    this.lays = false;
    this.changed();
    this.crypt.whom();
    app.wake();
  }
  protected names(s: string) {
    if (this.about.textContent?.trim()) return;
    fill(this.about, s);
    this.changed();
  }
  protected laid() {
    this.peeks.remove();
  }
  protected shows() {
    super.shows();
    const d = this.c?.data;
    if (!d) return;
    this.given_();
    const says = remarks(d).join(' ');
    if (this.remark.textContent !== says) this.folds.change(() => (this.remark.textContent = says));
    this.go.classList.toggle('ready', [this.to, this.cc, this.bcc].some((x) => x.all.length) && this.says);
  }
  /** What one could begin with. */
  private given_() {
    const all = !this.pen.some && !this.tail && !this.offers.some ? ui.settings.templates.slice(0, 4) : [];
    if (all.length === this.given.childElementCount) return;
    const more = ui.settings.templates.length > all.length;
    const b = (name: string, does: (el: HTMLElement) => void) => h('button', { type: 'button', onpointerdown: (e: Event) => e.preventDefault(), onclick: (e: Event) => does(e.currentTarget as HTMLElement) }, name);
    this.given.replaceChildren(...all.map((x) => b(x.name, () => this.takesText(x))), ...(all.length && more ? [b('…', (el) => this.texts(el))] : []));
  }
  /** Whom it goes to may take a line less now, and what is below comes up to it. */
  private eases(f: () => void) {
    !this.lays && this.el.style.visibility === 'visible' ? this.folds.change(f) : f();
  }
  /** Two more lines, or none if nobody stands in them. */
  private copies(on = true) {
    const some = this.cc.all.length + this.bcc.all.length > 0;
    if (!on && (some || this.cc.input.value || this.bcc.input.value)) return;
    if (this.lines[0].isConnected === on) return void (on && !this.lays && this.cc.input.focus({ preventScroll: true }));
    const f = () => (on ? this.top.after(...this.lines) : this.lines.forEach((x) => x.remove()), this.others.classList.toggle('used', on));
    this.lays ? f() : this.folds.change(f);
    if (on && !this.lays && !some) this.cc.input.focus({ preventScroll: true });
  }

  // ---------- Which letter it is ----------

  /** The app says which one lies here now, or that there is none. */
  takes(c: ComposerState | null) {
    const was = this.c;
    if (c && c.key === this.flying) return;
    if (c && was?.key === c.key) {
      if (c.anew !== this.seen.anew) this.renews(c);
      if (!this.on) this.unfold();
      else if (c.focus !== this.seen.focus) this.focus();
      this.seen = { focus: c.focus, anew: c.anew };
      return;
    }
    if (!c) {
      if (!was) return;
      if (this.there(was)) return this.on ? this.hide() : undefined;
      if (this.going?.key === was.key) return this.goes(was);
      this.hide();
      return this.clears();
    }
    const trip = returned(c.data);
    const lands = () => ((this.flying = 0), this.there(c) && this.lands(c, !!trip?.flies));
    if (trip?.flies) return (this.flying = c.key), trip.back(lands);
    trip?.back(() => {});
    lands();
  }
  private lands(c: ComposerState, flies = false) {
    const from = !flies && c.data.mode === 'forward' ? this.under(c) : null;
    this.load(c);
    this.on ? this.comes() : this.unfold(flies || !!from);
    if (from) this.rooms(from);
  }
  private load(c: ComposerState) {
    this.lays = true;
    this.c = c;
    this.seen = { focus: c.focus, anew: c.anew };
    const d = c.data;
    const [body, tail] = split(d.html);
    this.tail = tail;
    this.to.set([...d.to]);
    this.cc.set([...d.cc]);
    this.bcc.set([...d.bcc]);
    this.known = [this.to.all, this.cc.all, this.bcc.all];
    this.copies(d.cc.length + d.bcc.length > 0);
    fill(this.about, d.subject);
    this.pen.begin(body, quotes(d) ? undefined : (compose.signatureOf(d) ?? ''));
    this.filed([...d.attachments]);
    this.from.begin((d.mode ?? 'new') !== 'new' || c.draftId !== null || !!app.lens);
    this.along();
    this.crypt.begin();
    this.ear.stop();
    this.body.scrollTop = 0;
    this.shows();
    this.lays = false;
  }
  /** Somebody has gone on with it on another device. */
  private renews(c: ComposerState) {
    this.lays = true;
    const d = c.data;
    const [body, tail] = split(d.html);
    this.tail = tail;
    this.pen.renew(body);
    this.to.set([...d.to]);
    this.cc.set([...d.cc]);
    this.bcc.set([...d.bcc]);
    this.known = [this.to.all, this.cc.all, this.bcc.all];
    if (d.cc.length + d.bcc.length) this.copies();
    fill(this.about, d.subject);
    this.filed([...d.attachments]);
    this.from.draw();
    this.along();
    this.shows();
    this.lays = false;
  }
  /** Nothing lies here any more. */
  private clears() {
    this.lays = true;
    this.c = null;
    this.tail = '';
    this.pen.stop();
    this.filed([]);
    this.along();
    this.ear.stop();
    this.marked();
    this.lays = false;
  }
  /** What is passed on, or what it answers to. */
  private along() {
    this.below_();
    this.below_ = () => {};
    const d = this.c?.data;
    const on = !!this.tail && d?.mode === 'forward';
    this.peeks.hidden = !this.tail || on;
    if (!this.peeks.isConnected && this.tail) this.pen.el.after(this.peeks);
    if (!on) return this.below.replaceChildren();
    const it = passed(this.tail, d!);
    this.below_ = it.end;
    const act = (name: string, icon: typeof I.close, does: () => void) => h('button.icon', { type: 'button', title: name, 'aria-label': name, html: icon, onclick: does });
    this.below.replaceChildren(it.el, h('div.along-acts', null, act(t('common.edit'), I.pen, () => this.quotes()), act(t('look.write.leaves'), I.close, () => this.folds.change(() => ((this.tail = ''), this.along(), this.changed())))));
  }
  quotes() {
    super.quotes();
    this.along();
  }

  // ---------- The sheet ----------

  /** One writes where something is missing first. What was typed while it was on its way here goes there, too. */
  private focus() {
    const words = takeAhead();
    const line = words.replace(/\n/g, '');
    if (!this.to.all.length && !this.cc.all.length) {
      const { input } = this.to;
      input.focus({ preventScroll: true });
      if (line.trim()) (input.value = line), after(0, () => input.dispatchEvent(new Event('input')));
    } else if (!this.about.textContent?.trim()) {
      if (line.trim()) fill(this.about, line), this.changed();
      end(this.about);
    } else this.pen.focus(), this.pen.types(words);
  }
  private unfold(flies = false) {
    if (at.place === 'calendar') app.go(app.box());
    this.on = true;
    this.before = app.open.to && !app.other ? page.letter : null;
    app.write.classList.add('used');
    this.onturn();
    app.put({ el: this.el, of: () => String(this.c?.data.accountId ?? '') || null, place: this.place, shut: () => this.puts() });
    list.cur?.el.classList.remove('cur');
    if (!app.open.to) {
      list.flap.on.jump(1);
      list.flap.go(button, true);
      app.unfold(null);
    } else list.flap.go(button);
    time.point(null);
    this.offers.lie(true);
    // What can't be seen can't be written in.
    this.el.style.visibility = 'visible';
    app.wake();
    this.comes(flies);
  }
  protected more_(): Item[] {
    // A page can't have a second window, nor can a phone; the app can.
    return !api.windowed || at.phone || (at.alone && !this.before) ? [] : [{ label: t('composer.popOut'), icon: I.grow, line: true, does: () => this.c && (this.ends(), this.writes(this.c.data), void compose.popOut(this.c.key)) }];
  }
  /** Its lines come in, one after the other. */
  private comes(still = false) {
    if (!calm() && !still) [...this.inner.children].forEach((c, i) => c.animate([{ transform: 'translateY(12px)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 300, delay: 30 + i * 28, easing: 'cubic-bezier(.2,.9,.25,1)', fill: 'backwards' }));
    this.focus();
  }
  private place = (s: Box, full: number, clear: number, tall = s.h) => lies(this.el, this.bed, s, full, tall, [this.body, this.bar, this.foot], clear);
  protected escapes() {
    this.puts();
  }
  goesHome = (_: ComposerState) => false;
  /** It is there now, or it isn't any more. */
  onturn = () => {};
  /** What still stands in the lines above belongs to it, too. */
  private ends() {
    for (const x of [this.to, this.cc, this.bcc]) x.flush();
  }
  /** Puts it away as it is: the button then says that something is waiting there. If nothing is written, nothing waits. */
  puts() {
    const { c } = this;
    if (!c) return this.hide();
    this.ends();
    // A window of its own shuts. What was written is a draft then, and that is said in the main window.
    if (at.alone && !this.before) return void (this.writes(c.data), compose.close(c.key));
    const some = this.says || this.to.all.length + this.cc.all.length + this.bcc.all.length > 0;
    if (some) {
      this.writes(c.data);
      this.hide();
      // What was taken out of the line below a letter goes back there.
      if (this.goesHome(c)) this.clears();
      else (c.minimized = true), void compose.rest(c.key);
    } else {
      this.hide();
      this.clears();
      compose.drop(c.key);
    }
  }
  /** One doesn't want it any more. */
  private throws() {
    const { c } = this;
    if (!c) return;
    const some = this.says || this.to.all.length > 0;
    some ? void compose.discard(c.key) : this.puts();
  }
  private hide(flies = false) {
    if (!this.on) return;
    this.on = false;
    if (this.el.contains(document.activeElement)) (document.activeElement as HTMLElement).blur();
    this.ear.stop();
    // What one offers in a letter that isn't written yet is nobody's business in the calendar.
    this.offers.lie(false);
    app.write.classList.remove('used');
    this.onturn();
    list.cur = null;
    time.point(null);
    // Something else lies there already.
    if (app.other?.el !== this.el) return;
    const r = this.before && list.rows.find((x) => x.letter === this.before && !x.gone);
    if (r) app.put(null), app.show(r);
    else app.fold(flies);
  }

  // ---------- A letter that goes on ----------

  /** Where the letter lies that is passed on, if one sees it. */
  private under(c: ComposerState) {
    const { letter } = page;
    if (!app.open.to || app.other || at.phone || !letter?.messages?.some((m) => m.id === c.data.replyToMessageId)) return null;
    const el = page.inner.querySelector(`.said[data-message="${c.data.replyToMessageId}"] :is(.text, .framed)`);
    const b = el?.getBoundingClientRect();
    return b?.height ? { top: b.top, high: page.el.getBoundingClientRect().top } : null;
  }
  /** It is the same letter: it only makes room above itself. */
  private rooms({ top, high }: { top: number; high: number }) {
    const words = this.below.querySelector<HTMLElement>('.text, .framed');
    if (!words || calm()) return;
    for (const c of this.inner.children) if (c !== this.below) c.animate([{ transform: 'translateY(12px)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 300, delay: 40, easing: 'cubic-bezier(.2,.9,.25,1)', fill: 'backwards' });
    // It gets the place of the letter's sheet, so it is as wide as that one.
    for (const k of ['width', 'height']) this.el.style.setProperty(k, page.el.style.getPropertyValue(k));
    this.el.style.setProperty('--full', page.el.style.getPropertyValue('--full'));
    const by = top - high - place(words, this.el)[1] + this.body.scrollTop;
    this.below.animate([{ transform: `translateY(${clamp(by, -420, 420).toFixed(0)}px)` }, { transform: 'none' }], { duration: 440, easing: 'cubic-bezier(.2,1.02,.3,1)' });
    if (words.matches('.text')) words.animate([{ color: 'var(--t1)' }, {}], { duration: 440 });
    this.below.querySelector('header')!.animate([{ opacity: 0 }, { opacity: 0, offset: 0.35 }, { opacity: 1 }], { duration: 440 });
  }

  // ---------- Out ----------

  private goes(was: ComposerState) {
    const { w } = this.going!;
    this.going = null;
    const from = { ...at.sheet };
    const words = pictured(this.body, from.w);
    const own = String(was.data.accountId);
    const l = this.asLetter();
    const trip = flight(was.data, { from, words, own, l, w });
    this.hide(true);
    this.clears();
    trip.goes();
  }
}
/** Something written flies off, and comes back if one wants it to. Used by whoever writes, wherever that is. */
export function flight(d: DraftInput, o: { from: Box; words: HTMLElement; own: Id; l: Letter; w?: When }): Trip & { goes: () => void } {
  const { w, l, own, words } = o;
  const seen = !!w && !at.phone && at.strip > 0;
  const into = w || !net.on ? 'later' : 'sent';
  // Out of a window of its own it flies up and away.
  const goal = () => (at.alone && !seen ? { x: at.W / 2, y: -at.H * 0.12, s: 1.5 } : seen ? time.spot(w!.day, w!.min) : middle(side.icon(into)));
  const id = () => (trip.outbox ? `ro${trip.outbox}` : 'goes');
  const lies = () => time.slip(id()) ?? time.slip('goes') ?? time.slip('later');
  const lying = () => ({ id: id(), day: w!.day, from: w!.min, to: w!.min + 25, title: people[l.who]?.name ?? '', who: [l.who], rest: l });
  const trip: Trip & { goes: () => void } = {
    w, flies: true,
    sent: (n) => {
      const was = id();
      trip.outbox = n;
      // What lies there already gets the name it has from now on.
      if (seen && trip.landed && time.book.get(was)) time.book.drop(was), time.book.put(lying(), false);
    },
    goes: () => {
      // Its place in the calendar is outlined while it is on its way, and it becomes what lies there.
      if (seen) look(l, w!);
      post({ from: o.from, words, own, to: goal, lies: seen ? () => lies()?.el.getBoundingClientRect() : undefined, then: () => {
        trip.landed = true;
        if (!w || !seen) return side.gulp(into);
        time.book.haunt(null);
        const note = lying();
        time.book.put(note, false);
        // For a moment one sees it lying there, then the day comes back.
        time.point(note);
        after(0, () => time.slip(id())?.nod());
        after(1500, () => time.it === note.id && app.about(app.open.to && !app.other ? page.letter : null));
      } });
    },
    back: (lands, onto) => {
      const from = seen ? lies()?.el.getBoundingClientRect() : undefined;
      if (seen) time.book.drop(id());
      post({ back: true, from: onto, words, own, to: goal, lies: from && (() => from), veils: !onto, then: lands });
    },
  };
  leaves(d, trip);
  return trip;
}
export const writer = new Writer();
