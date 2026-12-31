// Types shared with the Rust engine (see crates/envelope-core/src/model.rs).

export type AccountKind = 'imap' | 'gmail' | 'microsoft' | 'exchange';
export type Security = 'tls' | 'startTls' | 'none';
export type AuthMethod = 'password' | 'oAuthGoogle' | 'oAuthMicrosoft';

export interface ServerConfig {
  host: string;
  port: number;
  security: Security;
  username: string;
}

export interface AccountConfig {
  auth: AuthMethod;
  imap: ServerConfig | null;
  smtp: ServerConfig | null;
  caldavUrl: string | null;
  carddavUrl: string | null;
  /** The user name at both, when they have a sign-in of their own; else it is the one of the mail. */
  davUsername?: string | null;
  acceptInvalidCerts: boolean;
  saveSentCopy: boolean | null;
  /** Days of mail whose bodies are downloaded ahead: a year when null, all with 0. */
  bodySyncDays: number | null;
  /** Which new mail notifies (all when missing). */
  notify?: NotifyMode;
  /** Exchange Web Services settings (Exchange accounts only). */
  exchange?: ExchangeConfig | null;
  /** Of a mailbox at Microsoft 365 that is shared with the person: the account that opens it. */
  sharedThrough?: number;
}

/** Which new mail of an account notifies: all of it, conversations with people (no newsletters or automatic notifications), or none. */
export type NotifyMode = 'all' | 'people' | 'vips' | 'none';

/** How an Exchange account signs in: NTLM with a Basic fallback, or one of them. */
export type ExchangeAuth = 'auto' | 'ntlm' | 'basic';

export interface ExchangeConfig {
  ewsUrl: string;
  /** Login name (`DOMAIN\user` or a UPN); empty means the e-mail address. */
  username: string;
  auth: ExchangeAuth;
  version: string | null;
}

/** Input for adding an on-premises Exchange account. */
export interface NewExchangeAccount {
  email: string;
  name: string;
  password: string;
  /** EWS URL or server name; found automatically when empty. */
  ewsUrl?: string | null;
  /** `DOMAIN\user` or a UPN, when it is not the e-mail address. */
  username?: string | null;
  acceptInvalidCerts?: boolean;
  auth?: ExchangeAuth;
}

export type SyncState =
  | { state: 'idle' }
  | { state: 'connecting' }
  /** `fetched` of `total` messages are here, while part of the account's history is still to come. */
  | { state: 'syncing'; folder: string | null; progress: number | null; fetched?: number; total?: number }
  /** `failures`: attempts in a row that failed. */
  | { state: 'offline'; message?: string; failures?: number }
  | { state: 'authError'; message: string }
  | { state: 'error'; message: string; failures?: number };

export interface Account {
  id: number;
  kind: AccountKind;
  provider: string;
  email: string;
  name: string;
  label: string | null;
  color: string;
  sortOrder: number;
  enabled: boolean;
  config: AccountConfig;
  sync: SyncState;
  hasCalendar: boolean;
  hasContacts: boolean;
  /** Where its calendars and contacts are, when they want a sign-in of their own that nobody has given yet. */
  davSignIn?: string;
  /** Their server refuses the sign-in. */
  davRefused?: boolean;
  /** Whether Microsoft leaves an alias as the sender, or puts the main address there; missing before that was seen. */
  keepsAliases?: boolean;
}

/** A mailbox at Microsoft 365 that is shared with the person, to be added. */
export interface SharedMailbox {
  email: string;
  /** The name people see when mail comes from it. */
  name: string;
}

export interface Identity {
  id: number;
  accountId: number;
  name: string;
  email: string;
  replyTo: string | null;
  signature: string | null;
  isDefault: boolean;
}

export type FolderRole = 'inbox' | 'sent' | 'drafts' | 'trash' | 'junk' | 'archive' | 'all' | 'starred' | 'important';

export interface Folder {
  id: number;
  accountId: number;
  name: string;
  path: string;
  parentId: number | null;
  role: FolderRole | null;
  kind: 'folder' | 'label';
  unreadCount: number;
  totalCount: number;
  color: string | null;
  hidden: boolean;
  selectable: boolean;
  sortOrder: number;
  /** Separator of nested IMAP folder names (`/`, `.`), which names cannot contain. */
  delimiter?: string | null;
}

export interface Address {
  name?: string | null;
  email: string;
}

export interface Flags {
  seen: boolean;
  flagged: boolean;
  answered: boolean;
  draft: boolean;
  forwarded: boolean;
}

export interface ThreadSummary {
  /** Negative for a draft that is only on this computer (see `localDraftId`). */
  id: number;
  accountId: number;
  subject: string;
  snippet: string;
  lastDate: number;
  messageCount: number;
  unreadCount: number;
  flagged: boolean;
  hasAttachments: boolean;
  draftCount: number;
  participants: Address[];
  lastSender: Address | null;
  folderIds: number[];
  category: string | null;
  isInvite: boolean;
  /** Later replies skip the inbox and do not notify. */
  muted: boolean;
  snoozedUntil: number | null;
  /** In a list of messages one by one: the row is the message `id`, and this its conversation. */
  threadId?: number | null;
  /** A sender marked a message of it as important (high importance). */
  important?: boolean;
  /** Whom the user's newest message in it went to, the first few of them. */
  to?: Address[];
  /** Interface only: the row is a draft that is only on this computer. */
  localDraftId?: number;
}

/** Where the words of a search stand in what it found. */
export interface Passage {
  /** The conversation, or the message in a list of messages one by one. */
  id: number;
  text: string;
}

export interface ThreadPage {
  total: number;
  offset: number;
  items: ThreadSummary[];
}

export type Mailbox =
  | { kind: 'unified'; role: FolderRole }
  | { kind: 'folder'; id: number }
  | { kind: 'starred' }
  /** Conversations with mail from a VIP. */
  | { kind: 'vip' }
  | { kind: 'snoozed' }
  /** Sent conversations with a follow-up reminder that came due without a reply. */
  | { kind: 'followUp' }
  | { kind: 'everything' };

export interface ListFilter {
  unread?: boolean;
  starred?: boolean;
  attachments?: boolean;
  category?: string | null;
}

/** The order of a list: by sender is by whom a conversation is with, newest first for each. */
export type SortOrder = 'newest' | 'oldest' | 'sender';

export interface ThreadQuery {
  mailbox: Mailbox;
  search?: string | null;
  filter?: ListFilter;
  sort?: SortOrder;
  /** Messages one by one instead of conversations. */
  messages?: boolean;
  offset: number;
  limit: number;
}

export interface AttachmentInfo {
  id: number;
  filename: string;
  mimeType: string;
  size: number;
  contentId: string | null;
  inline: boolean;
}

export interface UnsubscribeInfo {
  url: string | null;
  mailto: string | null;
  oneClick: boolean;
}

export interface MessageBody {
  html: string | null;
  text: string | null;
}

export interface MessageView {
  id: number;
  threadId: number;
  accountId: number;
  folderIds: number[];
  messageId: string | null;
  inReplyTo: string | null;
  references: string[];
  subject: string;
  from: Address | null;
  to: Address[];
  cc: Address[];
  bcc: Address[];
  replyTo: Address[];
  date: number;
  flags: Flags;
  snippet: string;
  size: number;
  hasAttachments: boolean;
  attachments: AttachmentInfo[];
  body: MessageBody | null;
  /** There is no `body`, and there will be none: it is more than Envelope Cloud takes in at once. */
  tooLarge?: boolean;
  unsubscribe: UnsubscribeInfo | null;
  calendarMethod: string | null;
  isAuto: boolean;
  /** OpenPGP or S/MIME content, opened with `api.crypto.open`. */
  crypto?: CryptoKind | null;
  /** How important the sender marked it: 1 high, -1 low, 0 normal. */
  importance?: number;
}

export interface ThreadDetail {
  thread: ThreadSummary;
  messages: MessageView[];
  /** One message opened from a list of messages one by one (`thread` is its row): its conversation. */
  conversation?: ThreadSummary | null;
}

export type MoveTarget =
  | { kind: 'inbox' }
  | { kind: 'archive' }
  | { kind: 'trash' }
  | { kind: 'junk' }
  | { kind: 'folder'; id: number };

export interface FlagChange {
  seen?: boolean | null;
  flagged?: boolean | null;
}

export interface UndoToken {
  accountOps: [number, number][];
  locations: [number, [number, number | null][]][];
  flags: [number, number][];
  snoozed: [number, number | null][];
}

/** A window of its own: a conversation, or a message being written. */
export type WindowKind = 'thread' | 'compose';

/** What the button of a toast does, as data that one window can hand to another. */
export type ToastStep =
  /** Undo moves (archive, delete, move, spam). */
  | { kind: 'moves'; tokens: UndoToken[] }
  /** Undo snoozing conversations. */
  | { kind: 'snooze'; threadIds: number[] }
  /** Undo muting conversations (and archiving them from the inbox). */
  | { kind: 'mute'; threadIds: number[]; tokens: UndoToken[] }
  /** Undo sending: the message comes back to be written on (under its conversation, if that is open). */
  | { kind: 'send'; outboxId: number; data: DraftInput; threadId?: number | null }
  /** Undo discarding a draft. */
  | { kind: 'discard'; data: DraftInput; threadId?: number | null }
  /** Open a draft that was saved. */
  | { kind: 'open'; draftId: number };

/** A toast for something done in a window of its own that closed with it, for the main window to show. */
export interface HandOver {
  message: string;
  step: ToastStep;
  /** Milliseconds it shows. */
  duration?: number;
}

/** What "Mark all as read" changed. */
/** A conversation of a list, with its account. */
export interface ThreadRef {
  id: number;
  accountId: number;
}

export interface MarkedRead {
  /** Conversations marked read (messages, in a list of messages one by one). */
  threads: number;
  /** Messages that were unread: marking them unread again undoes it. */
  messageIds: number[];
}

/** A change to the follow-up reminders of conversations. */
export type FollowUpChange = { kind: 'done' } | { kind: 'remindAt'; at: number } | { kind: 'due' };

/** The conversations a rule matches in mail already here, newest first. */
export interface RuleMatches {
  total: number;
  threadIds: number[];
}

/** What running a rule on existing mail changed (opaque, handed back to undo it). */
export interface RuleUndo {
  moves: UndoToken[];
  read: number[];
  starred: number[];
  labeled: [number, number[]][];
}

export interface DraftAttachment {
  filename: string;
  mimeType: string;
  size: number;
  path?: string | null;
  attachmentId?: number | null;
  /** A whole message, attached as `message/rfc822` (forwarded as an attachment). */
  messageId?: number | null;
  contentId?: string | null;
  inline?: boolean;
}

export interface DraftInput {
  accountId: number;
  identityId?: number | null;
  from?: Address | null;
  to: Address[];
  cc: Address[];
  bcc: Address[];
  subject: string;
  html: string;
  text?: string | null;
  attachments: DraftAttachment[];
  replyToMessageId?: number | null;
  mode?: 'new' | 'reply' | 'replyAll' | 'forward' | null;
  requestReadReceipt?: boolean;
  /** Remind me if nobody replies within this many days. */
  followUpDays?: number | null;
  /** Encrypt (to every recipient and the sender). */
  encrypt?: boolean | null;
  /** Sign with the sender's key or certificate. */
  sign?: boolean | null;
  /** S/MIME rather than OpenPGP; unset: the default for the sender and the conversation. */
  smime?: boolean | null;
  /** How important it is marked: 1 high, -1 low, 0 normal. */
  importance?: number;
  /** The device that wrote it last; none: an agent, or another mail app. */
  writer?: string | null;
  /** Only when saving: the `updatedAt` of the draft it was written from. What somebody else wrote since then stays, and this becomes a draft of its own. */
  seen?: number | null;
}

export interface Draft {
  id: number;
  data: DraftInput;
  updatedAt: number;
  /** The synced message that is this draft's copy on the server. */
  serverMessageId: number | null;
  /** Only on this computer: never stored on the server, or changed here since and its server copy is gone. */
  localOnly: boolean;
}

/** The header above quoted mail in replies and forwards, in the interface language. */
export interface QuoteText {
  /** "On {date}, {sender} wrote:" */
  wrote?: string | null;
  /** "---------- Forwarded message ---------" */
  forwarded?: string | null;
  /** Field names of a forwarded message's header ("From:"). */
  from?: string | null;
  date?: string | null;
  subject?: string | null;
  to?: string | null;
  /** The original's date and time, as the interface writes them. */
  when?: string | null;
}

export interface OutboxItem {
  id: number;
  accountId: number;
  subject: string;
  to: Address[];
  sendAt: number;
  /** `checking`, `unsure`: it may have been sent. Envelope looks for it in Sent, then leaves it to the person. */
  state: 'queued' | 'sending' | 'failed' | 'sent' | 'checking' | 'unsure';
  error: string | null;
  /** The draft it was written as: it can be read while it waits. */
  draftId?: number | null;
}

// ----- Contacts ----------------------------------------------------------------

export interface ContactBook {
  id: number;
  accountId: number | null;
  /** `carddav`, `google`, `graph`, `ews` or `local`. */
  kind: string;
  name: string;
  readOnly: boolean;
}

export interface LabeledValue {
  value: string;
  /** `home`, `work`, `mobile`, `other`, or free text. */
  label: string | null;
}

export interface Contact {
  id: number;
  bookId: number;
  name: string;
  givenName: string | null;
  familyName: string | null;
  emails: LabeledValue[];
  phones: LabeledValue[];
  addresses: LabeledValue[];
  urls: string[];
  organization: string | null;
  title: string | null;
  /** `YYYY-MM-DD`, or `--MM-DD` when the year is unknown. */
  birthday: string | null;
  notes: string | null;
  /** A `data:` URL. */
  photo: string | null;
}

export type ContactInput = Omit<Contact, 'id'> & { id: number | null };

export interface ContactSummary {
  id: number;
  bookId: number;
  name: string;
  email: string | null;
  organization: string | null;
  photo: string | null;
}

export interface ContactPage {
  total: number;
  items: ContactSummary[];
}

/** A person's birthday, from the address books. */
export interface Birthday {
  contactId: number;
  name: string;
  /** `YYYY-MM-DD`, or `--MM-DD` when the year is not known. */
  date: string;
}

/** A sender of newsletters or other list mail. */
export interface Subscription {
  /** In lowercase. */
  email: string;
  name: string | null;
  /** Conversations with their mail, outside Trash and Spam. */
  conversations: number;
  /** Of those, the ones where their mail is unread. */
  unread: number;
  /** Of those, the ones in an inbox. */
  inInbox: number;
  lastDate: number;
  /** Their newest message that says how to unsubscribe. */
  unsubscribeMessageId: number | null;
  /** Unsubscribing takes one request instead of a web page. */
  oneClick: boolean;
}

/** A contact group (a list) of an address book. */
export interface ContactGroup {
  id: number;
  bookId: number;
  name: string;
  /** Can't be renamed, deleted or changed here: a read-only address book, or Exchange's lists. */
  readOnly: boolean;
  /** By name. Members that aren't in the address book aren't listed (they stay in the group). */
  members: GroupMember[];
}

/** One of a group's people: a contact of its address book, or an address alone. */
export interface GroupMember {
  contactId: number | null;
  /** The contact's name; for an address alone, the address unless the server named it. */
  name: string;
  /** Primary e-mail address. */
  email: string | null;
  organization: string | null;
  photo: string | null;
}

/** A group offered in the composer's address fields. */
export interface GroupSuggestion {
  id: number;
  name: string;
  /** How many people are in it. */
  count: number;
  /** Its members' primary addresses, once each (members without one are left out). */
  addresses: Address[];
}

/** A sender whose mail matters most. */
export interface Vip {
  /** In lowercase. */
  email: string;
  name: string | null;
}

export interface ContactSuggestion {
  name: string | null;
  email: string;
  score: number;
}

// ----- Tasks -------------------------------------------------------------------

export type TaskListKind = 'local' | 'caldav' | 'google' | 'graph' | 'ews';

export interface TaskList {
  id: number;
  accountId: number | null;
  kind: TaskListKind;
  name: string;
  /** `#rrggbb`. */
  color: string;
  readOnly: boolean;
  /** Where new tasks for this account go. */
  isDefault: boolean;
  /** Tasks not completed yet (subtasks included). */
  openCount: number;
  /** Completed top-level tasks: what `clearCompleted` deletes (with their subtasks). */
  completedCount: number;
  /**
   * What the service stores: a time of day on due dates (elsewhere a time stays in Envelope),
   * importance, subtasks.
   */
  dueTimes: boolean;
  importance: boolean;
  subtasks: boolean;
  /** Tasks can be reordered (Microsoft To Do and Exchange keep their own order). */
  reorder: boolean;
}

/** The message a task was made from. */
export interface TaskSource {
  /** `Message-ID` header, without angle brackets. */
  messageId: string;
  /** The conversation, when the message is still in the database. */
  threadId: number | null;
  accountId: number | null;
  subject: string;
  /** Sender's name or address. */
  from: string | null;
}

export interface Task {
  id: number;
  listId: number;
  parentId: number | null;
  title: string;
  notes: string;
  /** The day the task is due (`YYYY-MM-DD`, local). */
  dueDate: string | null;
  /** When it is due, if at a time of day (ms since epoch); `dueDate` is then that local day. */
  dueAt: number | null;
  /** How long it takes from then on, in minutes. */
  minutes: number | null;
  /** Its time is in Google's calendar too, and moves there with it. */
  inCalendar: boolean;
  /** Where Google shows it. */
  url: string | null;
  /** When it was completed (ms); null while open. */
  completedAt: number | null;
  important: boolean;
  /** Repeats (kept from the server); completing it moves it to its next due date. */
  repeats: boolean;
  source: TaskSource | null;
  /** Subtasks: how many, how many done (0 for subtasks themselves). */
  subtaskCount: number;
  subtasksDone: number;
  createdAt: number;
  updatedAt: number;
  /** Changed here and not on the server yet. */
  pending: boolean;
  /** Why saving it on the server failed last time. */
  error: string | null;
}

export type TaskView = { list: number } | 'today' | 'upcoming' | 'important' | 'all';

/** For `task_update` a field left out keeps its value and `null` clears it; `title` and `listId` are always needed. */
export interface TaskInput {
  listId: number;
  parentId?: number | null;
  title: string;
  notes?: string;
  dueDate?: string | null;
  dueAt?: number | null;
  /** Goes with the time: without one a task takes none up. */
  minutes?: number | null;
  important?: boolean;
  /** Database id of a message to link the task to (only when creating). */
  fromMessage?: number | null;
}

export interface Discovery {
  email: string;
  provider: string;
  providerName: string;
  kind: AccountKind;
  auth: AuthMethod;
  imap: ServerConfig | null;
  smtp: ServerConfig | null;
  caldavUrl: string | null;
  carddavUrl: string | null;
  /** Where its calendars and contacts are, when they want a sign-in of their own. */
  davSignIn?: string;
  passwordHint: string | null;
  passwordHelpUrl: string | null;
}

/** An account set up in another mail program on this computer. */
export interface FoundAccount {
  /** "Thunderbird", "Evolution", "Geary" or "GNOME Online Accounts". */
  source: string;
  email: string;
  name: string;
  /** How it is added: IMAP with a password, Google or Microsoft sign-in, or Exchange. */
  kind: 'imap' | 'google' | 'microsoft' | 'exchange';
  imap: ServerConfig | null;
  smtp: ServerConfig | null;
  ewsUrl: string | null;
}

export interface NewAccount {
  email: string;
  name: string;
  provider: string;
  password: string;
  /** Goes with `config.davUsername`. */
  davPassword?: string;
  config: AccountConfig;
}

export interface AccountPatch {
  name?: string;
  label?: string;
  color?: string;
  enabled?: boolean;
  config?: AccountConfig;
  password?: string;
  /** Goes with `config.davUsername`. */
  davPassword?: string;
}

export interface FileInfo {
  path: string;
  filename: string;
  mimeType: string;
  size: number;
}

/** What another app shares: a `mailto:` link with all that it says, and files by their paths. */
export interface Shared {
  letter: string;
  files: string[];
  /** How many files the other app did not let Envelope read. */
  missed: number;
}

export type OAuthProvider = 'google' | 'microsoft';

/** A version of Envelope newer than the one running. */
export interface Release {
  version: string;
  /** Its page, with the notes and the download. */
  url: string;
  /** Envelope can put it in the place of this one by itself (an AppImage in a folder it may write to). */
  installs: boolean;
  /** It is there, and runs from the next start on. */
  installed: boolean;
  /** It is on its way. */
  fetching: boolean;
  /** It was here, and did not run on this computer: the one before is back. */
  refused: boolean;
}

export interface AppInfo {
  version: string;
  /** Whether the server connects mailboxes of Google and Microsoft by their own sign-in. */
  googleConfigured: boolean;
  microsoftConfigured: boolean;
  /** A tray icon can be shown (Linux needs an AppIndicator library). */
  trayAvailable?: boolean;
  /** Envelope can put newer versions in its place by itself. */
  updatesItself?: boolean;
}

export type EngineEvent =
  | { type: 'accountsChanged' }
  | { type: 'foldersChanged'; accountId: number }
  | { type: 'mailChanged'; accountId: number; folderIds: number[]; threadIds: number[] }
  | { type: 'syncStatus'; accountId: number; sync: SyncState }
  | { type: 'newMail'; accountId: number; threads: ThreadSummary[] }
  /** Messages are being imported into a folder: how many so far. */
  | { type: 'importProgress'; folderId: number; done: number }
  | { type: 'exportProgress'; folderId: number; done: number; total: number }
  | { type: 'calendarChanged'; calendarIds: number[] }
  | { type: 'contactsChanged'; bookIds: number[] }
  /** Tasks or lists changed; an empty `listIds` means the lists themselves changed. */
  | { type: 'tasksChanged'; listIds: number[] }
  /** A task due at a time of day came due (the desktop shell shows the notification). */
  | { type: 'taskDue'; taskId: number; title: string; dueAt: number }
  | { type: 'followUpDue'; threadId: number; subject: string }
  | { type: 'outboxChanged' }
  /** A draft was written, by the device `writer`. */
  | { type: 'draftChanged'; draftId: number; writer: string | null }
  /** Not sent: for good, or (`retrying`, said once) the server could not be reached and it waits in the outbox. */
  | { type: 'sendFailed'; outboxId: number; error: string; retrying: boolean }
  | { type: 'sendUnclear'; outboxId: number; subject: string }
  /** The server sent a message from another address than the one chosen: the main one for an alias. */
  | { type: 'senderReplaced'; accountId: number; wanted: string; used: string }
  | { type: 'reminder'; eventId: number; title: string; start: number; location: string | null };

export interface ApiError {
  message: string;
  /**
   * `calendarAuth`: refused is the sign-in that calendars and contacts have of their own; `notShared`: a shared mailbox that
   * the person may not open; `badPassword`: the password of a certificate file is wrong; `badPassphrase`: the passphrase of an
   * OpenPGP key.
   */
  kind: 'auth' | 'calendarAuth' | 'notShared' | 'notFound' | 'invalid' | 'network' | 'badPassword' | 'badPassphrase' | 'error';
}

// ----- AI --------------------------------------------------------------------

export interface AiSettings {
  enabled: boolean;
  provider: string;
  baseUrl: string;
  model: string;
  customInstructions: string;
  language: string | null;
}

export interface AiConfig extends AiSettings {
  hasKey: boolean;
  local: boolean;
}

export interface AiPreset {
  id: string;
  name: string;
  kind: string;
  baseUrl: string;
  requiresKey: boolean;
  keyUrl: string | null;
  defaultModel: string | null;
  local: boolean;
}

export interface AiModel {
  id: string;
  name: string;
  contextLength: number | null;
  inputPrice: number | null;
  outputPrice: number | null;
}

export type AiTask =
  | { kind: 'summarize'; threadId: number }
  | { kind: 'quickReplies'; threadId: number }
  | { kind: 'draftReply'; threadId: number; instruction: string }
  | { kind: 'compose'; instruction: string; recipients: string[] }
  | { kind: 'rewrite'; text: string; style: string }
  | { kind: 'translate'; text: string; language: string }
  | { kind: 'ask'; question: string }
  | { kind: 'searchQuery'; question: string }
  | { kind: 'extractEvents'; messageId: number };

export interface AiSource {
  index: number;
  messageId: number;
  threadId: number;
  subject: string;
  from: string;
  date: number;
}

export type AiEvent =
  | { type: 'delta'; text: string }
  | { type: 'sources'; sources: AiSource[] }
  | { type: 'done'; text: string };

export interface AiRun {
  promise: Promise<string>;
  cancel(): void;
}

// ----- Calendar ----------------------------------------------------------------

export type EventTime =
  | { kind: 'date'; date: string }
  | { kind: 'zoned'; local: string; tzid: string }
  | { kind: 'utc'; at: string }
  | { kind: 'floating'; local: string };

export type PartStat = 'needsAction' | 'accepted' | 'declined' | 'tentative' | 'delegated';
export type EventStatus = 'confirmed' | 'tentative' | 'cancelled';
export type EditScope = 'this' | 'following' | 'all';

export interface CalendarInfo {
  id: number;
  accountId: number | null;
  kind: string;
  name: string;
  color: string;
  readOnly: boolean;
  isDefault: boolean;
  visible: boolean;
}

export interface Occurrence {
  key: string;
  eventId: number;
  calendarId: number;
  uid: string;
  title: string;
  start: number;
  end: number;
  allDay: boolean;
  startDate: string | null;
  endDate: string | null;
  location: string | null;
  color: string;
  status: EventStatus;
  transparent: boolean;
  isRecurring: boolean;
  recurrenceId: EventTime | null;
  myStatus: PartStat | null;
  hasAttendees: boolean;
  /** Somebody else has planned it and invited the user: only they can change when and where it is. */
  invited?: boolean;
  /** The others who are invited, the first few of them. */
  guests?: { email: string; name: string | null; partstat: PartStat }[];
  conferenceUrl: string | null;
  readOnly: boolean;
  /** The task whose time this is: the calendar shows that task instead. */
  taskId?: number | null;
}

export interface CalAttendee {
  email: string;
  name: string | null;
  partstat: PartStat;
  role: 'chair' | 'required' | 'optional' | 'nonParticipant';
  rsvp: boolean;
}

export interface CalEvent {
  uid: string;
  recurrenceId: EventTime | null;
  summary: string;
  description: string | null;
  descriptionHtml: string | null;
  location: string | null;
  url: string | null;
  start: EventTime;
  end: EventTime;
  rrule: string | null;
  status: EventStatus;
  transparency: 'opaque' | 'transparent';
  organizer: { email: string; name: string | null } | null;
  attendees: CalAttendee[];
  alarms: { action: string; minutesBefore: number; description: string | null }[];
  color: string | null;
  conferenceUrl: string | null;
}

export interface EventDetail {
  occurrence: Occurrence;
  event: CalEvent;
  calendar: CalendarInfo;
  organizerIsMe: boolean;
  myEmail: string | null;
  /** The IANA zone the event is planned in; null for all-day and floating events and bare UTC times. */
  timezone: string | null;
}

export interface EventInput {
  calendarId: number;
  summary: string;
  description?: string | null;
  location?: string | null;
  allDay: boolean;
  start: number;
  end: number;
  startDate?: string | null;
  endDate?: string | null;
  timezone?: string | null;
  rrule?: string | null;
  attendees: Address[];
  alarms: number[];
  color?: string | null;
  transparent?: boolean;
  addConference?: boolean;
}

/** An event found in a message by the AI (`extractEvents`). */
export interface ExtractedEvent {
  title: string;
  /** `YYYY-MM-DD` for all-day events, otherwise an ISO date-time (with offset, or local). */
  start: string;
  /** For all-day events, the last day (inclusive). */
  end: string | null;
  all_day: boolean;
  location: string | null;
  description: string | null;
  confidence: number;
}

/** A busy period (unix ms). */
export interface Busy {
  start: number;
  end: number;
  /** Not yet answered or tentatively accepted. */
  tentative: boolean;
}

/** One person's availability; `busy` is null when their calendar cannot be seen. */
export interface Availability {
  email: string;
  busy: Busy[] | null;
}

/** Who gets an automatic reply. */
export type AutoReplyAudience = 'everyone' | 'contacts' | 'organization';

/** An account's automatic reply ("out of office"). */
export interface AutoReply {
  enabled: boolean;
  /** First and last day (inclusive), `YYYY-MM-DD`; both or neither. */
  start: string | null;
  end: string | null;
  subject: string;
  /** Plain text. */
  message: string;
  audience: AutoReplyAudience;
}

export interface AutoReplyInfo {
  reply: AutoReply;
  /** The audiences the account offers. */
  audiences: AutoReplyAudience[];
  /** The reply can have its own subject. */
  subject: boolean;
}

/** A saved message (.eml) opened from a file. Inline pictures are `data:` URLs. */
export interface FileMessage {
  path: string;
  subject: string;
  from: Address | null;
  to: Address[];
  cc: Address[];
  replyTo: Address[];
  date: number;
  html: string | null;
  text: string | null;
  attachments: { partId: string; filename: string; mimeType: string; size: number }[];
  /** The message was encrypted and is shown decrypted. */
  encrypted: boolean;
}

export interface FileEvent {
  uid: string;
  summary: string;
  start: number;
  end: number;
  allDay: boolean;
  location: string | null;
  recurring: boolean;
  /** Already on one of the user's calendars. */
  exists: boolean;
}

export interface FileContact {
  /** Position in the file, for choosing which to add. */
  index: number;
  name: string;
  email: string | null;
  organization: string | null;
  /** Someone with this address is already in an address book. */
  exists: boolean;
}

/** What a file opened with Envelope contains. */
export type OpenedFile =
  | ({ kind: 'message' } & FileMessage)
  | { kind: 'calendar'; path: string; name: string | null; events: FileEvent[] }
  | { kind: 'contacts'; path: string; contacts: FileContact[] };

/** What importing messages into a folder did. */
export interface MessagesImported {
  added: number;
  /** Already in the account (same Message-ID). */
  skipped: number;
  /** Refused by the server. */
  refused: number;
}

export interface MessagesExported {
  written: number;
  /** The server could not give them: deleted meanwhile, not uploaded yet, or unreadable. */
  skipped: number;
  /** Stopped before the end: no file was written. */
  cancelled: boolean;
}

export interface ImportResult {
  added: number;
  /** Events that were already on a calendar. */
  skipped: number;
}

export interface InviteInfo {
  method: string;
  uid: string;
  summary: string;
  start: number;
  end: number;
  allDay: boolean;
  location: string | null;
  description: string | null;
  organizer: Address | null;
  attendees: Address[];
  myStatus: PartStat | null;
  eventId: number | null;
  conferenceUrl: string | null;
  recurring: boolean;
  /** Whether a new time can be proposed: for a single event or one occurrence someone else organizes and takes proposals for, through a server that can send them. */
  canPropose: boolean;
}

/** Where a proposed new time stands: it can be answered; the event is at that time now; it changed since; it is no longer on the calendar; or the user can't move it. */
export type ProposalState = 'open' | 'current' | 'outdated' | 'gone' | 'readOnly';

/** A new time an attendee proposed for an event the user organizes (an iTIP COUNTER), against the event as it stands. */
export interface ProposalInfo {
  uid: string;
  summary: string;
  /** Who proposes. */
  attendee: Address;
  /** Their answer, sent with the proposal. */
  status: PartStat | null;
  start: number;
  end: number;
  allDay: boolean;
  /** The event's time now, while it is on the calendar. */
  currentStart: number | null;
  currentEnd: number | null;
  comment: string | null;
  eventId: number | null;
  state: ProposalState;
}

// ----- OpenPGP and S/MIME -----------------------------------------------------

/** OpenPGP content, or S/MIME (`smime-opaque`: signed data with the content inside the signature). */
export type CryptoKind = 'encrypted' | 'signed' | 'inline-encrypted' | 'inline-signed' | 'smime-encrypted' | 'smime-signed' | 'smime-opaque';

/** Where a key came from. */
export type KeySource = 'own' | 'autocrypt' | 'gossip' | 'wkd' | 'keyserver' | 'manual';

export interface CryptoSettings {
  /** Encrypt automatically when every recipient has a key. */
  encryptWhenPossible: boolean;
  signByDefault: boolean;
  /** Send the public key with every message (Autocrypt). */
  sendAutocrypt: boolean;
  /** Replace the subject of encrypted messages with "...". */
  protectSubject: boolean;
  /** Keep decrypted copies on this device (search, previews). */
  keepDecrypted: boolean;
  /** Look up missing keys in the recipient's domain while composing. */
  wkdLookup: boolean;
}

export interface KeyInfo {
  /** Upper-case hex. */
  fingerprint: string;
  userIds: string[];
  emails: string[];
  algorithm: string;
  createdAt: number;
  expiresAt: number | null;
  revoked: boolean;
  expired: boolean;
  canEncrypt: boolean;
  canSign: boolean;
  /** One of the user's own keys (the secret key is in the keyring). */
  secret: boolean;
  /** The secret key is protected by a passphrase. */
  protected: boolean;
  source: KeySource;
  /** The user compared the fingerprint with its owner. */
  verified: boolean;
  addedAt: number;
  updatedAt: number;
}

/** An address the user sends from, and its key. */
export interface OwnKey {
  email: string;
  name: string;
  identityIds: number[];
  key: KeyInfo | null;
  /** No passphrase needed right now. */
  unlocked: boolean;
}

export interface RecipientKey {
  email: string;
  key: KeyInfo | null;
  /** The recipient asked for encrypted mail (Autocrypt). */
  preferEncrypt: boolean;
}

/** Where an S/MIME certificate came from: the user's own, the signed mail of its owner, or imported. */
export type CertificateSource = 'own' | 'message' | 'manual';

/** An S/MIME certificate. */
export interface CertificateInfo {
  /** SHA-256, upper-case hex. */
  fingerprint: string;
  /** The owner's name (common name, organization or address). */
  name: string;
  subject: string;
  emails: string[];
  /** The issuing authority's name, and written out. */
  issuer: string;
  issuerSubject: string;
  /** Hex, colon separated. */
  serial: string;
  algorithm: string;
  notBefore: number;
  notAfter: number;
  expired: boolean;
  notYetValid: boolean;
  canSign: boolean;
  canEncrypt: boolean;
  /** One of the user's own: the private key is in the keyring. */
  secret: boolean;
  source: CertificateSource;
  addedAt: number;
  updatedAt: number;
}

export interface RecipientCertificate {
  email: string;
  certificate: CertificateInfo | null;
}

/** What S/MIME can do for a message being written. */
export interface SmimeCompose {
  /** The sender's certificate. */
  own: CertificateInfo | null;
  recipients: RecipientCertificate[];
  missing: string[];
  canEncrypt: boolean;
  canSign: boolean;
}

/** What the composer can do for a message. */
export interface ComposeCrypto {
  from: string;
  ownKey: KeyInfo | null;
  ownLocked: boolean;
  recipients: RecipientKey[];
  missing: string[];
  canEncrypt: boolean;
  canSign: boolean;
  /** Every recipient asked for encryption. */
  mutual: boolean;
  settings: CryptoSettings;
  smime: SmimeCompose;
  /** The standard used unless the message chooses. */
  standard: 'openpgp' | 'smime';
}

/** The first S/MIME check that failed, or `verified` when all passed. */
export type SmimeVerdict = 'verified' | 'bad' | 'noCertificate' | 'unsupported' | 'expired' | 'notYetValid' | 'notForEmail' | 'untrusted' | 'mismatch';

/** An S/MIME signature, check by check. */
export interface SmimeSignature {
  verdict: SmimeVerdict;
  /** For `bad`: the `content` changed, or the `signature` does not fit; for `untrusted`: `unknownIssuer`, `issuerExpired` or `invalid`. */
  reason: string | null;
  /** Technical detail, in English. */
  detail: string | null;
  certificate: CertificateInfo | null;
  /** The authorities from the issuer up to the trusted root. */
  chain: string[];
  algorithm: string;
}

export interface SignatureView {
  status: 'good' | 'bad' | 'unknownKey';
  signer: KeyInfo | null;
  /** Fingerprint or key id named in the signature. */
  issuer: string | null;
  created: number | null;
  /** The signing key carries the sender's address. */
  senderMatches: boolean;
  /** An S/MIME signature. */
  smime?: SmimeSignature | null;
}

/** An encrypted or signed message, opened. */
export interface OpenedMessage {
  messageId: number;
  kind: CryptoKind;
  encrypted: boolean;
  status: 'ok' | 'locked' | 'noKey' | 'error';
  /** What went wrong; with `locked`, set only when the passphrase Envelope remembered no longer unlocks the key. */
  error: string | null;
  /** The key whose passphrase is needed. */
  lockedKey: KeyInfo | null;
  /** Decrypted content (null: the stored body is the content). */
  body: MessageBody | null;
  attachments: AttachmentInfo[];
  /** The real subject (protected headers). */
  subject: string | null;
  signatures: SignatureView[];
  /** The signature covers only part of the message. */
  partiallySigned: boolean;
  /** The message has unencrypted parts besides the encrypted one. */
  partiallyEncrypted: boolean;
}

// ----- Envelope Cloud (docs/CLOUD.md) -------------------------------------------

/** Who is signed in to Envelope. */
export interface CloudSession {
  /** `mayInvite`: they can let others in, one by one (`CloudApi.invite`). */
  user: { id: string; name: string; email: string | null; createdAt: number; mayInvite?: boolean };
  /** This browser or app in the list of devices. */
  device: string;
  /** Providers whose mailboxes can be connected by signing in (else with an app password). */
  connect: { google: boolean; microsoft: boolean };
  /** Whether the account can be reached without this device's passkey: another passkey, a provider or a recovery code. */
  recoverable: boolean;
  /** When the recovery code was made; null without one. */
  recoveryCodeAt?: number | null;
  version: string;
}

export interface SignInMethods {
  passkey: boolean;
  google: boolean;
  microsoft: boolean;
  signUps: 'open' | 'invite' | 'closed';
}

/** A link that lets one person make an account. */
export interface CloudInvite {
  id: string;
  createdAt: number;
  expiresAt: number;
  /** Who has come with it, by the name they go by now. */
  joined: { name: string; at: number } | null;
}

/** A browser or an app that is signed in. */
export interface CloudDevice {
  id: string;
  name: string;
  kind: 'browser' | 'app';
  current: boolean;
  createdAt: number;
  lastSeenAt: number;
}

export interface Passkey {
  id: string;
  name: string;
  createdAt: number;
  lastUsedAt: number | null;
}

/** A Google or Microsoft account that signs in to Envelope. */
export interface CloudIdentity {
  id: string;
  provider: OAuthProvider;
  email: string | null;
  createdAt: number;
}

/** How connecting a mailbox went for which the browser's tab itself was at the provider's page. */
export interface ReturnedMailbox {
  provider: OAuthProvider;
  /** Of an account that was there, signed in to anew. */
  again: boolean;
  /** It was for this shared mailbox, which the account with the address `through` opens. */
  shared?: { mailbox: SharedMailbox; through: string };
  account?: Account;
  /** Left out, too, when the person said no there. */
  error?: ApiError;
}

/** What an agent may do. Sending is never part of what is asked for by default. */
export type AgentScope =
  | 'mail.read' | 'mail.modify' | 'mail.draft' | 'mail.send'
  | 'calendar.read' | 'calendar.write'
  | 'contacts.read' | 'contacts.write'
  | 'tasks.read' | 'tasks.write';

/** An AI agent connected to the mailbox. */
export interface Agent {
  id: string;
  name: string;
  /** Its website, as it says (OAuth clients). */
  uri: string | null;
  kind: 'oauth' | 'token';
  scopes: AgentScope[];
  /** The mail accounts it may use; null for all of them. */
  accounts: number[] | null;
  createdAt: number;
  lastUsedAt: number | null;
  expiresAt: number | null;
}

export interface AgentEntry {
  /** The agent's id. */
  grant: string;
  at: number;
  tool: string;
  summary: string;
  ok: boolean;
}

export interface NewAgentToken {
  name: string;
  scopes: AgentScope[];
  accounts: number[] | null;
  expiresInDays: number | null;
}
