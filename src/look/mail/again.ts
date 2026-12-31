// Looks whether something new has come. Mail comes by itself, but whoever waits for a letter wants to ask for it. The sign
// turns as long as that takes, comes to rest on a whole turn, and says that everything is here.
import * as app from '../app';
import { after, calm, run } from '../kit/clock';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { Spring } from '../kit/spring';
import { t } from '../world';
import * as sieve from './sieve';

const sign = h('i', { html: I.again });
export const button = h('button.round.again', { type: 'button', title: t('look.lens.check'), 'aria-label': t('look.lens.check'), onclick: () => void asks() }, sign, h('i.is-here', { html: I.tick }));
app.head.insertBefore(button, sieve.button);
app.onplaces.push((p) => (button.hidden = !app.isMail(p)));

/** In turns. */
const x = new Spring(0, [11, 0.74]);
const FAST = 1.5;
let busy = false;
let over = () => {};
const step = (dt: number) => {
  if (busy) (x.x += FAST * dt), (x.v = FAST);
  else x.step(dt);
  sign.style.rotate = `${((x.x % 1) * 360).toFixed(1)}deg`;
  if (busy || !x.still(0.002)) return true;
  x.jump(0);
  sign.style.rotate = '';
  return false;
};
/** What looks for it. It is done when everything that was there is here. */
let look: () => Promise<unknown> = () => Promise.resolve();
export const looks = (f: typeof look) => (look = f);
async function asks() {
  if (busy) return;
  over();
  button.classList.remove('done');
  busy = true;
  if (!calm()) run(step);
  // One has to see that something happens, even where the answer is there at once.
  await Promise.allSettled([look(), new Promise<void>((done) => after(560, done))]);
  busy = false;
  if (!calm()) x.go(Math.ceil(x.x + 0.3)), run(step);
  button.classList.add('done');
  over = after(1500, () => button.classList.remove('done'));
}
