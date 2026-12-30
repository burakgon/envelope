import { api } from '../api';
import type { Account, EngineEvent, Folder, FolderRole, Identity, MessageView, OutboxItem, SyncState, ThreadSummary, ToastStep } from '../api';
import { errorMessage, toasts } from './toasts.svelte';
import { dialogs } from './dialogs.svelte';
import { windows } from './windows.svelte';
import { t } from '../i18n';

/** The interface name of a special folder ("Inbox", "Sent", …), whatever the server calls it. */
export function roleLabel(role: FolderRole): string {
  return t(`mailbox.${role}`);
}

function debounce(fn: () => void, ms: number) {
  let timer: ReturnType<typeof setTimeout> | null = null;
  return () => {
    if (timer) clearTimeout(timer);
    timer = setTimeout(fn, ms);
  };
}

/** The accounts with their folders and senders, and what waits to be sent. What lies in the folders is look/mail/boxes.ts. */
class Mail {
  accounts = $state<Account[]>([]);
  folders = $state<Folder[]>([]);
  identities = $state<Identity[]>([]);
  outbox = $state<OutboxItem[]>([]);

  /** What was heard of an account since it was asked for last. */
  private heard = new Map<number, { sync: SyncState; asked: number }>();
  private asked = 0;

  meEmails = $derived(new Set([...this.accounts.map((a) => a.email), ...this.identities.map((i) => i.email)].map((e) => e.toLowerCase())));
  accountById = $derived(new Map(this.accounts.map((a) => [a.id, a])));
  folderById = $derived(new Map(this.folders.map((f) => [f.id, f])));
  multiAccount = $derived(this.accounts.length > 1);

  inboxUnread = $derived(this.folders.filter((f) => f.role === 'inbox').reduce((n, f) => n + f.unreadCount, 0));

  private foldersSoon = debounce(() => this.loadFolders(), 120);

  constructor() {
    // Undo, here or handed over by a window of its own that closed.
    windows.handle(['moves', 'snooze', 'mute'], (step) => this.undoStep(step));
  }

  async init() {
    await Promise.all([this.loadAccounts(), this.loadFolders()]);
    api.onEvent((e) => this.onEvent(e));
  }

  async loadAccounts() {
    const asked = ++this.asked;
    const [accounts, identities] = await Promise.all([api.accounts(), api.identities()]);
    for (const a of accounts) {
      const heard = this.heard.get(a.id);
      // Said since it was asked: the answer may be from before.
      if (heard && heard.asked >= asked) a.sync = heard.sync;
    }
    this.accounts = accounts;
    this.identities = identities;
  }

  async loadFolders() {
    this.folders = await api.folders();
  }

  async loadOutbox() {
    try {
      this.outbox = await api.outbox();
      // Decided, here or on another device: nothing has to be said about it any more.
      for (const [id, toast] of this.unclear) if (!this.outbox.some((x) => x.id === id && (x.state === 'unsure' || x.state === 'checking'))) this.unclear.delete(id), toasts.dismiss(toast);
    } catch {
      /* without a network: what waits to be sent is as it was */
    }
  }
  /** What is said of messages that may have been sent, by their number in the outbox. */
  private unclear = new Map<number, number>();

  private onEvent(e: EngineEvent) {
    switch (e.type) {
      case 'accountsChanged':
        this.loadAccounts();
        this.foldersSoon();
        break;
      case 'foldersChanged':
      case 'mailChanged':
        this.foldersSoon();
        break;
      case 'syncStatus': {
        this.heard.set(e.accountId, { sync: e.sync, asked: this.asked });
        const a = this.accounts.find((x) => x.id === e.accountId);
        if (a) a.sync = e.sync;
        break;
      }
      case 'outboxChanged':
        this.loadOutbox();
        break;
      case 'sendFailed':
        // Out of reach for now: no alarm, the outbox sends it when it can.
        if (e.retrying) toasts.show(t('mail.sendWaiting'), { duration: 6000 });
        else toasts.error(t('mail.sendFailed', { error: errorMessage(e.error) }));
        break;
      case 'sendUnclear':
        this.unclear.set(e.outboxId, toasts.show(t('mail.sendUnclear', { subject: e.subject || t('common.noSubject') }), { kind: 'error', duration: 0 }));
        this.loadOutbox();
        break;
      case 'senderReplaced':
        toasts.show(t('mail.senderReplaced', { wanted: e.wanted, used: e.used }), { duration: 0 });
        break;
    }
  }

  /** A row's conversation in a window of its own. */
  openWindow(row: ThreadSummary) {
    if (row.id < 0) return;
    api.windows.open('thread', row.threadId ?? row.id, row.subject || t('common.noSubject')).catch((e) => toasts.error(errorMessage(e)));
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

  async markMessageRead(m: MessageView, seen: boolean) {
    m.flags.seen = seen;
    await api.setFlags([], [m.id], { seen });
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
