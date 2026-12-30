// Everything one presses with the thumb: three drops of glass at the bottom. They never go anywhere. To the left is where
// one is, or where one came from; in the middle what one most likely wants next; to the right what one is here to do. What
// is in them changes with what is above them.
import * as app from '../app';
import { draw, h, type Own } from '../kit/dom';
import { I } from '../kit/icons';
import { calm, now, run } from '../kit/clock';
import { Spring, clamp, mix } from '../kit/spring';
import type { Box } from '../kit/liquid';
import type { Place } from '../side';
import { formatCount } from '../../lib/i18n';
import { t } from '../world';
import { safe } from './safe';

export const SIZE = 54;
export const GAP = 8;
export const EDGE = 14;
const ICONS: Partial<Record<Place, Own>> = { inbox: I.inbox, later: I.clock, starred: I.stars, sent: I.sent, archive: I.box, folder: I.folder, todo: I.todo, people: I.humans, find: I.search, settings: I.gear, calendar: I.mail };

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
  readonly mid = new Slot('mid');
  readonly right = new Slot('right');
  readonly el = h('div.deck', null, h('i.dusk'), this.left.el, this.mid.el, this.right.el);
  /** How much of the two at the sides is there. What is in the middle takes their room. */
  readonly l = new Spring(1, [30, 0.84]);
  readonly r = new Spring(1, [30, 0.84]);
  readonly m = new Spring(1, [32, 0.9]);
  /** Its upper edge. */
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
  private shown: Place | '' = '';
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
  private show(p: Place) {
    if (p === this.shown) return;
    const first = !this.shown;
    this.shown = p;
    draw(this.icon_, ICONS[p] ?? I.inbox);
    if (!first && !calm()) this.icon_.animate([{ transform: 'scale(.5)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 260, easing: 'cubic-bezier(.2,1.5,.4,1)' });
  }
  /** What is in the left one. */
  look(way = 0) {
    if (this.lent) return;
    this.show(app.box());
    this.left.turn(this.want, way);
  }
  count(unread: number) {
    this.un.textContent = unread ? formatCount(unread) : '';
  }
  step(dt: number) {
    for (const s of [this.l, this.r, this.m]) s.step(dt);
    return ![this.l.still(0.001), this.r.still(0.001), this.m.still(0.001)].every(Boolean);
  }
  /** Where the one in the middle is. */
  middle(): Box {
    const x = EDGE + this.l.x * (SIZE + GAP);
    return { x, y: this.y, w: app.at.W - x - EDGE - this.r.x * (SIZE + GAP), h: SIZE, r: SIZE / 2 };
  }
  /** Whoever writes in a card doesn't need them: they stay below the keyboard. */
  stays = false;
  place() {
    const { W, H } = app.at;
    const low = Math.max(safe.bottom - 8, 12);
    const keys = this.stays ? 0 : safe.keys.x;
    this.y = H - mix(low, 10, clamp(keys / 80)) - keys - SIZE;
    const b = this.middle();
    const here = this.aside;
    const away = here * 26;
    const put = (el: HTMLElement, x: number, w: number, k: number, from: number) => {
      const s = el.style;
      s.transform = `translate3d(${x.toFixed(2)}px,${(this.y + away).toFixed(2)}px,0) translateX(${((1 - k) * from).toFixed(2)}px) scale(${mix(0.3, 1, k).toFixed(4)})`;
      s.width = `${w.toFixed(1)}px`;
      s.opacity = k > 0.999 && !here ? '' : String(clamp(k * 1.5 - 0.3) * (1 - here));
      s.visibility = k < 0.05 || here > 0.98 ? 'hidden' : '';
    };
    put(this.left.el, EDGE, SIZE, this.l.x, -18);
    put(this.right.el, W - EDGE - SIZE, SIZE, this.r.x, 18);
    put(this.mid.el, b.x, b.w, this.m.x, 0);
    const s = this.el.style;
    s.setProperty('--l', `${b.x.toFixed(1)}px`);
    s.setProperty('--r', `${(W - b.x - b.w).toFixed(1)}px`);
    s.setProperty('--low', `${(H - this.y - SIZE - away).toFixed(1)}px`);
  }
}
export const deck = new Deck();
