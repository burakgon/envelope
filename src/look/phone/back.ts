// The back button of a phone, and its gesture from the edge of the screen: each takes one step back, and only from the
// inbox they leave the app. The history of the browser follows what is open here (stores/nav.svelte.ts), never the other
// way round. So the two stay in step, whatever closes something. An Android phone tells its own app of the gesture while
// the finger is still on its way, and what would go begins to: one sees where it leads before letting go.
import { nav } from '../../lib/stores/nav.svelte';
import { onback } from '../../lib/native';
import * as app from '../app';
import { above, onabove } from '../kit/above';
import { carded } from '../kit/card';
import { calm } from '../kit/clock';
import * as pick from '../mail/pick';
import { writer } from '../mail/desks';
import { day } from './day';
import { tug } from './stage';

const { at, open, tall } = app;
/** `leans`: so far of 1 it goes along with the finger. At 0 it comes back to where it was. `side`: 1 from the left. */
interface Step { away: () => void; leans?: (k: number, side: number) => void }
/** The letter folds a little already, towards its row, and lets go of the edge the finger came from. */
const folds = (k: number, side: number) => {
  if (!k) return void (tall.go(1, [27, 0.86]), tug.x.go(0, [27, 0.84]));
  tall.jump(1 - 0.17 * k);
  tug.x.jump(26 * k * side);
};
const sinks = (from: number) => (k: number) => void (k ? day.k.jump(from - 0.2 * k) : day.k.go(from, [24, 0.94]));
/** What one would go back from now, the last thing first. */
function steps(): Step[] {
  if (!at.phone && !nav.shell) return [];
  const all: Step[] = above.map((away) => ({ away, leans: (k: number) => carded()?.leans(k) })).reverse();
  if (at.phone && day.k.to > day.home) all.push({ away: () => day.to(day.home), leans: sinks(day.k.to) });
  if (pick.picked().length) all.push({ away: () => pick.clear() });
  if (open.to) {
    const leans = at.phone ? folds : undefined;
    // The browser may have drawn the way back already: then nothing has to go there a second time.
    if (writer.on && app.other) all.push({ away: () => writer.puts(), leans });
    else all.push({ away: () => (app.shut(), nav.drawn && app.fold(true)), leans });
  }
  if (!at.phone && at.place === 'calendar') all.push({ away: () => app.go(app.box()) });
  // From a place that is no mailbox to the one before, and from there to the inbox.
  if (!app.isMail(app.box())) all.push({ away: () => app.go(app.mailbox()) });
  if (app.mailbox() !== 'inbox') all.push({ away: () => app.go('inbox') });
  return all;
}
const held: (() => void)[] = [];
export function follows() {
  const n = steps().length;
  while (held.length < n) held.push(nav.layer(() => steps()[0]?.away()));
  while (held.length > n) held.pop()!();
}
onabove.f = follows;

/** What the finger is just moving. */
let on: Step | null = null;
nav.shell = onback(({ how, far = 0, side = 1 }) => {
  if (how === 'moves') {
    if (calm()) return;
    on ??= steps()[0] ?? null;
    // It gives way at once, and less and less the further one goes.
    on?.leans?.(1 - (1 - far) ** 2.4, side);
    return app.wake();
  }
  on?.leans?.(0, side);
  on = null;
  if (how === 'goes') nav.back();
  app.wake();
});
// On a large screen nobody else asks for the steps.
if (nav.shell) app.also.push(() => (at.phone || follows(), false));
