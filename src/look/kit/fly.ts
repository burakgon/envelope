// Somebody's colour on its way: from a row into the archive, from a letter onto a day. It goes in a curve, gets long
// where it is fast, and whatever it falls into notices.
import { h } from './dom';
import { calm, run } from './clock';
import { Spring, clamp, mix, type Feel } from './spring';

export interface Spot { x: number; y: number; s: number }
export const sky = h('div.sky');
export function fly(el: HTMLElement, from: Spot, to: () => Spot, opt: { bend?: number; feel?: Feel; land?: () => void; near?: () => void; keep?: boolean; long?: number; /** Above a card that is still there. */ into?: HTMLElement } = {}) {
  const t = new Spring(0, opt.feel ?? [15, 1]).go(1);
  el.classList.add('flies');
  (opt.into ?? sky).append(el);
  let near = false;
  let was = from;
  let gone = false;
  const step = (dt: number) => {
    if (gone) return false;
    t.step(dt);
    const k = calm() ? 1 : clamp(t.x);
    const g = to();
    const [dx, dy] = [g.x - from.x, g.y - from.y];
    const far = Math.hypot(dx, dy) || 1;
    const bow = Math.sin(Math.PI * k) * (opt.bend ?? Math.min(46, far * 0.16));
    const x = mix(from.x, g.x, k) + (dy / far) * bow;
    const y = mix(from.y, g.y, k) - (Math.abs(dx) / far) * bow;
    const s = mix(from.s, g.s, k * k * (3 - 2 * k));
    const v = Math.hypot(x - was.x, y - was.y) / Math.max(dt, 0.001);
    const long = 1 + Math.min(0.5, v / 5200) * (opt.long ?? 1);
    const turn = Math.atan2(y - was.y, x - was.x);
    el.style.transform = `translate3d(${x.toFixed(2)}px,${y.toFixed(2)}px,0) rotate(${turn.toFixed(3)}rad) scale(${(s * long).toFixed(3)},${(s / Math.sqrt(long)).toFixed(3)}) rotate(${(-turn).toFixed(3)}rad)`;
    was = { x, y, s };
    if (!near && k > 0.72) (near = true), opt.near?.();
    if (k < 0.985) return true;
    gone = true;
    if (!opt.keep) el.remove();
    opt.land?.();
    return false;
  };
  step(0.0001);
  run(step);
  return () => ((gone = true), el.remove());
}
export const middle = (el: Element, s = 1): Spot => {
  const b = el.getBoundingClientRect();
  return { x: b.left + b.width / 2, y: b.top + b.height / 2, s };
};
