// The same app on a phone. Nothing is missing and nothing is a second time: every piece is the one from the desk, it only
// stands somewhere else and is meant for a thumb. Where that is depends on the phone, and on how it is held (plan.ts).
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
import { begin as newcomer, drop } from '../people';
import * as boxes from '../mail/boxes';
import { hand } from '../time/hand';
import { button as sieve } from '../mail/sieve';
import { says as calendars } from '../time/which';
import { SIZE, deck } from './deck';
import { day } from './day';
import { lay, outward, plan } from './plan';
import * as stage from './stage';
import { fits, foot, look as measure, onkeys, safe } from './safe';
import { onshape, shape } from '../../lib/stores/shape.svelte';
import { page as leafed } from '../app';
import './leaf';
import { Glide, asks, pace, quiet, rubber, tick, zones, type Grip } from './touch';
import { pushed } from '../time/thumb';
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
import { carded, room } from '../kit/card';
import { legible } from '../kit/legible';
import { win } from '../kit/win';
import { t } from '../world';
import { set } from '../set';

const { at, side, list, page, time, head, open } = app;
void leafed;

// ---------- What stands somewhere else ----------

/** Where every piece came from, so that it goes back there when the window gets wide again. */
const home: [HTMLElement, ParentNode, Node | null][] = [];
const bring = (el: HTMLElement, to: ParentNode, before: Node | null = null) => (home.push([el, el.parentNode!, el.nextSibling]), to.insertBefore(el, before));
/** Where a letter lies beside the list it has a drop of its own for that. */
const [archive, archive2] = [0, 1].map(() => h('button.to-archive', { type: 'button', 'aria-label': t('threadList.archive'), onclick: () => (pick.picks() ? pick.picked().length && pick.archive() : app.archive(list.cur)) }, h('i', { html: I.archive })));
const adds = h('button.adds-one', { type: 'button', 'aria-label': t('tasks.shortcuts.newTask'), onclick: () => {
  if (app.box() === 'people') return newcomer();
  const el = list.el.querySelector<HTMLInputElement>('.add input');
  if (!el) return;
  // What can't be seen can't be written in, and it is on its way already.
  el.closest<HTMLElement>('.free')!.style.visibility = 'visible';
  el.focus({ preventScroll: true });
  list.sy.go(0, [26, 1]);
  app.wake();
} }, h('i', { html: I.plus }));
const search = h('button.round.seek', { type: 'button', 'aria-label': t('common.search'), html: I.search, onclick: () => app.go('find') });
const gear = h('button.round.gears', { type: 'button', 'aria-label': t('settings.title'), html: I.gear, onclick: () => app.go('settings') });
/** So long as some are taken, one can take all of them. */
const whole = h('button.pill.takes-all', { type: 'button', onclick: () => pick.everything() }, t('threadList.selectAll'));
const seekday = h('button.round.seek-day', { type: 'button', 'aria-label': t('common.search'), html: I.search, onclick: () => (day.open(day.home), app.go('find')) });
/** The free hours fold away, and what there is lies one below the other. */
const aslist = h('button.round.as-list', { type: 'button', 'aria-label': t('look.day.list'), 'aria-pressed': 'false', html: I.rows, onclick: () => {
  tick();
  if (at.place === 'calendar' || (day.rests && !plan.stands)) return time.list(!time.listed);
  // Half a page is for the hours. The list has all of it.
  set.list = true;
  day.to(2);
} });
time.room = () => (at.phone ? deck.free('page') - safe.top - 140 : time.view);
time.onlist = (on) => aslist.setAttribute('aria-pressed', String(on));
const titled = h('div.titled');
/** The settings are nobody's mail. Where the account stands in every other place one leaves them again. */
const out = h('button.round.way-out', { type: 'button', 'aria-label': t('common.back'), html: I.back, onclick: () => app.go(app.mailbox()) });
function heads() {
  const own = app.box() === 'settings';
  if (own === head.classList.contains('of-own')) return;
  head.classList.toggle('of-own', own);
  side.lens.dress(own ? null : titled);
  if (own) head.append(titled);
  if (calm()) return;
  // What was there gets small, and what comes gets large in the same place, as in the drops.
  const [was, is] = own ? [side.lens.at(null), out] : [out, side.lens.at(null)];
  // One that was pushed away is gone already.
  if (stage.tug.list.x < 60) was.animate([{ opacity: 1, transform: 'none', visibility: 'visible' }, { opacity: 0, transform: 'scale(.55)', visibility: 'visible' }], { duration: 130, easing: 'cubic-bezier(.5,0,.8,.6)' });
  is.animate([{ opacity: 0, transform: 'scale(.45)' }, { opacity: 1, transform: 'none' }], { duration: 330, delay: 40, easing: 'cubic-bezier(.2,1.45,.4,1)', fill: 'backwards' });
}
app.onplaces.push(() => dressed && heads());
/** Whoever looks through what was found, or takes some of it, doesn't need the keyboard any more. */
const quits = () => {
  const on = document.activeElement as HTMLElement | null;
  if (on?.matches('.finder input, .add input')) on.blur();
};
/** The longest names of places ("Boîte de réception") are said a little smaller, and without the number if that isn't enough. */
let suited = '';
let wide = 0;
const suits = () => {
  const [name, many] = [...titled.children] as HTMLElement[];
  if (!name || !wide) return;
  // One letter less to read is no reason to measure it again.
  const id = `${name.textContent} ${many?.textContent?.length ?? 0} ${wide}`;
  if (id === suited) return;
  suited = id;
  titled.classList.remove('no-number');
  const says = (x: number) => (titled.style.setProperty('--fits', x.toFixed(3)), name.scrollWidth);
  const need = says(1);
  let room = wide - (many?.textContent ? many.scrollWidth + 8 : 0);
  if (room / need < 0.84) titled.classList.add('no-number'), (room = wide);
  // Small letters stand further apart, so once doesn't have to be enough.
  for (let [x, i, has] = [1, 0, need]; has >= room && x > 0.72 && i < 4; i++) has = says((x = Math.max(0.72, (x * (room - 1)) / has)));
};
new MutationObserver(suits).observe(titled, { childList: true, subtree: true, characterData: true });
new ResizeObserver(([e]) => ((wide = Math.round(e.contentRect.width)), suits())).observe(titled);
const several = h('div.several-acts');
deck.right.add('archive', archive);
deck.right.add('adds', adds);
drop.is = deck.right.el;
deck.more.add('archive', archive2);
deck.mid.add('scales', day.scales.el);
deck.mid.add('several', several);
let dressed = false;
const scale = time.scale;
const icon = side.icon;
/** The browser's history is followed only here. */
let unfollow = () => {};
function dress() {
  dressed = true;
  // Nothing is in the drops yet, whatever was in them before.
  stood = words = '';
  unfollow = nav.start();
  app.app.classList.add('phone');
  app.app.style.setProperty('--says-add', JSON.stringify(t('onboarding.foundAdd')));
  app.app.append(deck.el);
  bring(time.el, day.el);
  deck.el.insertBefore(day.el, deck.left.el);
  titled.append(head.querySelector('.names .title')!, head.querySelector('.names .tally')!);
  side.lens.dress(titled);
  bring(side.lens.el, head, head.firstChild);
  head.prepend(out);
  head.append(search, gear, whole);
  heads();
  time.right.append(aslist, seekday);
  for (const [k, el] of [['pen', app.write], ['plus', time.new], ['send', writer.go]] as const) bring(el, deck.right.el), deck.right.add(k, el);
  bring(writer.acts, deck.pen.el), deck.pen.add('acts', writer.acts);
  bring(finder.el, deck.pen.el), deck.pen.add('finder', finder.el);
  bring(page.foot, deck.el);
  bring(reply.ear.el, page.foot);
  time.scale = day.scales;
  time.onphone = true;
  day.scales.go(time.steps.indexOf(time.views), true);
  side.icon = (p) => deck.icon(p);
  page.still = true;
  greets(true);
  list.hand(true);
  turned();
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
  for (const k of ['acts', 'finder']) deck.pen.drop(k);
  side.lens.dress(null);
  head.querySelector('.names')!.prepend(...titled.childNodes);
  head.classList.remove('of-own');
  titled.remove();
  out.remove();
  for (const [el, into, next] of home.reverse()) into.insertBefore(el, next?.parentNode === into ? next : null);
  home.length = 0;
  search.remove();
  gear.remove();
  whole.remove();
  seekday.remove();
  aslist.remove();
  deck.el.remove();
  for (const el of [head, list.el, app.empty, page.el, page.crown, page.bar, time.el, app.toast.el]) el.removeAttribute('style');
  time.scale = scale;
  time.onphone = false;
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
room.way = (from) => (at.phone && plan.side && from.closest('.deck .knob') ? outward() : null);
/** Half open on the table it has a screen above the fold and one below it, and a card stays on the one it comes out of.
    Where the keyboard lies there is none. */
room.part = (y) => {
  if (!at.phone || !plan.stands) return null;
  const below: [number, number] = [plan.mid + 6, room.low];
  return y > plan.mid && win.h - below[0] - below[1] > 240 ? below : [room.top, win.h - plan.floor + 6];
};
/** The drops stand below one another now, or beside each other. */
let stood = '';
function turned() {
  const now = `${plan.side} ${plan.pages} ${plan.stands}`;
  if (now === stood) return;
  stood = now;
  const { classList: c } = app.app;
  c.toggle('railed', !!plan.side);
  c.toggle('paged', plan.pages > 1);
  c.toggle('stands', plan.stands);
  // Where a page is narrow a letter has fewer things beside its name.
  c.toggle('brief', plan.page.w < 430);
  c.toggle('narrow', plan.page.w < 375);
  const { scales } = day;
  scales.el.classList.toggle('up', !!plan.side);
  // In a column there is little room beside each other.
  legible([...scales.el.querySelectorAll('span')], scales.el, 9.5);
  requestAnimationFrame(() => scales.at >= 0 && scales.go(scales.at, true));
  words = '';
}
let laid = '';
/** Whoever has unfolded the phone goes on where they were. What had come out of a drop has gone back into it. */
function lays() {
  measure();
  lay(at.W, at.H, stage.bent.x);
  const vars = { top: safe.top, foot: safe.bottom, 'to-left': safe.left, 'to-right': at.W - plan.right, mails: plan.list.w, page: plan.page.w };
  for (const [k, v] of Object.entries(vars)) app.app.style.setProperty(`--${k}`, `${v.toFixed(1)}px`);
  Object.assign(room, { top: safe.top + 2, low: safe.keys.to ? safe.keys.to + 10 : foot()[1], left: plan.left, right: at.W - plan.right });
  const now = `${at.W} ${at.H} ${plan.side} ${plan.pages} ${plan.stands} ${plan.right}`;
  if (now === laid) return;
  laid = now;
  if (!dressed) return;
  carded()?.shut();
  turned();
  // It is another page now, not one that is on its way.
  if (app.open.to) app.open.jump(1), app.tall.jump(1);
  day.settles(true);
}
app.small.size = () => {
  const was = dressed;
  if (at.phone || dressed || __TARGET__ === 'phone') fits();
  stage.bent.go(at.phone && shape.half ? 1 : 0);
  if (at.phone) lays();
  else Object.assign(room, { left: 0, right: 0 });
  if (at.phone === dressed) return;
  laid = '';
  at.phone ? dress() : undress();
  if (at.phone) lays();
  if (was !== dressed) calendars();
};

onshape(() => at.phone && day.unfolds(shape.angle));

// ---------- What the three drops are for right now ----------

let scene = '';
let seen = '';
let words = '';
function tell() {
  const n = pick.picked().length;
  const many = pick.picks();
  // Beside the mail the day is only there. Whoever wants more of it than that is in the calendar.
  day.settles();
  const { home } = day;
  // The ruler has to be out of the way before anything else comes to where it was.
  const cal = day.k.to > home ? day.k.x > home + 0.36 || calm() : scene === 'calendar' && day.k.x > home + 0.62;
  const { other } = app;
  const letter = open.to && !other && page.letter;
  const talks = letter && !page.foot.classList.contains('none');
  const now = cal ? 'calendar' : many ? 'several' : writer.on && other ? 'write' : other && open.to ? 'sheet' : letter ? (talks ? 'letter' : 'read') : app.box() === 'find' ? 'find' : 'list';
  const wide = talks && !cal && reply.el.classList.contains('on');
  const two = plan.pages > 1;
  /** All of them stand in one line, and what one writes in needs it. */
  const lone = !plan.side && !two;
  const id = `${now} ${wide} ${app.box()} ${many && n} ${two} ${plan.side} ${home}`;
  for (const el of [archive, archive2]) app.putter(el, many ? pick.written() : page.letter ? [page.letter] : []);
  if (id === words) return;
  words = id;
  const deeper = ['list', 'find', 'letter', 'read', 'sheet'];
  const way = deeper.indexOf(now) >= 0 && deeper.indexOf(scene) >= 0 ? Math.sign(deeper.indexOf(now) - deeper.indexOf(scene)) : 0;
  scene = now;
  app.app.dataset.scene = now;
  // Beside the list a letter is shut where it lies, and what one can do everywhere stays where it was.
  const open_ = two && (letter || now === 'sheet');
  const box = app.box();
  const list_ = box === 'todo' || box === 'people' ? 'adds' : 'pen';
  adds.setAttribute('aria-label', t(box === 'people' ? 'contacts.newContact' : 'tasks.shortcuts.newTask'));
  deck.want = open_ && now !== 'several' && now !== 'calendar' ? (box === 'find' ? 'back' : 'places') : { calendar: 'mail', several: 'close', write: 'close', sheet: 'back', letter: 'back', read: 'back', find: 'back', list: 'places' }[now];
  deck.look(-way);
  const right = { calendar: 'plus', several: 'archive', write: 'send', sheet: 'pen', letter: two ? list_ : 'archive', read: two ? list_ : 'archive', find: 'pen', list: list_ }[now];
  deck.right.turn(right);
  deck.right.el.classList.toggle('push', right !== 'archive');
  deck.more.turn('archive');
  deck.mid.turn({ calendar: 'scales', several: 'several' }[now as 'several'] ?? '');
  if (now === 'several') quits();
  deck.pen.turn({ write: 'acts', find: 'finder' }[now as 'find'] ?? '');
  deck.tall = now === 'several' ? 236 : 190;
  // The one who writes has the whole line. In a column nobody is in the way of that.
  const line = wide && !plan.side;
  deck.l.go(line && lone ? 0 : 1);
  deck.r.go(line || (now === 'find' && lone) ? 0 : 1);
  deck.x.go(two && letter && !many && !cal && !line ? 1 : 0);
  deck.m.go(cal || many ? 1 : 0);
  deck.p.go(now === 'write' || now === 'find' ? 1 : 0);
  deck.foot.list.go(now === 'find' ? 1 : 0);
  deck.foot.page.go(now === 'write' || now === 'letter' || (now === 'find' && !two) ? 1 : 0);
  day.shown.go(now === 'calendar' ? 1 : now === 'several' || (lone ? now === 'letter' || now === 'write' || now === 'find' : !plan.side && now === 'find') ? 0 : 1);
  page.foot.classList.toggle('here', now === 'letter');
  if (many) whole.textContent = n < list.letters.filter((r) => r.kind === 'letter').length ? t('threadList.selectAll') : t('look.pick.none');
  several.classList.toggle('none', !n);
  deck.right.el.classList.toggle('none', many && !n);
  if (many) several.replaceChildren(h('b', null, `${n}`), ...([['later', t('look.later'), (el: HTMLElement) => pick.later(el)], ['shelf', t('threadList.move'), (el: HTMLElement) => pick.move(el)], ['dot', pick.waits() ? t('phone.read') : t('phone.unread'), () => pick.unread()], ['trash', t('common.delete'), () => pick.archive('trash')]] as const).map(([i, name, f]) => h('button.several-act', { type: 'button', onclick: (e: Event) => f(e.currentTarget as HTMLElement) }, h('i', { html: I[i] }), h('span', null, name))));
}
deck.back.addEventListener('click', () => (open.to && plan.pages < 2 ? app.shut() : app.go(app.mailbox())));
deck.close.addEventListener('click', () => (pick.picks() ? pick.clear() : writer.puts()));
deck.mail.addEventListener('click', () => day.to(day.home));
deck.places.addEventListener('click', () => places(deck.left.el));
day.strip.addEventListener('click', () => day.to(2));
day.el.querySelector('.grab')!.addEventListener('click', () => day.half && day.to(2));
app.small.calendar = (on) => day.k.to === (on ? 2 : day.home) || day.open(on ? 2 : day.home);
app.small.seen = () => day.k.to > 0;
app.small.spot = (d, m) => day.spot(d, m);
app.small.gulp = () => day.gulp();
app.small.turn = (r, way) => stage.turn(r, way);
app.small.tell = () => at.phone && tell();
app.small.pen = () => deck.last();
app.small.long = () => deck.long();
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
  const by = low - (plan.floor - 44);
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
  stage.raise(!foot.contains('here') || plan.pages > 1 ? 12 : reply.el.classList.contains('on') ? 12 + Math.max(0, parseFloat(reply.el.style.height) - SIZE) + (reply.ear.el.classList.contains('on') ? 52 : 0) : quick.childElementCount ? 62 : 12);
  const live = stage.draw();
  mouth.draw();
  pieces.draw();
  if (asked && asked !== page.letter) (asked = null), (page.inner.style.minHeight = '');
  else if (asked && day.k.to <= day.home) lowers();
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
  const low = safe.keys.to ? safe.keys.to + 10 : foot()[1];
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
// The day is pulled up out of its drop, and down again by its head. Out of the column, and out of a page of its own, it
// comes to the side.
zones.push({ on: '.next-up, .grab, .day-sheet header, .day-sheet .days', pull: (f, way) => {
  const aside = way === 'x' && (day.rests || (!!plan.side && !f.el.closest('.days')));
  return aside ? day.pull('x') : way === 'y' && !(day.rests && !plan.stands) && day.pull();
} });

zones.push({
  on: '.day-sheet .field, .day-sheet .long, .day-sheet .days',
  ...pushed(() => day.pull()),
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
  leaves: mouth.shuts,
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
/** A place that is no mailbox is pushed away to the right, and what comes back is where one was before. */
const backs = (): Grip => {
  const x = stage.tug.list;
  const two = plan.pages > 1;
  let far = false;
  const arms = (on: boolean) => {
    if (on === far) return;
    far = on;
    out.classList.toggle('on', on);
    tick();
  };
  const lets = (goes: boolean) => {
    far = false;
    out.classList.remove('on');
    app.wake();
    // Beside another page there is nowhere it could go.
    if (!goes || two || calm()) return x.go(0, [27, 0.84]), void (goes && app.go(app.mailbox()));
    x.go(at.W * 0.62, [24, 1]);
    after(110, () => {
      // What has gone doesn't come by once more while the next place comes in.
      list.fill([]);
      app.go(app.mailbox());
      x.jump(-34).go(0, [24, 0.94]);
      app.wake();
    });
  };
  return {
    move: (p) => (x.jump(p.dx < 0 ? rubber(p.dx, 60) : two ? rubber(p.dx, 44) : p.dx * 0.72), arms(p.dx > 96), app.wake()),
    end: (p) => lets(p.dx > 96 || p.vx > 520),
    stop: () => lets(false),
  };
};
/** The letter lies where the list was. Beside it the list goes on as before. */
const covered = () => open.to && plan.pages < 2;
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
    if (covered()) return null;
    const r = f.el.closest('.list') ? list.find(f.y) : null;
    if (way === 'x') return r?.letter && !pick.picks() ? pull.grip(r) : r?.look?.leaves && f.dx < 0 ? puts(r) : f.dx > 0 && !app.isMail(app.box()) && !pick.picks() ? backs() : null;
    quits();
    if (!open.to) list.leave();
    if (r?.letter && f.el.closest('.face') && pick.picks()) return pick.paint(r);
    mouth.at(f.x);
    return letters.grip();
  },
  hold: (f) => {
    glows();
    const r = f.el.closest('.list') ? list.find(f.y) : null;
    if (!r || f.el.closest('.finder, input')) return null;
    if (r.letter && f.el.closest('.face')) return pick.paint(r);
    const menu = () => (list.take(r), asks(f));
    return r.letter && day.half && (!open.to || plan.pages > 1) ? lift(r, f, menu) : menu();
  },
});
addEventListener('pointerup', () => (glows(), at.phone && !open.to && after(160, () => open.to || open.x > 0.01 || at.place === 'calendar' || pick.picks() || list.leave())));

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
// Every message of a letter has a menu of its own.
zones.push({ on: '.page .said[data-message] > header', hold: (f) => asks(f) });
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
  if (!r?.letter || !((e.target as Element).closest('.face') || pick.picks())) return;
  e.stopImmediatePropagation();
  pick.tap(r);
  tick();
}, true);
for (const el of [time.field, time.long]) el.addEventListener('click', (e) => at.phone && !(e.target as Element).closest('input') && hand.tap(e.target as Element, e.clientX, e.clientY));
// Whoever sends what they have written hasn't put the keyboard away before: it goes when the letter does.
addEventListener('mousedown', (e) => at.phone && (e.target as Element).closest('.deck, .card') && !(e.target as Element).closest('input, textarea, [contenteditable]') && e.preventDefault(), true);
void pace;
void sieve;
