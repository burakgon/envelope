// What of the screen isn't there for us: where the camera is, the line at the bottom, and the keyboard.
import { look as looks, shape } from '../../lib/stores/shape.svelte';
import { Spring } from '../kit/spring';
import { run } from '../kit/clock';

export const safe = { top: 0, bottom: 0, left: 0, right: 0, /** How high the keyboard comes. */ keys: new Spring(0, [22, 1]) };
/** The picture goes up to the very edges, and we keep clear of what lies there. The keyboard only lies on top of all of
    it, and we make room for it ourselves. */
const meta = document.querySelector<HTMLMetaElement>('meta[name=viewport]');
export function fits() {
  const says = 'width=device-width, initial-scale=1, viewport-fit=cover, interactive-widget=resizes-visual';
  if (meta && meta.content !== says) meta.content = says;
}
export function look() {
  looks();
  safe.top = shape.top || 14;
  safe.bottom = shape.bottom || 12;
  [safe.left, safe.right] = [shape.left, shape.right];
}
const all: (() => void)[] = [];
export const onkeys = (f: () => void) => void all.push(f);
const wake = () => { for (const f of all) f(); };
const step = (dt: number) => (safe.keys.step(dt), wake(), !safe.keys.still(0.1));
export function keys(high: number) {
  if (Math.abs(high - safe.keys.to) < 1) return;
  safe.keys.go(high, [high ? 22 : 26, 1]);
  run(step);
}
// Where a phone is only shown in a window, so is its keyboard.
const shown = (__TARGET__ === 'demo' || import.meta.env.DEV) && /[?&](safe|shape)=/.test(location.search);
if (shown) addEventListener('message', (e) => typeof e.data?.keys === 'number' && keys(e.data.keys));
if (import.meta.env.DEV) Object.assign(window, { __keys: keys });
const v = window.visualViewport;
if (v) {
  const see = () => {
    if (shown) return;
    // Zoomed in it says something else.
    if (v.scale > 1.02) return;
    const high = innerHeight - v.height - v.offsetTop;
    keys(high > 90 ? high : 0);
    if (high > 90 && (scrollY || v.offsetTop)) scrollTo(0, 0);
  };
  v.addEventListener('resize', see);
  v.addEventListener('scroll', see);
}
