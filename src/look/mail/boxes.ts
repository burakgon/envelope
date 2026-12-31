// Where the letters are. What lies in a place is asked for once and kept, so that going back there takes no time, and it is
// asked for again whenever something has changed. What one does is seen at once: until the answer to it is here, it is held
// against whatever an older answer still says.
import { api } from '../../lib/api';
import type { Account, Folder, FolderRole, ListFilter, Mailbox, MessageView, MoveTarget, OutboxItem, SortOrder, ThreadSummary, ToastStep, UndoToken } from '../../lib/api/types';
import { t } from '../../lib/i18n';
import { mail } from '../../lib/stores/mail.svelte';
import { errorMessage, outOfReach, toasts } from '../../lib/stores/toasts.svelte';
import { ui } from '../../lib/stores/ui.svelte';
import { previewText } from '../../lib/utils/format';
import { net } from '../net';
import { DAY3, account, accounts, clock, date3, dayOf, minOf, moment, people, person, type Bundle, type Id, type Letter } from '../world';

export type Box = 'inbox' | 'later' | 'starred' | 'sent' | 'archive' | 'trash' | 'spam' | 'drafts' | 'folder' | 'vip' | 'all' | 'waits' | 'find';
export interface When { day: number; min: number; name: string }
/** What one opens seldom: one row in the sidebar for all of it, and this is the one that is open. */
export interface Shelf { key: string; name: string; to?: Id; folder?: Folder }
export const shelf: Shelf = { key: 'drafts', name: '' };

// ---------- A letter ----------

const known = new Map<Id, Letter>();
const roleOf = (id: number) => mail.folderById.get(id)?.role ?? null;
/** One's own folder it lies in, if it does. */
export const folderOf = (l: Letter) => l.row.folderIds.map((id) => mail.folderById.get(id)).find((f) => f && !f.role && f.kind !== 'label');
/** Its time as a list says it that is ordered by days, and as one says it that isn't. */
const atOf = (l: Letter) => (l.day > -7 ? clock(l.min) : date3(l.day));
export const short = (l: Letter) => (l.day >= 0 ? clock(l.min) : l.day > -7 ? DAY3[(new Date(l.row.lastDate).getDay() + 6) % 7] : date3(l.day));
/** What one sees of it in a list. It is written anew only when that has changed. */
const face = (l: Letter) => `${l.who} ${l.also?.join()} ${l.subject} ${l.first} ${l.at} ${l.many} ${l.unread} ${l.ear} ${l.mute} ${l.clip} ${l.invite} ${l.high} ${l.goes}`;
const faces = new WeakMap<Letter, string>();
/** Which of them look different since they were last asked. */
export const looks = (l: Letter) => faces.get(l) ?? '';
const idOf = (row: ThreadSummary) => `${row.threadId == null ? '' : 'm'}${row.id}`;
export function letterOf(row: ThreadSummary, asked = Infinity): Letter {
  const id = idOf(row);
  const l = known.get(id) ?? ({ id } as Letter);
  const to = String(row.accountId);
  const last = row.lastSender ?? row.participants.at(-1) ?? null;
  const who = [...new Set([last, ...[...row.participants].reverse()].filter((a) => a && !mail.meEmails.has(a.email.toLowerCase())).map((a) => person(a, a === last ? row.category : undefined, to)))];
  const mine = !who.length;
  if (mine) who.push(...new Set((row.to ?? []).map((a) => person(a, undefined, to))));
  l.row = row;
  l.who = who[0] ?? 'you';
  l.also = who.length > 1 ? who.slice(1) : undefined;
  l.mine = mine;
  l.subject = row.subject || t('common.noSubject');
  l.first = previewText(row.snippet);
  l.day = dayOf(row.lastDate);
  l.min = minOf(row.lastDate);
  l.at = atOf(l);
  l.many = row.messageCount;
  l.to = to;
  l.clip = row.hasAttachments;
  l.invite = row.isInvite;
  l.high = !!row.important;
  l.unread = row.unreadCount > 0;
  l.ear = row.flagged;
  l.mute = row.muted;
  l.until = row.snoozedUntil ?? undefined;
  l.box = lies(row);
  l.shelf = undefined;
  for (const h of holds) if (h.l === l && newer(h, asked)) Object.assign(l, h.to);
  known.set(id, l);
  faces.set(l, face(l));
  return l;
}
/** Where a conversation is, by its folders. */
function lies(row: ThreadSummary): Box {
  if (row.snoozedUntil) return 'later';
  const all = new Set(row.folderIds.map(roleOf));
  for (const [role, box] of [['inbox', 'inbox'], ['junk', 'spam'], ['trash', 'trash']] as const) if (all.has(role)) return box;
  if (row.localDraftId != null || (all.has('drafts') && row.draftCount >= row.messageCount)) return 'drafts';
  if (row.folderIds.some((id) => mail.folderById.get(id) && !roleOf(id) && mail.folderById.get(id)!.kind !== 'label')) return 'folder';
  if (all.has('sent') && !row.participants.some((a) => !mail.meEmails.has(a.email.toLowerCase()))) return 'sent';
  return 'archive';
}
/** Something that is written, and goes out by itself. */
function outgoing(o: OutboxItem): Letter {
  const id = `o${o.id}`;
  const l = known.get(id) ?? ({ id } as Letter);
  const to = String(o.accountId);
  const [who = 'you', ...also] = o.to.map((a) => person(a, undefined, to));
  const row: ThreadSummary = { id: -1e9 - o.id, accountId: o.accountId, subject: o.subject, snippet: o.error ?? '', lastDate: o.sendAt, messageCount: 1, unreadCount: 0, flagged: false, hasAttachments: false, draftCount: 0, participants: [], lastSender: null, folderIds: [], category: 'people', isInvite: false, muted: false, snoozedUntil: null };
  Object.assign(l, { row, who, also: also.length ? also : undefined, mine: true, subject: o.subject || t('common.noSubject'), first: o.error ? errorMessage(o.error) : '', day: dayOf(o.sendAt), min: minOf(o.sendAt), many: 1, to, goes: true, until: o.sendAt, box: 'later', outbox: o });
  l.at = clock(l.min);
  known.set(id, l);
  faces.set(l, face(l));
  return l;
}
/** The days have moved on: what came today came yesterday. */
export function turnDay() {
  for (const l of known.values()) {
    const at = l.row.lastDate;
    l.day = dayOf(at);
    l.at = atOf(l);
    faces.set(l, face(l));
  }
}
/** One of them by its name, if it was ever seen here. */
export const byId = (id: Id) => known.get(id) ?? null;
export const byThread = (id: number) => known.get(String(id)) ?? null;
/** From somewhere else in the app: a conversation nobody has listed yet. */
export async function fetch(thread: number): Promise<Letter | null> {
  const l = byThread(thread);
  if (l) return l;
  try {
    return letterOf((await api.thread(thread)).thread);
  } catch (e) {
    // As from a notification that nobody pressed until now.
    const gone = (e as { kind?: string } | null)?.kind === 'notFound';
    toasts.error(gone ? t('look.letter.gone') : errorMessage(e));
    return null;
  }
}

// ---------- What is in it ----------

/** The last ones that were open, so that going back to them takes no time. */
const lately: Letter[] = [];
const KEEP = 40;
/** What its messages were when they were asked for. */
const state = (l: Letter) => `${l.row.messageCount} ${l.row.lastDate} ${l.row.draftCount}`;
const asked = new Map<Letter, { state: string; got: Promise<void> }>();
const tells = new Map<Letter, Set<() => void>>();
/** Its messages come into `l.messages`, those that aren't here yet a little later. `then` hears of it each time. */
/** `then` = null: nobody has asked for it yet, and nobody has to hear if it doesn't come. */
export function read(l: Letter, then: (() => void) | null = () => {}): Promise<void> {
  if (l.outbox) return written(l).then(then);
  const was = asked.get(l);
  let all = tells.get(l);
  if (!all) tells.set(l, (all = new Set()));
  if (then) all.add(then);
  if (was?.state === state(l)) return was.got.finally(() => then && tells.get(l)?.delete(then));
  const tell = () => tells.get(l)?.forEach((f) => f());
  const now = state(l);
  const got = (async () => {
    try {
      const d = await (l.row.threadId == null ? api.thread(l.row.id) : api.message(l.row.id));
      const old = new Map(l.messages?.map((m) => [m.id, m]));
      l.messages = d.messages.map((m) => (m.body ? m : { ...m, body: old.get(m.id)?.body ?? null }));
      l.whole = d.conversation && d.conversation.messageCount > 1 ? d.conversation : undefined;
      // What it asks for stands before what it says, so it is known before anybody reads. Nobody waits long for it.
      await Promise.race([wants(l), new Promise((r) => setTimeout(r, 700))]);
      tell();
      // A long conversation comes in parts, the newest first: a server gives out only so much at once.
      const missing = l.messages.filter((m) => !m.body && !m.tooLarge).map((m) => m.id);
      if (!missing.length) l.lacks = false;
      for (let end = missing.length; end > 0; end -= 100) {
        const more = new Map((await api.loadBodies(missing.slice(Math.max(0, end - 100), end))).map((m) => [m.id, m]));
        l.messages = l.messages!.map((m) => more.get(m.id) ?? m);
        l.lacks = false;
        tell();
      }
    } catch (e) {
      asked.delete(l);
      // Not all of it was ever on this device, and nobody can be asked for it right now.
      if (outOfReach(e)) (l.lacks = true), tell();
      // Gone in the meantime: whoever lists it will say so.
      else if ((e as { kind?: string })?.kind !== 'notFound' && tells.get(l)?.size) toasts.error(t('mail.downloadFailed', { error: errorMessage(e) }));
    }
  })();
  asked.set(l, { state: now, got });
  const i = lately.indexOf(l);
  if (i >= 0) lately.splice(i, 1);
  // What was only fetched ahead goes before what one has really looked at.
  lately.splice(then ? lately.length : Math.max(0, lately.length - 12), 0, l);
  for (const x of lately.splice(0, Math.max(0, lately.length - KEEP))) asked.delete(x), (x.messages = undefined);
  return got.finally(() => then && tells.get(l)?.delete(then));
}
/** What it had is gone, and something else is in its place. That may have to come into the list first. */
export async function anew(l: Letter) {
  const was = l.row.id;
  const again = () => (asked.delete(l), (l.messages = undefined), read(l));
  await again();
  for (let i = 0; i < 25 && !l.messages && l.row.id === was; i++) await new Promise((r) => setTimeout(r, 100));
  if (!l.messages && l.row.id !== was) await again();
}
const wanted = new Map<Letter, Promise<void>>();
/** Reads whether a letter asks for a time, and for which. */
export async function wants(l: Letter): Promise<void> {
  if (l.asks) return;
  const by = l.messages?.findLast((x) => x.calendarMethod === 'REQUEST' || x.calendarMethod === 'CANCEL' || x.calendarMethod === 'COUNTER');
  if (by && !wanted.has(l)) wanted.set(l, (by.calendarMethod === 'COUNTER' ? counter(l, by.id) : invitation(l, by.id)).finally(() => wanted.delete(l)));
  await wanted.get(l);
}
/** What a letter asks one for: that is written in a file for calendars, which the app reads. */
async function invitation(l: Letter, message: number): Promise<void> {
  try {
    const v = await api.calendar.invite(message);
    const day = dayOf(v.start);
    const last = v.allDay ? dayOf(v.end - 1) : dayOf(v.end - 1);
    const by = v.organizer ? person(v.organizer, undefined, l.to) : l.who;
    const who = [...new Set([by, ...v.attendees.map((a) => person(a, undefined, l.to))])].filter((x) => x !== 'you');
    l.asks = {
      id: `i${v.uid}`, uid: v.uid, message, info: v, day, who, title: v.summary || t('common.noSubject'), letter: l.id,
      from: v.allDay ? 0 : minOf(v.start), to: v.allDay ? 1440 : minOf(v.start) + Math.round((v.end - v.start) / 6e4), allDay: v.allDay, until: last > day ? last : undefined,
      place: v.location && v.location.trim() !== v.conferenceUrl ? v.location : undefined, link: v.conferenceUrl ?? undefined, note: v.description ?? undefined,
      maybe: v.myStatus === 'tentative', no: v.myStatus === 'declined', gone: v.method === 'CANCEL', open: !v.myStatus || v.myStatus === 'needsAction',
    };
  } catch {
    // The file can't be read. The letter still says what it says.
  }
}
/** Somebody who is invited asks for another time. */
async function counter(l: Letter, message: number): Promise<void> {
  try {
    const v = await api.calendar.proposal(message);
    const day = dayOf(v.start);
    const last = dayOf(v.end - 1);
    l.asks = {
      id: `i${v.uid}`, uid: v.uid, message, counter: v, day, who: [person(v.attendee, undefined, l.to)], title: v.summary || t('common.noSubject'), letter: l.id,
      from: v.allDay ? 0 : minOf(v.start), to: v.allDay ? 1440 : minOf(v.start) + Math.round((v.end - v.start) / 6e4), allDay: v.allDay, until: last > day ? last : undefined, open: v.state === 'open',
      info: { method: 'COUNTER', uid: v.uid, summary: v.summary, start: v.start, end: v.end, allDay: v.allDay, location: null, description: v.comment, organizer: null, attendees: [v.attendee], myStatus: null, eventId: v.eventId, conferenceUrl: null, recurring: false, canPropose: false },
    };
  } catch {
    // The file can't be read. The letter still says what it says.
  }
}
/** What one may open next is here before one does. */
export const ahead = (some: (Letter | null | undefined)[]) => net.on && some.forEach((l) => l && !l.goes && !l.messages && l.box !== 'drafts' && l.row.id > 0 && void read(l, null));

// ---------- What one has done to it, as long as no answer knows of it ----------

type Change = Partial<Pick<Letter, 'unread' | 'ear' | 'mute' | 'until' | 'box' | 'shelf' | 'waits'>>;
interface Hold { l: Letter; to: Change; was: Change; /** When it was done. Whatever was asked before that says something old. */ done: number }
let holds: Hold[] = [];
/** Counts what was asked and what was done, in one row. */
let tick = 0;
const newer = (h: Hold, asked: number) => h.done > asked;
function hold(l: Letter, to: Change): Hold {
  const was: Change = {};
  for (const k of Object.keys(to) as (keyof Change)[]) (was as Record<string, unknown>)[k] = l[k];
  const h: Hold = { l, to, was, done: Infinity };
  holds.push(h);
  Object.assign(l, to);
  faces.set(l, face(l));
  return h;
}
function done(all: Hold[]) {
  for (const h of all) h.done = ++tick;
  renew();
}
/** It did not work: everything is as it was. */
function failed(all: Hold[], e: unknown) {
  holds = holds.filter((h) => !all.includes(h));
  for (const h of all) Object.assign(h.l, h.was), faces.set(h.l, face(h.l));
  toasts.error(errorMessage(e));
  renew();
  onchange();
}
/** Something one has done isn't done yet. */
export const busy = () => holds.some((h) => h.done === Infinity);
/** Those that every list knows about by now. */
function forget() {
  const oldest = Math.min(counted, ...[...piles.values()].filter((p) => p.here).map((p) => p.asked));
  holds = holds.filter((h) => h.done > oldest);
}
/** One after the other for the same letter, whatever takes how long. */
const lines = new WeakMap<Letter, Promise<unknown>>();
function queue(all: Letter[], f: () => Promise<unknown>) {
  const before = Promise.all(all.map((l) => lines.get(l)));
  const p = before.then(f, f);
  for (const l of all) lines.set(l, p);
  return p;
}
const ids = (all: Letter[]) => {
  const one = all[0].row.threadId != null;
  return { one, ids: all.map((l) => l.row.id), threads: [...new Set(all.map((l) => l.row.threadId ?? l.row.id))] };
};
/** Several of them together, if they are done at the same time. */
function gather<T>(f: (all: T[]) => void, wait = 24) {
  let all: T[] = [];
  let timer = 0;
  return (x: T) => {
    all.push(x);
    clearTimeout(timer);
    timer = window.setTimeout(() => {
      const now = all;
      all = [];
      f(now);
    }, wait);
  };
}
function sorts<T>(all: T[], key: (x: T) => string) {
  const out = new Map<string, T[]>();
  for (const x of all) out.set(key(x), [...(out.get(key(x)) ?? []), x]);
  return [...out.values()];
}

interface Going { l: Letter; h: Hold; source: number | null; target: MoveTarget; trip?: Trip; back?: Hold }
/** What went together comes back together: there is one way back for all of them. */
interface Trip { all: Going[]; token: Promise<UndoToken | null> }
const targets: Partial<Record<Box, MoveTarget>> = { inbox: { kind: 'inbox' }, archive: { kind: 'archive' }, trash: { kind: 'trash' }, spam: { kind: 'junk' } };
const goes = gather<Going>((all) => {
  for (const some of sorts(all, (g) => `${g.source} ${JSON.stringify(g.target)} ${g.l.row.threadId == null}`)) {
    const trip: Trip = { all: some, token: Promise.resolve(null) };
    for (const g of some) g.trip = trip;
    trip.token = queue(some.map((g) => g.l), async () => {
      const { one, ids: which } = ids(some.map((g) => g.l));
      try {
        const token = await (one ? api.moveMessages : api.moveThreads)(which, some[0].source, some[0].target);
        done(some.map((g) => g.h));
        return token;
      } catch (e) {
        failed(some.map((g) => g.h), e);
        return null;
      }
    }) as Promise<UndoToken | null>;
  }
});
const comeBack = gather<Going>((all) => {
  for (const some of sorts(all, (g) => String(all.findIndex((x) => x.trip === g.trip)))) {
    const { trip } = some[0];
    void queue(some.map((g) => g.l), async () => {
      const token = await trip!.token;
      const here = some.map((g) => g.back!);
      try {
        if (token && some.length === trip!.all.length) await api.undo(token);
        else if (token) {
          const { one, ids: which } = ids(some.map((g) => g.l));
          const box = some[0].h.was.box!;
          await (one ? api.moveMessages : api.moveThreads)(which, null, some[0].source !== null && !targets[box] ? { kind: 'folder', id: some[0].source } : targets[box] ?? { kind: 'archive' });
        }
        done(here);
      } catch (e) {
        failed(here, e);
      }
    });
  }
}, 60);
/** The folder it is taken out of: the one that one looks at. */
function sourceOf(l: Letter): number | null {
  if (at === 'folder') return shelf.folder?.id ?? null;
  const role = ROLES[at];
  return role ? (mail.roleFolder(l.row.accountId, role)?.id ?? null) : null;
}
/** Into another place. Gives back where it was, and how it gets there again. */
export function move(l: Letter, to: Box, into?: Shelf) {
  const was = l.box;
  if (l.row.localDraftId != null) return local(l);
  const h = hold(l, { box: to, shelf: into?.key, ...(was === 'later' ? { until: undefined } : {}) });
  const until = h.was.until;
  const g: Going = { l, h, source: sourceOf(l), target: into?.folder ? { kind: 'folder', id: into.folder.id } : targets[to]! };
  // Whoever has put it aside takes it from there first.
  if (was === 'later') void queue([l], () => api.snooze(ids([l]).threads, null).catch(() => {}));
  goes(g);
  return {
    was,
    back: () => {
      g.back = hold(l, h.was);
      comeBack(g);
      if (was === 'later' && until) void queue([l], () => api.snooze(ids([l]).threads, until).catch(() => {}));
    },
    /** The way back for another window. */
    step: async (): Promise<ToastStep | null> => {
      while (!g.trip) await new Promise((r) => setTimeout(r, 12));
      const token = await g.trip.token;
      return token && { kind: 'moves', tokens: [token] };
    },
  };
}
/** Something one has begun to write, and that is only on this computer. */
function local(l: Letter) {
  const h = hold(l, { box: 'trash' });
  const id = l.row.localDraftId!;
  const gone = api.draft(id).then(async (d) => (await api.deleteDraft(id), done([h]), d));
  gone.catch((e) => failed([h], e));
  return { was: 'drafts' as Box, back: () => void gone.then(async (d) => (await api.saveDraft(null, d.data, false), done([hold(l, h.was)]))), step: async (): Promise<ToastStep | null> => null };
}
/** For good. */
export async function destroy(all: Letter[]) {
  const some = all.map((l) => hold(l, { box: 'trash', shelf: 'gone' }));
  try {
    const { one, ids: which } = ids(all);
    await (one ? api.deleteMessagesForever(which) : api.deleteForever(which));
    done(some);
  } catch (e) {
    failed(some, e);
  }
}
/** What goes out by itself is read out of the draft it was written as. */
async function written(l: Letter) {
  const id = l.outbox!.draftId;
  if (l.messages || id == null) return void (l.messages ??= []);
  try {
    const { data: d } = await api.draft(id);
    const from = d.from ?? mail.identities.find((x) => x.id === d.identityId) ?? null;
    l.messages = [{
      id: -1e9 - l.outbox!.id, threadId: l.row.id, accountId: d.accountId, folderIds: [], messageId: null, inReplyTo: null, references: [], subject: d.subject,
      from: from && { name: from.name, email: from.email }, to: d.to, cc: d.cc, bcc: d.bcc, replyTo: [], date: l.outbox!.sendAt,
      flags: { seen: true, flagged: false, answered: false, draft: false, forwarded: false }, snippet: '', size: 0, hasAttachments: d.attachments.length > 0,
      attachments: [], body: { html: d.html, text: d.text ?? null }, unsubscribe: null, calendarMethod: null, isAuto: false,
    } as unknown as MessageView];
  } catch {
    l.messages = [];
  }
}
/** Another number for the same letter: it was queued anew. */
const follows = (l: Letter, id: number) => known.set(`o${id}`, l);
/** It goes out at another hour. */
function goesAt(l: Letter, until: number) {
  const h = hold(l, { until });
  const set = (x: Hold) => queue([l], async () => {
    try {
      const draft = await api.cancelSend(l.outbox!.id);
      if (draft === null) throw { kind: 'invalid', message: t('outbox.alreadySent') };
      const d = await api.draft(draft);
      const id = await api.send(draft, { ...d.data, seen: d.updatedAt }, 0, x.to.until!, crypto.randomUUID());
      follows(l, id);
      l.outbox = { ...l.outbox!, id, sendAt: x.to.until! };
      done([x]);
    } catch (e) {
      failed([x], e);
    }
  });
  void set(h);
  return { was: l.box, back: () => void set(hold(l, h.was)), step: async (): Promise<ToastStep | null> => null };
}
/** It doesn't wait any longer. */
export async function sendNow(l: Letter) {
  const wrong = l.outbox?.state === 'failed' || l.outbox?.state === 'unsure';
  try {
    await api.retrySend(l.outbox!.id);
    toasts.show(t(wrong ? 'outbox.retrying' : 'outbox.sendingNow'));
  } catch (e) {
    toasts.error(errorMessage(e));
  }
}
/** One wants to know no longer whether somebody answers, or asks again then. Gives back how it is as before. */
export function remind(l: Letter, w: When | null) {
  const { threads } = ids([l]);
  const set = (x: Hold, change: Parameters<typeof api.setFollowUp>[1]) => void queue([l], () => api.setFollowUp(threads, change).then(() => done([x]), (e) => failed([x], e)));
  set(hold(l, { waits: false }), w ? { kind: 'remindAt', at: moment(w.day, w.min) } : { kind: 'done' });
  return () => set(hold(l, { waits: true }), { kind: 'due' });
}
/** It comes back then, or (without a time) it is there again now. */
export function rest(l: Letter, w: When | null) {
  if (l.outbox && w) return goesAt(l, moment(w.day, w.min));
  const until = w ? moment(w.day, w.min) : undefined;
  const h = hold(l, { until, box: until ? 'later' : 'inbox' });
  const set = (x: Hold) => queue([l], () => api.snooze(ids([l]).threads, x.to.until ?? null).then(() => done([x]), (e) => failed([x], e)));
  const sets = set(h);
  return { was: h.was.box!, back: () => void set(hold(l, h.was)), step: async (): Promise<ToastStep | null> => (await sets, h.done < Infinity ? { kind: 'snooze', threadIds: ids([l]).threads } : null) };
}
/** When what one has put aside comes back. */
export const back = {
  get: (l: Letter): When | undefined => (l.until ? { day: dayOf(l.until), min: minOf(l.until), name: '' } : undefined),
  has: (l: Letter) => !!l.until,
};
const flags = gather<Hold>((all) => {
  for (const some of sorts(all, (h) => `${h.to.unread} ${h.to.ear} ${h.l.row.threadId == null}`)) {
    const { one, ids: which } = ids(some.map((h) => h.l));
    const { unread, ear } = some[0].to;
    const change = { ...(unread === undefined ? {} : { seen: !unread }), ...(ear === undefined ? {} : { flagged: ear }) };
    void queue(some.map((h) => h.l), () => (one ? api.setFlags([], which, change) : api.setFlags(which, [], change)).then(() => done(some), (e) => failed(some, e)));
  }
});
export const flag = (l: Letter, to: Pick<Change, 'unread' | 'ear'>) => {
  const h = hold(l, to);
  // Its messages know it, too: whoever comes back to it sees what is new then, and not what was.
  const all = l.messages?.filter((m) => !m.flags.draft) ?? [];
  if (to.unread !== undefined) for (const m of to.unread ? all.slice(-1) : all) m.flags.seen = !to.unread;
  // What is only on this computer has nowhere else to say it.
  if (l.row.id > 0) flags(h);
  else h.done = 0;
};
/** All of these are read. */
export function readThese(all: Letter[]) {
  const some = all.filter((l) => l.unread);
  if (!some.length) return null;
  for (const l of some) flag(l, { unread: false });
  return { n: some.length, back: () => some.forEach((l) => flag(l, { unread: true })) };
}
/** Everything in a place is read, also what is further down than anybody has looked. */
export async function readAll(b: Box) {
  const seen = of(b).filter((l) => l.unread);
  const mine = seen.map((l) => hold(l, { unread: false }));
  onchange();
  try {
    const all = await Promise.all(pile(b, part(b)).sources.map((s) => api.markRead(s.ask.mailbox, s.ask.filter ?? {}, s.ask.search || null, !ui.settings.conversationView)));
    done(mine);
    const n = all.reduce((x, d) => x + d.threads, 0);
    const which = all.flatMap((d) => d.messageIds);
    if (!n) return null;
    return {
      n,
      back: () => {
        const again = seen.map((l) => hold(l, { unread: true }));
        api.setFlags([], which, { seen: false }).then(() => done(again), (e) => failed(again, e));
      },
    };
  } catch (e) {
    failed(mine, e);
    return null;
  }
}
/** Everything in a bundle is put away, however much there is. */
export function sweep(k: keyof typeof BUNDLES, seen: Letter[], many: number) {
  const mine = seen.map((l) => hold(l, { box: 'archive', unread: false }));
  const p = pile('inbox', BUNDLES[k]);
  const trips: Promise<{ tokens: UndoToken[]; read: number[] }> = (async () => {
    const tokens: UndoToken[] = [];
    const read: number[] = [];
    try {
      for (const { ask } of p.sources) {
        const one = !ui.settings.conversationView;
        const marked = await api.markRead(ask.mailbox, ask.filter ?? {}, ask.search || null, one);
        read.push(...marked.messageIds);
        const refs = await api.threadRefs(ask.mailbox, ask.filter ?? {}, ask.search || null, one);
        for (const some of sorts(refs, (x) => String(x.accountId))) tokens.push(await (one ? api.moveMessages : api.moveThreads)(some.map((x) => x.id), mail.roleFolder(some[0].accountId, 'inbox')?.id ?? null, { kind: 'archive' }));
      }
      done(mine);
    } catch (e) {
      failed(mine, e);
    }
    return { tokens, read };
  })();
  return {
    n: Math.max(many, seen.length),
    back: () => {
      const again = mine.map((h) => hold(h.l, h.was));
      void trips.then(async ({ tokens, read }) => {
        try {
          for (const x of tokens) await api.undo(x);
          if (read.length) await api.setFlags([], read, { seen: false });
          done(again);
        } catch (e) {
          failed(again, e);
        }
      });
    },
  };
}
/** Everything in a place goes somewhere else, also what is further down than anybody has looked. */
export async function wholly(b: Box, to: Box, into?: Shelf) {
  const p = pile(b, part(b));
  const target: MoveTarget = into?.folder ? { kind: 'folder', id: into.folder.id } : targets[to]!;
  const mine = p.letters.filter((l) => belongs(l, b)).map((l) => hold(l, { box: to, shelf: into?.key }));
  const tokens: UndoToken[] = [];
  let n = 0;
  onchange();
  try {
    const one = !ui.settings.conversationView;
    for (const { ask } of p.sources) {
      const refs = await api.threadRefs(ask.mailbox, ask.filter ?? {}, ask.search || null, one);
      n += refs.length;
      for (const some of sorts(refs, (x) => String(x.accountId))) {
        const from = b === 'folder' ? (shelf.folder?.id ?? null) : ROLES[b] ? (mail.roleFolder(some[0].accountId, ROLES[b]!)?.id ?? null) : null;
        tokens.push(await (one ? api.moveMessages : api.moveThreads)(some.map((x) => x.id), from, target));
      }
    }
    done(mine);
  } catch (e) {
    failed(mine, e);
  }
  if (!tokens.length) return null;
  return {
    n,
    back: () => {
      const again = mine.map((h) => hold(h.l, h.was));
      void (async () => {
        for (const x of tokens) await api.undo(x);
      })().then(() => done(again), (e) => failed(again, e));
    },
  };
}
/** Nobody hears any more when somebody writes in it. */
export function mute(l: Letter, on: boolean) {
  const h = hold(l, on && l.box === 'inbox' ? { mute: on, box: 'archive' } : { mute: on });
  const { threads } = ids([l]);
  let tokens: UndoToken[] = [];
  const sets = queue([l], () => api.muteThreads(threads, on).then((x) => ((tokens = x), done([h])), (e) => failed([h], e)));
  const back = () => {
    const b = hold(l, h.was);
    void queue([l], async () => {
      try {
        await api.muteThreads(threads, !on);
        for (const x of tokens) await api.undo(x);
        done([b]);
      } catch (e) {
        failed([b], e);
      }
    });
  };
  return { back, step: async (): Promise<ToastStep | null> => (await sets, h.done < Infinity ? { kind: 'mute', threadIds: threads, tokens } : null) };
}

// ---------- What lies in a place ----------

const ROLES: Partial<Record<Box, FolderRole>> = { inbox: 'inbox', sent: 'sent', archive: 'archive', trash: 'trash', spam: 'junk', drafts: 'drafts' };
const PAGE = 100;
interface Ask { mailbox: Mailbox; filter?: ListFilter; search?: string; sort?: SortOrder; /** What it brings along that doesn't belong here. */ keep?: (r: ThreadSummary) => boolean }
/** One list, as far as it was asked for. */
class Source {
  rows: ThreadSummary[] = [];
  total = 0;
  constructor(readonly ask: Ask) {}
  get more() {
    return this.rows.length < this.total;
  }
  async load(offset: number, limit: number) {
    const { mailbox, filter = {}, search, sort = 'newest' } = this.ask;
    const page = await api.threads({ mailbox, filter, search: search || null, sort, messages: !ui.settings.conversationView, offset, limit });
    const had = new Set(offset ? this.rows.map((r) => r.id) : []);
    this.rows = offset ? [...this.rows, ...page.items.filter((r) => !had.has(r.id))] : page.items;
    this.total = page.total;
  }
}
/** What lies in one place, seen one way: all that belongs into it, wherever it is asked for. */
/** Whether the first letters of an account are here, or it turned out that there are none. */
const settled = (a: Account) => mail.hasMail(a.id) || (a.sync.state === 'idle' && mail.folders.some((f) => f.accountId === a.id));
class Pile {
  letters: Letter[] = [];
  /** An answer is here. */
  here = false;
  away = false;
  stale = true;
  asked = -1;
  private busy: Promise<void> | null = null;
  /** The accounts whose first letters were there when this was asked for. */
  private had = new Set<number>();
  constructor(
    readonly sources: Source[],
    readonly sort: SortOrder | 'then',
    /** What lies in it besides: a letter that goes out by itself, or was only begun here. */
    readonly besides: () => Promise<Letter[]> | Letter[] = () => [],
  ) {}
  get more() {
    return this.sources.some((s) => s.more);
  }
  get total() {
    return this.sources.reduce((n, s) => n + (s.ask.keep ? s.rows.filter(s.ask.keep).length : s.total), 0) + this.own.length;
  }
  private own: Letter[] = [];
  load(): Promise<void> {
    if (this.busy) return this.busy.then(() => (this.stale ? this.load() : undefined));
    this.stale = false;
    const asked = ++tick;
    const had = mail.accounts.filter(settled).map((a) => a.id);
    this.busy = (async () => {
      const all = await Promise.allSettled([(async () => (this.own = await this.besides()))(), ...this.sources.map((s) => s.load(0, Math.max(PAGE, s.rows.length)))]);
      const no = all.flatMap((x) => (x.status === 'rejected' ? [x.reason] : []));
      const wrong = no.find((e) => !outOfReach(e));
      if (wrong) toasts.error(errorMessage(wrong));
      this.away = no.length > 0 && !wrong;
      // Of what lies in several places one sees at least those that are here.
      if (!wrong) this.take(asked, !no.length), (this.had = new Set(had));
      this.busy = null;
      onchange();
    })();
    return this.busy;
  }
  /** Those whose first letters have come since: what the last answer says of them no longer counts. */
  early() {
    const all = mail.accounts.filter((a) => !this.had.has(a.id) && settled(a));
    if (all.length && this.here && !this.stale && !this.busy) this.stale = true;
    return all;
  }
  /** Further down there is more. */
  async further() {
    if (this.busy || !this.more) return;
    const asked = ++tick;
    this.busy = Promise.all(this.sources.filter((s) => s.more).map((s) => s.load(s.rows.length, PAGE)))
      .then(() => this.take(asked, true), (e) => void (outOfReach(e) || toasts.error(errorMessage(e))))
      .then(() => ((this.busy = null), onchange()));
    await this.busy;
  }
  /** `all`: everybody has answered. */
  private take(asked: number, all: boolean) {
    if (all) (this.asked = asked), (this.here = true);
    // Of several lists one can only show as much as all of them know.
    let upTo = -Infinity;
    if (this.sources.length > 1 && this.sort === 'newest') for (const s of this.sources) if (s.more && s.rows.length) upTo = Math.max(upTo, s.rows.at(-1)!.lastDate);
    const rows = this.sources.flatMap((s) => s.rows.filter((r) => r.lastDate >= upTo && (!s.ask.keep || s.ask.keep(r))));
    const there = new Set(rows.map((r) => known.get(idOf(r))));
    const was = this.letters.filter((l) => l.box === 'drafts' && !there.has(l) && !this.own.includes(l));
    if (was.length) for (const r of rows) stays(r, was);
    this.letters = [...new Set([...this.own, ...rows.map((r) => letterOf(r, asked))])];
    if (this.sources.length > 1 || this.own.length) this.letters.sort(this.order);
    forget();
  }
  readonly order = (a: Letter, b: Letter) => (this.sort === 'then' ? (a.until ?? 0) - (b.until ?? 0) : this.sort === 'oldest' ? a.row.lastDate - b.row.lastDate : b.row.lastDate - a.row.lastDate);
}
const piles = new Map<string, Pile>();
/** Which place the list shows: from there one takes something away. */
let at: Box = 'inbox';
export const standing = (b: Box) => (at = b);
/** Through which account one looks. */
let lens: Id | null = null;
export const through = (id: Id | null) => (lens = id);

/** Only the mail of one account, where a place has no folder. */
const only = (id: Id | null) => (id ? `account:"${account(id).mail}"` : '');
/** At Gmail everything lies in one place, and what is in no other is put away. */
const putAway = (r: ThreadSummary) => {
  const all = r.folderIds.map(roleOf);
  return !r.snoozedUntil && !all.some((x) => x === 'inbox' || x === 'trash' || x === 'junk' || x === 'drafts') && r.participants.some((a) => !mail.meEmails.has(a.email.toLowerCase()));
};
function asks(b: Box, id: Id | null): Ask[] {
  if (b === 'folder') return shelf.folder ? [{ mailbox: { kind: 'folder', id: shelf.folder.id } }] : [];
  if (b === 'starred' || b === 'vip') return [{ mailbox: { kind: b }, search: only(id) }];
  if (b === 'later') return [{ mailbox: { kind: 'snoozed' }, search: only(id) }];
  if (b === 'waits') return [{ mailbox: { kind: 'followUp' }, search: only(id) }];
  if (b === 'all') return [{ mailbox: { kind: 'everything' }, search: only(id) }];
  if (b === 'find') return [{ mailbox: { kind: 'everything' }, search: and(only(id), query) }];
  const role = ROLES[b]!;
  const some = mail.accounts.filter((a) => !id || String(a.id) === id);
  const byLabel = b === 'archive' ? some.filter((a) => mail.byLabel(a) && !mail.roleFolder(a.id, 'archive')) : [];
  const out: Ask[] = byLabel.map((a) => ({ mailbox: { kind: 'folder', id: mail.roleFolder(a.id, 'all')!.id }, keep: putAway }));
  if (id) {
    const f = mail.roleFolder(+id, role);
    if (f) out.push({ mailbox: { kind: 'folder', id: f.id } });
  } else if (some.length > byLabel.length) out.push({ mailbox: { kind: 'unified', role } });
  return out;
}
/** What one looks for everywhere. Nothing: all there is. */
let query = '';
export const seeks = (q: string) => (query = q.trim());
const and = (...some: (string | undefined)[]) => some.filter(Boolean).join(' ');
/** The list of a place as one looks at it now. `part`: only what people write, or only what comes in one of the bundles. */
function pile(b: Box, part: string | null = null, id = lens, f = sifted(b)): Pile {
  const sort = b === 'later' ? 'then' : f ? sieve.sort : 'newest';
  // Where its letters lie is part of what it is: an account that comes in, or a folder that is only known later, makes it another one.
  const from = asks(b, id);
  const key = JSON.stringify([b, b === 'folder' ? shelf.key : '', from, part, id, sort, f, ui.settings.conversationView]);
  let p = piles.get(key);
  if (p) piles.delete(key);
  else {
    // Of several people each has a list of their own: a search asks for all of its words at once.
    const some = f?.who.length ? f.who : [''];
    const all = from.flatMap((a) => some.map((who) => new Source({ ...a, sort: sort === 'then' ? 'newest' : sort, filter: { ...f?.filter, ...(part ? { category: part } : {}) }, search: and(a.search, f?.search, who) })));
    p = new Pile(all, sort, b === 'later' ? () => outbox(id) : b === 'drafts' ? () => begun(id, p!.letters) : undefined);
  }
  // The one that was used last is the last one.
  piles.set(key, p);
  if (piles.size > 40) piles.delete(piles.keys().next().value!);
  if (p.stale) void p.load();
  return p;
}
/** As long as one can take it back by a key it is only on its way out, and doesn't lie anywhere. */
const leaves = (o: OutboxItem) => (o.state === 'queued' || o.state === 'sending') && Math.abs(o.sendAt - Date.now()) < 60_000 && !o.error;
const outbox = (id: Id | null) => mail.outbox.filter((o) => o.state !== 'sent' && !leaves(o) && (!id || String(o.accountId) === id)).map(outgoing);
/** A draft has another number in each place that keeps it: on this device, at the service, at the mail server. It is the
    same one all along, and keeps its row: whoever presses it just then opens it. `was`: those that have gone. */
function stays(row: ThreadSummary, was: Letter[]) {
  const id = idOf(row);
  const l = known.has(id) || row.draftCount < row.messageCount ? undefined : was.find((x) => x.row.accountId === row.accountId && x.row.subject === row.subject && !holds.some((h) => h.l === x));
  if (!l) return;
  was.splice(was.indexOf(l), 1);
  // Its messages have another number, too.
  l.messages = undefined;
  asked.delete(l);
  known.set(id, l);
}
/** What one has begun to write, and that no server knows yet. */
async function begun(id: Id | null, had: Letter[]): Promise<Letter[]> {
  const all = await api.drafts();
  const was = had.filter((l) => l.row.localDraftId != null && !all.some((d) => d.id === l.row.localDraftId));
  return all.filter((d) => d.localOnly && (!id || String(d.data.accountId) === id)).map((d) => {
    const text = (new DOMParser().parseFromString(d.data.html.replace(/<div class="envelope-(?:quote|forward|signature)">[\s\S]*$/, ''), 'text/html').body.textContent ?? '').replace(/\s+/g, ' ').trim();
    const row: ThreadSummary = { id: -d.id, accountId: d.data.accountId, subject: d.data.subject, snippet: text.slice(0, 200), lastDate: d.updatedAt, messageCount: 1, unreadCount: 0, flagged: false, hasAttachments: d.data.attachments.length > 0, draftCount: 1, participants: [], lastSender: null, to: [...d.data.to, ...d.data.cc].slice(0, 5), folderIds: [], category: 'people', isInvite: false, muted: false, snoozedUntil: null, localDraftId: d.id };
    stays(row, was);
    return letterOf(row);
  });
}
/** Whether it belongs here after what one has done to it. */
export const belongs = (l: Letter, b: Box) => (b === 'waits' ? !!l.waits : b === 'starred' ? !!l.ear && l.box !== 'trash' && l.box !== 'spam' : b === 'vip' ? !!people[l.who].vip : b === 'all' || b === 'find' ? l.box !== 'trash' && l.box !== 'spam' : b === 'folder' ? (l.shelf ? l.shelf === shelf.key : l.box !== 'trash' && l.box !== 'spam') : l.box === b && l.shelf !== 'gone');
/** What was found, with what one has done since. */
function now(p: Pile, b: Box, part: string | null): Letter[] {
  const old = holds.filter((h) => newer(h, p.asked));
  if (!old.length) return p.letters;
  const touched = new Set(old.map((h) => h.l));
  const out = p.letters.filter((l) => !touched.has(l) || belongs(l, b));
  const has = new Set(out);
  if (b === 'find') return out;
  for (const l of touched) if (!has.has(l) && belongs(l, b) && moved(l, b, old) && (!lens || l.to === lens) && (!part || l.row.category === part) && passes(l)) {
    const i = p.sort === 'sender' ? -1 : out.findIndex((x) => p.order(l, x) < 0);
    out.splice(i < 0 ? out.length : i, 0, l);
  }
  return out;
}
/** It was put here, it hasn't only been read. */
const moved = (l: Letter, b: Box, old: Hold[]) => old.some((h) => h.l === l && (b === 'starred' ? 'ear' : b === 'waits' ? 'waits' : 'box') in h.to);

/** Whether what machines write comes in bundles. */
export const split = () => ui.settings.splitInbox;
/** What machines write lies in bundles below what people write. Whoever asks for something sees all of it in one. */
const part = (b: Box) => (b === 'inbox' && split() && !sifted(b) ? 'people' : null);
export const of = (b: Box): Letter[] => now(pile(b, part(b)), b, part(b));
/** All that is in it, whatever one has asked for. `all`: nobody knows of more. */
export const everything = (b: Box) => {
  const p = pile(b, null, lens, null);
  return { letters: p.letters, all: p.here && !p.more };
};
export const BUNDLES: Record<Exclude<Bundle, 'waits'>, string> = { news: 'newsletters', notices: 'notifications' };
/** What came in one of the bundles: how many there are, and the last of them. */
export function bundle(k: keyof typeof BUNDLES): { letters: Letter[]; total: number } {
  const p = pile('inbox', BUNDLES[k]);
  const letters = now(p, 'inbox', BUNDLES[k]);
  for (const l of letters) l.bundle = k;
  return { letters, total: Math.max(letters.length, p.total - (p.letters.length - letters.length)) };
}
/** Nobody has answered these, and one wanted to know that by now. */
export function waiters(): Letter[] {
  const all = now(pile('waits'), 'waits', null);
  for (const l of due) if (!all.includes(l)) l.waits = l.bundle = undefined;
  for (const l of all) (l.waits = true), (l.bundle = 'waits');
  return (due = [...all]);
}
let due: Letter[] = [];
/** The accounts one looks through whose letters are still being fetched, or not in this place yet. */
export function coming(b: Box) {
  const early = pile(b, part(b)).early();
  return mail.accounts.filter((a) => {
    const { sync } = a;
    if (!a.enabled || (lens && String(a.id) !== lens)) return false;
    if (early.includes(a)) return true;
    if (sync.state === 'idle') return !mail.folders.some((f) => f.accountId === a.id);
    return (sync.state === 'syncing' || sync.state === 'connecting') && (!mail.hasMail(a.id) || (sync.state === 'syncing' && !!sync.total));
  });
}
/** Whether one knows already what is in there. */
export const here = (b: Box) => {
  const p = pile(b, part(b));
  // Nothing is in there yet, because the first of it is still on its way.
  const comes = p.here && !p.letters.length && coming(b).length > 0;
  return { known: p.here && !comes, comes, away: p.away, more: p.more };
};
export const further = (b: Box) => pile(b, part(b)).further();
/** How many there are, as far as anybody has counted. */
export const many = (b: Box) => {
  const p = pile(b, part(b));
  return p.total - (p.letters.length - now(p, b, part(b)).length);
};

/** Something has changed, and nobody says what: everything is asked for again as soon as somebody wants to see it. */
export function renew() {
  for (const p of piles.values()) p.stale = true;
  window.clearTimeout(soon);
  soon = window.setTimeout(() => {
    of(at);
    if (at !== 'inbox') of('inbox');
    if (split()) for (const k of Object.keys(BUNDLES) as (keyof typeof BUNDLES)[]) bundle(k);
    of('later');
    void count();
  }, 60);
}
let soon = 0;
/** Another answer is here, or something one did didn't work. */
export let onchange = () => {};
export const changed = (f: () => void) => (onchange = f);

// ---------- How many wait ----------

const waits = new Map<Id | null, number>();
let counted = -1;
/** Counts what is unread, for each account and for all of them. */
async function count() {
  // Without a connection nobody has counted anew: what one has done since then is all there is to know.
  if (!net.on) return;
  const asked = ++tick;
  const f: ListFilter = { unread: true, ...(split() ? { category: 'people' } : {}) };
  try {
    const all = await Promise.all(
      [null, ...(accounts.length > 1 ? accounts.map((a) => a.id) : [])].map(async (id) => {
        const box = asks('inbox', id)[0];
        return [id, box ? (await api.threads({ mailbox: box.mailbox, filter: f, offset: 0, limit: 1 })).total : 0] as const;
      }),
    );
    if (asked < counted) return;
    counted = asked;
    for (const [id, n] of all) waits.set(id, n);
    onchange();
  } catch {
    /* without a network they stay as they were */
  }
}
/** What waits in one account, or in all of them. */
export function waiting(id: Id | null) {
  let n = waits.get(id) ?? (id && accounts.length === 1 ? waits.get(null) : 0) ?? 0;
  // What one has read or put away since they were counted.
  const seen = new Set<Letter>();
  for (const h of holds) {
    if (!newer(h, counted) || seen.has(h.l) || (id && h.l.to !== id) || (split() && h.l.row.category !== 'people')) continue;
    seen.add(h.l);
    const before = { unread: h.l.unread, box: h.l.box };
    for (const x of holds.filter((x) => x.l === h.l && newer(x, counted)).reverse()) Object.assign(before, x.was);
    n += +(!!h.l.unread && h.l.box === 'inbox') - +(!!before.unread && before.box === 'inbox');
  }
  return Math.max(0, n);
}
export const unread = (_: 'inbox') => waiting(lens);

// ---------- Folders ----------

/** The folders of one's own, as they lie in each other. */
export const shelves = (id: Id | null = null): (Shelf & { deep: number })[] =>
  accounts.filter((a) => !id || a.id === id).flatMap((a) => {
    const all = mail.foldersOf(+a.id).filter((f) => !f.role && f.selectable);
    const inside = (up: number | null, deep: number): (Shelf & { deep: number })[] =>
      all
        .filter((f) => (up === null ? f.parentId == null || !all.some((x) => x.id === f.parentId) : f.parentId === up))
        .sort((x, y) => x.name.localeCompare(y.name))
        .flatMap((f) => [{ key: `f${f.id}`, name: f.name, to: a.id, folder: f, deep }, ...inside(f.id, deep + 1)]);
    return inside(null, 0);
  });

// ---------- Only some of them ----------

export type Sift = 'unread' | 'humans' | 'files' | 'times' | 'starred';
const TESTS: Record<Sift, (l: Letter) => boolean> = {
  unread: (l) => !!l.unread,
  humans: (l) => l.row.category === 'people',
  files: (l) => !!l.clip,
  times: (l) => !!l.invite,
  starred: (l) => !!l.ear,
};
export const SIFTS = Object.keys(TESTS) as Sift[];
export const sieve = {
  unread: false, starred: false, files: false, times: false, humans: false, who: new Set<Id>(),
  /** Every list keeps its own order. */
  get sort(): SortOrder {
    return (at !== 'later' && ui.settings.sortOrders[listed()]) || 'newest';
  },
  set sort(by: SortOrder) {
    const { [listed()]: _, ...rest } = ui.settings.sortOrders;
    ui.set('sortOrders', by === 'newest' ? rest : { ...rest, [listed()]: by });
  },
};
/** What the list one looks at is called there. */
function listed(): string {
  const m = at === 'find' ? null : asks(at, lens)[0]?.mailbox;
  return !m ? 'search' : m.kind === 'unified' ? `unified:${m.role}` : m.kind === 'folder' ? `folder:${m.id}` : m.kind;
}
/** What one has asked for, in the words of the engine. */
function sifted(b: Box): { filter: ListFilter; search: string; who: string[] } | null {
  if (b !== at || (!sifts() && sieve.sort === 'newest')) return null;
  return {
    filter: { ...(sieve.unread ? { unread: true } : {}), ...(sieve.starred ? { starred: true } : {}), ...(sieve.files ? { attachments: true } : {}), ...(sieve.humans ? { category: 'people' } : {}) },
    search: sieve.times ? 'has:invite' : '',
    who: [...sieve.who].map((id) => `from:"${people[id].mail}"`),
  };
}
/** How many things one has asked for. */
export const sifts = () => SIFTS.filter((k) => sieve[k]).length + sieve.who.size;
export const is = (k: Sift, l: Letter) => TESTS[k](l);
/** `but`: without asking for this one. */
export const passes = (l: Letter, but?: Sift | 'who') => SIFTS.every((k) => k === but || !sieve[k] || TESTS[k](l)) && (but === 'who' || !sieve.who.size || sieve.who.has(l.who) || !!l.also?.some((x) => sieve.who.has(x)));
export const unsift = () => {
  for (const k of SIFTS) sieve[k] = false;
  sieve.who.clear();
};
/** Of those one has seen already, the last first: something can be said before anybody has answered. */
export const seen = (is: (l: Letter) => boolean) =>
  [...known.values()].filter((l) => l.row.id > 0 && (l.row.threadId == null) === ui.settings.conversationView && l.shelf !== 'gone' && !['trash', 'spam', 'drafts'].includes(l.box) && (!lens || l.to === lens) && passes(l) && is(l)).sort((a, b) => b.row.lastDate - a.row.lastDate);
/** Where in them the words stand that one looks for, further down than a list shows. */
export async function passages(q: string, letters: Letter[]): Promise<Map<Id, string>> {
  const out = new Map<Id, string>();
  for (const one of [false, true]) {
    const some = letters.filter((l) => (l.row.threadId != null) === one && l.row.id > 0);
    const at = new Map(some.map((l) => [l.row.id, l.id]));
    if (some.length) for (const p of await api.passages(q, [...at.keys()], one).catch(() => [])) out.set(at.get(p.id)!, previewText(p.text));
  }
  return out;
}
/** What went to and fro between one and somebody, the last first, by all of their addresses. */
export async function between(mails: string[], limit = 12): Promise<{ letters: Letter[]; total: number }> {
  const asked = ++tick;
  const page = await api.threads({ mailbox: { kind: 'everything' }, search: mails.map((m) => `"${m}"`).join(' OR '), offset: 0, limit });
  return { letters: page.items.map((r) => letterOf(r, asked)), total: page.total };
}
/** What somebody wrote, the last first. */
export async function from(id: Id, limit = 30): Promise<Letter[]> {
  const asked = ++tick;
  const page = await api.threads({ mailbox: { kind: 'everything' }, search: `from:"${people[id].mail}"`, offset: 0, limit });
  return page.items.map((r) => letterOf(r, asked));
}
