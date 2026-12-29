// A small month to choose a day from. Where something may last for days one pulls over all of them. What there is already
// is a dot below its day.
import { time } from '../app';
import { h } from '../kit/dom';
import { hears } from '../kit/ears';
import { I } from '../kit/icons';
import { calm } from '../kit/clock';
import { DAY1, dateOf, dayOf, fullDate, monthOf, t } from '../world';
import { set } from '../set';
import { monday } from './time';

export interface Span { day: number; until: number }
/** `put`: these are the days now. `many`: whether it may be more than one. */
export function month(at: Span, put: (s: Span) => void, many: () => boolean = () => false, least = -Infinity) {
  let { day: a, until: b } = at;
  let from = 0;
  const name = h('b');
  const cells = Array.from({ length: 42 }, () => h('button.month-day', { type: 'button', tabIndex: -1 }));
  const drops = Array.from({ length: 6 }, () => h('i.month-drop'));
  const go = (by: number) => {
    const d = dateOf(from);
    from = dayOf(new Date(d.getFullYear(), d.getMonth() + by, 1));
    fill();
    if (!calm()) grid.animate([{ transform: `translateX(${by * 26}px)`, opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 220, easing: 'cubic-bezier(.2,.9,.25,1)' });
  };
  const turn = (icon: typeof I.back, key: 'calendar.header.previousPeriod' | 'calendar.header.nextPeriod', by: number) => h('button.icon', { type: 'button', title: t(key), 'aria-label': t(key), html: icon, onclick: () => go(by) });
  const grid = h('div.month-grid', { role: 'grid' }, drops, cells);
  const el = h('div.month', null, h('header', null, name, turn(I.back, 'calendar.header.previousPeriod', -1), turn(I.next, 'calendar.header.nextPeriod', 1)), h('div.month-names', null, Array.from({ length: 7 }, (_, i) => h('span', null, DAY1[(i + set.starts) % 7]))), grid);
  const first = () => monday(from);
  /** The drop lies below the days, in each week the part of it that is there. */
  const draw = () => {
    drops.forEach((d, r) => {
      const x = first() + r * 7;
      const [p, q] = [Math.max(a, x), Math.min(b, x + 6)];
      const on = q >= p;
      d.style.opacity = on ? '1' : '0';
      if (on) Object.assign(d.style, { left: `${((p - x) / 7) * 100}%`, width: `${((q - p + 1) / 7) * 100}%`, top: `${(r / 6) * 100}%` });
    });
    cells.forEach((c, i) => {
      const d = first() + i;
      const on = d >= a && d <= b;
      c.classList.toggle('on', on);
      c.setAttribute('aria-selected', String(on));
      c.tabIndex = d === a ? 0 : -1;
    });
  };
  const fill = () => {
    const m = dateOf(from).getMonth();
    name.textContent = monthOf(from);
    cells.forEach((c, i) => {
      const d = first() + i;
      const date = dateOf(d);
      c.className = `month-day${date.getMonth() === m ? '' : ' out'}${d === 0 ? ' now' : ''}${time.book.day(d).all.some((e) => !e.ghost && !e.rest) ? ' some' : ''}`;
      c.textContent = String(date.getDate());
      c.dataset.day = String(d);
      c.setAttribute('aria-label', fullDate(d));
      (c as HTMLButtonElement).disabled = d < least;
    });
    draw();
  };
  const shows = (d: number) => {
    const x = dateOf(d);
    from = dayOf(new Date(x.getFullYear(), x.getMonth(), 1));
  };
  const under = (e: PointerEvent) => {
    const x = document.elementFromPoint(e.clientX, e.clientY)?.closest<HTMLElement>('.month-day');
    return x && grid.contains(x) && !(x as HTMLButtonElement).disabled ? +x.dataset.day! : null;
  };
  grid.addEventListener('pointerdown', (e) => {
    const start = under(e);
    if (start === null || e.button) return;
    e.preventDefault();
    a = b = start;
    draw();
    const move = (p: PointerEvent) => {
      const d = under(p);
      if (d === null || (!many() && d === a)) return;
      many() ? ([a, b] = d < start ? [d, start] : [start, d]) : (a = b = d);
      draw();
    };
    const up = () => {
      for (const f of deaf) f();
      put({ day: a, until: b });
      grid.querySelector<HTMLElement>('.month-day.on')?.focus({ preventScroll: true });
    };
    const deaf = [hears('pointermove', move), hears('pointerup', up), hears('pointercancel', up)];
  });
  // The pointer has said it already. A press with the keys is only a click.
  grid.addEventListener('click', (e) => {
    const d = (e.target as Element).closest<HTMLElement>('.month-day')?.dataset.day;
    if (e.detail === 0 && d !== undefined) (a = b = +d), draw(), put({ day: a, until: b });
  });
  grid.addEventListener('keydown', (e) => {
    const by = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -7, ArrowDown: 7 }[e.key];
    if (!by) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.shiftKey && many()) b = Math.max(a, b + by);
    else (a = Math.max(least, a + by)), (b = a);
    if (b < from || dateOf(b).getMonth() !== dateOf(from).getMonth()) shows(b);
    fill();
    put({ day: a, until: b });
    grid.querySelector<HTMLElement>('.month-day.on')?.focus({ preventScroll: true });
  });
  shows(a);
  fill();
  return {
    el,
    /** It is somewhere else by now. */
    again(s: Span) {
      if (s.day === a && s.until === b) return;
      ({ day: a, until: b } = s);
      if (dateOf(a).getMonth() !== dateOf(from).getMonth()) shows(a);
      fill();
    },
  };
}
