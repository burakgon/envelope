// The ruler tips over. In the drop the day lies on its side: a line with a piece on it for everything there is. Pulled up,
// the line swings down like a hand of a clock and gets as long as the day, the pieces swing with it and get as wide as the
// page, the short mark for now is the line across it, and the name of what comes next goes along with its piece. It is the
// same day all the time, only seen from near, and under the finger it goes back the same way.
import { time } from '../app';
import { h } from '../kit/dom';
import { face } from '../kit/face';
import { clamp, mix, smooth } from '../kit/spring';
import { NOW } from '../world';
import { colourOf, mine, type Note } from '../time/book';

const line = h('u.tip-line');
const now = h('u.tip-now');
const name = h('b.tip-name');
const blocks = h('div');
export const tips = h('div.tips', { 'aria-hidden': 'true' }, line, blocks, now, name);
const had = new Map<string, HTMLElement>();
export interface Ruler { x: number; y: number; w: number; from: number; to: number; /** It stands already, and only gets longer. */ up?: boolean }
let on = false;
let says = '';
let wide = 0;
let at = [0, 0];

/** `k`: how far the day is open. `some`: what lies on the ruler. `next`: whose name stands above it. */
export function tip(k: number, r: Ruler, some: Note[], next: Note | null, words: HTMLElement, room: number, top: number) {
  const is = k > 0.004 && k < 0.985;
  if (is !== on) {
    on = is;
    tips.classList.toggle('on', is);
    if (!is) return void (time.sheet.style.opacity = '');
    says = '';
  }
  if (!is) return;
  const e = smooth(0.01, 0.84, k);
  const turn = r.up ? 1 : e;
  const a = (turn * Math.PI) / 2;
  const [c, s] = [Math.cos(a), Math.sin(a)];
  const deg = (turn * 90).toFixed(3);
  const pale = 1 - smooth(0.93, 0.985, k);
  const come = String(smooth(0.84, 0.93, k));
  time.sheet.style.opacity = come;
  time.line.style.opacity = come;
  const span = r.to - r.from;
  const high = (span / 60) * time.hh;
  // Where the line begins, and how long it is by now
  const left = time.X(time.day) + 4;
  const ax = mix(r.x, left, e);
  const ay = mix(r.y, top + time.Y(r.from), e);
  const long = mix(r.w, high, e);
  const part = (m: number) => clamp((m - r.from) / span);
  /** What is earlier or later than the ruler lies at its end, and goes to its own hour from there. */
  const lies = (m: number) => mix(part(m) * r.w, ((m - r.from) / span) * high, e);
  /** Something that lies on the line and goes round with it: how long it is on it, and how far it stands off from it. */
  const lay = (el: HTMLElement, u: number, along: number, cross: number, off: number) => {
    const z = el.style;
    z.width = `${along.toFixed(1)}px`;
    z.height = `${cross.toFixed(1)}px`;
    z.transform = `translate3d(${ax.toFixed(2)}px,${ay.toFixed(2)}px,0) rotate(${deg}deg) translate3d(${u.toFixed(2)}px,${(-cross - off).toFixed(2)}px,0)`;
  };
  const seen = new Set<string>();
  const w2 = e ** 1.6;
  for (const n of some) {
    const t = time.slip(n.id);
    if (!t) continue;
    seen.add(n.id);
    const colour = colourOf(n);
    const own = (mine(n) || !!n.task) && !colour;
    let el = had.get(n.id);
    if (!el) {
      had.set(n.id, (el = h(`i${n.rest ? '.dot' : ''}${own ? '.own' : ''}`, { style: { '--c': colour || '#999' } }, n.rest ? face(n.who[0], 16) : null)));
      blocks.append(el);
    }
    const b = t.box;
    const u = lies(n.from);
    const lane = (b.x - left) * e;
    if (n.rest) {
      // Whoever's letter lies there stays upright.
      const [x, y] = [ax + c * u + s * lane, ay + s * u];
      el.style.transform = `translate3d(${(x + mix(-8, 3, e)).toFixed(2)}px,${(y + mix(-8, 4, e)).toFixed(2)}px,0)`;
      el.style.opacity = String(pale);
      continue;
    }
    const along = mix(Math.max(0.024, part(n.to) - part(n.from)) * r.w, b.h, e);
    lay(el, u + (b.y - time.Y(n.from)) * e, along, mix(7, b.w, w2), lane - 3.5 * (1 - e));
    el.style.borderRadius = `${mix(3.5, 9, e).toFixed(1)}px`;
    el.style.setProperty('--full', `${mix(own ? 46 : 100, own ? 11 : 42, smooth(0.1, 0.9, e)).toFixed(1)}%`);
    el.style.opacity = String(pale * (n.to <= NOW && !n.day ? 0.42 : 1));
  }
  for (const [id, el] of had) if (!seen.has(id)) el.remove(), had.delete(id);
  // What all of it lies on
  line.style.width = `${long.toFixed(1)}px`;
  line.style.transform = `translate3d(${ax.toFixed(2)}px,${ay.toFixed(2)}px,0) rotate(${deg}deg)`;
  line.style.opacity = String(1 - smooth(0.55, 0.9, k));
  lay(now, lies(NOW) - 1.2 * (1 - e) + (time.nowAt - time.Y(NOW)) * e, mix(2.5, 1.5, e), mix(13, time.w - 6 - left, w2), -6.5 * (1 - e) - 4 * e);
  now.style.opacity = String(some.length && some.every((n) => n.day !== 0) ? 0 : pale);
  // The name of what comes next
  const t = next && time.slip(next.id);
  name.hidden = !t;
  if (!t || !next) return;
  if (says !== next.title) {
    says = name.textContent = next.title;
    wide = Math.min(room, words.scrollWidth);
    at = [words.offsetLeft + words.parentElement!.offsetLeft, words.offsetTop + words.parentElement!.offsetTop];
  }
  const u = lies(next.from);
  const [x, y] = [ax + c * u, ay + s * u];
  const [dx, dy] = r.up ? [t.box.x - left + 9, 4.6 + t.box.y - time.Y(next.from)] : [mix(at[0] - r.x - part(next.from) * r.w, t.box.x - left + 9, e), mix(at[1] - r.y, 4.6 + t.box.y - time.Y(next.from), e)];
  name.style.transform = `translate3d(${(x + dx).toFixed(2)}px,${(y + dy).toFixed(2)}px,0) scale(${mix(1, 0.931, e).toFixed(4)})`;
  name.style.width = `${mix(wide, Math.max(40, t.box.w - 14), w2).toFixed(1)}px`;
  // Where the ruler stands there is no room for a name before.
  name.style.opacity = String(pale * (r.up ? smooth(0.2, 0.6, e) : 1));
}
