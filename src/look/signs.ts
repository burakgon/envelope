// Choosing the icon of an account. Beside its name there are a few that go with it, and behind them all there are. In
// there the account's own tile goes along below the icons, wherever one points. Taken, it comes loose with the icon on it
// and goes to its place, and wherever else the account is told by its icon, that turns over.
import * as app from './app';
import { draw, h } from './kit/dom';
import { hear } from './kit/ears';
import { I } from './kit/icons';
import { after, calm, now, run } from './kit/clock';
import { Card, grown, over, room, rooms, widest } from './kit/card';
import { Spring, clamp, mix, type Feel } from './kit/spring';
import { fly, middle } from './kit/fly';
import { badge } from './kit/lens';
import { called, drawn, find, fits, fromPicture, groups, initials, many, meant, typed } from './kit/signs';
import { ui } from '../lib/stores/ui.svelte';
import { formatCount, type MessageKey } from '../lib/i18n';
import { relook as wears_ } from './real/accounts';
import { win } from './kit/win';
import { accounts, t, type Account } from './world';

/** Everywhere it is told by its icon. `from`: it begins there and runs through the window. */
export function relook(a: Account, from?: Element | null) {
  const m = from && !calm() ? middle(from) : null;
  for (const el of document.querySelectorAll<HTMLElement>(`[data-of="${a.id}"]`)) {
    const i = el.matches('.badge') ? (el.lastElementChild as HTMLElement) : el;
    const turn = () => {
      if (i.dataset.sign === a.sign) return;
      i.dataset.sign = a.sign;
      draw(i, drawn(a.sign));
      if (!calm()) i.firstElementChild!.animate([{ transform: 'scale(.4)', opacity: 0.2 }, { transform: 'scale(1.16)', opacity: 1, offset: 0.55 }, { transform: 'none' }], { duration: 300, easing: 'ease-out' });
    };
    const p = m && middle(el);
    m && p ? after(Math.min(260, Math.hypot(p.x - m.x, p.y - m.y) * 0.3), turn) : turn();
  }
}

/** Beside the groups there are one's own. */
const OWN = 'own';
const GROUPS: Record<string, MessageKey> = {
  Work: 'look.sign.work', 'Home and people': 'look.sign.home', 'School and science': 'look.sign.school', 'Making things': 'look.sign.making',
  Computers: 'look.sign.computers', 'Money and shopping': 'look.sign.money', Fashion: 'look.sign.fashion', Health: 'look.sign.health',
  'Sport and games': 'look.sign.sport', 'On the way': 'look.sign.way', 'Food and drink': 'look.sign.food', 'Nature and animals': 'look.sign.nature', Shapes: 'look.sign.shapes',
};
const FRONT: Feel = [46, 0.86];
const BACK: Feel = [31, 0.94];
/** Where it lies and how much of it is there, now and where it came from. */
interface Cell { id: string; /** It is only drawn when it comes near. */ el?: HTMLElement; on: boolean; x: number; y: number; fx: number; fy: number; is: number; was: number }
let card: Card | null = null;

/** All of them. `home`: where the chosen one goes. */
export function choose(from: HTMLElement, a: Account, take: (sign: string) => void, home: () => HTMLElement | null, align: 'start' | 'end' = 'end') {
  if (card) return card.shut();
  const hand = app.at.phone;
  const PAD = 14;
  const W = hand ? Math.min(widest(), 420) : 2 * PAD + 8 * 41;
  const cols = hand ? Math.round((W - 2 * PAD) / 49) : 8;
  const size = (W - 2 * PAD) / cols;
  const tile = Math.min(size - 4, hand ? 44 : 36);
  const HEAD = hand ? 38 : 32;
  const FIND = hand ? 56 : 46;

  const cells = new Map<string, Cell>();
  const field = h('div.tokens-all', { role: 'listbox', 'aria-label': t('look.sign.all'), style: { '--z': `${size}px`, '--tile': `${tile}px` } });
  const under = badge(a);
  under.classList.add('token-tile');
  under.removeAttribute('data-of');
  under.lastElementChild!.replaceChildren();
  field.append(under);
  const make = (id: string): Cell => {
    const c: Cell = { id, on: false, x: 0, y: 0, fx: 0, fy: 0, is: 0, was: 0 };
    cells.set(id, c);
    return c;
  };
  const real = (c: Cell) => {
    if (!c.el) field.append((c.el = h('button.token', { type: 'button', role: 'option', tabIndex: -1, 'aria-label': called(c.id), 'data-id': c.id, html: drawn(c.id) }))), lands(c);
    return c.el!;
  };
  const heads = new Map<string, HTMLElement>();
  const input = h<HTMLInputElement>('input', { placeholder: t('look.sign.search', { count: formatCount(many) }), spellcheck: false, autocomplete: 'off', enterKeyHint: 'done', 'aria-label': t('look.sign.all') });
  const name = h('small', { 'aria-hidden': 'true' });
  const none = h('p.tokens-none');
  const file = h<HTMLInputElement>('input', { type: 'file', accept: 'image/*', hidden: true });
  const picture = h('button.soft.token-own', { type: 'button', onclick: () => file.click() }, h('i', { html: I.picture }), t('look.sign.picture'));
  const bed = h('div.tokens-bed', null, field, none);
  const content = h('div.menu.tokens', null, h('label.tokens-find', null, h('i', { html: I.search }), input, name), bed, file);
  field.append(picture);

  // ---------- The tile below the one that is meant ----------

  const [l, r, u, b, o] = [0, 0, 0, 0, 0].map((x) => new Spring(x, FRONT));
  let at: Cell | null = null;
  const lies = () => {
    under.style.transform = `translate3d(${l.x.toFixed(2)}px,${u.x.toFixed(2)}px,0)`;
    under.style.width = `${Math.max(tile * 0.7, r.x - l.x).toFixed(2)}px`;
    under.style.height = `${Math.max(tile * 0.7, b.x - u.x).toFixed(2)}px`;
    under.style.opacity = String(clamp(o.x));
  };
  const goes = (dt: number) => {
    const all = [l, r, u, b, o];
    for (const s of all) s.step(dt);
    lies();
    return !all.map((s) => s.still(s === o ? 0.01 : 0.05)).every(Boolean);
  };
  const mean = (c: Cell | null, jumps = false) => {
    if (at !== c) at?.el?.classList.remove('cur'), at?.el?.setAttribute('aria-selected', 'false');
    at = c;
    name.textContent = c ? called(c.id) : '';
    if (c) {
      real(c).classList.add('cur');
      real(c).setAttribute('aria-selected', 'true');
      const [x, y] = [c.x + (size - tile) / 2, c.y + (size - tile) / 2];
      if (jumps || o.x < 0.05) for (const [s, v] of [[l, x], [r, x + tile], [u, y], [b, y + tile]] as const) s.jump(v);
      else {
        // To the next one it stretches. Further away, or across, it only goes there.
        const [dx, dy] = [x - l.to, y - u.to];
        const long = Math.abs(dx) + Math.abs(dy) < size * 2.2 && (Math.abs(dx) < 2 || Math.abs(dy) < 2);
        const late = long ? BACK : FRONT;
        l.go(x, dx > 0 ? late : FRONT), r.go(x + tile, dx > 0 ? FRONT : late);
        u.go(y, dy > 0 ? late : FRONT), b.go(y + tile, dy > 0 ? FRONT : late);
      }
    }
    o.go(c ? 1 : 0, [40, 1]);
    run(goes);
  };
  /** The one there is, or what Enter would take. */
  const rest = () => { const c = cells.get(a.sign); return input.value.trim() ? first() : c?.on ? c : null; };
  const first = () => [...cells.values()].filter((c) => c.on).sort((p, q) => p.y - q.y || p.x - q.x)[0] ?? null;

  // ---------- Where they lie ----------

  const k = new Spring(1, [30, 0.9]);
  /** How high all of it is that there is to see. */
  let want_ = 1e4;
  /** When the card opened. They come up from where it hangs, the nearest ones first. */
  let born = -1e6;
  let moves: Cell[] = [];
  /** How high the part is that one sees. Asking the page for it for every icon would take longer than moving them all. */
  let view = 420;
  const put = (c: Cell, x: number, y: number, s: number, seen: number) => {
    const el = c.el!.style;
    el.transform = `translate3d(${x.toFixed(2)}px,${y.toFixed(2)}px,0) scale(${s.toFixed(3)})`;
    el.opacity = seen.toFixed(3);
    el.visibility = seen || c.on ? '' : 'hidden';
  };
  const lands = (c: Cell) => ((c.fx = c.x), (c.fy = c.y), (c.is = c.was = c.on ? 1 : 0), void (c.el && put(c, c.x, c.y, 0.5 + c.is / 2, c.is)));
  /** Whatever comes near is there before one sees it, and when nothing moves any more all the others follow. */
  const fill = () => {
    const top = bed.scrollTop;
    for (const c of cells.values()) if (c.on && !c.el && near(c.y - top, 400)) real(c);
  };
  const others = () => {
    let n = 12;
    for (const c of cells.values()) if (!c.el && c.on && (real(c), !--n)) return true;
    return find('a'), false;
  };
  bed.addEventListener('scroll', fill, { passive: true });
  const step = (dt: number) => {
    k.step(dt);
    const age = now() - born;
    const top = age < 900 ? bed.scrollTop : 0;
    const q = clamp(k.x * 1.5);
    let late = false;
    for (const c of moves) {
      const up = clamp((age - (c.x + (c.y - top) * 0.8) * 0.3) / 240);
      late ||= up < 1;
      const come = up < 1 ? 0.5 + 0.5 * (1 - (1 - up) ** 3) + 0.16 * Math.sin(up * Math.PI) : 1;
      c.is = mix(c.was, c.on ? 1 : 0, q);
      put(c, mix(c.fx, c.x, k.x), mix(c.fy, c.y, k.x), (0.5 + c.is / 2) * come, c.is * clamp(up * 2.2));
    }
    if (!k.still(0.002) || late) return true;
    moves.forEach(lands);
    moves = [];
    run(others);
    return false;
  };
  const near = (y: number, by = size) => y > -by && y < view + by;
  const lay = (q: string, fresh = false) => {
    const seeks = !!q.trim();
    const some = seeks ? find(q) : [];
    const mine = typed(q);
    // One or two letters can be an icon themselves, unless they are a word.
    if (mine) some.splice(some.filter((id) => meant(id, q)).length, 0, mine);
    const own = [...new Set([initials(a.name), ...(/^[=~+]/.test(a.sign) ? [a.sign] : []), ...ui.settings.accountPictures])].slice(0, cols - 3);
    const want: (readonly [string, readonly string[]])[] = seeks ? [['', some]] : [[OWN, own], ...groups];
    const [s0, q0] = [bed.scrollTop, k.x];
    // Where each of them is right now is where it goes on from.
    for (const c of cells.values()) (c.fx = mix(c.fx, c.x, q0)), (c.fy = mix(c.fy, c.y, q0) - s0), (c.on = false);
    for (const el of heads.values()) el.classList.add('off');
    let y = seeks ? 6 : 0;
    for (const [g, ids] of want) {
      if (g) {
        let el = heads.get(g);
        if (!el) heads.set(g, (el = h('small.tokens-head', null, g === OWN ? t('look.sign.own') : t(GROUPS[g])))), field.append(el);
        el.classList.remove('off');
        el.style.transform = `translate3d(0,${y}px,0)`;
        y += HEAD;
      }
      ids.forEach((id, i) => Object.assign(cells.get(id) ?? make(id), { on: true, x: PAD + (i % cols) * size, y: y + Math.floor(i / cols) * size }));
      if (g === OWN) picture.style.transform = `translate3d(0,${y + (size - (hand ? 40 : 32)) / 2}px,0)`;
      y += Math.ceil(ids.length / cols) * size;
    }
    picture.classList.toggle('off', seeks);
    field.style.height = `${y + 12}px`;
    // It is as large as what was found, but it doesn't become tiny.
    want_ = seeks ? Math.max(y + 12, size * 3 + 18) : 1e4;
    if (!fresh) card?.fit();
    none.textContent = seeks && !want[0][1].length ? t('look.sign.none', { query: q.trim() }) : '';
    bed.scrollTop = 0;
    if (fresh || calm()) return cells.forEach(lands), void (calm() && fill());
    moves = [];
    const far = view + 2 * size;
    for (const c of cells.values()) {
      c.was = c.is;
      if (c.was < 0.02) (c.fx = c.x), (c.fy = c.y);
      // From far away it only comes from outside. What nobody sees on its way is there at once.
      c.fy = clamp(c.fy, -2 * size, far);
      if (c.on ? near(c.y) : c.was > 0.02 && near(c.fy)) real(c), moves.push(c);
      else if (c.on || c.was) lands(c);
    }
    born = -1e6;
    k.jump(0).go(1);
    step(0);
    run(step);
  };

  // ---------- Pointing, typing, taking ----------

  const under_ = (e: Event) => cells.get((e.target as Element).closest<HTMLElement>('.token')?.dataset.id ?? '') ?? null;
  let keys = false;
  hear(field, 'pointermove', (e) => { const c = e.pointerType === 'mouse' ? under_(e) : null; if (c && c !== at) (keys = false), mean(c); });
  hear(field, 'pointerdown', (e) => { const c = under_(e); if (c) mean(c); });
  hear(field, 'pointerleave', () => keys || mean(rest()));
  hear(field, 'pointercancel', () => mean(rest()));
  field.addEventListener('click', (e) => { const c = under_(e); if (c) mean(c), taken(c.id); });
  const see = (c: Cell) => {
    const [y0, y1] = [c.y - HEAD - 6, c.y + size + 14];
    if (y0 < bed.scrollTop) bed.scrollTop = y0;
    else if (y1 > bed.scrollTop + bed.clientHeight) bed.scrollTop = y1 - bed.clientHeight;
  };
  const WAYS: Record<string, [number, number]> = { ArrowRight: [1, 0], ArrowLeft: [-1, 0], ArrowDown: [0, 1], ArrowUp: [0, -1] };
  input.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' || e.key === 'Tab') return;
    e.stopPropagation();
    const w = WAYS[e.key];
    if (e.key === 'Enter') {
      e.preventDefault();
      const c = at ?? first();
      if (c && !e.isComposing) mean(c), taken(c.id);
    } else if (w && (w[1] || keys || !input.value)) {
      e.preventDefault();
      const on = [...cells.values()].filter((c) => c.on);
      const c = at?.on ? at : null;
      // Sideways it goes on as one reads, up and down to what lies closest there.
      const order = on.sort((p, q) => p.y - q.y || p.x - q.x);
      const next = !c ? order[0] : w[0] ? order[order.indexOf(c) + w[0]] : order.filter((d) => (d.y - c.y) * w[1] > 1).sort((p, q) => Math.abs(p.y - c.y) * 4 + Math.abs(p.x - c.x) - Math.abs(q.y - c.y) * 4 - Math.abs(q.x - c.x))[0];
      keys = true;
      if (next) mean(next), see(next);
    }
  });
  input.addEventListener('input', () => {
    keys = false;
    lay(input.value);
    mean(rest() ?? (input.value.trim() ? first() : null), false);
  });
  file.addEventListener('change', async () => {
    const f = file.files?.[0];
    file.value = '';
    if (!f) return;
    try {
      const s = await fromPicture(f);
      ui.set('accountPictures', [s, ...ui.settings.accountPictures.filter((x) => x !== s)].slice(0, 4));
      lay('');
      const c = cells.get(s);
      if (c) mean(c, true), taken(s);
    } catch {
      name.textContent = t('look.who.noPicture');
    }
  });
  const taken = (id: string) => {
    if (!card) return;
    const p = under.getBoundingClientRect();
    const goal = home();
    card.shut();
    take(id);
    const g = goal?.getBoundingClientRect();
    if (calm() || !g?.width) return relook(a);
    const el = badge(a);
    el.removeAttribute('data-of');
    el.classList.add('token-flies');
    for (const [n, v] of [['width', g.width], ['height', g.height], ['--s', g.width]] as const) el.style.setProperty(n, `${v}px`);
    // It is no longer in there, and the one that was here makes room.
    o.jump(0), lies();
    cells.get(id)?.el?.classList.add('gone');
    const goes = goal!.animate([{ transform: 'none', opacity: 1 }, { transform: 'scale(.72)', opacity: 0 }], { duration: 170, easing: 'ease-in', fill: 'forwards' });
    fly(el, { x: p.left + p.width / 2, y: p.top + p.height / 2, s: p.width / g.width }, () => middle(goal!), { into: over, bend: 26, feel: [17, 0.95], long: 0.2, land: () => {
      goes.cancel();
      relook(a, goal);
      goal!.animate([{ transform: 'none' }, { transform: 'scale(1.1, .9)', offset: 0.28 }, { transform: 'scale(.96, 1.05)', offset: 0.6 }, { transform: 'none' }], { duration: 340, easing: 'ease-out' });
    } });
  };

  // On a phone what one has pressed becomes it. At a desk it hangs below that or stands on it, and is as high as it can be there.
  const f = from.getBoundingClientRect();
  const [low, high] = [win.h - room.low - f.bottom, f.top - room.top];
  const tall = () => win.h - rooms(f.top + f.height / 2).reduce((a, b) => a + b);
  const most = () => Math.min(hand ? 620 : 462, hand ? tall() : Math.max(low, high) - 6);
  const sizes = () => {
    view = most() - FIND;
    bed.style.height = `${view}px`;
    // What stands on something would run away from below the one who writes in it.
    content.style.height = `${hand || low > high || low > 462 ? Math.min(most(), FIND + want_) : most()}px`;
  };
  lay('', true);
  sizes();
  card = new Card(from, content, hand ? { ...grown(W), r: from.offsetHeight / 2 } : { w: W, way: ['down', 'up'], align, r: from.matches('.badge') ? 12 : from.offsetHeight / 2 });
  card.onfit = sizes;
  card.onshut = () => ((card = null), keys && from.focus({ preventScroll: true }));
  const own = cells.get(a.sign);
  if (own && own.y + size > view - 20) bed.scrollTop = own.y - view * 0.42;
  if (!calm()) {
    born = now();
    const top = bed.scrollTop;
    moves = [...cells.values()].filter((c) => near(c.y - top));
    moves.forEach(real);
    step(0);
    run(step);
  }
  mean(rest(), true);
  // At once: what one types right after pressing belongs in here.
  if (!hand) input.focus({ preventScroll: true });
}

// ---------- A few beside its name ----------

const lines = new Map<string, string[]>();
const wears = new Map<string, (sign: string) => void>();
/** Its tile is what one would change, so one may as well press that. */
export const fromTile = (tile: HTMLElement, a: Account, home: () => HTMLElement | null) => choose(tile, a, (s) => (wears.get(a.id) ?? ((s) => wears_(a, { sign: s })))(s), home, 'start');
/** The next time there may be others. */
export const anew = () => lines.clear();
export function strip(a: Account, home: () => HTMLElement | null) {
  const n = app.at.phone ? 5 : 6;
  const id = `${a.id} ${a.name}`;
  const some = lines.get(id) ?? [a.sign, ...fits(a, [a.sign, ...accounts.filter((x) => x !== a).map((x) => x.sign)], n - 1)];
  lines.set(id, some);
  const pick = (s: string) => h('button.pick', { type: 'button', 'data-id': s, title: called(s), 'aria-label': called(s), html: drawn(s), onclick: (e: Event) => (wear(s), relook(a, e.currentTarget as Element)) });
  const picks = some.map(pick);
  const says = () => {
    const is = some.indexOf(a.sign);
    // Where there is room for fewer of them the last ones lie below the edge, out of sight.
    if (is < 0 || picks[is].offsetTop > picks[0].offsetTop + 8) {
      // A new one comes in front, and the one there was stays next to it, in case one wants it back.
      const [out] = picks.splice(is, 1);
      const step = picks[0].getBoundingClientRect().left - out.getBoundingClientRect().left;
      some.splice(is, 1);
      some.unshift(a.sign), picks.unshift(pick(a.sign));
      picks[1].before(picks[0]);
      out.remove();
      if (!calm()) picks.forEach((p, i) => p.animate(i ? [{ transform: `translateX(${step / picks.length}px)` }, { transform: 'none' }] : [{ transform: 'scale(.4)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 320, easing: 'cubic-bezier(.3, 1.35, .5, 1)' }));
    }
    picks.forEach((p, i) => (p.classList.toggle('on', some[i] === a.sign), p.setAttribute('aria-pressed', String(some[i] === a.sign))));
  };
  const wear = (s: string) => (wears_(a, { sign: s }), says());
  wears.set(a.id, wear);
  const more = h('button.soft.more-marks', { type: 'button', 'aria-haspopup': 'dialog', onclick: () => choose(more, a, wear, home) }, h('span', null, t('look.sign.all')), h('i', { html: I.down }));
  says();
  return h('div.choices.and-more', null, h('div.choices', null, picks), more);
}
