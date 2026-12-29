// What can still be said about something. What it has stands there as a line. What it hasn't yet lies below as a few small
// drops with their names: one of them is pressed and becomes its line, its sign and its word go there. What only has to be
// chosen opens right below its drop, and the drop then says what was chosen.
import { draw, h, lay, type Own } from './dom';
import { calm } from './clock';
import { place, type Folds } from './folds';

/** `opens`: something else comes in its place that asks more. */
export interface Choice { name: string; on?: boolean; does?: () => void; opens?: () => HTMLElement }
export interface Extra {
  id: string;
  icon: Own | (() => Own);
  /** Its name, or what it says right now. */
  says: string | (() => string);
  /** It has a line of its own. `has`: from the beginning. */
  line?: () => HTMLElement;
  has?: () => boolean;
  /** Or there is something to choose. `many`: more than one of them. */
  of?: () => Choice[] | HTMLElement;
  many?: boolean;
  /** Whether it can be said about this at all. */
  when?: () => boolean;
  /** It is on or off, and is seen to be. */
  on?: () => boolean;
  /** Or it only happens. */
  does?: () => void;
  /** Its line is only there to be read. */
  fixed?: boolean;
}
const said = <T extends string>(x: T | (() => T)) => (typeof x === 'function' ? x() : x);
const EASE = 'cubic-bezier(.2,1.05,.3,1)';

export class Extras {
  readonly facts = h('div.facts', { 'data-parts': '' });
  readonly row = h('div.extras', { 'data-parts': 'pop' });
  private lines = new Map<string, HTMLElement>();
  private drops = new Map<string, HTMLElement>();
  private icons = new Map<string, Own>();
  private picks: HTMLElement | null = null;
  private open = '';
  constructor(private all: Extra[], private folds: () => Folds) {
    this.fill();
    this.lay();
  }
  private fill() {
    for (const x of this.all) {
      if (x.line && x.has?.() && this.is(x)) this.lines.has(x.id) || this.lines.set(x.id, x.line());
      else if (!this.is(x)) this.lines.delete(x.id);
    }
  }
  private is = (x: Extra) => !x.when || x.when();
  /** There is more to know about it than before, or something can't be said any more. */
  renew() {
    this.fill();
    if (this.open && !this.all.some((x) => x.id === this.open && this.is(x))) this.shut();
    this.lay();
    this.tell();
  }
  private drop(x: Extra) {
    let el = this.drops.get(x.id);
    if (!el) {
      el = h('button.extra', { type: 'button', 'data-id': x.id, onclick: () => this.press(x) }, h('i', { html: said(x.icon) }), h('span', null, said(x.says)));
      if (x.of) el.setAttribute('aria-expanded', 'false');
      if (x.on) el.classList.toggle('is', x.on()), el.setAttribute('aria-pressed', String(x.on()));
      this.drops.set(x.id, el);
      this.icons.set(x.id, said(x.icon));
    }
    return el;
  }
  /** Everything in its order. What is there already stays the same piece. */
  private lay() {
    const all = this.all.filter(this.is);
    lay(this.facts, all.filter((x) => this.lines.has(x.id)).map((x) => this.lines.get(x.id)!));
    // What it has and can only be read has no drop to go back to.
    lay(this.row, all.filter((x) => !this.lines.has(x.id) && (!x.line || x.does || x.of || !x.has || !x.fixed)).map((x) => this.drop(x)));
  }
  private press(x: Extra) {
    if (x.does) return x.does(), this.tell(x.id);
    if (x.of) return this.choose(x);
    this.add(x.id);
  }
  /** It becomes a line. */
  add(id: string) {
    const x = this.all.find((e) => e.id === id);
    if (!x?.line || this.lines.has(id)) return;
    const { root } = this.folds();
    const el = this.drop(x);
    const from = place(el, root);
    const line = x.line();
    const into = line.matches('[data-lands]') ? line : line.querySelector<HTMLElement>('[data-lands]') ?? line;
    into.classList.add('fresh');
    this.folds().change(() => (this.shut(), this.lines.set(id, line), this.lay()));
    // It isn't left behind, it goes there.
    el.style.visibility = 'hidden';
    into.querySelector<HTMLElement>('input, [contenteditable]')?.focus({ preventScroll: true });
    if (calm()) return;
    // The drop goes there itself, and where it lands it runs out over the whole line.
    const [x0, y0] = place(into, root);
    const flies = el.cloneNode(true) as HTMLElement;
    const [w, hh] = [into.offsetWidth, into.offsetHeight];
    flies.classList.remove('on');
    flies.removeAttribute('style');
    flies.classList.add('extra-flies');
    root.append(flies);
    const own = parseFloat(getComputedStyle(flies).paddingLeft);
    const [gx, gy] = [x0 - own, y0 + (hh - flies.offsetHeight) / 2];
    Object.assign(flies.style, { left: `${gx}px`, top: `${gy}px` });
    const parts = [...into.children] as HTMLElement[];
    for (const p of parts) p.animate([{ opacity: 0 }, { opacity: 0, offset: 0.7 }, { opacity: 1 }], { duration: 330 });
    const runs = h('i.extra-runs', { style: { left: `${gx - x0}px`, top: `${gy - y0}px`, width: `${flies.offsetWidth}px`, height: `${flies.offsetHeight}px`, opacity: '0' } });
    into.prepend(runs);
    const up = Math.min(1, Math.abs(from[1] - gy) / 160);
    flies.animate([{ transform: `translate(${from[0] - gx}px,${from[1] - gy}px)` }, { transform: `translate(${(from[0] - gx) * 0.12}px,${(from[1] - gy) * 0.1 - 4 * up}px) scale(${1 + 0.05 * up})`, offset: 0.6 }, { transform: 'none' }], { duration: 270, easing: 'cubic-bezier(.3,.7,.3,1)' }).onfinish = () => {
      flies.remove();
      runs.animate([{ opacity: 1 }, { left: '-10px', top: '-2px', width: `${w + 20}px`, height: `${hh + 4}px`, opacity: 0.6, offset: 0.6 }, { left: '-10px', top: '-2px', width: `${w + 20}px`, height: `${hh + 4}px`, opacity: 0 }], { duration: 300, easing: 'cubic-bezier(.2,.8,.3,1)' }).onfinish = () => runs.remove();
    };
  }
  /** Nothing is said there after all: it is a drop again. */
  take(id: string) {
    if (!this.lines.has(id)) return;
    this.folds().change(() => (this.lines.delete(id), this.lay()));
  }
  line = (id: string) => this.lines.get(id) ?? null;
  private shut() {
    this.picks?.remove();
    this.picks = null;
    this.drops.get(this.open)?.classList.remove('on');
    this.drops.get(this.open)?.setAttribute('aria-expanded', 'false');
    this.open = '';
  }
  private choose(x: Extra) {
    if (this.open === x.id) return this.folds().change(() => this.shut());
    const el = this.drop(x);
    const all = x.of!();
    const picks = h('div.extra-picks', { role: x.many ? 'group' : 'radiogroup', 'aria-label': said(x.says) });
    const own = (el: HTMLElement) => (picks.classList.add('own'), picks.removeAttribute('role'), picks.replaceChildren(el));
    if (all instanceof HTMLElement) own(all);
    else this.offer(x, picks, all, own);
    this.folds().change(() => {
      this.shut();
      this.open = x.id;
      this.picks = picks;
      el.classList.add('on');
      el.setAttribute('aria-expanded', 'true');
      this.row.after(picks);
    });
    if (calm()) return;
    // They run out of their drop, one after the other.
    const { root } = this.folds();
    const [ox, oy] = place(el, root);
    [...picks.children].forEach((p, i) => {
      const [px, py] = place(p as HTMLElement, root);
      p.animate([{ transform: `translate(${(ox - px) * 0.5}px,${(oy - py) * 0.5}px) scale(.6)`, opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 300, delay: i * 16, easing: EASE, fill: 'backwards' });
    });
  }
  private offer(x: Extra, picks: HTMLElement, all: Choice[], own: (el: HTMLElement) => void) {
    picks.replaceChildren(...all.map((c) => h(`button.extra-pick${c.on ? '.on' : ''}`, { type: 'button', role: x.many ? 'checkbox' : 'radio', 'aria-checked': String(!!c.on), onclick: () => {
      if (c.opens) return this.folds().change(() => own(c.opens!()));
      c.does!();
      // Of several one may want another one, too.
      if (x.many) {
        const next = x.of!() as Choice[];
        [...picks.children].forEach((b, i) => (b.classList.toggle('on', !!next[i].on), b.setAttribute('aria-checked', String(!!next[i].on))));
      } else this.folds().change(() => this.shut());
      this.tell(x.id);
    } }, c.name)));
  }
  /** What was asked has been answered. */
  close = () => this.open && this.folds().change(() => this.shut());
  /** It says something else now. */
  tell(id?: string) {
    for (const x of this.all) {
      if (id && x.id !== id) continue;
      const el = this.drops.get(x.id);
      if (!el) continue;
      if (x.on) el.classList.toggle('is', x.on()), el.setAttribute('aria-pressed', String(x.on()));
      const [i, w] = [el.firstElementChild!, el.lastElementChild!];
      const [icon, s] = [said(x.icon), said(x.says)];
      if (this.icons.get(x.id) !== icon) draw(i, icon), this.icons.set(x.id, icon);
      if (w.textContent === s) continue;
      this.folds().change(() => (w.textContent = s));
      if (!calm()) w.animate([{ transform: 'translateY(9px)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 260, easing: EASE });
    }
  }
}
