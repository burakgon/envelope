// Envelope as an app of its own on a phone. Where the browser can do that, it asks by itself. On an iPhone one does it by
// hand, and this says how.
import { install } from '../lib/utils/install.svelte';
import * as app from './app';
import { Card } from './kit/card';
import { h, type Own } from './kit/dom';
import { I } from './kit/icons';
import { t } from './world';

/** The two steps, wherever they were asked for. */
export function explains() {
  const step = (icon: Own, words: string) => h('li', null, h('i', { html: icon }), h('span', null, words));
  const card = new Card(app.app.querySelector<HTMLElement>('.knob.left') ?? app.head, h('div.note.question.installs', { 'aria-label': t('phone.install') },
    h('b.asks-what', null, t('phone.install')),
    h('p', null, t('phone.installWhy')),
    h('ol', null, step(I.share, t('phone.installShare')), step(I.adds, t('phone.installAdd')))), { w: 330, way: ['up'], align: 'start' });
  card.onshut = () => (install.explaining = false);
}
/** One can have it, and hasn't yet. */
export const offered = () => app.at.phone && install.possible;
export const begins = () => install.start();
