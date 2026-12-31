// What an engine on a server said, kept near the interface: lists and conversations show at once,
// also without a network, and are asked for again behind what shows.
//
// - An answer is `current` while events are heard and none touched it: it needs no request.
// - Any other shows at once and is asked for again. When the new one says something else, the
//   interface hears an event, as the engine would send it, and reads again.
// - Changes made here lie over the answers until answers asked for after them say the same, so an
//   answer from before a change never undoes it on the screen or brings back what was deleted.
// - Without a network simple changes wait, in their order, until the server answers again.
//
// How the server is reached, and where things are kept, is the shell's business (`CacheOptions`).

import type { Call } from './engine';
import type * as T from './types';
import { same } from '../utils/same';

/** Asks the engine; `low` for what nobody waits for. `key`: the change it is, when it may have been asked for before. */
export type Ask = <R>(command: string, args?: Record<string, unknown>, low?: boolean, key?: string) => Promise<R>;

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Args = Record<string, any>;

/** An answer kept on this device, without the answer itself. */
export interface Kept {
  key: string;
  command: string;
  args: Args;
  /** When it was asked for. */
  asked: number;
  used: number;
  size: number;
}

interface Entry extends Kept {
  value: unknown;
  /** Nothing happened since that could have changed it, as far as was heard. */
  current: boolean;
}

/** A question under way. */
interface Asking {
  args: Args;
  /** Something happened meanwhile that may not be in the answer. */
  old: boolean;
  rule: Rule;
  promise: Promise<Entry>;
}

/** A change made here. */
export interface Change {
  /** When it was made, too. */
  id: number;
  command: string;
  args: Args;
  /** What the server knows it by: sent again, it is not made twice. */
  key: string;
  /** When the server had made it; null while it has not. */
  end: number | null;
  /** It waits for the server to be there again. */
  waiting: boolean;
  /** It may have reached the server all the same. */
  unsure?: boolean;
  /** How often the server failed at it. */
  failed?: number;
  /** When a page was saving this draft and ended before it was told that it had. */
  noted?: number;
  result?: unknown;
}

/** A draft on its way to the server. */
export interface Saving {
  key: string;
  args: Args;
  at: number;
}

/** Where answers and changes are kept between visits. */
export interface Disk {
  load(): Promise<{ index: Kept[]; changes: Change[] }>;
  read(key: string): Promise<unknown>;
  write(entries: (Kept & { value: unknown })[], gone: string[]): Promise<void>;
  keep(change: Change): Promise<void>;
  forget(ids: number[]): Promise<void>;
  /** Notes at once what is being saved, for the case that the page ends; returns how to let go of it. */
  note(saving: Saving): () => void;
  /** What was noted by pages that have ended, each with how to let go of it. */
  noted(): [Saving, () => void][];
  clear(changesToo: boolean): Promise<void>;
  /** Runs alone among the windows of this device. */
  alone<R>(run: () => Promise<R>): Promise<R>;
  /** Another window of this device kept or forgot a change. */
  onChanges(cb: () => void): void;
}

export interface CacheOptions {
  ask: Ask;
  /** Null: nothing is written to this device. */
  disk: Disk | null;
  /** Tells the interface that something is not as it was, as the engine would. */
  emit(event: T.EngineEvent): void;
  /** A setting is not as the interface was told. */
  setting(key: string, value: unknown): void;
  online(): boolean;
  onOnline(cb: (online: boolean) => void): void;
  /** The session ended: resolves when the person is signed in again. */
  back(): Promise<void>;
  /** A change made without a network could not be made after all. */
  refused(change: Change, error: unknown): void;
  /** The error of something that cannot be done without a network. */
  offline(): unknown;
  /** Whether what will be looked at next is fetched before (not when data is dear). */
  ahead?(): boolean;
}

export interface Cache {
  call: Call;
  /** Events are heard from now on; `resumed`: also those since they were last. */
  connected(resumed: boolean): void;
  /** What was missed is gone. */
  reset(): void;
  lost(): void;
  /** Something happened in the engine: call before the interface hears of it. */
  touched(event: T.EngineEvent): void;
  settingChanged(key: string, value: unknown): void;
  /** How many changes wait for the server. */
  waiting(): number;
  onWaiting(cb: (count: number) => void): () => void;
  /** Forgets every answer; `changesToo` also the changes that still wait. */
  clear(changesToo: boolean): Promise<void>;
}

// ----- what is kept --------------------------------------------------------------

type EventType = T.EngineEvent['type'];

interface Rule {
  /** The part of the engine it is about: changes there make it old. */
  of: string;
  /** Events that can change it. */
  on: EventType[];
  /** Whether one of those did. `value`: null while it is being asked for. */
  hit?(event: T.EngineEvent, args: Args, value: unknown): boolean;
  /** What the interface hears when it changed behind its back. */
  tell?(value: unknown): T.EngineEvent;
  /** Something the person edits or that is counted on: never an old one while the server answers. */
  strict?: boolean;
  /** Nothing says when it changes: asked for again every time. */
  always?: boolean;
  /** How long the server gets before an old answer is given (ms), when nothing would tell of a change. */
  wait?: number;
}

const mailChanged = (accountId = 0, threadIds: number[] = []): T.EngineEvent => ({ type: 'mailChanged', accountId, folderIds: [], threadIds });
const accountsChanged = (): T.EngineEvent => ({ type: 'accountsChanged' });
const calendarChanged = (): T.EngineEvent => ({ type: 'calendarChanged', calendarIds: [] });
const contactsChanged = (): T.EngineEvent => ({ type: 'contactsChanged', bookIds: [] });
const tasksChanged = (): T.EngineEvent => ({ type: 'tasksChanged', listIds: [] });

const conversationOf = (row: T.ThreadSummary) => row.threadId ?? row.id;

function listHit(event: T.EngineEvent, args: Args, value: unknown): boolean {
  if (event.type !== 'mailChanged') return true;
  const { mailbox, search } = args.query as T.ThreadQuery;
  if (search || mailbox.kind !== 'folder' || !value) return true;
  if (!event.folderIds.length || event.folderIds.includes(mailbox.id)) return true;
  const ids = new Set(event.threadIds);
  return (value as T.ThreadPage).items.some((row) => ids.has(conversationOf(row)));
}

function detailHit(event: T.EngineEvent, _: Args, value: unknown): boolean {
  if (event.type !== 'mailChanged' || !value) return true;
  const { thread } = value as T.ThreadDetail;
  return event.threadIds.length ? event.threadIds.includes(conversationOf(thread)) : event.accountId === thread.accountId;
}

const calendar: Rule = { of: 'calendar', on: ['calendarChanged', 'accountsChanged'], tell: calendarChanged };
const contacts: Rule = { of: 'contacts', on: ['contactsChanged', 'accountsChanged'], tell: contactsChanged };
const tasks: Rule = { of: 'tasks', on: ['tasksChanged', 'accountsChanged'], tell: tasksChanged };
const detail: Rule = {
  of: 'mail',
  on: ['mailChanged', 'accountsChanged'],
  hit: detailHit,
  tell: (value) => mailChanged((value as T.ThreadDetail).thread.accountId, [conversationOf((value as T.ThreadDetail).thread)]),
};

const RULES: Record<string, Rule> = {
  settings_get: { of: 'settings', on: [] },
  accounts: { of: 'accounts', on: ['accountsChanged'], tell: accountsChanged },
  identities: { of: 'accounts', on: ['accountsChanged'], tell: accountsChanged },
  folders: { of: 'mail', on: ['foldersChanged', 'mailChanged', 'accountsChanged'], tell: () => ({ type: 'foldersChanged', accountId: 0 }) },
  threads: { of: 'mail', on: ['mailChanged', 'accountsChanged', 'followUpDue'], hit: listHit, tell: () => mailChanged() },
  thread: detail,
  message: detail,
  drafts: { of: 'drafts', on: ['draftChanged', 'mailChanged', 'outboxChanged', 'accountsChanged'], always: true, tell: () => mailChanged() },
  draft: { of: 'drafts', on: ['draftChanged', 'mailChanged', 'outboxChanged', 'accountsChanged'], strict: true, always: true },
  outbox: { of: 'outbox', on: ['outboxChanged', 'sendFailed', 'sendUnclear', 'accountsChanged'], tell: () => ({ type: 'outboxChanged' }) },
  vips: { of: 'vips', on: [], always: true, wait: 400 },
  subscriptions: { of: 'mail', on: ['mailChanged', 'accountsChanged'], wait: 4000 },

  calendars: calendar,
  occurrences: calendar,
  event_detail: { ...calendar, strict: true },
  invite_info: { ...calendar, wait: 1500 },
  proposal_info: { ...calendar, wait: 1500 },
  birthdays: contacts,
  contact_books: contacts,
  contacts_list: contacts,
  contact_groups: contacts,
  contact_get: { ...contacts, strict: true },
  task_lists: tasks,
  tasks_query: tasks,
  tasks_due: tasks,
  task_subtasks: tasks,
  task_get: { ...tasks, strict: true },

  ai_config: { of: 'ai', on: [], always: true, wait: 400 },
  ai_presets: { of: 'ai', on: [], always: true, wait: 400 },
};

/** What a change makes old, by the engine's parts (`Rule.of`); null for everything. */
function changedBy(command: string): string[] | null {
  if (/^(set_flags|mark_read|move_|undo$|delete_(forever|messages)|snooze$|mute_|set_label|label_|archive_|set_follow_up|rule_|unsubscribe|folder_)/.test(command)) return ['mail'];
  if (/^(save_draft|delete_draft|draft_for_message)$/.test(command)) return ['drafts', 'mail'];
  if (/^(send|cancel_send|retry_send)$/.test(command)) return ['drafts', 'outbox', 'mail'];
  if (command.startsWith('identity_')) return ['accounts'];
  if (command === 'vip_set') return ['vips', 'mail'];
  if (/^(calendar|event|invite|proposal)_/.test(command)) return ['calendar'];
  if (command.startsWith('contact')) return ['contacts'];
  if (command.startsWith('task')) return ['tasks'];
  if (command.startsWith('file_import_')) return ['calendar', 'contacts'];
  if (command === 'settings_set') return [];
  if (command === 'ai_set_config') return ['ai'];
  if (/^(crypto|smime|auto_reply)_/.test(command)) return [];
  return null;
}

/**
 * Whether a conversation is one of those a change is about, if it says which. The others stay as they are: else everything read
 * ahead would be asked for again with every message that is opened. Should one of them change after all, an event says so.
 */
function namedBy(command: string, args: Args): ((d: T.ThreadDetail) => boolean) | null {
  const answered: number | null | undefined = command === 'save_draft' ? args.data?.replyToMessageId : undefined;
  if (command !== 'save_draft' && !args.threadIds && !args.messageIds) return null;
  const threads = new Set<number>(args.threadIds);
  const messages = new Set<number>(args.messageIds ?? (answered ? [answered] : []));
  return ({ thread, messages: all }) => threads.has(conversationOf(thread)) || all.some((m) => messages.has(m.id));
}

/** Changes that lie over the answers while they are under way. */
const OVER = new Set([
  'set_flags', 'mark_read', 'move_threads', 'move_messages', 'archive_from_inbox', 'snooze', 'mute_threads', 'set_follow_up',
  'set_label', 'label_messages', 'delete_forever', 'delete_messages_forever', 'delete_draft', 'vip_set', 'settings_set',
]);

/**
 * Changes that can wait for a network, or for the person to sign in again. Each says what is to be, not what is to happen, so making it
 * twice is making it once. Anything else is refused without one: sending, deleting for good,
 * calendars, contacts, tasks, folders and accounts.
 */
export const WAITS = new Set([
  'set_flags', 'move_threads', 'move_messages', 'archive_from_inbox', 'snooze', 'mute_threads', 'set_follow_up',
  'set_label', 'label_messages', 'undo', 'save_draft', 'delete_draft', 'vip_set', 'settings_set',
]);

/** The engine's word that a change cannot be made, now or later. Anything else (its disk is full, a proxy's page) may pass. */
const NO = new Set(['invalid', 'notFound', 'forbidden', 'unknown', 'tooLarge', 'locked', 'auth', 'cancelled', 'badPassword', 'badPassphrase']);
/** Then it is given up all the same: those behind it wait, too. */
const FAILURES = 6;
/** Asked too often: this long nothing is. */
const TOO_MANY = 15_000;

/** So long, with a minute to spare, the server knows a change by its key. */
const KNOWN = 9 * 60_000;

/** Ids of drafts that the server has not seen yet; its own never get here. */
const NEW_DRAFTS = 2 ** 45;

/** How long the server gets to answer again for something on screen before the old answer has to do. */
const PATIENCE = 1500;
/** What is not heard of by then is asked for without waiting for the events. */
const GREETING = 1500;

const MEMORY = 32 * 1024 * 1024;
const DISK = 80 * 1024 * 1024;
const DISK_ENTRIES = 3000;
/** Too large to keep between visits. */
const LARGE = 4 * 1024 * 1024;
/** Changes remembered after they were made, for answers from before them. */
const MADE = 300;
/** Conversations made ready ahead: from the top of a list, and around the one open. */
const FIRST = 10;

const LATE = Symbol('late');

export function createCache(o: CacheOptions): Cache {
  const memory = new Map<string, Entry>();
  const onDisk = new Map<string, Kept>();
  let memorySize = 0;
  let changes: Change[] = [];
  /** Requests under way. */
  const asking = new Map<string, Asking>();
  const bodies = new Map<number, Promise<unknown>>();
  /** What the interface was given last, by what it is for: the list, the conversation, the folders… */
  const shown = new Map<string, string>();
  const listeners = new Set<(count: number) => void>();
  let live = false;
  /** The server was heard once: before that nothing waits for it that is here already. */
  let met = false;
  /** Only the drafts that wait here were shown, for want of an answer. */
  let guessed = false;

  let greet!: () => void;
  /** Events are heard, or are not going to be soon. */
  const greeted = new Promise<void>((resolve) => (greet = resolve));
  setTimeout(greet, GREETING);

  // Ids of moments: later ones are larger, also in another window or after a restart.
  const mine = Math.floor(Math.random() * 1000);
  let last = 0;
  function tick(): number {
    last = Math.max(Date.now() * 1000 + mine, last + 1000);
    return last;
  }

  const ready: Promise<void> = o.disk
    ? o.disk.load().then(({ index, changes: kept }) => {
        for (const e of index) onDisk.set(e.key, e);
        changes = [...kept, ...changes].sort((a, b) => a.id - b.id);
        kept.forEach(learnId);
        waitingChanged();
        return takeUp();
      }).catch((e) => console.warn('envelope: nothing kept could be read', e))
    : Promise.resolve();

  o.disk?.onChanges(() => {
    // Made, or waiting, in another window: those of this one that are under way are known only here.
    void o.disk!.load().then(({ changes: kept }) => {
      const known = new Set(kept.map((c) => c.id));
      changes = [...kept, ...changes.filter((c) => !known.has(c.id) && c.end === null && !c.waiting)].sort((a, b) => a.id - b.id);
      kept.forEach(learnId);
      waitingChanged();
    }).catch(() => {});
  });

  o.onOnline((online) => {
    if (!online) return;
    later = 0;
    void replay();
  });

  // ----- entries -------------------------------------------------------------------

  function store(key: string, command: string, args: Args, value: unknown, asked: number, current: boolean): Entry {
    const e: Entry = { key, command, args, value, asked, used: tick(), size: sizeOf(value), current };
    memorySize += e.size - (memory.get(key)?.size ?? 0);
    memory.delete(key);
    memory.set(key, e);
    save(e);
    if (memorySize > MEMORY) {
      const oldest = [...memory.values()].sort((a, b) => a.used - b.used);
      for (const old of oldest) {
        if (memorySize < MEMORY * 0.8) break;
        if (old === e) continue;
        memory.delete(old.key);
        memorySize -= old.size;
      }
    }
    return e;
  }

  function drop(key: string) {
    memorySize -= memory.get(key)?.size ?? 0;
    memory.delete(key);
    if (onDisk.delete(key)) {
      gone.add(key);
      saveSoon();
    }
  }

  async function find(key: string, args: Args): Promise<Entry | null> {
    let e = memory.get(key) ?? null;
    const kept = onDisk.get(key);
    if (!e && kept) {
      const value = await o.disk!.read(key).catch(() => undefined);
      e = memory.get(key) ?? (value === undefined ? null : { ...kept, value, current: false });
      if (e && !memory.has(key)) {
        memory.set(key, e);
        memorySize += e.size;
      }
    }
    return e && enough(e, args) ? e : null;
  }

  /** Whether an answer reaches as far as is asked for: lists are kept without their length. */
  function enough(e: Entry, args: Args): boolean {
    if (e.command !== 'threads') return true;
    const page = e.value as T.ThreadPage;
    return e.args.query.limit >= args.query.limit || page.offset + page.items.length >= page.total || !o.online();
  }

  // ----- keeping between visits --------------------------------------------------------

  const unsaved = new Map<string, Entry>();
  const gone = new Set<string>();
  let saving: ReturnType<typeof setTimeout> | null = null;
  let due = 0;

  function save(e: Entry) {
    if (!o.disk || e.size > LARGE || (e.command === 'threads' && e.args.query.search)) return;
    unsaved.set(e.key, e);
    gone.delete(e.key);
    // What is on the screen is what the person will look for without a network.
    saveSoon([...shown.values()].includes(e.key) ? 100 : 800);
  }

  function saveSoon(ms = 800) {
    if (!o.disk || (saving && due <= Date.now() + ms)) return;
    if (saving) clearTimeout(saving);
    due = Date.now() + ms;
    saving = setTimeout(() => void saveNow(), ms);
  }

  async function saveNow() {
    saving = null;
    const entries = [...unsaved.values()].map(({ current: _, ...e }) => e);
    unsaved.clear();
    for (const { value: _, ...kept } of entries) onDisk.set(kept.key, kept);
    // What was looked at least recently goes first.
    let size = 0;
    const all = [...onDisk.values()].sort((a, b) => b.used - a.used);
    all.forEach((e, i) => {
      size += e.size;
      if (size > DISK || i >= DISK_ENTRIES) {
        onDisk.delete(e.key);
        gone.add(e.key);
      }
    });
    const goes = [...gone];
    gone.clear();
    try {
      await o.disk!.write(entries.filter((e) => onDisk.has(e.key)), goes);
    } catch (e) {
      // No room, or the database went away: what is in memory does for this visit.
      console.warn('envelope: could not keep mail for the next visit', e);
      for (const { key } of entries) onDisk.delete(key);
    }
  }

  // ----- reading -------------------------------------------------------------------------

  async function read(command: string, args: Args): Promise<unknown> {
    await ready;
    const rule = RULES[command];
    if (command === 'draft') {
      args = withRealIds(command, args);
      const waiting = changes.findLast((c) => c.waiting && c.command === 'save_draft' && withRealIds(c.command, c.args).id === args.id);
      if (waiting) return draftOf(waiting);
    }
    const key = keyOf(command, args);
    const slot = slotOf(command, args, key);
    const showing = shown.get(slot) === key;
    shown.set(slot, key);

    const e = await find(key, args);
    if (!e) {
      try {
        if (!o.online() && !navigatorSaysOnline()) throw o.offline();
        return give(await renew(command, args, key), args);
      } catch (error) {
        // Of the drafts those that wait are here all the same. The others are asked for once that is possible.
        if (command !== 'drafts' || (!isNetwork(error) && kindOf(error) !== 'offline')) throw error;
        guessed = true;
        return withWaiting([]);
      }
    }
    e.used = tick();
    if (live && e.current && !rule.always) return give(e, args);

    // Asked again for what is on the screen already, an old answer says nothing. And a further page
    // of a list has to fit the ones before it.
    // Neither does one that knew of nothing: it would only be claimed that there still is nothing.
    const none = command === 'threads' && !(e.value as T.ThreadPage).items.length;
    const patience = !o.online() ? 0 : rule.strict ? Infinity : (showing && met) || args.query?.offset ? PATIENCE : met ? (rule.wait ?? (none ? PATIENCE : 0)) : 0;
    if (!patience) {
      if (o.online()) behind(e);
      return give(e, args);
    }
    const before = view(e);
    const next = renew(command, args, key);
    try {
      const fresh = await within(next, patience);
      if (fresh !== LATE) return give(fresh, args);
      tellOf(e, before, next);
    } catch (error) {
      if (!isNetwork(error)) throw error;
    }
    return give(e, args);
  }

  /** Asks again for something that shows, and says so when it is not the same any more. */
  function behind(e: Entry) {
    const before = view(e);
    tellOf(e, before, greeted.then(() => {
      const now = memory.get(e.key);
      return now && now !== e && now.current && live ? now : renew(e.command, e.args, e.key);
    }));
  }

  function tellOf(e: Entry, before: unknown, next: Promise<Entry>) {
    const rule = RULES[e.command];
    next.then(
      (fresh) => {
        const now = view(fresh);
        if (same(before, now)) return;
        if (e.command === 'settings_get') {
          const [was, is] = [before as Args, now as Args];
          for (const key of new Set([...Object.keys(was), ...Object.keys(is)])) if (!same(was[key], is[key])) o.setting(key, is[key]);
        } else if (rule.tell) o.emit(rule.tell(now));
      },
      (error) => {
        // It is not there any more: whoever shows it has to know.
        if (kindOf(error) === 'notFound' && rule.tell) o.emit(rule.tell(before));
      },
    );
  }

  /** Asks the server, together with whoever is asking the same already. */
  function renew(command: string, args: Args, key: string, low = false): Promise<Entry> {
    const running = asking.get(key);
    if (running && !running.old && (command !== 'threads' || running.args.query.limit >= args.query.limit)) return running.promise;
    const asked = tick();
    const run: Asking = { args, old: false, rule: RULES[command], promise: null! };
    run.promise = o.ask<unknown>(command, args, low).then(
      (value) => {
        if (asking.get(key) === run) asking.delete(key);
        const now = memory.get(key);
        // One asked for later was answered sooner.
        if (now && now.asked > asked && enough(now, args)) return now;
        return store(key, command, args, value, asked, !run.old);
      },
      (error) => {
        if (asking.get(key) === run) asking.delete(key);
        if (kindOf(error) === 'notFound') drop(key);
        throw error;
      },
    );
    asking.set(key, run);
    return run.promise;
  }

  /** A copy to hand out: the interface changes what it is given. */
  function give(e: Entry, args: Args): unknown {
    const value = view(e);
    if (e.command === 'threads') {
      const page = value as T.ThreadPage;
      page.items = page.items.slice(0, args.query.limit);
      const { search, offset, limit } = args.query as T.ThreadQuery;
      if (!search && !offset && limit > 1) aheadOf(page.items, args.query);
    } else if (e.command === 'thread' || e.command === 'message') {
      aheadAround(args.id, e.command);
    }
    return value;
  }

  /** An answer with the changes made since it was asked for. */
  function view(e: Entry): unknown {
    const value = copy(e.value);
    for (const c of changes) if (c.end === null || c.end > e.asked) lay(c, e, value);
    return e.command === 'drafts' ? withWaiting(value as T.Draft[]) : value;
  }

  /** The text of messages: taken from the conversations kept, and kept with them. */
  async function readBodies(ids: number[], low = false): Promise<T.MessageView[]> {
    await ready;
    await Promise.all(ids.map((id) => bodies.get(id)?.catch(() => {})));
    const have = new Map<number, T.MessageView>();
    const wanted = new Set(ids);
    for (const e of memory.values()) {
      if (e.command !== 'thread' && e.command !== 'message') continue;
      for (const m of (e.value as T.ThreadDetail).messages) if (wanted.has(m.id) && m.body) have.set(m.id, m);
    }
    const missing = ids.filter((id) => !have.has(id));
    if (missing.length) {
      const request = o.ask<T.MessageView[]>('load_bodies', { ids: missing }, low);
      for (const id of missing) bodies.set(id, request);
      try {
        const got = new Map((await request).map((m) => [m.id, m]));
        for (const [id, m] of got) have.set(id, m);
        for (const e of memory.values()) {
          if (e.command !== 'thread' && e.command !== 'message') continue;
          const d = e.value as T.ThreadDetail;
          if (!d.messages.some((m) => got.has(m.id))) continue;
          // Only the text is new; the flags of the conversation may be newer.
          d.messages = d.messages.map((m) => (got.has(m.id) ? { ...got.get(m.id)!, flags: m.flags, folderIds: m.folderIds } : m));
          const size = sizeOf(d);
          memorySize += size - e.size;
          e.size = size;
          save(e);
        }
      } finally {
        for (const id of missing) bodies.delete(id);
      }
    }
    return ids.filter((id) => have.has(id)).map((id) => copy(have.get(id)!));
  }

  // ----- ahead of the person -----------------------------------------------------------------

  type Wanted = { id: number; command: string }[];
  let next: Wanted = [];
  /** What stands beside the list one looks at (its bundles, what comes back later, the drafts that are counted): after that. */
  let beside: Wanted = [];
  let preparing = false;
  let rows: number[] = [];
  /** Messages whose text the server does not give (encrypted ones): asked for once. */
  const without = new Set<number>();
  let listsReady = false;

  function aheadOf(items: T.ThreadSummary[], { mailbox, filter, messages }: T.ThreadQuery) {
    const wanted = items.slice(0, FIRST).map(({ id }) => ({ id, command: messages ? 'message' : 'thread' }));
    const begun = mailbox.kind === 'unified' ? mailbox.role === 'drafts' : mailbox.kind === 'folder' && roleOf(mailbox.id) === 'drafts';
    if (mailbox.kind === 'snoozed' || mailbox.kind === 'followUp' || begun || (filter?.category && filter.category !== 'people')) {
      beside = [...beside.filter((x) => !wanted.some((w) => w.id === x.id)), ...wanted];
      return prepare(next);
    }
    rows = items.map((row) => row.id);
    prepare(wanted);
  }

  function aheadAround(id: number, command: string) {
    const at = rows.indexOf(id);
    if (at >= 0) prepare([rows[at + 1], rows[at - 1], rows[at + 2], rows[at + 3]].filter((x) => x != null).map((id) => ({ id, command })));
  }

  /** Fetches these when nothing else is going on; what was wanted before them is not any more. */
  function prepare(wanted: Wanted) {
    if (o.ahead?.() === false) return;
    next = wanted.filter((x) => x.id > 0);
    if (!preparing) {
      preparing = true;
      void idle().then(async () => {
        while ((next.length || beside.length) && live) {
          await Promise.all((next.length ? next : beside).splice(0, 3).map(makeReady));
          await idle();
        }
        if (live && !listsReady) await lists();
      }).catch(() => {}).finally(() => (preparing = false));
    }
  }

  async function makeReady({ id, command }: { id: number; command: string }) {
    const key = keyOf(command, { id });
    let e = await find(key, {});
    if (!e?.current) e = await renew(command, { id }, key, true);
    const { messages } = e.value as T.ThreadDetail;
    const missing = messages.filter((m) => !m.body && !without.has(m.id)).map((m) => m.id);
    if (missing.length) for (const m of await readBodies(missing, true)) if (!m.body) without.add(m.id);
    // An invitation is answered as soon as it is open: what it asks for is part of it.
    const asks = messages.findLast((m) => /^(REQUEST|CANCEL|COUNTER)$/.test(m.calendarMethod ?? ''));
    if (!asks) return;
    const [what, args] = [asks.calendarMethod === 'COUNTER' ? 'proposal_info' : 'invite_info', { messageId: asks.id }];
    if (!(await find(keyOf(what, args), args))?.current) await renew(what, args, keyOf(what, args), true).catch(() => {});
  }

  /** The first page of the mailboxes people go to, once. */
  async function lists() {
    listsReady = true;
    const [settings, folders] = ['settings_get', 'folders'].map((key) => memory.get(key)?.value) as [Args | undefined, T.Folder[] | undefined];
    if (!folders || !settings) return;
    const roles: T.FolderRole[] = ['sent', 'archive', 'drafts', 'trash', 'junk'];
    const seen = folders.filter((f) => !f.hidden);
    const inboxes = seen.filter((f) => f.role === 'inbox');
    const boxes: [T.Mailbox, T.ListFilter?][] = [
      [{ kind: 'starred' }],
      ...roles.map((role): [T.Mailbox] => [{ kind: 'unified', role }]),
      // Each account by itself, as one sees it when one chooses it.
      ...(inboxes.length > 1 ? inboxes.slice(0, 6).map((f): [T.Mailbox, T.ListFilter] => [{ kind: 'folder', id: f.id }, settings.splitInbox === false ? {} : { category: 'people' }]) : []),
      ...seen.filter((f) => !f.role && f.selectable).slice(0, 8).map((f): [T.Mailbox] => [{ kind: 'folder', id: f.id }]),
    ];
    for (const [mailbox, filter = {}] of boxes) {
      if (!live) return;
      const name = mailbox.kind === 'unified' ? `unified:${mailbox.role}` : mailbox.kind === 'folder' ? `folder:${mailbox.id}` : mailbox.kind;
      const query = { mailbox, filter, search: null, sort: settings.sortOrders?.[name] ?? 'newest', messages: settings.conversationView === false, offset: 0, limit: 100 };
      const key = keyOf('threads', { query });
      if ((await find(key, { query }))?.current) continue;
      await renew('threads', { query }, key, true);
      await idle();
    }
  }

  // ----- changing -------------------------------------------------------------------------------

  function write(command: string, given: Args): Promise<unknown> {
    const key = crypto.randomUUID();
    const heard = command === 'save_draft' ? o.disk?.note({ key, args: given, at: Date.now() }) : undefined;
    return change(command, given, key).finally(heard);
  }

  async function change(command: string, given: Args, key: string): Promise<unknown> {
    await ready;
    if (command === 'undo') {
      const undone = await undo(given.token);
      if (undone) return null;
    }
    // In their order: what waits goes first. A change that can wait, too, joins it and shows at once.
    if (WAITS.has(command) && (!o.online() || changes.some((c) => c.waiting))) {
      const c = await wait(command, withRealIds(command, given), key, false);
      // Said to be away, the server may be there again.
      if (navigatorSaysOnline()) void replay();
      return madeUp(c);
    }
    if (changes.some((c) => c.waiting)) await replay();
    const args = withRealIds(command, given);

    const c: Change | null = OVER.has(command) ? { id: tick(), command, args, key, end: null, waiting: false } : null;
    if (c) changes.push(c);
    makeOld(command, args);
    try {
      // Known only by the id it has here, the server has refused it before: now it may become a draft there.
      const refused = command === 'save_draft' && args.id >= NEW_DRAFTS;
      const result = await o.ask(command, refused ? { ...args, id: null } : args, false, key);
      if (refused) realIds.set(args.id, result as number);
      if (c) made(c, result);
      makeOld(command, args);
      return result;
    } catch (error) {
      if (c) changes = changes.filter((x) => x !== c);
      makeOld(command, args);
      if (isNetwork(error)) {
        if (WAITS.has(command)) return madeUp(await wait(command, args, key, !(error as { unsent?: boolean }).unsent));
        // Only what surely did not happen is said to need a network.
        if ((error as { unsent?: boolean }).unsent) throw o.offline();
      }
      // The session ended: it is made once the person is back. Or there were too many requests: in a moment.
      if (['signedOut', 'tooMany'].includes(kindOf(error) ?? '') && WAITS.has(command)) {
        const kept = madeUp(await wait(command, args, key, false));
        if (kindOf(error) === 'tooMany') postpone(TOO_MANY);
        else onceBack();
        return kept;
      }
      throw error;
    }
  }

  /** Drafts that pages were saving when they ended: nobody heard whether they were. */
  async function takeUp() {
    for (const [saving, done] of o.disk!.noted().sort(([a], [b]) => a.at - b.at)) {
      const c = await wait('save_draft', saving.args, saving.key, true);
      if (c.unsure) c.noted = saving.at;
      await o.disk!.keep(c);
      done();
    }
  }

  /** Whether what a page was saving as it ended has still to be saved. */
  async function wanted(c: Change, args: Args): Promise<boolean> {
    const drafts = await o.ask<T.Draft[]>('drafts');
    if (args.id == null || args.id >= NEW_DRAFTS) return !drafts.some((d) => isDraft(d, args.data));
    const there = drafts.find((d) => d.id === args.id);
    // Not when it was sent or thrown away since, or changed elsewhere. For a while the key tells whether it arrived.
    return !!there && !isDraft(there, args.data) && (Date.now() - c.noted! < KNOWN || there.updatedAt < c.noted!);
  }

  /** Keeps a change for when the server answers again. */
  async function wait(command: string, args: Args, key: string, unsure: boolean): Promise<Change> {
    // Typing on in a draft, or changing a setting again: the last word counts. One that may have been
    // made already stays as it is, and the next one follows it.
    const same = changes.findLast(
      (c) =>
        c.waiting && !c.unsure && !going.has(c.id) && c.command === command &&
        ((command === 'save_draft' && args.id != null && c.args.id === args.id) || (command === 'settings_set' && c.args.key === args.key)),
    );
    if (same) {
      // It is still written from the draft that the first of them was written from.
      const draft = () => ({ upload: args.upload || same.args.upload, data: { ...args.data, seen: same.args.data.seen } });
      same.args = { ...args, ...(command === 'save_draft' ? draft() : {}) };
      same.key = key;
      await o.disk?.keep(same);
      return same;
    }
    const id = tick();
    const c: Change = { id, command, args: command === 'save_draft' && args.id == null ? { ...args, id: NEW_DRAFTS + (id % NEW_DRAFTS) } : args, key, end: null, waiting: true, unsure };
    changes.push(c);
    waitingChanged();
    // On the disk before it is said to be done.
    await o.disk?.keep(c);
    return c;
  }

  /** What the engine would have answered. */
  function madeUp(c: Change): unknown {
    if (!c.waiting && c.end !== null) return c.result;
    const token = { accountOps: [], locations: [], flags: [], snoozed: [], waiting: c.id };
    switch (c.command) {
      case 'move_threads':
      case 'move_messages':
        return token;
      case 'archive_from_inbox':
        return [token];
      case 'mute_threads':
        return c.args.muted ? [token] : [];
      case 'save_draft':
        return c.args.id;
      default:
        return null;
    }
  }

  /** Takes a change back that the server does not know of; false when it has to be asked. */
  async function undo(token: Args): Promise<boolean> {
    if (token.waiting == null) {
      const text = JSON.stringify(token);
      const c = changes.find((x) => x.end !== null && [x.result].flat().some((t) => JSON.stringify(t) === text));
      if (c) forget(c);
      return false;
    }
    const c = changes.find((x) => x.id === token.waiting);
    if (c && going.has(c.id)) await replay();
    if (!c) throw o.offline();
    forget(c);
    // It was made meanwhile: the server takes it back.
    if (!c.waiting) for (const real of [c.result ?? []].flat() as Args[]) await write('undo', { token: real });
    return true;
  }

  function made(c: Change, result: unknown) {
    c.end = tick();
    c.waiting = false;
    c.result = result;
    learnId(c);
    void o.disk?.keep(c).catch(() => {});
    const done = changes.filter((x) => x.end !== null);
    if (done.length <= MADE) return;
    // Answers from before the changes no longer remembered would show what they changed.
    const old = done.slice(0, done.length - MADE);
    const until = old.at(-1)!.end!;
    changes = changes.filter((x) => !old.includes(x));
    void o.disk?.forget(old.map((x) => x.id)).catch(() => {});
    for (const e of [...memory.values(), ...onDisk.values()]) if (e.asked < until && ['mail', 'drafts'].includes(RULES[e.command]?.of)) drop(e.key);
  }

  function forget(c: Change) {
    changes = changes.filter((x) => x !== c);
    waitingChanged();
    void o.disk?.forget([c.id]).catch(() => {});
  }

  /** Drafts first saved without a network, by the id they had here: a composer may know them by that for hours. */
  const realIds = new Map<number, number>();
  let replaying: Promise<void> | null = null;
  /** Changes on their way to the server. */
  const going = new Set<number>();
  /** Until then the server is left alone with them: it said so, or has trouble of its own. */
  let later = 0;
  function postpone(ms: number) {
    later = Date.now() + ms;
    setTimeout(() => void replay(), ms + 20);
  }

  /** The connection for events may outlive a session: then nothing else says that the person is back. */
  function onceBack() {
    void o.back().then(() => replay(), () => {});
  }

  /** Makes the changes that wait, one after the other. */
  function replay(): Promise<void> {
    if (!changes.some((c) => c.waiting) || Date.now() < later) return Promise.resolve();
    const run = async () => {
      for (;;) {
        const c = changes.find((x) => x.waiting);
        if (!c) break;
        going.add(c.id);
        try {
          let args = withRealIds(c.command, c.args);
          if (c.noted && !(await wanted(c, args))) {
            forget(c);
            makeOld(c.command, c.args);
            continue;
          }
          if (c.command === 'save_draft' && args.id >= NEW_DRAFTS) {
            // It may have arrived before the answer was lost: then it is there already.
            const there = c.unsure ? (await o.ask<T.Draft[]>('drafts')).find((d) => isDraft(d, args.data)) : undefined;
            args = { ...args, id: there?.id ?? null };
          }
          made(c, await o.ask(c.command, args, false, c.key));
        } catch (error) {
          if (isNetwork(error) && !(error as { unsent?: boolean }).unsent && !c.unsure) {
            c.unsure = true;
            await o.disk?.keep(c).catch(() => {});
          }
          const kind = kindOf(error) ?? '';
          // Out of reach only for this one: nothing says when that is over.
          if (isNetwork(error)) return o.online() ? postpone(TOO_MANY) : undefined;
          if (kind === 'signedOut') return onceBack();
          if (kind === 'tooMany') return postpone(TOO_MANY);
          if (!NO.has(kind)) {
            c.failed = (c.failed ?? 0) + 1;
            if (c.failed < FAILURES) {
              await o.disk?.keep(c).catch(() => {});
              return postpone(5000 * 2 ** (c.failed - 1));
            }
          }
          forget(c);
          o.refused(c, error);
        } finally {
          going.delete(c.id);
        }
        makeOld(c.command, c.args);
      }
      waitingChanged();
      refreshShown();
    };
    return (replaying ??= (o.disk ? o.disk.alone(run) : run()).finally(() => (replaying = null)));
  }

  function learnId(c: Change) {
    if (c.end !== null && c.command === 'save_draft' && c.args.id >= NEW_DRAFTS) realIds.set(c.args.id, c.result as number);
  }

  /** A draft first saved without a network has the server's id once that knows it. */
  function withRealIds(command: string, args: Args): Args {
    const field = command === 'send' ? 'draftId' : /^(draft|save_draft|delete_draft)$/.test(command) ? 'id' : null;
    const id = field && realIds.get(args[field]);
    return id ? { ...args, [field]: id } : args;
  }

  function waitingChanged() {
    const count = changes.filter((c) => c.waiting).length;
    for (const cb of listeners) cb(count);
  }

  // ----- what became old ----------------------------------------------------------------------------

  function makeOld(command: string, args: Args) {
    const parts = changedBy(command);
    const hit = (rule: Rule) => !parts || parts.includes(rule.of);
    const about = namedBy(command, args);
    for (const e of memory.values()) {
      const rule = RULES[e.command];
      if (hit(rule) && !(about && rule === detail && !about(e.value as T.ThreadDetail))) e.current = false;
    }
    for (const run of asking.values()) if (hit(run.rule)) run.old = true;
  }

  function touched(event: T.EngineEvent) {
    if (event.type === 'syncStatus') {
      const accounts = memory.get('accounts')?.value as T.Account[] | undefined;
      const account = accounts?.find((a) => a.id === event.accountId);
      if (account) account.sync = copy(event.sync);
      return;
    }
    const hits = (rule: Rule, args: Args, value: unknown) => rule.on.includes(event.type) && (rule.hit?.(event, args, value) ?? true);
    for (const e of memory.values()) if (e.current && hits(RULES[e.command], e.args, e.value)) e.current = false;
    for (const run of asking.values()) if (hits(run.rule, run.args, null)) run.old = true;
  }

  /** Asks again for everything the interface shows. */
  function refreshShown() {
    if (guessed) {
      guessed = false;
      o.emit(mailChanged());
    }
    for (const key of new Set(shown.values())) {
      const e = memory.get(key);
      if (e && !RULES[e.command].strict && !(e.current && live)) behind(e);
    }
  }

  function everythingOld() {
    for (const e of memory.values()) e.current = false;
    for (const run of asking.values()) run.old = true;
  }

  // ----- changes over answers ---------------------------------------------------------------------------

  const roleOf = (id: number | null) => (memory.get('folders')?.value as T.Folder[] | undefined)?.find((f) => f.id === id)?.role ?? null;

  function lay(c: Change, e: Entry, value: unknown) {
    const a = c.args;
    if (c.command === 'settings_set') {
      if (e.command === 'settings_get') (value as Args)[a.key] = copy(a.value);
    } else if (c.command === 'vip_set') {
      if (e.command !== 'vips') return;
      const list = value as T.Vip[];
      const at = list.findIndex((v) => v.email === a.email.trim().toLowerCase());
      if (a.vip && at < 0) list.push({ email: a.email.trim().toLowerCase(), name: a.name });
      else if (!a.vip && at >= 0) list.splice(at, 1);
    } else if (c.command === 'delete_draft') {
      if (e.command === 'drafts') remove(value as T.Draft[], (d) => d.id === a.id);
    } else if (e.command === 'threads') layList(c, e.args.query, value as T.ThreadPage);
    else if (e.command === 'thread' || e.command === 'message') layDetail(c, value as T.ThreadDetail);
  }

  function layList(c: Change, query: T.ThreadQuery, page: T.ThreadPage) {
    const a = c.args;
    const box: T.Mailbox = query.search ? { kind: 'everything' } : query.mailbox;
    const threads = new Set<number>(a.threadIds);
    const messages = new Set<number>(query.messages ? a.messageIds : []);
    const hit = (row: T.ThreadSummary) => threads.has(conversationOf(row)) || messages.has(row.id);
    const isRole = (role: string | null) => (box.kind === 'unified' ? box.role === role : box.kind === 'folder' && roleOf(box.id) === role);
    const isFolder = (id: number | null) => (box.kind === 'folder' ? box.id === id : box.kind === 'unified' && box.role === roleOf(id));
    const each = (change: (row: T.ThreadSummary) => void) => page.items.filter(hit).forEach(change);

    let leaves = false;
    switch (c.command) {
      case 'set_flags':
        each((row) => {
          if (a.change.seen != null) row.unreadCount = a.change.seen ? 0 : Math.max(1, row.unreadCount);
          if (a.change.flagged != null) row.flagged = a.change.flagged;
        });
        break;
      case 'mark_read':
        if (same(normal(query).mailbox, a.mailbox) && (query.search || null) === (a.search || null)) for (const row of page.items) row.unreadCount = 0;
        break;
      case 'set_label':
      case 'label_messages':
        each((row) => (row.folderIds = a.add ? [...new Set([...row.folderIds, a.folderId])] : row.folderIds.filter((id) => id !== a.folderId)));
        leaves = !a.add && box.kind === 'folder' && box.id === a.folderId;
        break;
      case 'mute_threads':
        each((row) => (row.muted = a.muted));
        leaves = a.muted && isRole('inbox');
        break;
      case 'archive_from_inbox':
        leaves = isRole('inbox');
        break;
      case 'snooze':
        leaves = a.until != null ? isRole('inbox') : box.kind === 'snoozed';
        break;
      case 'set_follow_up':
        leaves = box.kind === 'followUp' && a.change.kind !== 'due';
        break;
      case 'delete_forever':
      case 'delete_messages_forever':
        leaves = true;
        break;
      case 'move_threads':
      case 'move_messages': {
        const to = a.target as T.MoveTarget;
        if (to.kind === 'folder' ? isFolder(to.id) : isRole(to.kind)) break;
        if (to.kind === 'trash' || to.kind === 'junk') leaves = true;
        else if (a.source == null) leaves = isRole('inbox') || (box.kind !== 'folder' && box.kind !== 'unified');
        else leaves = isFolder(a.source);
        break;
      }
    }
    if (leaves) page.total = Math.max(0, page.total - remove(page.items, hit));
  }

  function layDetail(c: Change, d: T.ThreadDetail) {
    const a = c.args;
    const whole = !!a.threadIds?.includes(conversationOf(d.thread));
    if (c.command === 'set_flags') {
      const some = new Set<number>(a.messageIds);
      if (!whole && !d.messages.some((m) => some.has(m.id))) return;
      const { seen, flagged } = a.change as T.FlagChange;
      for (const m of d.messages) {
        // A whole conversation is read message by message; unread or starred it is as one.
        if (seen != null && (some.has(m.id) || (whole && seen))) m.flags.seen = seen;
        if (flagged != null && some.has(m.id)) m.flags.flagged = flagged;
      }
      if (seen != null) d.thread.unreadCount = whole ? (seen ? 0 : Math.max(1, d.thread.unreadCount)) : d.messages.filter((m) => !m.flags.seen).length;
      if (flagged != null) d.thread.flagged = whole ? flagged : d.messages.some((m) => m.flags.flagged);
    } else if (whole) {
      if (c.command === 'mute_threads') d.thread.muted = a.muted;
      else if (c.command === 'snooze') d.thread.snoozedUntil = a.until;
      else if (c.command === 'set_label') d.thread.folderIds = a.add ? [...new Set([...d.thread.folderIds, a.folderId])] : d.thread.folderIds.filter((id) => id !== a.folderId);
    }
  }

  function draftOf(c: Change): T.Draft {
    return { id: c.args.id, data: copy(c.args.data), updatedAt: Math.floor(c.id / 1000), serverMessageId: null, localOnly: true };
  }

  /** The drafts with those that wait for the server. */
  function withWaiting(drafts: T.Draft[]): T.Draft[] {
    for (const c of changes) {
      if (!c.waiting || c.command !== 'save_draft') continue;
      const at = drafts.findIndex((d) => d.id === c.args.id);
      if (at < 0) drafts.unshift(draftOf(c));
      else drafts[at] = { ...drafts[at], data: copy(c.args.data), updatedAt: Math.floor(c.id / 1000) };
    }
    return drafts;
  }

  // ----- all together ---------------------------------------------------------------------------------------

  return {
    call: (async (command: string, given: Args = {}) => {
      // The interface may hand over its own live objects, which no database takes.
      const args = copy(given);
      if (command === 'load_bodies') return readBodies(args.ids);
      if (RULES[command]) return read(command, args);
      if (changedBy(command)?.length === 0 && !OVER.has(command)) return o.ask(command, args);
      return READ_ONLY.has(command) ? o.ask(command, args) : write(command, args);
    }) as Call,
    connected(resumed) {
      live = true;
      met = true;
      later = 0;
      greet();
      if (!resumed) {
        // Asked for before the events were heard: something may have happened in between.
        everythingOld();
        void ready.then(refreshShown);
      }
      void ready.then(replay);
      // What was kept showed at once; what will be looked at next is made ready now.
      if (rows.length) prepare(next);
    },
    reset() {
      everythingOld();
      void ready.then(refreshShown);
    },
    lost() {
      live = false;
    },
    touched,
    settingChanged(key, value) {
      const settings = memory.get('settings_get');
      if (!settings) return;
      (settings.value as Args)[key] = copy(value);
      save(settings);
    },
    waiting: () => changes.filter((c) => c.waiting).length,
    onWaiting(cb) {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    async clear(changesToo) {
      if (saving) clearTimeout(saving);
      saving = null;
      memory.clear();
      onDisk.clear();
      unsaved.clear();
      gone.clear();
      memorySize = 0;
      if (changesToo) changes = [];
      await o.disk?.clear(changesToo).catch(() => {});
    },
  };
}

/** Questions that are not kept: asked anew each time. */
const READ_ONLY = new Set([
  'discover', 'account_verify', 'sync_now', 'thread_refs', 'passages', 'message_source', 'message_save',
  'folder_export', 'folder_export_cancel', 'rule_matches', 'sender_threads', 'compose_reply', 'suggest_contacts', 'suggest_groups',
  'file_info', 'attachment_save', 'attachments_save_all', 'file_open', 'file_part_save', 'auto_reply_get', 'contacts_export',
  'contacts_duplicates', 'free_busy', 'ai_models', 'ai_test', 'app_info',
]);

// ----- small things ------------------------------------------------------------------------------------------------

const navigatorSaysOnline = () => typeof navigator === 'undefined' || navigator.onLine;

const kindOf = (e: unknown): string | null => (e && typeof e === 'object' && 'kind' in e ? String((e as { kind: unknown }).kind) : null);
/** The server was not reached, by the engine's word or the shell's; an engine's own trouble with a mail server is its answer. */
const isNetwork = (e: unknown) => kindOf(e) === 'network' && !!e && typeof e === 'object' && 'unsent' in e;

/** A list query with what is left out filled in, so that the same list has one key. */
function normal(q: T.ThreadQuery) {
  const f = q.filter ?? {};
  return {
    mailbox: q.mailbox,
    search: q.search || null,
    filter: [f.unread ? 1 : 0, f.starred ? 1 : 0, f.attachments ? 1 : 0, f.category ?? null],
    sort: q.sort ?? 'newest',
    messages: !!q.messages,
    offset: q.offset,
  };
}

function keyOf(command: string, args: Args): string {
  if (command === 'threads') return `threads ${JSON.stringify(normal(args.query))}`;
  return Object.keys(args).length ? `${command} ${JSON.stringify(args)}` : command;
}

/** What an answer is for on the screen: one list, one conversation; each count for itself. */
function slotOf(command: string, args: Args, key: string): string {
  return command === 'threads' && args.query.limit === 1 ? key : command;
}

function within<R>(promise: Promise<R>, ms: number): Promise<R | typeof LATE> {
  if (ms === Infinity) return promise;
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => resolve(LATE), ms);
    promise.then(resolve, reject).finally(() => clearTimeout(timer));
  });
}

function idle(): Promise<void> {
  return new Promise((resolve) => {
    if (typeof requestIdleCallback === 'function') requestIdleCallback(() => resolve(), { timeout: 3000 });
    else setTimeout(resolve, 150);
  });
}

function remove<R>(list: R[], goes: (item: R) => boolean): number {
  const before = list.length;
  const stay = list.filter((item) => !goes(item));
  list.splice(0, before, ...stay);
  return before - stay.length;
}

/** Answers are plain data; their texts are shared, not copied. */
function copy<R>(value: R): R {
  if (Array.isArray(value)) return value.map(copy) as R;
  if (!value || typeof value !== 'object') return value;
  const out: Args = {};
  for (const key in value) out[key] = copy(value[key]);
  return out as R;
}

/** Whether a draft is what was saved with `data`. */
const isDraft = (d: T.Draft, data: T.DraftInput) => same({ ...d.data, seen: null }, { ...data, seen: null });

/** About how much memory it takes. */
function sizeOf(value: unknown): number {
  if (typeof value === 'string') return value.length + 8;
  if (!value || typeof value !== 'object') return 8;
  let size = 16;
  for (const key in value) size += 8 + sizeOf((value as Args)[key]);
  return size;
}
