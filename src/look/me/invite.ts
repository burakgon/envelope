// Somebody new. A link lets one person in, and it comes out of the envelope of the app's sign: the Moon behind frosted
// glass. That Moon stays with it. It is good for half a month, so the Moon wanes with it, and whoever comes with the link
// has their colour in its place.
import { api } from '../../lib/api';
import type { CloudInvite } from '../../lib/api/types';
import { compose } from '../../lib/stores/compose.svelte';
import { dialogs } from '../../lib/stores/dialogs.svelte';
import { mail } from '../../lib/stores/mail.svelte';
import { errorMessage, toasts } from '../../lib/stores/toasts.svelte';
import { dateFormat, relative } from '../../lib/utils/format';
import * as app from '../app';
import { after, calm, run } from '../kit/clock';
import { draw, h, own, tell } from '../kit/dom';
import { called } from '../kit/face';
import { FOLD } from '../kit/folds';
import { I } from '../kit/icons';
import { Spring, mix, smooth } from '../kit/spring';
import { t } from '../world';
import { comes, copy, folds, hint, lead, link, part, press, title, waits } from './kit';

const DAY = 864e5;
/** The Moon on that day of its half month: 0 full, 14 new. As in the sky it goes from the right. */
const moon = (day: number) => own(`<svg viewBox="0 0 20 20" fill="currentColor" aria-hidden="true"><circle class="behind" cx="10" cy="10" r="8.5"/><path d="M10 1.5A8.500 8.500 0 0 0 10 18.500A${(8.5 * Math.abs(Math.cos((Math.PI * day) / 14))).toFixed(2)} 8.500 0 0 ${day < 7 ? 0 : 1} 10 1.500Z"/></svg>`);
/** One on the last day, which counts in full. The clocks of two computers differ a little. */
const daysLeft = (i: CloudInvite) => Math.min(14, Math.max(1, Math.ceil((i.expiresAt - Date.now()) / DAY)));
const signOf = (i: CloudInvite) => h('i.moon-of', { html: moon(14 - daysLeft(i)) });
const until = (i: CloudInvite) => dateFormat({ day: 'numeric', month: 'long' }).format(i.expiresAt);

/** The upper edge of the front of the envelope: what is in it looks out above the notch. `down`: how far it has gone down. */
function notch(w: number, high: number, down: number) {
  const [side, tip, dx] = [high * 0.13 + down, high * 0.64 + down, 14];
  const dy = ((tip - side) * dx) / (w / 2);
  return `M0 ${side.toFixed(1)}L${(w / 2 - dx).toFixed(1)} ${(tip - dy).toFixed(1)}Q${w / 2} ${tip.toFixed(1)} ${(w / 2 + dx).toFixed(1)} ${(tip - dy).toFixed(1)}L${w} ${side.toFixed(1)}`;
}
const LARGE = 74;
/**
 * The card is an envelope until `opens` is called: what one has pressed gets as large as it, and the Moon comes up in it.
 * Then its front goes down, and the Moon goes to its place. Where it has gone by there is the link.
 * If nothing comes of it, `closes`: it gets as small as what one has pressed again.
 */
function envelope(card: HTMLElement, from: { w: number; h: number; says: string } | null) {
  const [w, high] = [card.offsetWidth, card.offsetHeight];
  const inside = card.firstElementChild as HTMLElement;
  if (calm()) {
    inside.style.visibility = 'hidden';
    return { opens: () => inside.removeAttribute('style'), closes: (then: () => void) => then() };
  }
  const [sign, words, does, back] = inside.children as unknown as HTMLElement[];
  const at: [number, number] = [sign.offsetLeft + sign.offsetWidth / 2, sign.offsetTop + sign.offsetHeight / 2];
  const [small, left] = [sign.offsetWidth / LARGE, words.offsetLeft];
  // Everything is there twice: as it is, and as one sees it through frosted glass.
  const large = () => h('i.moon-of.moon-up', { html: moon(0), style: { width: `${LARGE}px`, height: `${LARGE}px` } });
  const moons = [large(), large()];
  const through = h('div.invites.env-seen');
  const glass = h('i.env-front', { inert: true }, through, h('b'));
  const edge = h('i.env-notch', { html: own(`<svg width="${w}" height="${high}" fill="none"><path d="${notch(w, high, 0)}"/></svg>`) });
  const again = () => through.replaceChildren(...[sign, words, does, back].map((x) => x.cloneNode(true)), moons[1]);
  again();
  inside.append(moons[0]);
  card.append(glass, edge);
  const [fw, fh] = from ? [from.w, from.h] : [w, high];
  const was = from && h('b', { style: { lineHeight: `${fh}px`, width: `${fw}px` } }, from.says);
  const white = from && h('i.env-pill', null, was);
  if (white) card.append(white);
  const grows = new Spring(from ? 0 : 1, FOLD).go(1);
  const rises = new Spring(0, [15, 0.72]).go(1);
  const open = new Spring(0, [15.5, 0.94]);
  let ready = false;
  let gone = 0;
  let ends: (() => void) | null = null;
  const step = (dt: number) => {
    if (!card.isConnected) return false;
    gone += dt;
    for (const s of [grows, rises, open]) s.step(dt);
    // Long enough for the eye to see what it is, and not longer.
    if (ready && open.to === 0 && gone > 0.27) open.go(1);
    const [k, o] = [grows.x, open.x];
    if (white) {
      card.style.clipPath = k > 0.998 ? '' : `inset(0 ${Math.max(0, (w - fw) * (1 - k)).toFixed(1)}px ${Math.max(0, (high - fh) * (1 - k)).toFixed(1)}px 0 round ${mix(fh / 2, 18, k).toFixed(1)}px)`;
      white.style.opacity = String(1 - smooth(0, 0.75, k));
      was!.style.opacity = String(1 - smooth(0, 0.3, k));
    }
    const down = o * high * 0.92;
    const path = notch(w, high, down);
    inside.style.clipPath = `path("${path}V-20H0Z")`;
    glass.style.clipPath = `path("${path}V${high + 1}H0Z")`;
    edge.style.transform = `translate3d(0,${down.toFixed(1)}px,0)`;
    // First up, out of the envelope, and over in a curve.
    const x = mix(w / 2, at[0], smooth(0, 1, o));
    const y = mix(mix(high + LARGE * 0.6, high * 0.5, rises.x), at[1], o) - Math.sin(Math.PI * Math.min(1, o)) * 8;
    for (const m of moons) m.style.transform = `translate3d(${(x - LARGE / 2).toFixed(2)}px,${(y - LARGE / 2).toFixed(2)}px,0) scale(${mix(1, small, o).toFixed(4)})`;
    for (const all of [inside, through]) {
      const [s, t, d, b] = all.children as unknown as HTMLElement[];
      s.style.visibility = 'hidden';
      t.style.clipPath = `inset(-6px -6px -6px ${Math.max(-6, mix(w, x, smooth(0, 0.18, o)) - left).toFixed(1)}px)`;
      d.style.opacity = b.style.opacity = String(smooth(0, 0.3, o));
    }
    if (ends && (from ? k < 0.02 : rises.x < 0.02)) return ends(), false;
    if (o < 0.5 || !open.still(0.002)) return true;
    for (const el of [moons[0], glass, edge, white]) el?.remove();
    for (const el of [inside, sign, words, does, back]) el.removeAttribute('style');
    card.style.clipPath = '';
    return false;
  };
  step(0);
  run(step);
  return {
    opens: () => (again(), (ready = true), run(step)),
    closes: (then: () => void) => ((ends = then), from && grows.go(0), rises.go(0), run(step)),
  };
}

/** What stands there, and what says how it stands when time has gone by. */
interface Line { el: HTMLElement; says: () => void }

export function invite() {
  const c = api.cloud!;
  const top = h('div', { 'data-parts': '' });
  const holder = h('div', { 'data-parts': '' });
  let all: CloudInvite[] = [];
  /** The one whose link is still there to be seen. */
  let shown: string | null = null;
  let lines: Line[] = [];

  // ----- Those there are -----
  const line = (i: CloudInvite, sign: HTMLElement, says: () => string, more: () => string, ...does: HTMLElement[]): Line => {
    const [a, b] = [h('b', null, says()), h('small', null, more())];
    return { el: h('div.opt', { 'data-id': i.id }, h('i.leads.of-invite', null, sign), h('div', null, a, b), does), says: () => (tell(a, says()), tell(b, more())) };
  };
  const back = async (el: HTMLElement, i: CloudInvite) => {
    if (!(await dialogs.confirm({ title: t('look.invite.backTitle'), message: t('look.invite.backText'), confirmLabel: t('look.invite.back') }))) return;
    if ((await waits(el, () => c.takeBack(i.id).then(() => true))) !== true) return;
    all = all.filter((x) => x.id !== i.id);
    folds.change(() => (shown === i.id && begins(), lays()));
  };
  const waiting = (i: CloudInvite) => line(i, signOf(i), () => t('look.invite.left', { count: daysLeft(i) }), () => t('look.invite.made', { when: relative(i.createdAt) }), press(t('look.invite.back'), (el) => void back(el, i)));
  const joined = (i: CloudInvite) => line(i, h('span.in-place', null, signOf(i), called(i.joined!.name, 24)), () => i.joined!.name, () => t('look.invite.joined', { when: relative(i.joined!.at) }));
  /** The two lists, as they are now. `goes`: those that go over there from somewhere else. They do so above everything else. */
  function lays(goes: string[] = []) {
    const [w, j] = [all.filter((i) => !i.joined && i.id !== shown).map(waiting), all.filter((i) => i.joined).map(joined)];
    lines = [...w, ...j];
    holder.replaceChildren(...[w.length ? part(t('look.invite.waiting'), w.map((x) => x.el)) : null, j.length ? part(t('look.invite.came'), j.map((x) => x.el)) : null].filter((x) => x !== null));
    for (const s of holder.querySelectorAll<HTMLElement>('.part > small')) s.dataset.id = s.textContent!;
    for (const { el } of lines) if (goes.includes(el.dataset.id!)) el.classList.add('goes-over');
  }

  // ----- One more -----
  const makes = press(t('look.invite.make'), (el) => void make(el), '.push.makes');
  const begins = () => ((shown = null), top.replaceChildren(h('div', { 'data-id': 'makes' }, makes)));
  let busy = false;
  async function make(from: HTMLElement) {
    if (busy) return;
    busy = true;
    const was = shown;
    const before = [...top.children];
    const rest = was ? before.slice(1) : [];
    const code = h('code.selectable', null, '0000-0000-0000');
    const more = h('small', null, '\u00a0');
    let made: { invite: CloudInvite; link: string };
    const card = h('div.invitation', { inert: true }, h('div.invites', null, h('i.moon-of', { html: moon(0) }), h('div', null, code, more), sends(() => made)));
    // What one has pressed is the envelope from now on.
    const pill = from === makes ? { w: makes.offsetWidth, h: makes.offsetHeight, says: makes.textContent! } : null;
    const el = h('div', { 'data-id': from === makes ? 'makes' : 'made' }, card);
    folds.change(() => ((shown = null), top.replaceChildren(el, ...rest), was && lays([was])));
    const { opens, closes } = envelope(card, pill);
    try {
      made = await c.invite();
      if (!el.isConnected) return;
      const { invite: i, link: url } = made;
      shown = i.id;
      el.dataset.id = i.id;
      all = [i, ...all];
      code.textContent = new URL(url).searchParams.get('invite') ?? url;
      more.textContent = t('look.invite.for', { date: until(i) });
      card.inert = false;
      opens();
      if (!was) folds.change(() => top.append(hint(t('look.invite.once')), h('div.adds', null, link(I.plus, t('look.invite.another'), (from) => void make(from)))));
      card.querySelector<HTMLElement>('.push')!.focus({ preventScroll: true });
    } catch (e) {
      toasts.error(errorMessage(e));
      if (el.isConnected) await new Promise<void>((done) => closes(done));
      if (!el.isConnected) return;
      folds.change(() => ((shown = was), top.replaceChildren(...before), was && lays()));
      from.focus({ preventScroll: true });
    } finally {
      busy = false;
    }
  }
  /** What one can do with a link: have it in the hand, hand it to somebody, or change one's mind. */
  function sends(it: () => { invite: CloudInvite; link: string }) {
    const sign = h('i', { html: I.copy });
    const copies = press('', () => {
      void copy(it().link);
      draw(sign, I.tick);
      after(1600, () => draw(sign, I.copy));
    }, '.push');
    copies.append(sign, t('look.invite.copy'));
    const [subject, words] = [t('look.invite.subject'), t('look.invite.letter')];
    const p = (inside: Node | string) => h('p', null, inside).outerHTML;
    const other = app.at.phone && !!navigator.share
      ? press(t('look.invite.share'), () => void navigator.share({ title: subject, text: words, url: it().link }).catch(() => {}))
      : mail.accounts.length
        ? press(t('look.invite.mail'), () => compose.new({ subject, html: p(words) + p(h('a', { href: it().link }, it().link)) + p(t('look.invite.for', { date: until(it().invite) })) }))
        : null;
    return [h('div.two', null, copies, other), h('button.link.takes-back', { type: 'button', onclick: (e: Event) => void back(e.currentTarget as HTMLElement, it().invite) }, t('look.invite.back'))];
  }

  // ----- Who comes meanwhile -----
  const same = (a: CloudInvite[], b: CloudInvite[]) => JSON.stringify(a) === JSON.stringify(b);
  async function looks() {
    if (busy) return;
    const now = await c.invites();
    if (busy || !holder.isConnected) return;
    if (same(all, now)) return lines.forEach((l) => l.says());
    const came = now.filter((i) => i.joined && !all.some((x) => x.id === i.id && x.joined)).map((i) => i.id);
    all = now;
    // The one whose link lies there has come, or it is gone: taken back on another device.
    const gone = shown && !now.some((i) => i.id === shown && !i.joined);
    folds.change(() => (gone && begins(), lays(came)));
  }
  const again = () => {
    if (!holder.isConnected) return clearInterval(clock), removeEventListener('focus', again);
    if (document.visibilityState === 'visible' && all.some((i) => !i.joined)) void looks().catch(() => {});
  };
  let clock = 0;
  begins();
  setTimeout(() => {
    clock = window.setInterval(again, 10_000);
    addEventListener('focus', again);
    void comes(holder, async () => {
      all = await c.invites();
      lays();
      return [...holder.children];
    }, false);
  });
  return [title(t('look.invite.title')), lead(t('look.invite.lead')), top, holder];
}
