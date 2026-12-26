/**
 * What fingers do on the rows of a list, for every row at once (`use:rows` on what scrolls):
 *
 * - a swipe to either side draws the row away from the action under it, and past a third of the
 *   width lets go of it there (`onswipe`);
 * - a long press (`onhold`), after which the finger lifting is not a tap;
 * - pulling the list down from its top (`onpull`).
 *
 * The browser scrolls (`touch-action: pan-y`) and nothing here holds it up: the listeners are passive,
 * rows move by transform alone, once a frame, and the framework hears only of what came of it.
 */

export type Side = 'left' | 'right';

export interface RowGestures {
  /** The rows, of which one is swiped at a time. */
  row: string;
  /** Whether a row can be swiped to that side, and whether that takes it out of the list. */
  can: (row: HTMLElement, side: Side) => 'goes' | 'stays' | null;
  /** The element under the rows that shows the action: moved to the row, `data-side` and `data-armed` set on it. */
  under: () => HTMLElement | undefined;
  onswipe: (row: HTMLElement, side: Side) => void;
  onhold: (row: HTMLElement) => void;
  /** Told how far the list is pulled (0 to 1, where it lets go), and with `null` that it was let go of. */
  onpull?: (part: number | null, done: boolean) => void;
}

/** Closer to the edge of the screen than this, a swipe is the system's way back. */
const EDGE = 20;
const HOLD = 430;
/** The pull that syncs, in pixels of the finger's way. */
const PULL = 150;

const calm = () => matchMedia('(prefers-reduced-motion: reduce)').matches;
const buzz = (ms: number) => navigator.vibrate?.(ms);

export function rows(node: HTMLElement, options: RowGestures) {
  let opts = options;
  let row: HTMLElement | null = null;
  let id = -1;
  let from = { x: 0, y: 0, at: 0 };
  let last = { x: 0, at: 0, speed: 0 };
  let mode: 'undecided' | 'swipe' | 'pull' | 'none' = 'none';
  let hold: ReturnType<typeof setTimeout> | null = null;
  let frame = 0;
  let x = 0;
  let side: Side | null = null;
  let kind: 'goes' | 'stays' | null = null;
  let armed = false;
  let pulled = 0;
  /** The tap a gesture ends in is not a tap. */
  let swallow = false;

  const reach = () => Math.min(130, node.clientWidth * 0.3);

  function forget() {
    if (hold) clearTimeout(hold);
    hold = null;
  }

  function draw() {
    frame = 0;
    if (!row || mode !== 'swipe') return;
    row.style.transform = `translate3d(${x}px, 0, 0)`;
    const under = opts.under();
    if (!under) return;
    const now = Math.abs(x) > reach();
    if (now !== armed && kind) {
      armed = now;
      under.toggleAttribute('data-armed', armed);
      if (armed) buzz(8);
    }
  }

  function begin(to: Side) {
    side = to;
    kind = opts.can(row!, to);
    armed = false;
    const under = opts.under();
    if (!under) return;
    under.dataset.side = to;
    under.removeAttribute('data-armed');
    under.toggleAttribute('data-on', !!kind);
    const box = row!.getBoundingClientRect();
    const parent = (under.offsetParent as HTMLElement | null)?.getBoundingClientRect();
    under.style.transform = `translate3d(0, ${box.top - (parent?.top ?? 0)}px, 0)`;
    under.style.height = `${box.height}px`;
  }

  function down(e: PointerEvent) {
    // A second finger: nothing of ours.
    if (e.pointerType === 'mouse' || !e.isPrimary) return cancel();
    swallow = false;
    row = (e.target as Element).closest<HTMLElement>(opts.row);
    id = e.pointerId;
    from = { x: e.clientX, y: e.clientY, at: e.timeStamp };
    last = { x: e.clientX, at: e.timeStamp, speed: 0 };
    mode = 'undecided';
    forget();
    if (row && node.contains(row)) {
      const held = row;
      hold = setTimeout(() => {
        if (mode !== 'undecided') return;
        mode = 'none';
        swallow = true;
        buzz(12);
        opts.onhold(held);
      }, HOLD);
    }
  }

  function move(e: PointerEvent) {
    if (e.pointerId !== id || mode === 'none' || mode === 'pull') return;
    const dx = e.clientX - from.x;
    const dy = e.clientY - from.y;
    if (mode === 'undecided') {
      if (Math.abs(dx) < 10 && Math.abs(dy) < 10) return;
      forget();
      const edge = from.x < EDGE || from.x > innerWidth - EDGE;
      if (!row || edge || Math.abs(dx) < 1.3 * Math.abs(dy)) {
        mode = 'none';
        return;
      }
      mode = 'swipe';
      swallow = true;
      row.setPointerCapture(id);
      row.classList.add('swiped');
      begin(dx < 0 ? 'left' : 'right');
    }
    if (mode !== 'swipe') return;
    const dt = e.timeStamp - last.at;
    if (dt > 0) last = { x: e.clientX, at: e.timeStamp, speed: 0.6 * ((e.clientX - last.x) / dt) + 0.4 * last.speed };
    const now: Side = dx < 0 ? 'left' : 'right';
    if (now !== side && Math.abs(dx) > 4) begin(now);
    // With nothing to do on that side, the row only gives a little.
    x = kind ? dx - Math.sign(dx) * 10 : dx * 0.15;
    if (!frame) frame = requestAnimationFrame(draw);
  }

  function up(e: PointerEvent) {
    if (e.pointerId !== id) return;
    forget();
    if (mode !== 'swipe' || !row || !side) {
      mode = 'none';
      return;
    }
    const flung = Math.abs(last.speed) > 0.55 && Math.sign(last.speed) === Math.sign(x) && Math.abs(x) > 40 && e.timeStamp - last.at < 80;
    if (kind && (Math.abs(x) > reach() || flung)) finish(row, side, kind);
    else back(row);
    mode = 'none';
  }

  /** The row goes back to its place. */
  function back(el: HTMLElement) {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    const was = el.style.transform || 'none';
    el.style.transform = '';
    const rest = () => {
      el.classList.remove('swiped');
      if (mode !== 'swipe') opts.under()?.removeAttribute('data-on');
    };
    if (calm()) return rest();
    el.animate([{ transform: was }, { transform: 'none' }], { duration: 200, easing: 'cubic-bezier(0.2, 0.8, 0.2, 1)' }).finished.then(rest, rest);
  }

  function finish(el: HTMLElement, to: Side, what: 'goes' | 'stays') {
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    if (what === 'stays') {
      back(el);
      opts.onswipe(el, to);
      return;
    }
    const away = `translate3d(${to === 'left' ? -node.clientWidth : node.clientWidth}px, 0, 0)`;
    const done = () => {
      opts.under()?.removeAttribute('data-on');
      const height = el.offsetHeight;
      const after: HTMLElement[] = [];
      for (let next = el.nextElementSibling; next; next = next.nextElementSibling) after.push(next as HTMLElement);
      opts.onswipe(el, to);
      el.style.transform = '';
      el.classList.remove('swiped');
      // The rows below close the gap.
      if (!calm()) requestAnimationFrame(() => after.forEach((a) => a.isConnected && a.animate([{ transform: `translate3d(0, ${height}px, 0)` }, { transform: 'none' }], { duration: 190, easing: 'cubic-bezier(0.2, 0.8, 0.2, 1)' })));
    };
    if (calm()) return done();
    el.animate([{ transform: el.style.transform }, { transform: away }], { duration: 150, easing: 'ease-out', fill: 'forwards' }).finished.then((a) => {
      done();
      a.cancel();
    }, done);
  }

  function cancel() {
    forget();
    if (mode === 'swipe' && row) {
      const el = row;
      mode = 'none';
      back(el);
    }
    mode = 'none';
  }

  function click(e: MouseEvent) {
    if (!swallow) return;
    swallow = false;
    e.preventDefault();
    e.stopPropagation();
  }

  // Android's own long press asks for a menu as well: the hold has done what it does.
  function menu(e: Event) {
    if ((e as PointerEvent).pointerType === 'touch') {
      e.preventDefault();
      e.stopPropagation();
    }
  }

  // While the browser scrolls, pointers are cancelled but touches still tell where the finger is.
  let start: number | null = null;
  function touchStart(e: TouchEvent) {
    start = opts.onpull && e.touches.length === 1 && node.scrollTop <= 0 ? e.touches[0].clientY : null;
    pulled = 0;
  }
  function touchMove(e: TouchEvent) {
    if (start == null || mode === 'swipe') return;
    const way = e.touches[0].clientY - start;
    if (node.scrollTop > 0 || way < 0) {
      if (pulled) opts.onpull?.((pulled = 0), false);
      return;
    }
    const part = Math.min(1.25, way / PULL);
    if (way > 14 || pulled) {
      if (pulled < 1 && part >= 1) buzz(8);
      opts.onpull?.((pulled = part), false);
    }
  }
  function touchEnd() {
    if (start != null && pulled) opts.onpull?.(null, pulled >= 1);
    start = null;
    pulled = 0;
  }

  const passive = { passive: true } as const;
  node.addEventListener('pointerdown', down, passive);
  node.addEventListener('pointermove', move, passive);
  node.addEventListener('pointerup', up, passive);
  node.addEventListener('pointercancel', cancel, passive);
  node.addEventListener('click', click, true);
  node.addEventListener('contextmenu', menu, true);
  node.addEventListener('touchstart', touchStart, passive);
  node.addEventListener('touchmove', touchMove, passive);
  node.addEventListener('touchend', touchEnd, passive);
  node.addEventListener('touchcancel', touchEnd, passive);
  node.addEventListener('scroll', forget, passive);
  return {
    update: (next: RowGestures) => (opts = next),
    destroy() {
      forget();
      if (frame) cancelAnimationFrame(frame);
      for (const [type, fn] of [['pointerdown', down], ['pointermove', move], ['pointerup', up], ['pointercancel', cancel], ['touchstart', touchStart], ['touchmove', touchMove], ['touchend', touchEnd], ['touchcancel', touchEnd], ['scroll', forget]] as const)
        node.removeEventListener(type, fn as EventListener);
      node.removeEventListener('click', click, true);
      node.removeEventListener('contextmenu', menu, true);
    },
  };
}
