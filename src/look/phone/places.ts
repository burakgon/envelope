// Everywhere one can go, and through whose eyes. It comes up out of the drop that says where one is, and every place and
// every account has its name.
import * as app from '../app';
import { h, type Own } from '../kit/dom';
import { I } from '../kit/icons';
import { badge } from '../kit/lens';
import { face } from '../kit/face';
import { menu, widest, type Item } from '../kit/card';
import { api } from '../../lib/api';
import { type MessageKey } from '../../lib/i18n';
import { updates } from '../../lib/stores/updates.svelte';
import { accounts, t, you, type Id } from '../world';
import * as boxes from '../mail/boxes';
import type { Place } from '../side';
import { onme } from '../me';
import { outward, plan } from './plan';

const { side } = app;
type Way = [Place, MessageKey, Own];
const MAIL: Way[] = [['inbox', 'mailbox.inbox', I.inbox], ['later', 'look.later', I.clock], ['starred', 'mailbox.starred', I.stars], ['sent', 'mailbox.sent', I.sent], ['archive', 'mailbox.archive', I.box], ['folder', 'sidebar.folders', I.folder]];
const MORE: Way[] = [['todo', 'look.todo', I.todo], ['people', 'search.people', I.humans]];
/** A newer version of the app that this one could be: where a computer has it at the bottom of the side. */
function newer(): Item[] {
  const it = api.platform === 'phone' ? updates.available : null;
  if (!it?.installs) return [];
  return [{ label: `Envelope ${it.version}`, icon: it.installed ? I.again : I.fetch, hint: updates.label(it), line: true, does: () => updates.shows(it) }];
}
export function places(from: HTMLElement) {
  const line = ([p, name, icon]: Way): Item => {
    const n = side.counts.get(p)?.textContent ?? '';
    return { label: p === 'folder' && app.box() === 'folder' ? boxes.shelf.name : t(name), icon, hint: n, on: app.box() === p, does: () => (p === 'folder' ? app.onfolder(from) : app.go(p)) };
  };
  const all: (Id | null)[] = accounts.length > 1 ? [null, ...accounts.map((a) => a.id)] : [];
  const who = all.map((id) => {
    const a = accounts.find((x) => x.id === id) ?? null;
    const n = boxes.waiting(id);
    return h(`button.whose-one${app.lens === id ? '.on' : ''}`, { type: 'button', 'data-slide': '', onclick: () => (card.shut(), app.through(id)) }, h('span.badge-in', null, badge(a), n ? h('small', null, n) : null), h('span', null, a?.name ?? t('threadList.tabAll')));
  });
  const above = who.length ? h('div.whose-row', null, who) : undefined;
  // Where it is low they stand side by side, or one wouldn't see all of them.
  const low = !plan.halves || plan.stands;
  const card = menu(from, [...MAIL.map(line), ...MORE.map(line).map((x, i) => (i || low ? x : { ...x, line: true })), ...newer(), { label: you.name, body: h('span.me-line', null, face('you', 28), h('span', null, you.name), h('i', { html: I.gear })), line: true, does: () => onme(from) }], { kind: `.places-menu${low ? '.in-two' : ''}`, w: Math.min(low ? 420 : 312, widest() - 4), way: outward(), align: 'start', above, r: 27, pairs: low ? MAIL.length + MORE.length : 0 });
  [...card.content.querySelectorAll('.item')].forEach((el, i) => el.classList.toggle('here', [...MAIL, ...MORE][i]?.[0] === app.box()));
  return card;
}
