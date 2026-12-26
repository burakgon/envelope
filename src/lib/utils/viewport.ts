/**
 * Keeps what a phone's keyboard leaves of the screen in `--view-height` and `--view-top`, and says on
 * the root element while the keyboard is up (`data-keyboard`). Android makes the page smaller for the
 * keyboard (`interactive-widget` in vite.pwa.ts); iOS slides the page up behind it and only tells
 * the visual viewport. What is being written in stays in sight. Returns how to stop.
 */
export function followViewport(): () => void {
  const root = document.documentElement;
  const view = window.visualViewport;
  /** The height without a keyboard, by the width it was seen at. */
  const full = new Map<number, number>();
  let before = 0;
  /** The browser showed the field before the screen was made shorter: it can be below its end now. */
  const show = () => {
    const field = document.activeElement;
    if (field?.matches('input, textarea')) field.scrollIntoView({ block: 'nearest' });
  };
  const fit = () => {
    const height = view && view.scale <= 1.01 ? view.height : innerHeight;
    const whole = Math.max(full.get(innerWidth) ?? 0, innerHeight);
    full.set(innerWidth, whole);
    // Enlarged with two fingers, the page keeps its size: it is being looked at closely.
    if (view && view.scale > 1.01) return;
    const hidden = innerHeight - height;
    if (hidden > 1) {
      root.style.setProperty('--view-height', `${height}px`);
      root.style.setProperty('--view-top', `${view?.offsetTop ?? 0}px`);
    } else {
      root.style.removeProperty('--view-height');
      root.style.removeProperty('--view-top');
    }
    const keyboard = whole - height > 120;
    root.toggleAttribute('data-keyboard', keyboard);
    // Not while somebody scrolls: only when the room for it became another one.
    if (keyboard && height !== before) requestAnimationFrame(show);
    before = height;
  };
  fit();
  view?.addEventListener('resize', fit);
  view?.addEventListener('scroll', fit);
  window.addEventListener('resize', fit);
  return () => {
    view?.removeEventListener('resize', fit);
    view?.removeEventListener('scroll', fit);
    window.removeEventListener('resize', fit);
    for (const name of ['--view-height', '--view-top']) root.style.removeProperty(name);
    root.removeAttribute('data-keyboard');
  };
}
