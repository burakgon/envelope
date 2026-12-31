// What one writes in is never below the keyboard: the line one is at stays a little above it.
import { at, time } from '../app';
import { calm, run } from '../kit/clock';
import { Spring, mix } from '../kit/spring';
import { EDGE, SIZE } from './deck';
import { foot, onkeys, safe } from './safe';

const root = document.documentElement;
/** Where the drops will be when the keyboard has come. */
const floor = () => at.H - (safe.keys.to ? 10 + safe.keys.to : foot()[0]) - SIZE;
let going = 0;
function glide(b: HTMLElement, by: number) {
  const from = b.scrollTop;
  if (calm()) return void (b.scrollTop = from + by);
  const me = ++going;
  const k = new Spring(0, [26, 1]).go(1);
  run((dt) => me === going && ((b.scrollTop = mix(from, from + by, k.step(dt))), !k.still(0.002)));
}
/** On a tablet it is the window that ends at the keyboard. Its edge takes along what it gets to on its way up. */
const works = () => at.phone || safe.keys.to > 0;
function caret() {
  const el = document.activeElement as HTMLElement | null;
  if (!works() || !el) return;
  const slip = el.closest<HTMLElement>('.ev.names');
  if (slip) {
    const ev = time.book.get(slip.dataset.id!);
    if (at.phone) time.under_ = at.H - floor() + 6;
    return void (ev && time.see(ev.from, ev.to));
  }
  const b = el.closest<HTMLElement>('.writer .body, .page .body');
  if (!b) return;
  const s = getSelection();
  let r = el.getBoundingClientRect();
  if (el.isContentEditable && s?.rangeCount && el.contains(s.focusNode)) {
    const c = s.getRangeAt(0).getBoundingClientRect();
    // On an empty line it has no size. Then it is where that line is.
    const n = s.focusNode!;
    r = c.height ? c : (n instanceof HTMLElement ? ((n.childNodes[s.focusOffset] as HTMLElement | undefined) ?? n) : n.parentElement!).getBoundingClientRect?.() ?? r;
  }
  // The page may still be on its way up. What counts is where it will be: on a phone it always ends at the top of the
  // window. On a tablet it has its buttons above, and a letter one writes has them below.
  const lift = b.getBoundingClientRect().top;
  const low = at.phone ? floor() - EDGE + lift : at.H - (el.closest('.writer') ? 76 : 36);
  const high = at.phone ? safe.top + EDGE + lift : lift + 64;
  const by = r.bottom > low ? r.bottom - low : r.top < high ? r.top - high : 0;
  if (Math.abs(by) <= 1) return;
  if (at.phone || safe.keys.still(0.5)) glide(b, by);
  else b.scrollTop += by;
}
let asked = false;
const soon = () => {
  if (asked || !works()) return;
  asked = true;
  requestAnimationFrame(() => ((asked = false), caret()));
};
document.addEventListener('selectionchange', soon);
document.addEventListener('input', soon);
document.addEventListener('focusin', soon);
// Some browsers make the page lower for the keyboard instead of laying it on top.
addEventListener('resize', soon);
let high = 0;
onkeys(() => {
  const k = safe.keys;
  if (!at.phone) return caret();
  // There has to be enough below the last line to bring it up that far. The drops come down to the keyboard, so there is
  // less between the two than there is otherwise.
  if (k.to !== high) {
    high = k.to;
    if (high) root.style.setProperty('--keys', `${Math.max(0, high - 56)}px`), soon();
  }
  if (!high && k.still(0.5)) root.style.setProperty('--keys', '0px');
});
