// What a phone keeps at its edges, and where it folds, for the pages before the app.
import { onkeyboard } from '../lib/native';
import { look, onshape, shape } from '../lib/stores/shape.svelte';

/**
 * Keeps a page clear of both. Its styles have the edges as lengths, and `data-folds` says how the fold goes through it:
 * `up` where there are two pages, `across` where the phone stands half open on a table. As long as the page is there the
 * phone knows that what lies below its clock is dark.
 */
export function edges(el: HTMLElement) {
  let keys = 0;
  const lay = () => {
    look();
    const { innerWidth: W, innerHeight: H } = window;
    const { top, right, bottom, left, folds, half } = shape;
    for (const [side, far] of Object.entries({ top, right, bottom: Math.max(bottom, keys), left, keys })) el.style.setProperty(`--e-${side}`, `${far}px`);
    const within = (from: number, to: number, all: number) => from > all * 0.3 && to < all * 0.7;
    const up = folds.filter((f) => f.h > H * 0.9 && within(f.x, f.x + f.w, W)).at(-1);
    const across = half ? folds.find((f) => f.w > W * 0.9 && within(f.y, f.y + f.h, H)) : undefined;
    el.dataset.folds = up ? 'up' : across ? 'across' : '';
    const [fold, gap] = up ? [up.x, up.w] : across ? [across.y, across.h] : [0, 0];
    el.style.setProperty('--fold', `${fold}px`);
    el.style.setProperty('--gap', `${gap}px`);
  };
  lay();
  addEventListener('resize', lay);
  const off = onshape(lay);
  const quiet = onkeyboard((high) => ((keys = high), lay()));
  document.documentElement.dataset.night = '';
  return {
    destroy: () => {
      delete document.documentElement.dataset.night;
      removeEventListener('resize', lay);
      off();
      quiet();
    },
  };
}
