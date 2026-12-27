// The main window is let go of while it stays hidden (src-tauri/src/main_window.rs): asked, it goes
// when nothing would be lost, and the next main window shows again where it was. So does the one of a
// newer version that takes this one's place.

import { api } from '../api';
import type { ListFilter, Mailbox, TaskView } from '../api';
import { cal, type CalView } from './calendar.svelte';
import { compose, type Writing } from './compose.svelte';
import { people } from './contacts.svelte';
import { dialogs } from './dialogs.svelte';
import { mail } from './mail.svelte';
import { tasks } from './tasks.svelte';
import { toasts } from './toasts.svelte';
import { ui, type View } from './ui.svelte';
import { windows } from './windows.svelte';

/** Where the main window is: what it shows, not what is in it. */
interface Shown {
  view: View;
  mail: { mailbox: Mailbox; search: string; filter: ListFilter; category: string | null; open: number | null };
  calendar: { view: CalView; focus: number };
  tasks: { view: TaskView; selected: number | null; open: number | null };
  contacts: { book: number | null; group: number | null; query: string };
  writing: Writing[];
}

/** Where the main window is. A window that goes has nothing being written, unless it was saved for the next one. */
export function shown(writing: Writing[] = []): Shown {
  return $state.snapshot({
    view: ui.view,
    mail: { mailbox: mail.mailbox, search: mail.search, filter: mail.filter, category: mail.category, open: mail.detail ? mail.selectedId : null },
    calendar: { view: cal.view, focus: cal.focus },
    tasks: { view: tasks.view, selected: tasks.selectedId, open: tasks.openId },
    contacts: { book: people.bookId, group: people.groupId, query: people.query },
    writing,
  }) as Shown;
}

/** Where the app is, kept in this tab for when the page is loaded again (a phone drops it whenever it needs the memory). */
const PLACE = 'envelope.place';

/** Where the app was before the page was loaded again, for `showAgain`; null where it starts anew. */
export function keptPlace(): unknown {
  if (__TARGET__ === 'desktop' || !(ui.phone || api.platform === 'web')) return null;
  try {
    return JSON.parse(sessionStorage.getItem(PLACE) ?? 'null');
  } catch {
    return null;
  }
}

/** Keeps where the app is from now on. Returns how to stop. */
export function keepPlace(): () => void {
  if (__TARGET__ === 'desktop') return () => {};
  let place: string | null = null;
  const write = () => {
    if (place == null) return;
    try {
      sessionStorage.setItem(PLACE, place);
    } catch {
      /* no room, or not allowed: it starts in the inbox */
    }
    place = null;
  };
  // Also what changed a moment before the page goes.
  window.addEventListener('pagehide', write);
  const off = $effect.root(() => {
    $effect(() => {
      if (!ui.phone && api.platform !== 'web') return;
      place = JSON.stringify(shown());
      const timer = setTimeout(write, 150);
      return () => clearTimeout(timer);
    });
  });
  return () => {
    off();
    window.removeEventListener('pagehide', write);
  };
}

/** Text fields that can be typed in (not checkboxes, dates and the like). */
const TYPED = new Set(['text', 'search', 'email', 'url', 'tel', 'password', 'number']);

/**
 * Whether something typed is in a field and nowhere else. A field marked `data-kept` shows what is
 * saved (a task's title, saved as the field loses the focus, which a hidden window's field has
 * lost) or what the next window shows again (the search): what is in it is not lost.
 */
function typed(): boolean {
  for (const field of document.querySelectorAll<HTMLInputElement | HTMLTextAreaElement>('input, textarea')) {
    if (field.closest('[data-kept]') || field.disabled || field.readOnly) continue;
    if (field instanceof HTMLInputElement && !TYPED.has(field.type)) continue;
    if (field.value.trim() !== '') return true;
  }
  return false;
}

/**
 * Whether the window can go without anything being lost: nothing written, asked, edited, being
 * done (a call not answered yet) or with an Undo (every toast), and no dialog open.
 */
export function quiet(): boolean {
  return (
    api.busy() === 0 &&
    ui.overlay === null &&
    compose.list.length === 0 &&
    toasts.items.length === 0 &&
    windows.pending === 0 &&
    dialogs.queue.length === 0 &&
    people.editing === null &&
    cal.editor === null &&
    cal.scopeAsk === null &&
    cal.subscribing === null &&
    !document.querySelector('[role="dialog"], [role="alertdialog"], [aria-modal="true"]') &&
    !typed()
  );
}

/** Answers the backend asking whether the hidden window can go now (`ask`): it goes if it can. */
export function answer(ask: number) {
  if (quiet()) api.main.release(ask, shown()).catch(() => {});
}

/**
 * Shows again where the main window let go of was, before what it shows loads (`restored`, as
 * the backend kept it); then, once the folders and the list are there, the returned function
 * opens the conversation that was open, or the inbox if the folder was removed meanwhile, and what
 * was being written.
 */
export function showAgain(restored: unknown): (() => void) | null {
  const s = restored as Shown | null;
  if (!s?.mail) return null;
  ui.view = s.view;
  mail.mailbox = s.mail.mailbox;
  mail.search = s.mail.search;
  mail.filter = s.mail.filter;
  mail.category = s.mail.category;
  cal.view = s.calendar.view;
  cal.focus = s.calendar.focus;
  tasks.view = s.tasks.view;
  tasks.selectedId = s.tasks.selected;
  tasks.openId = s.tasks.open;
  people.bookId = s.contacts.book;
  people.groupId = s.contacts.group;
  people.query = s.contacts.query;
  const open = s.mail.open;
  return () => {
    const mailbox = mail.mailbox;
    let there: Promise<void> | undefined;
    if (mailbox.kind === 'folder' && !mail.folders.some((f) => f.id === mailbox.id)) mail.setMailbox({ kind: 'unified', role: 'inbox' }, false);
    else if (open != null) there = mail.reopen(open);
    // A reply goes under its conversation.
    if (s.writing?.length) void Promise.resolve(there).then(() => compose.openAgain(s.writing));
  };
}
