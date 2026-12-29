// Whoever begins to listen for a pointer makes the web view of the app on Linux, and Safari, work out the styles of the
// whole page anew: twelve milliseconds in a large window, wherever that listener is, and half a picture is gone. So there
// is one for each kind of it from the beginning, and it tells everybody who wants to know.
type Heard = (e: PointerEvent) => unknown;
type Kind = 'pointerdown' | 'pointermove' | 'pointerup' | 'pointercancel';
type Of = Kind | 'pointerenter' | 'pointerleave';

const anywhere: Record<Kind, Set<Heard>> = { pointerdown: new Set(), pointermove: new Set(), pointerup: new Set(), pointercancel: new Set() };
const on = new WeakMap<Element, Partial<Record<Of, Heard[]>>>();

/** Wherever it happens, before anything on the page hears of it. Gives back how one stops listening. */
export function hears(kind: Kind, f: Heard, once = false): () => void {
  const off = () => void anywhere[kind].delete(g);
  const g: Heard = once ? (e) => (off(), f(e)) : f;
  anywhere[kind].add(g);
  return off;
}
/** Only on this, and on what lies in it. It ends with the element. */
export function hear(el: Element, kind: Of, f: Heard) {
  const all = on.get(el) ?? {};
  (all[kind] ??= []).push(f);
  on.set(el, all);
}
const up = function* (el: EventTarget | null) {
  for (let x = el as Element | null; x; x = x.parentElement) if (on.has(x)) yield x;
};
for (const kind of Object.keys(anywhere) as Kind[])
  addEventListener(kind, (e) => {
    for (const f of [...anywhere[kind]]) if (anywhere[kind].has(f)) f(e);
    for (const x of up(e.target)) {
      if (e.cancelBubble) return;
      for (const f of on.get(x)![kind] ?? []) f(e);
    }
  }, { capture: true, passive: false });

/** What the pointer is on, the innermost first. */
let below: Element[] = [];
function goes(to: Element[], e: PointerEvent) {
  const was = below;
  below = to;
  for (const x of was) if (!to.includes(x)) for (const f of on.get(x)?.pointerleave ?? []) f(e);
  for (const x of [...to].reverse()) if (!was.includes(x)) for (const f of on.get(x)?.pointerenter ?? []) f(e);
}
addEventListener('pointerover', (e) => goes([...up(e.target)], e), true);
addEventListener('pointerout', (e) => e.relatedTarget || goes([], e), true);
