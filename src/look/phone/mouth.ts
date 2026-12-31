// What is above the first letter. Pulled down, the list comes out of its envelope: one sees the flap, and below it the
// lining. Whoever pulls far enough opens it, and what has been waiting falls out.
import * as app from '../app';
import { h } from '../kit/dom';
import { after, calm, now, run } from '../kit/clock';
import { Spring, clamp, mix, smooth } from '../kit/spring';
import { plan } from './plan';
import { below, mouth } from './stage';
import { rubber, tick } from './touch';

const { at, head } = app;
const NS = 'http://www.w3.org/2000/svg';
const svg = document.createElementNS(NS, 'svg');
const paper = svg.appendChild(document.createElementNS(NS, 'path'));
const rim = svg.appendChild(document.createElementNS(NS, 'path'));
paper.classList.add('flap-in');
rim.classList.add('flap-rim');
const inside = h('i.lining-in');
const el = h('div.mouth', null, inside, svg);
app.pane.insertBefore(el, head);
/** Where the finger pulls at it, from left to right. */
const x = new Spring(0.5, [18, 0.8]);
/** 0: shut, 1: it stands open. */
const up = new Spring(0, [26, 0.7]);
const y = new Spring(0, [22, 0.86]);
const FAR = 92;
let holds = false;
let armed = false;
let waits = false;
/** Where there is only one page it goes across all of the phone. */
const across = () => (plan.pages > 1 ? plan.page.x : at.W);
export const at_ = (px: number) => x.go(clamp(px / across(), 0.16, 0.84));
export { at_ as at };
export function pull(over: number) {
  if (waits) return;
  holds = over > 0;
  if (!over && y.x < 0.5) return void y.jump(0);
  y.jump(rubber(over, 300, 0.8));
  const far = y.x > FAR;
  if (far !== armed) {
    armed = far;
    up.go(far ? 1 : 0);
    tick(far ? 14 : 5);
  }
  run(step);
}
let onopen: () => unknown = () => {};
/** `f`: what happens as soon as it is open. It shuts when that is done. */
export const opened = (f: () => unknown) => (onopen = f);
/** One lets go of it. */
export function let_(over: number) {
  if (over >= 0) return false;
  holds = false;
  if (!armed || waits) return false;
  // It stays open until they are out, and then it shuts.
  waits = true;
  y.go(74, [24, 0.8]);
  run(step);
  const seen = new Promise<void>((done) => after(calm() ? 0 : 420, done));
  void Promise.allSettled([seen, onopen()]).then(() => after(calm() ? 0 : 160, () => {
    waits = armed = false;
    up.go(0);
    y.go(0, [20, 0.82]);
    run(step);
  }));
  return true;
}
/** The list has been sent somewhere else meanwhile. */
export function shuts() {
  if (waits) return;
  holds = armed = false;
  up.go(0);
  y.go(0, [20, 0.82]);
  run(step);
}
const step = (dt: number) => {
  for (const s of [x, up, y]) s.step(dt);
  app.wake();
  return holds || waits || ![x.still(0.001), up.still(0.002), y.still(0.05)].every(Boolean);
};
let was = '';
export function draw() {
  mouth.y = Math.max(0, y.x);
  const on = y.x > 0.4 && mouth.seen > 0.02;
  el.style.visibility = on ? 'visible' : 'hidden';
  if (!on) return;
  const W = across();
  const top = below();
  const hh = y.x;
  // While it waits it breathes.
  const air = waits && !calm() ? Math.sin(now() / 190) * 4 * up.x : 0;
  const id = `${hh.toFixed(1)} ${x.x.toFixed(3)} ${up.x.toFixed(3)} ${air.toFixed(1)} ${app.lens} ${top} ${W} ${mouth.x.toFixed(1)} ${mouth.seen.toFixed(2)}`;
  if (id === was) return;
  was = id;
  el.style.transform = `translate3d(${mouth.x.toFixed(1)}px,${top}px,0)`;
  el.style.opacity = String(mouth.seen);
  el.style.width = `${W}px`;
  el.style.height = `${hh.toFixed(1)}px`;
  svg.setAttribute('viewBox', `0 -40 ${W} ${Math.max(1, hh + 80)}`);
  svg.style.height = `${hh + 80}px`;
  inside.style.setProperty('--l', `var(--lining-${app.liningOf(app.lens)})`);
  inside.style.opacity = String(smooth(6, 60, hh));
  // The tip hangs where the finger is. Open, it has gone up and is thrown back.
  const tip = mix(Math.min(hh * 0.86, 86), -22, up.x) + air;
  const px = x.x * W;
  const r = 17;
  const L = Math.hypot(px, tip) || 1;
  const R = Math.hypot(W - px, tip) || 1;
  const a = [px - (px * r) / L, tip - (tip * r) / L];
  const b = [px + ((W - px) * r) / R, tip - (tip * r) / R];
  const line = `M0 0 L${a[0].toFixed(1)} ${a[1].toFixed(1)} Q${px.toFixed(1)} ${tip.toFixed(1)} ${b[0].toFixed(1)} ${b[1].toFixed(1)} L${W} 0`;
  paper.setAttribute('d', `${line} L${W} -40 L0 -40 Z`);
  rim.setAttribute('d', line);
}
