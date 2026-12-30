// What a finger can do in here. It lies on top of the mail until one has looked at it or puts it away, and after that it is
// one of the pages of the settings.
import * as app from '../app';
import { after, calm } from '../kit/clock';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { Sheet } from '../kit/sheet';
import { Row } from '../mail/list';
import { accounts, t } from '../world';
import { ways } from './ways';

const KEY = 'envelope.look.ways';
const knows = () => {
  try {
    return !!localStorage.getItem(KEY);
  } catch {
    return true;
  }
};
/** What the page says, wherever it is. */
export const around = () => [h('h1', null, t('look.ways')), h('p.lead', null, t('look.ways.lead')), ways(), h('p.lead', null, t('look.ways.dates'))];

const sheet = new Sheet('outside', app.pane);
sheet.onclose = () => app.shut();
let row: Row | null = null;
/** One has seen it. */
export function away() {
  if (!row) return;
  const i = app.guests.indexOf(row);
  row = null;
  try {
    localStorage.setItem(KEY, '1');
  } catch { /* it comes once more then */ }
  if (i >= 0) app.guests.splice(i, 1);
}
/** `on`: this is a phone now. */
export function greets(on: boolean) {
  if (!on) {
    const i = row ? app.guests.indexOf(row) : -1;
    if (i >= 0) app.guests.splice(i, 1);
    row = null;
    return;
  }
  if (row || knows() || !accounts.length) return;
  row = new Row('outside', 'outside ways', undefined, '', [], undefined, undefined, {
    face: h('span.face.what', { style: { '--s': '32px' }, html: I.hand }), who: t('look.ways'), sub: t('look.ways.sub'), only: 'inbox',
    opens: (r, way) => {
      sheet.fill(around(), [], app.open.to ? way : 0);
      app.lay({ el: sheet.el, of: () => null, place: sheet.place, shut: () => {
        app.fold();
        after(calm() ? 0 : 300, () => (away(), app.isMail(app.box()) && app.again()));
      } }, r);
    },
    leaves: away,
  });
  app.guests.push(row);
}
