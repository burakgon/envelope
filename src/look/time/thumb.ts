// How a finger pushes the calendar: up and down through the hours, sideways through the days. The same on a phone and on
// a large screen.
import * as app from '../app';
import { clamp } from '../kit/spring';
import { Glide, asks, rubber, type Finger, type Grip, type Zone } from '../phone/touch';
import { hand } from './hand';

const { time } = app;

const hours = new Glide({
  get: () => (time.month ? time.top.x * time.rowH(1) : time.listed ? time.ly.x : time.sy.x),
  set: (y, over) => {
    if (time.month) return void (time.top.jump(y / time.rowH(1)), (time.sy.v = 0), app.wake());
    if (time.listed) return time.roll(y + (over ? rubber(over, 260) : 0));
    time.sy.jump(y + (over ? rubber(over, 260) : 0));
    app.wake();
  },
  max: () => (time.month ? 1e6 : time.max),
  to: () => (time.month ? time.top.to * time.rowH(1) : time.listed ? time.ly.to : time.sy.to),
});
/** `down`: what happens when it is pulled down at its beginning. */
export const pushed = (down?: () => Grip | null): Pick<Zone, 'down' | 'pull' | 'hold'> => ({
  // Whoever touches what moves stops it. A day above it is meant.
  down: (f) => hours.hold() && !f.el.closest('.days'),
  pull: (f, way) => {
    if (time.month) {
      if (way === 'x') return null;
      const from = time.top.x;
      return {
        move: (p) => (time.top.jump(from - p.dy / time.rowH(1)), app.wake()),
        end: (p) => (time.top.go(Math.round(time.top.x - (p.vy * 0.16) / time.rowH(1)), [16, 1]), app.wake()),
      };
    }
    if (way === 'y') return down && f.dy > 0 && (time.listed ? time.ly : time.sy).x < 1 && !f.el.closest('.days') ? down() : hours.grip();
    if (time.listed && !f.el.closest('.days')) return null;
    // Sideways one goes from day to day. A week goes as a whole.
    const n = time.n.to;
    const from = time.at.x;
    const own = time.day;
    const wide = time.dw + (n < 2 ? 24 : 0);
    const week = f.el.closest('.days') && n < 2 ? 7 : 1;
    return {
      move: (p) => time.slide(from - (p.dx / wide) * week * time.per),
      end: (p) => {
        const go = -(p.dx + p.vx * 0.16) / wide;
        const by = n > 4 ? 7 * (Math.abs(go) > 1.6 ? Math.sign(go) : 0) : n > 1 ? Math.round(go) : week * clamp(Math.round(go * (week > 1 ? 1.4 : 1.3)), -1, 1);
        const to = Math.round(from) + by;
        time.at.go(to, [22, 0.98]);
        time.at.v = clamp((-p.vx / wide) * week * time.per, -18, 18);
        const d = n < 2 ? to : n > 4 ? own + by : clamp(time.day, to, to + n - 1);
        time.show(d);
        time.at.go(to);
      },
    };
  },
  hold: (f: Finger) => {
    if (!f.el.closest('.field, .long')) return null;
    if (!time.listed) return hand.take(f.x, f.y, f.el);
    // There is no hour to pull it to here. So it says what else one can do with it.
    return f.el.closest('.ev') ? asks(f) : null;
  },
});
