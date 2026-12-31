import { api } from '../api';
import type { Draft, DraftInput, MessageView, QuoteText, ToastStep, Shared } from '../api';
import { mail } from './mail.svelte';
import { windows } from './windows.svelte';
import { dialogs } from './dialogs.svelte';
import { errorMessage, toasts } from './toasts.svelte';
import { ui } from './ui.svelte';
import { rawMessages, t } from '../i18n';
import en from '../i18n/locales/en.json';
import { coming } from '../utils/ahead';
import { dateFormat, displayName, fileName } from '../utils/format';
import { EMAIL, mentionedAttachment, parseMailto, sendable, wordList } from '../utils/compose';
import { same } from '../utils/same';
import { writer } from '../utils/writer';
import { isContained, isEncrypted, pgp } from './pgp.svelte';

/** A composer as the next Envelope opens it again. */
export interface Writing {
  draft: number;
  minimized: boolean;
}

export interface ComposerState {
  key: number;
  draftId: number | null;
  data: DraftInput;
  /** An answer in the line below what it answers, instead of on a sheet of its own. */
  inline: boolean;
  /** The conversation it is written in. */
  threadId: number | null;
  /** The draft message (in Drafts or a conversation) this composer edits, while it is listed. */
  sourceMessageId: number | null;
  /** Put away, to go on with it later. */
  minimized: boolean;
  saving: boolean;
  savedAt: number | null;
  /** The version of the draft it is written from (`DraftInput.seen`); null: nobody knows which. */
  seen: number | null;
  /** Bumped when somebody else's words took the place of what the editor shows. */
  anew: number;
  /** Bumped to ask the editor to focus. */
  focus: number;
  /** Nobody knows whether this was sent. */
  unsure: Attempt | null;
}

/** A message handed over to be sent, and what it is known by: with the same key it is sent once. */
interface Attempt {
  key: string;
  data: DraftInput;
  /** The draft it was sent as. */
  draftId: number | null;
}

/** What became of pressing Send. */
export type SendOutcome = 'sent' | 'attach' | 'edit' | null;

let keySeq = 1;

/** Saved a moment after the last key; of somebody who writes without a pause, this often. */
const PAUSE = 1200;
const LONGEST = 10_000;
/** Without an answer to Send for this long, the person is told, and the text is kept as a draft. */
const ANSWERED = 2000;

const newKey = () => Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, '0')).join('');

function emptyDraft(accountId: number): DraftInput {
  return { accountId, to: [], cc: [], bcc: [], subject: '', html: '', attachments: [], mode: 'new' };
}

/** A draft as it is saved: by this device, and written from that version of it. */
const signed = (data: DraftInput, seen: number | null): DraftInput => ({ ...data, writer: writer(), seen });

/** Nothing written, nobody to write to, nothing attached. */
function isEmpty(d: DraftInput): boolean {
  return !d.subject && d.to.length === 0 && !d.html.replace(/<[^>]*>|\s|&nbsp;/g, '') && d.attachments.length === 0;
}

/** What a `mailto:` link asks to write, as a draft: its text in paragraphs. */
function mailtoDraft(url: string): Partial<DraftInput> {
  const { to, cc, bcc, subject, body } = parseMailto(url);
  const paragraph = (line: string) => `<p>${line.replace(/&/g, '&amp;').replace(/</g, '&lt;')}</p>`;
  return { to, cc, bcc, subject, html: body ? body.split('\n').map(paragraph).join('') : '' };
}

/** The header above quoted mail in the interface language, with the original's date written in it. */
export function quoteText(date: number | null | undefined): QuoteText {
  const raw = rawMessages('compose.quote.');
  return {
    wrote: raw['compose.quote.wrote'],
    forwarded: raw['compose.quote.forwarded'],
    from: raw['compose.quote.from'],
    date: raw['compose.quote.date'],
    subject: raw['compose.quote.subject'],
    to: raw['compose.quote.to'],
    when: date != null ? dateFormat({ weekday: 'short', year: 'numeric', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' }).format(date) : null,
  };
}

/** Words that say a file is attached: the interface language's and English. */
function attachmentWords(): string[] {
  return wordList(t('compose.attachmentWords'), en['compose.attachmentWords']);
}

class Compose {
  list = $state<ComposerState[]>([]);
  private timers = new Map<number, ReturnType<typeof setTimeout>>();
  /** Since when a composer has something that is not saved. */
  private since = new Map<number, number>();
  /** Composers changed since the mail server's Drafts have what is written in them. */
  private apart = new Set<number>();
  /** Saves under way, by composer: a first one gives the draft the id that everything after it needs. */
  private saves = new Map<number, Promise<void>>();
  /** Composers asking something before sending, however often Send is pressed meanwhile. */
  private asking = new Set<number>();

  /** The account one looks through: what is new is written from there. */
  through: () => number | null = () => null;
  /** Puts away what was answered ("Send and archive"), if that is on screen; false when it isn't. */
  putAway: (data: DraftInput) => boolean = () => false;

  constructor() {
    // Undo sending or discarding, and opening a draft put away: here, or handed over by a window of its own.
    windows.handle(['send', 'discard', 'open'], (step) => this.runStep(step));
  }

  private async runStep(step: ToastStep) {
    if (step.kind === 'open') return this.openDraft(step.draftId);
    if (step.kind !== 'send' && step.kind !== 'discard') return;
    const draftId = step.kind === 'send' ? await api.cancelSend(step.outboxId) : await api.saveDraft(null, step.data, false);
    // Undone (with z) once it had gone out: it stays sent.
    if (draftId == null) {
      toasts.show(t('outbox.alreadySent'));
      return;
    }
    this.open(step.data, { draftId, focus: 1, savedAt: Date.now() });
    if (step.kind === 'send') toasts.show(t('compose.sendingCancelled'));
  }

  /**
   * Saves what is being written and leaves it open: Envelope is about to start anew, and the next one
   * opens it again. Null when something could not be saved, which has been said.
   */
  async saveAll(): Promise<Writing[] | null> {
    const open = [...this.list];
    await Promise.all(open.filter((c) => this.since.has(c.key) || this.saves.has(c.key)).map((c) => this.store(c, false)));
    if (open.some((c) => this.since.has(c.key))) return null;
    return open.flatMap((c) => (c.draftId == null ? [] : [{ draft: c.draftId, minimized: c.minimized }]));
  }

  /** Opens again what the Envelope before this one had open. */
  async openAgain(writing: Writing[]) {
    for (const { draft, minimized } of writing) {
      await this.openDraft(draft);
      const c = this.list.find((x) => x.draftId === draft);
      if (c && minimized) c.minimized = true;
    }
  }

  /** Composers of a window of its own: every one is put away (saved) as the window closes. */
  async closeAll() {
    await Promise.all(this.list.map((c) => this.close(c.key)));
  }

  /**
   * Moves a composer into a window of its own: what is written is saved as a draft first, and the
   * window opens it (a message with nothing in it yet opens as a new one).
   */
  async popOut(key: number) {
    const c = this.get(key);
    if (!c) return;
    const data = $state.snapshot(c.data) as DraftInput;
    const title = data.subject || t('composer.titleNewMessage');
    try {
      await this.saves.get(key);
      let id = c.draftId;
      if (!isEmpty(data) || id != null) id = await api.saveDraft(id, signed(data, c.seen), false);
      this.remove(key);
      await api.windows.open('compose', id, title);
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  defaultAccount(): number {
    return this.through() ?? mail.accounts[0]?.id ?? 0;
  }

  /** The signature of the identity a draft is sent from. */
  signatureOf(data: Pick<DraftInput, 'identityId' | 'accountId'>): string | null {
    const identity =
      mail.identities.find((i) => i.id === data.identityId) ??
      mail.identities.find((i) => i.accountId === data.accountId && i.isDefault);
    return identity?.signature?.trim() ? identity.signature : null;
  }

  private withSignature(data: DraftInput): DraftInput {
    if (data.html || data.mode !== 'new') return data;
    const signature = this.signatureOf(data);
    if (signature) data.html = `<p></p><div class="envelope-signature">${signature}</div>`;
    return data;
  }

  open(data: DraftInput, opts: Partial<ComposerState> = {}): ComposerState {
    const c: ComposerState = {
      key: keySeq++,
      draftId: null,
      data,
      inline: false,
      threadId: null,
      sourceMessageId: null,
      minimized: false,
      saving: false,
      savedAt: null,
      seen: opts.draftId != null ? null : 0,
      anew: 0,
      unsure: null,
      // New messages start in the To field; replies start in the editor.
      focus: data.to.length === 0 ? 0 : 1,
      ...opts,
    };
    // Only one inline reply per conversation.
    if (c.inline) this.list = this.list.filter((x) => !(x.inline && x.threadId === c.threadId));
    // One sheet at a time: what lay on it waits.
    if (!c.inline) for (const x of this.list) if (!x.inline) x.minimized = true;
    this.list.push(c);
    return this.list[this.list.length - 1];
  }

  new(prefill: Partial<DraftInput> = {}): ComposerState | undefined {
    if (mail.accounts.length === 0) {
      ui.open('addAccount');
      return;
    }
    // Another new message from a message's window of its own: in a window of its own too.
    if (ui.window === 'compose' && this.list.length) {
      api.windows.open('compose', null, t('composer.titleNewMessage')).catch((e) => toasts.error(errorMessage(e)));
      return;
    }
    const data = this.withSignature({ ...emptyDraft(prefill.accountId ?? this.defaultAccount()), ...prefill });
    return this.open(data);
  }

  /** A `mailto:` link, followed in a message or from another app (or `--compose`, and New message in the tray). */
  fromMailto(url: string) {
    this.new(mailtoDraft(url));
  }

  /** Something shared from another app of the phone: what it says, and the files it brings. */
  async fromShare({ letter, files, missed }: Shared) {
    if (missed) toasts.error(t('compose.shareMissed', { count: missed }));
    if (missed && !files.length && letter === 'mailto:') return;
    try {
      const all = files.length ? await api.fileInfo(files) : [];
      const attachments = all.map((f) => ({ filename: f.filename, mimeType: f.mimeType, size: f.size, path: f.path }));
      const c = this.new({ ...mailtoDraft(letter), attachments });
      // Nothing else has it any more, so it is saved like something one has written.
      if (c && (files.length || letter !== 'mailto:')) this.changed(c.key);
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  async reply(m: MessageView, mode: 'reply' | 'replyAll' | 'forward') {
    try {
      // An encrypted original is decrypted first, so the reply can quote it (and a forward has
      // the attachments inside an encryption or an opaque S/MIME signature).
      if (isContained(m)) await pgp.open(m.id);
      await coming(async () => {
        this.open(await api.composeReply(m.id, mode, quoteText(m.date)), { threadId: m.threadId });
      });
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  /** Forwards a message as an attachment (`message/rfc822`), in a new message. */
  forwardAsAttachment(m: MessageView) {
    const subject = m.subject.trim();
    const name = fileName(subject) || fileName(t('common.noSubject'));
    const signature = this.signatureOf({ accountId: m.accountId });
    this.new({
      accountId: m.accountId,
      html: signature ? `<p></p><div class="envelope-signature">${signature}</div>` : '',
      subject: /^fwd?:/i.test(subject) ? subject : `Fwd: ${subject}`,
      attachments: [{ filename: `${name}.eml`, mimeType: 'message/rfc822', size: m.size, messageId: m.id }],
      replyToMessageId: m.id,
      mode: 'forward',
    });
  }

  /**
   * Which draft a message in Drafts was a copy of. With every save there is another one, and whoever presses a draft
   * just then may press the one before.
   */
  private copies = new Map<number, number>();

  /** Opens a draft for editing (or brings its composer forward). */
  async openDraft(draft: number | Draft) {
    const id = typeof draft === 'number' ? draft : draft.id;
    if (typeof draft !== 'number' && draft.serverMessageId != null) this.copies.set(draft.serverMessageId, id);
    const existing = this.list.find((c) => c.draftId === id);
    if (existing) {
      existing.minimized = false;
      existing.focus++;
      return;
    }
    // Being written in a window of its own (not this one): that comes forward.
    const mine = ui.window === 'compose' && ui.windowId === id;
    if (!mine && (await api.windows.focus('compose', id).catch(() => false))) return;
    try {
      const d = typeof draft === 'number' ? await api.draft(draft) : draft;
      this.open(d.data, { draftId: d.id, sourceMessageId: d.serverMessageId, focus: 1, savedAt: d.updatedAt, seen: d.updatedAt });
    } catch (e) {
      toasts.error(t('compose.draftOpenFailed', { error: errorMessage(e) }));
    }
  }

  /**
   * Opens a draft message (from Drafts, or in a conversation) in a composer to edit it. False when it is not there any more, unless
   * it is known which draft that was; nothing is said about it then.
   */
  async editMessage(m: MessageView, quiet = false): Promise<boolean> {
    const open = this.list.find((c) => c.sourceMessageId === m.id);
    if (open) {
      open.minimized = false;
      open.focus++;
      return true;
    }
    try {
      if (isEncrypted(m)) await pgp.open(m.id);
      await this.openDraft(await api.draftForMessage(m.id));
    } catch (e) {
      const gone = (e as { kind?: string } | null)?.kind === 'notFound';
      const id = gone ? this.copies.get(m.id) : undefined;
      if (id !== undefined) await this.openDraft(id);
      else if (gone && quiet) return false;
      else toasts.error(t('compose.draftOpenFailed', { error: errorMessage(e) }));
    }
    return true;
  }

  get(key: number): ComposerState | undefined {
    return this.list.find((c) => c.key === key);
  }

  changed(key: number) {
    const timer = this.timers.get(key);
    if (timer) clearTimeout(timer);
    const since = this.since.get(key) ?? Date.now();
    this.since.set(key, since);
    this.apart.add(key);
    this.timers.set(key, setTimeout(() => this.save(key, false), Math.max(0, Math.min(PAUSE, since + LONGEST - Date.now()))));
  }

  async save(key: number, upload: boolean) {
    const c = this.get(key);
    if (c) await this.store(c, upload);
  }

  /** It is put away for a while: the mail server's Drafts have it by then, and with them every other mail program. */
  async rest(key: number) {
    if (!this.apart.has(key)) return;
    clearTimeout(this.timers.get(key));
    await this.save(key, true);
  }

  /** Saves what is being written at once: the app may not be there a second from now. */
  saveNow(): Promise<unknown> {
    const going: Promise<unknown>[] = [this.leaving];
    for (const [key, timer] of this.timers) {
      clearTimeout(timer);
      const c = this.get(key);
      // Not after the one under way: rather a second draft than a lost sentence.
      if (c && this.since.has(key)) going.push(this.write(c, false));
    }
    return (this.leaving = Promise.all(going));
  }
  private leaving: Promise<unknown> = Promise.resolve();

  /** Saves a composer's draft (also once it is closed); `upload` stores it on the server too. */
  private async store(c: ComposerState, upload: boolean) {
    const save = (this.saves.get(c.key) ?? Promise.resolve()).then(() => this.write(c, upload));
    this.saves.set(c.key, save);
    await save;
    if (this.saves.get(c.key) === save) this.saves.delete(c.key);
  }

  private async write(c: ComposerState, upload: boolean) {
    this.since.delete(c.key);
    if (isEmpty(c.data) && c.draftId == null) return;
    c.saving = true;
    const before = c.draftId;
    try {
      c.draftId = await api.saveDraft(before, signed($state.snapshot(c.data) as DraftInput, c.seen), upload);
      c.savedAt = Date.now();
      // What was written since it was sent there isn't in it.
      if (upload && !this.since.has(c.key)) this.apart.delete(c.key);
      // From here on it is this device's.
      c.seen ??= 0;
      if (before != null && before !== c.draftId) void this.keptApart(before, c.draftId);
    } catch (e) {
      this.since.set(c.key, Date.now());
      toasts.error(t('compose.saveFailed', { error: errorMessage(e) }));
    } finally {
      c.saving = false;
    }
  }

  /** Saved as another draft than the one it was: somebody else wrote in that one, or it is gone. */
  private async keptApart(before: number, now: number) {
    const there = await api.draft(before).catch((e) => ((e as { kind?: string } | null)?.kind === 'notFound' ? null : undefined));
    // It may be the same one, first saved without a network and known by another id then.
    if (there === undefined || there?.id === now) return;
    toasts.show(t(there ? 'compose.keptApart' : 'compose.goneElsewhereKept'), { duration: 8000 });
  }

  private remove(key: number) {
    const timer = this.timers.get(key);
    if (timer) clearTimeout(timer);
    this.timers.delete(key);
    this.since.delete(key);
    this.apart.delete(key);
    this.list = this.list.filter((c) => c.key !== key);
  }

  /** A draft that could not be saved after all: it is shown to whoever wrote it, unless it is open. */
  giveBack(draftId: number, data: DraftInput) {
    const c = this.list.find((c) => c.draftId === draftId);
    if (!c) return void this.open(data);
    // Only this window has it now.
    this.since.set(c.key, Date.now());
    this.apart.add(c.key);
    // Put away, nobody would look for it there; but not over what is being written.
    if (c.minimized && !this.list.some((x) => !x.inline && !x.minimized)) (c.minimized = false), c.focus++;
  }

  /**
   * Drafts open here may be written, sent or thrown away in another window, or on another device; and the page
   * may be left between two saves. Returns how to stop watching.
   */
  watch(): () => void {
    // While the page still lives: of what is sent in its last moment, a browser may lose some.
    const leaves = () => this.saveNow();
    window.addEventListener('beforeunload', leaves);
    let timer: ReturnType<typeof setTimeout> | undefined;
    const soon = () => {
      clearTimeout(timer);
      if (document.visibilityState === 'visible' && this.list.length) timer = setTimeout(() => void this.lookAgain(), 400);
    };
    const off = api.onEvent((e) => {
      if (e.type === 'draftChanged' ? e.writer !== writer() && this.list.some((c) => c.draftId === e.draftId) : e.type === 'mailChanged' || e.type === 'outboxChanged') soon();
    });
    document.addEventListener('visibilitychange', soon);
    window.addEventListener('focus', soon);
    return () => {
      off();
      clearTimeout(timer);
      window.removeEventListener('beforeunload', leaves);
      document.removeEventListener('visibilitychange', soon);
      window.removeEventListener('focus', soon);
    };
  }

  private async lookAgain() {
    for (const c of [...this.list]) {
      const id = c.draftId;
      if (id == null || this.saves.has(c.key)) continue;
      const there = await api.draft(id).catch((e) => ((e as { kind?: string } | null)?.kind === 'notFound' ? null : undefined));
      // Closed, sent or saved here meanwhile.
      if (there === undefined || this.get(c.key)?.draftId !== id || this.saves.has(c.key)) continue;
      if (there) {
        this.takeOver(c, there);
        continue;
      }
      if (this.since.has(c.key)) {
        // The last words are nowhere else.
        c.draftId = null;
        toasts.show(t('compose.goneElsewhereKept'), { duration: 8000 });
        continue;
      }
      const data = $state.snapshot(c.data) as DraftInput;
      await windows.hold(async () => {
        this.remove(c.key);
        await windows.toast(t('compose.goneElsewhere', { subject: data.subject || t('common.noSubject') }), { kind: 'discard', data, threadId: c.inline ? c.threadId : null }, 8000);
      });
    }
  }

  /** Shows what somebody else wrote in a draft that is open here. With words of its own that are not saved yet, it becomes another draft instead (`seen`). */
  private takeOver(c: ComposerState, d: Draft) {
    if (d.data.writer === writer() || d.updatedAt === c.seen || this.since.has(c.key)) return;
    c.seen = d.updatedAt;
    c.savedAt = d.updatedAt;
    c.sourceMessageId = d.serverMessageId;
    if (same({ ...d.data, writer: null }, { ...($state.snapshot(c.data) as DraftInput), writer: null })) return;
    c.data = d.data;
    c.anew++;
  }

  /** Takes a message back of which nobody knows whether it was sent; false when it has gone out. */
  private async takeBack({ key, data, draftId }: Attempt, mine: number | null): Promise<boolean> {
    // Asked with its key the engine says which one it was, or takes it now, with time enough to stop it.
    const draft = await api.cancelSend(await api.send(draftId, data, 60_000, null, key));
    if (draft == null) return false;
    await this.dropDraft(draft, mine);
    return true;
  }

  /** Deletes a draft that only kept the text for a while, unless it is `mine`: the one the message is known by. */
  private async dropDraft(id: number | null, mine: number | null) {
    if (id != null && id !== mine) await api.deleteDraft(id).catch(() => {});
  }

  /** Closes a composer in which nothing is written, without a word. A draft that has become empty goes with it. */
  drop(key: number) {
    const c = this.get(key);
    if (!c) return;
    this.remove(key);
    const gone = async () => {
      await this.saves.get(key);
      if (c.draftId != null) await api.deleteDraft(c.draftId).catch(() => {});
    };
    void gone();
  }

  async close(key: number, quiet = false) {
    const c = this.get(key);
    if (!c) return;
    // Anything written is saved as it is now, also when it was closed before its first save.
    const written = this.apart.has(key);
    await windows.hold(async () => {
      this.remove(key);
      if (written || (c.draftId != null && !quiet)) await this.store(c, true);
      if (c.draftId != null && !quiet) await windows.toast(t('compose.draftSaved'), { kind: 'open', draftId: c.draftId });
    });
  }

  /** Throws a draft away (with its server copy); Undo brings it back as it was. */
  async discard(key: number) {
    const c = this.get(key);
    if (!c) return;
    const data = $state.snapshot(c.data) as DraftInput;
    const { inline, threadId } = c;
    await windows.hold(async () => {
      this.remove(key);
      await this.saves.get(key);
      if (c.draftId != null) await api.deleteDraft(c.draftId).catch(() => {});
      if (isEmpty(data)) {
        toasts.show(t('compose.draftDiscarded'));
        return;
      }
      await windows.toast(t('compose.draftDiscarded'), { kind: 'discard', data, threadId: inline ? threadId : null });
    });
  }

  /**
   * The questions asked before sending: addresses that look wrong, a missing subject, a
   * mentioned attachment that isn't there. `prepare` runs last (encryption may ask for a
   * passphrase). The answer says what to do instead of sending, if anything.
   */
  async send(key: number, sendAt: number | null = null, prepare?: () => Promise<boolean>): Promise<SendOutcome> {
    const c = this.get(key);
    if (!c) return null;
    const data = $state.snapshot(c.data) as DraftInput;
    const recipients = [...data.to, ...data.cc, ...data.bcc];
    if (recipients.length === 0) {
      toasts.error(t('compose.noRecipients'));
      return 'edit';
    }
    if (this.asking.has(key)) return null;
    this.asking.add(key);
    try {
      const wrong = recipients.filter((a) => !EMAIL.test(a.email.trim()));
      if (wrong.length) {
        const list = wrong.map((a) => (a.name ? `${displayName(a)} <${a.email}>` : a.email)).join(', ');
        if (wrong.some((a) => !sendable(a.email))) {
          // Not an address at all: there is nothing to send it to.
          toasts.error(t('compose.invalidAddresses', { count: wrong.length, addresses: list }));
          return 'edit';
        }
        const ok = await dialogs.confirm({
          title: t('compose.checkAddressesTitle', { count: wrong.length }),
          message: t('compose.checkAddressesMessage', { count: wrong.length, addresses: list }),
          confirmLabel: t('compose.sendAnyway'),
          cancelLabel: t('compose.editAddresses'),
        });
        if (!ok || !this.get(key)) return 'edit';
      }
      if (!data.subject.trim()) {
        const ok = await dialogs.confirm({ title: t('compose.confirmNoSubject'), confirmLabel: t('common.send') });
        if (!ok || !this.get(key)) return null;
      }
      if (data.attachments.length === 0) {
        const word = mentionedAttachment(data.html, attachmentWords());
        if (word) {
          const answer = await dialogs.choose({
            title: t('compose.attachTitle'),
            message: t('compose.attachMessage', { word }),
            confirmLabel: t('compose.sendAnyway'),
            cancelLabel: t('compose.attach'),
          });
          if (!this.get(key)) return null;
          if (answer === false) return 'attach';
          if (answer !== true) return null;
        }
      }
      if (prepare && !(await prepare())) return null;
    } finally {
      this.asking.delete(key);
    }
    if (!this.get(key)) return null;
    const before = c.unsure;
    // The same message again has the same key. Changed since, it is another one, and the first must not go out, too.
    const again = !!before && JSON.stringify(before.data) === JSON.stringify(data);
    const attempt = again ? before : { key: newKey(), data, draftId: c.draftId };
    return windows.hold(async () => {
      this.remove(key);
      let waits: number | undefined;
      let kept: Promise<number | null> | null = null;
      const tell = () => (waits ??= toasts.show(t(api.platform === 'web' ? 'compose.waitingToSend' : 'desktop.waitingToSend'), { kind: 'progress', duration: 0 }));
      const slow: ReturnType<typeof setTimeout>[] = [];
      if (api.cloud) {
        // It is nowhere else, should this page be closed now.
        const keep = () => {
          kept = api.saveDraft(c.draftId, signed(data, c.seen), false).catch(() => null);
          if (!api.cloud!.online()) tell();
        };
        if (!api.cloud!.online()) keep();
        else slow.push(setTimeout(keep, ANSWERED));
        slow.push(setTimeout(tell, 3 * ANSWERED));
      }
      try {
        await this.saves.get(key);
        if (!again) attempt.draftId = c.draftId;
        if (before && !again && !(await this.takeBack(before, c.draftId))) {
          toasts.show(t('compose.sentBefore'), { duration: 0 });
          this.open(data, { draftId: (await kept) ?? c.draftId, seen: c.seen, inline: c.inline, threadId: c.threadId });
          return null;
        }
        const delay = sendAt ? 0 : ui.settings.undoSendSeconds * 1000;
        const outboxId = await api.send(attempt.draftId, signed(data, c.seen), delay, sendAt, attempt.key);
        // The drafts that kept it since then are done with.
        await this.dropDraft(c.draftId, attempt.draftId);
        await this.dropDraft(await kept, attempt.draftId);
        const label = sendAt
          ? t('compose.scheduledFor', { time: dateFormat({ weekday: 'short', hour: 'numeric', minute: '2-digit' }).format(sendAt) })
          : t('compose.sending');
        await windows.toast(label, { kind: 'send', outboxId, data, threadId: c.inline ? c.threadId : null }, sendAt ? 8000 : Math.max(3000, delay));
        if (ui.settings.sendAndArchive && data.mode !== 'forward') await this.archiveAnswered(data);
        return 'sent' as const;
      } catch (e) {
        toasts.error(errorMessage(e));
        const unsure = (e as { kind?: string } | null)?.kind === 'unsure' ? attempt : before;
        const open = this.open(data, { draftId: (await kept) ?? c.draftId, seen: c.seen, inline: c.inline, threadId: c.threadId, unsure });
        // The last words may be in no draft yet.
        void this.save(open.key, false);
        return null;
      } finally {
        slow.forEach(clearTimeout);
        if (waits != null) toasts.dismiss(waits);
      }
    });
  }

  /** "Send and archive": what was answered goes. */
  private async archiveAnswered(data: DraftInput) {
    if (this.putAway(data) || data.replyToMessageId == null || (data.mode !== 'reply' && data.mode !== 'replyAll')) return;
    // It was answered in a window of its own, or from somewhere else.
    try {
      const conversation = (await api.message(data.replyToMessageId)).conversation?.id;
      if (conversation == null) return;
      const token = await api.moveThreads([conversation], null, { kind: 'archive' });
      await windows.toast(t('mail.archived'), { kind: 'moves', tokens: [token] });
    } catch {
      /* it was sent: what was answered stays where it is */
    }
  }
}

export const compose = new Compose();
