// What the phone itself is like right now: what the system keeps at its edges, where it folds, and how far it is open.
// Envelope's own app is told by the phone (crates/envelope-phone). A browser has the insets of its page, the segments of
// its window and its posture.

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** What the phone says of itself, in pixels of the page. */
export interface Told {
  top: number;
  right: number;
  bottom: number;
  left: number;
  /** The edge where the system has a column of its own: the clock, and below it the place for what one presses. */
  bar?: 'left' | 'right';
  /** How far down the clock goes there. */
  under?: number;
  /** Where the screen folds. */
  folds?: Box[];
  /** It stands half open. */
  half?: boolean;
  /** How far it is open: 0 is shut, 180 is flat. */
  angle?: number;
  /** It is one that can be unfolded, whichever way it is now. */
  bends?: boolean;
}

class Shape {
  top = $state(0);
  right = $state(0);
  bottom = $state(0);
  left = $state(0);
  bar = $state<'left' | 'right' | null>(null);
  under = $state(0);
  folds = $state.raw<Box[]>([]);
  half = $state(false);
  /** NaN: nobody knows. */
  angle = $state(NaN);
  /** The phone says it, not the page. */
  told = $state(false);
  /**
   * It can be unfolded. Such a phone stays one, however large it is now: also for the moment in which it says that it
   * is shut and is still as large as before.
   */
  bends = $state(false);
}
export const shape = new Shape();

const all = new Set<(again: boolean) => void>();
/** Whoever has to know that it is another now. `again`: where things stand, and not only how far it is open. */
export const onshape = (f: (again: boolean) => void) => (all.add(f), () => void all.delete(f));

const key = (s: Told) => JSON.stringify([s.top, s.right, s.bottom, s.left, s.bar, s.under, s.folds, !!s.half]);
let was = '';
export function told(s: Told, itself = true) {
  const again = key(s) !== was;
  if (!again && Object.is(s.angle ?? NaN, shape.angle)) return;
  was = key(s);
  shape.told ||= itself;
  shape.angle = s.angle ?? NaN;
  // A phone stays the one it is. A window can go to another screen.
  shape.bends = (itself && shape.bends) || !!s.bends || !!s.bar || !!s.folds?.length || s.angle !== undefined;
  if (again) {
    Object.assign(shape, { top: s.top, right: s.right, bottom: s.bottom, left: s.left, bar: s.bar ?? null, under: s.under ?? 0, half: !!s.half });
    shape.folds = s.folds ?? [];
  }
  for (const f of all) f(again);
}

declare global {
  interface Window {
    /** The phone's own way in here. */
    onshape?: (s: Told) => void;
    viewport?: { segments?: readonly DOMRect[] | null };
  }
  interface Navigator {
    devicePosture?: EventTarget & { type: 'continuous' | 'folded' };
  }
}

// ---------- In a browser ----------

/** What the page knows of the edges. */
const probe = typeof document === 'undefined' ? null : document.createElement('div');
if (probe) probe.style.cssText = 'position:fixed;visibility:hidden;pointer-events:none;padding:env(safe-area-inset-top) env(safe-area-inset-right) env(safe-area-inset-bottom) env(safe-area-inset-left)';

/** Looks at what the browser says, unless the phone itself has spoken. */
export function look() {
  if (shape.told || !probe) return;
  if (!probe.isConnected) document.body.append(probe);
  const s = getComputedStyle(probe);
  const [top, right, bottom, left] = [s.paddingTop, s.paddingRight, s.paddingBottom, s.paddingLeft].map((x) => parseFloat(x) || 0);
  const parts = window.viewport?.segments ?? [];
  const folds: Box[] = [];
  for (let i = 1; i < parts.length; i++) {
    const [a, b] = [parts[i - 1], parts[i]];
    if (b.left >= a.right - 1) folds.push({ x: a.right, y: 0, w: b.left - a.right, h: innerHeight });
    else if (b.top >= a.bottom - 1) folds.push({ x: 0, y: a.bottom, w: innerWidth, h: b.top - a.bottom });
  }
  told({ top, right, bottom, left, folds, half: navigator.devicePosture?.type === 'folded' }, false);
}

if (typeof window !== 'undefined') {
  window.onshape = (s) => told(s);
  navigator.devicePosture?.addEventListener('change', look);
  // Whoever shows a phone in a window says how it is there: `?safe=59,34`, or all of it as `?shape={…}`. What changes
  // while one looks comes as a message.
  if (__TARGET__ === 'demo' || import.meta.env.DEV) {
    const says = new URLSearchParams(location.search);
    const all_ = says.get('shape');
    const [top, bottom] = says.get('safe')?.split(',').map(Number) ?? [];
    if (all_) told(JSON.parse(all_) as Told);
    else if (top !== undefined) told({ top, right: 0, bottom: bottom ?? 0, left: 0 });
    addEventListener('message', (e) => (e.data as { shape?: Told } | null)?.shape && told((e.data as { shape: Told }).shape));
  }
}
