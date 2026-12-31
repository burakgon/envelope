// One of a few. What is chosen lies on a drop, and the drop gets long on its way to the next one.
import { h } from './dom';
import { run } from './clock';
import { Spring, type Feel } from './spring';

const LEAD: Feel = [44, 0.82];
const TRAIL: Feel = [28, 0.95];
export class Seg {
  readonly el: HTMLElement;
  private drop = h('i.drop');
  private a = new Spring(0, LEAD);
  private b = new Spring(0, LEAD);
  private s = new Spring(0, [30, 0.7]);
  private all: HTMLElement[];
  /** Where each of them begins and ends. Whoever measures while something has just been changed has the page laid out at once, so it is kept. */
  private ends: [number, number][] = [];
  at = -1;
  constructor(names: (string | Node[])[], readonly onpick: (i: number, el: HTMLElement) => void, at = -1) {
    this.all = names.map((n, i) => h('button', { type: 'button', onclick: () => this.pick(i) }, n));
    this.el = h('div.seg', { role: 'group' }, this.drop, ...this.all);
    this.at = at;
    // So long as nothing is chosen there is no drop.
    this.drop.style.opacity = '0';
    // It measures itself as soon as it has a size, and again when that changes.
    const sees = new ResizeObserver(() => this.el.offsetWidth && (this.measures(), this.at >= 0 && this.go(this.at, true)));
    for (const el of [this.el, ...this.all]) sees.observe(el);
  }
  private measures() {
    const v = this.el.classList.contains('up');
    this.ends = this.all.map((el) => (v ? [el.offsetTop, el.offsetTop + el.offsetHeight] : [el.offsetLeft, el.offsetLeft + el.offsetWidth]));
  }
  /** Whether it has been seen yet, and so knows how large it is. */
  get known() {
    return this.ends.length > 0;
  }
  pick(i: number) {
    if (i === this.at) return;
    this.go(i);
    this.onpick(i, this.all[i]);
  }
  go(i: number, now = false) {
    const first = this.at < 0;
    this.at = i;
    this.says();
    const el = this.all[i];
    if (!el) return void (this.s.go(0), run(this.step));
    // As soon as it has a size it goes there by itself.
    if (!this.known) return;
    const [x, r] = this.ends[i];
    if (first || now) this.a.jump(x), this.b.jump(r);
    else {
      const right = x > this.a.to;
      this.a.go(x, right ? TRAIL : LEAD);
      this.b.go(r, right ? LEAD : TRAIL);
    }
    now ? this.s.jump(1) : this.s.go(1);
    this.draw();
    run(this.step);
  }
  private says = () => this.all.forEach((b, n) => (b.classList.toggle('on', n === this.at), b.setAttribute('aria-pressed', String(n === this.at))));
  button = (i: number) => this.all[i];
  /** Between two of them, for something that goes there without a step. */
  between(k: number, i = 0) {
    if (!this.known) this.measures();
    const [p, q] = [this.ends[i], this.ends[i + 1]];
    this.a.jump(p[0] + (q[0] - p[0]) * k);
    this.b.jump(p[1] + (q[1] - p[1]) * k);
    this.s.jump(1);
    this.at = i + (k > 0.5 ? 1 : 0);
    this.says();
    this.draw();
  }
  private draw() {
    const w = Math.max(4, this.b.x - this.a.x);
    const v = this.el.classList.contains('up');
    this.drop.style.transform = `translate3d(${v ? 0 : this.a.x.toFixed(2)}px,${v ? this.a.x.toFixed(2) : 0}px,0) scale(${this.s.x.toFixed(3)})`;
    this.drop.style.width = v ? '' : `${w.toFixed(2)}px`;
    this.drop.style.height = v ? `${w.toFixed(2)}px` : '';
    this.drop.style.opacity = this.s.x < 0.05 ? '0' : '1';
  }
  private step = (dt: number) => {
    for (const s of [this.a, this.b, this.s]) s.step(dt);
    this.draw();
    return ![this.a.still(0.05), this.b.still(0.05), this.s.still(0.002)].every(Boolean);
  };
}
