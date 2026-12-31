// When a box changes its size, everything that lies in it is painted anew, picture by picture, however little of it
// has changed. So what moves is only a frame, and in it lies a bed as large as the frame will be in the end: more or
// less of it is seen, and it stays as it was painted.
import type { Box } from './liquid';

/** Only what is different is said. */
export const say = (el: HTMLElement, what: 'width' | 'height' | 'visibility' | 'opacity' | 'clipPath', value: string) => void (el.style[what] !== value && (el.style[what] = value));

/** A sheet at its place. `full` and `high`: how large it will be once it is open. */
export function lies(el: HTMLElement, bed: HTMLElement, s: Omit<Box, 'r'>, full: number, high: number, parts: HTMLElement[], clear: number) {
  const on = s.w > 2 && s.h > 2;
  say(el, 'visibility', on ? 'visible' : 'hidden');
  el.classList.toggle('out-of-sight', !on);
  if (!on) return;
  el.style.transform = `translate3d(${s.x.toFixed(2)}px,${s.y.toFixed(2)}px,0)`;
  say(el, 'width', `${s.w.toFixed(1)}px`);
  say(el, 'height', `${s.h.toFixed(1)}px`);
  const wide = `${full.toFixed(0)}px`;
  if (bed.style.width !== wide) (bed.style.width = wide), el.style.setProperty('--full', wide), el.classList.toggle('tight', full < 560);
  say(bed, 'height', `${Math.max(high, 8).toFixed(1)}px`);
  for (const e of parts) say(e, 'opacity', String(clear));
}
