// Which calendars one sees, and what stands beside the hours. Pointing at a calendar lets its appointments stand out,
// so that one knows what one is about to put away.
import { api } from '../../lib/api';
import { health } from '../../lib/stores/accountHealth.svelte';
import { errorMessage, toasts } from '../../lib/stores/toasts.svelte';
import { ui } from '../../lib/stores/ui.svelte';
import * as app from '../app';
import { zoneChoices, zoneCity, zoneName, type ZoneChoice } from '../../lib/utils/timezone';
import { h, type Own } from '../kit/dom';
import { I } from '../kit/icons';
import { sign } from '../kit/lens';
import { Card, menu, walk } from '../kit/card';
import { toggle } from '../kit/sheet';
import { keep, set } from '../set';
import { account, accounts, beside, t, type Account, type Id } from '../world';
import { BIRTHDAYS, calendars, tone, type Calendar, type Note } from './book';

const { time } = app;
/** Shows a calendar or puts it away. Every device of one's own knows it then. */
export function show(id: Id, on: boolean) {
  time.turn(id, on);
  says();
}
/** In a hand it says below the date which of them one sees, as the mail does with the accounts. */
export function says() {
  const on = calendars.filter((c) => !time.book.hidden.has(c.id));
  const text = !app.at.phone ? t('calendar.sidebar.calendars') : app.lens ? account(app.lens).name : on.length === calendars.length ? t('look.cal.all') : on.length === 1 ? on[0].name : on.length ? t('look.cal.some', { count: on.length, all: calendars.length }) : t('look.cal.none');
  time.which.querySelector('span')!.textContent = text;
  // One of them doesn't let us in any more: then not everything is there that should be.
  time.which.classList.toggle('misses', accounts.some((a) => health.lacks(a.real) === 'again'));
  again();
}
/** What one looks at is what there is: a calendar that comes in meanwhile takes its place in the open card. */
let again = () => {};
/** The colours a calendar can have. Whatever else shows it gets the full one, in here they are as quiet as all the others. */
const DYES = ['#6d6f78', '#4f7cff', '#2bb3a3', '#34a853', '#a3c23a', '#f4b400', '#f08a24', '#e8453c', '#e3508f', '#9b59d0'];
export const dye = (c: Calendar) => c.colour || 'rgb(var(--ink) / .34)';
/** What one can do with one of them: another colour, and if it comes from an address, look there again or leave it. */
export function tends(c: Calendar, from: HTMLElement, done: () => void = () => {}) {
  const real = c.real!;
  const says = (f: Promise<unknown>, words?: () => string) => f.then(() => (words && app.toast.say('cal', words, false, 2600), time.book.calendars()), (e) => toasts.error(errorMessage(e))).then(done);
  const it = menu(from, real.kind === 'subscription' ? [
    { label: t('calendar.sidebar.refreshNow'), icon: I.again, does: () => void says(api.calendar.refresh(real.id), () => t('calendar.sidebar.refreshed', { name: c.name })) },
    { label: t('calendar.sidebar.unsubscribe'), icon: I.stop, does: () => void leaves(c, done) },
  ] : [], {
    w: 236, align: 'end',
    above: h('div.hues.ten', { role: 'group', 'aria-label': t('calendar.sidebar.calendarColor') }, DYES.map((hex) => h(`button.hue${hex === real.color.toLowerCase() ? '.on' : ''}`, {
      type: 'button', style: { '--c': tone(hex) || 'rgb(var(--ink) / .34)' }, 'aria-label': hex, onclick: () => (it.shut(), void says(api.calendar.setColor(real.id, hex))),
    }))),
  });
}
/** It goes at once, and whoever didn't mean it has it back: it comes from the same address again. */
async function leaves(c: Calendar, done: () => void) {
  try {
    await api.calendar.unsubscribe(c.real!.id);
    await time.book.calendars();
    app.toast.say('cal', () => t('calendar.sidebar.unsubscribed', { name: c.name }), false, 2600);
  } catch (e) {
    toasts.error(errorMessage(e));
  }
  done();
}
const row = (icon: Node, name: string, on: boolean, change: (on: boolean) => void, mine?: (e: Note) => boolean) => {
  const knob = toggle(on, change, name);
  return h('div.item.onoff', { onclick: (e: Event) => !knob.contains(e.target as Node) && knob.click(), onpointerenter: () => time.among(mine ?? null), onpointerleave: () => time.among(null) }, icon, h('span', null, name), knob);
};
const look = (icon: Own) => h('i', { html: icon });
/** Whose calendar can't be read wants a sign-in for it. Whoever only wants the mail of it puts that away. */
const wants = (a: Account) => {
  const lack = health.lacks(a.real);
  return lack && (lack === 'again' || !ui.settings.mailOnlyAccounts.includes(a.real.id)) ? lack : null;
};
function connects(a: Account): HTMLElement {
  const el = h('div.item.connects', { title: health.lackText(a.real) },
    h('button.connect', { type: 'button', onclick: () => (card?.shut(), health.fill(a.real)) }, h('i', { html: wants(a) === 'again' ? I.lock : I.link }), h(`span${wants(a) === 'again' ? '.ails' : ''}`, null, t(wants(a) === 'again' ? 'settings.accounts.signInAgain' : 'look.cal.connect'))),
    wants(a) === 'again' ? null : h('button.icon', { type: 'button', title: t('toasts.dismiss'), 'aria-label': t('toasts.dismiss'), html: I.close, onclick: () => {
      ui.set('mailOnlyAccounts', [...ui.settings.mailOnlyAccounts.filter((id) => accounts.some((x) => x.real.id === id)), a.real.id]);
      const head = el.previousElementSibling;
      if (head?.classList.contains('item-head')) head.remove();
      el.remove();
      card?.fit();
    } }));
  return el;
}
/** The ones of an account stand together. If it has only one, that has the sign and the name of the account. */
function lines(): HTMLElement[] {
  const line = (c: Calendar, icon: Node, name = c.name) => row(icon, name, !time.book.hidden.has(c.id), (on) => show(c.id, on), (e) => e.cal === c.id);
  const dot = (c: Calendar) => h('i.cal-dot', { style: { '--c': dye(c) } });
  const out: HTMLElement[] = [];
  for (const a of accounts) {
    const some = calendars.filter((c) => c.to === a.id);
    if (wants(a)) out.push(h('div.item-head', null, sign(a.id, 14), h('b', null, a.name)), ...some.map((c) => line(c, dot(c))), connects(a));
    else if (some.length === 1) out.push(line(some[0], sign(a.id, 18), a.name));
    else if (some.length) out.push(h('div.item-head', null, sign(a.id, 14), h('b', null, a.name)), ...some.map((c) => line(c, dot(c))));
  }
  for (const c of calendars.filter((x) => !x.to || !accounts.some((a) => a.id === x.to))) out.push(line(c, c.id === BIRTHDAYS ? look(I.gift) : c.real?.kind === 'subscription' ? look(I.flag) : dot(c)));
  return out;
}
/** The hours of somewhere else. One types the name of a city. */
function clocks() {
  const input = h<HTMLInputElement>('input', { type: 'text', placeholder: t('look.cal.city'), 'aria-label': t('look.cal.city'), spellcheck: false, autocomplete: 'off' });
  const found = h('div.zones');
  const pick = (z: string) => {
    set.zone = z;
    input.value = '';
    fill();
    time.zoned();
  };
  const one = (z: ZoneChoice | null, on: boolean) => h(`button.zone${on ? '.on' : ''}`, { type: 'button', 'data-z': z?.id ?? '', title: z ? beside(z.name, z.offset) : null, onclick: () => pick(z?.id ?? '') }, z?.city ?? t('common.none'));
  function fill() {
    const words = input.value.trim().toLowerCase().split(/\s+/).filter(Boolean);
    const { zone } = set;
    if (!words.length) return found.replaceChildren(one(null, !zone), ...(zone ? [one({ id: zone, city: zoneCity(zone), name: zoneName(zone), offset: zoneName(zone, 'shortOffset'), minutes: 0, search: '' }, true)] : []));
    // The cities that begin with it come first.
    const some = zoneChoices().filter((z) => words.every((w) => z.search.includes(w)));
    const first = (z: ZoneChoice) => +!z.city.toLowerCase().startsWith(words[0]);
    found.replaceChildren(...some.sort((a, b) => first(a) - first(b)).slice(0, 6).map((z) => one(z, z.id === zone)));
    if (!some.length) found.append(h('small', null, t('look.cal.noCity')));
  }
  input.addEventListener('input', () => (fill(), card?.fit()));
  input.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter') return;
    e.preventDefault();
    found.querySelector<HTMLElement>('.zone')?.click();
  });
  fill();
  return h('div.clocks', null, h('label.city', null, h('i', { html: I.search }), input), found);
}
let card: Card | null = null;
time.onwhich = (from) => {
  if (card) return card.shut();
  const all = app.lens ? h('div.items', null, h('button.item', { type: 'button', onclick: () => (card?.shut(), app.through(null)) }, h('i', { html: I.pile }), h('span', null, t('settings.rules.allAccounts')))) : null;
  const some = h('div.items');
  const kinds = () => JSON.stringify([calendars.map((c) => [c.id, c.name, c.to, c.colour]), accounts.map((a) => [a.id, a.name, wants(a)])]);
  let was = '';
  const fill = () => {
    if (was === (was = kinds())) return;
    some.replaceChildren(...lines(), row(look(I.ringed), t('look.todo'), set.jobs, (on) => ((set.jobs = on), time.book.stale()), (e) => !!e.task));
    card?.fit();
  };
  fill();
  again = fill;
  const content = h('div.menu.which-one', null, all, all && h('div.item-line'),
    some,
    h('div.item-line'),
    h('div.items', null,
      row(look(I.sun), t('look.cal.weekends'), set.ends, (on) => ((set.ends = on), keep(), time.weekly())),
      row(look(I.count), t('settings.calendar.weekNumbers'), set.weeks, (on) => ((set.weeks = on), time.zoned()))),
    h('div.item-line'),
    h('div.item-head', null, t('look.cal.clock')),
    clocks(),
    h('div.item-line'),
    h('div.items', null, h('button.item', { type: 'button', onclick: () => (card?.shut(), subscribe('')) }, h('i', { html: I.plus }), h('span', null, t('calendar.sidebar.subscribe')))));
  card = new Card(from, content, { w: 268, align: app.at.phone ? 'start' : 'end', way: ['down'], r: 16, pad: app.at.phone ? 9 : 0 });
  card.onshut = () => ((card = null), (again = () => {}), time.among(null));
  card.onkey = walk(() => [...content.querySelectorAll<HTMLElement>('.onoff')]);
};
/** One more, which somebody publishes at an address. The settings have a line for that. */
let subscribe: (url: string) => void = () => {};
export const onsubscribe = (f: typeof subscribe) => void (subscribe = f);
