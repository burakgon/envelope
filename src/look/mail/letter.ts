// The open letter: it lies on the sheet whose flap is on its row. If it asks for a time, the calendar beside it already
// shows that day, so here one only has to answer.
import type { MessageView, ThreadSummary } from '../../lib/api/types';
import { lies } from '../kit/bed';
import { h, draw } from '../kit/dom';
import { I } from '../kit/icons';
import { Seg } from '../kit/seg';
import { after, calm } from '../kit/clock';
import { Folds } from '../kit/folds';
import { brief, date, dayOf, fullDate, listed, minOf, onDate, span, t, timed, type Letter } from '../world';
import * as boxes from './boxes';
import { Said, type Around } from './said';
import { Squeeze } from './squeeze';

/** More of them than that, one after the other, and those in the middle are only counted. */
const MANY = 5;
/** What was read is folded, unless it is as short as this and there is little of it. */
const SHORT = 420;
const letters = (m: MessageView) => (m.body?.text ?? m.body?.html?.replace(/<style[\s\S]*?<\/style>|<[^>]+>/gi, ' ') ?? m.snippet).replace(/\s+/g, ' ').length;

export class Page {
  readonly inner = h('div.inner');
  readonly body = h('div.body', null, this.inner);
  readonly bar = h('div.bar');
  readonly foot = h('div.foot');
  /** On a phone: whose letter it is. That stays at the top, whatever one is reading. */
  readonly crown = h('div.crown');
  readonly bed = h('div.bed', null, this.body, this.crown, this.bar, this.foot);
  readonly el = h('article.page.out-of-sight', null, this.bed);
  /** Another letter lies here now. */
  onopen = (_: Letter) => {};
  /** The first of its buttons puts it away, or brings it back from there. */
  putter = (_: Letter) => {};
  /** Its messages are here, or more of them than before. */
  onfill = (_: Letter) => {};
  /** What there is of it stands there now. */
  onlaid = (_: Letter) => {};
  /** What was sent from here, and isn't among the messages yet. */
  sending = (_: Letter): MessageView[] => [];
  /** Whether what one has begun lies in the line below, so that it doesn't lie here, too. */
  held = (_: MessageView, __: Letter) => false;
  readonly squeeze = new Squeeze(this.body, this.inner);
  private folds = new Folds(this.inner);
  letter: Letter | null = null;
  star: HTMLElement;
  /** Whoever shows it lets it come in. */
  still = false;
  onact = (_: string, __: HTMLElement) => {};
  /** One presses an answer to an invitation; `from` is the time it is about. */
  onreply = (_: number, __: Letter, ___: HTMLElement) => {};
  onwhen = (_: Letter, __: HTMLElement) => {};
  /** The whole conversation, please, and not only this message of it. */
  onwhole = (_: ThreadSummary) => {};
  /** What it asks one for is known now. */
  onasks = (_: Letter) => {};
  ondraft = (_: MessageView, __: Letter) => {};
  answers = new Map<string, number>();
  private seg: Seg | null = null;
  private said: Said[] = [];
  /** What was sent from here a moment ago, and isn't in the conversation yet. */
  private mine: Said[] = [];
  /** Shows which answer it is, or that there is none any more. */
  show_ = (i: number) => this.seg?.go(i);
  clash = (_: Letter): string => '';
  /** On a phone the hours it is about come along with an invitation. */
  piece = (_: Letter): HTMLElement | null => null;
  /** In which folder it lies, and what one has stuck on it. */
  labels = (_: Letter): HTMLElement | null => null;
  /** What it comes down to, for whoever wants to be told. */
  gist = (_: Letter): HTMLElement | null => null;
  /** What it is waiting for, if it is. */
  state = (_: Letter): HTMLElement | null => null;

  constructor() {
    const b = (id: string, name: string, icon: typeof I.star, key: string) => h(`button.icon.${id}`, { type: 'button', title: `${name}  ${key}`, 'aria-label': name, html: icon, onclick: (e: Event) => this.onact(id, e.currentTarget as HTMLElement) });
    this.star = b('star', t('threadList.star'), I.star, 'S');
    this.bar.append(
      h('div.pill', null, b('archive', t('threadList.archive'), I.archive, 'E'), b('trash', t('common.delete'), I.trash, '#'), b('move', t('threadList.move'), I.shelf, 'V'), b('later', t('look.later'), I.later, 'H'), this.star, b('more', t('common.more'), I.more, '.')),
      h('button.round.close', { type: 'button', title: `${t('common.close')}  Esc`, 'aria-label': t('common.close'), html: I.close, onclick: (e: Event) => this.onact('close', e.currentTarget as HTMLElement) }));
    // At the top the lining lies open. Only when something goes on below the tools it gets soft there.
    this.body.addEventListener('scroll', () => this.el.style.setProperty('--away', String(Math.min(1, this.body.scrollTop / 28))), { passive: true });
    const press = (e: Event) => {
      const at = e.target as Element;
      const w = at.closest<HTMLElement>('.when');
      if (w && this.letter) return this.onwhen(this.letter, w), true;
      const by = at.closest('.said > header .by small');
      if (by) return this.said.concat(this.mine).find((s) => s.el.contains(by))?.details(), true;
      return false;
    };
    this.inner.addEventListener('click', press);
    this.inner.addEventListener('keydown', (e) => (e.key === 'Enter' || e.key === ' ') && (e.target as Element).matches('.when, .by small') && press(e) && (e.preventDefault(), e.stopPropagation()));
    // What was said before comes out of the letter where it lies folded.
    this.inner.addEventListener('unfold', (e) => this.folds.change((e as CustomEvent<() => void>).detail));
  }
  /** One wants to do something with one of its messages. */
  onmore = (_s: Said, _from: HTMLElement, _l: Letter) => {};
  private around: Around = {
    folds: (f) => this.folds.change(f),
    told: () => this.letter && this.squeeze.take(true),
    draft: (m) => this.letter && this.ondraft(m, this.letter),
    more: (s, from) => this.letter && this.onmore(s, from, this.letter),
  };
  /** The last message somebody else has written, or the last one there is. */
  last(others = false): MessageView | null {
    const all = (this.letter?.messages ?? []).filter((m) => !m.flags.draft);
    return (others ? [...all].reverse().find((m) => this.said.find((s) => s.m === m && !s.mine)) : null) ?? all.at(-1) ?? null;
  }
  /** To the next message, or to the one before. */
  step(by: 1 | -1) {
    const all = [...this.said, ...this.mine].filter((s) => s.el.isConnected);
    const top = this.body.scrollTop + 64;
    const at = all.findLastIndex((s) => s.el.offsetTop <= top);
    const s = all[Math.max(0, Math.min(all.length - 1, at + by))];
    if (!s) return;
    const goes = () => this.body.scrollTo({ top: s.el.offsetTop - 56, behavior: calm() ? 'auto' : 'smooth' });
    s.shut && !s.m.flags.draft ? (s.unfold(), after(calm() ? 0 : 60, goes)) : goes();
  }
  /** Everything that lies folded in it, all at once. */
  unfold() {
    const more = this.inner.querySelector<HTMLElement>('.more-said');
    this.folds.change(() => {
      if (more) more.replaceWith(...this.said.filter((s) => !s.el.isConnected).map((s) => s.el));
      for (const s of this.said) if (!s.m.flags.draft) s.opens();
    });
    this.squeeze.take(true);
  }
  /** Everything there is to know about the letter itself. */
  details = () => this.said.at(-1)?.details();
  /** The message that is drawn there. */
  of = (el: Element) => this.said.concat(this.mine).find((x) => x.el === el);

  /** Whether that was known when it was opened. */
  private knew = true;
  /** What it asks for stands before what it says: that may be long, and one wants to answer. */
  private puts(l: Letter) {
    const [el, by] = [this.ask(l), this.said.find((s) => s.m.id === l.asks!.message && s.el.isConnected) ?? this.said.at(-1)!];
    by.shut ? by.el.after(el) : by.asks(el);
    if (!this.knew) (this.knew = true), this.onasks(l);
  }
  private ask(l: Letter) {
    const v = l.asks!;
    const times = (day: number, until: number | undefined, from: number, to: number) => (v.allDay ? (until && until > day ? `${date(day)} – ${date(until)}` : t('calendar.agenda.allDay')) : span(from, to));
    const when = h('b', null, timed(fullDate(v.day), ''), h('span.keep', null, times(v.day, v.until, v.from, v.to)));
    const soft = (id: string, says: string) => h('button.soft', { type: 'button', onclick: (e: Event) => this.onact(id, e.currentTarget as HTMLElement) }, says);
    if (v.counter) return this.offers(l, when);
    const others = v.who.slice(1).map(brief);
    const names = [t('invite.acceptProposal'), t('invite.rsvpMaybe'), t('invite.declineProposal')];
    const said = this.answers.get(l.id) ?? ({ accepted: 0, tentative: 1, declined: 2 } as Record<string, number>)[v.info.myStatus ?? ''] ?? -1;
    const seg = (this.seg = new Seg(names, (i) => this.onreply(i, l, seg.el.closest('.ask')!.querySelector('b')!), said));
    const more = [
      v.gone ? t('invite.cancelled') : '',
      v.place ?? (v.link ? t('look.ask.video') : ''),
      others.length ? t('look.ask.with', { names: listed(others.length > 3 ? [...others.slice(0, 2), t('look.ask.more', { count: others.length - 2 })] : others) }) : '',
      v.info.recurring ? t('invite.repeats') : '',
      v.gone ? '' : this.clash(l),
    ].filter(Boolean).join(' · ');
    return h('div.ask', null,
      h('div', null, when, h('small', null, more)),
      this.piece(l),
      v.gone ? (v.info.eventId === null ? null : h('div.ask-row.alike', null, soft('forget', t('invite.removeFromCalendar')))) : h('div.ask-row', null, seg.el, soft('other', t('look.ask.other'))));
  }
  /** Somebody would rather have it at another time. */
  private offers(l: Letter, when: HTMLElement) {
    const { counter, allDay, info } = l.asks!;
    const p = counter!;
    const why = { open: '', current: 'invite.proposalCurrent', outdated: 'invite.proposalOutdated', gone: 'invite.noLongerOnCalendar', readOnly: 'invite.proposalReadOnly' } as const;
    const day = p.currentStart === null ? 0 : dayOf(p.currentStart);
    const now = p.currentStart === null || p.currentEnd === null ? '' : t('invite.currentTime', { when: allDay ? onDate(day) : timed(onDate(day), span(minOf(p.currentStart), minOf(p.currentStart) + Math.round((p.currentEnd - p.currentStart) / 6e4))) });
    const says = p.state === 'open' ? [now, this.clash(l)].filter(Boolean).join(' · ') : why[p.state] && t(why[p.state] as 'invite.proposalCurrent');
    const act = (id: string, name: string, cls = '') => h(`button.soft${cls}`, { type: 'button', onclick: (e: Event) => this.onact(id, e.currentTarget as HTMLElement) }, name);
    return h('div.ask', null, h('div', null, when, h('small', null, says), info.description ? h('p.selectable', null, info.description) : null), this.piece(l),
      p.state === 'open' ? h('div.ask-row.alike', null, act('yes', t('invite.acceptProposal'), '.push'), act('no', t('invite.declineProposal'))) : null);
  }
  /** One has stuck something else on it. */
  labelled() {
    if (!this.letter) return;
    const [old, el] = [this.inner.querySelector('.lies-in'), this.labels(this.letter)];
    if (old && el) old.replaceWith(el);
    else this.folds.change(() => (old ? old.remove() : el && this.inner.querySelector('h1')!.after(el)));
  }
  /** It waits for something else now. */
  restate() {
    if (!this.letter) return;
    this.putter(this.letter);
    const [old, el] = [this.inner.querySelector('.rests'), this.state(this.letter)];
    if (old && el) old.replaceWith(el);
    else if (old || el) this.folds.change(() => (old ? old.remove() : this.squeeze.el.after(el!)));
  }
  /** The invitation is about another time now. */
  again() {
    const old = this.inner.querySelector('.ask');
    if (!this.letter?.asks || !old) return;
    const el = this.ask(this.letter);
    old.replaceWith(el);
    if (!calm()) el.querySelector('b')!.animate([{ transform: 'translateY(9px)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 320, easing: 'cubic-bezier(.2,1.2,.4,1)' });
  }
  /** One more in the same conversation, while one is looking at it. */
  grows(m: MessageView, comes = true) {
    const s = new Said(m, this.letter!, false, this.around);
    this.mine.push(s);
    comes ? this.comes(s.el) : this.inner.append(s.el);
    return s.el;
  }
  /** Something of it was taken back, or has arrived. */
  sends() {
    const want = this.letter ? this.sending(this.letter) : [];
    const gone = this.mine.filter((s) => !want.includes(s.m));
    if (gone.length) this.folds.change(() => gone.forEach((s) => (s.end(), s.el.remove())));
    this.mine = this.mine.filter((s) => !gone.includes(s));
  }
  private comes(el: HTMLElement) {
    const near = this.body.scrollHeight - this.body.clientHeight - this.body.scrollTop < 120;
    this.inner.append(el);
    if (near) this.body.scrollTo({ top: this.body.scrollHeight, behavior: calm() ? 'auto' : 'smooth' });
    if (!calm()) el.animate([{ transform: 'translateY(46px)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 460, easing: 'cubic-bezier(.2,1.1,.3,1)' });
  }
  show(l: Letter, way = 0) {
    this.letter = l;
    this.knew = !!l.asks;
    this.el.setAttribute('aria-label', l.subject);
    l.about = undefined;
    for (const s of [...this.said, ...this.mine]) s.end();
    this.said = [];
    this.mine = [];
    this.onopen(l);
    this.putter(l);
    this.starred(!!l.ear, false);
    this.body.scrollTop = 0;
    this.inner.replaceChildren(h('h1.selectable', { dir: 'auto' }, l.subject), this.labels(l) ?? '', this.gist(l) ?? '', this.squeeze.el, this.state(l) ?? '');
    // Its beginning is known already. The rest is mostly here before one has read that.
    if (l.messages) this.fill();
    else this.first(l);
    this.onlaid(l);
    const asked = performance.now();
    void boxes.read(l, () => {
      if (this.letter !== l) return;
      const late = performance.now() - asked > 90 && this.said.length > 0;
      late ? this.folds.change(() => this.fill()) : this.fill();
      this.missing(l);
      this.onlaid(l);
    });
    if (calm() || this.still) return;
    if (way) this.inner.animate([{ transform: `translateY(${way * 26}px)`, opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 230, easing: 'cubic-bezier(.2,.9,.25,1)' });
    else [...this.inner.children].slice(0, 6).forEach((c, i) => c.animate([{ transform: 'translateY(12px)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 300, delay: 30 + i * 28, easing: 'cubic-bezier(.2,.9,.25,1)', fill: 'backwards' }));
  }
  /** What a list knows of it. */
  private first(l: Letter) {
    const r = l.row;
    const m: MessageView = {
      id: -1, threadId: r.id, accountId: r.accountId, folderIds: r.folderIds, messageId: null, inReplyTo: null, references: [], subject: r.subject, from: r.lastSender ?? r.participants.at(-1) ?? null,
      to: r.to ?? [], cc: [], bcc: [], replyTo: [], date: r.lastDate, flags: { seen: true, flagged: false, answered: false, draft: false, forwarded: false }, snippet: r.snippet, size: 0, hasAttachments: false, attachments: [], body: null, unsubscribe: null, calendarMethod: null, isAuto: false,
    };
    this.said = [new Said(m, l, false, this.around)];
    this.inner.append(this.said[0].el);
    this.squeeze.take();
  }
  /** Its messages are here, or more of them than before. */
  private fill() {
    const l = this.letter!;
    this.onfill(l);
    const all = (l.messages ?? []).filter((m) => !m.flags.draft || !this.held(m, l));
    if (!all.length) return;
    const was = new Map(this.said.map((s) => [s.m.id, s]));
    const same = all.length === this.said.length && all.every((m) => was.has(m.id));
    if (same) {
      for (const m of all) was.get(m.id)!.takes(m);
      this.squeeze.take(true);
      return;
    }
    // Whoever is in the middle of reading wants nothing to jump: what is new comes below.
    const fresh = this.said.length && this.said[0].m.id > 0 ? all.filter((m) => !was.has(m.id)) : [];
    if (fresh.length && fresh.length === all.length - this.said.length && fresh.every((m) => all.indexOf(m) >= this.said.length)) {
      const want = this.sending(l);
      for (const m of fresh) {
        const s = new Said(m, l, m.flags.draft, this.around);
        this.said.push(s);
        // What was sent from here only takes the place of what stands there for it.
        const old = s.mine ? this.mine.find((x) => !want.includes(x.m) && x.el.isConnected) : undefined;
        if (old) old.end(), old.el.replaceWith(s.el), (this.mine = this.mine.filter((x) => x !== old));
        else this.comes(s.el);
      }
      return this.sends();
    }
    for (const s of this.said) s.end(), s.el.remove();
    this.inner.querySelector('.ask')?.remove();
    const last = all.findLast((m) => !m.flags.draft) ?? all.at(-1)!;
    const few = all.length < 4;
    this.said = all.map((m) => new Said(m, l, m.flags.draft || (m !== last && m.flags.seen && !(few && letters(m) < SHORT)), this.around));
    const shut = this.said.filter((s) => s.shut && !s.m.flags.draft);
    const hidden = shut.length > MANY ? shut.slice(1, -2) : [];
    const els = this.said.map((s) => s.el);
    if (hidden.length) {
      const more = h('button.more-said', { type: 'button', onclick: () => this.folds.change(() => more.replaceWith(...hidden.map((s) => s.el))) }, h('i.rule'), h('span', null, t('look.letter.earlier', { count: hidden.length })));
      els.splice(els.indexOf(hidden[0].el), hidden.length, more);
    }
    for (const s of this.mine) s.end(), s.el.remove();
    this.mine = this.sending(l).map((m) => new Said(m, l, false, this.around));
    const { whole } = l;
    const rest = whole ? h('button.more-said', { type: 'button', onclick: () => this.onwhole(whole) }, h('i.rule'), h('span', null, t('look.letter.whole', { count: whole.messageCount - 1 }))) : '';
    this.inner.append(...els, ...this.mine.map((s) => s.el), rest);
    if (l.asks) this.puts(l);
    this.squeeze.take();
    const first = this.said.find((s) => !s.shut && !s.m.flags.seen) ?? this.said.find((s) => s.m === last)!;
    // One that is alone begins at its beginning, and nothing has to be measured for that.
    if (this.said.length > 1 && first.el.offsetTop > this.body.clientHeight * 0.5) this.body.scrollTop = Math.min(first.el.offsetTop - 60, this.unseen());
    if (!l.asks) void this.invited();
  }
  /** How far one would have to scroll to see the end of it, above the buttons. No further than that: what it is about stays in sight as long as there is room for both. */
  private unseen() {
    const { body, foot } = this;
    const stands = foot.offsetParent;
    const under = stands ? stands.clientHeight - foot.offsetTop - parseFloat(getComputedStyle(foot).paddingTop) : 0;
    return Math.max(0, body.scrollHeight - parseFloat(getComputedStyle(this.inner).paddingBottom) + 20 + under - body.clientHeight);
  }
  /** That took longer than the letter itself. */
  private async invited() {
    const l = this.letter!;
    await boxes.wants(l);
    if (this.letter === l && l.asks && !this.inner.querySelector('.ask')) this.folds.change(() => this.puts(l));
  }
  /** Something about it is another one now. */
  renew() {
    const l = this.letter;
    if (!l) return;
    this.starred(!!l.ear, false);
    void boxes.read(l, () => this.letter === l && (this.fill(), this.missing(l), this.onlaid(l)));
  }
  /** The rest of it can't come right now. */
  private missing(l: Letter) {
    const old = this.inner.querySelector('.not-here');
    if (!l.lacks) return old?.remove();
    this.inner.append(old ?? h('p.not-here', null, h('i', { html: I.offline }), t('look.letter.notHere')));
  }
  starred(on: boolean, moves = true) {
    if (this.el.classList.contains('starred') === on && this.star.firstElementChild) return;
    this.el.classList.toggle('starred', on);
    draw(this.star, on ? I.stars : I.star);
    if (on && moves && !calm()) this.star.firstElementChild!.animate([{ transform: 'scale(.4) rotate(-50deg)' }, { transform: 'scale(1.3) rotate(8deg)', offset: 0.55 }, { transform: 'none' }], { duration: 380, easing: 'cubic-bezier(.2,.8,.3,1)' });
  }
  /** `tall`: how high it is once it is open. */
  place(x: number, y: number, w: number, h: number, full: number, clear = 1, tall = h) {
    lies(this.el, this.bed, { x, y, w, h }, full, tall, [this.body, this.bar, this.foot], clear);
  }
}

