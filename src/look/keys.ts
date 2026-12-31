// What the keys do.
import { api, type AskedOfLetter } from '../lib/api';
import { compose } from '../lib/stores/compose.svelte';
import { dialogs } from '../lib/stores/dialogs.svelte';
import { mail } from '../lib/stores/mail.svelte';
import { errorMessage, toasts } from '../lib/stores/toasts.svelte';
import { typedAhead } from '../lib/utils/ahead';
import { ctrl, mac } from '../lib/utils/keys';
import * as a from './app';
import { at, list, open, page, time } from './app';
import { ask as later } from './mail/later';
import { answers } from './mail/desks';
import { folders, labelled, labels, more, print, puts } from './mail/more';
import { open as open_ } from './me';
import * as pick from './mail/pick';
import * as sieve from './mail/sieve';
import type { Place } from './side';
import { key_ as folk } from './people';
import { key_ as todos, nudge } from './todo';
import { accounts, t } from './world';

let chord = 0;
/** G and then where to. */
const TO: Record<string, Place> = { i: 'inbox', l: 'later', s: 'starred', t: 'sent', d: 'drafts', a: 'archive', '!': 'spam', '#': 'trash', c: 'calendar', k: 'todo', p: 'people' };
const typing = (el: HTMLElement) => !!el.closest?.('input, textarea, select, [contenteditable]:not([contenteditable="false"])');
/** What one can do in a window of its own: whatever one does with one letter. */
const ALONE = /^(?:[ npeyshbmtvlzrafuc;+=\-!#.FNP]|Page(?:Up|Down)|Home|End|Delete|Escape|ContextMenu|F10)$/;
/** The button in the letter that does it, if that is there to be seen; else the row it is about. */
const at_ = (id: string): HTMLElement | null => {
  const b = open.to && !a.other ? page.bar.querySelector<HTMLElement>(`.icon.${id}`) : null;
  return b?.offsetWidth ? b : list.cur && !list.cur.gone && list.cur.here ? list.cur.el : null;
};
export function keys(e: KeyboardEvent) {
  // What lies above everything has the keyboard until it is shut.
  if (e.defaultPrevented || dialogs.current) return;
  // What one is about to write in is on its way here: what is typed already goes into it.
  if (typedAhead(e)) return;
  const el = e.target as HTMLElement;
  // On a Mac the key above Enter is the one that deletes.
  const k = mac && e.key === 'Backspace' ? 'Delete' : e.key;
  // One field for everything: letters, people, appointments, and whatever one can do.
  if (ctrl(e) && !e.altKey && !e.shiftKey && k.toLowerCase() === 'k' && !at.alone && !el.closest?.('[contenteditable]:not([contenteditable="false"])')) return e.preventDefault(), a.go('find');
  // These two are the same wherever one is, also while one is typing. A browser keeps the first one for itself.
  if (ctrl(e) && !e.altKey && !e.shiftKey && k.toLowerCase() === 'n') return e.preventDefault(), writes();
  if (ctrl(e) && !e.altKey && !e.shiftKey && k === ',' && !at.alone) return e.preventDefault(), a.go('settings');
  if (typing(el)) return;
  if (ctrl(e) && !e.altKey && !e.shiftKey) {
    if (k.toLowerCase() === 'a' && a.mail() && !at.alone && !(open.to && !a.other)) return e.preventDefault(), pick.everything();
    if (k.toLowerCase() === 'p' && open.to && page.letter && !a.other) return e.preventDefault(), print();
    // There one takes back what one did with it, and an arrow leads to the top or the end of what one reads.
    if (mac && k.toLowerCase() === 'z') return e.preventDefault(), a.undo();
    if (mac && open.to && /^Arrow(Up|Down)$/.test(k) && does(e, k === 'ArrowUp' ? 'Home' : 'End')) e.preventDefault();
    return;
  }
  if (e.altKey && !e.ctrlKey && !e.metaKey && at.place === 'todo' && /^Arrow(Up|Down)$/.test(k) && nudge(k === 'ArrowUp' ? -1 : 1)) return e.preventDefault();
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  if ((k === 'Enter' || k === ' ') && el.closest?.('button, a, select')) return;
  if (does(e, k)) e.preventDefault();
}
/** What the menu of a Mac does with a letter, by the key that does the same. */
const LETTER: Record<AskedOfLetter, string> = { reply: 'r', replyAll: 'a', forward: 'f', archive: 'e', later: 'h', move: 'v', star: 's', unread: 'u', junk: '!', trash: '#' };
export const isOfLetter = (what: string): what is AskedOfLetter => what in LETTER;
/** Whoever is writing doesn't mean the letter behind it. */
export const ofLetter = (what: AskedOfLetter) => {
  if (dialogs.current || typing(document.activeElement as HTMLElement) || at.place === 'calendar') return;
  // A key takes a letter out of the archive again. In a menu the same word can only mean one of the two.
  const to = what === 'archive' ? 'archive' : what === 'junk' ? 'spam' : null;
  if (!to) return void does(new KeyboardEvent('keydown', { key: LETTER[what] }), LETTER[what]);
  if (pick.picked().length) pick.archive(to);
  else if (row()) a.archive(row(), to);
};
/** A new letter. From a window of its own it gets one, too. */
const writes = () => void (at.alone ? api.windows.open('compose', null, t('composer.titleNewMessage')).catch((e) => toasts.error(errorMessage(e))) : compose.new());
const row = () => (list.cur && !list.cur.gone && list.cur.letter && (list.flap.on.to || open.to) ? list.cur : null);
function does(e: KeyboardEvent, k: string): boolean {
  const calendar = at.place === 'calendar';
  if (at.alone && !ALONE.test(k)) return false;
  if (at.alone && k === 'c') return writes(), true;
  if (chord && performance.now() - chord < 900) {
    chord = 0;
    if (k === 'm') return a.go(a.box()), true;
    if (k === 'o') return a.onfolder(a.side.ways.get('folder')!), true;
    if (TO[k]) return a.go(TO[k]), true;
  }
  if (k === 'g') return (chord = performance.now()), true;
  if (!calendar && a.mail() && pick.key(e)) return true;
  if (k === 'j' || k === 'ArrowDown' || k === 'k' || k === 'ArrowUp') {
    const by = k === 'j' || k === 'ArrowDown' ? 1 : -1;
    if (calendar) return time.go(by), true;
    if (!a.mail()) return true;
    const was = list.cur;
    const r = list.move(by);
    if (r && r !== was && open.to && (r.letter || r.item)) a.show(r, by);
    return true;
  }
  if (calendar && (k === 'ArrowLeft' || k === 'ArrowRight')) return time.go(k === 'ArrowLeft' ? -1 : 1), true;
  if (k === 'Enter' && e.shiftKey) return row() && api.windowed && mail.openWindow(row()!.letter!.row), true;
  if (k === 'Enter' || k === 'o') return !calendar && list.cur && a.show(list.cur), true;
  if (k === 'Escape') return calendar ? a.go(a.box()) : open.to ? a.shut() : a.box() !== 'inbox' ? a.go('inbox') : a.lens && a.through(null), true;
  if (k === '0') return a.go(calendar ? a.box() : 'calendar'), true;
  if (/^[1-9]$/.test(k)) return a.through([null, ...accounts.map((x) => x.id)][+k - 1] ?? null), true;
  if (k === 'z') return a.undo(), true;
  if (k === '/') return a.go('find'), true;
  if (k === ',') return a.go('settings'), true;
  if (k === '?') return open_('keys'), true;
  if (a.box() === 'people' && !calendar && folk(e, k)) return true;
  if (k === 'c') return calendar ? time.onnew() : writes(), true;
  if (calendar) {
    if (k === 't') time.today();
    else if (k === 'n') time.onnew();
    else if (k === 'd') time.scale.pick(0);
    else if (k === 'x') time.scale.pick(1);
    else if (k === 'w') time.scale.pick(2);
    else if (k === 'm') time.scale.pick(3);
    else if (k === 'a') time.scale.pick(4);
    else return false;
    return true;
  }
  if (a.box() === 'todo' && todos(e, k)) return true;
  const r = row();
  const l = r?.letter ?? null;
  const reads = open.to && !!page.letter && !a.other;
  if (k === 'f' && !e.shiftKey && !reads) return sieve.ask(), true;
  // Further down in what one reads, like in every other page.
  if ((k === ' ' || k === 'PageDown' || k === 'PageUp') && open.to) {
    const { body } = a.other ? { body: a.other.el.querySelector('.body')! } : page;
    const by = k === 'PageUp' || (k === ' ' && e.shiftKey) ? -1 : 1;
    const end = by > 0 ? body.scrollTop >= body.scrollHeight - body.clientHeight - 2 : body.scrollTop < 2;
    // At its end the next one comes that one hasn't read; upwards the one before.
    if (end && k === ' ' && reads) {
      const n = by > 0 ? list.letters.slice(list.letters.indexOf(r!) + 1).find((x) => x.letter?.unread) : list.move(by);
      if (!n) a.toast.say('read', () => t('mail.noMoreUnread'), false, 1900);
      else if (n.letter && n !== r) list.take(n), list.reveal(n), a.show(n, by);
    } else body.scrollBy({ top: by * body.clientHeight * 0.86, behavior: 'smooth' });
    return true;
  }
  if ((k === 'Home' || k === 'End') && open.to) {
    const body = a.other ? a.other.el.querySelector('.body')! : page.body;
    return body.scrollTo({ top: k === 'Home' ? 0 : body.scrollHeight, behavior: 'smooth' }), true;
  }
  if (reads) {
    if (k === '-') return page.squeeze.by(1), true;
    if (k === '+' || k === '=') return page.squeeze.by(-1), true;
    if (k === 'n') return page.step(1), true;
    if (k === 'p') return page.step(-1), true;
    if (k === ';') return page.unfold(), true;
  }
  if (r && (k === 'ContextMenu' || (k === 'F10' && e.shiftKey))) {
    // The same as with the other button of the mouse, on the row one is at.
    const el = r.el.querySelector('.sub, .who, b') ?? r.el;
    const b = el.getBoundingClientRect();
    return el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: b.left + Math.min(24, b.width / 2), clientY: b.bottom - 4 })), true;
  }
  if (/^(?:Home|End|Page(?:Up|Down))$/.test(k)) {
    const by = k.startsWith('Page') ? Math.max(1, Math.floor((a.at.H - 200) / (r?.full || 48))) : 1e6;
    return list.move(k === 'Home' || k === 'PageUp' ? -by : by), true;
  }
  if (!r || !l) return false;
  if (k === 'e' || k === 'y') a.archive();
  else if (k === 's') a.star();
  else if (k === '#' || k === 'Delete') a.archive(r, 'trash');
  else if (k === '!') a.archive(r, l.box === 'spam' ? 'inbox' : 'spam');
  else if (k === 'u') a.unreadAgain(r);
  else if (k === 'm') a.mute(r);
  else if (k === 't') void a.todo(r);
  else if (k === 'h' || k === 'b') at_('later') && later(at_('later')!, r);
  else if (k === '.') at_('more') && more(at_('more')!, r);
  else if (k === 'v') {
    // A narrow letter has no button of its own for it.
    const from = [at_('move'), at_('more')].find((x) => x?.matches('.icon')) ?? at_('more');
    if (from) folders(from, (s) => puts(r, s), [l]);
  }
  else if (k === 'l') labelled(l) && at_('more') && labels(at_('more')!, [l]);
  else if (k === 'F' || k === 'f') void answers.forward(l);
  else if (k === 'r' || k === 'a') void answers.reply(l, k === 'a' || null);
  else return false;
  return true;
}
