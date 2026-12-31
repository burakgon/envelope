// One message of a conversation, as it lies on the page. What somebody has written is set in our own type. What is laid out
// like a page keeps its clothes and lies in a frame, out of which nothing can get.
import { api } from '../../lib/api';
import type { Address, MessageView, OpenedMessage } from '../../lib/api/types';
import { mail } from '../../lib/stores/mail.svelte';
import { isContained, isEncrypted, pgp } from '../../lib/stores/pgp.svelte';
import { errorMessage, gaveUp, toasts } from '../../lib/stores/toasts.svelte';
import { ui } from '../../lib/stores/ui.svelte';
import { displayName, fileName, longDate, messageDate, previewText } from '../../lib/utils/format';
import { textToHtml, written } from '../../lib/utils/html';
import { loads } from '../../lib/utils/pictures';
import { saved } from '../../lib/utils/saved';
import { face } from '../kit/face';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { sign } from '../kit/lens';
import { show } from '../kit/photo';
import { woven } from '../kit/words';
import { frame, watch, type Frame } from '../real/borrow.svelte';
import { lock } from './lock';
import { accounts, beside, ownName, people, person, t, type Id, type Letter } from '../world';
import { dates } from './dates';
import { pieceOf, pieces } from './files';
import { rebuild } from './plain';

/** Who somebody is to whoever reads this. */
const called = (a: Address) => (mail.meEmails.has(a.email.toLowerCase()) ? t('message.recipientMe') : displayName(a));
/** "to Maya, me +2" */
const goesTo = (m: MessageView) => {
  const all = [...m.to, ...m.cc];
  const names = beside(...all.slice(0, 3).map(called));
  return !all.length ? '' : all.length > 3 ? t('message.recipientsMore', { names, count: all.length - 3 }) : t('message.recipients', { names });
};
/** A question mark doesn't begin a line of its own below the date it belongs to. */
const keeps = (el: HTMLElement) => {
  for (const w of el.querySelectorAll('.when')) {
    const next = w.nextSibling;
    const end = next instanceof Text && /^[?!.,;:)”"’]+/.exec(next.data)?.[0];
    if (!end) continue;
    (next as Text).deleteData(0, end.length);
    const both = h('span.keep');
    w.replaceWith(both);
    both.append(w, end);
  }
};
/** What is inside, once it could be opened. Null: it is locked. */
function inside(m: MessageView, o: OpenedMessage | null): MessageView | null {
  if (o?.body) return { ...m, body: o.body, attachments: isContained(m) ? o.attachments : m.attachments };
  if (!isEncrypted(m)) return m;
  // A copy that was opened earlier.
  if ((m.crypto === 'encrypted' || m.crypto === 'smime-encrypted') && (m.body?.html || m.body?.text)) return m;
  // What can't be opened here can be read as it was sent.
  return m.crypto === 'inline-encrypted' && (o?.status === 'noKey' || o?.status === 'error') ? m : null;
}

export interface Around {
  /** Something in it opens or shuts, and what is below it goes along. */
  folds: (f: () => void) => void;
  /** Another height, or something to know about it. */
  told: () => void;
  draft: (m: MessageView) => void;
  /** What one can do with this one alone. */
  more: (s: Said, from: HTMLElement) => void;
}
export class Said {
  readonly el = h('section.said', { 'data-parts': '' });
  readonly who: Id;
  readonly mine: boolean;
  trackers = 0;
  /** Pictures from elsewhere that were not loaded: whoever has them would hear that one reads this. */
  held = 0;
  shut: boolean;
  private allowed = false;
  private framed: Frame | null = null;
  private ends: (() => void)[] = [];
  private box = h('div.what', { 'data-parts': '' });
  private seen = '';
  constructor(public m: MessageView, readonly l: Letter, shut: boolean, private around: Around) {
    this.who = person(m.from, undefined, l.to);
    this.mine = this.who === 'you';
    this.shut = shut;
    this.el.dataset.who = this.who;
    this.el.dataset.message = String(m.id);
    this.draw();
  }
  private draw() {
    const { m, who } = this;
    const p = people[who];
    const name = this.mine ? t('message.senderMe') : p.name;
    this.end();
    this.el.classList.toggle('shut', this.shut);
    const time = h('small.when-at', { title: longDate(m.date) }, messageDate(m.date));
    if (this.shut) {
      const open = () => (m.flags.draft ? this.around.draft(m) : this.around.folds(() => ((this.shut = false), this.draw(), this.around.told())));
      this.el.replaceChildren(h('i.rule'), h('button.folded', { type: 'button', onclick: open }, face(who, 24), h('b', null, name), m.flags.draft ? h('em', null, t('threadRow.draft')) : null, h('span', null, previewText(m.snippet)), time));
      return;
    }
    // To which of one's own addresses it came says something only if there are several.
    const at = this.mine ? goesTo(m) : p.mail;
    const mine = !this.mine && accounts.length > 1 ? h('span.for', null, woven('message.recipients', { names: h('span.for-own', null, sign(this.l.to, 11), h('span', null, ownName(this.l))) })) : null;
    const matters = m.importance ? h('span.for', null, t(m.importance > 0 ? 'importance.high' : 'importance.low')) : null;
    this.el.replaceChildren(h('i.rule'), h('header', { 'data-sees': who }, face(who, 34), h('div.by', null, h('b', null, name), h('small', { role: 'button', tabIndex: 0, title: t('look.letter.details') }, at, matters, mine)), m.id > 0 ? h('button.icon.of-said', { type: 'button', title: t('common.more'), 'aria-label': t('common.more'), html: I.more, onclick: (e: Event) => this.around.more(this, e.currentTarget as HTMLElement) }) : null, time), this.box);
    if (!m.crypto) return this.fill(m);
    void pgp.open(m.id);
    this.ends.push(watch(() => {
      const o = pgp.opened[m.id] ?? null;
      const failed = pgp.failed[m.id];
      const now = `${o?.status} ${!!o?.body} ${failed}`;
      if (this.seen === now) return;
      this.seen = now;
      const got = inside(m, o);
      const top = h('div.locks');
      this.box.replaceChildren(top);
      lock(top, m, o, !got);
      if (got) this.fill(got, top);
      this.around.told();
    }));
  }
  /** Another state of the same message: it is here now, or it was read. */
  takes(m: MessageView) {
    const was = this.m;
    this.m = m;
    if (this.shut || m.crypto) return;
    if (!!was.body === !!m.body && was.attachments.length === m.attachments.length) return;
    this.box.replaceChildren();
    this.framed?.end();
    this.framed = null;
    this.fill(m);
  }
  private fill(m: MessageView, after?: HTMLElement) {
    const remote = this.allowed || loads(m, this.l.box === 'spam');
    const files = m.attachments.filter((a) => !a.inline).map(pieceOf);
    const below = files.length ? pieces(files) : null;
    if (m.tooLarge) return void this.box.append(h('p.remark', null, t('message.tooLarge')), ...(below ? [below] : []));
    const raw = m.body?.html?.trim() ? m.body.html : textToHtml(m.body?.text ?? previewText(m.snippet));
    const w = written(raw, { allowRemote: remote, inlineUrl: (cid) => api.inlineUrl(m.id, cid), dark: ui.isDark, darkenDesigned: false, collapseQuotes: true });
    const put = (el: HTMLElement) => (after ? after.after(el) : this.box.prepend(el), below && this.box.append(below));
    this.trackers = w.trackers;
    this.held = remote ? 0 : w.blockedRemote;
    if (!w.designed) {
      const text = h('div.text.selectable', { 'data-parts': '' }, rebuild(w.body));
      if (!m.body) text.classList.add('comes');
      if (!this.mine) dates(text, this.l, m);
      keeps(text);
      put(text);
    } else {
      const sheet = h('div.framed');
      put(sheet);
      this.framed = frame(sheet, m, remote, {
        stats: (s) => ((this.trackers = s.trackers), (this.held = s.blocked), this.hold(), this.around.told()),
        image: (all, at) => show(at, all.map((x) => ({ from: sheet, name: x.filename, src: x.src }))),
      });
    }
    this.hold();
  }
  /** Says that pictures were not loaded, and lets one load them. */
  private hold() {
    const old = this.box.querySelector(':scope > .held');
    if (!this.held || this.allowed) return old?.remove();
    if (old) return;
    const { from } = this.m;
    const link = (says: string, does: () => void) => h('button.link', { type: 'button', onclick: does }, says);
    this.box.prepend(h('div.held', null, h('i', { html: I.picture }), h('span', null, t('message.remoteImagesHidden')), link(t('message.loadImages'), () => this.loads()), from ? link(t('message.alwaysFromSender', { email: from.email }), () => {
      ui.set('trustedSenders', [...new Set([...ui.settings.trustedSenders, from.email.toLowerCase()])]);
      this.loads();
    }) : null));
  }
  private loads() {
    this.allowed = true;
    this.around.folds(() => {
      this.box.querySelector(':scope > .held')?.remove();
      if (this.framed) return this.framed.remote(true);
      this.box.replaceChildren();
      this.fill(this.m);
    });
  }
  /** What it wants to know stands before what it says. */
  asks(el: HTMLElement) {
    this.box.before(el);
  }
  /** Without folding anything itself: whoever opens several does that for all of them. */
  opens() {
    if (this.shut) (this.shut = false), this.draw();
  }
  unfold() {
    if (!this.shut) return;
    this.around.folds(() => this.opens());
    this.around.told();
  }
  /** Everything there is to know about it. */
  details() {
    const old = this.el.querySelector(':scope > .particulars');
    this.around.folds(() => {
      if (old) return old.remove(), this.el.querySelector(':scope > .raw')?.remove();
      if (this.shut) (this.shut = false), this.draw();
      this.box.before(this.particulars());
    });
  }
  private particulars() {
    const { m } = this;
    const who = (a: Address) => h('span.whole', null, h('b', null, displayName(a)), displayName(a) === a.email ? null : h('small.selectable', null, a.email));
    const row = (name: string, some: (HTMLElement | null)[]) => (some.length ? h('div', null, h('dt', null, name), h('dd', null, some)) : null);
    const other = m.replyTo.filter((a) => a.email.toLowerCase() !== m.from?.email.toLowerCase());
    const el = h('dl.particulars', null,
      row(t('message.headerFrom'), m.from ? [who(m.from)] : []),
      row(t('message.headerTo'), m.to.map(who)),
      row(t('message.headerCc'), m.cc.map(who)),
      row(t('composer.bcc'), m.bcc.map(who)),
      row(t('message.headerReplyTo'), other.map(who)),
      row(t('message.headerDate'), [h('span', null, longDate(m.date))]),
      this.trackers ? row('', [h('span', null, t('message.trackersBlocked', { count: this.trackers }))]) : null,
      m.id > 0 ? h('div.two', null, h('button.soft', { type: 'button', onclick: () => void this.save() }, t('message.saveAs')), h('button.soft', { type: 'button', onclick: () => void this.source(el) }, t('message.viewSource'))) : null);
    return el;
  }
  private async source(near: HTMLElement) {
    const old = this.el.querySelector(':scope > .raw');
    if (old) return this.around.folds(() => old.remove());
    try {
      const s = await api.messageSource(this.m.id);
      if (near.isConnected) this.around.folds(() => near.after(h('pre.raw.selectable', { 'data-sideways': '' }, s)));
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }
  /** As it came, into a file that other programs for mail can open. */
  async save() {
    const to = await api.pickSavePath(`${fileName(this.m.subject) || fileName(t('common.noSubject'))}.eml`);
    if (!to) return;
    try {
      await api.messageSave(this.m.id, to);
      saved(to.split(/[\\/]/).pop() ?? to, to, t('message.showInFolder'));
    } catch (e) {
      if (!gaveUp(e)) toasts.error(errorMessage(e));
    }
  }
  end() {
    for (const f of this.ends.splice(0)) f();
    this.framed?.end();
    this.framed = null;
    this.seen = '';
    this.box.replaceChildren();
  }
}
