// What there is when there is nothing. The two of the house are there, and what they do says where one is. In the inbox
// it is the last letter itself: it flies through the dark, is caught, and what light there is comes from there.
import * as app from './app';
import { h } from './kit/dom';
import { after, calm, run } from './kit/clock';
import { hear, hears } from './kit/ears';
import { fly, middle } from './kit/fly';
import { Alive, parts, scenes, type SceneName } from './kit/alive';
import type { MessageKey } from '../lib/i18n';
import { formatCount } from '../lib/i18n';
import { health } from '../lib/stores/accountHealth.svelte';
import { mail } from '../lib/stores/mail.svelte';
import { net } from './net';
import { account, accounts, t } from './world';
import * as boxes from './mail/boxes';
import { finder } from './mail/find';
import { clear } from './mail/sieve';
import { tick } from './phone/touch';
import { TICK } from './time/time';

const { empty, side, time } = app;
const WHAT: Record<string, [SceneName, MessageKey, MessageKey | '']> = {
  inbox: ['caught', 'look.none.inbox', 'look.none.inboxText'],
  later: ['wait', 'look.none.later', 'look.none.laterText'],
  starred: ['stars', 'look.none.starred', 'look.none.starredText'],
  spam: ['nobody', 'look.none.spam', ''],
  drafts: ['nowhere', 'look.none.drafts', 'look.none.draftsText'],
  trash: ['nowhere', 'look.none.trash', ''],
  todo: ['done', 'look.none.todo', 'look.none.todoText'],
  people: ['nobody', 'look.none.people', 'look.none.peopleText'],
  find: ['nowhere', 'look.none.find', ''],
  else: ['nowhere', 'look.none.else', ''],
};
/** With a finger one gets there another way. */
const HAND: Record<string, MessageKey> = { later: 'look.none.laterHand', starred: 'look.none.starredHand' };
// They are there before anybody needs them.
setTimeout(() => (['caught', 'dayoff', 'wait', 'stars', 'done', 'nowhere', 'nobody'] as const).forEach((x) => void parts(scenes[x])), 1200);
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
interface Shown { name: SceneName; art: Alive }
let now: Shown | null = null;
let shown = '';
let last = 0;

function end() {
  flight?.();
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
/** What is done is ticked off, and why not the Moon. One takes that back as everywhere: one presses it. */
function moon(art: Alive) {
  const [x, y, r] = art.scene.round!;
  const box = h('i', { 'aria-hidden': 'true', style: { left: `${(x - r) * 100}%`, top: `${y * 100}%`, width: `${r * 200}%` }, onclick: () => (tick(), art.ticks()) });
  hear(box, 'pointerdown', () => {
    art.presses(true);
    const up = (): void => (off.forEach((f) => f()), art.presses(false));
    const off = (['pointerup', 'pointercancel'] as const).map((kind) => hears(kind, up));
  });
  return h('div.moon', null, art.el, box);
}
/** The last round box one has ticked off is as round and as white as the Moon. So it goes up there, and that is what it is from then on. */
function rises(art: Alive, there: () => void): boolean {
  const box = calm() || !art.lives ? null : app.list.rows.find((r) => r.gone && r.here && r.el.matches('.task.done'))?.el.querySelector<SVGElement>('.tick svg');
  const moon = empty.querySelector('.moon i');
  if (!box || !moon) return false;
  // Of the picture of the box its disc is only a part.
  const size = (moon.getBoundingClientRect().width * 18) / 15.5;
  const el = h('i.rises', { style: { '--s': `${size}px` }, html: TICK });
  let goal = middle(moon);
  flight?.();
  flight = fly(el, middle(box, box.getBoundingClientRect().width / size), () => (moon.isConnected ? (goal = middle(moon)) : goal), {
    feel: [10.5, 0.76], bend: 60, long: 0.4, keep: true,
    land: () => {
      // Exactly there, and a little smaller: it is heavier than it looks, and the Moon gives.
      el.style.transform = `translate3d(${goal.x}px,${goal.y}px,0) scale(.97)`;
      el.classList.add('lands');
      art.presses(true);
      after(60, () => art.presses(false));
      art.dawn.jump(0.3).go(1, [4.2, 1]);
      there();
      after(400, () => el.remove());
    },
  });
  box.style.visibility = 'hidden';
  after(700, () => (box.style.visibility = ''));
  return true;
}
let flight: (() => void) | null = null;
/** With the last box ticked off one knows what comes next. That is made as long as nothing moves, so that nothing stumbles once it does. */
let next: Shown | null = null;
function soon() {
  const all = app.box() === 'todo' ? app.list.rows.filter((r) => r.kind === 'task' && !r.gone) : [];
  if (next || !all.length || !all.every((r) => (r.item as { done?: boolean }).done)) return;
  const it: Shown = (next = { name: 'done', art: new Alive(scenes.done) });
  after(1500, () => next === it && (it.art.end(), (next = null)));
}
/** The two of the house, and what they say. */
function says(name: SceneName, title: string, text: string, does?: [string, () => void]) {
  if (now?.name !== name) {
    end();
    if (next?.name === name) (now = next), (next = null);
    else now = { name, art: new Alive(scenes[name]) };
  }
  const { art } = now;
  empty.replaceChildren(h('div.nothing', null, art.scene.round && art.lives ? moon(art) : art.el, h('b', null, title), text ? h('p', null, text) : null, does ? h('button.soft', { type: 'button', onclick: does[1] }, does[0]) : null));
  empty.classList.add('on');
  if (name !== 'caught') calm() ? art.dawn.jump(1) : (art.dawn.jump(0.15), art.dawn.go(1, [4.4, 1]));
  if (!art.scene.mark) return art;
  // It rises, and there it is ticked off.
  art.clean();
  const ticks = () => void (now?.art === art && art.ticks(true));
  rises(art, ticks) ? art.dawn.jump(0) : after(calm() ? 0 : 480, ticks);
  return art;
}
app.onEmpty((n) => {
  const lies = app.box();
  // What machines write lies there too, but it doesn't wait for anybody.
  const none = app.wheres.get(lies)?.bare ? app.wheres.get(lies)!.bare!() : lies === 'find' ? app.nowhere() : !app.wheres.has(lies) && (!n || boxes.here(app.kind(lies as app.Mails)).comes);
  if (!none && lies === 'todo' && !calm()) after(330, soon);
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
    flight?.();
    empty.classList.remove('on');
    const was = now;
    after(calm() ? 0 : 240, () => now === was && !shown && end());
    return;
  }
  if (its) return void (says(its.name, its.title, its.text, its.does), tells(its));
  const [name, title, words] = sifted ? (boxes.sifts() === 1 && boxes.sieve.unread ? (['caught', 'look.none.unread', ''] as const) : (['nowhere', 'look.none.sifted', ''] as const)) : WHAT[lies] ?? WHAT.else;
  const more = (app.at.phone && HAND[lies]) || words;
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

// A day with nothing in it: the two walk off with it. One finds it when one comes by, and by night: on white paper the
// picture would be a black box in front of the hours.
const free = h('div.dayoff');
time.el.prepend(free);
/** How high the hours have to be for the two to have room among them. */
const TALL = 400;
let off: Alive | null = null;
let was: object | null = null;
app.also.push(() => {
  // The book has another day for each change of it.
  const hours = !time.wideNow && !time.month && !time.listed && app.mail() && time.view >= TALL;
  const day = hours && time.book.knows(time.day) ? time.book.day(time.day) : null;
  if (day === was) return;
  was = day;
  const some = !day || day.all.some((e) => !e.allDay || e.ghost);
  free.classList.toggle('on', !some);
  if (some) return void after(300, () => free.classList.contains('on') || (off?.end(), (off = null), free.replaceChildren()));
  if (off) return;
  off = new Alive(scenes.dayoff);
  free.replaceChildren(off.el);
  off.dawn.jump(calm() ? 1 : 0.1).go(1, [3.6, 1]);
});
