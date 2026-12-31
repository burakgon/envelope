// Where one is, so that one is there again: a window that nobody looks at is let go of after a while, a newer version
// begins in the place of this one, and a phone ends what it has put away whenever it needs the room.
import { compose, type Writing } from '../lib/stores/compose.svelte';
import { mail } from '../lib/stores/mail.svelte';
import { keeps } from '../lib/stores/release';
import * as app from './app';
import type { Place } from './side';
import { above } from './kit/above';
import { settle } from './kit/clock';
import { clamp } from './kit/spring';
import * as boxes from './mail/boxes';
import { writer } from './mail/desks';
import { finder } from './mail/find';
import { chosen } from './mail/sieve';
import { letter } from './time/note';
import { accounts, dateOf, dayOf, people, person, type Id } from './world';

const { list, time, at } = app;
interface Here {
  /** What the window looked like before this one was something else, and said it in other words. */
  look: 1;
  place: Place;
  /** Whose rows are in the list, also below the calendar. */
  box: Place;
  lens: Id | null;
  shelf: { key: string; name: string; folder: number | null } | null;
  words: string;
  only: Omit<typeof boxes.sieve, 'who'> & { who: [Id, string][] };
  /** What a place without letters is narrowed down to. */
  part: unknown;
  row: string | null;
  open: boolean;
  thread: number | null;
  y: number;
  day: number;
  month: boolean;
}

export const here = (): Here => {
  const box = app.box();
  // What one is writing lies over what one was reading.
  const writes = writer.on && !!app.other;
  const read = writes ? writer.over : app.open.to && !app.other ? app.page.letter : null;
  const { shelf, sieve } = boxes;
  return {
    look: 1, place: at.place, box, lens: app.lens,
    shelf: box === 'folder' ? { key: shelf.key, name: shelf.name, folder: shelf.folder?.id ?? null } : null,
    words: box === 'find' ? finder.input.value.trim() : '',
    only: { ...sieve, who: [...sieve.who].map((id) => [id, people[id].name]) },
    part: app.wheres.get(box)?.stays?.() ?? null,
    row: list.cur && !list.cur.gone ? list.cur.key : null,
    open: writes ? !!read : app.open.to > 0,
    thread: read?.row.threadId ?? read?.row.id ?? null,
    y: list.sy.to,
    day: dateOf(time.day).getTime(), month: time.month,
  };
};
/** Nothing is on its way, nothing is asked, and nothing can be taken back any more. */
const rests = () => !above.length && !boxes.busy() && !app.toast.el.classList.contains('on');
keeps({ here, rests });

const wait = (ms: number) => new Promise((f) => setTimeout(f, ms));
let busy = false;
/** Somebody does something, or asks for something from outside: they mean that, not where they were. */
export const meant = () => void (busy = true);
/** Back to where one was, without going there: it is simply there. What was open follows as soon as it is known. */
export async function returns(was: { look?: number; writing?: Writing[] } | null) {
  const h = was?.look === 1 ? (was as Here & { writing?: Writing[] }) : null;
  if (!h || !accounts.length) return;
  busy = false;
  for (const what of ['keydown', 'mousedown', 'touchstart']) addEventListener(what, meant, { capture: true, once: true });
  if (h.lens && accounts.some((a) => a.id === h.lens)) app.through(h.lens);
  const folder = h.shelf?.folder ? mail.folders.find((f) => f.id === h.shelf!.folder) : undefined;
  // It can be gone by now.
  if (h.box !== 'folder') h.box === 'find' && h.words ? finder.open(h.words) : app.go(h.box);
  else if (h.shelf && (!h.shelf.folder || folder)) app.goShelf({ key: h.shelf.key, name: folder?.name ?? h.shelf.name, folder, to: folder ? String(folder.accountId) : undefined });
  const w = app.wheres.get(app.box());
  if (w) w.returns?.(h.part);
  else Object.assign(boxes.sieve, h.only, { who: new Set(h.only.who.map(([id, name]) => person({ name, email: id }))) });
  chosen();
  const day = dayOf(h.day);
  if (h.place === 'calendar') app.go('calendar');
  if (day) time.show(day);
  if (h.place === 'calendar' && h.month && !at.phone) time.far(true);
  (document.activeElement as HTMLElement | null)?.blur();
  settle();

  const row = () => (h.row === null ? null : list.rows.find((r) => r.key === h.row && !r.gone) ?? null);
  const known = () => (app.isMail(h.box) || h.box === 'find' ? boxes.here(app.isMail(h.box) ? app.kind(h.box) : 'find').known : list.rows.length > 0);
  for (let i = 0; i < 50 && !row() && !(known() && i > 2) && !busy; i++) await wait(60);
  if (!busy && app.box() === h.box) {
    // Once more when something is open: the rows are higher then.
    const stands = () => (settle(), list.stand(h.y));
    stands();
    const r = row();
    if (h.open && r) app.show(r), stands(), list.reveal(r);
    else if (h.thread !== null) {
      const l = await boxes.fetch(h.thread);
      if (l && !busy) await letter(l), stands();
    } else if (r) list.take(r);
    // The calendar lay over it.
    if (h.place === 'calendar' && at.place !== 'calendar') app.go('calendar');
    settle();
  }
  for (const what of ['keydown', 'mousedown', 'touchstart']) removeEventListener(what, meant, true);
  // An answer goes on below what it answers.
  if (h.writing?.length) await compose.openAgain(h.writing);
}
