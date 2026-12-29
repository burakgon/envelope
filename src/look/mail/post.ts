// The sheet one has written on becomes an envelope and flies off: to what was sent, or into the calendar if it is to go out
// later. Whoever takes it back sees all of it the other way round.
import * as app from '../app';
import { calm, run } from '../kit/clock';
import { floats, over, paint } from '../kit/card';
import { h, own } from '../kit/dom';
import type { Spot } from '../kit/fly';
import type { Box } from '../kit/liquid';
import { Spring, clamp, mix, smooth } from '../kit/spring';
import { account, type Id } from '../world';

const W = 58;
const H = 42;
export interface Post {
  /** The sheet, as it lies there right now. Without it: where the sheet will lie. */
  from?: Box | null;
  back?: boolean;
  /** What is written on it. */
  words: HTMLElement;
  /** Out of which account: that is what it is lined with. */
  own: Id;
  to: () => Spot;
  /** What becomes of it there, if it stays to be seen. */
  lies?: () => DOMRect | undefined;
  /** Coming back it takes the place of the sheet. */
  veils?: boolean;
  then: () => void;
}
/** The words on their way are only a picture of what was written. */
export function pictured(body: HTMLElement, w: number) {
  const copy = h('div.page.writer.flown', { 'aria-hidden': 'true' }, body.cloneNode(true) as HTMLElement);
  copy.querySelectorAll('[contenteditable], input, button').forEach((x) => (x.removeAttribute('contenteditable'), x.setAttribute('tabindex', '-1')));
  copy.style.setProperty('--full', `${w}px`);
  copy.classList.toggle('tight', w < 560);
  return copy;
}
export function post({ from, back = false, words, own: id, to, lies, veils = true, then }: Post) {
  if (calm()) return then();
  let goal = to();
  const f = from ?? app.opened();
  const mid = { x: f.x + f.w / 2, y: f.y + f.h * 0.46 };
  // First it gets small, then it shuts and goes. Back it is the other way round.
  const k = new Spring(back ? 1 : 0, back ? [24, 0.86] : [23, 0.98]);
  const g = new Spring(back ? 1 : 0, [15, 1]);
  const el = h('i.env', { style: { '--l': `var(--lining-${account(id).lining})` }, html: own('<b></b><svg width="58" height="42" viewBox="0 0 58 42" fill="none"><path class="back" d="M4 5.500 26.500 22.500a4 4 0 0 0 5 0L54 5.500"/></svg>') });
  over.append(words, el);
  let shuts = false;
  let done = false;
  const box = (): Box => {
    const r = lies?.();
    goal = r?.width ? { x: r.left + r.width / 2, y: r.top + r.height / 2, s: 1 } : to();
    const q = clamp(g.x);
    const c = clamp(k.x, 0, 1.06);
    const s = mix(1, r ? 0.62 : 0.3, smooth(0, 1, q));
    const [cx, cy] = [mix(mid.x, goal.x, q), mix(mid.y, goal.y, q) - Math.sin(Math.PI * q) * 54];
    // It gets low before it gets narrow, as if it were folded.
    const low = c < 1 ? 1 - (1 - c) ** 1.7 : c;
    const [bw, bh] = [mix(f.w, W, c) * s, mix(f.h, H, low) * s];
    const [mx, my] = [mix(f.x + f.w / 2, cx, c), mix(f.y + f.h / 2, cy, c)];
    if (!r?.width) return { x: mx - bw / 2, y: my - bh / 2, w: bw, h: bh, r: mix(12, 9, c) * mix(1, 0.42, q) };
    // The envelope lies down in the calendar and is as wide as what lies there.
    const lay = smooth(0.7, 1, q);
    const [lw, lh] = [mix(bw, r.width, lay), mix(bh, r.height, lay)];
    return { x: mx - lw / 2, y: my - lh / 2, w: lw, h: lh, r: mix(mix(12, 9, c) * mix(1, 0.7, q), r.height / 2, lay) };
  };
  // It has the colour of the sheet it comes from, and gets lighter as it rises.
  const float: (typeof floats)[number] = { box: () => [box()], join: 1, alpha: 1, lift: 0.8, was: ['--env', back ? 1 : 0] };
  floats.push(float);
  k.go(1);
  if (back) g.go(0);
  const step = (dt: number) => {
    k.step(dt);
    g.step(dt);
    if (!back && !shuts && k.x > 0.86) (shuts = true), g.go(1);
    if (back && !shuts && g.x < 0.12) (shuts = true), k.go(0), (app.veil.on = veils), then();
    float.was![1] = smooth(0, 0.6, k.x);
    const b = box();
    const s = Math.min(b.w / W, b.h / H);
    el.style.transform = `translate3d(${(b.x + b.w / 2 - (W * s) / 2).toFixed(2)}px,${(b.y + b.h / 2 - (H * s) / 2).toFixed(2)}px,0) scale(${s.toFixed(4)})`;
    el.style.opacity = String(smooth(0.72, 0.96, k.x));
    // The words go with their paper.
    words.style.opacity = String(1 - smooth(0.3, 0.72, k.x));
    words.style.visibility = k.x > 0.74 ? 'hidden' : 'visible';
    words.style.width = `${f.w}px`;
    words.style.height = `${((b.h * f.w) / b.w).toFixed(1)}px`;
    words.style.transform = `translate3d(${b.x.toFixed(2)}px,${b.y.toFixed(2)}px,0) scale(${(b.w / f.w).toFixed(4)})`;
    float.alpha = back || lies ? 1 : 1 - smooth(0.86, 0.99, g.x);
    if (!back || lies) el.style.opacity = String(smooth(0.72, 0.96, k.x) * (lies ? 1 - smooth(0.72, 0.9, g.x) : float.alpha));
    const ends = back ? shuts && k.x < 0.012 : g.x > (lies ? 0.975 : 0.985);
    if (ends && !done) {
      done = true;
      if (back) (app.veil.on = false), app.wake();
      else then();
    }
    if (ends) {
      floats.splice(floats.indexOf(float), 1);
      el.remove();
      words.remove();
      paint();
      return false;
    }
    paint();
    return true;
  };
  step(0);
  run(step);
}
