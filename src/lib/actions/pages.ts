/**
 * A swipe to the side turns the page (`use:pages`): the next day, week or month, with the page following
 * the finger. Up and down is the browser's scrolling, untouched; the mouse is left alone.
 */
export function pages(node: HTMLElement, options: { step: (dir: 1 | -1) => void; on: boolean }) {
  let opts = options;
  let id = -1;
  let from = { x: 0, y: 0, at: 0 };
  let mode: 'undecided' | 'turning' | 'none' = 'none';
  let x = 0;
  let frame = 0;
  const calm = () => matchMedia('(prefers-reduced-motion: reduce)').matches;

  const draw = () => {
    frame = 0;
    node.style.transform = `translate3d(${x}px, 0, 0)`;
  };
  function down(e: PointerEvent) {
    // At the edge of the screen it is the system's way back.
    mode = !opts.on || e.pointerType === 'mouse' || !e.isPrimary || e.clientX < 20 || e.clientX > innerWidth - 20 ? 'none' : 'undecided';
    id = e.pointerId;
    from = { x: e.clientX, y: e.clientY, at: e.timeStamp };
  }
  function move(e: PointerEvent) {
    if (mode === 'none' || e.pointerId !== id) return;
    const dx = e.clientX - from.x;
    const dy = e.clientY - from.y;
    if (mode === 'undecided') {
      if (Math.abs(dx) < 12 && Math.abs(dy) < 12) return;
      mode = Math.abs(dx) > 1.4 * Math.abs(dy) ? 'turning' : 'none';
      if (mode === 'turning') node.setPointerCapture(id);
    }
    if (mode !== 'turning') return;
    x = dx * 0.7;
    if (!frame) frame = requestAnimationFrame(draw);
  }
  function up(e: PointerEvent) {
    if (mode !== 'turning' || e.pointerId !== id) return;
    mode = 'none';
    if (frame) cancelAnimationFrame(frame);
    frame = 0;
    const speed = Math.abs(e.clientX - from.x) / Math.max(1, e.timeStamp - from.at);
    const turn = e.type === 'pointerup' && (Math.abs(x) > node.clientWidth * 0.22 || (speed > 0.45 && Math.abs(x) > 30));
    const dir = x < 0 ? 1 : -1;
    const was = node.style.transform;
    node.style.transform = '';
    if (!turn) {
      if (!calm()) node.animate([{ transform: was }, { transform: 'none' }], { duration: 180, easing: 'ease-out' });
      return;
    }
    if (calm()) return opts.step(dir);
    const width = node.clientWidth;
    node.animate([{ transform: was }, { transform: `translate3d(${-dir * width}px, 0, 0)` }], { duration: 110, easing: 'ease-in' }).finished.then(() => {
      opts.step(dir);
      node.animate([{ transform: `translate3d(${dir * width * 0.6}px, 0, 0)`, opacity: 0.4 }, { transform: 'none', opacity: 1 }], { duration: 190, easing: 'cubic-bezier(0.2, 0.8, 0.2, 1)' });
    }, () => opts.step(dir));
  }

  const passive = { passive: true } as const;
  node.addEventListener('pointerdown', down, passive);
  node.addEventListener('pointermove', move, passive);
  node.addEventListener('pointerup', up, passive);
  node.addEventListener('pointercancel', up, passive);
  return {
    update: (next: typeof options) => (opts = next),
    destroy() {
      if (frame) cancelAnimationFrame(frame);
      node.removeEventListener('pointerdown', down);
      node.removeEventListener('pointermove', move);
      node.removeEventListener('pointerup', up);
      node.removeEventListener('pointercancel', up);
    },
  };
}
