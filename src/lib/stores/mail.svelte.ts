import { SvelteSet } from 'svelte/reactivity';
import { api } from '../api';
import type {
  Account,
  Address,
  Draft,
  EngineEvent,
  Folder,
  FolderRole,
  Identity,
  ListFilter,
  Mailbox,
  MessageView,
  MoveTarget,
  OutboxItem,
  SortOrder,
  ThreadDetail,
  ThreadPage,
  ThreadSummary,
  ToastStep, SyncState,
} from '../api';
import { errorMessage, outOfReach, toasts } from './toasts.svelte';
import { dialogs } from './dialogs.svelte';
import { ui } from './ui.svelte';
import { windows } from './windows.svelte';
import { t, type MessageKey } from '../i18n';
import { dateFormat } from '../utils/format';
import { writer } from '../utils/writer';

type MailChanged = Extract<EngineEvent, { type: 'mailChanged' }>;

const PAGE = 150;

export const roleOrder: FolderRole[] = ['inbox', 'starred', 'important', 'drafts', 'sent', 'archive', 'all', 'junk', 'trash'];

/** The interface name of a special folder ("Inbox", "Sent", …), whatever the server calls it. */
export function roleLabel(role: FolderRole): string {
  return t(`mailbox.${role}`);
}

/** Toasts after a move: [one row, several conversations, several messages (a list of messages one by one)]. */
type MoveToasts = [MessageKey, MessageKey, MessageKey];
const movedMessages: Record<MoveTarget['kind'], MoveToasts> = {
  inbox: ['mail.movedToInbox', 'mail.movedToInboxCount', 'messages.movedToInbox'],
  archive: ['mail.archived', 'mail.archivedCount', 'messages.archived'],
  trash: ['mail.movedToTrash', 'mail.movedToTrashCount', 'messages.movedToTrash'],
  junk: ['mail.markedAsSpam', 'mail.markedAsSpamCount', 'messages.markedAsSpam'],
  folder: ['mail.moved', 'mail.movedCount', 'messages.moved'],
};

/** What a list is called in the sort orders it keeps (`ui.settings.sortOrders`). */
function listKey(mailbox: Mailbox, search: string): string {
  if (search) return 'search';
  switch (mailbox.kind) {
    case 'unified':
      return `unified:${mailbox.role}`;
    case 'folder':
      return `folder:${mailbox.id}`;
    default:
      return mailbox.kind;
  }
}

/** A draft only on this computer as a row of Drafts (id: the draft's, negated). */
function localDraftRow(d: Draft, me: Address | null): ThreadSummary {
  const text = d.data.html
    .replace(/<div class="envelope-(?:quote|forward|signature)">[\s\S]*$/, '')
    .replace(/<[^>]+>/g, ' ')
    .replace(/&nbsp;/g, ' ')
    .replace(/&amp;/g, '&')
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/\s+/g, ' ')
    .trim();
  const to = [...d.data.to, ...d.data.cc];
  return {
    id: -d.id,
    accountId: d.data.accountId,
    subject: d.data.subject,
    snippet: text.slice(0, 200),
    lastDate: d.updatedAt,
    messageCount: 1,
    unreadCount: 0,
    flagged: false,
    hasAttachments: d.data.attachments.length > 0,
    draftCount: 1,
    participants: to.length ? to : me ? [me] : [],
    lastSender: to[0] ?? me,
    folderIds: [],
    category: 'people',
    isInvite: false,
    muted: false,
    snoozedUntil: null,
    localDraftId: d.id,
  };
}

function debounce(fn: () => void, ms: number) {
  let timer: ReturnType<typeof setTimeout> | null = null;
  return () => {
    if (timer) clearTimeout(timer);
    timer = setTimeout(fn, ms);
  };
}

const isUnderWay = (sync: SyncState) => sync.state === 'connecting' || sync.state === 'syncing';

class Mail {
  accounts = $state<Account[]>([]);
  folders = $state<Folder[]>([]);
  identities = $state<Identity[]>([]);
  outbox = $state<OutboxItem[]>([]);
  /** Sent conversations still waiting for a reply after their reminder came due. */
  followUpCount = $state(0);

  mailbox = $state<Mailbox>({ kind: 'unified', role: 'inbox' });
  search = $state('');
  filter = $state<ListFilter>({});
  category = $state<string | null>('people');

  items = $state<ThreadSummary[]>([]);
  total = $state(0);
  loading = $state(true);
  /** The list could not be asked for, and none is kept here. */
  away = $state(false);
  /** The accounts are known. */
  ready = $state(false);

  selectedId = $state<number | null>(null);
  checked = new SvelteSet<number>();
  anchorId: number | null = null;

  detail = $state<ThreadDetail | null>(null);
  detailLoading = $state(false);

  private seq = 0;
  /** That the list shows none says that there is none: it was read when no mail was on its way into it. */
  certain = $state(false);
  /** Counts how often it became uncertain. */
  private doubts = 0;
  /** What was said last of an account's sync, and how often the accounts had been asked for by then. */
  private heard = new Map<number, { sync: SyncState; asked: number }>();
  private asked = 0;
  /** How often a conversation was selected: one opened during a folder change keeps it open. */
  private selections = 0;
  /** Conversations opened, counted: one closed while it was still loading stays closed. */
  private opening = 0;
  /** What changed while a conversation was loading: what comes of it may be from before that. */
  private changedMeanwhile: MailChanged[] = [];
  private markReadTimer: ReturnType<typeof setTimeout> | null = null;

  meEmails = $derived(new Set([...this.accounts.map((a) => a.email), ...this.identities.map((i) => i.email)].map((e) => e.toLowerCase())));
  accountById = $derived(new Map(this.accounts.map((a) => [a.id, a])));
  folderById = $derived(new Map(this.folders.map((f) => [f.id, f])));
  multiAccount = $derived(this.accounts.length > 1);

  isInboxView = $derived(
    !this.search &&
      ((this.mailbox.kind === 'unified' && this.mailbox.role === 'inbox') ||
        (this.mailbox.kind === 'folder' && this.folderById.get(this.mailbox.id)?.role === 'inbox')),
  );
  splitActive = $derived(this.isInboxView && ui.settings.splitInbox);
  /** The mailbox shows a folder, of one account or of all. */
  isMailView = $derived(!this.search && (this.mailbox.kind === 'unified' || this.mailbox.kind === 'folder'));
  isArchiveView = $derived(
    !this.search &&
      ((this.mailbox.kind === 'unified' && this.mailbox.role === 'archive') ||
        (this.mailbox.kind === 'folder' && this.folderById.get(this.mailbox.id)?.role === 'archive')),
  );
  /** The accounts whose mail the mailbox shows. */
  shownAccounts = $derived.by(() => {
    const folder = this.mailbox.kind === 'folder' ? this.folderById.get(this.mailbox.id) : undefined;
    return this.accounts.filter((a) => a.enabled && (!folder || folder.accountId === a.id));
  });
  /** How much of their mail is here, while part of it is still to come. */
  coming = $derived.by(() => {
    let [fetched, total] = [0, 0];
    for (const { sync } of this.shownAccounts) {
      if (sync.state !== 'syncing' || !sync.total) continue;
      fetched += Math.min(sync.fetched ?? 0, sync.total);
      total += sync.total;
    }
    return total ? { fetched, total } : null;
  });
  /** Mail is on its way into the list: that it shows none says nothing yet. */
  fetching = $derived(
    this.isMailView &&
      !this.away &&
      (!!this.coming ||
        this.shownAccounts.some(({ id, sync }) => {
          // Without a folder it has not begun.
          if (sync.state === 'idle') return !this.folders.some((f) => f.accountId === id);
          return isUnderWay(sync) && !this.hasMail(id);
        })),
  );

  /** Drafts are listed: drafts only on this computer join the server's. */
  inDrafts = $derived(
    !this.search &&
      ((this.mailbox.kind === 'unified' && this.mailbox.role === 'drafts') ||
        (this.mailbox.kind === 'folder' && this.folderById.get(this.mailbox.id)?.role === 'drafts')),
  );

  mailboxTitle = $derived.by(() => {
    if (this.search) return t('mailbox.search');
    const mb = this.mailbox;
    switch (mb.kind) {
      case 'unified':
        return mb.role === 'inbox' && this.multiAccount ? t('mailbox.allInboxes') : roleLabel(mb.role);
      case 'folder': {
        const f = this.folderById.get(mb.id);
        if (!f) return t('mailbox.folder');
        return f.role ? roleLabel(f.role) : f.name;
      }
      case 'starred':
        return t('mailbox.starred');
      case 'vip':
        return t('mailbox.vip');
      case 'snoozed':
        return t('mailbox.snoozed');
      case 'followUp':
        return t('mailbox.followUp');
      case 'everything':
        return t('mailbox.all');
    }
  });

  mailboxSubtitle = $derived.by(() => {
    const mb = this.mailbox;
    if (mb.kind === 'folder' && this.multiAccount) {
      const f = this.folderById.get(mb.id);
      const a = f && this.accountById.get(f.accountId);
      return a ? (a.label ?? a.email) : '';
    }
    return '';
  });

  inboxUnread = $derived(this.folders.filter((f) => f.role === 'inbox').reduce((n, f) => n + f.unreadCount, 0));

  /** Unread counts per split-inbox category (inbox only). */
  categoryUnread = $state<Record<string, number>>({});

  /**
   * Messages one by one ("Group into conversations" off): the rows are messages (`id` the
   * message's, `threadId` its conversation's), and actions take them rather than conversations.
   */
  byMessage = $derived(!ui.settings.conversationView && ui.window === 'main');
  /** The order of the list shown: each folder (and search) keeps its own. */
  sort = $derived<SortOrder>(ui.settings.sortOrders[listKey(this.mailbox, this.search)] ?? 'newest');

  private refreshSoon = debounce(() => this.refresh(), 60);
  private foldersSoon = debounce(() => this.loadFolders(), 120);

  /** The list is shown (the main window); a window of its own has only its conversation. */
  private listed = true;

  constructor() {
    // Undo, here or handed over by a window of its own that closed.
    windows.handle(['moves', 'snooze', 'mute'], (step) => this.undoStep(step));
  }

  async init() {
    await Promise.all([this.loadAccounts(), this.loadFolders()]);
    api.onEvent((e) => this.onEvent(e));
    // Changed in another window: the list as it says now.
    ui.onChangedElsewhere((key) => {
      if (key === 'conversationView') this.relist();
      else if (key === 'sortOrders') this.refresh();
    });
    api.cloud?.onOnline((online) => online && this.away && this.refresh());
    this.ready = true;
    await this.refresh();
    this.loadOutbox();
    this.loadFollowUps();
  }

  /** A window of its own: accounts, folders and what changes, but no list. */
  async initWindow() {
    this.listed = false;
    await Promise.all([this.loadAccounts(), this.loadFolders()]);
    api.onEvent((e) => this.onEvent(e));
    this.loading = false;
    this.ready = true;
  }

  private followUpsSoon = debounce(() => this.loadFollowUps(), 400);

  async loadFollowUps() {
    try {
      const page = await api.threads({ mailbox: { kind: 'followUp' }, offset: 0, limit: 1 });
      this.followUpCount = page.total;
    } catch {
      this.followUpCount = 0;
    }
  }

  async loadAccounts() {
    const asked = ++this.asked;
    const [accounts, identities] = await Promise.all([api.accounts(), api.identities()]);
    for (const a of accounts) {
      const heard = this.heard.get(a.id);
      // Said since it was asked: the answer may be from before.
      if (heard && heard.asked >= asked) a.sync = heard.sync;
    }
    const added = accounts.some((a) => !this.accountById.has(a.id));
    this.accounts = accounts;
    this.identities = identities;
    this.reconsider(added);
  }

  async loadFolders() {
    this.folders = await api.folders();
    this.reconsider();
  }

  /**
   * A list that was read while mail was on its way, or before there was an account, is read again
   * when that is over. Until then one without rows does not say that everything is dealt with.
   */
  private reconsider(doubt = false) {
    if (doubt || this.fetching) {
      this.certain = false;
      this.doubts++;
    }
    if (!this.certain && !this.fetching && !this.loading) this.refresh();
  }

  async loadOutbox() {
    try {
      this.outbox = await api.outbox();
    } catch {
      /* without a network: what waits to be sent is as it was */
    }
  }

  /** Whether a change is about a conversation. One that names none may be about any of its account. */
  private changes(e: MailChanged, thread: ThreadSummary): boolean {
    return e.threadIds.length ? e.threadIds.includes(this.conversationOf(thread)) : e.accountId === thread.accountId;
  }

  private onEvent(e: EngineEvent) {
    switch (e.type) {
      case 'accountsChanged':
        this.loadAccounts();
        this.foldersSoon();
        this.refreshSoon();
        break;
      case 'foldersChanged':
        this.foldersSoon();
        break;
      case 'mailChanged':
        this.refreshSoon();
        this.foldersSoon();
        if (this.followUpCount) this.followUpsSoon();
        if (this.detail && this.changes(e, this.detail.thread)) this.reloadDetail();
        if (this.detailLoading) this.changedMeanwhile.push(e);
        break;
      case 'syncStatus': {
        this.heard.set(e.accountId, { sync: e.sync, asked: this.asked });
        const a = this.accounts.find((x) => x.id === e.accountId);
        if (a) a.sync = e.sync;
        this.reconsider();
        break;
      }
      case 'outboxChanged':
        this.loadOutbox();
        break;
      case 'draftChanged':
        // Whoever wrote it has said so already.
        if (e.writer !== writer()) this.draftsChanged();
        break;
      case 'followUpDue':
        this.followUpsSoon();
        if (this.isMailbox({ kind: 'followUp' })) this.refreshSoon();
        break;
      case 'sendFailed':
        // Out of reach for now: no alarm, the outbox sends it when it can.
        if (e.retrying) toasts.show(t('mail.sendWaiting'), { duration: 6000 });
        else toasts.error(t('mail.sendFailed', { error: errorMessage(e.error) }));
        break;
      case 'sendUnclear':
        this.loadOutbox();
        toasts.show(t('mail.sendUnclear', { subject: e.subject || t('common.noSubject') }), { kind: 'error', duration: 0 });
        break;
      case 'senderReplaced':
        toasts.show(t('mail.senderReplaced', { wanted: e.wanted, used: e.used }), { duration: 0 });
        break;
    }
  }

  // ----- list ------------------------------------------------------------------

  /** The list as it is shown: the mailbox (every one while searching), its filter and inbox tab, the search. */
  private shown(): { mailbox: Mailbox; filter: ListFilter; search: string | null } {
    const filter: ListFilter = { ...this.filter };
    if (this.splitActive && this.category) filter.category = this.category;
    return { mailbox: this.search ? { kind: 'everything' } : this.mailbox, filter, search: this.search || null };
  }

  private query(offset: number, limit: number) {
    return api.threads({ ...this.shown(), sort: this.sort, messages: this.byMessage, offset, limit });
  }

  /** The conversation of a row: the row itself, or the conversation of the message it is. */
  conversationOf(row: ThreadSummary): number {
    return row.threadId ?? row.id;
  }

  /** The conversations of rows (to snooze, mute or follow up: those are kept for conversations). */
  threadsOf(ids: number[]): number[] {
    if (!this.byMessage) return ids;
    const rows = new Map([...this.items, ...(this.detail ? [this.detail.thread] : [])].map((r) => [r.id, r]));
    return [...new Set(ids.map((id) => (rows.has(id) ? this.conversationOf(rows.get(id)!) : id)))];
  }

  /** The rows of these conversations. */
  private rowsOf(threadIds: number[]): number[] {
    const set = new Set(threadIds);
    return this.items.filter((r) => set.has(this.conversationOf(r))).map((r) => r.id);
  }

  /** Groups replies into conversations, or lists messages one by one; the list reads itself again. */
  setGrouped(on: boolean) {
    if (on === ui.settings.conversationView) return;
    ui.set('conversationView', on);
    this.relist();
  }

  /** Sorts the list shown (and keeps the order for this folder). */
  setSort(order: SortOrder) {
    const key = listKey(this.mailbox, this.search);
    const orders = { ...ui.settings.sortOrders };
    if (order === 'newest') delete orders[key];
    else orders[key] = order;
    ui.set('sortOrders', orders);
    this.items = [];
    this.loading = true;
    this.refresh();
  }

  /** A row's conversation in a window of its own (Shift+Enter, a double click, the reader's button). */
  openWindow(row: ThreadSummary) {
    if (row.id < 0) return;
    // A phone has one window.
    if (ui.phone) {
      this.showConversation(this.conversationOf(row));
      return;
    }
    api.windows.open('thread', this.conversationOf(row), row.subject || t('common.noSubject')).catch((e) => toasts.error(errorMessage(e)));
  }

  /** A row of the list, or the one open in the reader. */
  private rowOf(id: number): ThreadSummary | undefined {
    return this.items.find((r) => r.id === id) ?? (this.detail?.thread.id === id ? this.detail.thread : undefined);
  }

  /** Undoes what a toast offers to undo. */
  private async undoStep(step: ToastStep) {
    try {
      if (step.kind === 'moves') {
        for (const token of step.tokens) await api.undo(token);
      } else if (step.kind === 'snooze') {
        await api.snooze(step.threadIds, null);
      } else if (step.kind === 'mute') {
        await api.muteThreads(step.threadIds, false);
        for (const token of step.tokens) await api.undo(token);
      }
    } catch (e) {
      toasts.error(errorMessage(e));
    }
    this.refresh();
  }

  /** Rows of another kind than before: nothing selected, the conversation closed, read again. */
  relist() {
    this.select(null);
    this.checked.clear();
    this.items = [];
    this.loading = true;
    this.refresh();
  }

  /** A draft was saved or discarded here: Drafts, if on screen, lists it as it is now. */
  draftsChanged() {
    if (this.inDrafts) this.refreshSoon();
  }

  /** Drafts only on this computer that belong in the Drafts being viewed. */
  private async localDrafts(): Promise<ThreadSummary[]> {
    if (!this.inDrafts || this.filter.unread || this.filter.starred) return [];
    const mb = this.mailbox;
    const account = mb.kind === 'folder' ? this.folderById.get(mb.id)?.accountId : null;
    try {
      const drafts = await api.drafts();
      return drafts
        .filter((d) => d.localOnly && (account == null || d.data.accountId === account))
        .filter((d) => !this.filter.attachments || d.data.attachments.length > 0)
        .map((d) => {
          const me = this.identities.find((i) => i.id === d.data.identityId) ?? this.identities.find((i) => i.accountId === d.data.accountId);
          return localDraftRow(d, me ? { name: me.name, email: me.email } : null);
        });
    } catch {
      return [];
    }
  }

  async refresh() {
    if (!this.listed) return;
    const seq = ++this.seq;
    const doubts = this.doubts;
    const quiet = !this.fetching;
    const want = Math.max(this.items.filter((t) => t.id > 0).length, PAGE);
    try {
      const [page, local] = await Promise.all([this.query(0, want), this.localDrafts()]);
      if (seq !== this.seq) return;
      // Drafts only here go among the others by date (first, when the list is by sender).
      const order = this.sort;
      const byDate = (a: ThreadSummary, b: ThreadSummary) => (order === 'oldest' ? a.lastDate - b.lastDate : b.lastDate - a.lastDate);
      this.items = !local.length ? page.items : order === 'sender' ? [...local.sort(byDate), ...page.items] : [...local, ...page.items].sort(byDate);
      this.total = page.total + local.length;
      this.loading = false;
      this.away = false;
      this.certain = quiet && doubts === this.doubts;
      this.reconsider();
      if (this.splitActive) this.loadCategoryCounts();
    } catch (e) {
      if (seq === this.seq) {
        this.loading = false;
        this.away = outOfReach(e);
        if (!this.away) toasts.error(errorMessage(e));
      }
    }
  }

  private async loadCategoryCounts() {
    const counts: Record<string, number> = {};
    try {
      await Promise.all(
        ['people', 'newsletters', 'notifications'].map(async (c) => {
          const p = await api.threads({ mailbox: this.mailbox, filter: { category: c, unread: true }, messages: this.byMessage, offset: 0, limit: 1 });
          counts[c] = p.total;
        }),
      );
    } catch {
      return; // Without a network the counts stay as they were.
    }
    this.categoryUnread = counts;
  }

  async loadMore() {
    if (this.items.length >= this.total) return;
    const seq = this.seq;
    const local = this.items.filter((t) => t.id < 0).length;
    let page: ThreadPage;
    try {
      page = await this.query(this.items.length - local, PAGE);
    } catch (e) {
      // Asked for again when the list is scrolled further.
      if (seq === this.seq && !outOfReach(e)) toasts.error(errorMessage(e));
      return;
    }
    if (seq !== this.seq) return;
    const known = new Set(this.items.map((t) => t.id));
    this.items = [...this.items, ...page.items.filter((t) => !known.has(t.id))];
    this.total = page.total + local;
  }

  /** Goes to the mailbox `mb`, and to Mail unless `show` is false. */
  setMailbox(mb: Mailbox, show = true) {
    const selections = this.selections;
    // One pane at a time: the new list shows.
    if (ui.single) this.closeThread();
    this.mailbox = mb;
    this.search = '';
    this.filter = {};
    this.checked.clear();
    this.category = 'people';
    this.items = [];
    this.loading = true;
    if (show) ui.view = 'mail';
    this.refresh().then(() => this.closeUnlisted(selections));
  }

  /**
   * After going to another folder or inbox tab: the conversation that was open beside the list
   * closes unless the list has it (or another one was opened meanwhile).
   */
  private closeUnlisted(selections: number) {
    const id = this.selectedId;
    if (id == null || this.selections !== selections || this.loading) return;
    if (!this.items.some((t) => t.id === id)) this.select(null);
  }

  setSearch(q: string) {
    if (q === this.search) return;
    this.search = q;
    this.items = [];
    this.loading = true;
    this.checked.clear();
    this.refresh();
  }

  setCategory(c: string | null) {
    const selections = this.selections;
    this.category = c;
    this.items = [];
    this.loading = true;
    this.refresh().then(() => this.closeUnlisted(selections));
  }

  setFilter(f: ListFilter) {
    this.filter = f;
    this.items = [];
    this.loading = true;
    this.refresh();
  }

  isMailbox(mb: Mailbox): boolean {
    if (this.search) return false;
    return JSON.stringify(mb) === JSON.stringify(this.mailbox);
  }

  // ----- selection & reading ---------------------------------------------------

  select(id: number | null, opts: { open?: boolean } = {}) {
    this.selections++;
    this.selectedId = id;
    this.anchorId = id;
    // A draft only on this computer has no conversation to read: it opens in a composer.
    if (id != null && id < 0) this.detail = null;
    else if (id != null && opts.open !== false) this.openThread(id);
    if (id == null) this.detail = null;
  }

  /** Every row loaded is checked, and the list has more than were loaded: "Select all N" offers them. */
  moreToCheck = $derived(
    this.total > this.items.length && this.items.length > 0 && this.items.every((t) => t.id < 0 || this.checked.has(t.id)) && this.checked.size < this.total,
  );
  /** The accounts of conversations checked beyond the rows loaded (actions take them out of their account's folder). */
  private accountOf = new Map<number, number>();

  /** Checks every conversation of the list as it is shown, not only the rows loaded so far. */
  async checkAll() {
    try {
      const { mailbox, filter, search } = this.shown();
      for (const r of await api.threadRefs(mailbox, filter, search, this.byMessage)) {
        this.accountOf.set(r.id, r.accountId);
        this.checked.add(r.id);
      }
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  toggleCheck(id: number) {
    if (this.checked.has(id)) this.checked.delete(id);
    else this.checked.add(id);
    this.anchorId = id;
  }

  checkRange(id: number) {
    const ids = this.items.map((t) => t.id);
    const a = ids.indexOf(this.anchorId ?? this.selectedId ?? id);
    const b = ids.indexOf(id);
    if (a < 0 || b < 0) return this.toggleCheck(id);
    const [from, to] = a < b ? [a, b] : [b, a];
    for (let i = from; i <= to; i++) this.checked.add(ids[i]);
  }

  /** Threads an action applies to: the checked ones, or the selected one (`local`: with drafts only on this computer). */
  targets(local = false): number[] {
    const ids = this.checked.size > 0 ? [...this.checked] : this.selectedId != null ? [this.selectedId] : [];
    return local ? ids : ids.filter((id) => id > 0);
  }

  /** One pane at a time, and it is the list: moving through it doesn't open the conversations. */
  private get listing(): boolean {
    return ui.single && this.detail == null && !this.detailLoading;
  }

  move(delta: number) {
    if (this.items.length === 0) return;
    const i = this.items.findIndex((t) => t.id === this.selectedId);
    const next = i < 0 ? 0 : Math.min(this.items.length - 1, Math.max(0, i + delta));
    this.select(this.items[next].id, { open: !this.listing });
    if (next > this.items.length - 30) this.loadMore();
  }

  /** Opens the next unread conversation below the selected one (Space at the end of a conversation). */
  nextUnread() {
    const i = this.items.findIndex((t) => t.id === this.selectedId);
    const next = this.items.slice(i + 1).find((t) => t.unreadCount > 0);
    if (next) this.select(next.id);
    else toasts.show(t(this.byMessage ? 'messages.noMoreUnread' : 'mail.noMoreUnread'));
  }

  /** A row as the reader shows it: a conversation, or one message with its conversation beside it. */
  load(id: number): Promise<ThreadDetail> {
    return this.byMessage ? api.message(id) : api.thread(id);
  }

  /**
   * Opens a conversation from outside the list (a notification, a task, a contact, an answer
   * of Ask AI): with messages one by one, its newest message.
   */
  async showConversation(threadId: number) {
    if (!this.byMessage) return this.select(threadId);
    const row = this.items.find((r) => r.threadId === threadId);
    if (row) return this.select(row.id);
    try {
      const d = await api.thread(threadId);
      const last = [...d.messages].reverse().find((m) => !m.flags.draft) ?? d.messages[d.messages.length - 1];
      if (last) this.select(last.id);
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  /**
   * Opens again the conversation that the main window let go of had open (its row `id`), as it was:
   * not marked read (new mail in it stays unread), and not at all when it is gone.
   */
  async reopen(id: number) {
    if (id < 0) return;
    this.selections++;
    this.selectedId = id;
    this.anchorId = id;
    await this.openThread(id, true);
  }

  async openThread(id: number, reopened = false) {
    if (this.markReadTimer) clearTimeout(this.markReadTimer);
    const opening = ++this.opening;
    this.detailLoading = this.detail?.thread.id !== id;
    this.changedMeanwhile = [];
    try {
      const d = await this.load(id);
      if (this.selectedId !== id || this.opening !== opening) return;
      this.detail = d;
      this.detailLoading = false;
      const missing = d.messages.filter((m) => !m.body && !m.tooLarge).map((m) => m.id);
      if (missing.length) this.fetchBodies(id, missing);
      if (this.changedMeanwhile.some((e) => this.changes(e, d.thread))) this.reloadDetail();
      const delay = ui.settings.markReadDelayMs;
      if (!reopened && d.thread.unreadCount > 0 && delay >= 0) {
        this.markReadTimer = setTimeout(() => {
          if (this.selectedId === id) this.setRead([id], true, true);
        }, delay);
      }
    } catch (e) {
      if (this.opening !== opening) return;
      this.detailLoading = false;
      if (this.selectedId !== id) return;
      if (reopened) this.select(null);
      else toasts.error(errorMessage(e));
    }
  }

  /** Back to the list (one pane at a time): the conversation closes, its row stays selected. */
  closeThread() {
    if (this.markReadTimer) clearTimeout(this.markReadTimer);
    this.opening++;
    this.detail = null;
    this.detailLoading = false;
  }

  private async fetchBodies(threadId: number, ids: number[]) {
    try {
      // A long conversation comes in parts, the newest first: a server gives out only so much at once.
      for (let end = ids.length; end > 0; end -= 100) {
        const updated = await api.loadBodies(ids.slice(Math.max(0, end - 100), end));
        if (this.detail?.thread.id !== threadId) return;
        const byId = new Map(updated.map((m) => [m.id, m]));
        this.detail = { ...this.detail, messages: this.detail.messages.map((m) => byId.get(m.id) ?? m) };
      }
    } catch (e) {
      toasts.error(t('mail.downloadFailed', { error: errorMessage(e) }));
    }
  }

  private async reloadDetail() {
    const id = this.detail?.thread.id;
    if (id == null) return;
    try {
      const d = await (this.detail?.conversation ? api.message(id) : api.thread(id));
      if (this.detail?.thread.id !== id) return;
      // Keep already-downloaded bodies while the fresh copy has none.
      const old = new Map(this.detail.messages.map((m) => [m.id, m]));
      d.messages = d.messages.map((m) => (m.body ? m : { ...m, body: old.get(m.id)?.body ?? null }));
      this.detail = d;
      const missing = d.messages.filter((m) => !m.body && !m.tooLarge && !old.has(m.id)).map((m) => m.id);
      if (missing.length) this.fetchBodies(id, missing);
    } catch (e) {
      // Gone (a draft saved again is a new message): not shown as if it were still there.
      if ((e as { kind?: string })?.kind === 'notFound' && this.detail?.thread.id === id) this.detail = null;
    }
  }

  // ----- actions -------------------------------------------------------------------

  /** Source folder of a thread (of this account) for "move" style actions in the current view. */
  private sourceFor(accountId: number | undefined): number | null {
    if (this.search) return null;
    const mb = this.mailbox;
    if (mb.kind === 'folder') return mb.id;
    if (mb.kind === 'unified' && accountId != null) {
      return this.folders.find((f) => f.accountId === accountId && f.role === mb.role)?.id ?? null;
    }
    return null;
  }

  /** Removes threads from the visible list immediately and advances selection. */
  private removeLocally(ids: number[]) {
    const set = new Set(ids);
    const idx = this.items.findIndex((t) => t.id === this.selectedId);
    const wasSelected = this.selectedId != null && set.has(this.selectedId);
    this.items = this.items.filter((t) => !set.has(t.id));
    this.total = Math.max(0, this.total - ids.length);
    for (const id of ids) this.checked.delete(id);
    if (wasSelected && ui.phone) {
      // Back to the list, as mail apps on phones do: the next one is a tap away.
      this.closeThread();
      this.selectedId = null;
    } else if (wasSelected) {
      const next = this.items[Math.min(idx, this.items.length - 1)];
      this.select(next ? next.id : null, { open: !this.listing });
    }
  }

  /**
   * Moves threads; `folderName` names the destination in the confirmation ("Moved to Work"),
   * `messages` replaces it ([one conversation, several]).
   */
  async moveTo(target: MoveTarget, ids = this.targets(), folderName?: string, messages?: MoveToasts) {
    if (ids.length === 0) return;
    const byThread = new Map(this.items.map((th) => [th.id, th]));
    // Group by source folder (per account in unified views).
    const groups = new Map<number | null, number[]>();
    for (const id of ids) {
      const s = this.sourceFor(byThread.get(id)?.accountId ?? this.accountOf.get(id));
      groups.set(s, [...(groups.get(s) ?? []), id]);
    }
    const one = this.byMessage;
    await windows.hold(async () => {
      this.removeLocally(ids);
      try {
        const tokens = await Promise.all(
          [...groups].map(([source, rows]) => (one ? api.moveMessages(rows, source, target) : api.moveThreads(rows, source, target))),
        );
        const count = ids.length;
        const which = count < 2 ? 0 : one ? 2 : 1;
        const message =
          folderName != null
            ? t((['mail.movedToFolder', 'mail.movedToFolderCount', 'messages.movedToFolder'] as const)[which], { folder: folderName, count })
            : t((messages ?? movedMessages[target.kind])[which], { count });
        await windows.toast(message, { kind: 'moves', tokens });
      } catch (e) {
        toasts.error(errorMessage(e));
        this.refresh();
      }
    });
  }

  archive(ids?: number[]) {
    return this.moveTo({ kind: 'archive' }, ids);
  }

  trash(ids = this.targets(true)) {
    const local = ids.filter((id) => id < 0);
    if (local.length) this.discardLocal(local);
    ids = ids.filter((id) => id > 0);
    if (!ids.length) return;
    const mb = this.mailbox;
    const inTrash = !this.search && ((mb.kind === 'folder' && this.folderById.get(mb.id)?.role === 'trash') || (mb.kind === 'unified' && mb.role === 'trash'));
    if (inTrash) return this.deleteForever(ids);
    return this.moveTo({ kind: 'trash' }, ids);
  }

  /** Discards drafts only on this computer (rows of Drafts), with Undo. */
  private async discardLocal(rowIds: number[]) {
    const ids = this.items.filter((t) => rowIds.includes(t.id) && t.localDraftId != null).map((t) => t.localDraftId!);
    this.removeLocally(rowIds);
    try {
      const drafts = await Promise.all(ids.map((id) => api.draft(id)));
      await Promise.all(ids.map((id) => api.deleteDraft(id)));
      toasts.undoable(ids.length > 1 ? t('mail.draftsDiscarded', { count: ids.length }) : t('compose.draftDiscarded'), async () => {
        for (const d of drafts) await api.saveDraft(null, d.data, false);
        this.refresh();
      });
    } catch (e) {
      toasts.error(errorMessage(e));
      this.refresh();
    }
  }

  /** Asks before `count` conversations (`messages`: messages) are deleted for good: from Trash, or by emptying Trash or Spam. */
  confirmDeleteForever(count: number, messages = false) {
    return dialogs.confirm({
      title: t(messages ? 'messages.deleteForeverTitle' : 'mail.deleteForeverTitle', { count }),
      message: t('mail.deleteForeverMessage', { count }),
      confirmLabel: t('threadList.deleteForever'),
      danger: true,
    });
  }

  /** Deletes conversations for good (from Trash), once the question with their count is answered yes. */
  async deleteForever(ids = this.targets()) {
    if (!ids.length) return;
    const one = this.byMessage;
    const ok = await this.confirmDeleteForever(ids.length, one);
    if (!ok) return;
    await windows.hold(async () => {
      this.removeLocally(ids);
      try {
        await (one ? api.deleteMessagesForever(ids) : api.deleteForever(ids));
        toasts.show(ids.length > 1 ? t(one ? 'messages.deleted' : 'mail.deletedCount', { count: ids.length }) : t('mail.deletedForever'));
      } catch (e) {
        toasts.error(errorMessage(e));
      }
    });
  }

  async setRead(ids: number[], seen: boolean, silent = false) {
    if (!ids.length) return;
    for (const th of this.items) if (ids.includes(th.id)) th.unreadCount = seen ? 0 : Math.max(1, th.unreadCount);
    if (this.detail && ids.includes(this.detail.thread.id)) {
      this.detail.thread.unreadCount = seen ? 0 : 1;
      if (seen) for (const m of this.detail.messages) m.flags.seen = true;
    }
    try {
      await (this.byMessage ? api.setFlags([], ids, { seen }) : api.setFlags(ids, [], { seen }));
      if (!silent && ids.length > 1) toasts.show(seen ? t('mail.markedRead') : t('mail.markedUnread'));
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  toggleRead(ids = this.targets()) {
    const first = this.rowOf(ids[0]);
    const seen = (first?.unreadCount ?? 0) > 0;
    if (!seen && this.markReadTimer) clearTimeout(this.markReadTimer);
    return this.setRead(ids, seen);
  }

  async setStar(ids: number[], flagged: boolean) {
    if (!ids.length) return;
    for (const t of this.items) if (ids.includes(t.id)) t.flagged = flagged;
    if (this.detail && ids.includes(this.detail.thread.id)) this.detail.thread.flagged = flagged;
    try {
      await (this.byMessage ? api.setFlags([], ids, { flagged }) : api.setFlags(ids, [], { flagged }));
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  toggleStar(ids = this.targets()) {
    const first = this.rowOf(ids[0]);
    return this.setStar(ids, !first?.flagged);
  }

  /** Snoozes conversations (a message's, in a list of messages one by one: snoozing is kept for conversations). */
  async snooze(until: number, ids = this.targets()) {
    if (!ids.length) return;
    const threads = this.threadsOf(ids);
    await windows.hold(async () => {
      this.removeLocally(this.byMessage ? this.rowsOf(threads) : ids);
      try {
        await api.snooze(threads, until);
        const when = dateFormat({ weekday: 'short', hour: 'numeric', minute: '2-digit' }).format(until);
        await windows.toast(t('mail.snoozedUntil', { when }), { kind: 'snooze', threadIds: threads });
      } catch (e) {
        toasts.error(errorMessage(e));
      }
    });
  }

  /** Mutes the conversations (archiving them from the inbox), or unmutes them when all are muted. */
  async toggleMute(ids = this.targets()) {
    if (!ids.length) return;
    const allMuted = ids.every((id) => this.rowOf(id)?.muted);
    const threads = this.threadsOf(ids);
    await windows.hold(async () => {
      try {
        if (allMuted) {
          await api.muteThreads(threads, false);
          toasts.show(t('mail.unmuted'));
          this.refresh();
          if (this.detail && threads.includes(this.conversationOf(this.detail.thread))) this.detail.thread.muted = false;
          return;
        }
        this.removeLocally(this.byMessage ? this.rowsOf(threads) : ids);
        const tokens = await api.muteThreads(threads, true);
        await windows.toast(threads.length > 1 ? t('mail.mutedCount', { count: threads.length }) : t('mail.muted'), { kind: 'mute', threadIds: threads, tokens });
      } catch (e) {
        toasts.error(errorMessage(e));
        this.refresh();
      }
    });
  }

  async unsnooze(ids = this.targets()) {
    const threads = this.threadsOf(ids);
    this.removeLocally(this.byMessage ? this.rowsOf(threads) : ids);
    await api.snooze(threads, null);
    toasts.show(t('mail.movedBackToInbox'));
  }

  async toggleLabel(folderId: number, ids = this.targets()) {
    const has = ids.map((id) => this.rowOf(id)).every((th) => !th || th.folderIds.includes(folderId));
    try {
      await (this.byMessage ? api.labelMessages(ids, folderId, !has) : api.setLabel(ids, folderId, !has));
      const name = this.folderById.get(folderId)?.name ?? '';
      toasts.show(has ? t('mail.labelRemoved', { name }) : t('mail.labelAdded', { name }));
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  async markMessageRead(m: MessageView, seen: boolean) {
    m.flags.seen = seen;
    await api.setFlags([], [m.id], { seen });
  }

  /**
   * Marks every unread conversation of the list as read, as the list shows it (mailbox, filter,
   * inbox tab and search), or of `folder` (from its menu in the sidebar). Undo marks the same
   * messages unread again.
   */
  async markAllRead(folder?: Folder) {
    const { mailbox, filter, search } = folder ? { mailbox: { kind: 'folder', id: folder.id } as Mailbox, filter: {}, search: null } : this.shown();
    const one = this.byMessage;
    try {
      const done = await api.markRead(mailbox, filter, search, one);
      if (!done.threads) {
        toasts.show(t(one ? 'messages.nothingUnread' : 'mail.nothingUnread'));
        return;
      }
      toasts.undoable(t(one ? 'messages.markedRead' : 'mail.markedReadCount', { count: done.threads }), async () => {
        await api.setFlags([], done.messageIds, { seen: false });
        this.refresh();
      });
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  /** Whether all these conversations are in Spam, where "Not spam" applies instead of "Report spam". */
  isSpam(ids = this.targets()): boolean {
    if (!ids.length) return false;
    const byId = new Map(this.items.map((th) => [th.id, th]));
    if (this.detail) byId.set(this.detail.thread.id, this.detail.thread);
    // Conversations checked beyond the rows loaded are in the list being shown.
    const mb = this.mailbox;
    const inSpam = !this.search && ((mb.kind === 'folder' && this.folderById.get(mb.id)?.role === 'junk') || (mb.kind === 'unified' && mb.role === 'junk'));
    return ids.every((id) => {
      const th = byId.get(id);
      return th ? th.folderIds.some((f) => this.folderById.get(f)?.role === 'junk') : inSpam && this.accountOf.has(id);
    });
  }

  /** Moves conversations out of Spam into the inbox; the server learns they are not spam. */
  notSpam(ids = this.targets()) {
    return this.moveTo({ kind: 'inbox' }, ids, undefined, ['mail.notSpam', 'mail.notSpamCount', 'messages.notSpam']);
  }

  /** Report spam, or "Not spam" for conversations already in Spam (the `!` key). */
  toggleSpam(ids = this.targets()) {
    return this.isSpam(ids) ? this.notSpam(ids) : this.moveTo({ kind: 'junk' }, ids);
  }

  /** The list is Follow up: sent conversations still waiting for a reply. */
  inFollowUp = $derived(this.mailbox.kind === 'followUp' && !this.search);

  /** Stops the follow-up reminders of conversations ("Done"). */
  async followUpDone(ids = this.targets()) {
    if (!ids.length) return;
    const threads = this.threadsOf(ids);
    if (this.inFollowUp) this.removeLocally(this.byMessage ? this.rowsOf(threads) : ids);
    try {
      await api.setFollowUp(threads, { kind: 'done' });
      this.loadFollowUps();
      toasts.undoable(t('mail.followUpDone', { count: threads.length }), () => this.followUpBack(threads));
    } catch (e) {
      toasts.error(errorMessage(e));
      this.refresh();
    }
  }

  /** Reminds again at `until` unless someone replies first. */
  async followUpLater(until: number, ids = this.targets()) {
    if (!ids.length) return;
    const threads = this.threadsOf(ids);
    if (this.inFollowUp) this.removeLocally(this.byMessage ? this.rowsOf(threads) : ids);
    try {
      await api.setFollowUp(threads, { kind: 'remindAt', at: until });
      this.loadFollowUps();
      const when = dateFormat({ weekday: 'short', hour: 'numeric', minute: '2-digit' }).format(until);
      toasts.undoable(t('mail.followUpLater', { when }), () => this.followUpBack(threads));
    } catch (e) {
      toasts.error(errorMessage(e));
      this.refresh();
    }
  }

  private async followUpBack(ids: number[]) {
    await api.setFollowUp(ids, { kind: 'due' });
    this.loadFollowUps();
    this.refresh();
  }

  foldersOf(accountId: number): Folder[] {
    return this.folders.filter((f) => f.accountId === accountId && !f.hidden);
  }

  /** Whether any mail of an account has ever come. */
  hasMail(accountId: number): boolean {
    return this.folders.some((f) => f.accountId === accountId && f.totalCount > 0);
  }

  /**
   * Whether mail is sorted by labels, as at Gmail. Someone who hides All Mail there from other apps
   * has folders, as on any other server.
   */
  byLabel(account: Account | undefined): boolean {
    return account?.kind === 'gmail' && !!this.roleFolder(account.id, 'all');
  }

  /** Whether mail can have labels: Gmail's, or categories of Outlook. */
  hasLabels(account: Account | undefined): boolean {
    return account?.kind === 'microsoft' || account?.kind === 'exchange' || this.byLabel(account);
  }

  roleFolder(accountId: number, role: FolderRole): Folder | undefined {
    return this.folders.find((f) => f.accountId === accountId && f.role === role);
  }
}

export const mail = new Mail();
