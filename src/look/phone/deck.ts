// Everything one presses with the thumb: three drops of glass. They never go anywhere. The first leads everywhere, or to
// where one came from; in the middle what one most likely wants next; the last what one is here to do. What is in them changes
// with what is above them. They stand beside each other at the foot, or below the clock where the clock has a column.
import * as app from '../app';
import { draw, h, type Own } from '../kit/dom';
import { I } from '../kit/icons';
import { calm, now, run } from '../kit/clock';
import { Spring, clamp, mix } from '../kit/spring';
import type { Box } from '../kit/liquid';
import type { Place } from '../side';
import { formatCount } from '../../lib/i18n';
import { t } from '../world';
import { plan } from './plan';
import { safe } from './safe';

export const SIZE = 54;
export const GAP = 8;
export const EDGE = 14;
/** So much one of them takes, with what is between it and the next. */
const EACH = SIZE + GAP;
const ICONS: Partial<Record<Place | 'all', Own>> = { all: I.places, inbox: I.inbox, later: I.clock, starred: I.stars, drafts: I.drafts, sent: I.sent, archive: I.box, spam: I.junk, trash: I.bin, folder: I.folder, todo: I.todo, people: I.humans };

/** One of the drops. What was in it gets small, and what comes gets large in the same place. */
export class Slot {
  readonly el: HTMLElement;
  at = '';
  private all = new Map<string, HTMLElement>();
  constructor(cls: string) {
    this.el = h(`div.knob.${cls}`);
  }
  add(key: string, el: HTMLElement) {
    this.all.set(key, el);
    el.classList.add('in-knob');
    this.el.append(el);
    return el;
  }
  drop(key: string) {
    this.all.get(key)?.classList.remove('in-knob', 'on');
    this.all.delete(key);
    if (this.at === key) this.at = '';
  }
  get = (key: string) => this.all.get(key);
  turn(key: string, way = 0) {
    if (key === this.at) return;
    const [was, is] = [this.all.get(this.at), this.all.get(key)];
    this.at = key;
    was?.classList.remove('on');
    is?.classList.add('on');
    if (calm()) return;
    const x = way * 16;
    was?.animate([{ opacity: 1, transform: 'none', visibility: 'visible' }, { opacity: 0, transform: `translateX(${-x}px) scale(.55)`, visibility: 'visible' }], { duration: 130, easing: 'cubic-bezier(.5,0,.8,.6)' });
    is?.animate([{ opacity: 0, transform: `translateX(${x}px) scale(.45)` }, { opacity: 1, transform: 'none' }], { duration: 330, delay: 40, easing: 'cubic-bezier(.2,1.45,.4,1)', fill: 'backwards' });
  }
}

class Deck {
  readonly left = new Slot('left');
  /** One more, where there is room for it: what one does with the letter that lies open beside the list. */
  readonly more = new Slot('more');
  readonly mid = new Slot('mid');
  /** What one writes in. It is as long as its page, whatever the others do. */
  readonly pen = new Slot('quill');
  readonly right = new Slot('right');
  readonly el = h('div.deck', null, h('i.dusk'), this.left.el, this.more.el, this.mid.el, this.pen.el, this.right.el);
  /** How much of each is there. What is in the middle takes the room of the others. */
  readonly l = new Spring(1, [30, 0.84]);
  readonly r = new Spring(1, [30, 0.84]);
  readonly x = new Spring(0, [30, 0.84]);
  readonly m = new Spring(1, [32, 0.9]);
  readonly p = new Spring(0, [32, 0.9]);
  /** Where the drops stand in a column the foot of a page is free, unless one writes there. */
  readonly foot = { list: new Spring(0, [30, 1]), page: new Spring(0, [30, 1]) };
  /** The upper edge of what stands at the foot. */
  y = 0;
  /** 1: it has made room for what is below it. */
  aside = 0;
  private icon_ = h('i');
  readonly places = h('button.places', { type: 'button', 'aria-label': t('look.deck.places'), 'aria-haspopup': 'menu' }, this.icon_);
  private un = h('small');
  readonly mail = h('button.to-mail', { type: 'button', 'aria-label': t('look.deck.mail') }, h('i', { html: I.mail }), this.un);
  readonly back = h('button.go-back', { type: 'button', 'aria-label': t('common.back') }, h('i', { html: I.back }));
  readonly close = h('button.shuts', { type: 'button', 'aria-label': t('common.close') }, h('i', { html: I.close }));
  /** Something is on its way to a place one isn't in: for a moment the drop is that place. */
  private lent: { p: Place; until: number } | null = null;
  constructor() {
    this.left.add('places', this.places);
    this.left.add('mail', this.mail);
    this.left.add('back', this.back);
    this.left.add('close', this.close);
  }
  private shown: Place | 'all' | '' = '';
  /** What the left one is for right now. */
  want = 'places';
  icon(p: Place): HTMLElement {
    this.lent = { p, until: now() + 950 };
    this.show(p);
    this.left.turn('places');
    run(this.wait);
    return this.icon_;
  }
  private wait = () => {
    if (this.lent && now() < this.lent.until) return true;
    this.lent = null;
    this.look();
    return false;
  };
  private show(p: Place | 'all') {
    if (p === this.shown) return;
    const first = !this.shown;
    this.shown = p;
    draw(this.icon_, ICONS[p] ?? I.inbox);
    if (!first && !calm()) this.icon_.animate([{ transform: 'scale(.5)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 260, easing: 'cubic-bezier(.2,1.5,.4,1)' });
  }
  /** What is in the left one. */
  look(way = 0) {
    if (this.lent) return;
    this.show('all');
    this.left.turn(this.want, way);
  }
  count(unread: number) {
    this.un.textContent = unread ? formatCount(unread) : '';
  }
  step(dt: number) {
    const all = [this.l, this.r, this.x, this.m, this.p, this.foot.list, this.foot.page];
    for (const s of all) s.step(dt);
    return !all.every((s) => s.still(0.001));
  }
  /** The first of them, the last one, and the one more. */
  private first = (): Box => (plan.side ? this.at_(plan.rail.top) : this.at_(this.y, plan.left + EDGE));
  last = (): Box => (plan.side ? this.at_(this.y) : this.at_(this.y, plan.right - EDGE - SIZE));
  private other = (): Box => (plan.side ? this.at_(plan.rail.top + this.l.x * EACH) : this.at_(this.y, plan.page.x + plan.page.w - EDGE - SIZE - this.beside * EACH));
  /** Whether the last of them stands on the page with the letter, too. */
  private get beside() {
    return plan.pages > 2 ? 0 : this.r.x;
  }
  private at_ = (y: number, x = plan.rail.x - SIZE / 2): Box => ({ x, y, w: SIZE, h: SIZE, r: SIZE / 2 });
  /** Where the one in the middle is: the folded day, or what one can do instead. */
  middle(): Box {
    if (plan.side) {
      const y = plan.rail.top + (this.l.x + this.x.x) * EACH;
      return { ...this.at_(y), h: this.y + SIZE - this.r.x * EACH - y };
    }
    const x = plan.left + EDGE + this.l.x * EACH;
    // Unfolded it belongs to the mail on the left page.
    const end = plan.pages > 1 ? plan.list.x + plan.list.w - EDGE : plan.right - EDGE - this.r.x * EACH;
    return { ...this.at_(this.y, x), w: end - x };
  }
  /** The line at the foot of a page. */
  line(of: 'list' | 'page'): Box {
    if (!plan.side && (plan.pages < 2 || of === 'list')) return this.middle();
    const { x, w } = plan[of];
    return { ...this.at_(this.y, x + EDGE), w: w - 2 * EDGE - (plan.side ? 0 : (this.beside + this.x.x) * EACH) };
  }
  /** How long it is below a letter once everything has come to rest. */
  long() {
    const { page, pages, side, left, right } = plan;
    if (!side && pages < 2) return right - left - 2 * EDGE - (this.l.to + this.r.to) * EACH;
    return page.w - 2 * EDGE - (side ? 0 : ((pages > 2 ? 0 : this.r.to) + this.x.to) * EACH);
  }
  /** How long it is in the column, what one can do instead of the day. It stands close to the thumb. */
  tall = SIZE;
  private hub(): Box {
    const b = this.middle();
    if (!plan.side) return b;
    const h = Math.min(b.h, this.tall);
    return { ...b, y: b.y + b.h - h, h };
  }
  /** Down to where one sees what is on a page. */
  free = (of: 'list' | 'page') => (plan.side ? mix(plan.rail.low, this.y, this.foot[of].x) : this.y);
  /** Whoever writes in a card doesn't need them: they stay below the keyboard. */
  stays = false;
  place() {
    const { H } = app.at;
    const { side, page } = plan;
    const keys = this.stays ? 0 : safe.keys.x;
    this.y = mix(plan.rail.low, H - 10, clamp(keys / 80)) - keys - SIZE;
    const here = side ? 0 : this.aside;
    const away = here * 26;
    const put = (el: HTMLElement, b: Box, k: number, from: number) => {
      const s = el.style;
      const off = ((1 - k) * from).toFixed(2);
      s.transform = `translate3d(${b.x.toFixed(2)}px,${(b.y + away).toFixed(2)}px,0) translate(${side ? 0 : off}px,${side ? off : 0}px) scale(${mix(0.3, 1, k).toFixed(4)})`;
      s.width = `${b.w.toFixed(1)}px`;
      s.height = `${b.h.toFixed(1)}px`;
      s.opacity = k > 0.999 && !here ? '' : String(clamp(k * 1.5 - 0.3) * (1 - here));
      const gone = k < 0.05 || here > 0.98;
      s.visibility = gone ? 'hidden' : '';
      el.classList.toggle('out-of-sight', gone);
    };
    put(this.left.el, this.first(), this.l.x, -18);
    put(this.more.el, this.other(), this.x.x, side ? -18 : 18);
    put(this.right.el, this.last(), this.r.x, 18);
    const hub = this.hub();
    put(this.mid.el, hub, this.m.x, 0);
    // Beside the keyboard there is room for one of several: the one that is chosen.
    this.mid.el.classList.toggle('squeezed', !!side && hub.h < 130);
    put(this.pen.el, this.line(this.pen.at === 'finder' ? 'list' : 'page'), this.p.x, 0);
    const b = this.line('page');
    const s = this.el.style;
    s.setProperty('--px', `${page.x.toFixed(1)}px`);
    s.setProperty('--pw', `${page.w.toFixed(1)}px`);
    s.setProperty('--l', `${(b.x - page.x).toFixed(1)}px`);
    s.setProperty('--r', `${(page.x + page.w - b.x - b.w).toFixed(1)}px`);
    s.setProperty('--low', `${(H - this.y - SIZE - away).toFixed(1)}px`);
  }
}
export const deck = new Deck();
