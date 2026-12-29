// The main window is let go of while it stays hidden (src-tauri/src/main_window.rs): asked, it goes
// when nothing would be lost, and the next main window shows again where it was. So does the one of a
// newer version that takes this one's place.

import { api } from '../api';
import { cal } from './calendar.svelte';
import { compose, type Writing } from './compose.svelte';
import { dialogs } from './dialogs.svelte';
import { toasts } from './toasts.svelte';
import { ui } from './ui.svelte';
import { windows } from './windows.svelte';

/** What the window knows of itself (look/stay.ts): where it is, and whether nothing in it is going on. */
interface Itself {
  here(): object;
  rests(): boolean;
}
let itself: Itself | null = null;
export const keeps = (it: Itself) => void (itself = it);

/** Where the main window is, for the next one. A window that goes has nothing being written, unless it was saved. */
export const shown = (writing: Writing[] = []): object => ({ ...itself?.here(), writing });

/** Where the app is, kept in this tab for when the page is loaded again (a phone drops it whenever it needs the memory). */
const PLACE = 'envelope.place';

/** Where the app was before the page was loaded again; null where it starts anew. */
export function keptPlace(): unknown {
  if (__TARGET__ === 'desktop' || !(ui.phone || api.platform === 'web')) return null;
  try {
    return JSON.parse(sessionStorage.getItem(PLACE) ?? 'null');
  } catch {
    return null;
  }
}

/** Keeps where the app is as the page goes, or is put away: a phone may never come back to it. Returns how to stop. */
export function keepPlace(): () => void {
  if (__TARGET__ === 'desktop') return () => {};
  const write = () => {
    if (!itself || !(ui.phone || api.platform === 'web')) return;
    const writing = compose.list.flatMap((c) => (c.draftId === null ? [] : [{ draft: c.draftId, minimized: c.minimized }]));
    try {
      sessionStorage.setItem(PLACE, JSON.stringify(shown(writing)));
    } catch {
      /* no room, or not allowed: it starts in the inbox */
    }
  };
  const hidden = () => document.hidden && write();
  window.addEventListener('pagehide', write);
  document.addEventListener('visibilitychange', hidden);
  return () => {
    window.removeEventListener('pagehide', write);
    document.removeEventListener('visibilitychange', hidden);
  };
}

/** Pages that are put away stay where they are, and nobody sees them. */
const visible = (el: HTMLElement) => getComputedStyle(el).visibility !== 'hidden' && el.getClientRects().length > 0;

/** Text fields that can be typed in (not checkboxes, dates and the like). */
const TYPED = new Set(['text', 'search', 'email', 'url', 'tel', 'password', 'number']);

/**
 * Whether something typed is in a field and nowhere else. A field marked `data-kept` shows what is
 * saved (a task's title, saved as the field loses the focus, which a hidden window's field has
 * lost) or what the next window shows again (the search): what is in it is not lost.
 */
function typed(): boolean {
  for (const field of document.querySelectorAll<HTMLElement>('input, textarea, [contenteditable]:not([contenteditable="false"])')) {
    if (field.closest('[data-kept]') || !visible(field)) continue;
    if (field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement) {
      if (field.disabled || field.readOnly || (field instanceof HTMLInputElement && !TYPED.has(field.type))) continue;
      if (field.value.trim() !== '') return true;
    } else if (field.textContent?.trim()) return true;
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
    compose.list.length === 0 &&
    toasts.items.length === 0 &&
    windows.pending === 0 &&
    dialogs.queue.length === 0 &&
    cal.subscribing === null &&
    ![...document.querySelectorAll<HTMLElement>('[role="dialog"], [role="alertdialog"], [aria-modal="true"]')].some(visible) &&
    (itself?.rests() ?? true) &&
    !typed()
  );
}

/** Answers the backend asking whether the hidden window can go now (`ask`): it goes if it can. */
export function answer(ask: number) {
  if (quiet()) api.main.release(ask, shown()).catch(() => {});
}
