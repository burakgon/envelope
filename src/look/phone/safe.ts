// What of the screen isn't there for us: where the camera is, the line at the bottom, and the keyboard.
import { Spring } from '../kit/spring';
import { run } from '../kit/clock';

export const safe = { top: 0, bottom: 0, /** How high the keyboard comes. */ keys: new Spring(0, [22, 1]) };
const probe = document.createElement('div');
probe.style.cssText = 'position:fixed;visibility:hidden;pointer-events:none;padding:env(safe-area-inset-top) 0 env(safe-area-inset-bottom)';
/** Whoever shows a phone in a window says how it is there: `?safe=59,34`. */
const said = __TARGET__ === 'demo' || import.meta.env.DEV ? new URLSearchParams(location.search).get('safe')?.split(',').map(Number) : undefined;
/** Held upright the picture goes up to the very edges. Held sideways the camera would lie in the text: there the browser
    keeps its own margins. The keyboard only lies on top of all of it, and we make room for it ourselves. */
const meta = document.querySelector<HTMLMetaElement>('meta[name=viewport]');
export function fits(on: boolean) {
  const flat = screen.orientation?.type.startsWith('landscape') ?? matchMedia('(orientation: landscape)').matches;
  const says = `width=device-width, initial-scale=1${on && !flat ? ', viewport-fit=cover' : ''}, interactive-widget=resizes-visual`;
  if (meta && meta.content !== says) meta.content = says;
}
export function look() {
  if (!probe.isConnected) document.body.append(probe);
  const s = getComputedStyle(probe);
  safe.top = said?.[0] ?? (parseFloat(s.paddingTop) || 14);
  safe.bottom = said?.[1] ?? (parseFloat(s.paddingBottom) || 12);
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
if (said) addEventListener('message', (e) => typeof e.data?.keys === 'number' && keys(e.data.keys));
if (import.meta.env.DEV) Object.assign(window, { __keys: keys });
const v = window.visualViewport;
if (v) {
  const see = () => {
    if (said) return;
    // Zoomed in it says something else.
    if (v.scale > 1.02) return;
    const high = innerHeight - v.height - v.offsetTop;
    keys(high > 90 ? high : 0);
    if (high > 90 && (scrollY || v.offsetTop)) scrollTo(0, 0);
  };
  v.addEventListener('resize', see);
  v.addEventListener('scroll', see);
}
