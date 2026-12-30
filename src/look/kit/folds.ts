// Something opens or shuts within a sheet. Everything there goes from where it was to where it is now, all of it with the
// same spring as the edge of the sheet, so that what stands still for the eye stands still. What is new unfolds in the gap,
// and what goes folds up in it.
import { calm, run } from './clock';
import { Spring, clamp, type Feel } from './spring';

export const FOLD: Feel = [38, 0.92];
/** Where something is within the sheet, whatever moves it right now. */
export function place(el: HTMLElement, root: HTMLElement): [number, number] {
  let [x, y] = [0, 0];
  for (let e: HTMLElement | null = el; e && e !== root && root.contains(e); e = e.offsetParent as HTMLElement | null) (x += e.offsetLeft), (y += e.offsetTop);
  return [x, y];
}
interface Room { end: number; high: number; was: number; is: number }
/** Things beside each other don't unfold, they come up where they are: `data-parts="pop"`. */
const pops = (el: HTMLElement) => el.parentElement?.dataset.parts === 'pop';
export class Folds {
  /** 0: as it was. 1: as it is. */
  private k = new Spring(1, FOLD);
  private from = new Map<HTMLElement, [number, number]>();
  /** What is new, and what goes: how far down it reaches, how high it is, and the edge of what comes below it, before and now. */
  private born = new Map<HTMLElement, Room | null>();
  private left = new Map<HTMLElement, Room | null>();
  /** What is still there and has got higher: by how much, and how round its corners are. */
  private grew = new Map<HTMLElement, { by: number; r: number }>();
  /** `fit`: the sheet gets as high as it has to be now. */
  constructor(readonly root: HTMLElement, public fit = () => {}) {}
  /** What moves by itself. In something that is marked it is each of its parts. */
  private parts = () => [...this.root.querySelectorAll<HTMLElement>(':scope > *, [data-parts] > *')].filter((x) => !x.hasAttribute('data-parts') && !this.left.has(x));
  private now(el: HTMLElement): [number, number] {
    const [x, y] = place(el, this.root);
    const d = this.from.get(el);
    const q = 1 - this.k.x;
    return d ? [x + d[0] * q, y + d[1] * q] : [x, y];
  }
  change(f: () => void) {
    if (calm() || !this.root.isConnected) return f(), this.fit();
    // What had nearly come has come, and what had nearly gone is gone.
    if (this.k.x > 0.3) this.rest();
    const was = new Map(this.parts().map((el) => [el, { at: this.now(el), w: el.offsetWidth, h: el.offsetHeight, into: el.parentElement!, pop: pops(el) }]));
    f();
    const here = new Set(this.parts());
    // The same somebody in another shape: the new one goes on from where the old one was.
    for (const el of here) {
      const id = !was.has(el) && el.dataset.id;
      const old = id && [...was.keys()].find((x) => x.dataset.id === id && !here.has(x) && !x.isConnected);
      if (old) was.set(el, was.get(old)!), was.delete(old);
    }
    const stays = [...here].filter((el) => was.has(el) && !pops(el)).map((el) => ({ was: was.get(el)!.at[1], is: place(el, this.root)[1] }));
    /** The next thing below that was there before and is there now. */
    const below = (y: number, k: 'was' | 'is') => stays.filter((s) => s[k] >= y - 1).sort((a, b) => a[k] - b[k])[0];
    for (const [el, w] of was) {
      if (here.has(el) || el.isConnected) continue;
      // It stays where it was until there is no room for it any more.
      const own = getComputedStyle(this.root);
      Object.assign(el.style, { position: 'absolute', left: `${w.at[0]}px`, top: `${w.at[1]}px`, width: `${w.w}px`, margin: '0', translate: '', pointerEvents: 'none' });
      el.inert = true;
      if (own.position === 'static') this.root.style.position = 'relative';
      (w.into.isConnected && !w.into.hasAttribute('data-parts') ? w.into : this.root).append(el);
      const end = w.at[1] + w.h;
      const n = below(end, 'was');
      this.left.set(el, w.pop || !n ? null : { end, high: w.h, was: n.was, is: n.is });
    }
    const from = new Map<HTMLElement, [number, number]>();
    for (const el of here) {
      const [x, y] = place(el, this.root);
      const w = was.get(el);
      if (!w) {
        const end = y + el.offsetHeight;
        const n = below(end, 'is');
        this.born.set(el, pops(el) || !n ? null : { end, high: el.offsetHeight, was: n.was, is: n.is });
        continue;
      }
      const by = pops(el) ? 0 : el.offsetHeight - w.h;
      if (by > 1) this.grew.set(el, { by, r: parseFloat(getComputedStyle(el).borderBottomLeftRadius) || 0 });
      // What goes over into another line comes up there. On its way it would only run into the others.
      if (pops(el) && Math.abs(w.at[1] - y) > 6) this.born.set(el, null);
      else if (Math.abs(w.at[0] - x) > 0.5 || Math.abs(w.at[1] - y) > 0.5) from.set(el, [w.at[0] - x, w.at[1] - y]);
    }
    for (const el of this.from.keys()) if (!from.has(el)) el.style.translate = '';
    this.from = from;
    this.k.jump(0).go(1, FOLD);
    this.fit();
    this.step(0);
    run(this.step);
  }
  private step = (dt: number) => {
    this.k.step(dt);
    const over = this.k.still(0.002);
    const k = over ? 1 : this.k.x;
    const q = 1 - k;
    for (const [el, [x, y]] of this.from) el.style.translate = over ? '' : `${(x * q).toFixed(2)}px ${(y * q).toFixed(2)}px`;
    const cut = (el: HTMLElement, r: Room) => (el.style.clipPath = `inset(-12px -48px ${clamp(r.end - (r.was + (r.is - r.was) * k) + 3, 0, r.high).toFixed(1)}px -48px)`);
    for (const [el, r] of this.born) {
      el.style.opacity = over ? '' : String(clamp(r ? k * 1.8 - 0.1 : k * 1.6 - 0.5));
      if (r) k > 0.995 ? (el.style.clipPath = '') : cut(el, r);
      else el.style.scale = over ? '' : String(0.8 + 0.2 * k);
    }
    for (const [el, r] of this.left) {
      el.style.opacity = String(clamp(1 - k * (r ? 1.7 : 2.6)));
      if (r) cut(el, r);
      else el.style.scale = String(1 - 0.2 * k);
    }
    for (const [el, { by, r }] of this.grew) {
      const up = clamp(by * q, 0, by).toFixed(1);
      el.style.clipPath = over ? '' : r ? `inset(0 0 ${up}px 0 round ${r}px)` : `inset(-12px -48px ${up}px -48px)`;
    }
    if (!over) return true;
    this.from.clear();
    this.rest();
    return false;
  };
  private rest() {
    for (const el of this.born.keys()) (el.style.opacity = ''), (el.style.clipPath = ''), (el.style.scale = '');
    for (const el of this.left.keys()) el.remove(), el.removeAttribute('style'), (el.inert = false);
    for (const el of this.grew.keys()) el.style.clipPath = '';
    this.grew.clear();
    this.born.clear();
    this.left.clear();
  }
}
