// Something that goes to where it should be like a thing with weight. Solved exactly, so it is the same at 60 and at
// 240 pictures a second, and it can be turned round at any moment.

/** How fast (radians a second), and how much it swings (1: not at all). */
export type Feel = readonly [w: number, z: number];
/** Things that make room. */
export const GLIDE: Feel = [21, 0.9];

/** Whoever asks for less motion: nothing is on its way, everything is where it belongs. What a finger holds still follows it. */
const less = matchMedia('(prefers-reduced-motion: reduce)');
let cut = less.matches;
less.addEventListener('change', () => (cut = less.matches));

export class Spring {
  v = 0;
  to: number;
  constructor(
    public x: number,
    public feel: Feel = GLIDE,
  ) {
    this.to = x;
  }
  go(to: number, feel?: Feel) {
    this.to = to;
    if (feel) this.feel = feel;
    return this;
  }
  jump(x: number) {
    this.x = this.to = x;
    this.v = 0;
    return this;
  }
  /** Everything about it lies elsewhere now: it goes on as it was, only there. */
  shift(by: number) {
    this.x += by;
    this.to += by;
  }
  step(dt: number) {
    if (cut) return (this.v = 0), (this.x = this.to);
    const [w, z] = this.feel;
    const d = this.x - this.to;
    if (d === 0 && this.v === 0) return this.x;
    if (z >= 1) {
      const e = Math.exp(-w * dt);
      const b = this.v + w * d;
      this.x = this.to + (d + b * dt) * e;
      this.v = (this.v - w * b * dt) * e;
    } else {
      const wd = w * Math.sqrt(1 - z * z);
      const e = Math.exp(-z * w * dt);
      const [c, s] = [Math.cos(wd * dt), Math.sin(wd * dt)];
      const b = (this.v + z * w * d) / wd;
      this.x = this.to + e * (d * c + b * s);
      this.v = e * (this.v * c - (z * w * b + wd * d) * s);
    }
    return this.x;
  }
  /** `by`: what nobody sees any more. Then it is there. */
  still(by = 0.001): boolean {
    if (Math.abs(this.x - this.to) > by || Math.abs(this.v) > by * 14) return false;
    this.x = this.to;
    this.v = 0;
    return true;
  }
}

export const clamp = (v: number, a = 0, b = 1) => (v < a ? a : v > b ? b : v);
export const mix = (a: number, b: number, k: number) => a + (b - a) * k;
/** 0 below `a`, 1 above `b`, soft at both ends. */
export const smooth = (a: number, b: number, v: number) => {
  const k = clamp((v - a) / (b - a));
  return k * k * (3 - 2 * k);
};
