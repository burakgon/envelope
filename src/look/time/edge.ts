// The edge of the calendar. One can take hold of it: the further one pulls, the more days come out, one after the other,
// until at last the calendar has the whole window. Pushed to the side it is out of the way, and from there it comes back.
import * as app from '../app';
import { h } from '../kit/dom';
import { keep, set } from '../set';
import { t } from '../world';

const { at, time, wide } = app;
const el = h('div.edge', { role: 'separator', 'aria-orientation': 'vertical', title: t('look.cal.pull') }, h('i'));
app.app.append(el);
const full = () => at.W - at.side - app.EDGE;
let id = -1;
let from = 0;
let was = 0;
let moved = false;
el.addEventListener('pointerdown', (e) => {
  if (e.button) return;
  el.setPointerCapture(e.pointerId);
  [id, from, was, moved] = [e.pointerId, e.clientX, wide.x, false];
  document.documentElement.classList.add('widens');
  e.preventDefault();
});
el.addEventListener('pointermove', (e) => {
  if (e.pointerId !== id) return;
  if (!moved && Math.abs(e.clientX - from) < 3) return;
  moved = true;
  const w = was + from - e.clientX;
  const most = app.spare();
  // Beyond what the mail can spare it resists, and then it lets go and has everything.
  const snap = most + Math.min(170, (full() - most) * 0.5);
  if (at.place === 'calendar') {
    if (w > snap - 30) return void wide.go(full() - Math.max(0, full() - w) * 0.3, [40, 1]);
    app.go(app.box());
  } else if (w > snap) return app.go('calendar');
  const to = w > most ? most + (w - most) * 0.4 : Math.max(0, w);
  at.strip = to;
  wide.go(to, [64, 1]);
  const n = app.daysIn(Math.min(w, most));
  if (n !== time.n.to) time.wide(n, false);
  app.wake();
});
const up = (e: PointerEvent) => {
  if (e.pointerId !== id) return;
  id = -1;
  document.documentElement.classList.remove('widens');
  if (!moved) return;
  if (at.place === 'calendar') return void (wide.go(full(), [20, 0.9]), app.wake());
  const w = was + from - e.clientX;
  set.days = w < 150 ? -1 : app.daysIn(Math.min(w, app.spare()));
  keep();
  app.strip();
  app.wake();
};
el.addEventListener('pointerup', up);
el.addEventListener('pointercancel', up);
el.addEventListener('dblclick', () => time.ongrow());
time.ongrow = () => app.go(at.place === 'calendar' ? app.box() : 'calendar');
for (const x of [time.title, time.sub]) x.addEventListener('click', () => time.own || at.alone || time.ongrow());
app.also.push(() => {
  const x = wide.x < 5 ? at.W - 6 : at.place === 'calendar' && id < 0 ? at.W - app.EDGE - wide.x + 1 : at.W - app.EDGE * 1.5 - wide.x;
  el.style.transform = `translate3d(${(x - 8).toFixed(1)}px,0,0)`;
});
