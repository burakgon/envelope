/**
 * A long press where a mouse would click with its right button: iOS has no such event, so it is made
 * here, and what opens a menu by it does on every phone. The finger lifting afterwards is not a tap.
 * Fields and selectable text keep the system's own long press. Returns how to stop.
 */
export function longPressMenus(): () => void {
  const HOLD = 480;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let from = { x: 0, y: 0 };
  let swallow = false;
  let made = false;
  const stop = () => {
    if (timer) clearTimeout(timer);
    timer = null;
  };
  const down = (e: PointerEvent) => {
    stop();
    swallow = false;
    const target = e.target as HTMLElement | null;
    if (e.pointerType === 'mouse' || !e.isPrimary || !target?.closest) return;
    if (target.closest('input, textarea, select, [contenteditable="true"], .selectable, .viewport')) return;
    from = { x: e.clientX, y: e.clientY };
    timer = setTimeout(() => {
      timer = null;
      made = true;
      const menu = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: from.x, clientY: from.y, view: window });
      target.dispatchEvent(menu);
      made = false;
      // Something took it (limitNativeMenu alone prevents it everywhere): a menu is there.
      swallow = !!document.querySelector('.sheet-layer');
      if (swallow) navigator.vibrate?.(12);
    }, HOLD);
  };
  const move = (e: PointerEvent) => {
    if (timer && Math.hypot(e.clientX - from.x, e.clientY - from.y) > 10) stop();
  };
  // Android asks for the menu itself, later than ours or sooner: one of the two is enough.
  const menu = (e: Event) => {
    if (made || (e as PointerEvent).pointerType !== 'touch') return;
    if (swallow) {
      e.preventDefault();
      e.stopImmediatePropagation();
    } else stop();
  };
  const click = (e: Event) => {
    if (!swallow) return;
    swallow = false;
    e.preventDefault();
    e.stopImmediatePropagation();
  };
  const all = { capture: true, passive: true } as const;
  window.addEventListener('pointerdown', down, all);
  window.addEventListener('pointermove', move, all);
  window.addEventListener('pointerup', stop, all);
  window.addEventListener('pointercancel', stop, all);
  window.addEventListener('contextmenu', menu, true);
  window.addEventListener('click', click, true);
  return () => {
    stop();
    window.removeEventListener('pointerdown', down, all);
    window.removeEventListener('pointermove', move, all);
    window.removeEventListener('pointerup', stop, all);
    window.removeEventListener('pointercancel', stop, all);
    window.removeEventListener('contextmenu', menu, true);
    window.removeEventListener('click', click, true);
  };
}
