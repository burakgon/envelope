// What lies in a letter: pictures and papers. They come out of the letter, all of them together, and stand in a row in
// front of everything: the one that was pressed in the middle, the others beside it. A picture grows. A paper was folded
// twice to fit into the envelope, so it unfolds, and it is folded again when it goes back. Pulled down, they go home.
import { lies } from './above';
import { h } from './dom';
import { I } from './icons';
import { calm, run } from './clock';
import { t } from '../../lib/i18n';
import { Spring, clamp, mix, smooth } from './spring';
import { win } from './win';

export interface Thing {
  /** Where it lies. */
  from: HTMLElement;
  name: string;
  says?: string;
  src?: string;
  /** Something that was folded to fit into the envelope: how large it is, and what is written on it. */
  paper?: { w: number; h: number; page: () => HTMLElement };
  save?: () => void;
}
const GO = [23, 0.86] as const;
const HOME = [29, 0.94] as const;
interface Pic { it: Thing; el: HTMLElement; ratio: number; x: Spring; y: Spring; w: Spring; r: Spring; fold: Spring; leaves: HTMLElement[]; cover?: HTMLElement; high: number }
let shut: (() => void) | null = null;

export function show(at: number, things: Thing[]) {
  shut?.();
  at = Math.max(0, at);
  const says = h('p');
  const nth = h('small');
  const save = h('button.icon', { type: 'button', title: t('common.save'), 'aria-label': t('common.save'), html: I.save, onclick: () => pics[at].it.save?.() });
  const tools = h('div.pill', null, save);
  const root = h('div.gallery', { role: 'dialog', 'aria-label': things[at].name }, h('i.dim'), h('div.caption', null, says, nth), tools, h('button.round', { type: 'button', title: `${t('common.close')}  Esc`, 'aria-label': t('common.close'), html: I.close, onclick: () => end() }));
  let gone = false;
  /** How near one is. In a hand a picture is as wide as the window, and the next one is right behind its edge. */
  let z = 1;
  const hand = !!document.querySelector('.phone');
  const gap = hand ? 14 : 28;
  /** How far it is pulled, and how far one has gone in it when one is nearer. */
  let [px, py, ox, oy] = [0, 0, 0, 0];
  const k = new Spring(0, [22, 1]).go(1);
  const pics: Pic[] = things.map((it, i) => {
    const b = it.from.getBoundingClientRect();
    const ratio = it.paper ? it.paper.w / it.paper.h : ((it.from as HTMLImageElement).naturalWidth || 4) / ((it.from as HTMLImageElement).naturalHeight || 3);
    const page = () => h('div.paper', { style: { width: `${it.paper!.w}px`, height: `${it.paper!.h}px` } }, it.paper!.page());
    // Three times the same page, and of each only a third: that is how it can be folded.
    const leaves = it.paper ? [0, 1, 2].map((n) => h(`div.leaf.l${n}`, null, h('div.front', null, page()), h('div.back'), h('i'))) : [];
    // At first it still looks as it did in the letter, in the colours it has there.
    const own = getComputedStyle(it.from);
    const cover = it.paper ? h('div.as-file', { style: Object.fromEntries(['--ink', '--t1', '--t2', '--t3', '--hover', '--env', '--strong'].map((v) => [v, own.getPropertyValue(v)])) }, it.from.cloneNode(true) as HTMLElement) : undefined;
    const el = it.paper ? h('div.pic.folds', null, leaves, cover) : h('div.pic', null, h('img', { src: it.src, alt: it.name, draggable: false }));
    root.insertBefore(el, root.children[1]);
    it.from.style.visibility = 'hidden';
    return { it, el, ratio, leaves, cover, high: b.height, x: new Spring(b.left + b.width / 2, GO), y: new Spring(b.top + b.height / 2, GO), w: new Spring(b.width, GO), r: new Spring(9, GO), fold: new Spring(i === at ? 0 : 1, [15, 0.9]) };
  });
  pics[at].el.style.zIndex = '1';
  const look = document.querySelector('.look')!;
  look.append(root);
  look.classList.add('covered');
  const fits = (p: Pic) => (hand ? Math.min(win.w - (p.it.paper ? 16 : 0), (win.h - 210) * p.ratio) : Math.min(win.w * (p.it.paper ? 0.88 : 0.76), (win.h - (p.it.paper ? 150 : 170)) * p.ratio, p.it.paper ? p.it.paper.w * 1.3 : 1180));
  /** How near it comes when one presses it. */
  const nearer = (p: Pic) => (hand ? (p.it.paper ? 2.1 : 2.4) : Math.min(win.w - 40, Math.max(fits(p) * 1.35, p.it.paper ? p.it.paper.w * 1.25 : 1180)) / fits(p));
  const size = (p: Pic) => fits(p) * (p === pics[at] ? z : 1);
  /** How much of it doesn't fit, to each side. */
  const more = () => {
    const w = size(pics[at]);
    const edge = hand ? 0 : 40;
    return [Math.max(0, w - win.w + edge) / 2, Math.max(0, w / pics[at].ratio - win.h + edge) / 2];
  };
  function aim(now = false) {
    const wide = size(pics[at]);
    const big = z > 1.01;
    if (!two) {
      const [mx, my] = more();
      [ox, oy] = [clamp(ox, -mx, mx), clamp(oy, -my, my)];
    }
    pics.forEach((p, i) => {
      const w = i === at ? wide : fits(p) * (hand ? 1 : 0.86);
      const step = i - at;
      p.x.go(win.w / 2 + px * (step && !hand ? 0.9 : 1) + (step ? 0 : ox) + Math.sign(step) * (wide / 2 + gap + w / 2) + (step - Math.sign(step)) * (w + gap), GO);
      p.y.go(win.h / 2 - (big ? 0 : 12) + (step ? 0 : py + oy), GO);
      p.w.go(w * (step ? 1 : 1 - clamp(Math.abs(py) / 1400)), GO);
      p.r.go(p.it.paper ? 5 : hand ? clamp(Math.abs(py) / 8, 0, 16) : 12);
      p.fold.go(1);
      p.el.classList.toggle('on', !step);
      if (now) for (const s of [p.x, p.y, p.w, p.fold]) s.jump(s.to);
    });
    root.classList.toggle('big', big);
    says.textContent = pics[at].it.name;
    nth.textContent = [pics[at].it.says, pics.length > 1 ? t('look.photo.nth', { nth: at + 1, count: pics.length }) : ''].filter(Boolean).join(' · ');
    tools.hidden = !pics[at].it.save;
    run(step);
  }
  const go = (by: number) => {
    const n = clamp(at + by, 0, pics.length - 1);
    if (n === at) return;
    at = n;
    z = 1;
    ox = oy = 0;
    pics.forEach((p, i) => (p.el.style.zIndex = i === at ? '1' : ''));
    aim();
  };
  /** Nearer, there where one has pressed, and back. */
  const near = (x = win.w / 2, y = win.h / 2) => {
    const p = pics[at];
    const [rx, ry] = [(x - p.x.x) / p.w.x, (y - p.y.x) / (p.w.x / p.ratio)];
    z = z > 1.01 ? 1 : nearer(p);
    const w = size(p);
    // Where one has pressed it stays below the finger. A pointer sees as much of it as there is room for.
    [ox, oy] = z === 1 ? [0, 0] : hand ? [x - win.w / 2 - rx * w, y - win.h / 2 - (ry * w) / p.ratio] : [0, clamp(-ry, -0.5, 0.5) * 2 * more()[1]];
    aim();
  };
  /** Two fingers: what is between them stays between them. */
  let two: { d: number; z: number; x: number; y: number } | null = null;
  const touches = new Map<number, [number, number]>();
  const between = () => {
    const [a, b] = [...touches.values()];
    return { d: Math.hypot(a[0] - b[0], a[1] - b[1]) || 1, x: (a[0] + b[0]) / 2, y: (a[1] + b[1]) / 2 };
  };
  const spread = () => {
    const p = pics[at];
    const m = between();
    if (!two) return;
    const far = (two.z * m.d) / two.d;
    z = far < 1 ? 1 - (1 - far) * 0.62 : far > 5 ? 5 + (far - 5) * 0.2 : far;
    const w = size(p);
    [ox, oy] = [m.x - win.w / 2 - two.x * w, m.y - win.h / 2 - (two.y * w) / p.ratio];
    aim();
    for (const s of [p.x, p.y, p.w]) s.jump(mix(s.x, s.to, 0.8));
  };
  function end() {
    if (gone) return;
    gone = true;
    shut = null;
    off();
    removeEventListener('keydown', key, true);
    removeEventListener('resize', fit);
    root.classList.add('ends');
    k.go(0, [30, 1]);
    pics.forEach((p, i) => {
      const b = p.it.from.getBoundingClientRect();
      p.x.go(b.left + b.width / 2, HOME), p.y.go(b.top + b.height / 2, HOME), p.w.go(b.width, HOME), p.r.go(9);
      if (i === at) p.fold.go(0, [27, 1]);
    });
    if (calm()) for (const p of pics) for (const s of [p.x, p.y, p.w, p.fold]) s.jump(s.to);
    run(step);
  }
  shut = end;
  const off = lies(end);
  const step = (dt: number) => {
    k.step(dt);
    let live = !k.still(0.002);
    for (const p of pics) {
      for (const s of [p.x, p.y, p.w, p.r]) if ((s.step(dt), !s.still(0.05))) live = true;
      if (!gone && p.fold.to && k.x < 0.3 && p.fold.x < 0.01) live = true;
      else p.fold.step(dt);
      if (!p.fold.still(0.002)) live = true;
      const [w, hh] = [p.w.x, p.w.x / p.ratio];
      const s = p.el.style;
      s.transform = `translate3d(${(p.x.x - w / 2).toFixed(2)}px,${(p.y.x - hh / 2).toFixed(2)}px,0)`;
      s.width = `${w.toFixed(2)}px`;
      s.height = `${hh.toFixed(2)}px`;
      s.borderRadius = `${p.r.x.toFixed(1)}px`;
      if (!p.it.paper) continue;
      s.setProperty('--z', (w / p.it.paper.w).toFixed(4));
      // The lower third opens first, then the upper one.
      const f = p.fold.x;
      const [up, low] = [(1 - smooth(0.24, 1, f)) * 179, (1 - smooth(0, 0.78, f)) * 179];
      const flat = f > 0.996;
      p.el.classList.toggle('flat', flat);
      const squeeze = mix(p.high / Math.max(1, hh / 3), 1, clamp(k.x * 1.6));
      s.transform += ` scaleY(${squeeze.toFixed(4)})`;
      s.setProperty('--paper', smooth(0, 0.12, k.x).toFixed(3));
      p.cover!.style.transform = `scaleY(${(1 / squeeze).toFixed(4)})`;
      [up, 0, low].forEach((a, n) => {
        const l = p.leaves[n];
        l.style.transform = flat || n === 1 ? '' : `translateZ(${(n ? 1 : 2) * (a > 90 ? 1 : 0)}px) rotateX(${(n ? a : -a).toFixed(2)}deg)`;
        (l.lastElementChild as HTMLElement).style.opacity = (Math.sin((a * Math.PI) / 180) * 0.42).toFixed(3);
      });
      // It turns white while it rises, and what is written on it goes first.
      p.cover!.style.opacity = String(1 - smooth(0.05, 0.34, k.x));
      p.cover!.style.visibility = k.x > 0.35 ? 'hidden' : '';
    }
    root.style.setProperty('--k', String(clamp(k.x * (1 - clamp(Math.abs(py) / 420) * 0.75))));
    if (gone && (!live || (k.x < 0.004 && pics.every((p) => Math.abs(p.w.x - p.w.to) < 0.6 && Math.abs(p.y.x - p.y.to) < 0.6)))) {
      for (const p of pics) p.it.from.style.visibility = '';
      root.remove();
      // The next one may be open already.
      if (!look.querySelector('.gallery')) look.classList.remove('covered');
      return false;
    }
    return live;
  };
  // With the hand: sideways to the next one, down to put it back. A press goes nearer.
  let down: [number, number, number, number] | null = null;
  let way: 'x' | 'y' | null = null;
  let v = 0;
  root.addEventListener('pointerdown', (e) => {
    if (e.button || (e.target as Element).closest('a, button')) return;
    root.setPointerCapture(e.pointerId);
    touches.set(e.pointerId, [e.clientX, e.clientY]);
    if (touches.size === 2 && !way) {
      const p = pics[at];
      const m = between();
      two = { d: m.d, z, x: (m.x - p.x.x) / p.w.x, y: (m.y - p.y.x) / (p.w.x / p.ratio) };
      down = null;
      return;
    }
    if (touches.size > 1) return;
    down = [e.clientX, e.clientY, ox, oy];
    way = null;
  });
  root.addEventListener('pointermove', (e) => {
    if (touches.has(e.pointerId)) touches.set(e.pointerId, [e.clientX, e.clientY]);
    if (two) return void (touches.size === 2 && spread());
    if (!down) return;
    const big = z > 1.01;
    const [dx, dy] = [e.clientX - down[0], e.clientY - down[1]];
    if (!way && Math.hypot(dx, dy) > 6) way = Math.abs(dx) > Math.abs(dy) && !big ? 'x' : 'y';
    if (!way) return;
    v = way === 'x' ? e.movementX : e.movementY;
    const end_ = (dx > 0 && at === 0) || (dx < 0 && at === pics.length - 1);
    if (big) (ox = down[2] + dx), (oy = down[3] + dy);
    else if (way === 'x') px = end_ ? dx * 0.3 : dx;
    else (py = dy), (px = dx * 0.6);
    aim();
    for (const p of pics) if (way === 'x' || p === pics[at]) p.x.jump(mix(p.x.x, p.x.to, 0.7)), p.y.jump(mix(p.y.x, p.y.to, 0.7));
  });
  const lifts = (e: PointerEvent) => {
    touches.delete(e.pointerId);
    if (two) {
      if (touches.size) return;
      two = null;
      // Pushed together until it is small it goes back to where it was.
      if (z < 0.82) return end();
      if (z < 1.08) (z = 1), (ox = oy = 0);
      z = Math.min(5, z);
      return aim();
    }
    if (!down) return;
    const moved = way;
    down = null;
    if (!moved) {
      const el = document.elementsFromPoint(e.clientX, e.clientY).map((x) => x.closest('.pic')).find(Boolean);
      return !el ? end() : el.classList.contains('on') ? near(e.clientX, e.clientY) : go(pics.findIndex((p) => p.el === el) - at);
    }
    if (z > 1.01) return (ox += hand ? clamp(e.movementX * 6, -160, 160) : 0), (oy += hand ? clamp(v * 6, -160, 160) : 0), aim();
    if (moved === 'y' && (Math.abs(py) > 90 || Math.abs(v) > 9)) return end();
    const by = moved === 'x' && (Math.abs(px) > 90 || Math.abs(v) > 9) ? -Math.sign(px) : 0;
    px = py = 0;
    by ? (go(by), aim()) : aim();
  };
  root.addEventListener('pointerup', lifts);
  root.addEventListener('pointercancel', (e) => (touches.delete(e.pointerId), (two = down = null), (px = py = 0), z < 1.08 && ((z = 1), (ox = oy = 0)), aim()));
  let rests = 0;
  root.addEventListener('wheel', (e) => {
    e.preventDefault();
    const big = z > 1.01;
    if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) return void (big && ((oy -= e.deltaY), aim()));
    if (performance.now() < rests || Math.abs(e.deltaX) < 18) return;
    rests = performance.now() + 420;
    go(Math.sign(e.deltaX));
  }, { passive: false });
  const key = (e: KeyboardEvent) => {
    if (e.key === 'Tab' || e.ctrlKey || e.metaKey) return;
    if (e.key === 'ArrowRight' || e.key === 'j') go(1);
    else if (e.key === 'ArrowLeft' || e.key === 'k') go(-1);
    else if (z > 1.01 && e.key === 'ArrowDown') (oy -= 90), aim();
    else if (z > 1.01 && e.key === 'ArrowUp') (oy += 90), aim();
    else if (e.key === 'Enter' || e.key === '+' || e.key === '-') near();
    else if (e.key === 'Escape' || e.key === ' ') end();
    e.preventDefault();
    e.stopPropagation();
  };
  const fit = () => aim(true);
  addEventListener('keydown', key, true);
  addEventListener('resize', fit);
  aim(calm());
  if (calm()) k.jump(1);
  step(0);
}
