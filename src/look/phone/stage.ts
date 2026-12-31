// Where everything stands on a phone. There is one column, and nothing lies above anything else: the list is there all the
// time, and a letter is one of its rows that has unfolded. What was above it has gone up, what was below it has gone down,
// and when it folds again they come back to it. On a phone that is unfolded itself the list stays where it is, and the
// letter runs out of its row onto the page beside it (plan.ts).
import * as app from '../app';
import { calm } from '../kit/clock';
import type { Body, Box } from '../kit/liquid';
import { Spring, clamp, mix, smooth } from '../kit/spring';
import type { Row } from '../mail/list';
import { deck } from './deck';
import { lay, plan } from './plan';
import { day } from './day';
import { safe } from './safe';
import { morph } from './leaf';
import '../mail/sieve';

const { at, list, page, open, tall, side, head, empty, pane } = app;
const HEAD = 64;
/** What one has asked for stands in a line of its own below the title (mail/sieve.ts). */
const chosen = head.querySelector('.sieved')!;
const sifted = new Spring(0, [28, 0.94]);
export const below = () => safe.top + HEAD + sifted.x * 42;
/** A page that is being pulled: down out of its place, or up beyond its end. `list`: the list, to the right, by whoever goes back. */
export const tug = { y: new Spring(0, [27, 0.84]), x: new Spring(0, [27, 0.84]), up: new Spring(0, [27, 0.9]), list: new Spring(0, [27, 0.84]) };
/** The list is being pulled down, and so much one sees of what is above it. */
export const mouth = { y: 0, x: 0, /** A page lies on it, or is on its way there. */ seen: 1 };
/** Beyond the end of a letter lies the next one, and one sees whether letting go opens it. */
export const onward = { row: null as Row | null, k: new Spring(0, [36, 0.82]) };
/** The page one has just turned over. It goes out as the next one comes in. */
let turned: { el: HTMLElement; way: number; h: number } | null = null;
export const edge = { top: 0, low: 0 };
const all = [tug.y, tug.x, tug.up, onward.k];
/** How much one sees of the crease: 0 where the phone lies flat, 1 where it stands half open. */
export const bent = new Spring(0, [16, 1]);
export function step(dt: number) {
  sifted.go(chosen.childElementCount ? 1 : 0);
  if (calm()) sifted.jump(sifted.to), bent.jump(bent.to);
  for (const s of [...all, sifted]) s.step(dt);
  const goes = !bent.still(0.002);
  if (goes) bent.step(dt), lay(at.W, at.H, bent.x);
  tug.list.step(dt);
  return goes || ![tug.y.still(0.05), tug.x.still(0.05), tug.up.still(0.05), tug.list.still(0.05), onward.k.still(0.004), sifted.still(0.002)].every(Boolean);
}
/** Where a row is seen right now, whatever stands open. */
export const where = (r: Row) => {
  const p = list.part;
  const [i, n] = [list.rows.indexOf(r), p ? list.rows.indexOf(p.row) : -1];
  return list.y + r.y - list.sy.x + (!p || i === n ? 0 : i < n ? p.up : p.down);
};
/** The next one unfolds, and the one before goes out with everything that is above it. */
export function turn(r: Row, way: number) {
  // Beside the list it is only another page.
  if (plan.pages > 1) return void all.forEach((s) => s.jump(0));
  const y = clamp(where(r), -r.full, at.H);
  // What lies further up comes from above and pushes the other one down.
  const from = list.part?.row;
  way ||= from && from !== r ? Math.sign(list.rows.indexOf(r) - list.rows.indexOf(from)) || 1 : 1;
  if (!calm()) {
    turned?.el.remove();
    const el = page.el.cloneNode(true) as HTMLElement;
    el.classList.add('turned');
    el.inert = true;
    pane.insertBefore(el, page.el);
    el.querySelector('.body')!.scrollTop = page.body.scrollTop;
    turned = { el, way, h: edge.low - edge.top };
  }
  list.sy.jump(list.y + r.y - y);
  list.flap.go(() => list.box(r), true);
  for (const s of all) s.jump(0);
  if (!calm()) tall.jump(0).go(1, [24, 0.9]);
}
const NONE: Box = { x: 0, y: 0, w: 0, h: 0, r: 0 };
let was: Row | null = null;
export function draw(): boolean {
  const { W, H } = at;
  const two = plan.pages > 1;
  const { list: mails, page: P } = plan;
  // Whoever pulls on beyond the end wants to see what comes, and the drops make room for it.
  deck.aside = open.to && !two ? smooth(10, 54, tug.up.x) : 0;
  deck.place();
  const c = day.place();
  const k2 = clamp(day.k.x);
  const y0 = below();
  // Only where it comes up below the mail it takes something of its room.
  const beside = two || (plan.side && !plan.halves);
  const floor = beside ? H : mix(H, plan.stands ? plan.floor : c.y - 6, smooth(0, 1, k2));
  at.pane = { x: 0, y: 0, w: two ? P.x : W, h: floor, r: 0 };
  const g = list.flap;
  const o = app.other;
  // From a row it unfolds in its place. From somewhere else it only comes up.
  const inRow = !o || !!o.row;
  const x0 = mails.x + 4;
  const wide = mails.w - 8;
  const view = floor - y0;
  list.under = k2 > 0.5 && !beside ? 10 : H - deck.free('list') - 4;
  // It swings a little beyond its row, but never gets smaller than what is written in it. When it goes, it only goes out.
  const a = tall.x < 0 ? tall.x * 0.14 : tall.x;
  const b = g.box(false);
  const bodies: Body[] = [{ boxes: [{ x: -40, y: -40, w: W + 80, h: H + 80, r: 0 }], join: 1, fill: '--pane', lift: -1 }];
  let hy = 0;
  list.part = null;
  const on = open.x > 0.0005 || a > 0.0005 || open.to > 0;
  if (!on && was) (was = null), list.leave();
  const lined = () => app.relined(app.liningOf(o ? o.of?.() ?? null : page.letter?.to ?? null));
  if (on && two) {
    was = list.cur;
    const k = clamp(open.x);
    const own = smooth(0, 0.6, a);
    const [ty, tx] = [tug.y.x * own, Math.max(0, tug.x.x) * own];
    // A row that is scrolled away leaves a small piece of its flap at the edge.
    const lo = clamp(b.y, y0 + 2, H - 16);
    const hi = clamp(b.y + b.h, lo + 12, H - 4);
    const [y, low] = [mix(lo, 0, a) + ty, mix(hi, H, a) - tug.up.x * own];
    // It runs out of its row and fills its page. Whoever pushes it back holds it by its edge.
    const x = P.x + tx;
    const s: Box = { x, y, w: Math.max(open.to ? 3 : 0, P.w * k - tx), h: Math.max(8, low - y), r: mix(12, 0, smooth(0.8, 1, a)) + clamp(ty / 40 + tx / 40 + tug.up.x / 60) * 26 };
    at.sheet = s;
    [edge.top, edge.low] = [s.y, s.y + s.h];
    // Its ground goes on below the drops, up to the edge of the phone.
    const ground: Box = { ...s, w: Math.max(0, (W - P.x) * k - tx) };
    const row: Box = { x: b.x, y: lo, w: x - b.x + 1, h: hi - lo, r: Math.min(b.r ?? 0, (hi - lo) / 2) };
    const hangs = inRow && list.cur && !list.cur.gone && g.on.x > 0.01;
    if (!app.veil.on && ground.w > 1) bodies.push({ boxes: hangs ? [ground, row] : [ground], join: Math.min(12, ground.w), fill: '--env', lining: { x: s.x, y: s.y, ...lined() }, lift: 0.2 + 0.8 * clamp(tug.y.x / 60 + Math.min(1, Math.abs(tall.v) / 12)) });
    // While it shuts nobody reads any more: only the sheet is left.
    const clear = app.veil.on ? 0 : open.to ? smooth(0.05, 0.4, open.x) : smooth(0.55, 0.95, open.x);
    if (o) o.place(s, P.w, clear, H), page.place(0, 0, 0, 0, P.w);
    else page.place(s.x, s.y, s.w, s.h, P.w, clear, H), (page.crown.style.opacity = clear < 1 ? String(clear) : ''), morph(1, list.cur, P.w, false);
    page.foot.style.opacity = String(smooth(0.5, 1, k));
    page.foot.style.transition = 'none';
  } else if (on && g.on.x > 0.01) {
    was = list.cur;
    // The nearer it is to its row, the less it matters how somebody has pulled at it.
    const own = smooth(0, 0.6, a);
    const [ty, tx] = [tug.y.x * own, tug.x.x * own];
    const y = mix(b.y, 0, a) + ty;
    const low = mix(b.y + b.h, floor, a) - tug.up.x * own - ty * 0.42;
    const thin = clamp(ty / 260) * 12 + clamp(Math.abs(tx) / 300) * 10;
    const over = clamp(a * 1.25);
    const [h_, r] = [Math.max(8, low - y), mix(b.r, 0, smooth(0.8, 1, a)) + clamp(ty / 40 + Math.abs(tx) / 40 + tug.up.x / 60) * 34];
    const s: Box = { x: mix(b.x, P.x, over) + thin + tx, y, w: mix(b.w, P.w, over) - 2 * thin, h: h_, r };
    // Its ground goes on below the clock and the drops, up to the edges of the phone.
    const ground: Box = { x: mix(b.x, 0, over) + thin + tx, y, w: mix(b.w, W, over) - 2 * thin, h: h_, r };
    at.sheet = s;
    [edge.top, edge.low] = [s.y, s.y + s.h];
    // At the very end the row takes over from the page, with everything a page doesn't have.
    const last = open.to || o ? 1 : smooth(0.0008, 0.014, a);
    if (inRow && list.cur) {
      // Back they come one after the other, each a little later than the one before.
      const slow = open.to || calm() ? 0 : clamp(-tall.v / 9) * 13 * smooth(0, 0.25, a);
      list.part = { row: list.cur, up: s.y - b.y, down: s.y + s.h - b.y - b.h, slow, hides: turned ? -turned.way : 0, shows: 1 - last };
      hy = Math.min(0, s.y - y0 - mouth.y);
    }
    if (onward.row && !onward.row.gone && onward.k.x > 0.01 && inRow) {
      const e = 0.5 * (1 - onward.k.x);
      bodies.push({ boxes: [{ x: x0 + 40 * e, y: where(onward.row) + 5, w: wide - 80 * e, h: onward.row.full, r: 24 }], join: 1, fill: '--env', lift: 0.3, alpha: clamp(onward.k.x) });
    }
    const n = lined();
    if (!app.veil.on) bodies.push({ boxes: [ground], join: 1, fill: '--env', lining: { x: ground.x, y: s.y, ...n }, lift: 0.2 + 0.8 * clamp(tug.y.x / 60 + Math.min(1, Math.abs(tall.v) / 12)) });
    const clear = app.veil.on ? 0 : open.to ? smooth(0.12, 0.6, a) : smooth(0.4, 0.95, a);
    if (o) o.place(s, P.w, clear, Math.max(floor, s.h)), page.place(0, 0, 0, 0, P.w);
    else page.place(s.x, s.y, s.w, s.h, P.w, last, Math.max(floor, s.h)), (page.crown.style.opacity = last < 1 ? String(last) : ''), morph(clamp(a, -0.1, 1.1), list.cur, s.w, !open.to);
    page.foot.style.opacity = String(1 - deck.aside);
    page.foot.style.transition = deck.aside ? 'none' : '';
    if (turned) {
      const q = turned.way > 0 ? s.y - turned.h : s.y + s.h;
      turned.el.style.transform = `translate3d(${P.x.toFixed(1)}px,${q.toFixed(1)}px,0)`;
      turned.el.style.height = `${turned.h.toFixed(1)}px`;
      bodies.push({ boxes: [{ x: 0, y: q, w: W, h: turned.h, r: 24 * (1 - smooth(0.9, 1, a)) }], join: 1, fill: '--env', lift: 0.2 });
      if (a > 0.995 || !open.to) turned.el.remove(), (turned = null);
    }
    // The next one has come from wherever it was, and for that the list may have gone beyond its ends. As soon as nobody
    // sees it any more it is back where it can be, with the row one will come back to in sight.
    if (open.to && !turned && a > 0.995) {
      const [r, room] = [list.cur, view - mouth.y - list.under];
      const to = clamp(r && inRow && !r.gone ? clamp(list.sy.to, r.y + r.full + 4 - room, r.y) : list.sy.to, 0, list.max);
      if (to !== list.sy.to) {
        // The rows were moved out of the way from where they had been.
        const by = to - list.sy.x;
        list.sy.jump(to);
        if (list.part) (list.part.up += by), (list.part.down += by);
      }
    }
  } else {
    page.place(0, 0, 0, 0, P.w);
    o?.place(NONE, P.w, 0);
    if (o && !open.to) app.put(null), list.leave();
    if (g.on.x > 0.01 && !app.veil.on) bodies.push({ boxes: [b], join: 1, fill: '--env', lift: 0.08, alpha: clamp(g.on.x * 1.6) });
    turned?.el.remove(), (turned = null);
  }
  // What is written on the pen's sheet doesn't come out of the list: so the list steps back.
  const off = tug.list.x;
  const seen = (inRow || two ? 1 : 1 - smooth(0.02, 0.5, a)) * (1 - smooth(0.24, 0.56, Math.abs(off) / mails.w));
  mouth.x = off;
  mouth.seen = two ? 1 : 1 - smooth(0.02, 0.4, a);
  head.style.transform = `translate3d(${(mails.x + off).toFixed(1)}px,${(safe.top + hy).toFixed(2)}px,0)`;
  head.style.width = `${mails.w.toFixed(1)}px`;
  head.style.visibility = hy < -y0 || seen < 0.02 || (turned && turned.way > 0) ? 'hidden' : 'visible';
  head.style.opacity = list.el.style.opacity = String(seen);
  list.draw(x0 + off, y0 + mouth.y, wide, Math.max(0, view - mouth.y));
  // What was found besides letters stands above it.
  const used = empty.classList.contains('on') ? list.rows.reduce((m, r) => (r.gone ? m : Math.max(m, r.y + r.full)), 0) : 0;
  empty.style.transform = `translate3d(${(mails.x + off).toFixed(1)}px,${(y0 + mouth.y + used).toFixed(1)}px,0)`;
  empty.style.width = `${mails.w.toFixed(1)}px`;
  empty.style.height = `${Math.max(120, Math.min(view, deck.free('list') - y0) - used)}px`;
  empty.style.opacity = String(seen * (two ? 1 : 1 - smooth(0, 0.6, open.x)));
  // What one is told stands where there is nothing else to read: above the drops, on the page with the mail.
  app.toast.el.style.translate = `${(mails.x + mails.w / 2).toFixed(1)}px ${(deck.free(two ? 'list' : 'page') - H - (two ? 12 : lift)).toFixed(1)}px`;
  if (!on || inRow || two) for (const f of app.drops) {
    const groups = f();
    const some: Box[] = groups.filter((x) => x.length === 1).flat();
    for (const x of groups.filter((x) => x.length > 1).slice(0, 2)) bodies.splice(1, 0, { boxes: x.slice(-8), join: 13, fill: '--env', lift: 0.12 });
    for (let i = 0; i < Math.min(16, some.length); i += 8) bodies.splice(1, 0, { boxes: some.slice(i, i + 8), join: 1, fill: '--env', lift: 0.12 });
  }
  app.liquid.draw(bodies);
  void side;
  return day.moves;
}
/** How far above the drops the last thing one did is told. */
let lift = 12;
export const raise = (y: number) => (lift = y);
