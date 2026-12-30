// The piece of a day that an invitation is about. On a desk the calendar stands beside the letter. A phone has no room for
// both, so the letter brings along the hours it needs, with whatever else is in them, and one answers right there.
import * as app from '../app';
import { h } from '../kit/dom';
import { faces } from '../kit/face';
import { oclock, onDay, span, t, type Letter } from '../world';
import { colourOf, lay, mine as own_, type Note } from '../time/book';

const { page, time } = app;
const HOUR = 54;
let el: HTMLElement | null = null;
let of: Letter | null = null;
let was = '';
let had = new Map<string, HTMLElement>();
let from = 0;
let to = 0;
/** The hours around it. */
export function piece(l: Letter, open: () => void): HTMLElement | null {
  const v = l.asks!;
  // A whole day has no hours to show.
  if (v.allDay || v.gone) return (of = el = null);
  of = l;
  was = '';
  had = new Map();
  from = Math.floor((v.from - 20) / 60) * 60;
  // Whatever goes on beyond midnight ends there for this day.
  to = Math.min(1440, Math.max(from + 180, Math.ceil((v.to + 20) / 60) * 60));
  from = Math.min(from, to - 180);
  const lines = [];
  for (let m = from; m <= to; m += 60) lines.push(h('i.hour', { style: { top: `${((m - from) / 60) * HOUR}px` } }, m < to ? h('span', null, oclock(m / 60)) : null));
  el = h('button.piece', { type: 'button', 'aria-label': t('look.piece.open', { when: onDay(v.day) }), style: { height: `${((to - from) / 60) * HOUR + 1}px` }, onclick: open }, lines, h('span.in-piece'));
  draw();
  return el;
}
/** What it is about, where it lies in there. */
export const mine = () => (of && el?.isConnected ? had.get('mine') ?? null : null);
/** It is the same calendar: what happens there is seen here, too. */
export function draw() {
  if (!of || !el) return;
  const v = of.asks;
  if (!v) return;
  const said = page.answers.get(of.id) ?? -1;
  const real = time.book.of(v.uid, v.day);
  // Where somebody would rather have it, it isn't yet.
  const moves = !!v.counter && !!real && (real.from !== v.from || real.to !== v.to);
  const own: Note = real && !real.ghost && !moves ? real : { ...v, ghost: true };
  const rest = time.book.day(v.day).all.filter((e) => !e.allDay && !e.ghost && !e.rest && !e.task && !e.offer && e !== own && (e !== real || moves) && !e.no && e.to > from && e.from < to);
  const all = said === 2 ? rest : [...rest, own].sort((a, b) => a.from - b.from || b.to - a.to);
  const id = `${of.id} ${said} ${all.map((e) => `${e.id}${e.from}${e.to}${e.maybe}${e.ghost}${e.open}`).join()}`;
  if (id === was) return;
  was = id;
  const now = new Map<string, HTMLElement>();
  const box = el.querySelector('.in-piece')!;
  for (const { ev, lane, many } of lay(all)) {
    const key = ev === own ? 'mine' : ev.id;
    const y = ((Math.max(ev.from, from) - from) / 60) * HOUR;
    const high = ((Math.min(ev.to, to) - Math.max(ev.from, from)) / 60) * HOUR;
    let e = had.get(key);
    const fresh = !e;
    if (!e) box.append((e = h('span', null, h('b', null, ev.title), h('small', null, span(ev.from, ev.to)), faces(ev.who, 18, 3))));
    const mine_ = own_(ev);
    const colour = colourOf(ev);
    e.className = `ev${mine_ && !colour ? ' own' : ''}${ev.ghost ? ' ghost' : ''}${ev.open && !ev.ghost ? ' asked' : ''}${ev.maybe && !ev.ghost ? ' maybe' : ''}${key === 'mine' ? ' mine' : ''}`;
    e.dataset.size = high < 27 ? 'tiny' : high < 43 ? 'low' : high < 66 ? 'large close' : 'large';
    e.style.cssText = `top:${y + 1}px;height:${Math.max(19, high - 2)}px;left:${(lane / many) * 100}%;width:calc(${100 / many}% - 3px);--c:${colour || '#999'};--many:${Math.min(3, ev.who.length)}`;
    if (fresh && was && key === 'mine' && said >= 0) e.animate([{ opacity: 0, transform: 'scale(.9)' }, { opacity: 1, transform: 'none' }], { duration: 240, easing: 'cubic-bezier(.2,1.3,.4,1)' });
    now.set(key, e);
  }
  for (const [key, e] of had) if (!now.has(key)) e.animate([{ opacity: 1, transform: 'none' }, { opacity: 0, transform: 'scale(.9)' }], { duration: 170, easing: 'ease-in', fill: 'forwards' }).onfinish = () => e.remove();
  had = now;
}
