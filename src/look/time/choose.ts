// Any hour at all. One presses on it in the calendar, where one sees what else there is; what it is for lies there as an
// outline and goes along with the pointer, or with the arrow keys.
import * as app from '../app';
import { h } from '../kit/dom';
import { hears } from '../kit/ears';
import { I } from '../kit/icons';
import { after, calm } from '../kit/clock';
import { clamp } from '../kit/spring';
import { NOW, t } from '../world';
import type { When } from '../mail/boxes';
import type { Note } from './book';

const { time } = app;
const round = (m: number, by = 15) => Math.round(m / by) * by;
let stop: (() => void) | null = null;
/** `n`: where it would lie. `then`: when one has pressed. `not`: nobody wants it any more. */
export function choose(n: Note, then: (w: When) => void, not: () => void = () => {}) {
  stop?.();
  if (app.at.phone) return app.small.choose(n, then, not);
  if (!app.at.strip) app.peek();
  const long = n.to - n.from;
  // Only the day is wanted, no hour in it.
  const whole = !!n.allDay;
  // Not in the past: today it begins with the next quarter.
  const first = (day: number) => (day ? 0 : Math.ceil((NOW + 5) / 15) * 15);
  let now = { ...n, ghost: true, keep: undefined };
  const at = (day: number, min: number) => {
    day = Math.max(0, day);
    min = whole ? n.from : clamp(round(min), first(day), 1440 - 15);
    if (day === now.day && min === now.from && time.book.ghost) return;
    now = { ...now, day, from: min, to: min + long };
    time.book.haunt(now);
    app.wake();
  };
  const move = (e: PointerEvent) => {
    const above = time.dayAt(e.clientX, e.clientY);
    if (above !== null) return above >= 0 && at(above, now.from);
    const u = time.under(e.clientX, e.clientY, true);
    if (u && (whole || u.min >= 0) && u.day >= 0) at(u.day, time.month || whole ? now.from : u.min - long / 2);
  };
  let deaf: (() => void)[] = [];
  const within = (e: Event) => time.el.contains(e.target as Node);
  const down = (e: PointerEvent) => {
    if (!within(e)) return end();
    // What one can press there still can be pressed: another day, another week.
    const above = whole ? time.dayAt(e.clientX, e.clientY) : null;
    if (above === null && (e.target as Element).closest('header, .week, button:not(.ev)') && !(e.target as Element).closest('.ev')) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    move(e);
    end(true);
  };
  const key = (e: KeyboardEvent) => {
    const by = { ArrowUp: [0, -15], ArrowDown: [0, 15], ArrowLeft: [-1, 0], ArrowRight: [1, 0] }[e.key];
    if (e.key === 'Escape') end();
    // Not the one still held that has brought one here.
    else if (e.key === 'Enter') e.repeat || end(true);
    else if (by) at(now.day + by[0], now.from + by[1] * (e.shiftKey ? 4 : 1)), time.point(now);
    else return;
    e.preventDefault();
    e.stopImmediatePropagation();
  };
  const over = (e: PointerEvent) => within(e) && move(e);
  const end = (yes = false) => {
    for (const f of deaf) f();
    removeEventListener('keydown', key, true);
    time.el.classList.remove('chooses');
    hint.classList.remove('on');
    after(300, () => hint.remove());
    stop = null;
    if (yes) return then({ day: now.day, min: now.from, name: '' });
    time.book.haunt(null);
    not();
  };
  stop = end;
  const hint = h('div.chooses-says', { role: 'status' }, h('i', { html: I.days }), h('span', null, t(whole ? 'look.when.pressDay' : 'look.when.press')), h('button.icon', { type: 'button', title: `${t('common.cancel')}  Esc`, 'aria-label': t('common.cancel'), html: I.close, onpointerdown: (e: Event) => (e.stopImmediatePropagation(), end()) }));
  time.el.append(hint);
  requestAnimationFrame(() => hint.classList.add('on'));
  time.el.classList.add('chooses');
  time.point(now);
  time.book.haunt(now);
  // Whoever gives it up at once means this, not the letter behind it.
  addEventListener('keydown', key, true);
  // The press that has brought one here has nothing to do with the hour.
  after(calm() ? 0 : 30, () => {
    if (stop !== end) return;
    deaf = [hears('pointermove', over), hears('pointerdown', down)];
  });
}
