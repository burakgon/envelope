// The engine's commands over HTTP. Calls made in the same moment go as one request, and each is
// answered as its line arrives.
//
// Requests overtake each other on the way. So a change is sent when those before it are made: a
// star that is set and taken away again is gone. And what is asked after a change goes with it or
// after it: a conversation that was archived does not come back with the list. Within a request
// the server keeps the order. What only reads never waits for what only reads.
//
// An answer can get lost, and then nobody knows whether the change was made. So each has a key: the
// server remembers it for ten minutes and answers it again instead of doing it twice. That covers a
// browser that sends a request again by itself, and lets a change be asked for until it is answered.

import { WAITS, type Ask } from '../api/cache';
import { t } from '../i18n';
import { isFailure, lines, reach, send, signedInAgain, unreachable, type Failure } from './http';

/** Commands that change nothing (`read` in crates/envelope-api/src/commands.rs): safe to ask again. */
export const READS = new Set([
  'accounts', 'discover', 'account_verify', 'sync_now',
  'folders', 'threads', 'thread', 'message', 'load_bodies', 'thread_refs', 'passages', 'message_source', 'message_save', 'subscriptions',
  'folder_export', 'folder_export_cancel', 'rule_matches', 'sender_threads',
  'drafts', 'draft', 'compose_reply', 'outbox', 'suggest_contacts', 'suggest_groups', 'identities', 'vips',
  'file_info', 'attachment_save', 'attachments_save_all', 'file_open', 'file_part_save', 'settings_get', 'auto_reply_get',
  'crypto_settings_get', 'crypto_own_keys', 'crypto_export_public', 'crypto_export_secret', 'crypto_export_file', 'crypto_keys',
  'crypto_unlock', 'crypto_lock', 'crypto_compose_status', 'smime_certificates', 'smime_export', 'smime_export_file',
  'contact_books', 'contacts_list', 'contact_get', 'contacts_export', 'contacts_duplicates', 'contact_groups',
  'task_lists', 'tasks_query', 'tasks_due', 'task_get', 'task_subtasks',
  'calendars', 'occurrences', 'birthdays', 'event_detail', 'invite_info', 'proposal_info', 'free_busy',
  'ai_config', 'ai_presets', 'ai_models', 'ai_test',
]);

/** Changes that wait for another server or a file, not only for our own storage: they may take long. */
const SLOW = /^(account_(add|remove)|folder_(?!empty$)|unsubscribe$|draft_for_message$|file_import_|auto_reply_|crypto_(?!settings|set_)|smime_|calendar_(subscribe|refresh)$|(event|invite|proposal)_|task_list_)/;
/** Those of them that have nothing to do with any other. */
const APART = /^(account_add|folder_import$|unsubscribe$|file_import_|crypto_(open|lookup|import)|smime_import|calendar_(subscribe|refresh)$)/;

/** Changes only by the way: what the person asked for is something to read, and nothing is lost without an answer. */
const BY_THE_WAY = /^(crypto_(open|lookup)|draft_for_message|calendar_refresh)$/;

/** What a change is about: the first word of its name, and a message being written until it is sent. */
const kindOf = (command: string) => (/draft|send$/.test(command) ? 'draft' : command.split('_')[0]);

interface Waiting {
  command: string;
  args: string;
  low: boolean;
  /** Its place among all calls. */
  at: number;
  /** A change: what the server knows it by, however often it is sent. */
  key: string | null;
  /** Since when nobody knows whether it was made. */
  unsure: number;
  /** A change that takes its time: only others of its kind wait for it. */
  slow: boolean;
  /** A change that takes longer than it should: what only reads does not wait for it any more. */
  late: boolean;
  tries: number;
  resolve(value: unknown): void;
  reject(reason: unknown): void;
}

/** Whether `call` has to wait until the change `before` is made. */
function waitsFor(call: Waiting, before: Waiting): boolean {
  if (before.at > call.at) return false;
  if (!before.slow) return !!call.key || !before.late;
  return !!call.key && !APART.test(before.command) && kindOf(before.command) === kindOf(call.command);
}

interface Answer {
  id?: number;
  ok?: unknown;
  err?: { message: string; kind: string };
  /** A file the command made. */
  download?: string;
}

/** The server takes this many calls at once, and 1 MB; characters can take three bytes. */
const CALLS = 100;
const SIZE = 300_000;
/** Longer ones (a draft with pasted pictures) go by themselves. */
const LONG = 60_000;
/** While a command runs the server says something every 15 seconds. */
const QUIET = 40_000;
/** How often something is asked again that surely was not done; a change of which nothing is kept here gets some seconds more. */
const TRIES = 3;
const MORE_TRIES = 7;
/** The server remembers a key for ten minutes; a little less, for the way there. */
const REMEMBERED = 9.5 * 60_000;
/** How long a change of our own storage may hold up what only reads. */
const PATIENCE = 2000;

export interface Calls {
  ask: Ask;
  /** Calls not answered yet. */
  busy(): number;
  /** Changes not answered yet that would be lost with this page. */
  open(): number;
  /** The page is going away: what is still sent has to outlive it. */
  leaving(gone: boolean): void;
  /** It may be going away: what is sent now has to outlive it, too. */
  mayLeave(): void;
}

export function createCalls(download: (file: string) => void): Calls {
  /** In the order they were made. */
  let queue: Waiting[] = [];
  /** Changes under way, also those tried again in a moment. */
  const making = new Set<Waiting>();
  let last = 0;
  let busy = 0;
  let gone = false;
  /** Until then it may be going away. */
  let uncertain = 0;
  let called = false;
  /** Ends the pauses of those that wait to ask again. */
  const pauses = new Set<() => void>();
  reach.on((online) => online && wakeAll());
  // After everything the page is doing right now, but before it waits for anything.
  const { port1, port2 } = new MessageChannel();
  port1.onmessage = flush;

  function soon() {
    // Of a page that goes away nothing more is run after what it is doing right now.
    if (gone) return flush();
    if (called || !queue.length) return;
    called = true;
    port2.postMessage(0);
  }

  const wakeAll = () => [...pauses].forEach((wake) => wake());
  const pause = (ms: number) =>
    new Promise<void>((resolve) => {
      const wake = () => {
        clearTimeout(timer);
        pauses.delete(wake);
        resolve();
      };
      const timer = setTimeout(wake, ms);
      pauses.add(wake);
    });

  /** Sends what has nothing to wait for. */
  function flush() {
    called = false;
    const calls = queue;
    queue = [];
    if (gone) {
      // No time for one after the other.
      split(calls).forEach(go);
      return;
    }
    const before = [...making];
    const free: Waiting[] = [];
    const low: Waiting[] = [];
    const alone: Waiting[] = [];
    // One request: changes, and what was asked after them. (What was asked before them does not
    // belong there, the server would make the changes wait for it.)
    const changes: Waiting[] = [];
    const after: Waiting[] = [];
    let size = 0;
    for (const call of calls) {
      const holding = before.filter((b) => waitsFor(call, b));
      const joins = !call.low && !call.slow && call.args.length <= LONG && changes.length + after.length < CALLS && size + call.args.length <= SIZE;
      if (holding.length || (changes.length && !joins)) {
        queue.push(call);
        if (!call.key) continue;
        before.push(call);
        // What waits for something slow is slow.
        call.slow ||= holding.some((b) => b.slow);
      } else if (call.slow) {
        before.push(call);
        alone.push(call);
      } else if (call.key || changes.length) {
        (call.key ? changes : after).push(call);
        size += call.args.length;
      } else (call.low ? low : free).push(call);
    }
    [...split(free), ...split(low), ...split(alone, 1), [...changes, ...after]].forEach(go);
  }

  /** Requests of a size that the server takes. */
  function split(calls: Waiting[], most = CALLS): Waiting[][] {
    const parts: Waiting[][] = [];
    let part: Waiting[] | null = null;
    let size = 0;
    for (const call of calls) {
      if (call.args.length > LONG) {
        parts.push([call]);
        continue;
      }
      if (!part || part.length >= most || size + call.args.length > SIZE) {
        parts.push((part = []));
        size = 0;
      }
      part.push(call);
      size += call.args.length;
    }
    return parts;
  }

  function go(batch: Waiting[]) {
    if (!batch.length) return;
    const changes = batch.filter((call) => call.key);
    if (changes.length) {
      for (const call of changes) {
        making.add(call);
        call.late = false;
      }
      setTimeout(() => {
        for (const call of changes) call.late = true;
        soon();
      }, PATIENCE);
    }
    void (batch.length === 1 ? one(batch[0]) : many(batch));
  }

  /** Sends a request that is given up when the server falls silent. */
  async function post(path: string, raw: string, { low, key }: { low: boolean; key?: string | null }, read: (res: Response, alive: () => void) => Promise<void>) {
    const abort = new AbortController();
    // Long bodies take their time to be sent.
    const patience = QUIET + raw.length / 50;
    let quiet = setTimeout(() => abort.abort(), patience);
    const alive = () => {
      clearTimeout(quiet);
      quiet = setTimeout(() => abort.abort(), QUIET);
    };
    try {
      const res = await send(path, {
        raw,
        headers: key ? { 'idempotency-key': key } : {},
        signal: abort.signal,
        priority: low ? 'low' : 'auto',
        // Browsers let a page that goes away send 64 KB more.
        keepalive: (gone || performance.now() < uncertain) && raw.length < 20_000,
      });
      alive();
      await read(res, alive);
    } catch (e) {
      if (isFailure(e)) throw e;
      reach.set(false);
      throw unreachable();
    } finally {
      clearTimeout(quiet);
    }
  }

  function settle(call: Waiting, answer: Answer) {
    if (answer.err) {
      call.reject(answer.err);
      return;
    }
    if (answer.download) download(answer.download);
    call.resolve(answer.ok);
  }

  async function one(call: Waiting) {
    try {
      await post(`/api/call/${call.command}`, call.args, call, async (res, alive) => {
        let text = '';
        for await (const line of lines(res, alive)) text += line;
        settle(call, JSON.parse(text));
      });
    } catch (e) {
      void again(call, e as Failure);
    }
  }

  async function many(calls: Waiting[]) {
    const open = new Map(calls.map((call, id) => [id, call]));
    let failure = unreachable();
    try {
      const body = calls.map((c, id) => `{"id":${id},${c.key ? `"key":${JSON.stringify(c.key)},` : ''}"command":${JSON.stringify(c.command)},"args":${c.args}}`).join(',');
      await post('/api/call', `{"calls":[${body}]}`, { low: calls[0].low }, async (res, alive) => {
        for await (const line of lines(res, alive)) {
          if (!line.trim()) continue;
          const answer: Answer = JSON.parse(line);
          const call = open.get(answer.id!);
          if (!call) continue;
          open.delete(answer.id!);
          settle(call, answer);
        }
      });
    } catch (e) {
      failure = e as Failure;
    }
    for (const call of open.values()) void again(call, failure);
  }

  /** A call that failed, or without an answer: what came of it, or another try. */
  async function again(call: Waiting, failure: Failure) {
    // The cache keeps these when they do not get through, also for when this page is gone.
    const kept = WAITS.has(call.command);
    if (failure.kind === 'signedOut') {
      const back = signedInAgain();
      // Nobody waits for it: they are told the same.
      making.delete(call);
      soon();
      if (kept) {
        back.catch(() => {});
        call.reject(failure);
        return;
      }
      try {
        await back;
      } catch (e) {
        call.reject(e);
        return;
      }
      enqueue(call);
      return;
    }
    const lost = failure.kind === 'network';
    if (!lost && failure.kind !== 'tooMany') {
      call.reject(failure);
      return;
    }
    if (lost && call.key && !failure.unsent && !BY_THE_WAY.test(call.command)) call.unsure ||= Date.now();
    call.tries++;
    if (call.unsure && !kept) {
      // It may have been made. Asked with its key the server says so, for as long as it knows.
      if (Date.now() - call.unsure > REMEMBERED) {
        call.reject({ kind: 'unsure', message: t(call.command === 'send' ? 'cloud.unsureSent' : 'cloud.unsure') });
        return;
      }
    } else if (call.unsure || call.tries >= (call.key && !kept ? MORE_TRIES : TRIES) || !navigator.onLine) {
      call.reject(lost ? unreachable(!!call.key && !call.unsure) : failure);
      return;
    }
    await pause(Math.min((lost ? 250 : 1500) * 3 ** (call.tries - 1), 5000));
    enqueue(call);
  }

  function enqueue(call: Waiting) {
    // A page that goes away has no next moment.
    if (gone) {
      go([call]);
      return;
    }
    making.delete(call);
    queue.push(call);
    // One that is sent again has its old place.
    if (queue.length > 1 && queue[queue.length - 2].at > call.at) queue.sort((a, b) => a.at - b.at);
    soon();
  }

  return {
    ask: <T>(command: string, args: Record<string, unknown> = {}, low = false, key?: string) => {
      busy++;
      const text = JSON.stringify(args);
      const change = !READS.has(command);
      const call = {
        command,
        args: text,
        low,
        at: ++last,
        key: change ? (key ?? crypto.randomUUID()) : null,
        unsure: 0,
        slow: change && (text.length > LONG || SLOW.test(command)),
        late: false,
        tries: 0,
      } as Waiting;
      return new Promise<T>((resolve, reject) => {
        Object.assign(call, { resolve, reject });
        enqueue(call);
      }).finally(() => {
        busy--;
        making.delete(call);
        soon();
      });
    },
    busy: () => busy,
    open: () => [...making, ...queue].filter((call) => call.key && !WAITS.has(call.command) && !BY_THE_WAY.test(call.command)).length,
    mayLeave: () => (uncertain = performance.now() + 2000),
    leaving: (going) => {
      gone = going;
      if (!gone) return;
      flush();
      wakeAll();
    },
  };
}
