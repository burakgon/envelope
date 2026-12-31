// What a page lies on: its flap. It belongs to a place or to a row and goes along with it exactly, when it scrolls as
// well as when it changes shape. When it goes on to another one, its front edge hurries ahead and the other one follows.
import { Spring, type Feel } from './spring';
import type { Box } from './liquid';
import { win } from './win';

const LEAD: Feel = [50, 0.84];
const TRAIL: Feel = [30, 0.92];

export class Flap {
  private a = new Spring(0, LEAD);
  private b = new Spring(0, LEAD);
  private l = new Spring(0, [40, 0.9]);
  /** 0: shut, 1: there. */
  readonly on = new Spring(0, [46, 1]);
  goal: () => Box = () => ({ x: 0, y: 0, w: 0, h: 0, r: 0 });

  go(goal: () => Box, now = false) {
    const was = this.box(false);
    this.goal = goal;
    const g = goal();
    if (now || this.on.x < 0.03) for (const s of [this.a, this.b, this.l]) s.jump(0);
    else {
      const down = g.y + g.h / 2 >= was.y + was.h / 2;
      this.a.x = was.y - g.y;
      this.b.x = was.y + was.h - g.y - g.h;
      this.l.x = was.x - g.x;
      this.a.go(0, down ? TRAIL : LEAD);
      this.b.go(0, down ? LEAD : TRAIL);
    }
    this.on.go(1);
    if (now) this.on.jump(1);
  }
  shut() {
    this.on.go(0);
  }
  step(dt: number) {
    for (const s of [this.a, this.b, this.l, this.on]) s.step(dt);
    return ![this.a.still(0.04), this.b.still(0.04), this.l.still(0.04), this.on.still(0.002)].every(Boolean);
  }
  /** It gets a little narrower where it gets long. */
  box(shuts = true): Box {
    const g = this.goal();
    let y = g.y + this.a.x;
    let h = Math.max(8, g.h + this.b.x - this.a.x);
    const pinch = Math.min(6, Math.max(0, h - g.h) * 0.05);
    if (shuts) (y += (h / 2) * (1 - this.on.x)), (h *= this.on.x);
    const x = g.x + this.l.x + pinch;
    return { x, y, w: g.x + g.w - x, h, r: Math.min(g.r, h / 2) };
  }
}
/** The shape of the flap of an envelope as large as the window: both upper corners are fixed, and its tip is round. `k`: 0 it is up, 1 it covers everything. */
export function lid(k: number, W = win.w, H = win.h) {
  const y = -40 + (H * 1.36 + 60) * k;
  const e = (H + 2) * k ** 1.7;
  const [r, half] = [46, W / 2];
  const dx = half * (r / Math.hypot(half, y || 1)) * 1.6;
  const dy = (y - e) * (dx / half);
  return `path("M0 -60 L${W} -60 L${W} ${e.toFixed(1)} L${(half + dx).toFixed(1)} ${(y - dy).toFixed(1)} Q${half} ${y.toFixed(1)} ${(half - dx).toFixed(1)} ${(y - dy).toFixed(1)} L0 ${e.toFixed(1)} Z")`;
}
