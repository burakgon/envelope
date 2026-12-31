import type * as T from './types';
import type { MailRule } from '../stores/ui.svelte';

export * from './types';

/** What the main window was asked to do while it was being made: what it would have heard as `event`. */
export interface Pending {
  event: string;
  payload: unknown;
}

/** What the menu at the top of a Mac's screen does with a letter. */
export type AskedOfLetter = 'reply' | 'replyAll' | 'forward' | 'archive' | 'later' | 'move' | 'star' | 'unread' | 'junk' | 'trash';
/** What it asks of a window. */
export interface Asked {
  what: AskedOfLetter | 'mail' | 'calendar' | 'tasks' | 'contacts' | 'find' | 'settings' | 'keys' | 'news' | 'updates' | 'print' | 'zoom';
  by?: 1 | -1 | 0;
}

/** Everything the UI can ask of the backend. */
export interface Api {
  readonly isDemo: boolean;
  /** Where the interface runs: the app of a computer or of a phone, a browser (also installed on a phone), or the demo. */
  readonly platform: 'desktop' | 'phone' | 'web' | 'demo';
  /** It has windows, which can lie beside each other and draw what is in them larger, and folders one can show. */
  readonly windowed: boolean;
  /** The person's Envelope account (docs/CLOUD.md); the demo has none. */
  readonly cloud: CloudApi | null;
  /** The window's interface has loaded: it shows. The main window gets what was asked of it meanwhile. */
  ready(): Promise<Pending[]>;
  info(): Promise<T.AppInfo>;
  /** Newer versions of Envelope, which it finds and fetches by itself (src-tauri/src/updates.rs). */
  updates: {
    /** The latest release when it is newer than this one: asked for `now`, or what is `known` without asking. */
    find(look: 'now' | 'known'): Promise<T.Release | null>;
    /** It is told whenever Envelope has looked, and has fetched what it found. */
    onFound(cb: (release: T.Release | null) => void): () => void;
    /**
     * Fetches that release and puts it in the place of this one. Unless the person `asked` for it, nothing
     * is fetched over a connection that is paid by what goes over it.
     */
    install(asked: boolean): Promise<T.Release>;
    /** How much of it is here, in percent. */
    onProgress(cb: (percent: number) => void): () => void;
    /**
     * Quits Envelope and starts it again, for the next one to show what this one does (`view`). A phone may ask the
     * person first: false when they thought better of it.
     */
    restart(view: unknown): Promise<boolean | void>;
    /** Nobody is at the computer: the version that waits could start now, if nothing is lost by it. */
    onRestartAsked(cb: () => void): () => void;
  };
  /** Calls to the backend not answered yet. */
  busy(): number;
  /**
   * The main window is let go of while it stays hidden, and made anew when it is wanted
   * (src-tauri/src/main_window.rs).
   */
  main: {
    /** What the main window let go of last showed, for this one to show again (once; else null). */
    restored(): Promise<unknown>;
    /** The hidden window is asked whether it can go now; it answers with `release` and the same `ask`. */
    onRelease(cb: (ask: number) => void): () => void;
    /** Lets go of this hidden window, keeping what it shows (`view`) for the next one; false when it stays. */
    release(ask: number, view: unknown): Promise<boolean>;
  };
  /** Start Envelope (in the tray) when the user logs in. */
  autostart: {
    get(): Promise<boolean>;
    set(enabled: boolean): Promise<void>;
  };
  /** Which app `mailto:` links open in, where the system leaves it to the apps to ask for that (on a Mac). */
  mailLinks: {
    /** Whether that is Envelope, and else the name of the one it is. */
    get(): Promise<{ ours: boolean; app: string | null }>;
    /** The system asks the person, who may not want it. */
    take(): Promise<void>;
  } | null;

  accounts(): Promise<T.Account[]>;
  discover(email: string): Promise<T.Discovery>;
  /** Accounts set up in other mail programs on this computer, not added here yet. A browser sees none. */
  accountsElsewhere(): Promise<T.FoundAccount[]>;
  addPasswordAccount(input: T.NewAccount): Promise<T.Account>;
  /** Adds an on-premises Exchange account (finds the server when no URL is given). */
  addExchangeAccount(input: T.NewExchangeAccount): Promise<T.Account>;
  /**
   * `signal` ends the waiting for the provider's page (with an error of the kind `cancelled`). With `mailbox`, Microsoft is
   * asked about mailboxes that are shared with the person, and that one is added.
   */
  addOAuthAccount(provider: T.OAuthProvider, loginHint?: string | null, signal?: AbortSignal, mailbox?: T.SharedMailbox): Promise<T.Account>;
  /** Adds a shared mailbox that opens with the account `through`. Null: Microsoft has to ask the person first, see above. */
  addSharedMailbox(through: number, mailbox: T.SharedMailbox): Promise<T.Account | null>;
  updateAccount(id: number, patch: T.AccountPatch): Promise<T.Account>;
  /** Signs in with changed connection settings (and a new password, or the stored one) without saving them. */
  verifyAccount(id: number, config: T.AccountConfig, password: string | null, davPassword: string | null): Promise<void>;
  /** Signs in to the calendars and contacts of an account that want another user name and password than its mail. */
  signInToCalendars(id: number, username: string, password: string): Promise<T.Account>;
  removeAccount(id: number): Promise<void>;
  reorderAccounts(ids: number[]): Promise<void>;
  syncNow(accountId?: number | null): Promise<void>;

  folders(): Promise<T.Folder[]>;
  /** A page of conversations, or (`query.messages`) of messages one by one. */
  threads(query: T.ThreadQuery): Promise<T.ThreadPage>;
  thread(id: number): Promise<T.ThreadDetail>;
  /** One message from a list of messages one by one: its row, the message and its conversation. */
  message(id: number): Promise<T.ThreadDetail>;
  loadBodies(ids: number[]): Promise<T.MessageView[]>;
  setFlags(threadIds: number[], messageIds: number[], change: T.FlagChange): Promise<void>;
  /** Marks every unread conversation of a list (mailbox, filter, inbox tab, search) as read; with `messages`, every unread message of a list of them. */
  markRead(mailbox: T.Mailbox, filter: T.ListFilter, search: string | null, messages?: boolean): Promise<T.MarkedRead>;
  /** Every conversation of a list (mailbox, filter, inbox tab, search), beyond the pages loaded; with `messages`, every message of a list of them. */
  threadRefs(mailbox: T.Mailbox, filter: T.ListFilter, search: string | null, messages?: boolean): Promise<T.ThreadRef[]>;
  /** Where the words of a search stand in the conversations it found; with `messages`, in the messages of a list of them. */
  passages(search: string, ids: number[], messages?: boolean): Promise<T.Passage[]>;
  /** Done with, reminds again later, or brings back the follow-up reminders of conversations. */
  setFollowUp(threadIds: number[], change: T.FollowUpChange): Promise<void>;
  moveThreads(threadIds: number[], source: number | null, target: T.MoveTarget): Promise<T.UndoToken>;
  /** Moves single messages, and nothing else of their conversations (a list of messages one by one). */
  moveMessages(messageIds: number[], source: number | null, target: T.MoveTarget): Promise<T.UndoToken>;
  undo(token: T.UndoToken): Promise<void>;
  deleteForever(threadIds: number[]): Promise<void>;
  deleteMessagesForever(messageIds: number[]): Promise<void>;
  snooze(threadIds: number[], until: number | null): Promise<void>;
  /** Mutes conversations (archiving them from the inbox) or unmutes them; muting returns the archive's undo tokens. */
  muteThreads(threadIds: number[], muted: boolean): Promise<T.UndoToken[]>;
  setLabel(threadIds: number[], folderId: number, add: boolean): Promise<void>;
  labelMessages(messageIds: number[], folderId: number, add: boolean): Promise<void>;

  /**
   * Folders and labels. Changes to the folder tree reach the server at once (and fail
   * offline); colors and emptying Trash or Spam work offline.
   */
  folder: {
    /** A folder at the top of an account or in `parentId`; a label in Gmail, a category with `label` in Outlook. */
    create(accountId: number, parentId: number | null, name: string, label: boolean, color?: string | null): Promise<T.Folder>;
    rename(id: number, name: string): Promise<void>;
    /** Into another folder of the account, or to the top with null. */
    move(id: number, parentId: number | null): Promise<void>;
    /** With its subfolders; their conversations move to Trash (labels are only taken off). */
    remove(id: number): Promise<void>;
    setColor(id: number, color: string | null): Promise<void>;
    /** Deletes everything in Trash or Spam for good; returns how many conversations went. */
    empty(id: number): Promise<number>;
    /** Uploads the messages of mbox files and saved messages (.eml) into the folder, as read mail. */
    import(id: number, paths: string[]): Promise<T.MessagesImported>;
    /** Writes the messages of the folder to an mbox file, oldest first; `cancelExport` stops it, and no file is written. */
    export(id: number, path: string): Promise<T.MessagesExported>;
    cancelExport(id: number): Promise<void>;
  };

  /** Mail rules run on mail that is already here. */
  rules: {
    matches(rule: MailRule, limit: number): Promise<T.RuleMatches>;
    apply(rule: MailRule, threadIds: number[]): Promise<T.RuleUndo>;
    undo(undo: T.RuleUndo): Promise<void>;
    /** Conversations from one sender alone (every message not the user's is theirs), newest first. */
    fromSender(email: string, limit: number): Promise<T.RuleMatches>;
  };
  messageSource(id: number): Promise<string>;
  /** Writes a message as it came to a file of its own (.eml), which mail apps open. */
  messageSave(id: number, path: string): Promise<void>;
  unsubscribe(messageId: number): Promise<boolean>;
  /** Senders of newsletters and other list mail, the busiest first. */
  subscriptions(): Promise<T.Subscription[]>;
  /** Takes conversations out of their inboxes, into Archive. */
  archiveFromInbox(threadIds: number[]): Promise<T.UndoToken[]>;

  /** Drafts not waiting in the outbox, with their server copies. */
  drafts(): Promise<T.Draft[]>;
  draft(id: number): Promise<T.Draft>;
  /** The draft to edit for a draft message: its local draft, or one made from it (written elsewhere). */
  draftForMessage(messageId: number): Promise<T.Draft>;
  /** Saves a draft (a new one when `id` is gone, or somebody else wrote in it: `DraftInput.seen`); `upload` also stores it on the server. */
  saveDraft(id: number | null, data: T.DraftInput, upload: boolean): Promise<number>;
  /** Discards a draft and its server copy. */
  deleteDraft(id: number): Promise<void>;
  /** `quote`: the header above the quoted original, in the interface language. */
  composeReply(messageId: number, mode: 'reply' | 'replyAll' | 'forward', quote?: T.QuoteText): Promise<T.DraftInput>;
  /** `key`: one for each message being written. Asked again with the same one, nothing is sent twice. */
  send(draftId: number | null, data: T.DraftInput, delayMs: number, sendAt: number | null, key?: string): Promise<number>;
  cancelSend(outboxId: number): Promise<number | null>;
  retrySend(outboxId: number): Promise<void>;
  outbox(): Promise<T.OutboxItem[]>;
  suggestContacts(query: string): Promise<T.ContactSuggestion[]>;
  /** Contact groups whose name has a word starting with `query`, with their members' addresses. */
  suggestGroups(query: string): Promise<T.GroupSuggestion[]>;
  identities(): Promise<T.Identity[]>;
  vips(): Promise<T.Vip[]>;
  setVip(email: string, name: string | null, vip: boolean): Promise<void>;
  saveIdentity(identity: T.Identity): Promise<number>;
  deleteIdentity(id: number): Promise<void>;

  fileInfo(paths: string[]): Promise<T.FileInfo[]>;
  stashFile(filename: string, data: Uint8Array): Promise<T.FileInfo>;
  /** Asks for files (to attach, unless `title` says otherwise); none when cancelled. */
  pickFiles(title?: string): Promise<string[]>;
  pickSavePath(filename: string): Promise<string | null>;
  /** Asks for a folder; null when cancelled. */
  pickFolder(title: string): Promise<string | null>;
  /** Asks for one file to open, of the given kinds (by extension); null when cancelled. */
  pickFile(title: string, filters: { name: string; extensions: string[] }[]): Promise<string | null>;
  attachmentOpen(id: number): Promise<void>;
  attachmentSave(id: number, target: string): Promise<void>;
  /** Saves attachments into a folder (names taken are numbered); returns the files written. */
  attachmentsSaveAll(ids: number[], dir: string): Promise<string[]>;
  /** Shows a file in the file manager. */
  revealPath(path: string): Promise<void>;
  attachmentUrl(id: number): string;
  inlineUrl(messageId: number, contentId: string): string;
  /** A file somebody has just chosen to attach, by its path since then; empty where a page has the file itself. */
  sentUrl(path: string): string;

  settings(): Promise<Record<string, unknown>>;
  setSetting(key: string, value: unknown): Promise<void>;
  setDecorations(native: boolean): Promise<void>;
  /** Translations for texts shown outside the window (notifications, tray menu), keyed `native.*`. */
  setNativeStrings(strings: Record<string, string>): Promise<void>;
  openUrl(url: string): Promise<void>;

  onEvent(cb: (e: T.EngineEvent) => void): () => void;
  onMailto(cb: (url: string) => void): () => void;
  /** A `webcal:` link was opened with Envelope. */
  onWebcal(cb: (url: string) => void): () => void;
  /** A message or calendar file was opened with Envelope. */
  onOpenFile(cb: (path: string) => void): () => void;
  /** Another app of the phone shares something, to be written about. */
  onShare(cb: (shared: T.Shared) => void): () => void;
  onOpenThread(cb: (threadId: number | null) => void): () => void;
  /** A task's notification was clicked. */
  onOpenTask(cb: (taskId: number) => void): () => void;
  /** An event reminder was clicked. */
  onOpenEvent(cb: (event: { id: number; start: number }) => void): () => void;
  /** Something was chosen in the menu at the top of the screen (src-tauri/src/mac/menu.rs). */
  onAsked(cb: (asked: Asked) => void): () => void;

  calendar: {
    list(): Promise<T.CalendarInfo[]>;
    setVisible(id: number, visible: boolean): Promise<void>;
    setColor(id: number, color: string): Promise<void>;
    /** Subscribes to an iCalendar feed (`webcal:` or `https:`); read-only, refreshed every few hours. */
    subscribe(url: string): Promise<T.CalendarInfo>;
    /** Fetches a subscribed calendar now. */
    refresh(id: number): Promise<void>;
    unsubscribe(id: number): Promise<void>;
    occurrences(from: number, to: number): Promise<T.Occurrence[]>;
    /** The birthdays in the address books, someone in two books once. */
    birthdays(): Promise<T.Birthday[]>;
    detail(eventId: number, recurrenceId: T.EventTime | null): Promise<T.EventDetail>;
    create(input: T.EventInput): Promise<number>;
    update(eventId: number, recurrenceId: T.EventTime | null, scope: T.EditScope, input: T.EventInput): Promise<void>;
    move(eventId: number, recurrenceId: T.EventTime | null, scope: T.EditScope, start: number, end: number): Promise<void>;
    remove(eventId: number, recurrenceId: T.EventTime | null, scope: T.EditScope): Promise<void>;
    respond(eventId: number, status: T.PartStat, comment?: string | null): Promise<void>;
    invite(messageId: number): Promise<T.InviteInfo>;
    respondInvite(messageId: number, status: T.PartStat, comment?: string | null): Promise<void>;
    /** Proposes another time for an invitation, answering it "maybe" at the same time (a "no" stays one); resolves to the answer given. */
    proposeTime(messageId: number, status: T.PartStat, start: number, end: number, comment?: string | null): Promise<T.PartStat>;
    /** The new time proposed in a message for an event the user organizes. */
    proposal(messageId: number): Promise<T.ProposalInfo>;
    /** Moves the event to the proposed time; every attendee gets the update. */
    acceptProposal(messageId: number): Promise<void>;
    /** Keeps the event's time and tells the attendee who proposed another. */
    declineProposal(messageId: number, comment?: string | null): Promise<void>;
    /** When people are busy, asked through the service of the calendar the meeting goes on. */
    freeBusy(calendarId: number, emails: string[], from: number, to: number): Promise<T.Availability[]>;
  };

  /** Automatic replies ("out of office"). Fails for accounts whose server has none. */
  autoReply: {
    get(accountId: number): Promise<T.AutoReplyInfo>;
    set(accountId: number, reply: T.AutoReply): Promise<void>;
  };

  /** Saved messages (.eml) and calendar files (.ics) opened from outside. */
  files: {
    open(path: string): Promise<T.OpenedFile>;
    /** Adds the file's events (or only `uids`) to a calendar, skipping ones already there. */
    importEvents(path: string, calendarId: number, uids?: string[] | null): Promise<T.ImportResult>;
    /** Adds the file's contacts (or only those at `indices`) to an address book, skipping people already there. */
    importContacts(path: string, bookId: number, indices?: number[] | null): Promise<T.ImportResult>;
    openPart(path: string, partId: string, filename: string): Promise<void>;
    savePart(path: string, partId: string, target: string): Promise<void>;
  };

  /** End-to-end encryption: OpenPGP, and S/MIME certificates. */
  crypto: {
    settings(): Promise<T.CryptoSettings>;
    setSettings(settings: T.CryptoSettings): Promise<void>;
    /** Every sending address and its key. */
    ownKeys(): Promise<T.OwnKey[]>;
    generateKey(email: string, name: string, passphrase?: string | null): Promise<T.KeyInfo>;
    /** Imports armored keys (public or secret); `ownEmail` makes a secret key that address's key. */
    importText(text: string, passphrase?: string | null, ownEmail?: string | null): Promise<T.KeyInfo[]>;
    importFile(path: string, passphrase?: string | null, ownEmail?: string | null): Promise<T.KeyInfo[]>;
    exportPublic(fingerprint: string): Promise<string>;
    /** A passphrase protects the exported copy of a key that has none. */
    exportSecret(fingerprint: string, passphrase?: string | null): Promise<string>;
    exportFile(fingerprint: string, secret: boolean, passphrase: string | null, path: string): Promise<void>;
    deleteKey(fingerprint: string): Promise<void>;
    /** Keys matching an address, a name or a fingerprint. */
    keys(query: string): Promise<T.KeyInfo[]>;
    setVerified(fingerprint: string, verified: boolean): Promise<void>;
    setOwnKey(email: string, fingerprint: string): Promise<void>;
    /** Checks a passphrase and remembers it until Envelope quits. */
    unlock(fingerprint: string, passphrase: string): Promise<void>;
    /** Forgets passphrases and decrypted messages. */
    lock(): Promise<void>;
    /** `replyTo`: the message being answered (its standard is the default). */
    composeStatus(accountId: number, identityId: number | null, from: T.Address | null, recipients: string[], replyTo?: number | null): Promise<T.ComposeCrypto>;
    /** Looks keys up in the recipients' Web Key Directories (and on keys.openpgp.org with `keyserver`). */
    lookup(emails: string[], keyserver: boolean, explicit: boolean): Promise<T.KeyInfo[]>;
    /** Decrypts and/or verifies a message. */
    open(messageId: number): Promise<T.OpenedMessage>;
    smime: {
      /** People's certificates (the user's own first) matching a name, address or fingerprint. */
      certificates(query: string): Promise<T.CertificateInfo[]>;
      /** A .p12 or .pfx file with its password (the user's own; fails with kind `badPassword`), or other people's certificates. */
      importFile(path: string, password: string | null, ownEmail: string | null): Promise<T.CertificateInfo[]>;
      /** The certificate as PEM text. */
      exportText(fingerprint: string): Promise<string>;
      /** Saves the certificate (DER for .cer and .der, else PEM). */
      exportFile(fingerprint: string, path: string): Promise<void>;
      /** Deletes a certificate, and the private key of one's own. */
      remove(fingerprint: string): Promise<void>;
    };
  };

  contacts: {
    books(): Promise<T.ContactBook[]>;
    /** Contacts matching `query` (name, e-mail, organization, phone), sorted by name. */
    list(query: string, bookId: number | null, offset: number, limit: number): Promise<T.ContactPage>;
    get(id: number): Promise<T.Contact>;
    /** Creates (id null) or updates a contact; returns its id. */
    save(contact: T.ContactInput): Promise<number>;
    remove(id: number): Promise<void>;
    /** Writes the people of an address book (or of all of them) to a vCard file; returns how many. */
    export(bookId: number | null, path: string): Promise<number>;
    /** People who are in an address book more than once (same e-mail, number or full name), the fullest first. */
    duplicates(): Promise<T.ContactSummary[][]>;
    /** Merges contacts into the first of `ids`; returns how many went into it. */
    merge(ids: number[]): Promise<number>;
    /** The groups of every address book (in their order, by name) with their members. */
    groups(): Promise<T.ContactGroup[]>;
    /** Creates a group in an address book with these of its contacts; returns its id. */
    createGroup(bookId: number, name: string, contactIds: number[]): Promise<number>;
    renameGroup(id: number, name: string): Promise<void>;
    /** Deletes a group; the people in it stay. */
    deleteGroup(id: number): Promise<void>;
    /** Adds contacts of the group's address book to it, and addresses; returns how many joined. */
    addToGroup(id: number, contactIds: number[], emails?: string[]): Promise<number>;
    /** Takes contacts, and members that are only an address, out of a group; returns how many left. */
    removeFromGroup(id: number, contactIds: number[], emails: string[]): Promise<number>;
  };

  tasks: {
    /** The local list first, then each account's lists in their order. */
    lists(): Promise<T.TaskList[]>;
    /** Tasks in display order; `includeCompleted` only applies to a list. */
    query(view: T.TaskView, includeCompleted: boolean): Promise<T.Task[]>;
    /** Open tasks due in [from, to) (ms), for the calendar. */
    due(from: number, to: number): Promise<T.Task[]>;
    get(id: number): Promise<T.Task>;
    /** A task's subtasks by position, completed ones included. */
    subtasks(id: number): Promise<T.Task[]>;
    create(input: T.TaskInput): Promise<T.Task>;
    /**
     * Saves a task (fields left out keep their value). A different `listId` moves it, and
     * unless both lists are local the moved task has a new id: go on with the one returned.
     */
    update(id: number, input: T.TaskInput): Promise<T.Task>;
    /** A repeating task with a due date on a CalDAV list comes back open with its next one. */
    complete(id: number, completed: boolean): Promise<T.Task>;
    /** Moves a task before another in its list (null: to the end). New tasks go to the end. */
    reorder(id: number, beforeId: number | null): Promise<void>;
    /** Deletes a task and its subtasks; for a few seconds `restore` can bring them back. */
    remove(id: number): Promise<void>;
    /** Brings back a task deleted with `remove`, with the subtasks deleted with it (fails once it is too late). */
    restore(id: number): Promise<T.Task>;
    createList(accountId: number | null, name: string): Promise<T.TaskList>;
    renameList(id: number, name: string): Promise<void>;
    removeList(id: number): Promise<void>;
    clearCompleted(listId: number): Promise<void>;
  };

  ai: {
    config(): Promise<T.AiConfig>;
    setConfig(settings: T.AiSettings, apiKey?: string | null): Promise<void>;
    presets(): Promise<T.AiPreset[]>;
    models(settings?: T.AiSettings | null, apiKey?: string | null): Promise<T.AiModel[]>;
    test(settings: T.AiSettings, apiKey?: string | null): Promise<string>;
    run(task: T.AiTask, onEvent?: (e: T.AiEvent) => void): T.AiRun;
  };

  window: {
    minimize(): Promise<void>;
    toggleMaximize(): Promise<void>;
    close(): Promise<void>;
    /** It takes the whole screen, and has no frame: maximized, or on a Mac in full screen. */
    isMaximized(): Promise<boolean>;
    onResized(cb: () => void): () => void;
    setTitle(title: string): Promise<void>;
    /** What the system draws of the windows goes with the page: on a Mac the frame, the menus and the questions. */
    setTheme(theme: 'system' | 'light' | 'dark'): Promise<void>;
    /** Draws this window's page at `level` times its size (1 = 100%), as a browser's zoom does. */
    setZoom(level: number): Promise<void>;
    /** Runs `cb` before this window closes, however it is closed (its button, Alt+F4, the window manager), and waits for it. */
    onCloseRequested(cb: () => Promise<void>): () => void;
  };

  /**
   * Windows of their own: a conversation, or a message being written. They show the same
   * interface (`?window=thread&id=…`), hear the same engine events, and keep their size.
   */
  windows: {
    /** Opens a conversation or a draft (`null`: a new message) in a window of its own, or brings it forward. */
    open(kind: T.WindowKind, id: number | null, title: string): Promise<void>;
    /** Brings forward the window of its own of a conversation or a draft; false without one. */
    focus(kind: T.WindowKind, id: number): Promise<boolean>;
    /** Gives the main window a toast for something done in this one as it closes; false when the main window isn't on screen. */
    handOver(toast: T.HandOver): Promise<boolean>;
    /** A toast another window handed over (heard by the main window). */
    onHandOver(cb: (toast: T.HandOver) => void): () => void;
    /** A setting changed, perhaps in another window. */
    onSetting(cb: (key: string, value: unknown) => void): () => void;
  };
}

/** The Envelope account behind this interface: who is signed in where, and which agents may do what. */
export interface CloudApi {
  /** Who is signed in; null when nobody is (the sign-in page shows). */
  session(): Promise<T.CloudSession | null>;
  /** The same as this device knows it, without asking. */
  known(): T.CloudSession;
  /** The ways to sign in that this server offers. */
  methods(): Promise<T.SignInMethods>;
  signOut(): Promise<void>;
  /** Connects a Google or Microsoft mailbox, on a page of the provider's (as `Api.addOAuthAccount`). */
  connect: Api['addOAuthAccount'];
  /** How that went when this very tab was at the provider's page and the app starts again: told once, else null. */
  returned(): T.ReturnedMailbox | null;
  /** Whether the server answers right now; what shows meanwhile comes from this device. */
  online(): boolean;
  onOnline(cb: (online: boolean) => void): () => void;
  /** Changes made without the server that wait for it. */
  waiting(): number;
  onWaiting(cb: (count: number) => void): () => void;

  rename(name: string): Promise<void>;
  /** Deletes the Envelope account with everything kept for it, once `confirm` is typed. Mail stays with its providers. */
  removeAccount(confirm: string): Promise<void>;

  /** The invitations one has made, for whoever may invite others: first those that wait. */
  invites(): Promise<T.CloudInvite[]>;
  /** A new one. Its link is told this once. */
  invite(): Promise<{ invite: T.CloudInvite; link: string }>;
  /** Its link lets nobody in any more. */
  takeBack(id: string): Promise<void>;

  devices(): Promise<T.CloudDevice[]>;
  signOutDevice(id: string): Promise<void>;

  passkeys(): Promise<T.Passkey[]>;
  /** Whether a passkey can be made here. */
  canAddPasskey(): boolean;
  addPasskey(name: string): Promise<T.Passkey>;
  renamePasskey(id: string, name: string): Promise<void>;
  removePasskey(id: string): Promise<void>;
  /** A new recovery code (the earlier one stops working), to be written down. */
  newRecoveryCode(): Promise<string>;
  /** Google and Microsoft accounts that sign in to this Envelope account. */
  signIns(): Promise<T.CloudIdentity[]>;
  addSignIn(provider: T.OAuthProvider, signal?: AbortSignal): Promise<void>;
  removeSignIn(id: string): Promise<void>;

  /**
   * Only where the app itself may not: shows these settings in the person's browser, where they sign in
   * once more for what outlives a session (ways to sign in, the recovery code, tokens, deleting the account).
   */
  inBrowser?: (page: 'account' | 'agents') => Promise<void>;

  /** Where agents connect (`https://…/mcp`). */
  agentsUrl(): string;
  agents(): Promise<T.Agent[]>;
  removeAgent(id: string): Promise<void>;
  /** What agents did in the mailbox, newest first; of one of them, or of all. */
  agentLog(agent: string | null, limit: number): Promise<T.AgentEntry[]>;
  /** A token for an agent that cannot sign in by itself; it is shown this once. */
  createToken(input: T.NewAgentToken): Promise<{ agent: T.Agent; token: string }>;

  push: {
    /** Whether this browser can show notifications, and whether it does. */
    state(): Promise<'unsupported' | 'shared' | 'denied' | 'off' | 'on'>;
    enable(): Promise<void>;
    disable(): Promise<void>;
  };
}

const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

async function load(): Promise<Api> {
  if (__TARGET__ === 'web') {
    const m = await import('./web');
    return m.createWebApi();
  }
  if (inTauri && __SHELL__) {
    const m = await import('./tauri');
    return m.createTauriApi(__TARGET__ === 'phone' ? (await import('./phone')).phoneApi : undefined);
  }
  const m = await import('./mock');
  return m.createMockApi();
}

export const apiPromise: Promise<Api> = load();

/** Resolved backend; set once `apiPromise` settles (before the app mounts). */
export let api: Api;
apiPromise.then((a) => (api = a));
