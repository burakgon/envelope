// Something is to be seen. The browser would move everything around it for that, even the window itself, which has nothing
// to scroll. Here only the one thing moves that it lies in.
import { calm } from './clock';

export function sight(el: Element | null | undefined, way: 'near' | 'middle' | 'top' = 'near', soft = true) {
  let s = el?.parentElement ?? null;
  while (s && !(s.scrollHeight > s.clientHeight + 1 && (s.classList.contains('body') || /auto|scroll/.test(getComputedStyle(s).overflowY)))) s = s.parentElement;
  if (!el || !s || s === document.body || s === document.documentElement) return;
  const [a, b] = [el.getBoundingClientRect(), s.getBoundingClientRect()];
  const [above, below] = [a.top - b.top, a.bottom - b.bottom];
  const by = way === 'middle' ? (above + below) / 2 : way === 'top' ? above - 72 : above < 0 ? above : below > 0 ? Math.min(below, above) : 0;
  if (Math.abs(by) > 1) s.scrollBy({ top: by, behavior: soft && !calm() ? 'smooth' : 'auto' });
}
