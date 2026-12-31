// What of the screen isn't there for us: where the camera is, the line at the bottom, and the keyboard.
import { ios, onkeyboard } from '../../lib/native';
import { look as looks, shape } from '../../lib/stores/shape.svelte';
import { Spring } from '../kit/spring';
import { run } from '../kit/clock';

export const safe = { top: 0, bottom: 0, left: 0, right: 0, /** How high the keyboard comes. */ keys: new Spring(0, [22, 1]) };
/** The picture goes up to the very edges, and we keep clear of what lies there. The keyboard only lies on top of all of
    it, and we make room for it ourselves. */
const meta = document.querySelector<HTMLMetaElement>('meta[name=viewport]');
export function fits() {
  const says = 'width=device-width, initial-scale=1, viewport-fit=cover, interactive-widget=resizes-visual' + (__TARGET__ === 'phone' ? ', user-scalable=no' : '');
  if (meta && meta.content !== says) meta.content = says;
}
export function look() {
  looks();
  safe.top = shape.top || 14;
  safe.bottom = shape.bottom || 12;
  [safe.left, safe.right] = [shape.left, shape.right];
}
/** How far above the lower edge the drops stand, and a card. The system has a thin line there, which is higher up on
    Android, or a bar with buttons of its own. */
export function foot(): [number, number] {
  const b = safe.bottom;
  if (b > 40) return [b + 8, b + 6];
  return b > 30 ? [b - 8, b - 14] : [Math.max(12, b - 4), Math.max(10, b - 6)];
}
const all: (() => void)[] = [];
export const onkeys = (f: () => void) => void all.push(f);
const wake = () => { for (const f of all) f(); };
const step = (dt: number) => (safe.keys.step(dt), wake(), !safe.keys.still(0.1));
export function keys(high: number) {
  if (Math.abs(high - safe.keys.to) < 1) return;
  // As fast as the keyboard is itself. What an iPhone says gets here when that is on its way already.
  safe.keys.go(high, [ios ? 34 : high ? 24 : 26, 1]);
  run(step);
}
// Where a phone is only shown in a window, so is its keyboard.
const shown = (__TARGET__ === 'demo' || import.meta.env.DEV) && /[?&](safe|shape)=/.test(location.search);
if (shown) addEventListener('message', (e) => typeof e.data?.keys === 'number' && keys(e.data.keys));
if (import.meta.env.DEV) Object.assign(window, { __keys: keys });
/** The phone says it itself, and sooner: a page hears of its keyboard only when that is there. */
let told = false;
onkeyboard((high) => ((told = true), keys(high)));
const v = window.visualViewport;
/** What is lower than this is no keyboard, but a bar of the browser that comes and goes. In an app of its own there is none:
    what lies there is what the system shows for a keyboard one has plugged in. */
const LEAST = __TARGET__ === 'phone' ? 30 : 90;
if (v) {
  const see = () => {
    if (shown) return;
    // Zoomed in it says something else.
    if (v.scale > 1.02) return;
    const high = innerHeight - v.height - v.offsetTop;
    if (!told) keys(high > LEAST ? high : 0);
    if (high > LEAST && (scrollY || v.offsetTop)) scrollTo(0, 0);
  };
  v.addEventListener('resize', see);
  v.addEventListener('scroll', see);
}
