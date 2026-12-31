// Every sign says its name, and the key that does the same. The name comes out of the sign, and when one goes on to the
// next sign it goes along instead of coming anew.
import { h } from './dom';
import { after, calm, run } from './clock';
import { carded, over } from './card';
import { Spring, clamp, mix } from './spring';
import { win } from './win';

const SIGNS = '.icon, .round, .a-week, .pick, .rail .way, .rail .find, .rail .me, .head.slim :is(.write, .sieve), .cal.some .which, .lens.up, .edge, .thin .row';
const name = h('span');
const key = h('kbd');
const words = h('span.tag-in', null, name, key);
const el = h('div.tag.out-of-sight', { 'aria-hidden': 'true' }, words);
const x = new Spring(0, [40, 0.88]);
const y = new Spring(0, [40, 0.88]);
const w = new Spring(0, [40, 0.9]);
const k = new Spring(0, [42, 0.8]);
let at: Element | null = null;
let last = 0;
let wait = () => {};
/** Where one pressed last. */
let [px, py] = [-9, -9];
const draw = () => {
  const s = el.style;
  s.width = `${Math.max(10, w.x).toFixed(1)}px`;
  s.transform = `translate3d(${x.x.toFixed(2)}px,${y.x.toFixed(2)}px,0) translate(-50%,-50%) scale(${mix(0.8, 1, k.x).toFixed(3)})`;
  s.opacity = String(clamp(k.x * 1.3));
  s.visibility = k.x < 0.01 ? 'hidden' : 'visible';
  el.classList.toggle('out-of-sight', k.x < 0.01);
};
const step = (dt: number) => {
  for (const s of [x, y, w, k]) s.step(dt);
  draw();
  return ![x.still(0.05), y.still(0.05), w.still(0.05), k.still(0.003)].every(Boolean);
};
function show(from: HTMLElement) {
  // Of a letter one only sees the face: then it says who that is and what about.
  const row = from.matches('.row');
  const [a, b] = row ? ['.who span', '.sub'].map((x) => from.querySelector(x)?.textContent ?? '') : from.dataset.tag!.split('  ');
  key.classList.toggle('topic', row);
  const fresh = k.to === 0 && k.x < 0.3;
  const same = name.textContent === a;
  name.textContent = a;
  key.textContent = b ?? '';
  key.hidden = !b;
  // A row has no height of its own, its face has.
  const r = ((row && from.querySelector('.face, .bunch')) || from).getBoundingClientRect();
  if (!r.width) return;
  const wide = words.offsetWidth;
  const side = row || !!from.closest('.side');
  const down = r.bottom + 40 < win.h;
  const tx = side ? r.right + 10 + wide / 2 : clamp(r.left + r.width / 2, wide / 2 + 8, win.w - wide / 2 - 8);
  const ty = side ? r.top + r.height / 2 : down ? r.bottom + 21 : r.top - 21;
  if (fresh || calm()) x.jump(side ? tx - 10 : tx), y.jump(side ? ty : ty - (down ? 7 : -7)), w.jump(wide);
  else if (!same) words.animate([{ transform: `translate${Math.abs(ty - y.to) > Math.abs(tx - x.to) ? `Y(${Math.sign(ty - y.to) * 9}px)` : `X(${Math.sign(tx - x.to) * 12}px)`}`, opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 190, easing: 'cubic-bezier(.2,.9,.25,1)' });
  x.go(tx), y.go(ty), w.go(wide), k.go(1, [42, 0.8]);
  if (calm()) x.jump(tx), y.jump(ty), k.jump(1);
  run(step);
}
function hide(now = false) {
  wait();
  at = null;
  if (k.to === 0) return;
  last = now ? 0 : performance.now();
  k.go(0, [52, 1]);
  run(step);
}
export function tags() {
  over.append(el);
  draw();
  addEventListener('pointerover', (e) => {
    if (e.pointerType !== 'mouse') return;
    const to = (e.target as Element).closest?.<HTMLElement>(SIGNS) ?? null;
    if (to === at) return;
    // As long as a card is open, only what is in it can be pressed.
    // What comes to lie under a hand that only pressed there wasn't asked for its name.
    const came = Math.abs(e.clientX - px) + Math.abs(e.clientY - py) < 3;
    if (!to || e.buttons || came || (carded() && !to.closest('.card'))) return hide();
    if (to.title) (to.dataset.tag = to.title), to.setAttribute('aria-label', to.title.split('  ')[0]), to.removeAttribute('title');
    if (!to.dataset.tag && !to.matches('.row')) return hide();
    at = to;
    wait();
    // Where there are only signs one is told at once.
    const warm = k.to === 1 || performance.now() - last < 420;
    wait = after(warm ? 0 : to.closest('.side, .thin') ? 60 : 380, () => at === to && to.isConnected && show(to));
  }, { passive: true });
  document.documentElement.addEventListener('pointerleave', () => hide());
  addEventListener('pointerdown', (e) => (([px, py] = [e.clientX, e.clientY]), hide(true)), { capture: true, passive: true });
  for (const x of ['keydown', 'wheel'] as const) addEventListener(x, () => hide(true), { capture: true, passive: true });
}
