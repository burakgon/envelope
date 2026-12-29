// The same app on a phone. Nothing is missing and nothing is a second time: every piece is the one from the desk, it only
// stands somewhere else and is meant for a thumb.
import { follows } from './back';
import * as app from '../app';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { after, calm } from '../kit/clock';
import { clamp } from '../kit/spring';
import { nav } from '../../lib/stores/nav.svelte';
import { reply, writer } from '../mail/desks';
import { finder } from '../mail/find';
import { pull } from '../mail/later';
import * as pick from '../mail/pick';
import * as boxes from '../mail/boxes';
import { hand } from '../time/hand';
import { button as sieve } from '../mail/sieve';
import { says as calendars } from '../time/which';
import { deck } from './deck';
import { day } from './day';
import * as stage from './stage';
import { fits, look as measure, onkeys, safe } from './safe';
import { page as leafed } from '../app';
import './leaf';
import { Glide, pace, quiet, rubber, tick, zones, type Grip } from './touch';
import { places } from './places';
import { greets } from './around';
import { choose, roll } from './roll';
import * as mouth from './mouth';
import * as pieces from './piece';
import { lift } from './lift';
import './insight';
import { Spring, mix } from '../kit/spring';
import { run } from '../kit/clock';
import type { Row } from '../mail/list';
import { EDGE, SIZE } from './deck';
import { carded, room } from '../kit/card';
import { t } from '../world';
import { set } from '../set';

const { at, side, list, page, time, head, open } = app;
void leafed;

// ---------- What stands somewhere else ----------

/** Where every piece came from, so that it goes back there when the window gets wide again. */
const home: [HTMLElement, ParentNode, Node | null][] = [];
const bring = (el: HTMLElement, to: ParentNode, before: Node | null = null) => (home.push([el, el.parentNode!, el.nextSibling]), to.insertBefore(el, before));
const archive = h('button.to-archive', { type: 'button', 'aria-label': t('threadList.archive'), onclick: () => (pick.picked().length ? pick.archive() : app.archive(list.cur)) }, h('i', { html: I.archive }));
const adds = h('button.adds-one', { type: 'button', 'aria-label': t('tasks.shortcuts.newTask'), onclick: () => {
  const el = list.el.querySelector<HTMLInputElement>('.add input');
  if (!el) return;
  // What can't be seen can't be written in, and it is on its way already.
  el.closest<HTMLElement>('.free')!.style.visibility = 'visible';
  el.focus({ preventScroll: true });
  list.sy.go(0, [26, 1]);
  app.wake();
} }, h('i', { html: I.plus }));
const search = h('button.round.seek', { type: 'button', 'aria-label': t('common.search'), html: I.search, onclick: () => app.go('find') });
/** So long as some are taken, one can take all of them. */
const whole = h('button.pill.takes-all', { type: 'button', onclick: () => pick.everything() }, t('threadList.selectAll'));
const seekday = h('button.round.seek-day', { type: 'button', 'aria-label': t('common.search'), html: I.search, onclick: () => (day.open(0), app.go('find')) });
/** The free hours fold away, and what there is lies one below the other. */
const aslist = h('button.round.as-list', { type: 'button', 'aria-label': t('look.day.list'), 'aria-pressed': 'false', html: I.rows, onclick: () => {
  tick();
  if (at.place === 'calendar') return time.list(!time.listed);
  // Half a page is for the hours. The list has all of it.
  set.list = true;
  day.to(2);
} });
time.room = () => (at.phone ? at.H - safe.top - 210 : time.view);
time.onlist = (on) => aslist.setAttribute('aria-pressed', String(on));
const titled = h('div.titled');
const several = h('div.several-acts');
deck.right.add('archive', archive);
deck.right.add('adds', adds);
deck.mid.add('scales', day.scales.el);
deck.mid.add('several', several);
let dressed = false;
const scale = time.scale;
const icon = side.icon;
/** The browser's history is followed only here. */
let unfollow = () => {};
function dress() {
  dressed = true;
  unfollow = nav.start();
  app.app.classList.add('phone');
  app.app.style.setProperty('--says-add', JSON.stringify(t('onboarding.foundAdd')));
  app.app.append(deck.el);
  bring(time.el, day.el);
  deck.el.insertBefore(day.el, deck.left.el);
  titled.append(head.querySelector('.names .title')!, head.querySelector('.names .tally')!);
  side.lens.dress(titled);
  bring(side.lens.el, head, head.firstChild);
  head.append(search, whole);
  time.right.append(aslist, seekday);
  for (const [k, el] of [['pen', app.write], ['plus', time.new], ['send', writer.go]] as const) bring(el, deck.right.el), deck.right.add(k, el);
  bring(writer.acts, deck.mid.el), deck.mid.add('acts', writer.acts);
  bring(finder.el, deck.mid.el), deck.mid.add('finder', finder.el);
  bring(page.foot, deck.el);
  bring(reply.ear.el, page.foot);
  time.scale = day.scales;
  time.steps = [1, 3, 7];
  day.scales.go([1, 3, 7].indexOf(time.views), true);
  side.icon = (p) => deck.icon(p);
  page.still = true;
  greets(true);
  list.hand(true);
  day.fresh(true, at.place === 'calendar');
  time.wide(at.place === 'calendar' ? set.few : 1, at.place === 'calendar', true);
  anew();
}
/** A letter that is open is written down once more, the way it stands here. One goes on reading where one was. */
function anew() {
  const l = page.letter;
  if (!l || !open.to) return;
  const b = page.body;
  const far = b.scrollTop / Math.max(1, b.scrollHeight - b.clientHeight);
  const { still } = page;
  page.still = true;
  page.show(l);
  page.still = still;
  requestAnimationFrame(() => (b.scrollTop = far * (b.scrollHeight - b.clientHeight)));
}
function undress() {
  dressed = false;
  follows();
  unfollow();
  app.app.classList.remove('phone');
  for (const k of ['pen', 'plus', 'send']) deck.right.drop(k);
  for (const k of ['acts', 'finder']) deck.mid.drop(k);
  side.lens.dress(null);
  head.querySelector('.names')!.prepend(...titled.childNodes);
  for (const [el, into, next] of home.reverse()) into.insertBefore(el, next?.parentNode === into ? next : null);
  home.length = 0;
  search.remove();
  whole.remove();
  seekday.remove();
  aslist.remove();
  deck.el.remove();
  for (const el of [head, list.el, app.empty, page.el, page.crown, page.bar, time.el, app.toast.el]) el.removeAttribute('style');
  time.scale = scale;
  time.steps = [3, 7];
  time.off = { x: 0, y: 0 };
  time.under_ = 0;
  time.weekH = 60;
  side.icon = icon;
  page.still = false;
  greets(false);
  list.part = null;
  list.under = 0;
  list.hand(false);
  day.fresh(false);
  if (at.place === 'calendar') time.wide(set.views, true, true);
  anew();
}
room.beside = () => at.phone && quiet(900);
app.small.size = () => {
  const was = dressed;
  if (at.phone || dressed) fits(at.phone);
  if (at.phone) measure(), app.app.style.setProperty('--top', `${safe.top}px`), app.app.style.setProperty('--foot', `${safe.bottom}px`);
  Object.assign(room, at.phone ? { top: safe.top + 2, low: safe.keys.to ? safe.keys.to + 10 : Math.max(10, safe.bottom - 14) } : { top: 10, low: 10 });
  if (at.phone === dressed) return;
  at.phone ? dress() : undress();
  if (was !== dressed) calendars();
};

// ---------- What the three drops are for right now ----------

let scene = '';
let seen = '';
let words = '';
function tell() {
  const n = pick.picked().length;
  // The ruler has to be out of the way before anything else comes to where it was.
  const cal = day.k.to > 0 ? day.k.x > 0.36 || calm() : day.k.x > 0.62;
  const { other } = app;
  const letter = open.to && !other && page.letter;
  const talks = letter && !page.foot.classList.contains('none');
  const now = cal ? 'calendar' : n ? 'several' : writer.on && other ? 'write' : other && open.to ? 'sheet' : letter ? (talks ? 'letter' : 'read') : app.box() === 'find' ? 'find' : 'list';
  const wide = talks && !cal && reply.el.classList.contains('on');
  const id = `${now} ${wide} ${app.box()} ${n}`;
  if (id === words) return;
  words = id;
  const deeper = ['list', 'find', 'letter', 'read', 'sheet'];
  const way = deeper.indexOf(now) >= 0 && deeper.indexOf(scene) >= 0 ? Math.sign(deeper.indexOf(now) - deeper.indexOf(scene)) : 0;
  scene = now;
  app.app.dataset.scene = now;
  deck.want = { calendar: 'mail', several: 'close', write: 'close', sheet: 'back', letter: 'back', read: 'back', find: 'back', list: 'places' }[now];
  deck.look(-way);
  deck.right.turn({ calendar: 'plus', several: 'archive', write: 'send', sheet: 'pen', letter: 'archive', read: 'archive', find: 'pen', list: app.box() === 'todo' ? 'adds' : 'pen' }[now]);
  deck.right.el.classList.toggle('push', now !== 'letter' && now !== 'read' && now !== 'several');
  deck.mid.turn({ calendar: 'scales', several: 'several', write: 'acts', find: 'finder' }[now as 'find'] ?? '');
  deck.l.go(wide ? 0 : 1);
  deck.r.go(wide || now === 'find' ? 0 : 1);
  deck.m.go(['calendar', 'several', 'write', 'find'].includes(now) ? 1 : 0);
  day.shown.go(['list', 'sheet', 'read', 'calendar'].includes(now) ? 1 : 0);
  page.foot.classList.toggle('here', now === 'letter');
  if (n) whole.textContent = n < list.letters.filter((r) => r.kind === 'letter').length ? t('threadList.selectAll') : t('look.pick.none');
  if (n) several.replaceChildren(h('b', null, `${n}`), ...([['later', t('look.later'), (el: HTMLElement) => pick.later(el)], ['shelf', t('threadList.move'), (el: HTMLElement) => pick.move(el)], ['dot', pick.waits() ? t('phone.read') : t('phone.unread'), () => pick.unread()], ['trash', t('common.delete'), () => pick.archive('trash')]] as const).map(([i, name, f]) => h('button.several-act', { type: 'button', onclick: (e: Event) => f(e.currentTarget as HTMLElement) }, h('i', { html: I[i] }), h('span', null, name))));
}
deck.back.addEventListener('click', () => (open.to ? app.shut() : app.go(app.box() === 'find' ? app.mailbox() : 'inbox')));
deck.close.addEventListener('click', () => (pick.picked().length ? pick.clear() : writer.puts()));
deck.mail.addEventListener('click', () => day.to(0));
deck.places.addEventListener('click', () => places(deck.left.el));
day.strip.addEventListener('click', () => day.to(2));
day.el.querySelector('.grab')!.addEventListener('click', () => day.half && day.to(2));
app.small.calendar = (on) => day.k.to === (on ? 2 : 0) || day.open(on ? 2 : 0);
app.small.seen = () => day.k.to > 0;
app.small.spot = (d, m) => day.spot(d, m);
app.small.gulp = () => day.gulp();
app.small.turn = (r, way) => stage.turn(r, way);
app.small.tell = () => at.phone && tell();
app.small.pen = () => ({ x: at.W - EDGE - SIZE, y: deck.y, w: SIZE, h: SIZE, r: SIZE / 2 });
app.small.roll = roll;
app.small.choose = choose;
app.small.mine = () => (day.k.to > 0 ? null : pieces.mine());
page.piece = (l) => (at.phone ? pieces.piece(l, () => app.small.ask(page.inner.querySelector('.ask')!)) : null);
/** The letter stands higher than it could by itself, so long as the day is below it. */
let asked: typeof page.letter = null;
const lowers = () => {
  asked = null;
  const b = page.body;
  const from = b.scrollTop;
  const high = [...page.inner.children].reduce((m, x) => Math.max(m, (x as HTMLElement).offsetTop + (x as HTMLElement).offsetHeight), 0) + parseFloat(getComputedStyle(page.inner).paddingBottom);
  const to = Math.min(from, Math.max(0, high - at.H));
  const k = new Spring(0, [24, 1]).go(1);
  const end = () => (asked || (page.inner.style.minHeight = ''), false);
  if (calm() || to === from) return void ((b.scrollTop = to), end());
  run((dt) => ((b.scrollTop = mix(from, to, k.step(dt))), !k.still(0.002) || end()));
};
/** The day comes up below the letter, and what one has pressed stays in sight above it. */
app.small.ask = (el) => {
  if (day.k.to > 0) return false;
  app.about(page.letter);
  time.at.jump(time.at.to);
  day.open(1);
  tick();
  const b = page.body;
  const r = el.getBoundingClientRect();
  const low = Math.min(r.bottom, r.top + 90);
  const by = low - (day.mid - 44);
  if (by > 0) {
    const from = b.scrollTop;
    const k = new Spring(0, [21, 1]).go(1);
    page.inner.style.minHeight = `${from + by + b.clientHeight}px`;
    asked = page.letter;
    calm() ? (b.scrollTop = from + by) : run((dt) => ((b.scrollTop = mix(from, from + by, k.step(dt))), !k.still(0.002)));
  }
  return true;
};
/** What one could answer in two words, once one has asked for that. */
const quick = page.foot.querySelector('.quick')!;
app.small.draw = () => {
  tell();
  follows();
  if (seen !== `${app.lens} ${boxes.sifts()}`) (seen = `${app.lens} ${boxes.sifts()}`), calendars();
  deck.count(boxes.unread('inbox'));
  // What one is told stands above whatever is highest there.
  const { classList: foot } = page.foot;
  stage.raise(!foot.contains('here') ? 12 : reply.el.classList.contains('on') ? 12 + Math.max(0, parseFloat(reply.el.style.height) - SIZE) + (reply.ear.el.classList.contains('on') ? 52 : 0) : quick.childElementCount ? 62 : 12);
  const live = stage.draw();
  mouth.draw();
  pieces.draw();
  if (asked && asked !== page.letter) (asked = null), (page.inner.style.minHeight = '');
  else if (asked && !day.k.to) lowers();
  return live;
};
app.also.push((dt) => {
  if (!at.phone) return;
  const a = deck.step(dt);
  const b = day.step(dt);
  const c = stage.step(dt);
  day.shown.step(dt);
  return a || b || c || !day.shown.still(0.002);
});
let typing = false;
onkeys(() => {
  if (!at.phone) return;
  if (safe.keys.to && !typing) (typing = true), (deck.stays = !!carded()?.free);
  else if (!safe.keys.to && safe.keys.x < 1) (typing = false), (deck.stays = false);
  // A sheet one writes in stands above the keyboard.
  const low = safe.keys.to ? safe.keys.to + 10 : Math.max(10, safe.bottom - 14);
  if (low !== room.low) (room.low = low), carded()?.fit();
  app.wake();
});

// ---------- The finger ----------

const next = (by: number) => {
  const all = list.letters.filter((r) => r.kind === 'letter');
  const i = all.indexOf(list.cur!);
  return i < 0 ? null : all[i + by] ?? null;
};
/** Something that opens something: one can stay on it, go on to what one wants, and let go there. */
const slides = (el: HTMLElement): Grip => {
  el.click();
  let on: HTMLElement | null = null;
  return {
    move: (f) => {
      const it = document.elementFromPoint(f.x, f.y)?.closest<HTMLElement>('.card .item, .card [data-slide]') ?? null;
      if (it === on) return;
      on = it;
      if (it) tick(4), it.dispatchEvent(new PointerEvent('pointermove'));
    },
    end: () => on?.click(),
  };
};
const opens = (el: Element) => el.closest<HTMLElement>('[aria-haspopup]');
zones.push({
  on: '[aria-haspopup]:not(.next-up)',
  hold: (f) => slides(opens(f.el)!),
  pull: (f) => (opens(f.el)!.closest('.deck') ? slides(opens(f.el)!) : null),
});
// What stands in a sheet as a line of its own goes away to the left, as a letter does.
zones.push({ on: '.note [data-takes]', pull: (f, way) => {
  if (way !== 'x' || f.dx > 0) return null;
  const el = f.el.closest<HTMLElement>('[data-takes]')!;
  const x = new Spring(0, [30, 0.8]);
  const step = (dt: number) => ((el.style.transform = `translateX(${x.step(dt).toFixed(1)}px)`), !x.still(0.1) || ((el.style.transform = ''), false));
  return {
    move: (p) => {
      const far = x.x < -88;
      x.jump(p.dx > 0 ? 0 : p.dx);
      el.style.transform = `translateX(${x.x.toFixed(1)}px)`;
      el.style.opacity = String(1 - clamp((-x.x - 40) / 150, 0, 0.7));
      if (far !== x.x < -88) tick();
    },
    end: (p) => {
      if (x.x < -88 || (p.vx < -600 && x.x < -20)) return void el.dispatchEvent(new Event('takes'));
      el.style.opacity = '';
      x.go(0);
      run(step);
    },
  };
} });
// The day is pulled up out of its drop, and down again by its head.
zones.push({ on: '.next-up, .grab, .day-sheet header, .day-sheet .days', pull: (f, way) => way === 'y' && day.pull() });

const hours = new Glide({
  get: () => (time.month ? time.top.x * time.rowH(1) : time.listed ? time.ly.x : time.sy.x),
  set: (y, over) => {
    if (time.month) return void (time.top.jump(y / time.rowH(1)), (time.sy.v = 0), app.wake());
    if (time.listed) return time.roll(y + (over ? rubber(over, 260) : 0));
    time.sy.jump(y + (over ? rubber(over, 260) : 0));
    app.wake();
  },
  max: () => (time.month ? 1e6 : time.max),
  to: () => (time.month ? time.top.to * time.rowH(1) : time.listed ? time.ly.to : time.sy.to),
});
zones.push({
  on: '.day-sheet .field, .day-sheet .long, .day-sheet .days',
  // Whoever touches what moves stops it. A day above it is meant.
  down: (f) => hours.hold() && !f.el.closest('.days'),
  pull: (f, way) => {
    if (time.month) {
      if (way === 'x') return null;
      const from = time.top.x;
      const g: Grip = {
        move: (p) => (time.top.jump(from - p.dy / time.rowH(1)), app.wake()),
        end: (p) => (time.top.go(Math.round(time.top.x - (p.vy * 0.16) / time.rowH(1)), [16, 1]), app.wake()),
      };
      return g;
    }
    if (way === 'y') return f.dy > 0 && (time.listed ? time.ly : time.sy).x < 1 && !f.el.closest('.days') ? day.pull() : hours.grip();
    if (time.listed && !f.el.closest('.days')) return null;
    // Sideways one goes from day to day. A week goes as a whole.
    const n = time.n.to;
    const from = time.at.x;
    const own = time.day;
    const wide = time.dw + (n < 2 ? 24 : 0);
    const week = f.el.closest('.days') && n < 2 ? 7 : 1;
    return {
      move: (p) => time.slide(from - (p.dx / wide) * week * time.per),
      end: (p) => {
        const go = -(p.dx + p.vx * 0.16) / wide;
        const by = n > 4 ? 7 * (Math.abs(go) > 1.6 ? Math.sign(go) : 0) : n > 1 ? Math.round(go) : week * clamp(Math.round(go * (week > 1 ? 1.4 : 1.3)), -1, 1);
        const to = Math.round(from) + by;
        time.at.go(to, [22, 0.98]);
        time.at.v = clamp((-p.vx / wide) * week * time.per, -18, 18);
        const d = n < 2 ? to : n > 4 ? own + by : clamp(time.day, to, to + n - 1);
        time.show(d);
        time.at.go(to);
      },
    };
  },
  hold: (f) => {
    if (!f.el.closest('.field, .long')) return null;
    if (!time.listed) return hand.take(f.x, f.y, f.el);
    // There is no hour to pull it to here. So it says what else one can do with it.
    if (!f.el.closest('.ev')) return null;
    f.el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: f.x, clientY: f.y }));
    return { move: slide(f.y), end: () => sliding?.click() };
  },
  pinch: () => {
    if (at.place !== 'calendar') return null;
    time.list(false);
    const l0 = time.month ? 3 : [1, 3, 7].indexOf(time.n.to === 5 ? 7 : time.n.to);
    let l = l0;
    return {
      move: (by) => time.zoom((l = clamp(l0 - Math.log2(by) * 1.7, 0, 3))),
      end: () => {
        const to = Math.round(l);
        time.month = false;
        if (to === 3) time.far(true);
        else {
          time.z.go(0);
          time.scale.go(to);
          time.look_(to);
        }
        app.wake();
      },
    };
  },
});

// A letter that has just come is pushed back into its drop, or left alone by touching anything else.
zones.push({ on: '.card:has(.comes-in)', pull: (f, way) => {
  if (way === 'y' && f.dy > 0) app.small.hush();
} });
addEventListener('pointerdown', (e) => at.phone && !(e.target as Element).closest('.comes-in') && app.small.hush(), true);

// The list
const letters = new Glide({
  get: () => list.sy.x,
  set: (y, over) => (list.sy.jump(y + (over > 0 ? rubber(over, 420) : 0)), mouth.pull(over < 0 ? -over : 0), app.wake()),
  max: () => list.max,
  to: () => list.sy.to,
  let: (over) => mouth.let_(over),
});
let glows = () => {};
/** What lies on top and is no letter is put away to the left. */
const puts = (r: Row): Grip => ({
  move: (p) => (r.dx.jump(p.dx > 0 ? rubber(p.dx, 60) : p.dx), app.wake()),
  end: (p) => {
    if (r.dx.x > -96 && !(p.vx < -600 && r.dx.x < -20)) return void (r.dx.go(0), app.wake());
    r.look!.leaves!();
    r.dx.go(-at.W, [20, 1]);
    after(calm() ? 0 : 130, app.again);
    app.wake();
  },
});
zones.push({
  on: '.list, .mail > .empty, .head',
  down: (f) => {
    const moved = letters.hold();
    glows();
    const r = f.el.closest('.list') && !open.to ? list.find(f.y) : null;
    if (r && !moved) glows = after(60, () => open.to || list.take(r));
    return moved && !f.el.closest('.head button');
  },
  pull: (f, way) => {
    glows();
    if (open.to) return null;
    const r = f.el.closest('.list') ? list.find(f.y) : null;
    if (way === 'x') return r?.letter && !pick.picked().length ? pull.grip(r) : r?.look?.leaves && f.dx < 0 ? puts(r) : null;
    // Whoever looks through what was found doesn't need the keyboard any more.
    const on = document.activeElement as HTMLElement | null;
    if (on?.matches('.finder input, .add input')) on.blur();
    list.leave();
    if (r?.letter && f.el.closest('.face') && pick.picked().length) return pick.paint(r);
    mouth.at(f.x);
    return letters.grip();
  },
  hold: (f) => {
    glows();
    const r = f.el.closest('.list') ? list.find(f.y) : null;
    if (!r || f.el.closest('.finder, input')) return null;
    if (r.letter && f.el.closest('.face')) return pick.paint(r);
    const asks = () => (list.take(r), f.el.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: f.x, clientY: f.y })));
    if (r.letter && day.half && !open.to) return lift(r, f, asks);
    asks();
    return { move: slide(f.y), end: () => sliding?.click() };
  },
});
let sliding: HTMLElement | null = null;
/** The finger that has asked for a menu goes on into it. */
const slide = (y0: number) => {
  sliding = null;
  return (f: { x: number; y: number }) => {
    if (Math.abs(f.y - y0) < 14 && !sliding) return;
    const it = document.elementFromPoint(f.x, f.y)?.closest<HTMLElement>('.card .item, .card [data-slide]') ?? null;
    if (it === sliding) return;
    sliding = it;
    it?.dispatchEvent(new PointerEvent('pointermove'));
  };
};
addEventListener('pointerup', () => (glows(), at.phone && !open.to && after(160, () => open.to || open.x > 0.01 || at.place === 'calendar' || pick.picked().length || list.leave())));

// What lies open
/** Where one was in it when the finger came down: only from there it goes on beyond. */
let began = { top: true, end: true };
/** So far beyond the end the next one opens. */
const FAR = 108;
const sheet = () => (app.other ? app.other.el.querySelector<HTMLElement>('.body') : page.body);
const reads = new Glide({
  get: () => sheet()?.scrollTop ?? 0,
  set: (y, over) => {
    const b = sheet();
    if (b) b.scrollTop = y;
    stage.tug.y.jump(over < 0 ? rubber(-over, 620, 0.72) : 0);
    stage.tug.up.jump(over > 0 ? rubber(over, 420, 0.6) : 0);
    const { onward } = stage;
    const on = over > FAR && began.end && !app.other;
    if (on !== !!onward.k.to) {
      const r = on ? next(1) : null;
      if (r) (onward.row = r), tick();
      if (r || !on) onward.k.go(on ? 1 : 0);
    }
    app.wake();
  },
  max: () => { const b = sheet(); return b ? Math.max(0, b.scrollHeight - b.clientHeight) : 0; },
  let: (over, v) => {
    const { tug } = stage;
    if (began.top && (over < -96 || (over < -12 && v < -620))) return tug.y.go(0, [27, 1]), app.shut(), true;
    const r = !app.other && began.end && over > FAR ? next(1) : null;
    if (r) return stage.onward.k.jump(0), app.show(r, 1), true;
    stage.onward.k.go(0);
    return false;
  },
});
zones.push({
  on: (el) => open.to && !!el.closest('.page') && !el.closest('.bar button'),
  down: () => {
    const b = sheet();
    if (b) began = { top: b.scrollTop < 12, end: b.scrollHeight - b.clientHeight - b.scrollTop < 24 };
    return reads.hold();
  },
  pull: (f, way) => {
    if (way === 'y') return (document.activeElement as HTMLElement | null)?.closest('.reply') && (document.activeElement as HTMLElement).blur(), reads.grip();
    if (f.dx < 0 && !f.el.closest('[data-sideways]')) return null;
    return {
      move: (p) => (stage.tug.x.jump(p.dx > 0 ? p.dx * 0.72 : rubber(p.dx, 120)), stage.tug.y.jump(clamp(p.dx, 0, 220) * 0.3), app.wake()),
      end: (p) => {
        const goes = p.dx > 96 || p.vx > 520;
        for (const s of [stage.tug.x, stage.tug.y]) s.go(0, goes ? [26, 1] : [27, 0.84]);
        if (goes) app.shut();
        app.wake();
      },
    };
  },
  pinch: () => {
    if (app.other || !page.letter) return null;
    let last = 1;
    return { move: (by) => { const s = Math.log2(by / last); if (Math.abs(s) > 0.32) (last = by), page.squeeze.by(s > 0 ? -1 : 1), tick(); }, end: () => {} };
  },
});
list.el.addEventListener('click', (e) => {
  if (!at.phone) return;
  const r = list.find(e.clientY);
  if (!r?.letter || !((e.target as Element).closest('.face') || pick.picked().length)) return;
  e.stopImmediatePropagation();
  pick.tap(r);
  tick();
}, true);
for (const el of [time.field, time.long]) el.addEventListener('click', (e) => at.phone && !(e.target as Element).closest('input') && hand.tap(e.target as Element, e.clientX, e.clientY));
// Whoever sends what they have written hasn't put the keyboard away before: it goes when the letter does.
addEventListener('mousedown', (e) => at.phone && (e.target as Element).closest('.deck, .card') && !(e.target as Element).closest('input, textarea, [contenteditable]') && e.preventDefault(), true);
// The phone has a menu of its own for a long touch. Ours is there already.
addEventListener('contextmenu', (e) => {
  if (!at.phone || !e.isTrusted || (e as PointerEvent).pointerType === 'mouse' || (e.target as Element).closest('input, [contenteditable], .selectable')) return;
  e.preventDefault();
  e.stopImmediatePropagation();
}, true);
void pace;
void sieve;
