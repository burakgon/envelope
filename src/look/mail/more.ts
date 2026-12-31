// What one does with a letter less often, the folders, and what one says about whoever writes. All of it are sheets with
// a flap on what was pressed.
import { api } from '../../lib/api';
import type { ExtractedEvent, Folder, MessageView, Occurrence } from '../../lib/api/types';
import { ai } from '../../lib/stores/ai.svelte';
import { compose } from '../../lib/stores/compose.svelte';
import * as store from '../../lib/stores/folders.svelte';
import { mail } from '../../lib/stores/mail.svelte';
import { blockSender, isBlocked, unblock } from '../../lib/stores/rules.svelte';
import { deleteSearch, renameSearch } from '../../lib/stores/searches.svelte';
import { errorMessage, toasts } from '../../lib/stores/toasts.svelte';
import { ui, type MailRule, type RuleAction } from '../../lib/stores/ui.svelte';
import { vips } from '../../lib/stores/vips.svelte';
import { loads } from '../../lib/utils/pictures';
import { printMessage } from '../../lib/utils/print';
import * as app from '../app';
import { draw, h } from '../kit/dom';
import { hear } from '../kit/ears';
import { I } from '../kit/icons';
import { Card, card, menu, walk, type Item } from '../kit/card';
import { after, calm } from '../kit/clock';
import { face } from '../kit/face';
import { Folds } from '../kit/folds';
import { sign } from '../kit/lens';
import { toggle } from '../kit/sheet';
import { formatCount } from '../../lib/i18n';
import { NOW, account, accounts, clock, date3, dayName, dateOf, dayOf, minOf, people, t, timed, type Id, type Letter, type Person } from '../world';
import * as boxes from './boxes';
import { keep } from './bridge';
import { answers } from './desks';
import { begin } from './pick';
import { replies } from './replies';
import { ask } from './later';
import { does, letter as opens, see } from '../time/note';
import { noteOf, whole, type Note } from '../time/book';
import type { Row } from './list';

const { page } = app;
type Shelf = boxes.Shelf;

// ---------- Folders ----------

/** Where a folder lies: "Clients › Krafthaus". */
function path(f: Folder): string {
  const up = f.parentId == null ? null : mail.folderById.get(f.parentId);
  return up && !up.role ? `${path(up)} › ${f.name}` : f.name;
}
const shelfOf = (f: Folder): Shelf => ({ key: `f${f.id}`, name: f.name, to: String(f.accountId), folder: f });
const look = (f: Folder) => (f.color ? { dot: f.color } : { icon: f.kind === 'label' ? I.tagged : I.folder });
/** A new one, and what one wanted with it. */
async function make(a: Id, name: string, then: (s: Shelf) => void, up: Folder | null = null) {
  const f = await store.makeFolder(account(a).real, name, up);
  if (f) then(shelfOf(f));
}
/** All folders of all accounts. Choosing one opens it, or puts letters into it: `letters` are those one has in the hand. */
export function folders(from: HTMLElement, pick: (s: Shelf) => void, letters?: Letter[]) {
  const own = (s: ReturnType<typeof boxes.shelves>[number]): Item => ({
    label: s.name, ...look(s.folder!), hint: !letters && s.folder!.unreadCount ? formatCount(s.folder!.unreadCount) : '', deep: s.deep, also: path(s.folder!), does: () => pick(s), more: letters ? undefined : () => shelfMenu(s, from),
  });
  const place = (key: string, name: string, icon: Item['icon'], hint = ''): Item => ({ label: name, icon, hint, does: () => pick({ key, name }) });
  // A letter can't leave its account.
  const to = letters && new Set(letters.map((l) => l.to));
  const some = accounts.filter((a) => (to ? to.size === 1 && to.has(a.id) : !app.lens || a.id === app.lens));
  const lies = letters && new Set(letters.map((l) => l.box));
  const places: Item[] = letters
    ? [...(lies!.has('inbox') && lies!.size === 1 ? [] : [place('inbox', t('mailbox.inbox'), I.inbox)]), ...(lies!.has('archive') && lies!.size === 1 ? [] : [place('archive', t('mailbox.archive'), I.box)])]
    : [
        ...(vips.list.length ? [place('vip', t('mailbox.vip'), I.stars16)] : []),
        place('all', t('mailbox.all'), I.file),
        // Where the window is too low for rows of their own.
        ...(app.at.phone || app.side.row('trash') === 'trash' ? [] : [place('spam', t('mailbox.junk'), I.shieldline), place('trash', t('mailbox.trash'), I.trash)]),
      ];
  const kept: Item[] = letters || !ui.settings.savedSearches.length ? [] : [
    { label: t('search.savedTitle'), head: h('i.head-sign', { html: I.search }) },
    ...ui.settings.savedSearches.map((q): Item => ({ label: q.name, icon: I.search, also: q.query, does: () => app.seek(q.query), more: () => menu(from, [
      { label: t('search.renameItem'), icon: I.pen, does: () => void renameSearch(q) },
      { label: t('common.delete'), icon: I.trash, does: () => deleteSearch(q) },
    ], { w: 200, way: ['right', 'down'], align: 'start' }) })),
  ];
  const all = some.flatMap((a): Item[] => [
    { label: a.name, head: sign(a.id, 12), add: (name) => void make(a.id, name, pick) },
    ...boxes.shelves(a.id).filter((s) => !letters || !store.isCategory(s.folder!)).map(own),
  ]);
  const many = places.length + kept.length + all.length;
  return menu(from, [...places, ...kept, ...all], {
    w: 244, way: letters ? ['down', 'left'] : app.at.phone ? ['up', 'down'] : ['right', 'down'], align: letters && !from.closest('.row') ? 'end' : 'start',
    find: letters || many > 14 ? { holder: t(letters ? 'moveMenu.moveTo' : 'look.folder.find'), none: (q) => some.filter((a) => !boxes.shelves(a.id).some((s) => s.name.toLowerCase() === q.toLowerCase())).map((a, i): Item => ({
      label: t(mail.byLabel(a.real) ? 'folders.createLabelNamed' : 'folders.createFolderNamed', { name: q }), icon: I.plus, line: !i, hint: some.length > 1 ? a.name : '', does: () => void make(a.id, q, pick),
    })) } : undefined,
  });
}
app.foldered((el) => folders(el, app.goShelf));
/** Puts a letter where one has said. */
export const puts = (r: Row, s: Shelf) => app.archive(r, s.folder ? 'folder' : (s.key as 'inbox'), s.folder ? s : undefined);

/** Labels can lie on a letter several at a time: one ticks them, and it stays open. */
export function labels(from: HTMLElement, letters: Letter[]) {
  const a = account(letters[0].to);
  const gmail = mail.byLabel(a.real);
  const has = (id: number) => letters.every((l) => l.row.folderIds.includes(id));
  const field = h<HTMLInputElement>('input', { type: 'text', placeholder: t('moveMenu.labelAs'), 'aria-label': t('moveMenu.labelAs'), spellcheck: false, autocomplete: 'off' });
  const box = h('div.items');
  const set = async (f: Folder, on: boolean) => {
    const change = () => {
      for (const l of letters) l.row.folderIds = on ? [...new Set([...l.row.folderIds, f.id])] : l.row.folderIds.filter((x) => x !== f.id);
      if (page.letter && letters.includes(page.letter)) page.labelled();
      fill();
    };
    change();
    const ids = letters.map((l) => l.row.id);
    try {
      await (letters[0].row.threadId != null ? api.labelMessages(ids, f.id, on) : api.setLabel(ids, f.id, on));
    } catch (e) {
      on = !on;
      change();
      toasts.error(errorMessage(e));
    }
  };
  function fill() {
    const q = field.value.trim();
    const all = mail.foldersOf(+a.id).filter((f) => f.kind === 'label' && !f.role && path(f).toLowerCase().includes(q.toLowerCase())).sort((x, y) => path(x).localeCompare(path(y)));
    const rows = all.map((f) => h(`button.item.sift.${has(f.id) ? 'on' : 'off'}`, { type: 'button', role: 'menuitemcheckbox', 'aria-checked': String(has(f.id)), onclick: () => void set(f, !has(f.id)) },
      f.color ? h('i.cal-dot', { style: { '--c': f.color } }) : h('i', { html: I.tagged }), h('span', null, path(f)), h('i.is', { html: I.tick })));
    if (q && !all.some((f) => f.name.toLowerCase() === q.toLowerCase())) rows.push(h('button.item', { type: 'button', onclick: async () => {
      const f = await store.makeFolder(a.real, q, null, true);
      if (f) (field.value = ''), void set(f, true);
    } }, h('i', { html: I.plus }), h('span', null, t(gmail ? 'folders.createLabelNamed' : 'folders.createCategoryNamed', { name: q }))));
    if (!rows.length) rows.push(h('p.nothing', null, t('settings.rules.noLabels')));
    box.replaceChildren(...rows);
    card?.fit();
  }
  let card: Card | null = null;
  const content = h('div.menu.sifts', null, h('label.city.finds-in', null, h('i', { html: I.search }), field), box);
  fill();
  // One goes on typing, whatever one ticks in between.
  hear(box, 'pointerdown', (e) => e.pointerType === 'mouse' && e.preventDefault());
  field.addEventListener('input', () => (fill(), field.value && box.querySelector('.item')?.classList.add('cur')));
  field.addEventListener('keydown', (e) => {
    const rows = [...box.querySelectorAll<HTMLElement>('.item')];
    const i = rows.findIndex((r) => r.classList.contains('cur'));
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') rows.forEach((r, k) => r.classList.toggle('cur', k === (i + (e.key === 'ArrowDown' ? 1 : i < 0 ? 0 : -1) + rows.length) % rows.length));
    else if (e.key === 'Enter') (rows[i] ?? rows[0])?.click();
    else return;
    e.preventDefault();
    e.stopPropagation();
  });
  card = new Card(from, content, { w: 244, way: ['down', 'left'], align: from.closest('.row') ? 'start' : 'end', r: 16 });
  card.onkey = walk(() => [...box.querySelectorAll<HTMLElement>('.item')]);
  if (!app.at.phone) field.focus({ preventScroll: true });
}
export const labelled = (l: Letter) => mail.hasLabels(account(l.to).real) && l.row.id > 0;

// ---------- What a folder says about itself ----------

/** It gets another name where it says its own. */
function rename(s: Shelf) {
  const input = h<HTMLInputElement>('input.renames', { value: s.name, spellcheck: false, 'aria-label': t('folders.rename') });
  let over = false;
  const call = async (name: string) => {
    const f = mail.folderById.get(s.folder!.id);
    if (!f || !(await store.callFolder(f, name))) return false;
    if (boxes.shelf.key === s.key) (boxes.shelf.name = name), (app.name.textContent = name), app.side.name('folder', name);
    return true;
  };
  const end = async (keep: boolean) => {
    if (over) return;
    over = true;
    const name = input.value.trim();
    input.replaceWith(app.name);
    if (!keep || !name || name === s.name) return;
    app.name.textContent = name;
    if (await call(name)) app.did('folder', () => t('folders.renamed', { name }), () => void call(s.name));
    else app.name.textContent = s.name;
  };
  input.addEventListener('keydown', (e) => (e.stopPropagation(), e.key === 'Enter' ? void end(true) : e.key === 'Escape' && void end(false)));
  input.addEventListener('blur', () => void end(true));
  app.name.replaceWith(input);
  input.focus({ preventScroll: true });
  input.select();
}
/** Into which other one it can be put. */
function nest(f: Folder, from: HTMLElement) {
  const all = boxes.shelves(String(f.accountId)).filter((s) => store.canNest(f, s.folder!));
  menu(from, [
    ...(store.canNest(f, null) ? [{ label: t('look.folder.top'), icon: I.up, does: () => void store.nestFolder(f, null) }] : []),
    ...all.map((s): Item => ({ label: s.name, ...look(s.folder!), deep: s.deep, also: path(s.folder!), does: () => void store.nestFolder(f, s.folder!) })),
  ], { w: 236, way: app.at.phone ? ['up', 'down'] : ['down', 'right'], align: 'start', find: all.length > 8 ? { holder: t('look.folder.find') } : undefined });
}
/** What one can do with a place itself. */
export function shelfItems(s: Shelf, from: HTMLElement): { items: Item[]; above?: HTMLElement } {
  const f = s.folder ? (mail.folderById.get(s.folder.id) ?? s.folder) : null;
  const b = s.key as boxes.Box;
  const role = b === 'spam' ? 'junk' : b;
  // Of all accounts together only what is one and the same for all of them.
  const fixed = f ?? (accounts.length === 1 || app.lens ? mail.roleFolder(+(app.lens ?? accounts[0].id), role as 'inbox') : null);
  const own = !!f && !store.isFixed(f);
  const category = !!f && store.isCategory(f);
  const here = app.isMail(app.box()) && (f ? boxes.shelf.key === s.key : app.kind(app.mailbox()) === b);
  const open = () => here || app.goShelf(s);
  const whose = fixed ? account(String(fixed.accountId)).real : null;
  const hue = f?.kind === 'label' || (!!f && mail.byLabel(whose!));
  // Folders lie in others, in the inbox and in the archive. Labels lie only in labels.
  const holds = !category && (own || (!!whose && !mail.byLabel(whose) && (b === 'inbox' || b === 'archive')));
  const hues = own && hue ? h('div.hues', { role: 'group', 'aria-label': t('folders.color') }, [null, ...store.labelColors].map((c) => h(`button.hue${(c?.hex ?? null) === (f!.color ?? null) ? '.on' : ''}`, {
    type: 'button', style: { '--c': c?.hex ?? 'rgb(var(--ink) / .3)' }, title: c ? t('folders.colorName', { color: c.name }) : t('folders.noColor'), 'aria-label': c ? t('folders.colorName', { color: c.name }) : t('folders.noColor'), onclick: () => (card?.shut(), void store.setFolderColor(f!, c?.hex ?? null)),
  }))) : undefined;
  const items: Item[] = [
    ...((here && b !== 'drafts') || (b === 'inbox' && boxes.unread(b)) ? [{ label: t('threadList.markAllRead'), icon: I.dot, does: () => void app.quiet(undefined, here ? undefined : b) }] : []),
    ...(own && !category ? [{ label: t('folders.renameItem'), icon: I.pen, does: () => (open(), rename(s)) }] : []),
    ...(holds ? [{ label: t(hue ? 'folders.newSublabel' : 'folders.newSubfolder'), icon: I.plus, does: () => void store.newFolder(whose!, fixed!) }] : []),
    ...(own && !category ? [{ label: t('look.folder.into'), icon: I.shelf, does: () => nest(f!, from) }] : []),
    // Microsoft 365 takes no messages from apps.
    ...(fixed?.selectable && !category && whose!.kind !== 'microsoft' ? [{ label: t('folders.importMessages'), icon: I.fetch, line: own || here, does: () => void store.importInto(fixed) }] : []),
    ...(fixed?.selectable ? [{ label: t('folders.exportMessages'), icon: I.save, does: () => void store.exportFolder(fixed) }] : []),
    ...(b === 'trash' || b === 'spam' ? [{ label: t(b === 'trash' ? 'folders.emptyTrash' : 'folders.emptySpam'), icon: I.trash, line: true, does: () => void empty(b) }] : []),
    ...(own ? [{ label: t(f!.kind === 'label' ? 'folders.deleteLabelItem' : 'folders.deleteFolderItem'), icon: I.trash, line: true, does: () => void store.deleteFolder(f!) }] : []),
  ];
  return { items, above: hues };
}
function shelfMenu(s: Shelf, from: HTMLElement) {
  const { items, above } = shelfItems(s, from);
  return menu(from, items, { w: 232, way: ['down', 'right'], align: 'start', above });
}
/** The trash or the spam of all accounts one looks at. */
async function empty(b: 'trash' | 'spam') {
  const all = accounts.filter((a) => !app.lens || a.id === app.lens).map((a) => mail.roleFolder(+a.id, b === 'trash' ? 'trash' : 'junk')).filter((f): f is Folder => !!f);
  if (all.length === 1) return store.emptyFolder(all[0]);
  await mail.loadFolders();
  const count = all.reduce((n, f) => n + store.conversationCount(mail.folderById.get(f.id) ?? f), 0);
  if (!count) return void toasts.show(t('folders.alreadyEmpty', { role: b === 'trash' ? 'trash' : 'junk' }));
  if (!(await mail.confirmDeleteForever(count))) return;
  try {
    let gone = 0;
    for (const f of all) gone += await api.folder.empty(f.id);
    boxes.renew();
    toasts.show(t('mail.deletedCount', { count: gone }));
  } catch (e) {
    toasts.error(errorMessage(e));
  }
}
// The name of the place one is in: pressing it says what one can do with all of it.
const opener = h('button.icon.of-place', { type: 'button', title: t('common.more'), 'aria-label': t('common.more'), html: I.down, onclick: () => place() });
const place = () => {
  const b = app.box();
  if (!app.isMail(b)) return;
  shelfMenu(b === 'folder' ? { ...boxes.shelf } : { key: app.kind(b), name: app.nameOf(b) }, app.name);
};
// Behind the number, so that there is no hole between that and the name while nobody points at it.
app.tally.after(opener);
app.name.addEventListener('click', place);
const says = () => (opener.hidden = !app.isMail(app.box()));
app.onplaces.push(says);
/** What was thrown away or is spam goes for good in one go. */
app.shelved((all, b) => {
  if ((b !== 'trash' && b !== 'spam') || !all.length) return all;
  return [app.free(`about ${b}`, h('div.shelf-says', null, h('span'), h('button.soft', { type: 'button', onclick: () => void empty(b) }, t(b === 'trash' ? 'folders.emptyTrash' : 'folders.emptySpam'))), 48), ...all];
});

// ---------- A letter ----------

/** Something that waits to go out. */
function waiting(el: HTMLElement, r: Row): Item[] {
  const l = r.letter!;
  const { state } = l.outbox!;
  if (state === 'sending' || state === 'checking') return [{ label: t(state === 'sending' ? 'outbox.sending' : 'outbox.checking'), icon: I.send }];
  return [
    { label: t(state === 'failed' ? 'outbox.tryAgain' : state === 'unsure' ? 'outbox.sendAgain' : 'outbox.sendNow'), icon: I.send, does: () => void boxes.sendNow(l) },
    { label: t('look.ask.other'), hint: 'H', icon: I.later, does: () => ask(el, r) },
    { label: t('common.edit'), hint: '↵', icon: I.pen, does: () => app.ondraft(l) },
  ];
}
/** On paper, or into a file as which one can keep it. */
export function print(l = page.letter) {
  const m = l === page.letter ? page.last() : l?.messages?.at(-1);
  if (m) printMessage(m, loads(m, l?.box === 'spam'));
  else if (l) void boxes.read(l).then(() => l.messages?.length && print(l));
}
export function more(el: HTMLElement, r: Row, all = false) {
  const l = r.letter!;
  const p = people[l.who];
  const { phone } = app.at;
  const open = app.open.to && page.letter === l && !app.other;
  const beside = !!el.closest('.row') || el.classList.contains('spot');
  if (l.outbox) return void menu(el, waiting(el, r), { w: 232, align: beside ? 'start' : 'end' });
  const [trash, spam, draft] = [l.box === 'trash', l.box === 'spam', l.box === 'drafts'];
  // What one does most often. In a hand it lies above everything else, large enough for a thumb.
  const often: Item[] = draft ? [] : [
    { label: t('threadList.forward'), hint: '⇧F', icon: I.forward, does: () => void answers.forward(l) },
    { label: t('threadList.move'), hint: 'V', icon: I.shelf, does: () => folders(el, (s) => puts(r, s), [l]) },
    { label: t('look.todo'), hint: 'T', icon: I.check, does: () => void app.todo(r) },
    { label: phone ? t(l.unread ? 'look.letter.read' : 'look.letter.unread') : t(l.unread ? 'threadList.markRead' : 'message.markUnread'), hint: 'U', icon: I.dot, does: () => app.unreadAgain(r) },
  ];
  // Whoever presses on it with the other button has none of what lies beside it: that, and nothing one needs once a year.
  if (el.classList.contains('spot') && !draft && !all) {
    menu(el, [
      ...(l.who === 'us' ? [] : [{ label: t('threadList.reply'), hint: 'R', icon: I.reply, does: () => void answers.reply(l) }]),
      ...(l.who === 'us' || !several(l.messages?.findLast((m) => !m.flags.draft)) ? [] : [{ label: t('settings.general.replyAll'), hint: 'A', icon: I.replies, does: () => void answers.reply(l, true) }]),
      often[0],
      { label: app.putsAs([l])[1], hint: 'E', icon: app.putsAs([l])[0], does: () => app.archive(r) },
      { label: t('look.later'), hint: 'H', icon: I.later, does: () => ask(el, r, undefined, 'start') },
      { label: t(l.ear ? 'threadList.unstar' : 'threadList.star'), hint: 'S', icon: I.star, does: () => app.star(r) },
      { ...often[3], line: true }, often[1], often[2],
      ...(spam ? [] : [{ label: t('mailbox.junk'), hint: '!', icon: I.shieldline, line: true, does: () => app.archive(r, 'spam') }]),
      { label: t(trash ? 'threadList.deleteForever' : 'common.delete'), hint: '#', icon: I.trash, does: () => app.archive(r, 'trash') },
      { label: t('common.more'), icon: I.more, line: true, does: () => void after(calm() ? 0 : 130, () => more(el, r, true)) },
    ], { w: 226, align: 'start', bare: true });
    return;
  }
  const c = menu(el, [
    ...(phone || all ? [] : often),
    ...(draft ? [{ label: t('message.editDraft'), hint: '↵', icon: I.pen, does: () => app.ondraft(l) }] : []),
    ...(open && replies.left ? [{ label: replies.left.title, icon: I.spark, does: () => replies.left?.click() }] : []),
    // On a narrow page there is no room for the star itself.
    ...(phone && !draft && !page.star.getClientRects().length ? [{ label: t(l.ear ? 'threadList.unstar' : 'threadList.star'), icon: I.star, does: () => app.star(r) }] : []),
    ...(labelled(l) ? [{ label: t(mail.byLabel(account(l.to).real) ? 'threadList.labelMenu' : 'threadList.categorizeMenu'), hint: 'L', icon: I.tagged, does: () => labels(el, [l]) }] : []),
    ...(draft || trash || spam ? [] : [{ label: t(l.mute ? 'reader.unmute' : 'reader.mute'), hint: 'M', icon: l.mute ? I.bells : I.mute, does: () => app.mute(r) }]),
    ...(draft ? [] : [
      { label: t('look.letter.details'), icon: I.info, line: phone, does: () => (open ? page.details() : (app.show(r), after(calm() ? 0 : 340, () => page.letter === l && page.details()))) },
      { label: t('message.print'), icon: I.print, does: () => print(l) },
      { label: t('message.forwardAsAttachment'), icon: I.clip, does: () => void answers.attach(l) },
      ...(open || app.at.alone ? [] : [{ label: t('look.pick.several'), hint: 'X', icon: I.picks, does: () => begin(r) }]),
      ...(!api.windowed || phone || app.at.alone ? [] : [{ label: t('view.openInWindow'), hint: '⇧↵', icon: I.grow, does: () => mail.openWindow(l.row) }]),
    ]),
    ...(draft ? [] : spam ? [{ label: t('threadList.notSpam'), icon: I.shieldline, line: true, does: () => app.archive(r, 'inbox') }] : [{ label: t('mailbox.junk'), hint: '!', icon: I.shieldline, line: true, does: () => app.archive(r, 'spam') }]),
    { label: t(trash ? 'threadList.deleteForever' : 'common.delete'), hint: '#', icon: I.trash, line: draft, does: () => app.archive(r, 'trash') },
    ...(draft || l.who === 'you' || l.who === 'us' || !p.mail ? [] : [
      { label: p.name, head: face(l.who, 16) },
      { label: t(p.machine ? 'look.about.machine' : 'look.about.person'), icon: I.humans, does: () => person(l.who, el, l) },
      isBlocked(p.mail) ? { label: t('message.unblockSender'), icon: I.shieldline, does: () => unblock(p.mail) } : { label: t('message.blockSender'), icon: I.shieldline, does: () => void blocks(p) },
    ]),
  ], { w: phone ? 270 : 240, align: beside ? 'start' : 'end', above: phone && often.length ? h('div.tops', null, often.map((x) => h('button.top', { type: 'button', 'data-slide': '', onclick: () => (c.shut(), x.does!()) }, h('i', { html: x.icon! }), h('span', short(x.label), x.label)))) : undefined });
}
page.onwhole = (row) => (app.at.alone ? mail.openWindow(row) : void opens(boxes.letterOf(row)));
/** Two short words stay in one line. */
function short(label: string) {
  return label.length < 11 ? { style: { whiteSpace: 'nowrap' } } : null;
}
/** Whether anybody else has it. Of what isn't here yet nobody knows. */
const several = (m?: MessageView) => !m || new Set([...m.to, ...m.cc, ...(m.from ? [m.from] : [])].map((a) => a.email.toLowerCase()).filter((x) => !mail.meEmails.has(x))).size > 1;
/** What one can do with one message of several. */
page.onmore = (s, from, l) => {
  const { m } = s;
  const last = page.last()?.id === m.id;
  menu(from, [
    ...(l.outbox ? [] : [
      { label: t(last ? 'threadList.reply' : 'look.reply.here'), icon: I.reply, does: () => void answers.reply(l, false, m.id) },
      ...(several(m) ? [{ label: t('settings.general.replyAll'), icon: I.replies, does: () => void answers.reply(l, true, m.id) }] : []),
      { label: t('threadList.forward'), icon: I.forward, does: () => void answers.forward(l, m.id) },
      { label: t('message.forwardAsAttachment'), icon: I.clip, does: () => compose.forwardAsAttachment(m) },
    ]),
    ...(s.mine ? [] : [
      ...(ai.ready ? [{ label: t('message.addToCalendar'), icon: I.days, line: true, does: () => void looks(m, l, from) }] : []),
      { label: t('message.markUnread'), icon: I.dot, line: !ai.ready, does: () => void unread(m, l) },
    ]),
    { label: t('look.letter.details'), icon: I.info, line: true, does: () => s.details() },
    { label: t('message.print'), icon: I.print, does: () => printMessage(m, loads(m, l.box === 'spam')) },
    { label: t('message.saveAs'), icon: I.save, does: () => void s.save() },
  ], { w: 248, way: ['down', 'left', 'up'], align: from.classList.contains('spot') ? 'start' : 'end' });
};
/** One of them is new again, and the conversation with it. */
async function unread(m: MessageView, l: Letter) {
  await mail.markMessageRead(m, false).catch((e: unknown) => toasts.error(errorMessage(e)));
  l.unread = true;
  app.list.rows.find((r) => r.letter === l && !r.gone)?.fresh();
}
/** When what stands in it takes place. What the letter says in so many words is found without asking anybody; this reads all of it. */
async function looks(m: MessageView, l: Letter, from: HTMLElement) {
  app.toast.say('looks', () => t('message.lookingForEvents'), false, 60_000);
  let all: ExtractedEvent[] = [];
  try {
    all = JSON.parse(await ai.run({ kind: 'extractEvents', messageId: m.id }).promise) as ExtractedEvent[];
  } catch (e) {
    app.toast.shut();
    return void toasts.error(errorMessage(e));
  }
  app.toast.shut();
  const notes = all.map((e) => found(e, l)).filter((n): n is Note => !!n);
  const lies = (n: Note) => { const real = keep(n, l.who, l.to); if (real) app.time.point(real); };
  if (!notes.length) app.toast.say('looks', () => t('message.noEventsFound'), false, 2600);
  else if (notes.length === 1) lies(notes[0]);
  else menu(from.isConnected ? from : page.star, notes.map((n) => ({ label: n.title, hint: n.allDay ? date3(n.day) : timed(date3(n.day), clock(n.from)), icon: I.days, does: () => lies(n), enter: () => app.time.point({ ...n, ghost: true }) })), { w: 320, way: ['down', 'left', 'up'], align: 'end', onshut: (taken) => taken || app.about(l) });
}
function found(e: ExtractedEvent, l: Letter): Note | null {
  const [a, b] = [e.start, e.end ?? ''].map((x) => new Date(e.all_day && x ? `${x.slice(0, 10)}T00:00:00` : x).getTime());
  if (Number.isNaN(a)) return null;
  const end = b > a ? b : a + ui.settings.defaultEventMinutes * 60_000;
  const base = { id: 'heard', title: e.title || l.subject, who: [l.who], place: e.location ?? undefined, note: e.description ?? undefined, letter: l.id };
  if (e.all_day) return { ...base, day: dayOf(a), from: 0, to: 1440, allDay: true, until: b > a ? dayOf(b) : undefined };
  return { ...base, day: dayOf(a), from: minOf(a), to: minOf(a) + Math.max(5, Math.round((end - a) / 6e4)) };
}

// ---------- Whoever writes ----------

/** Two rules hold what one has said about somebody: who may not disturb, and who goes past the inbox. They are among the others in the settings. */
const RULES = { quiet: ['quiet-senders', { kind: 'mute' }], past: ['past-the-inbox', { kind: 'archive' }] } as const satisfies Record<string, readonly [string, RuleAction]>;
type Said = keyof typeof RULES;
const rule = (k: Said) => ui.settings.rules.find((r) => r.id === RULES[k][0]);
export const saidOf = (k: Said, email: string) => !!rule(k)?.conditions.some((c) => c.value === email);
export function say(k: Said, email: string, on: boolean) {
  const [id, action] = RULES[k];
  const was = rule(k);
  const rest = (was?.conditions ?? []).filter((c) => c.value !== email);
  const conditions = on ? [...rest, { field: 'from' as const, op: 'is' as const, value: email }] : rest;
  const now: MailRule = { ...(was ?? { id, name: t(k === 'quiet' ? 'look.rule.quiet' : 'look.rule.past'), enabled: true, accountId: null, match: 'any', actions: [action], stop: false }), conditions };
  const others = ui.settings.rules.filter((r) => r.id !== id);
  ui.set('rules', !conditions.length ? others : was ? ui.settings.rules.map((r) => (r.id === id ? now : r)) : [...others, now]);
}
const trusts = (email: string) => ui.settings.trustedSenders.includes(email);
/** What is next with somebody, within the next two months. */
async function next(id: Id) {
  const all = await api.calendar.occurrences(Date.now(), dateOf(62).getTime()).catch(() => [] as Occurrence[]);
  return all.map((o) => noteOf(o, `n${o.key}`)).filter((e) => e.who.includes(id) && !e.no && (e.day || e.allDay || e.to > NOW)).sort((a, b) => a.day - b.day || a.from - b.from)[0] ?? null;
}
/** One doesn't go on reading somebody one has blocked: what is open of them goes along with the rest. */
async function blocks(p: Person) {
  if ((await blockSender({ name: p.name, email: p.mail })) && app.open.to && !app.other && people[page.letter?.who ?? ''] === p) app.shut();
}
/** Everything between you and somebody, in short. `l`: the letter one was at. */
export function person(id: Id, el: HTMLElement, l: Letter | null = page.letter) {
  const p = people[id];
  if (!p?.mail) return;
  const email = p.mail.toLowerCase();
  const star = h('button.icon', { type: 'button', onclick: () => void vips.set({ name: p.name === p.mail ? null : p.name, email: p.mail }, !vips.has(email)).then(vip) });
  const vip = () => {
    p.vip = vips.has(email);
    draw(star, p.vip ? I.stars16 : I.star);
    star.title = t(p.vip ? 'vip.remove' : 'vip.add');
    star.setAttribute('aria-label', star.title);
  };
  vip();
  const link = (says: string, icon: Item['icon'], f: () => void) => h('button.link', { type: 'button', onclick: f }, h('i', { html: icon! }), h('span', null, says));
  const line = (says: string, on: boolean, change: (on: boolean) => void) => {
    const knob = toggle(on, change, says);
    return h('div', { onclick: (e: Event) => !knob.contains(e.target as Node) && knob.click() }, h('span', null, says), knob);
  };
  const go = (f: () => void) => () => (card.shut(), f());
  const leaves = h('div.leaves');
  const content = h('div.note.person', null,
    h('header', null, face(id, 40), h('div.by', null, h('b', null, p.name), p.name === p.mail ? null : h('small.selectable', { title: t('mailFrame.copyAddress'), onclick: () => getSelection()?.isCollapsed && void copy(p.mail) }, p.mail)), star),
    p.machine
      ? h('div.says-so', null,
          line(t('look.about.inbox'), !saidOf('past', email), (on) => say('past', email, !on)),
          line(t('look.about.loud'), !saidOf('quiet', email), (on) => say('quiet', email, !on)),
          ui.settings.loadRemoteImages === 'always' ? null : line(t('look.about.pictures'), trusts(email), (on) => ui.set('trustedSenders', on ? [...new Set([...ui.settings.trustedSenders, email])] : ui.settings.trustedSenders.filter((x) => x !== email))))
      : h('div.two', null,
          h('button.soft', { type: 'button', onclick: go(() => answers.write(id)) }, h('i', { html: I.pen }), t('aiCompose.write')),
          h('button.soft', { type: 'button', onclick: go(() => app.whom(id)) }, h('i', { html: I.about }), t('look.about.all'))),
    leaves);
  const m = l && l.who === id ? l.messages?.findLast((x) => x.unsubscribe) : undefined;
  leaves.append(...[
    p.machine && m ? link(t('message.unsubscribe'), I.stop, go(() => void off(m.id, email))) : null,
    isBlocked(email) ? link(t('message.unblockSender'), I.shieldline, go(() => unblock(email))) : link(t('message.blockSender'), I.shieldline, go(() => void blocks(p))),
    link(t('message.createRule'), I.sieve, go(() => {
      ui.rulesDraft = { id: '', name: p.name, enabled: true, accountId: l ? +l.to : null, match: 'all', conditions: [{ field: 'from', op: 'contains', value: p.mail }], actions: [{ kind: 'archive' }], stop: false };
      ui.open('settings', 'rules');
    })),
  ].filter((x): x is HTMLElement => !!x));
  const folds = new Folds(content, () => card.fit());
  const card: Card = new Card(el, content, { w: 308, way: ['down', 'left', 'up'], pad: 4, r: 24, align: 'start' });
  // What was, and what comes: as soon as it is known.
  void Promise.all([p.machine ? null : next(id), boxes.from(id, 4).catch(() => [])]).then(([e, all]) => {
    if (!content.isConnected || p.machine) return;
    const some = all.filter((x) => x !== l).slice(0, 3);
    folds.change(() => leaves.before(...[
      e && h('div.wrote', null, h('small', null, t('look.about.next')), h('button', { type: 'button', onclick: (ev: Event) => {
        const from = ev.currentTarget as HTMLElement;
        const here = app.time.book.get(e.id) ?? app.time.book.get(whole(e.id)) ?? e;
        see(here, from, () => el);
      } }, h('i', { html: I.days }), h('span', null, h('b', null, e.title), h('small', null, e.allDay ? dayName(e.day) : timed(dayName(e.day), clock(e.from)))))),
      some.length ? h('div.wrote', null, h('small', null, t('look.about.last')), some.map((x) => h('button', { type: 'button', onclick: go(() => opens(x)) }, h('i', { html: x.mine ? I.reply : I.letter }), h('span', null, h('b', null, x.subject), h('small', null, x.first))))) : null,
    ].filter((x): x is HTMLElement => !!x)));
  });
}
async function copy(s: string) {
  await navigator.clipboard.writeText(s).catch(() => {});
  app.toast.say('copied', () => t('message.addressCopied'), false, 1800);
}
/** They don't write any more, if they keep to it. */
async function off(message: number, email: string) {
  try {
    const done = await api.unsubscribe(message);
    // The list of all of them then knows that one has left.
    if (done) ui.set('unsubscribed', { ...ui.settings.unsubscribed, [email]: Date.now() });
    toasts.show(t(done ? 'message.unsubscribed' : 'message.unsubscribePageOpened'), { kind: 'success' });
  } catch (e) {
    toasts.error(errorMessage(e));
  }
}
does.who = (id, el) => person(id, el, null);
page.inner.addEventListener('click', (e) => {
  const f = (e.target as Element).closest<HTMLElement>('.said > header > .face, .said > header .by b');
  const id = f?.closest<HTMLElement>('.said')?.dataset.who;
  if (f && id && id !== 'you' && id !== 'us') person(id, f.closest('header')!.querySelector<HTMLElement>('.face')!);
});

// ---------- What lies on it ----------

/** The folder and the labels a letter has: small below its subject. Pressing one goes there. */
page.labels = (l) => {
  const all = l.row.folderIds.map((id) => mail.folderById.get(id)).filter((f): f is Folder => !!f && !f.role);
  if (!all.length) return null;
  return h('div.lies-in', null, all.map((f) => h('button.lies', { type: 'button', style: f.color ? { '--c': f.color } : null, title: path(f), onclick: () => app.goShelf(shelfOf(f)) }, f.color ? h('i.cal-dot') : h('i', { html: f.kind === 'label' ? I.tagged : I.shelf }), h('span', null, f.name))));
};
