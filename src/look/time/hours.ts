// An hour one can write over. One presses on it and types, or goes up and down from it, and whatever it belongs to goes
// along at once.
import { h } from '../kit/dom';
import { calm } from '../kit/clock';
import { clock, form } from '../world';

/** What somebody means by "9", "930", "9.30 pm" or "21h30", in minutes. `near`: with a clock that goes round twice a day,
 *  and without anything that says which half of it, it is the one closer to this. */
export function readHour(text: string, near = 720): number | null {
  const s = text.trim().toLowerCase().replace(/\s+/g, '').replace(/([ap])\.?m?\.?$/, '$1m').replace(/uhr$/, '');
  const m = s.match(/^(\d{1,2})(?:[:.,h]?(\d{2}))?h?(am|pm)?$/);
  if (!m) return null;
  const [hour, min] = [+m[1], +(m[2] ?? 0)];
  if (min > 59) return null;
  if (m[3]) return hour < 1 || hour > 12 ? null : ((hour % 12) + (m[3] === 'pm' ? 12 : 0)) * 60 + min;
  if (hour > 24 || (hour === 24 && min)) return null;
  const at = (hour % 24) * 60 + min;
  if (!form.h12 || !hour || hour > 12) return at;
  const [a, b] = [(hour % 12) * 60 + min, ((hour % 12) + 12) * 60 + min];
  return Math.abs(a - near) <= Math.abs(b - near) ? a : b;
}
/** `at`: what it is right now. `put`: it is to be this from now on, in minutes since midnight. */
export function hour(at: () => number, put: (m: number) => void, name: string) {
  let lets = false;
  /** Something is being typed. Whatever changes meanwhile leaves that alone. */
  let typed = false;
  const el = h('span.hour-of', { 'data-esc': '', contentEditable: 'plaintext-only', spellcheck: false, role: 'textbox', 'aria-label': name, inputMode: 'numeric' }, clock(at()));
  const tell = () => {
    typed = false;
    const s = clock(at());
    if (el.textContent !== s) el.textContent = s;
  };
  const all = () => {
    const s = getSelection();
    if (document.activeElement === el) s?.selectAllChildren(el);
  };
  const take = () => {
    const m = readHour(el.textContent!, at() % 1440);
    if (m === null) {
      if (el.textContent!.trim() !== clock(at()) && !calm()) el.animate([0, -4, 3, -2, 0].map((x) => ({ transform: `translateX(${x}px)` })), { duration: 240 });
    } else if (m !== ((at() % 1440) + 1440) % 1440) put(m);
    tell();
  };
  el.addEventListener('input', () => (typed = true));
  el.addEventListener('focus', () => requestAnimationFrame(() => typed || all()));
  // The first press takes all of it. After that one can go into it.
  el.addEventListener('blur', () => (lets || take(), (lets = false), getSelection()?.removeAllRanges()));
  el.addEventListener('keydown', (e) => {
    e.stopPropagation();
    if (e.key === 'Enter') e.preventDefault(), take(), all();
    else if (e.key === 'Escape') e.preventDefault(), (lets = true), tell(), el.blur();
    else if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      e.preventDefault();
      const by = (e.key === 'ArrowUp' ? 1 : -1) * (e.shiftKey ? 60 : 15);
      const m = at() + by;
      // From a crooked minute it goes to the next straight one.
      put((((Math.round(m / 15) * 15) % 1440) + 1440) % 1440);
      tell();
      all();
    }
  });
  return { el, tell: () => typed || tell() };
}
