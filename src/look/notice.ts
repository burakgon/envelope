// A letter comes while one is at something else. A drop runs out of the place it fell into, says who it is, and goes back
// in. Whoever doesn't need it puts it away right there.
import { ui } from '../lib/stores/ui.svelte';
import * as app from './app';
import { h, type Own } from './kit/dom';
import { hear } from './kit/ears';
import { after, calm } from './kit/clock';
import { Card, widest } from './kit/card';
import { face } from './kit/face';
import { I } from './kit/icons';
import * as boxes from './mail/boxes';
import { letter } from './time/note';
import { people, t, type Letter } from './world';

const { list, side } = app;
let last: Card | null = null;
const rowOf = (l: Letter) => list.rows.find((r) => r.letter === l && !r.gone) ?? null;
/** One sees it come only where it lands. */
const seen = (l: Letter) => app.box() === 'inbox' && app.at.place !== 'calendar' && !(app.at.phone && app.open.to) && list.sy.x < 60 && !!rowOf(l);

app.came((l) => {
  // To whoever is somewhere else the computer itself says so.
  if (!ui.settings.notifications || !document.hasFocus()) return;
  // By then it lies in the list, if that is where one is.
  after(calm() ? 500 : 760, () => {
    if (!l.unread || l.box !== 'inbox' || (app.open.to && !app.other && app.page.letter === l)) return;
    const row = seen(l) ? rowOf(l) : null;
    // In the list one can read who it is. Beside an open letter there are only faces.
    if (row && !app.open.to) return;
    show(l, row ? row.face! : app.at.phone ? side.icon('inbox').closest<HTMLElement>('.knob')! : side.ways.get('inbox')!);
  });
});

/** It goes into the archive from here, also where its list isn't. */
function away(l: Letter) {
  const r = rowOf(l);
  if (r) return app.archive(r, 'archive');
  const { back } = boxes.move(l, 'archive');
  side.gulp('archive');
  app.count();
  app.did('archive', (n) => t('look.done.archive', { count: n }), () => (back(), app.renewed()));
}
function read(l: Letter) {
  const r = rowOf(l);
  r ? r.read() : boxes.readThese([l]);
  app.count();
}

function show(l: Letter, from: HTMLElement) {
  last?.shut();
  // Beside the list its own face is already there.
  const beside = from.classList.contains('face');
  const act = (icon: Own, name: string, f: () => void) => h('button.icon', { type: 'button', title: name, 'aria-label': name, html: icon, onclick: () => (card.shut(), f()) });
  const el = h(`div.comes-in${beside ? '.beside' : ''}`, { role: 'status' },
    h('button.who-is', { type: 'button', onclick: () => (card.shut(), void letter(l)) }, beside ? null : face(l.who, 32), h('span', null, h('b', null, people[l.who].name), h('small', null, h('em', null, l.subject), ' ', l.first))),
    act(I.box, t('threadList.archive'), () => away(l)), act(I.tick, t('message.markRead'), () => read(l)));
  const card = (last = new Card(from, el, { w: app.at.phone ? Math.min(widest() - 4, 400) : beside ? 312 : 348, way: app.at.phone ? ['up'] : ['right', 'left'], r: app.at.phone ? 27 : beside ? 20 : 12, pad: beside ? 5 : 0, quiet: true }));
  // It goes by itself, but not while somebody is looking at it.
  let on = false;
  let end = after(6500, () => card.shut());
  hear(el, 'pointerenter', () => ((on = true), end()));
  hear(el, 'pointerleave', () => ((on = false), (end = after(1400, () => on || card.shut()))));
  card.onshut = () => (end(), last === card && (last = null));
}
/** Wherever one goes, it doesn't stay behind. */
app.onplaces.push(() => last?.shut());
app.small.hush = () => last?.shut();
