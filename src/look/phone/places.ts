// Everywhere one can go, and through whose eyes. It comes up out of the first drop, and every place and every account has
// its name. The places stand in two rows, so that the thumb gets to all of them.
import * as app from '../app';
import { h, type Own } from '../kit/dom';
import { I } from '../kit/icons';
import { badge } from '../kit/lens';
import { menu, rooms, widest, type Item } from '../kit/card';
import { legible } from '../kit/legible';
import { win } from '../kit/win';
import { api } from '../../lib/api';
import { type MessageKey } from '../../lib/i18n';
import { updates } from '../../lib/stores/updates.svelte';
import { begins, offered } from '../install';
import { accounts, t, type Id } from '../world';
import * as boxes from '../mail/boxes';
import type { Place } from '../side';
import { outward, plan } from './plan';

const { side } = app;
type Way = [Place, MessageKey, Own];
const ALL: Way[] = [
  ['inbox', 'mailbox.inbox', I.inbox], ['later', 'look.later', I.clock], ['starred', 'mailbox.starred', I.stars], ['drafts', 'mailbox.drafts', I.drafts], ['sent', 'mailbox.sent', I.sent], ['archive', 'mailbox.archive', I.box],
  ['spam', 'mailbox.junk', I.junk], ['trash', 'mailbox.trash', I.bin], ['folder', 'sidebar.folders', I.folder], ['todo', 'look.todo', I.todo], ['people', 'search.people', I.humans], ['settings', 'settings.title', I.cog],
];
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
  // Held on its side or folded halfway a phone has more room beside each other than above.
  const [top, low] = rooms(from.getBoundingClientRect().top);
  // Beside the drops it keeps to the page there: what lies in a crease can't be read.
  const most = Math.min(widest(), plan.side && plan.pages > 1 ? plan.last.w - 4 : win.w);
  const flat = most > 520 && win.h - top - low < (ALL.length / 2) * 46 + (above ? 106 : 14);
  const card = menu(from, [...ALL.map(line), ...newer(), ...(offered() ? [{ label: t('phone.install'), icon: I.mobile, line: true, does: begins }] : [])], { kind: '.places-menu.in-two', w: Math.min(flat ? 600 : 434, most), exact: true, way: outward(), align: 'start', above, r: 27, pairs: ALL.length, across: flat ? 3 : 2 });
  [...card.content.querySelectorAll('.item')].forEach((el, i) => el.classList.toggle('here', ALL[i]?.[0] === app.box()));
  const pairs = card.content.querySelector<HTMLElement>('.pairs');
  if (pairs) legible([...pairs.querySelectorAll<HTMLElement>('.item > span')], pairs, 12.5);
  return card;
}
