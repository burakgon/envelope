// With the day beside the mail a letter can be taken out of the list and put into an hour. There it lies until then, and
// comes back by itself. Whoever only holds it gets the menu, as everywhere.
import * as app from '../app';
import { h } from '../kit/dom';
import { calm, run } from '../kit/clock';
import { face } from '../kit/face';
import { Spring, clamp, mix } from '../kit/spring';
import { NOW, dayName, people, t, when } from '../world';
import type { Row } from '../mail/list';
import type { When } from '../mail/boxes';
import { look } from '../mail/later';
import { day } from './day';
import { deck } from './deck';
import { tick, type Finger, type Grip } from './touch';

const { list, time } = app;
const [WIDE, HIGH] = [232, 54];
export function lift(r: Row, f0: Finger, only: () => void): Grip {
  const l = r.letter!;
  const b = list.box(r);
  const words = h('small', null, l.subject);
  const el = h('div.lifted', null, face(l.who, 38), h('span', null, h('b', null, people[l.who].name), words));
  app.app.append(el);
  r.el.classList.add('lifts');
  // It comes out of its row, and from then on hangs above the finger.
  const k = new Spring(calm() ? 1 : 0, [26, 0.82]).go(1);
  const x = new Spring(b.x + b.w / 2, [44, 0.9]);
  const y = new Spring(b.y + b.h / 2, [44, 0.9]);
  const [x0, y0] = [f0.x, f0.y];
  let [px, py] = [x0, y0];
  let moved = false;
  let over = false;
  let w: When | null = null;
  /** How long it has been at the edge. Whoever only comes in over it means nothing by that. */
  let edge = 0;
  const soonest = () => Math.ceil((NOW + 5) / 15) * 15;
  const place = () => {
    const wide = mix(b.w, WIDE, k.x);
    const high = mix(b.h, HIGH, k.x);
    el.style.width = `${wide.toFixed(1)}px`;
    el.style.height = `${high.toFixed(1)}px`;
    el.style.transform = `translate3d(${(x.x - wide / 2).toFixed(2)}px,${(y.x - high / 2).toFixed(2)}px,0) rotate(${clamp(x.v / 900, -0.09, 0.09).toFixed(4)}rad)`;
  };
  const tell = (n: When | null) => {
    if (n?.day === w?.day && n?.min === w?.min) return;
    w = n;
    look(l, n);
    words.textContent = n ? t('look.lift.back', { when: when(n.day, n.min) }) : l.subject;
    el.classList.toggle('lands', !!n);
    if (n) tick(4);
  };
  const step = (dt: number) => {
    if (over) return false;
    for (const s of [k, x, y]) s.step(dt);
    place();
    if (moved) {
      const b = day.box();
      const [top, low] = [b.y + 70, deck.free('page') - 22];
      const there = px > b.x && py > top - 40;
      // Held at an edge, the day goes on.
      const by = !there ? 0 : py > low ? py - low : py < top + 12 ? py - top - 12 : 0;
      edge = by ? edge + dt : 0;
      if (by && w && edge > (by < 0 ? 0.42 : 0.14)) time.sy.jump(clamp(time.sy.x + clamp(by, -40, 40) * dt * 12, 0, time.max));
      const u = there ? time.under(px, py - 22) : null;
      // It can't come back in the past.
      tell(u && u.day >= 0 ? { day: u.day, min: clamp(Math.round(u.min / 15) * 15, u.day ? 0 : soonest(), 1425), name: dayName(u.day) } : null);
      app.wake();
    }
    return true;
  };
  x.go(clamp(px, WIDE / 2 + 8, app.at.W - WIDE / 2 - 8));
  y.go(py - 52);
  place();
  run(step);
  const down = (home: boolean) => {
    if (home) {
      tell(null);
      for (const s of [x, y, k]) s.go(s === k ? 0 : s === x ? b.x + b.w / 2 : list.box(r).y + b.h / 2, [30, 1]);
      const back = (dt: number) => {
        for (const s of [k, x, y]) s.step(dt);
        place();
        if (k.x > 0.02 && !calm()) return true;
        el.remove();
        r.el.classList.remove('lifts');
        return false;
      };
      over = true;
      return run(back);
    }
    over = true;
    el.remove();
    r.el.classList.remove('lifts');
  };
  return {
    move: (f) => {
      [px, py] = [f.x, f.y];
      if (!moved && Math.hypot(f.x - x0, f.y - y0) > 10) moved = true;
      x.go(clamp(px, WIDE / 2 + 8, app.at.W - WIDE / 2 - 8));
      y.go(py - 52);
    },
    end: () => {
      if (!moved) return down(true), only();
      if (!w) return down(true);
      const at = { x: x.x - WIDE / 2 + 27, y: y.x, s: 38 / 32 };
      const to = w;
      down(false);
      app.later(r, to, at);
    },
    stop: () => down(true),
  };
}
