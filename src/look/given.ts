// What somebody brings along from outside: a letter they have saved, a calendar, a card with somebody on it. It lies on top
// of the list as if it had just come, and one sees what is in it before one takes any of it in. Appointments stand in the
// calendar already, only not yet as one's own.
import { api } from '../lib/api';
import type { FileContact, FileEvent, FileMessage, MessageView, OpenedFile } from '../lib/api/types';
import { compose } from '../lib/stores/compose.svelte';
import { bookName } from '../lib/stores/contacts.svelte';
import * as store from '../lib/stores/folders.svelte';
import { mail, roleLabel } from '../lib/stores/mail.svelte';
import { errorMessage, gaveUp, toasts } from '../lib/stores/toasts.svelte';
import { saved } from '../lib/utils/saved';
import * as app from './app';
import { splash } from './kit/splash';
import { after, calm } from './kit/clock';
import { menu, type Item } from './kit/card';
import { h, type Own } from './kit/dom';
import { face } from './kit/face';
import { Folds } from './kit/folds';
import { I } from './kit/icons';
import { sign } from './kit/lens';
import { Sheet } from './kit/sheet';
import * as boxes from './mail/boxes';
import { pieces, size } from './mail/files';
import { Row, type Look } from './mail/list';
import { Said } from './mail/said';
import { picks } from './me/kit';
import * as real from './real/people';
import { calendarFor, calendars, type Note } from './time/book';
import { accounts, clock, dated, dayOf, fullDate, minOf, people, person, span, t, timed, type Id, type Letter, type Piece } from './world';

const { time } = app;
const sheet = new Sheet('outside', app.pane);
sheet.onclose = () => app.shut();
const folds = new Folds(sheet.inner);
const nameOf = (path: string) => path.split(/[\\/]/).pop() || path;
let made = 0;
let end = () => {};

// ---------- It comes ----------

export async function open(path: string) {
  let file: OpenedFile;
  try {
    file = await api.files.open(path);
  } catch (e) {
    return void toasts.error(t('fileViewer.openFailed', { error: errorMessage(e) }));
  }
  // Into which address books they can go is only known once somebody has asked.
  if (file.kind === 'contacts' && !real.store.books.length) await real.store.loadBooks().catch(() => {});
  if (app.at.place !== app.mailbox()) app.go(app.mailbox());
  const row: Row = new Row('outside', `outside ${++made}`, undefined, '', [], undefined, undefined, {
    ...looks(file, path), opens: (_: Row, way: number) => shows(row, file, path, way),
    leaves: () => app.guests.includes(row) && void app.guests.splice(app.guests.indexOf(row), 1),
  });
  app.guests.unshift(row);
  app.again();
  row.falls();
  app.list.sy.go(0, [24, 1]);
  after(calm() ? 0 : 340, () => app.guests.includes(row) && app.show(row));
}
const what = (icon: Own) => h('span.face.what', { style: { '--s': '32px' }, html: icon });
/** Somebody from a file isn't somebody one knows yet. */
function known(c: { name?: string | null; email: string }, category?: string): Id {
  const had = Object.keys(people).length;
  const id = person({ name: c.name ?? null, email: c.email }, category);
  if (Object.keys(people).length > had) people[id].fresh = true;
  return id;
}
/** In the list it says what is in it, and what the file is called. */
function looks(f: OpenedFile, path: string): Look {
  const at = h('i.has', { html: I.file });
  if (f.kind === 'message') return { face: f.from ? face(known(f.from), 32) : what(I.letter), who: f.from ? people[known(f.from)].name : nameOf(path), sub: f.subject || t('common.noSubject'), at };
  if (f.kind === 'calendar') return { face: what(I.days), who: titleOf(f), sub: nameOf(path), at };
  const [c] = f.contacts;
  return { face: f.contacts.length === 1 && c.email ? face(known({ name: c.name, email: c.email }), 32) : what(I.humans), who: f.contacts.length === 1 ? c.name : t('fileViewer.contactCount', { count: f.contacts.length }), sub: nameOf(path), at };
}
const titleOf = (f: OpenedFile & { kind: 'calendar' }) => f.name ?? (f.events.length === 1 ? f.events[0].summary || t('fileViewer.untitledEvent') : t('fileViewer.eventCount', { count: f.events.length }));

function shows(row: Row, f: OpenedFile, path: string, way: number) {
  end();
  let live = true;
  const leaves = () => {
    if (!live) return;
    live = false;
    end = () => {};
    for (const x of ends.splice(0)) x();
    time.point(null);
    // One has looked at it. Whoever wants it again opens it again.
    after(calm() ? 0 : 300, () => {
      const i = app.guests.indexOf(row);
      if (i >= 0) app.guests.splice(i, 1), app.isMail(app.box()) && app.again();
    });
  };
  end = leaves;
  const ends: (() => void)[] = [];
  const all = f.kind === 'message' ? message(f, path, ends) : f.kind === 'calendar' ? calendar(f, path) : cards(f, path);
  sheet.fill(all, [], app.open.to ? way : 0);
  app.lay({ el: sheet.el, of: () => null, place: sheet.place, shut: () => (leaves(), app.fold()) }, row);
}
/** That is done: it goes where it belongs, and the page shuts. */
const done = () => app.shut();
/** There is no way back from it but to throw it away one by one, so nobody offers one. */
const says = (kind: string, words: string, more?: [string, () => void]) => app.toast.say(kind, () => words, false, 7000, more);
const button = (says: string, icon: Own, does: (el: HTMLElement) => void, main = false) => {
  const el: HTMLElement = h(`button.soft${main ? '.push' : ''}`, { type: 'button', onclick: () => does(el) }, h('i', { html: icon }), h('span', null, says));
  return el;
};

// ---------- A letter ----------

function message(m: FileMessage, path: string, ends: (() => void)[]): (Node | null)[] {
  const to = [...m.to, ...m.cc].map((a) => a.email.toLowerCase());
  const mine = accounts.find((a) => [a.mail, ...(a.also ?? [])].some((x) => to.includes(x.toLowerCase())));
  const view: MessageView = {
    id: -1, threadId: -1, accountId: -1, folderIds: [], messageId: null, inReplyTo: null, references: [], subject: m.subject, from: m.from, to: m.to, cc: m.cc, bcc: [], replyTo: m.replyTo, date: m.date,
    flags: { seen: true, flagged: false, answered: false, draft: false, forwarded: false }, snippet: '', size: 0, hasAttachments: false, attachments: [], body: { html: m.html, text: m.text }, unsubscribe: null, calendarMethod: null, isAuto: false,
  };
  const l = { id: 'given', who: person(m.from), to: mine?.id ?? '', subject: m.subject, first: '', many: 1, box: 'archive' } as unknown as Letter;
  const s = new Said(view, l, false, { folds: (x) => folds.change(x), told: () => {}, draft: () => {}, more: () => {} });
  ends.push(() => s.end());
  const parts = m.attachments.map((a): Piece => ({
    id: a.partId, name: a.filename, size: size(a.size), bytes: a.size, mime: a.mimeType,
    does: {
      open: () => void api.files.openPart(path, a.partId, a.filename).catch((e) => toasts.error(errorMessage(e))),
      save: async () => {
        const target = await api.pickSavePath(a.filename);
        if (target) await api.files.savePart(path, a.partId, target).then(() => saved(a.filename, target), (e) => gaveUp(e) || toasts.error(errorMessage(e)));
      },
    },
  }));
  const back = m.replyTo[0] ?? m.from;
  return [
    h('h1.selectable', { dir: 'auto' }, m.subject || t('common.noSubject')),
    h('p.from-file', null, h('i', { html: m.encrypted ? I.lock : I.file }), h('span', null, nameOf(path)), m.encrypted ? h('span', null, t('fileViewer.encryptedTitle')) : null),
    s.el,
    parts.length ? pieces(parts) : null,
    h('div.two', null,
      back ? button(t('threadList.reply'), I.reply, () => {
        compose.new({ to: [{ name: back.name ?? null, email: back.email }], subject: /^re:/i.test(m.subject) ? m.subject : `Re: ${m.subject}` });
      }) : null,
      button(t('look.given.keep'), I.folder, (el) => shelf(el, (f) => void store.importInto(f, [path])))),
  ];
}
/** Into which folder, of any account. */
export function shelf(from: HTMLElement, pick: (f: Parameters<typeof store.importInto>[0]) => void) {
  const some = accounts.map((a) => ({ a, all: boxes.shelves(a.id).filter((s) => s.folder && !store.isCategory(s.folder)) }));
  const items = some.flatMap(({ a, all }): Item[] => [
    ...(accounts.length > 1 ? [{ label: a.name, head: sign(a.id, 12) }] : []),
    ...(['inbox', 'archive', 'sent'] as const).flatMap((role): Item[] => {
      const f = mail.roleFolder(a.real.id, role);
      return f ? [{ label: roleLabel(role), icon: { inbox: I.inbox, archive: I.box, sent: I.send }[role], also: a.name, does: () => pick(f) }] : [];
    }),
    ...all.map((s): Item => ({ label: s.name, icon: s.folder!.kind === 'label' ? I.tagged : I.folder, deep: s.deep, also: a.name, does: () => pick(s.folder!) })),
  ]);
  menu(from, items, { w: 250, way: ['up', 'down'], align: 'start', ...(items.length > 12 ? { find: { holder: t('look.folder.find') } } : {}) });
}

// ---------- Several of them, and one takes some ----------

/** How many of them one sees before one wants to see all. */
const MOST = 40;
/** Lines with a ring that fills once one wants it. What is here already stays as it is. */
function lines<X extends { exists: boolean }>(all: X[], one: (x: X) => { face?: HTMLElement; name: string; sub: string; there: string; over?: () => void }, tell: (some: X[]) => void) {
  const some = new Set(all.filter((x) => !x.exists));
  const el = h('div.brought', { 'data-parts': '' });
  const line = (x: X) => {
    const s = one(x);
    const b: HTMLElement = h('button.one-of', {
      type: 'button', role: 'checkbox', 'aria-checked': String(x.exists || some.has(x)), disabled: x.exists,
      onclick: () => {
        const on = !some.has(x);
        on ? some.add(x) : some.delete(x);
        b.setAttribute('aria-checked', String(on));
        tell(all.filter((y) => some.has(y)));
      },
      onpointerenter: s.over, onfocus: s.over,
    }, h('i.ring', { html: I.tick }), s.face ?? null, h('span', null, h('b', null, s.name), h('small', null, x.exists ? [s.there, s.sub].filter(Boolean).join(' · ') : s.sub)));
    return b;
  };
  const rest = all.slice(MOST);
  el.append(...all.slice(0, MOST).map(line));
  if (rest.length) {
    const more: HTMLElement = h('button.link', { type: 'button', onclick: () => folds.change(() => more.replaceWith(...rest.map(line))) }, h('i', { html: I.down }), h('span', null, t('look.set.all', { count: all.length })));
    el.append(more);
  }
  return el;
}
/** What it is put into, and the button for it. */
function takes(kind: string, into: (readonly [string, string])[], first: string, says: (n: number) => string, take: (into: string) => Promise<void>) {
  let to = first;
  let going = false;
  const word = h('span', null, says(0));
  const el: HTMLButtonElement = h('button.soft.push', { type: 'button', onclick: async () => {
    if (going) return;
    going = true;
    el.classList.add('busy');
    try {
      await take(to);
    } catch (e) {
      toasts.error(errorMessage(e));
    } finally {
      going = false;
      el.classList.remove('busy');
    }
  } }, word);
  return {
    el: h('div.two.takes', null, el, into.length > 1 ? picks(kind, into, first, (v) => (to = v)) : null),
    tell: (n: number) => ((word.textContent = says(n)), (el.disabled = !n || !to)),
  };
}

// ---------- Appointments ----------

function note(e: FileEvent): Note {
  const day = dayOf(e.start);
  const last = dayOf(e.end - 1);
  const long = !e.allDay && e.end - e.start >= 864e5;
  const from = e.allDay ? 0 : minOf(e.start);
  return {
    id: 'given', day, from, to: e.allDay ? 1440 : Math.max(from + 15, (dayOf(e.end) - day) * 1440 + minOf(e.end)), allDay: e.allDay || long || undefined, hours: long || undefined,
    until: (e.allDay || long) && last > day ? last : undefined, title: e.summary || t('fileViewer.untitledEvent'), who: ['you'], place: e.location ?? undefined, ghost: true,
  };
}
function when(n: Note, again: boolean) {
  const s = n.until ? t('calendar.popover.dateRange', { start: n.hours ? timed(dated(n.day), clock(n.from)) : dated(n.day), end: dated(n.until) }) : n.allDay ? dated(n.day) : timed(dated(n.day), span(n.from, n.to));
  return again ? t('fileViewer.whenRepeats', { when: s }) : s;
}
function calendar(f: OpenedFile & { kind: 'calendar' }, path: string): (Node | null)[] {
  const all = [...f.events].sort((a, b) => a.start - b.start);
  const open = all.filter((e) => !e.exists);
  let some = open;
  const free = calendars.filter((c) => !c.fixed);
  // Two of the same name are told apart by whose they are.
  const own = free.map((c) => [c.id, free.some((x) => x !== c && x.name === c.name) ? `${c.name} · ${accounts.find((a) => a.id === c.to)?.name ?? ''}` : c.name] as const);
  const see = (e: FileEvent) => time.point({ ...note(e), keep: () => void take.el.querySelector('button')!.click() });
  const take = takes(t('fileViewer.targetCalendar'), own, calendarFor(app.lens) ?? own[0]?.[0] ?? '', (n) => (all.length === 1 ? t('message.addToCalendar') : t('fileViewer.addEvents', { count: n })), async (to) => {
    const done_ = await api.files.importEvents(path, Number(to), some.map((e) => e.uid));
    const first = [...some].sort((a, b) => a.start - b.start)[0];
    done();
    time.book.stale();
    says('event', done_.skipped ? t('fileViewer.addedEventsSomeSkipped', { count: done_.added, skipped: done_.skipped }) : t('fileViewer.addedEvents', { count: done_.added }), first && done_.added ? [t('invite.showInCalendar'), () => {
      if (!app.at.strip && !app.at.phone) app.peek();
      const day = dayOf(first.start);
      time.show(day);
      // It lies there as soon as the server has said so.
      after(420, () => { const n = time.book.find(day, first.summary); n && (time.point(n), splash(time.slip(n.id)?.el)); });
    }] : undefined);
  });
  take.tell(some.length);
  after(calm() ? 0 : 260, () => (open[0] ?? all[0]) && app.other?.el === sheet.el && see(open[0] ?? all[0]));
  const [e] = all;
  const n = all.length === 1 ? note(e) : null;
  return [
    h('h1.selectable', { dir: 'auto' }, titleOf(f)),
    h('p.from-file', null, h('i', { html: I.file }), h('span', null, nameOf(path))),
    n
      ? h('div.about-it', null,
          h('p', null, h('i', { html: I.clock }), h('span', null, h('b', null, n.allDay ? when(n, e.recurring) : fullDate(n.day)), n.allDay ? null : h('small', null, e.recurring ? t('fileViewer.whenRepeats', { when: span(n.from, n.to) }) : span(n.from, n.to)))),
          
          e.location ? h('p', null, h('i', { html: I.place }), h('span.selectable', null, e.location)) : null)
      : lines(all, (x) => ({ name: x.summary || t('fileViewer.untitledEvent'), sub: [when(note(x), x.recurring), x.location].filter(Boolean).join(' · '), there: t('fileViewer.alreadyOnCalendar'), over: () => see(x) }), (now) => take.tell((some = now).length)),
    open.length ? (own.length ? take.el : h('p.lead', null, t('calendar.toast.noWritableCalendar'))) : h('p.lead', null, t(all.length === 1 ? 'fileViewer.alreadyOnCalendar' : 'fileViewer.allAlreadyOnCalendar')),
  ];
}

// ---------- People ----------

function cards(f: OpenedFile & { kind: 'contacts' }, path: string): (Node | null)[] {
  const all = f.contacts;
  const open = all.filter((c) => !c.exists);
  let some = open;
  const books = real.store.writable;
  const usual = real.usual(app.lens) ?? books[0];
  const take = takes(t('contacts.addressBook'), books.map((b) => [String(b.id), bookName(b)] as const), usual ? String(usual.id) : '', (n) => t('fileViewer.addContacts', { count: n }), async (to) => {
    const got = await api.files.importContacts(path, Number(to), some.map((c) => c.index));
    const only = some.length === 1 ? some[0] : null;
    done();
    await real.again();
    says('person', got.skipped ? t('fileViewer.addedContactsSomeSkipped', { count: got.added, skipped: got.skipped }) : t('fileViewer.addedContacts', { count: got.added }), got.added ? [t('fileViewer.showInContacts'), () => (only?.email ? app.whom(person({ name: only.name, email: only.email })) : app.go('people'))] : undefined);
  });
  take.tell(some.length);
  const drawn = (c: FileContact) => face(c.email ? known({ name: c.name, email: c.email }) : known({ name: c.name, email: c.name }), all.length === 1 ? 44 : 30);
  const [c] = all;
  return [
    all.length === 1 ? h('header.who-head', null, drawn(c), h('div', null, h('h1.selectable', null, c.name), h('small.selectable', null, [c.email, c.organization].filter(Boolean).join(' · ')))) : h('h1', null, t('fileViewer.contactCount', { count: all.length })),
    h('p.from-file', null, h('i', { html: I.file }), h('span', null, nameOf(path))),
    all.length === 1 ? null : lines(all, (x) => ({ face: drawn(x), name: x.name, sub: [x.email, x.organization].filter(Boolean).join(' · '), there: t('fileViewer.alreadyInContacts') }), (now) => take.tell((some = now).length)),
    open.length ? (books.length ? take.el : h('p.lead', null, t('look.given.noBook'))) : h('p.lead', null, t(all.length === 1 ? 'fileViewer.alreadyInContacts' : 'fileViewer.allAlreadyInContacts')),
  ];
}

// ---------- Let fall onto the window ----------

const READS = /\.(eml|ics|ical|vcf|vcard|csv)$/i;
const lets = h('div.drop-here.anywhere', null, h('i', { html: I.fetch }), h('span', null, t('look.given.drop')));
app.pane.append(lets);
const has = (e: DragEvent) => !!e.dataTransfer?.types.includes('Files');
let deep = 0;
const off = () => ((deep = 0), app.pane.classList.remove('drags-in'));
addEventListener('dragenter', (e) => has(e) && (deep++, e.preventDefault()));
addEventListener('dragover', (e) => {
  if (!has(e)) return;
  e.preventDefault();
  // Over a letter one is writing it goes along with that.
  app.pane.classList.toggle('drags-in', !(e.target as Element).closest('.drops, .cover'));
});
addEventListener('dragleave', (e) => has(e) && --deep <= 0 && off());
addEventListener('drop', off, true);
addEventListener('drop', async (e) => {
  if (!has(e) || (e.target as Element).closest('.cover')) return;
  e.preventDefault();
  const files = [...e.dataTransfer!.files];
  try {
    const all = await Promise.all(files.map(async (f) => ({ f, at: await api.stashFile(f.name, new Uint8Array(await f.arrayBuffer())) })));
    for (const { f, at } of all) if (READS.test(f.name)) await open(at.path);
    // Anything else is meant for somebody.
    const rest = all.filter(({ f }) => !READS.test(f.name));
    if (rest.length) await compose.new({ attachments: rest.map(({ f, at }) => ({ filename: f.name, mimeType: f.type || at.mimeType, size: f.size, path: at.path })) });
  } catch (x) {
    toasts.error(errorMessage(x));
  }
});
