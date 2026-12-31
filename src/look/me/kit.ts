// What the settings are made of. Whatever one changes in here is changed at once, so a piece only says what holds now.
import { errorMessage, gaveUp, toasts } from '../../lib/stores/toasts.svelte';
import { composing } from '../../lib/utils/format';
import * as app from '../app';
import { after } from '../kit/clock';
import { menu } from '../kit/card';
import { draw, h, type Own } from '../kit/dom';
import { Folds } from '../kit/folds';
import { I } from '../kit/icons';
import { Seg } from '../kit/seg';
import { Sheet, toggle } from '../kit/sheet';
import { t } from '../world';

/** Something of the settings, to change it in the hand first. Those of the stores can't be cloned as they are. */
export const own = <T>(x: T): T => JSON.parse(JSON.stringify(x));
export const sheet = new Sheet('sets', app.pane);
sheet.onclose = () => app.shut();
/** What is new or goes away in here unfolds, and the rest makes room for it. */
export const folds = new Folds(sheet.inner);
export type Piece = Node | string | null | false | undefined;

export const title = (says: string) => h('h1', null, says);
export const lead = (says: string) => h('p.lead', null, says);
export const hint = (says: string) => h('p.hint', null, says);
/** What belongs together, below a small name. */
export const part = (says: string, ...inside: (Piece | Piece[])[]) => h('section.part', { 'data-parts': '' }, h('small', null, says), inside);
/** What stands beside the words of a line says how the two share it. The styles could see that for themselves (`:has`), but
 *  then everything in the window would be looked through again at every change anywhere in it. */
const BESIDE = { switch: '.switch', soft: '.soft', more: '.seg, .of-key', input: 'input', end: '.ends-with' };
export function opt(cls: string, at: Parameters<typeof h>[1], ...inside: (Piece | Piece[])[]) {
  const el = h(`div.opt${cls}`, at, inside);
  for (const [name, what] of Object.entries(BESIDE)) if ([...el.children].some((x) => x.matches(what))) el.classList.add(`by-${name}`);
  return el;
}
export const row = (says: string, more: string, ...control: (Piece | Piece[])[]) => opt('', null, h('div', null, h('b', null, says), more ? h('small', null, more) : null), ...control);
/** On or off. One may press anywhere in its line. */
export function bool(says: string, more: string, on: boolean, then: (on: boolean) => void) {
  const knob = toggle(on, then, says);
  const el = row(says, more, knob);
  el.classList.add('whole');
  el.addEventListener('click', (e) => !knob.contains(e.target as Node) && knob.click());
  return el;
}
/** One of a few. Short words stand beside each other; more than that would be a wall of them, and opens when one presses it. */
export function one<T>(says: string, more: string, all: (readonly [T, string])[], now: T, then: (v: T) => void) {
  const long = all.reduce((n, [, s]) => n + s.length + 3, 0);
  if (all.length > 4 || long > (app.at.phone ? 34 : 38)) return row(says, more, picks(says, all, now, then));
  return row(says, more, new Seg(all.map((x) => x[1]), (i) => then(all[i][0]), all.findIndex((x) => x[0] === now)).el);
}
export function picks<T>(says: string, all: (readonly [T, string])[], now: T, then: (v: T) => void) {
  const word = h('span');
  const tell = () => {
    word.textContent = all.find((x) => x[0] === now)?.[1] ?? '';
    el.setAttribute('aria-label', `${says}: ${word.textContent}`);
  };
  const el: HTMLElement = h('button.soft.picks-one', { type: 'button', 'aria-haspopup': 'menu', onclick: () => menu(el, all.map(([v, label]) => ({ label, on: v === now, does: () => ((now = v), tell(), then(v)) })), { w: Math.max(190, el.offsetWidth), align: 'end', way: ['down', 'up'] }) }, word, h('i', { html: I.down }));
  tell();
  return el;
}
export const press = (says: string, does: (el: HTMLButtonElement) => void, kind = '') => {
  const el: HTMLButtonElement = h(`button.soft${kind}`, { type: 'button', onclick: () => does(el) }, says);
  return el;
};
export const link = (icon: Own, says: string, does: (el: HTMLElement) => void) => {
  const el: HTMLElement = h('button.link', { type: 'button', onclick: () => does(el) }, h('i', { html: icon }), h('span', null, says));
  return el;
};
export const small = (icon: Own, says: string, does: (el: HTMLElement) => void) => {
  const el: HTMLElement = h('button.icon', { type: 'button', title: says, 'aria-label': says, html: icon, onclick: () => does(el) });
  return el;
};
/** What only matters while something else is on. */
export function given(on: () => boolean, ...inside: (Piece | Piece[])[]) {
  const el = h('div.given', null, h('div', null, inside));
  const tell = () => void (el.inert = !el.classList.toggle('some', on()));
  tell();
  return Object.assign(el, { tell });
}
/** A line that opens where it stands. What is in it is only made when one wants to see it. */
export function opens(sign: Own | HTMLElement | null, says: string, more: string, inside: () => (Piece | Piece[])[], ...marks: Piece[]) {
  let on = false;
  const head = h('button.fold-head', { type: 'button', 'aria-expanded': 'false', onclick: () => turn() }, typeof sign === 'string' ? h('i.leads', { html: sign }) : sign, h('span', null, h('b', null, says), more ? h('small', null, more) : null), marks, h('i.turn', { html: I.down }));
  const el = h('section.fold', { 'data-parts': '' }, head);
  const turn = (to = !on) => {
    if (to === on) return;
    folds.change(() => {
      on = to;
      el.classList.toggle('on', on);
      head.setAttribute('aria-expanded', String(on));
      if (on) el.append(h('div.fold-in', { 'data-parts': '' }, inside()));
      else el.querySelector(':scope > .fold-in')?.remove();
    });
  };
  return Object.assign(el, { turn });
}
/** A few words, where one reads them. They hold once one leaves them, and Escape leaves them as they were. */
export function words(says: string, value: string, holder: string, then: (s: string) => void, kind: { type?: string; mode?: string; fill?: string; empty?: boolean } = {}) {
  let was = value;
  const el = h<HTMLInputElement>('input', { value, type: kind.type ?? 'text', placeholder: holder, 'aria-label': says, spellcheck: false, autocomplete: kind.fill ?? 'off', autocapitalize: 'off', inputMode: kind.mode, 'data-esc': '', 'data-kept': '' });
  el.addEventListener('keydown', (e) => {
    if (composing(e)) return;
    if (e.key === 'Escape') el.value = was;
    else if (e.key !== 'Enter') return void (e.ctrlKey || e.metaKey || e.stopPropagation());
    e.preventDefault();
    e.stopPropagation();
    el.blur();
  });
  el.addEventListener('blur', () => {
    const s = el.value.trim();
    // Something has to be there.
    if (!s && !kind.empty) el.value = was;
    else if (s !== was) (was = s), then(s);
  });
  return el;
}
/** Something in a list goes, and can come back. */
export function gone(el: HTMLElement, says: () => string, back: () => void) {
  const next = el.nextElementSibling;
  const into = el.parentElement!;
  folds.change(() => el.remove());
  app.did('gone', says, () => (back(), into.isConnected && folds.change(() => into.insertBefore(el, next?.parentElement === into ? next : null))));
}
/** It takes a moment, and what one has pressed shows that. Giving up isn't a mistake. */
export async function waits<T>(el: HTMLElement, f: () => Promise<T>): Promise<T | undefined> {
  if (el.classList.contains('busy')) return;
  el.classList.add('busy');
  try {
    return await f();
  } catch (e) {
    if (!gaveUp(e)) toasts.error(errorMessage(e));
  } finally {
    el.classList.remove('busy');
  }
}
export async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    // Not allowed here: it can still be marked.
    return;
  }
  app.toast.say('copied', () => t('common.copied'), false, 1800);
}
/** Something to be copied as it is. */
export function code(text: string, big = false) {
  const tick = h('button.icon', { type: 'button', title: t('common.copy'), 'aria-label': t('common.copy'), html: I.copy, onclick: () => {
    void copy(text);
    draw(tick, I.tick);
    after(1600, () => draw(tick, I.copy));
  } });
  return h(`div.to-copy${big ? '.big' : ''}`, null, h('code.selectable', null, text), tick);
}
/** Where it comes from the network, there is a moment without it. */
export function comes(into: HTMLElement, f: () => Promise<(Piece | Piece[])[]>, fresh = true) {
  if (fresh) into.replaceChildren(h('i.waits'));
  return f().then(
    (all) => into.isConnected && folds.change(() => into.replaceChildren(...all.flat().filter((x): x is Node => x instanceof Node))),
    (e) => into.isConnected && into.replaceChildren(h('p.hint', null, errorMessage(e))),
  );
}
/** More of them than one sees at once, with a line to look for one of them as soon as that helps. */
export function many<T>(hold: string, all: (q: string) => Promise<T[]> | T[], one: (x: T) => HTMLElement, none: (q: string) => string, most = 12) {
  const list = h('div', { 'data-parts': '' });
  const input = h<HTMLInputElement>('input', { type: 'text', placeholder: hold, 'aria-label': hold, spellcheck: false, autocomplete: 'off', 'data-esc': '', 'data-kept': '' });
  const fill = async () => {
    const q = input.value.trim();
    const some = await Promise.resolve(all(q)).catch((e: unknown) => (toasts.error(errorMessage(e)), [] as T[]));
    if (q !== input.value.trim() || !list.isConnected) return;
    field.hidden = !q && some.length < 6;
    folds.change(() => list.replaceChildren(...(some.length ? some.slice(0, most).map(one) : [hint(none(q))]), ...(some.length > most ? [link(I.down, t('look.set.all', { count: some.length }), () => ((most = 1e4), void fill()))] : [])));
  };
  const field = h('label.city', null, h('i', { html: I.search }), input);
  field.hidden = true;
  input.addEventListener('input', () => void fill());
  input.addEventListener('keydown', (e) => (e.stopPropagation(), e.key === 'Escape' && ((input.value = ''), input.blur(), void fill())));
  setTimeout(() => void fill());
  return Object.assign(h('div', { 'data-parts': '' }, field, list), { fill });
}

const STAYS = 'envelope.look.settings';
/** Everything begins anew, and this page of the settings is open again afterwards. */
export const stays = (page: string) => sessionStorage.setItem(STAYS, page);
export const stayed = () => {
  const page = sessionStorage.getItem(STAYS);
  sessionStorage.removeItem(STAYS);
  return page;
};
