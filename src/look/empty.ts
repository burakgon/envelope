// What there is when there is nothing. The two of the house are there, and what they do says where one is. In the inbox
// it is the last letter itself: it flies through the dark, is caught, and what light there is comes from there.
import * as app from './app';
import { h } from './kit/dom';
import { after, calm, run } from './kit/clock';
import { hear, hears } from './kit/ears';
import { Alive, load, scenes, type SceneName } from './kit/alive';
import type { MessageKey } from '../lib/i18n';
import { formatCount } from '../lib/i18n';
import { health } from '../lib/stores/accountHealth.svelte';
import { mail } from '../lib/stores/mail.svelte';
import { net } from './net';
import { account, accounts, t } from './world';
import * as boxes from './mail/boxes';
import { finder } from './mail/find';
import { clear } from './mail/sieve';

const { empty, side, time } = app;
const WHAT: Record<string, [SceneName, MessageKey, MessageKey | '']> = {
  inbox: ['caught', 'look.none.inbox', 'look.none.inboxText'],
  later: ['wait', 'look.none.later', 'look.none.laterText'],
  starred: ['stars', 'look.none.starred', 'look.none.starredText'],
  spam: ['nobody', 'look.none.spam', ''],
  todo: ['lamp', 'look.none.todo', 'look.none.todoText'],
  people: ['nobody', 'look.none.people', 'look.none.peopleText'],
  find: ['nowhere', 'look.none.find', ''],
  else: ['nowhere', 'look.none.else', ''],
};
/** With a finger one gets there another way. */
const HAND: Record<string, MessageKey> = { later: 'look.none.laterHand', starred: 'look.none.starredHand' };
// They are there before anybody needs them.
setTimeout(() => (['caught', 'dayoff', 'wait', 'stars', 'lamp', 'nowhere', 'nobody'] as const).forEach((x) => void load(scenes[x].file)), 1200);
/** Why there is nothing, where it isn't that one is through with everything. */
interface Why { name: SceneName; title: string; text: string; /** How much is here. */ part?: [number, number]; does?: [string, () => void] }
function why(): Why | null {
  if (!accounts.length) return { name: 'pushing', title: t('onboarding.addAccountTitle'), text: t('look.join.text'), does: [t('sidebar.addAccount'), () => side.lens.onadd()] };
  const those = (app.lens ? [account(app.lens)] : accounts).map((a) => a.real);
  // Its first letters are on their way.
  const comes = app.isMail(app.box()) ? boxes.coming(app.kind(app.box() as app.Mails)) : [];
  if (comes.length) {
    let [here, all] = [0, 0];
    for (const { sync } of comes) if (sync.state === 'syncing' && sync.total) (here += Math.min(sync.fetched ?? 0, sync.total)), (all += sync.total);
    return { name: 'wait', title: t('coming.title'), text: all ? t('coming.amount', { done: formatCount(here), total: formatCount(all) }) : t('coming.goesOn'), part: [here, all] };
  }
  const stuck = those.find((a) => health.problem(a) && !mail.hasMail(a.id));
  if (stuck) return { name: 'nobody', title: t('coming.waitingTitle'), text: health.text(stuck), does: health.problem(stuck) === 'signIn' ? [t('accountAlert.signInButton'), () => void health.signIn(stuck)] : [t('look.lens.manage'), () => side.lens.onmanage()] };
  const hides = app.box() === 'archive' && those.find((a) => health.hidesArchive(a));
  return hides ? { name: 'nowhere', title: t('look.none.else'), text: t('coming.hidden', { name: hides.label ?? hides.email }) } : null;
}
/** It was never looked at on this device, and right now nobody can be asked for it. */
const missing = (b: app.Mails): Why | null => (!net.on && boxes.here(app.kind(b)).away ? { name: 'nowhere', title: t('cloud.notHere.title'), text: t('cloud.notHere.text') } : null);
let now: { name: SceneName; art: Alive } | null = null;
let shown = '';
let last = 0;

function end() {
  now?.art.end();
  now = null;
  empty.replaceChildren();
}
/** How much of it is here, while the rest is still on its way. */
function tells({ text, part }: Why) {
  const p = empty.querySelector('p');
  if (p && p.textContent !== text) p.textContent = text;
  if (!part) return;
  const line = empty.querySelector<HTMLElement>('.far') ?? empty.querySelector('.nothing')!.appendChild(h('div.far', { role: 'progressbar', 'aria-label': t('coming.title') }, h('i')));
  line.classList.toggle('unknown', !part[1]);
  line.style.setProperty('--k', String(part[1] ? part[0] / part[1] : 0));
}
/** The last one out switches off the light. One finds it when one tries. */
function lit(art: Alive) {
  const cord = h('i', { 'aria-hidden': 'true', onclick: () => art.switches() });
  hear(cord, 'pointerdown', () => {
    art.draws(true);
    const up = (): void => (off.forEach((f) => f()), art.draws(false));
    const off = (['pointerup', 'pointercancel'] as const).map((kind) => hears(kind, up));
  });
  return h('div.lit', null, art.el, cord);
}
/** The two of the house, and what they say. */
function says(name: SceneName, title: string, text: string, does?: [string, () => void]) {
  if (now?.name !== name) {
    end();
    now = { name, art: new Alive(scenes[name]) };
  }
  const { art } = now;
  empty.replaceChildren(h('div.nothing', null, name === 'lamp' && art.lives ? lit(art) : art.el, h('b', null, title), text ? h('p', null, text) : null, does ? h('button.soft', { type: 'button', onclick: does[1] }, does[0]) : null));
  empty.classList.add('on');
  if (name !== 'caught') calm() ? art.dawn.jump(1) : (art.dawn.jump(0.15), art.dawn.go(1, [4.4, 1]));
  return art;
}
app.onEmpty((n) => {
  const lies = app.box();
  // What machines write lies there too, but it doesn't wait for anybody.
  const none = app.wheres.get(lies)?.bare ? app.wheres.get(lies)!.bare!() : lies === 'find' ? app.nowhere() : !app.wheres.has(lies) && (!n || boxes.here(app.kind(lies as app.Mails)).comes);
  // It may be only that what one has asked for isn't here.
  const sifted = none && app.isMail(lies) && boxes.sifts() > 0;
  const its = none && (app.isMail(lies) || lies === 'find') ? (missing(lies as app.Mails) ?? (sifted || lies === 'find' ? null : why())) : null;
  // What one adds something with, or what else one could do, stays where it is.
  if (none) empty.classList.toggle('below', app.wheres.has(lies) || (lies === 'find' && app.list.rows.some((r) => !r.gone)));
  const helps = none && !its && lies === 'find' && finder.helps;
  const id = none ? `${lies} ${lies === 'folder' ? boxes.shelf.key : ''} ${app.lens} ${sifted} ${helps} ${its?.title ?? ''}` : '';
  if (id === shown) return void (its?.part && tells(its));
  shown = id;
  if (!none) {
    empty.classList.remove('on');
    const was = now;
    after(calm() ? 0 : 240, () => now === was && !shown && end());
    return;
  }
  const kind = lies === 'folder' && boxes.shelf.key === 'spam' ? 'spam' : lies;
  if (its) return void (says(its.name, its.title, its.text, its.does), tells(its));
  const [name, title, words] = sifted ? (boxes.sifts() === 1 && boxes.sieve.unread ? (['caught', 'look.none.unread', ''] as const) : (['nowhere', 'look.none.sifted', ''] as const)) : WHAT[kind] ?? WHAT.else;
  const more = (app.at.phone && HAND[kind]) || words;
  const art = says(name, app.lens && lies === 'inbox' ? t('look.none.inboxOf', { name: account(app.lens).name }) : t(title), more ? t(more) : '', sifted ? [t('look.sieve.all'), clear] : helps ? [t('look.find.helper'), () => (empty.querySelector('button')!.classList.add('busy'), void finder.help())] : undefined);
  if (name !== 'caught') return;
  if (calm()) return void art.dawn.jump(1);
  // The letter comes in from the left, and only when it is caught there is light.
  art.dawn.jump(0);
  art.trail = 0;
  const to = scenes.caught.trail![0];
  const wait = performance.now() - last < 400 ? 0.12 : 0.05;
  let at = -wait;
  run((dt) => {
    if (now?.art !== art) return false;
    at += dt;
    const k = Math.max(0, Math.min(1, at / 0.36));
    art.trail = Math.max(0.0001, to * (1 - (1 - k) ** 2.2));
    if (k < 1) return true;
    art.dawn.go(1, [3.4, 1]);
    art.gust();
    side.gulp('inbox');
    return false;
  });
});

// A day with nothing in it: the two walk off with it. One finds it when one comes by.
const free = h('div.dayoff');
time.field.prepend(free);
let off: Alive | null = null;
let was = NaN;
app.also.push(() => {
  const day = time.wideNow || time.month || !app.mail() ? NaN : time.day;
  if (day === was) return;
  was = day;
  const some = Number.isNaN(day) || time.book.day(day).all.some((e) => !e.allDay || e.ghost);
  free.classList.toggle('on', !some);
  if (some) return void after(300, () => free.classList.contains('on') || (off?.end(), (off = null), free.replaceChildren()));
  if (off) return;
  off = new Alive(scenes.dayoff);
  free.replaceChildren(off.el);
  off.dawn.jump(calm() ? 1 : 0.1).go(1, [3.6, 1]);
});
