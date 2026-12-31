// The back button of a phone, and its gesture from the edge of the screen: each takes one step back, and only from the
// inbox they leave the app. The history of the browser follows what is open here (stores/nav.svelte.ts), never the other
// way round. So the two stay in step, whatever closes something.
import { nav } from '../../lib/stores/nav.svelte';
import * as app from '../app';
import { above, onabove } from '../kit/above';
import * as pick from '../mail/pick';
import { writer } from '../mail/desks';
import { day } from './day';

const { at, open } = app;
/** What one would go back from now, the last thing first. */
function steps(): (() => void)[] {
  if (!at.phone) return [];
  const all = [...above].reverse();
  if (day.k.to > day.home) all.push(() => day.to(day.home));
  if (pick.picked().length) all.push(() => pick.clear());
  if (open.to) {
    // The browser may have drawn the way back already: then nothing has to go there a second time.
    if (writer.on && app.other) all.push(() => writer.puts());
    else all.push(() => (app.shut(), nav.drawn && app.fold(true)));
  }
  const box = app.box();
  if (box !== 'inbox') all.push(() => app.go(box === 'find' ? app.mailbox() : 'inbox'));
  return all;
}
const held: (() => void)[] = [];
export function follows() {
  const n = steps().length;
  while (held.length < n) held.push(nav.layer(() => steps()[0]?.()));
  while (held.length > n) held.pop()!();
}
onabove.f = follows;
