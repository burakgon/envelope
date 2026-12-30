// Wheels, and two fingers on a touchpad.
import { mac } from '../../lib/utils/keys';

/** A wheel goes in steps, and they are made round. A touchpad already is, and a Mac makes every wheel like one. */
export const notched = (e: WheelEvent) => e.deltaMode === 1 || (!mac && Math.abs(e.deltaY) >= 80 && Number.isInteger(e.deltaY));

// Two fingers that go together or apart are a wheel with Ctrl, in every engine but WebKit on a Mac, which has an event of
// its own for them. So there it becomes one. (On a phone or a tablet they are seen where they touch.)
if (mac && 'GestureEvent' in window && !navigator.maxTouchPoints) {
  type Gesture = UIEvent & { scale: number; clientX: number; clientY: number };
  let [was, held] = [1, 0];
  const turn = (e: Event, deltaY: number) => {
    const { clientX, clientY, target } = e as Gesture;
    // What was below them may have made place for something else.
    const at = (target as Node).isConnected ? target : document.elementFromPoint(clientX, clientY);
    at?.dispatchEvent(new WheelEvent('wheel', { deltaY, ctrlKey: true, clientX, clientY, bubbles: true, cancelable: true }));
  };
  const over = () => clearInterval(held);
  addEventListener('gesturestart', (e) => (e.preventDefault(), over(), (was = 1)), { passive: false });
  addEventListener('gesturechange', (e) => {
    e.preventDefault();
    const { scale } = e as Gesture;
    turn(e, -100 * Math.log(scale / was));
    was = scale;
    // A wheel is over when nothing more comes of it. Fingers that lie still are not, and what they hold stays with them.
    over();
    const last = performance.now();
    held = window.setInterval(() => (performance.now() - last < 5000 ? turn(e, 0) : over()), 40);
  }, { passive: false });
  addEventListener('gestureend', over);
}
