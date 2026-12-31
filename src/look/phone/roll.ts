// When something is, for a finger. The appointment stands still and the day is rolled along below it, with everything else
// that is on it, until the right hour lies there. Its end can be pulled to make it longer. It clicks into every quarter,
// and what is behind it in the calendar goes along.
import * as app from '../app';
import { h } from '../kit/dom';
import { calm, run } from '../kit/clock';
import { Card, grown, widest } from '../kit/card';
import { face } from '../kit/face';
import { Spring, clamp } from '../kit/spring';
import { DAY3, NOW, big, clock, dateOf, fullDate, lasts, people, t, weekday, when } from '../world';
import type { When } from '../mail/boxes';
import { colourOf, whole, type Note } from '../time/book';
import { month } from '../time/days';
import { busy } from '../time/others';
import { tick, zones, type Finger, type Grip } from './touch';

const { time } = app;
const HOUR = 64;
/** Where the appointment stands on it. */
const LEFT = 92;
/** So many days lie beside each other. */
const DAYS = 28;
const quarter = (m: number) => Math.round(m / 15) * 15;
const beds = new WeakMap<Element, (f: Finger) => Grip>();
zones.push({ on: '.roll-bed', pull: (f, way) => way === 'x' && beds.get(f.el.closest('.roll-bed')!)?.(f) });

/** `get`: what it is about, as it is now. `put`: it is at another time now. */
export function roll(get: () => Note, put: (n: Partial<Note>) => void) {
  const grey = (e: Note) => colourOf(e) || '#a6a6a6';
  let mine = false;
  const x = new Spring(get().from, [26, 0.94]);
  const w = new Spring(get().to - get().from, [34, 0.86]);
  const tape = h('div.roll-tape');
  const long = h('span');
  /** A letter comes back at once: it has no end one could pull. */
  const { rest } = get();
  const own = h(`div.roll-own${rest ? '.rests-at' : ''}`, null, long, rest ? null : h('i.roll-end'));
  if (rest) long.append(face(get().who[0] ?? 'you', 30));
  const bed = h('div.roll-bed.drags', { style: { '--at': `${LEFT}px` } }, tape, own);
  const strip = h('div.roll-days.sideways');
  /** Without hours there is nothing to roll. */
  const hours = (n = get()) => !n.allDay && n.until === undefined;
  let first = NaN;
  /** The days one can choose from begin today, or a little before the one it is on. */
  const days = () => {
    const { day } = get();
    if (day >= first && day < first + DAYS) return;
    first = day >= 0 && day < DAYS - 4 ? 0 : day - 3;
    strip.replaceChildren(...Array.from({ length: DAYS }, (_, i) => {
      const d = first + i;
      return h(`button.roll-day${weekday(d) > 4 ? '.free' : ''}`, { type: 'button', 'data-day': d, 'aria-label': fullDate(d), onclick: () => (tick(), put({ day: d, until: undefined })) }, h('small', null, d ? DAY3[weekday(d)] : t('time.today')), h('b', null, dateOf(d).getDate()));
    }));
  };
  const draw = () => {
    tape.style.transform = `translate3d(${(LEFT - (x.x * HOUR) / 60).toFixed(2)}px,0,0)`;
    const wide = rest ? 40 : Math.max(16, (w.x * HOUR) / 60 - 2);
    own.style.width = `${wide.toFixed(1)}px`;
    // How long it is it only says where there is room for it.
    long.style.opacity = rest || wide > 60 ? '' : '0';
  };
  const step = (dt: number) => (x.step(dt), w.step(dt), draw(), !(x.still(0.05) && w.still(0.05)));
  let filled = '';
  let on = NaN;
  /** What else there is that day. */
  const fill = () => {
    const now = get();
    const all = time.book.day(now.day).all.filter((e) => !e.allDay && !e.ghost && !e.task && !e.no && whole(e.id) !== whole(now.id));
    // What the others have that day lies below it, a thin line in the colour of each.
    const theirs = now.who.filter((id) => id !== 'you').map((id) => ({ id, all: busy(id, now.day, now) })).filter((a) => a.all.length).slice(0, 4);
    const id = JSON.stringify([now.day, all.map((e) => [e.id, e.from, e.to, e.title]), theirs]);
    if (id === filled) return;
    filled = id;
    const at = (from: number, to: number) => ({ left: `${(from * HOUR) / 60 + 1}px`, width: `${Math.max(8, ((to - from) * HOUR) / 60 - 2)}px` });
    tape.replaceChildren(
      ...Array.from({ length: 25 }, (_, i) => h('i.roll-hour', { style: { left: `${i * HOUR}px` } }, h('small', null, clock(i * 60)))),
      ...all.map((e) => h('i.roll-other', { style: { ...at(e.from, e.to), '--c': grey(e) } }, h('span', null, e.title))),
      ...theirs.flatMap((a, n) => a.all.map((b) => h('i.roll-theirs', { style: { ...at(b.from, b.to), top: `${70 + n * 6}px`, '--c': people[a.id].colour || '#a6a6a6' } }))),
    );
    bed.style.height = `${theirs.length ? 78 + theirs.length * 6 : 74}px`;
    if (!calm() && !Number.isNaN(on) && on !== now.day) tape.animate([{ opacity: 0, translate: `${Math.sign(now.day - on) * 40}px 0` }, { opacity: 1, translate: '0 0' }], { duration: 260, easing: 'cubic-bezier(.2,.9,.25,1)' });
    on = now.day;
  };
  /** It is somewhere else now, or somebody else is there, too. */
  const tell = () => {
    const now = get();
    days();
    for (const c of strip.children) {
      const d = +(c as HTMLElement).dataset.day!;
      c.classList.toggle('on', d >= now.day && d <= (now.until ?? now.day));
    }
    const chosen = strip.querySelector<HTMLElement>('.on');
    if (chosen && (chosen.offsetLeft < strip.scrollLeft + 12 || chosen.offsetLeft + chosen.offsetWidth > strip.scrollLeft + strip.clientWidth - 12)) strip.scrollTo({ left: chosen.offsetLeft - 70, behavior: calm() || Number.isNaN(on) ? 'auto' : 'smooth' });
    bed.hidden = !hours(now);
    own.style.setProperty('--c', grey(now));
    if (!rest) long.textContent = lasts(now.to - now.from);
    fill();
    // Whoever holds it moves it. Otherwise it rolls there by itself.
    if (mine) return;
    if (x.to !== now.from) x.go(now.from, [16, 1]);
    if (w.to !== now.to - now.from) w.go(now.to - now.from, [30, 0.8]);
    run(step);
  };
  const to = (from: number, end: number) => {
    const now = get();
    if (from !== now.from || end !== now.to) tick(4), put({ from, to: end });
  };
  beds.set(bed, (f) => {
    const b = own.getBoundingClientRect();
    const [from, all] = [x.x, w.x];
    // Whoever takes hold of its end makes it longer. A letter that comes back is there at once.
    const ends = !rest && f.x0 > b.right - 16 && f.x0 < b.right + 26;
    const late = (m: number) => clamp(m, 0, 1440 - 15);
    mine = true;
    return {
      move: (p) => {
        const by = (p.dx * 60) / HOUR;
        const now = get();
        if (ends) {
          w.go(clamp(all + by, 12, 720), [70, 1]);
          to(now.from, now.from + clamp(quarter(all + by), 15, 720));
        } else {
          x.jump(clamp(from - by, -40, 1465));
          const n = late(quarter(from - by));
          to(n, n + now.to - now.from);
        }
        run(step);
      },
      end: (p) => {
        const now = get();
        if (ends) w.go(now.to - now.from, [30, 0.7]);
        else {
          const n = late(quarter(x.x - (p.vx * 0.13 * 60) / HOUR));
          x.go(n, [15, 0.92]);
          to(n, n + now.to - now.from);
        }
        mine = false;
        run(step);
      },
    };
  });
  void time.book.sure(get().day, get().day + 7).then(() => el.isConnected && fill());
  const el = h('div.roll', null, strip, bed);
  tell();
  x.jump(get().from);
  w.jump(get().to - get().from);
  draw();
  requestAnimationFrame(() => {
    const at = strip.querySelector<HTMLElement>('.on');
    if (at) strip.scrollLeft = at.offsetLeft - 70;
  });
  return { el, tell };
}

/** Any hour at all, or only a day: one rolls the days below what it is for, and says that this is it. */
export function choose(n: Note, then: (w: When) => void, not: () => void) {
  let now: Note = { ...n };
  const whole_ = !!n.allDay;
  const say = h('span');
  const does = h('button.soft.push', { type: 'button', onclick: () => ((taken = true), card.shut(), then({ day: now.day, min: now.from, name: '' })) }, say);
  let taken = false;
  // Today it begins with the next quarter.
  const first = (day: number) => (day ? 0 : Math.ceil((NOW + 5) / 15) * 15);
  const put = (x: Partial<Note>) => {
    const long = now.to - now.from;
    now = { ...now, ...x };
    now.day = Math.max(0, now.day);
    now.from = clamp(now.from, Math.min(first(now.day), 1425), 1425);
    now.to = now.from + long;
    tells();
  };
  const days = whole_ ? month({ day: n.day, until: n.day }, ({ day }) => put({ day }), () => false, 0) : null;
  const rolls = whole_ ? null : roll(() => now, put);
  const tells = () => {
    say.textContent = n.rest ? t('look.lift.back', { when: when(now.day, now.from) }) : big(whole_ ? fullDate(now.day) : when(now.day, now.from));
    rolls?.tell();
  };
  const content = h('div.note.when-else', null, n.title ? h('div.name', null, n.title) : null, days?.el ?? rolls!.el, does);
  tells();
  const from = app.small.mine() ?? document.querySelector<HTMLElement>('.deck .knob.mid')!;
  const card = new Card(from, content, grown(Math.min(widest(), 372), () => from));
  card.onshut = () => taken || not();
}
