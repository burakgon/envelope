// A finger on a large screen: on a tablet, or on a laptop one can touch. Everything stands there as it does for a mouse.
// So this only says what a mouse does in another way: it pushes the list and the calendar, pulls at a letter, and whoever
// lies still for a moment gets the menu.
import * as app from './app';
import { thumb } from './kit/dom';
import { pull } from './mail/later';
import * as pick from './mail/pick';
import { safe, onkeys } from './phone/safe';
import { Glide, asks, rubber, tick, wide } from './phone/touch';
import { hand } from './time/hand';
import { pushed } from './time/thumb';

const { at, list, page, time } = app;

const letters = new Glide({
  get: () => list.sy.x,
  set: (y, over) => (list.sy.jump(y + (over ? rubber(over, 300) : 0)), app.wake()),
  max: () => list.max,
  to: () => list.sy.to,
});
wide.push({
  on: '.list',
  down: (f) => letters.hold() && !f.el.closest('.tools'),
  pull: (f, way) => {
    const r = list.find(f.y);
    // One of several that were picked takes the others along.
    if (way === 'x') return r?.letter && (!pick.picked().length || pick.picked().includes(r)) ? pull.grip(r) : null;
    if (r?.letter && f.el.closest('.face') && pick.picked().length) return pick.paint(r);
    return letters.grip();
  },
  hold: (f) => {
    const r = list.find(f.y);
    if (!r || f.el.closest('.finder, input')) return null;
    return r.letter && f.el.closest('.face') ? pick.paint(r) : asks(f);
  },
});
wide.push({
  on: '.cal .field, .cal .long, .cal .days',
  ...pushed(),
  pinch: () => {
    let last = 1;
    return { move: (by) => (time.pinch(-Math.log2(by / last) * 190), (last = by)), end: () => {} };
  },
});
wide.push({
  on: '.page',
  pinch: () => {
    if (app.other || !page.letter) return null;
    let last = 1;
    return { move: (by) => { const s = Math.log2(by / last); if (Math.abs(s) > 0.32) (last = by), page.squeeze.by(s > 0 ? -1 : 1), tick(); }, end: () => {} };
  },
});
// Everything else that answers to the other button of a mouse. In a text one takes hold of words that way.
wide.push({ on: (el) => !el.closest('.list, .cal :is(.field, .long), .text, .selectable, input, textarea, [contenteditable], .card'), hold: (f) => asks(f) });

// With a mouse all of this is done by pressing. A finger has only pressed once it has let go.
list.el.addEventListener('click', (e) => {
  if (at.phone || !thumb(e)) return;
  const r = list.find(e.clientY);
  if (!r?.letter || !((e.target as Element).closest('.face') || pick.picked().length)) return;
  e.stopImmediatePropagation();
  pick.tap(r);
}, true);
for (const el of [time.field, time.long]) el.addEventListener('click', (e) => !at.phone && thumb(e) && !(e.target as Element).closest('input, .crease') && hand.press(e.target as Element, e.clientX, e.clientY));

// The keyboard of a tablet lies on top of the window. What stands in it moves up.
onkeys(() => !at.phone && at.H !== innerHeight - Math.round(safe.keys.to) && app.size());
