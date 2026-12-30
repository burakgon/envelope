// A window of its own has one thing in it: a conversation, or a letter one writes. It is the page one knows, only that
// nothing lies beside it. If something needs the hours, the calendar comes out for it. What is over shuts its window.
import { api } from '../lib/api';
import { compose } from '../lib/stores/compose.svelte';
import { toasts } from '../lib/stores/toasts.svelte';
import { ui } from '../lib/stores/ui.svelte';
import { windows } from '../lib/stores/windows.svelte';
import * as app from './app';
import { floats } from './kit/card';
import { calm, run } from './kit/clock';
import { draw } from './kit/dom';
import { I } from './kit/icons';
import { ring } from './kit/liquid';
import { clamp, smooth } from './kit/spring';
import * as boxes from './mail/boxes';
import { writer } from './mail/desks';
import { List } from './mail/list';
import { roof } from './roof';
import { t, type Letter } from './world';

const { liquid, time } = app;
const shows = () => app.open.to > 0 || compose.list.length > 0;
/** The main window isn't there to say what was done. So it is said here, and somebody may still want it back. */
const asks = () => toasts.items.some((x) => x.action?.undo);
/** What was done here is still on its way. */
const waits = () => windows.pending > 0 || boxes.busy() || floats.length > 0 || asks();

let ending = 0;
/** Nothing lies here any more. */
function ends() {
  if (ending) return;
  ending = window.setInterval(() => {
    if (shows() || asks()) seen(1);
    else if (floats.length) fades();
    if (!shows() && waits()) return;
    window.clearInterval(ending);
    ending = 0;
    if (!shows()) api.window.close();
  }, 30);
}
const seen = (k: number) => {
  if (k === liquid.there) return;
  liquid.there = k;
  roof.style.opacity = String(k);
  app.film();
};
/**
 * The letter flies off, and the window it was written in is gone before it is: only the envelope is left to see. Where
 * the system draws the corners there is no looking through the window.
 */
function fades() {
  if (liquid.there < 1 || calm() || liquid.round < 0) return;
  let k = 0;
  run((dt) => {
    k = clamp(k + dt / 0.42);
    seen(Math.min(0.999, 1 - smooth(0.1, 1, k)));
    return k < 1 && !shows() && !asks();
  });
}

/** `id`: of the conversation, or of what was begun to write. Without one it is a new letter. */
export async function alone(id: number | null) {
  // Here the calendar can only come and go.
  draw(time.grow, I.close);
  for (const k of ['title', 'aria-label']) time.grow.setAttribute(k, t('common.close'));
  time.ongrow = () => app.peek(false);
  app.onfold.push(ends);
  if (ui.window === 'compose') {
    const { about } = writer;
    const names = () => void api.window.setTitle(about.textContent?.trim() || t('composer.titleNewMessage')).catch(() => {});
    about.addEventListener('input', names);
    if (id === null) compose.new();
    else await compose.openDraft(id);
    return void setTimeout(names);
  }
  const l = id === null ? null : await boxes.fetch(id);
  if (!l) return;
  it = l;
  ring.was = ring.next = app.liningOf(l.to);
  lies(l);
  // It was on its way out, and stays now.
  windows.onback = () => shows() || (lies(l), void anew());
  api.window.setTitle(l.row.subject || t('common.noSubject')).catch(() => {});
}
let it: Letter | null = null;
function lies(l: Letter) {
  const r = List.row(l);
  app.list.fill([r]);
  app.show(r);
}
/** Something has happened to a conversation: this one is asked for again. */
export async function anew() {
  if (!it || !app.open.to) return;
  const { thread } = await api.thread(it.row.id).catch(() => ({ thread: null }));
  if (!thread) return;
  boxes.letterOf(thread);
  app.list.rows[0]?.fresh();
  if (app.page.letter === it) app.page.renew();
}
