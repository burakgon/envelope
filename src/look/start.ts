// How it begins. The window is an envelope that is shut: its flap goes up, and everything is there. As long as there is no
// mailbox in here, it waits for an address first, and that is all one has to say.
import { tick } from 'svelte';
import type { Account } from '../lib/api/types';
import { t } from '../lib/i18n';
import * as app from './app';
import { Alive, scenes } from './kit/alive';
import { FILM, after, calm, now, run } from './kit/clock';
import { h } from './kit/dom';
import { Folds } from './kit/folds';
import { clamp } from './kit/spring';
import { win } from './kit/win';
import { join, type Asked } from './me/join';
import { accounts } from './world';

/** The shape of a flap: both upper corners are fixed, and its tip is round. `k`: 0 it is up, 1 it covers everything. */
export function flap(k: number, W = win.w, H = win.h) {
  const y = -40 + (H * 1.36 + 60) * k;
  const e = (H + 2) * k ** 1.7;
  const [r, half] = [46, W / 2];
  const dx = half * (r / Math.hypot(half, y || 1)) * 1.6;
  const dy = (y - e) * (dx / half);
  return `path("M0 -60 L${W} -60 L${W} ${e.toFixed(1)} L${(half + dx).toFixed(1)} ${(y - dy).toFixed(1)} Q${half} ${y.toFixed(1)} ${(half - dx).toFixed(1)} ${(y - dy).toFixed(1)} L0 ${e.toFixed(1)} Z")`;
}
const inside = h('i.inside');
const cover = h('div.cover', null, inside);
/** Whoever loads the page again wants to go on. */
const OPENED = 'envelope.look.opened';
const once = () => {
  try {
    if (sessionStorage.getItem(OPENED)) return false;
    sessionStorage.setItem(OPENED, '1');
  } catch {
    // Not allowed to remember anything: then it opens every time.
  }
  return true;
};
/** It goes up. What is below it can be used right away. */
function up() {
  cover.classList.add('goes');
  app.app.classList.remove('covered');
  if (calm()) return cover.remove();
  inside.style.setProperty('--l', `var(--lining-${accounts[0]?.lining ?? 0})`);
  const from = now();
  const rim = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  rim.classList.add('rim');
  const line = rim.appendChild(document.createElementNS('http://www.w3.org/2000/svg', 'path'));
  cover.append(rim);
  run((_, t) => {
    const k = clamp((t - from) / 560);
    // It is lifted: slow only for a moment, then it is on its way, and it comes to rest softly.
    const e = k < 0.3 ? 3.6 * k ** 2 : 1 - (1 - 0.324) * (1 - (k - 0.3) / 0.7) ** 2.4;
    const at = flap(1 - e);
    cover.style.clipPath = at;
    line.setAttribute('d', at.slice(6, -2));
    if (k < 1) return true;
    rim.remove();
    cover.remove();
    return false;
  });
}
/** The window is there: it opens, unless somebody has to say first whose letters should be in it. `back`: it was there
    before, and only goes on with what it was doing. */
export function opens(back = false) {
  const again = !once() || back;
  if (FILM || (again && accounts.length)) return;
  app.app.append(cover);
  app.app.classList.add('covered');
  if (accounts.length) up();
}

/** What is asked for at the very first start. */
let asks: HTMLElement | null = null;
/** There is an account by now, added somewhere else: nothing has to be asked for any more. */
let elsewhere = () => {};
export const there = () => elsewhere();
/** It is there: its lining goes through the window, and its mail comes in. */
export function came(a: Account) {
  const own = accounts.find((x) => x.id === String(a.id));
  if (!own) return;
  app.wave(app.side.lens.at(own.id), own.lining, app.liningOf(app.lens));
  app.toast.say('account', () => t('look.join.joined', { name: own.name }), false, 6000, accounts.length > 1 ? [t('common.open'), () => (app.go('inbox'), app.through(own.id))] : undefined);
}
export function first(asked: Asked = {}) {
  if (asks) return;
  const art = new Alive(scenes.pushing);
  const leave = (a: Account | null) => {
    if (!asks) return;
    asks.classList.add('leaves');
    const was = asks;
    asks = null;
    joins.end();
    after(calm() ? 0 : 130, () => {
      app.arrive();
      up();
      after(calm() ? 0 : 600, () => (art.end(), was.remove(), cover.classList.remove('asks-first'), a && came(a)));
    });
  };
  const inner = h('div', { 'data-parts': '' });
  const folds = new Folds(inner);
  // The accounts have heard of it by then.
  const joins = join({ ...asked, change: (f) => folds.change(() => (f(), asks?.classList.toggle('asks', !!joins?.el.querySelector('.adding-more .opt')))), done: (a) => void tick().then(() => leave(a)) });
  elsewhere = () => asks && accounts.length && joins.idle() && leave(null);
  inner.append(art.el, h('b', null, 'Envelope'), h('p', null, t('look.join.text')), joins.el, h('button.link.not-now', { type: 'button', onclick: () => leave(null) }, t('cloud.newPasskey.later')));
  asks = h('div.first', null, inner);
  cover.removeAttribute('style');
  cover.classList.remove('goes');
  cover.append(asks);
  cover.classList.add('asks-first');
  app.app.append(cover);
  app.app.classList.add('covered');
  art.dawn.jump(calm() ? 1 : 0.05).go(1, [2.6, 1]);
  // On a phone the keyboard would come up over the picture before anybody has seen it.
  if (!app.at.phone) after(60, () => joins.begin());
}
