// The line below a letter, in which one answers. The button that is pressed (replies.ts) becomes it. It gets as high as what
// one writes, and when that goes out the words go up from it and lie down as the last ones of the conversation. What one has
// begun waits in its line until one comes back.
import { api } from '../../lib/api';
import type { Address, DraftAttachment, DraftInput, MessageView } from '../../lib/api/types';
import { compose, quoteText, type ComposerState } from '../../lib/stores/compose.svelte';
import { mail } from '../../lib/stores/mail.svelte';
import { isContained, pgp } from '../../lib/stores/pgp.svelte';
import { errorMessage, toasts } from '../../lib/stores/toasts.svelte';
import { takeAhead } from '../../lib/utils/ahead';
import { messageDate } from '../../lib/utils/format';
import { htmlToText } from '../../lib/utils/html';
import { chord } from '../../lib/utils/keys';
import { quotes } from '../../lib/utils/pictures';
import * as app from '../app';
import { card, source, type Item } from '../kit/card';
import { after, calm, run } from '../kit/clock';
import { begins, h } from '../kit/dom';
import { face } from '../kit/face';
import { Folds } from '../kit/folds';
import { I } from '../kit/icons';
import type { Box } from '../kit/liquid';
import { Spring, clamp, smooth } from '../kit/spring';
import { sight } from '../kit/sight';
import { net } from '../net';
import { set } from '../set';
import { beside, brief, listed, people, person, t, type Id, type Letter } from '../world';
import * as boxes from './boxes';
import { big, Desk, leaves, returned, tripOf, type Mark, type Trip } from './desk';
import { Files, lets } from './files';
import { pictured } from './post';
import { replies } from './replies';
import { flight } from './write';

const { page, side, list } = app;

/** Somebody the answer can go to, and as what. */
interface One { id: Id; a: Address; in: 'to' | 'cc' | 'bcc' }
/** The words end here: a signature and what one answers to go along without being shown. */
const cut = (html: string): [string, string] => {
  const i = html.search(/<div class="envelope-(?:signature|quote|forward)"/);
  return i < 0 ? [html, ''] : [html.slice(0, i), html.slice(i)];
};
const own = (a: Address) => mail.meEmails.has(a.email.trim().toLowerCase());
/** The conversation it belongs to. */
const talk = (l: Letter) => l.row.threadId ?? l.row.id;
/** Whom an answer to it can go to: first those it is for, then everybody else who has it. */
function everybody(m: MessageView): One[] {
  const mine = !!m.from && own(m.from);
  const first = mine ? m.to : m.replyTo.length ? m.replyTo : m.from ? [m.from] : [];
  const out: One[] = [];
  const add = (all: Address[], as: One['in']) => {
    for (const a of all) {
      const id = person(a);
      if (!own(a) && !out.some((x) => x.id === id)) out.push({ id, a, in: as });
    }
  };
  add(first, 'to');
  add(mine ? [] : m.to, 'to');
  add(m.cc, 'cc');
  // Whoever writes to themselves gets their own answer, too.
  return out.length || !first.length ? out : [{ id: 'you', a: first[0], in: 'to' }];
}
/** How many of them an answer is for if it is only for one. */
const firsts = (m: MessageView) => new Set((m.from && own(m.from) ? m.to : m.replyTo.length ? m.replyTo : m.from ? [m.from] : []).map((a) => person(a)));
const boxOf = (el: HTMLElement): Box => {
  const r = el.getBoundingClientRect();
  return { x: r.left, y: r.top, w: r.width, h: r.height, r: 18 };
};
/** More faces than that, and the rest are only counted until one wants to see them. */
const MANY = 7;

const LONGER: [number, number] = [30, 0.86];
const SWELLS: [number, number] = [21, 0.8];
/** Something one has begun to write, and gone away from. */
interface Begun { id?: () => number | null; m?: MessageView; says: string }
/** Something one has sent, as long as it isn't among the messages of the conversation. */
interface Sent { m: MessageView; known: Set<number>; html: string }

class Reply extends Desk {
  /** Whose line it is. */
  private l: Letter | null = null;
  /** What one answers to, if that isn't the last message. */
  private m: MessageView | null = null;
  private all: One[] = [];
  private to = new Set<Id>();
  private whom = h('div.whom');
  private begun = h('button.begun', { type: 'button', onclick: () => void this.begin() });
  private lies: Begun | null = null;
  /** It is being made: by then one may have gone on to another letter. */
  private start: { p: Promise<ComposerState | null>; gone: { html: string; files: DraftAttachment[] } | null } | null = null;
  private within = h('div.within', null, this.whom, this.marks, this.pen.el, this.files.el);
  protected folds: Folds = new Folds(this.within, () => this.fit());
  readonly go = h('button.send.round', { type: 'button', title: `${t('common.send')}  ${chord('Ctrl Enter')}`, 'aria-label': t('common.send'), html: I.up, onclick: () => void this.send() });
  private acts = h('div.acts', null, big('trash', t('composer.discardDraft'), I.trash, () => this.throws()), this.files.button, this.letters, this.offers.button, this.dots, this.ear.el, this.clock);
  /** The button it was, so long as one still sees it. */
  private button = h('div.was-one', { 'aria-hidden': 'true' });
  readonly el = h('div.reply', { role: 'group', 'aria-label': t('threadList.reply') }, this.within, this.begun, this.acts, this.go, this.button);
  private h = new Spring(40, LONGER);
  /** 0: it is a button. 1: it is a line, as long as there is room. */
  private k = new Spring(0, SWELLS);
  /** Which of the buttons it comes from, and goes back to. */
  private from = replies.one.reply;
  /** One has changed something about it since it lies here. */
  private touched = false;
  /** Whether it has failed to begin. It is said once, not at every key. */
  private failed = 0;
  /** What was begun in a conversation and hasn't gone out. */
  private kept = new Map<number, Begun>();
  private sent = new Map<number, Sent[]>();
  /** Drafts that are done with. As long as the server hasn't heard of that they still lie among the messages. */
  private over = new Map<number, { ids: Set<number>; at: number }>();

  constructor() {
    super();
    page.foot.append(replies.el, this.el);
    replies.onpress = (w) => (w === 'forward' ? this.l && this.onforward(this.l) : void this.begin(w === 'all'));
    page.el.append(lets());
    Files.over(page.el, () => (page.foot.classList.contains('none') || app.other ? null : this.files));
    begins(this.el, (e) => {
      if (e.button || (e.target as Element).closest(this.pen.begun ? 'button, .own-words, .file, .mark' : 'button, .file, .mark')) return;
      e.preventDefault();
      if (this.lies) void this.begin();
      // While it folds back it is its button again.
      else if (!this.el.classList.contains('on')) void this.begin(this.from === replies.one.all);
      else this.pen.focus(true);
    });
    this.el.addEventListener('keydown', (e) => {
      if (e.defaultPrevented) return;
      if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) void this.send();
      else if (e.key === 'Escape') (document.activeElement as HTMLElement | null)?.blur();
      else return;
      e.preventDefault();
      e.stopPropagation();
    });
    page.sending = (l) => this.sent.get(talk(l))?.map((x) => x.m) ?? [];
    page.held = (m, l) => this.dead(m) || (this.l === l && m === l.messages?.findLast((x) => x.flags.draft && !this.dead(x)) && (!!this.lies || !!this.c));
  }

  // ---------- Whom it goes to ----------

  who(): Id[] {
    return (this.all ?? []).filter((x) => this.to.has(x.id)).map((x) => x.id);
  }
  hint() {
    const ids = this.who();
    if (!ids.length) return t('composer.replyPlaceholder');
    const again = !!this.l && (this.sent.has(talk(this.l)) || !!this.at?.from && own(this.at.from));
    if (ids.length > 2) return t(again ? 'look.reply.again' : 'look.reply.to', { name: t('look.write.toMany', { name: brief(ids[0]), count: ids.length - 1 }) });
    return t(again ? 'look.reply.again' : 'look.reply.to', { name: listed(ids.map(brief)) });
  }
  /** The message it answers. */
  private get at(): MessageView | null {
    return this.m ?? (this.l ? page.last() : null);
  }
  /** Who it could go to, and who of them gets it if nobody says anything else. */
  private asks(all = set.all) {
    const m = this.at;
    this.all = m ? everybody(m) : [];
    const first = m ? firsts(m) : new Set<Id>();
    this.to = new Set(this.all.filter((x) => all || first.has(x.id)).map((x) => x.id));
    this.faces();
  }
  /** A face that is pressed is in or out. */
  private faces(more = false) {
    const some = this.all.length > 1 ? this.all : [];
    const seen = more || some.length <= MANY + 1 ? some : some.slice(0, MANY);
    replies.many(some.length > 0);
    this.whom.replaceChildren(...seen.map(({ id, a, in: as }) => {
      const on = this.to.has(id);
      const says = `${as === 'to' ? '' : `${t(as === 'cc' ? 'composer.cc' : 'composer.bcc')}: `}${people[id].name === a.email ? a.email : `${people[id].name} (${a.email})`}`;
      return h(`button.whom-one${on ? '.on' : ''}`, { type: 'button', title: says, 'aria-pressed': String(on), 'aria-label': says, 'data-id': id, onpointerdown: (e: Event) => e.preventDefault(), onclick: () => this.turns(id) }, face(id, 24), h('span', null, brief(id)));
    }), ...(seen.length < some.length ? [h('button.whom-one.rest', { type: 'button', onpointerdown: (e: Event) => e.preventDefault(), onclick: () => this.folds.change(() => this.faces(true)) }, `+${some.length - seen.length}`)] : []));
    this.pen.hints();
  }
  private turns(id: Id) {
    const on = this.to.has(id);
    // Somebody has to get it.
    if (on && this.to.size === 1) return;
    on ? this.to.delete(id) : this.to.add(id);
    const el = [...this.whom.children].find((x) => (x as HTMLElement).dataset.id === id);
    el?.classList.toggle('on', !on);
    el?.setAttribute('aria-pressed', String(!on));
    this.goesTo();
  }
  private goesTo() {
    this.pen.hints();
    this.offers.whom();
    this.changed();
    this.crypt.whom();
  }
  protected writes(d: DraftInput) {
    super.writes(d);
    const some = (as: One['in']) => this.all.filter((x) => x.in === as && this.to.has(x.id)).map((x) => ({ ...x.a }));
    const [to, cc, bcc] = [some('to'), some('cc'), some('bcc')];
    const now = to.length ? { to, cc, bcc } : { to: cc, cc: [], bcc };
    for (const k of ['to', 'cc', 'bcc'] as const) if (JSON.stringify(d[k]) !== JSON.stringify(now[k])) d[k] = now[k];
    const mode = to.length + cc.length > 1 ? 'replyAll' : 'reply';
    if (d.mode !== mode) d.mode = mode;
  }

  // ---------- Which letter it is ----------

  /** Another letter lies open. */
  show(l: Letter) {
    this.leave();
    this.l = l;
    this.m = null;
    this.failed = 0;
    this.from = replies.one.reply;
    this.lies = this.kept.get(talk(l)) ?? null;
    this.lays = true;
    this.pen.stop();
    this.filed([]);
    this.lays = false;
    this.filled(l);
    this.off(true);
  }
  /** Its messages are here, or more of them than before. */
  filled(l: Letter) {
    if (this.l !== l || this.c || this.start) return;
    // Something that was begun elsewhere lies among them.
    const begun = l.messages?.findLast((m) => m.flags.draft && !this.dead(m));
    if (begun && !this.lies) this.lies = { m: begun, says: begun.body ? htmlToText(cut(begun.body.html ?? '')[0]).trim() || begun.body.text || '' : begun.snippet };
    this.asks();
    this.answers(!l.outbox && l.box !== 'drafts' && !!this.at);
    this.rests();
  }
  private dies() {
    const { l } = this;
    if (l) this.over.set(talk(l), { ids: new Set([...(this.over.get(talk(l))?.ids ?? []), ...(l.messages ?? []).filter((m) => m.flags.draft).map((m) => m.id)]), at: Date.now() });
  }
  dead(m: MessageView) {
    const x = this.over.get(m.threadId);
    return !!x && (x.ids.has(m.id) || (Date.now() - x.at < 180_000 && m.date < x.at + 3000));
  }
  /** Whether there is anything to answer. */
  private answers(on: boolean) {
    page.foot.classList.toggle('none', !on);
    this.fit(true);
  }
  /** What one has begun lies in the line. Pressing it goes on with it. */
  private rests() {
    const { lies } = this;
    this.el.classList.toggle('waits-for', !!lies);
    this.begun.replaceChildren(...(lies ? [h('em', null, t('threadRow.draft')), h('span', null, lies.says.replace(/\s+/g, ' ').slice(0, 200))] : []));
  }
  /** One goes on to something else. What is written here is kept. */
  leave() {
    const { c, l, start } = this;
    if (!l) return;
    const key = talk(l);
    const says = this.pen.text();
    const some = this.some || !!this.said_();
    this.l = null;
    this.c = null;
    this.start = null;
    this.ear.stop();
    this.offers.lie(false);
    if (c) {
      if (some) {
        if (this.touched) this.writes(c.data);
        this.kept.set(key, { id: () => c.draftId, says });
        void compose.close(c.key, true);
      } else this.kept.delete(key), compose.drop(c.key);
    } else if (start && some) {
      start.gone = { html: this.pen.html(), files: [...this.files.all] };
      void start.p.then((x) => x && this.kept.set(key, { id: () => x.draftId, says }));
    }
    this.touched = false;
  }
  /** Something about it was set, even if nothing is written. */
  private said_ = () => !!this.c && (!!this.c.data.importance || !!this.c.data.requestReadReceipt || !!this.c.data.followUpDays);

  // ---------- It begins ----------

  ready(): Promise<ComposerState | null> {
    if (this.c) return Promise.resolve(this.c);
    if (this.start) return this.start.p;
    const start = (this.start = { p: Promise.resolve(null) as Promise<ComposerState | null>, gone: null as { html: string; files: DraftAttachment[] } | null });
    start.p = this.begins(start).finally(() => this.start === start && (this.start = null));
    return start.p;
  }
  private async begins(start: { gone: { html: string; files: DraftAttachment[] } | null }): Promise<ComposerState | null> {
    const { l } = this;
    if (!l) return null;
    if (this.lies) return this.goesOn(l, this.lies);
    if (!l.messages) await boxes.read(l);
    const m = this.l === l ? this.at : null;
    if (!m) return null;
    let d: DraftInput;
    try {
      // What is locked is opened first, so that the answer can say what it answers.
      if (isContained(m)) await pgp.open(m.id);
      d = await api.composeReply(m.id, 'replyAll', quoteText(m.date));
    } catch (e) {
      if (!this.failed && this.l === l) toasts.error(errorMessage(e));
      this.failed = performance.now();
      return null;
    }
    this.failed = 0;
    const [, tail] = cut(d.html);
    if (start.gone) {
      // One has gone on by now. What was written is kept all the same.
      d.html = start.gone.html + tail;
      d.attachments = [...d.attachments, ...start.gone.files];
      const c = compose.open(d, { inline: true, threadId: talk(l) });
      c.inline = true;
      await compose.close(c.key, true);
      return c;
    }
    if (this.l !== l) return null;
    const c = compose.open(d, { inline: true, threadId: talk(l), focus: 0 });
    c.inline = true;
    this.c = c;
    this.tail = tail;
    if (d.attachments.length) this.lays = true, this.filed([...d.attachments, ...this.files.all]), (this.lays = false);
    this.writes(c.data);
    this.crypt.begin();
    if (this.some) this.touch();
    this.shows();
    return c;
  }
  /** What one has begun earlier is taken up again. */
  private async goesOn(l: Letter, lies: Begun): Promise<ComposerState | null> {
    this.awaits = lies;
    const id = lies.id?.() ?? null;
    if (id !== null) await compose.openDraft(id);
    else if (lies.m) await compose.editMessage(lies.m);
    const c = this.l === l && !this.c ? compose.list.find((x) => this.wants(x)) : null;
    if (c) this.takes(c);
    this.awaits = null;
    if (this.l === l && !this.c) this.lies = null, this.kept.delete(talk(l)), this.rests();
    return this.c;
  }
  private awaits: Begun | null = null;
  /** Whether that is the one that belongs here: it was asked for, or it comes back. */
  wants(c: ComposerState): boolean {
    if (this.c || !this.l) return false;
    const trip = tripOf(c.data);
    if (trip?.line) return trip.line === this.l && !!app.open.to;
    const a = this.awaits;
    if (!a || !(c.data.mode === 'reply' || c.data.mode === 'replyAll')) return false;
    return a.id ? c.draftId === a.id() : !!a.m && c.sourceMessageId === a.m.id;
  }
  /** It lies in this line from now on. */
  takes(c: ComposerState) {
    const l = this.l!;
    const trip = returned(c.data);
    const typed = this.pen.begun && this.pen.some ? this.pen.html() : '';
    home.delete(c.key);
    this.c = c;
    c.inline = true;
    c.minimized = false;
    this.lies = null;
    this.kept.delete(talk(l));
    this.rests();
    page.foot.classList.remove('none');
    const d = c.data;
    this.m = (d.replyToMessageId !== page.last()?.id && l.messages?.find((m) => m.id === d.replyToMessageId)) || null;
    const [body, tail] = cut(d.html);
    this.lays = true;
    this.tail = tail;
    this.pen.begin(body, quotes(d, this.m ?? page.last(), l.box === 'spam') ? undefined : (compose.signatureOf(d) ?? ''));
    if (typed) this.pen.put(typed);
    this.filed([...d.attachments]);
    this.addressed(d);
    this.crypt.begin();
    this.lays = false;
    this.touched = false;
    this.seen = { focus: c.focus, anew: c.anew };
    // It comes back as the line it was.
    this.k.jump(1);
    this.shows();
    this.on();
    this.offers.lie(true);
    trip?.back(() => {}, boxOf(this.el));
    this.writesOn();
  }
  /** What was typed while the letter was still opening goes in here, too. */
  private writesOn() {
    // It has to be there first: what can't be seen can't be written in.
    this.on();
    app.small.tell();
    this.pen.focus();
    this.pen.types(takeAhead());
  }
  private seen = { focus: 0, anew: 0 };
  /** Those it is for, and those it could be for, too. */
  private addressed(d: DraftInput) {
    const m = this.at;
    this.all = [];
    for (const as of ['to', 'cc', 'bcc'] as const) for (const a of d[as]) if (!this.all.some((x) => x.id === person(a))) this.all.push({ id: person(a), a: { ...a }, in: as });
    this.to = new Set(this.all.map((x) => x.id));
    if (m) for (const x of everybody(m)) if (!this.all.some((y) => y.id === x.id)) this.all.push(x);
    this.faces();
  }
  /** What the app knows of it. It is gone, or somebody has gone on with it elsewhere. */
  looks() {
    const { c } = this;
    if (!c) return;
    if (!this.there(c)) {
      if (this.going?.key === c.key) return this.goes(c);
      // It was thrown away. Whoever takes that back finds it here again.
      leaves(c.data, { line: this.l!, back: () => {} });
      this.dies();
      this.c = null;
      this.ends();
      return;
    }
    if (c.anew !== this.seen.anew) {
      this.lays = true;
      const [body, tail] = cut(c.data.html);
      this.tail = tail;
      this.pen.renew(body);
      this.filed([...c.data.attachments]);
      this.addressed(c.data);
      this.lays = false;
      this.shows();
    } else if (c.focus !== this.seen.focus) this.writesOn();
    this.seen = { focus: c.focus, anew: c.anew };
  }

  // ---------- The line itself ----------

  protected changed() {
    if (this.lays) return;
    this.touched = true;
    if (!this.c && this.some && !(this.failed && performance.now() - this.failed < 4000)) void this.ready();
    super.changed();
  }
  protected touch() {
    this.touched = true;
    super.touch();
  }
  protected shows() {
    super.shows();
    this.go.classList.toggle('ready', this.some);
    if (this.some || this.marks.childElementCount) this.on();
    this.fit();
  }
  protected quiet() {
    app.about(app.open.to && !app.other ? page.letter : null);
  }
  /** What one answers, if it is an older one. */
  protected extra(): Mark[] {
    const { m } = this;
    if (!m) return [];
    return [{ id: 'at', icon: I.reply, says: beside(m.from && !own(m.from) ? brief(person(m.from)) : t('message.senderMe'), messageDate(m.date)), does: () => sight(page.inner.querySelector(`.said[data-message="${m.id}"]`), 'middle'), off: () => void this.answersTo(null) }];
  }
  protected focused(on: boolean) {
    if (on) {
      this.on();
      this.fit();
      void this.ready();
      return;
    }
    after(90, () => {
      const { el } = this;
      if (this.pen.focused || el.contains(document.activeElement) || (card && source && el.contains(source)) || this.some || this.marks.childElementCount || this.start) return;
      this.off();
    });
  }
  private on() {
    const { el } = this;
    if (el.classList.contains('on')) return;
    el.classList.add('on');
    page.foot.classList.add('writes');
    // What is in it is as wide from the first moment on as it will be.
    app.small.tell();
    el.style.setProperty('--full', `${app.at.phone ? app.small.long() : Math.min(640, replies.el.offsetWidth)}px`);
    if (this.k.x > 0.3) return;
    if (!this.from.offsetParent) this.from = replies.of(null);
    this.button.classList.toggle('main', this.from.classList.contains('main'));
    this.button.replaceChildren(h('span', null, ...[...this.from.children].map((x) => x.cloneNode(true) as HTMLElement)));
  }
  /** Nothing is written in it, and nobody is in it. */
  private off(now = false) {
    const { c } = this;
    if (c && !now) (this.c = null), compose.drop(c.key);
    this.crypt.begin();
    this.el.classList.remove('on');
    page.foot.classList.remove('writes');
    this.go.classList.toggle('ready', this.some);
    this.lays = true;
    this.marked();
    this.lays = false;
    this.fit(now);
  }
  /** Empty, as it was before one began. */
  private ends() {
    this.m = null;
    this.tail = '';
    this.lays = true;
    this.pen.stop();
    this.filed([]);
    this.lays = false;
    this.touched = false;
    this.ear.stop();
    this.asks();
    this.off(false);
  }
  /** Something lies on the line, this high. */
  above(high: number) {
    if (high === this.lifted) return;
    this.lifted = high;
    this.fit();
  }
  private lifted = 0;
  /** It begins with these words, and one goes on. */
  begins_(html: string) {
    this.pen.some ? this.pen.put(html) : this.pen.instead(html);
    void this.begin();
  }
  private follows = false;
  private was = false;
  private fit(now = false) {
    const on = this.el.classList.contains('on');
    // Only what was open can have been scrolled. Asking costs a layout of the whole letter.
    if (!on && this.was) this.within.scrollTop = this.el.scrollTop = 0;
    this.was = on;
    // Whoever has read to the end still sees the end above what they write. On a phone there is a lot of room below it, and
    // the last line or two may still have been behind the one they press.
    const { body } = page;
    if (now || this.h.still(0.05)) this.follows = !now && body.scrollTop + body.clientHeight > body.scrollHeight - (app.at.phone ? 110 : 12);
    const line = on || !!this.lies;
    const hh = page.foot.classList.contains('none') ? 0 : on ? Math.min(Math.max(200, page.el.offsetHeight - 220), Math.max(96, this.within.scrollHeight + 50)) : this.lies ? Math.max(48, replies.high) : replies.high;
    // A button swells, a line only gets longer.
    const by = !now && (+line !== this.k.to || !this.k.still(0.02)) ? SWELLS : LONGER;
    now ? (this.h.jump(hh), this.k.jump(+line)) : (this.h.go(hh, by), this.k.go(+line, by));
    app.rise.go(16 + hh + this.lifted);
    app.wake();
    this.step(0);
    run(this.step);
  }
  private grown = -1;
  /** On its way between the button and the line. The room for both can be another one meanwhile. */
  private grows() {
    const { el, from } = this;
    const moves = !this.k.still(0.002);
    const k = moves ? clamp(this.k.x) : this.k.to;
    // At its first moment it is the button already, or one would see all of the line in between.
    const between = moves && k < 1;
    if (k === this.grown && between === el.classList.contains('grows')) return;
    this.grown = k;
    const { style } = el;
    if (between) {
      const [x, w] = [from.offsetLeft, from.offsetWidth];
      this.button.style.setProperty('--w', `${w}px`);
      style.width = `calc(${(w * (1 - k)).toFixed(1)}px + ${k.toFixed(4)} * min(100%, var(--most)))`;
      style.marginLeft = `calc(${(x * (1 - k)).toFixed(1)}px + ${k.toFixed(4)} * max(0px, (100% - var(--most)) / 2))`;
      style.setProperty('--was', (1 - smooth(0.06, 0.5, k)).toFixed(3));
      style.setProperty('--in', smooth(0.34, 0.9, k).toFixed(3));
    } else style.width = style.marginLeft = '';
    el.classList.toggle('grows', between);
    replies.gives(between || k > 0 ? k : null, from);
  }
  private step = (dt: number) => {
    this.h.step(dt);
    this.k.step(dt);
    this.grows();
    this.el.style.height = `${this.h.x.toFixed(1)}px`;
    page.foot.style.setProperty('--high', this.el.style.height);
    page.inner.style.paddingBottom = `calc(${(this.h.x + this.lifted + (app.at.phone ? 104 : 46)).toFixed(0)}px + var(--keys, 0px))`;
    if (this.follows) page.body.scrollTop = page.body.scrollHeight;
    return !this.h.still(0.05) || !this.k.still(0.002);
  };
  protected more_(): Item[] {
    return [{ label: t('look.write.whole'), icon: I.sheet, line: !this.tail, does: () => void this.whole() }];
  }
  /** One doesn't want it any more. When nothing has been said yet it is only the buttons one wants back. */
  private throws() {
    if (this.c && (this.some || this.c.draftId !== null)) void compose.discard(this.c.key);
    else this.pen.blur(), (document.activeElement as HTMLElement | null)?.blur();
  }
  /** One wants all of the room there is, and to say more about whom it goes to. */
  private async whole() {
    const { l } = this;
    const c = await this.ready();
    if (!c || !l) return;
    this.writes(c.data);
    home.set(c.key, l);
    this.c = null;
    this.ends();
    c.inline = false;
  }

  // ---------- What others ask of it ----------

  onforward = (_: Letter) => {};

  /** One answers now: only whoever wrote it, or everybody. `m`: a certain message. */
  async begin(all: boolean | null = null, m: MessageView | null = null) {
    const { l } = this;
    if (!l || l.outbox) return;
    page.foot.classList.remove('none');
    if (this.k.x < 0.3) this.from = replies.of(all);
    const other = m && m.id !== page.last()?.id ? m : null;
    if (this.lies) await this.ready();
    if (this.l !== l) return;
    if (other?.id !== this.m?.id) await this.answersTo(other);
    if (all !== null) {
      const first = this.at ? firsts(this.at) : new Set<Id>();
      this.to = new Set(this.all.filter((x) => (all ? x.in !== 'bcc' || this.to.has(x.id) : first.has(x.id))).map((x) => x.id));
      if (!this.to.size && this.all[0]) this.to.add(this.all[0].id);
      this.faces();
      if (this.c) this.goesTo();
    }
    this.writesOn();
  }
  /** It answers another message from now on. What is written stays. */
  private async answersTo(m: MessageView | null) {
    const { c, l } = this;
    this.m = m;
    if (c) {
      const at = this.at;
      if (!at) return;
      try {
        if (isContained(at)) await pgp.open(at.id);
        const d = await api.composeReply(at.id, 'replyAll', quoteText(at.date));
        if (this.c !== c || this.l !== l) return;
        const quoted = !this.tail;
        c.data.replyToMessageId = d.replyToMessageId;
        c.data.subject = d.subject;
        if (!quoted) this.tail = cut(d.html)[1];
      } catch (e) {
        toasts.error(errorMessage(e));
      }
    }
    this.asks();
    this.marked();
    if (c) this.goesTo();
  }
  /** Another time than the one that was asked for. */
  async other() {
    await this.begin();
    if (!this.offers.some) this.offers.find();
  }
  protected can() {
    if (!this.some) return this.pen.focus(), false;
    return this.to.size > 0;
  }
  /** Something about an address isn't right. That is easier to see where all of them stand. */
  protected corrects() {
    void this.whole();
  }

  // ---------- Out ----------

  private goes(was: ComposerState) {
    const l = this.l!;
    const { w } = this.going!;
    this.going = null;
    const d = was.data;
    const from = this.pen.el.getBoundingClientRect();
    if (w) {
      const box = boxOf(this.el);
      const words = pictured(this.within, box.w);
      const trip = flight(d, { from: box, words, own: String(d.accountId), l: { ...this.asLetter(), who: this.who()[0] ?? l.who }, w });
      trip.line = l;
      this.c = null;
      this.ends();
      this.pen.blur();
      return trip.goes();
    }
    const id = mail.identities.find((x) => x.id === d.identityId) ?? mail.identities.find((x) => x.accountId === d.accountId);
    const m: MessageView = {
      id: -Date.now(), threadId: talk(l), accountId: d.accountId, folderIds: [], messageId: null, inReplyTo: null, references: [], subject: d.subject,
      from: d.from ?? (id ? { name: id.name, email: id.email } : null), to: d.to, cc: d.cc, bcc: d.bcc, replyTo: [], date: Date.now(),
      flags: { seen: true, flagged: false, answered: false, draft: false, forwarded: false }, snippet: this.pen.text().slice(0, 200), size: 0, hasAttachments: d.attachments.length > 0,
      attachments: d.attachments.map((a, i) => ({ id: -1 - i, filename: a.filename, mimeType: a.mimeType ?? '', size: a.size ?? 0, inline: !!a.inline, contentId: a.contentId ?? null })),
      body: { html: d.html, text: null }, unsubscribe: null, calendarMethod: null, isAuto: false,
    } as unknown as MessageView;
    const one: Sent = { m, known: new Set(l.messages?.map((x) => x.id)), html: d.html };
    this.sent.set(talk(l), [...(this.sent.get(talk(l)) ?? []), one]);
    const into = net.on ? 'sent' : 'later';
    this.dies();
    this.c = null;
    const { body } = page;
    const top = body.scrollTop;
    const el = page.grows(m, false);
    this.ends();
    this.pen.blur();
    // The keyboard of a phone goes away with it, and the room there was for it, too.
    const goal = Math.max(0, body.scrollHeight - body.clientHeight - (parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--keys')) || 0));
    body.scrollTo({ top: goal, behavior: calm() ? 'auto' : 'smooth' });
    side.gulp(into);
    // What one wrote goes up from the line and lies down below the letter.
    if (!calm()) {
      const to = (el.querySelector('.text, .framed') ?? el).getBoundingClientRect();
      const dy = Math.min(from.top - to.top + (goal - top), 420);
      el.animate([{ transform: `translateY(${dy}px)` }, { transform: 'none' }], { duration: 420, easing: 'cubic-bezier(.22,1.12,.36,1)' });
      el.querySelector('header')?.animate([{ opacity: 0 }, { opacity: 0, offset: 0.4 }, { opacity: 1 }], { duration: 420 });
    }
    const r = list.rows.find((x) => x.letter === l && !x.gone);
    const before = l.first;
    r?.say({ pre: this.words(d.html) });
    const trip: Trip = { line: l, back: () => {
      this.sent.set(talk(l), (this.sent.get(talk(l)) ?? []).filter((x) => x !== one));
      if (!this.sent.get(talk(l))!.length) this.sent.delete(talk(l));
      r?.say({ pre: before });
      if (page.letter === l) page.sends();
    } };
    leaves(d, trip);
  }
  private words = (html: string) => htmlToText(cut(html)[0]).replace(/\s+/g, ' ').trim().slice(0, 200);
  /** The conversation has more messages now. Those that were on their way there are among them. */
  arrived(l: Letter) {
    const all = this.sent.get(talk(l));
    if (!all) return;
    const taken = new Set<number>();
    const rest = all.filter((s) => {
      const real = l.messages?.find((m) => !s.known.has(m.id) && !taken.has(m.id) && !m.flags.draft && !!m.from && own(m.from));
      if (real) taken.add(real.id);
      return !real;
    });
    rest.length ? this.sent.set(talk(l), rest) : this.sent.delete(talk(l));
  }
}
/** Letters that were taken out of their line onto a whole page. Put away, they go back there. */
export const home = new Map<number, Letter>();
export const reply = new Reply();
page.onopen = (l) => reply.show(l);
page.onfill = (l) => (reply.arrived(l), reply.filled(l));
