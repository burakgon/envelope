// Where there is room for what. A phone as everybody knows it is one page, with the drops at its foot. Where the system
// has a column for its clock, or where the window is as low as a phone held sideways, they stand in that column, one below
// the other. And a phone that is unfolded has a page on each side of its crease: on the left the mail, on the right what
// one opens. As long as nothing lies open there, it is the day that unfolds onto it.
import { shape, type Box } from '../../lib/stores/shape.svelte';
import { clamp } from '../kit/spring';
import { safe } from './safe';

export interface Page { x: number; w: number }
export const plan = {
  /** How many pages lie beside each other. */
  pages: 1,
  /** At which side the drops stand. 0: at the foot. */
  side: 0 as -1 | 0 | 1,
  /** The middle of their column, and from where to where they stand there. */
  rail: { x: 0, top: 0, low: 0 },
  /** What is between all that belongs to the system and to the drops. */
  left: 0,
  right: 0,
  /** The page with the list, the one a letter lies on, and the last one. Where there is only one they are all the same. */
  list: { x: 0, w: 0 } as Page,
  page: { x: 0, w: 0 } as Page,
  last: { x: 0, w: 0 } as Page,
  /** Where the lower half of a page begins, and where the upper one ends. */
  mid: 0,
  floor: 0,
  /** Half a page is enough for the day. */
  halves: true,
  /** It stands on its lower half like a small computer: above the crease is the mail, below it the day. */
  stands: false,
  /** The crease itself, where there is one that matters. */
  crease: null as Box | null,
};

/** The column the drops need where the system has none. */
const RAIL = 70;
/** How far from the edge the clock stands in the system's column, and what is below it with it. */
const CLOCK = 48.5 / 84;

/** Where what comes out of a drop has room. */
export const outward = (): ('up' | 'left' | 'right')[] => [plan.side > 0 ? 'left' : plan.side ? 'right' : 'up'];

/** `bent`: how much one sees of the crease. 0: it lies flat, 1: it stands half open. */
export function lay(W: number, H: number, bent: number) {
  const p = plan;
  const own = shape.bar === 'left' ? safe.left : shape.bar ? safe.right : 0;
  const low = H < 500 && W > H;
  // The edge is known a moment before there is a column.
  const bar = own > 40;
  p.side = bar ? (shape.bar === 'left' ? -1 : 1) : low ? 1 : 0;
  p.left = safe.left;
  p.right = W - safe.right;
  if (bar) p.rail.x = p.side > 0 ? W - own * CLOCK : own * CLOCK;
  else if (p.side) (p.right -= RAIL), (p.rail.x = p.right + RAIL / 2);
  p.rail.top = bar ? Math.max(shape.under, safe.top + 8) : Math.max(safe.top, 12);
  p.rail.low = H - Math.max(safe.bottom - 8, 12);

  const wide = p.right - p.left;
  // A crease close to the edge is one of a window beside another. It says nothing about this one.
  const down = shape.folds.filter((f) => f.h > f.w && f.x + f.w / 2 - p.left > 280 && p.right - f.x - f.w / 2 > 280);
  const across = shape.folds.find((f) => f.w > f.h && f.y > 240 && H - f.y - f.h > 240);
  p.stands = shape.half && !!across;
  p.pages = low || p.stands ? 1 : down.length > 1 ? 3 : wide >= (down.length ? 640 : 720) ? 2 : 1;
  p.crease = (p.pages > 1 ? down[0] : across) ?? null;

  const cuts = p.pages > 1 ? (down.length ? down.slice(0, p.pages - 1) : [{ x: Math.round(p.left + clamp(wide * 0.46, 350, 460)), y: 0, w: 0, h: H }]) : [];
  // Half open nothing lies in the crease.
  const pad = (f: Box) => Math.max(f.w / 2, 9) * bent;
  const at = (f: Box) => f.x + f.w / 2;
  const edges = [p.left, ...cuts.flatMap((f) => [at(f) - pad(f), at(f) + pad(f)]), p.right];
  const page = (i: number): Page => ({ x: edges[2 * i], w: edges[2 * i + 1] - edges[2 * i] });
  p.list = page(0);
  p.page = page(Math.min(1, p.pages - 1));
  p.last = page(p.pages - 1);

  const half = across ? across.y + across.h / 2 : Math.round(Math.max(safe.top + 236, H * 0.45));
  const gap = across ? Math.max(across.h / 2, 9) * bent : 0;
  p.mid = half + gap;
  p.floor = half - gap;
  p.halves = !low;
}
