// What one takes hold of is glass, as in the whole family. Two things of it can't be said in a style sheet: that it bends
// what lies behind it, and that the pointer is a light which shines on the edges near it.
import { calm } from './clock';

const bends = /\bChrome\/\d/.test(navigator.userAgent);
// The app on Linux runs in WebKitGTK: base.css has something for it.
if (/Linux/.test(navigator.userAgent) && /AppleWebKit/.test(navigator.userAgent) && !/Chrom|Android/.test(navigator.userAgent)) document.documentElement.dataset.engine = 'gtk';
const GLASS = '.round, .pill, .find, .toast, .reply, .replies-one, .quick button, .seg, .lens';
const [RIM, FAR] = [12, 14];

/** Red is how far to the side, green how far up or down: flat in the middle, steep at the edge, as a drop is. */
function map(w: number, h: number, r: number): string {
  const canvas = document.createElement('canvas');
  [canvas.width, canvas.height] = [w, h];
  const c = canvas.getContext('2d')!;
  const all = c.createImageData(w, h);
  const [hw, hh] = [w / 2, h / 2];
  const rim = Math.min(RIM, hw, hh);
  for (let y = 0; y < h; y++)
    for (let x = 0; x < w; x++) {
      const [px, py] = [x + 0.5 - hw, y + 0.5 - hh];
      const [qx, qy] = [Math.abs(px) - hw + r, Math.abs(py) - hh + r];
      const round = Math.hypot(Math.max(qx, 0), Math.max(qy, 0));
      const near = Math.min(1, Math.max(0, 1 + (Math.min(Math.max(qx, qy), 0) + round - r) / rim));
      const much = 1 - Math.sqrt(1 - near * near);
      const [nx, ny] = qx > 0 && qy > 0 ? [qx / (round || 1), qy / (round || 1)] : qx > qy ? [1, 0] : [0, 1];
      all.data.set([127.5 - Math.sign(px) * nx * much * 127.5, 127.5 - Math.sign(py) * ny * much * 127.5, 0, 255], (y * w + x) * 4);
    }
  c.putImageData(all, 0, 0);
  return canvas.toDataURL();
}
const NS = 'http://www.w3.org/2000/svg';
const part = (name: string, is: Record<string, string | number>) => {
  const el = document.createElementNS(NS, name);
  for (const [k, v] of Object.entries(is)) el.setAttribute(k, String(v));
  return el;
};
let shelf: Element | null = null;
const made = new Map<string, string>();
function lens(w: number, h: number, r: number) {
  const id = `lens-${w}-${h}-${r}`;
  if (made.has(id)) return made.get(id)!;
  if (!shelf) document.body.append((shelf = part('svg', { width: 0, height: 0, 'aria-hidden': 'true', style: 'position:absolute' })));
  if (made.size > 40) shelf.firstChild?.remove(), made.delete(made.keys().next().value!);
  const f = part('filter', { id, x: 0, y: 0, width: w, height: h, filterUnits: 'userSpaceOnUse', primitiveUnits: 'userSpaceOnUse', 'color-interpolation-filters': 'sRGB' });
  f.append(part('feImage', { href: map(w, h, Math.min(r, w / 2, h / 2)), x: 0, y: 0, width: w, height: h, preserveAspectRatio: 'none', result: 'how' }), part('feDisplacementMap', { in: 'SourceGraphic', in2: 'how', scale: FAR * 2, xChannelSelector: 'R', yChannelSelector: 'G' }));
  shelf.append(f);
  made.set(id, `url(#${id})`);
  return made.get(id)!;
}
export function glaze() {
  const waits = new Map<Element, number>();
  const fit = (el: HTMLElement) => {
    const [w, h] = [Math.round(el.offsetWidth), Math.round(el.offsetHeight)];
    if (w < 8 || h < 8 || w * h > 90000) return void el.style.removeProperty('--lens');
    el.style.setProperty('--lens', lens(w, h, Math.round(parseFloat(getComputedStyle(el).borderTopLeftRadius) || 0)));
  };
  const sizes = new ResizeObserver((all) => {
    for (const { target } of all) {
      clearTimeout(waits.get(target));
      // While it grows it only blurs.
      (target as HTMLElement).style.removeProperty('--lens');
      waits.set(target, window.setTimeout(fit, 90, target as HTMLElement));
    }
  });
  const look = (at: Element) => {
    for (const x of [at, ...at.querySelectorAll(GLASS)]) if (x.matches(GLASS) && !x.classList.contains('glass')) x.classList.add('glass'), bends && !x.matches('.find, .seg') && sizes.observe(x);
  };
  look(document.body);
  new MutationObserver((all) => all.forEach((m) => m.addedNodes.forEach((n) => n instanceof Element && look(n)))).observe(document.body, { childList: true, subtree: true });
  if (calm()) return;
  let at: { x: number; y: number } | null = null;
  let frame = 0;
  let lit = new Set<HTMLElement>();
  const draw = () => {
    frame = 0;
    const next = new Set<HTMLElement>();
    if (at)
      for (const el of document.querySelectorAll<HTMLElement>('.glass')) {
        const r = el.getBoundingClientRect();
        const far = Math.hypot(Math.max(r.left - at.x, 0, at.x - r.right), Math.max(r.top - at.y, 0, at.y - r.bottom));
        if (far > 92 || !r.width) continue;
        next.add(el);
        el.style.setProperty('--lx', `${(at.x - r.left).toFixed(1)}px`);
        el.style.setProperty('--ly', `${(at.y - r.top).toFixed(1)}px`);
        el.style.setProperty('--near', ((1 - far / 92) ** 1.6).toFixed(3));
      }
    for (const el of lit) if (!next.has(el)) el.style.setProperty('--near', '0');
    lit = next;
  };
  const soon = () => void (frame ||= requestAnimationFrame(draw));
  addEventListener('pointermove', (e) => e.pointerType === 'mouse' && ((at = { x: e.clientX, y: e.clientY }), soon()), { passive: true });
  document.documentElement.addEventListener('pointerleave', () => ((at = null), soon()));
}
