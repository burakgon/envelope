// The places. The pane has its flap on the one that is open.
import { draw, h, type Own } from './kit/dom';
import { I } from './kit/icons';
import { Flap } from './kit/flap';
import { calm } from './kit/clock';
import { face } from './kit/face';
import { Lens } from './kit/lens';
import { Seg } from './kit/seg';
import { beside, t, today, you } from './world';
import { formatCount, type MessageKey } from '../lib/i18n';

/** `alone`: a window of its own, where there are no places. */
export type Place = 'alone' | 'inbox' | 'later' | 'starred' | 'drafts' | 'sent' | 'archive' | 'spam' | 'trash' | 'folder' | 'calendar' | 'todo' | 'people' | 'find' | 'settings';
const ALL: [Place, MessageKey, Own, string][] = [
  ['inbox', 'mailbox.inbox', I.inbox, 'G I'],
  ['later', 'look.later', I.clock, 'G L'],
  ['starred', 'mailbox.starred', I.stars, 'G S'],
  ['drafts', 'mailbox.drafts', I.drafts, 'G D'],
  ['sent', 'mailbox.sent', I.sent, 'G T'],
  ['archive', 'mailbox.archive', I.box, 'G A'],
  ['spam', 'mailbox.junk', I.junk, 'G !'],
  ['trash', 'mailbox.trash', I.bin, 'G #'],
  ['folder', 'sidebar.folders', I.folder, 'G O'],
];
const MORE: typeof ALL = [
  ['todo', 'look.todo', I.todo, 'G K'],
  ['people', 'search.people', I.humans, 'G P'],
];
const OWN: typeof ALL = [['settings', 'settings.title', I.cog, ',']];
export const ORDER: Place[] = ['find', ...ALL.map((x) => x[0]), 'calendar', ...MORE.map((x) => x[0]), 'settings'];
/** Those with a lid: it opens for what is on its way, and falls shut on it. */
const lids = (p: Place) => p === 'archive' || p === 'trash';
export class Side {
  /** The two halves of the app. They stand above everything else, because each of them is a whole one. */
  readonly two = new Seg([[h('i', { html: I.mail }), h('span', null, t('sidebar.modeMail'))], [h('i', { html: I.calendar(today.getDate()) }), h('span', null, t('sidebar.modeCalendar'))]], (i) => (i ? this.onplace('calendar') : this.onmail()), 0);
  readonly flap = new Flap();
  readonly lens = new Lens();
  readonly ways = new Map<Place, HTMLElement>();
  readonly counts = new Map<Place, HTMLElement>();
  readonly find = h('button.find', { type: 'button', title: `${t('common.search')}  /`, 'aria-label': t('common.search'), onclick: () => this.onplace('find') }, h('i', { html: I.search }), h('span', null, t('common.search')), h('kbd', null, '/'));
  readonly me = h('button.me', { type: 'button', onclick: () => this.onme() });
  /** Something about the app itself that one can do right now: a newer one is here. */
  readonly news = h('div.anew', { hidden: true });
  readonly el: HTMLElement;
  on: Place = 'inbox';
  /** Only the icons. */
  rail = false;
  w = 216;
  onplace = (_: Place) => {};
  /** Back to the letters, wherever one was. */
  onmail = () => {};
  onme = () => {};
  constructor() {
    this.renamed();
    const way = ([id, says, icon, key]: (typeof ALL)[number]) => {
      const name = t(says);
      const n = h('small');
      const el = h('button.way', { type: 'button', title: `${name}  ${key}`, 'aria-label': name, 'data-way': id, onclick: () => this.onplace(id) }, h('i', { html: icon }), h('span', null, name), n);
      this.ways.set(id, el);
      this.counts.set(id, n);
      return el;
    };
    this.ways.set('find', this.find);
    this.ways.set('calendar', this.two.button(1));
    this.two.el.classList.add('two-ways');
    // The day of the month is a part of its sign.
    this.two.button(1).setAttribute('aria-label', t('sidebar.modeCalendar'));
    this.el = h('nav.side', null, this.lens.el, this.two.el, this.find, ...ALL.map(way), h('div.gap'), ...MORE.map(way), h('div.space'), this.news, ...OWN.map(way), this.me);
  }
  /** One's own name, or one's picture, is another one. */
  renamed() {
    this.me.title = you.name;
    this.me.replaceChildren(face('you', 26), h('span', null, h('b', null, you.name)), h('i.icon', { html: I.more }));
  }
  /** `part`: how much of it is here, while it comes. */
  tells(it: { name: string; says: string; does: string; icon: Own; part: number | null; go: () => void; away: () => void } | null) {
    const was = !this.news.hidden;
    this.news.hidden = !it;
    this.el.classList.toggle('newer', !!it);
    if (it) {
      this.news.style.setProperty('--k', String(it.part ?? 0));
      this.news.classList.toggle('comes', it.part !== null);
      this.news.replaceChildren(
        h('button.way', { type: 'button', title: `${it.says}. ${it.does}`, onclick: it.go }, h('i', { html: it.icon }), h('span', null, h('b', null, it.name), h('small', null, it.does))),
        h('button.icon', { type: 'button', title: t('updates.dismiss'), 'aria-label': t('updates.dismiss'), html: I.close, hidden: it.part !== null, onclick: it.away }));
    }
    if (was === !!it) return;
    if (it && !calm()) this.news.animate([{ transform: 'translateY(14px)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 420, easing: 'cubic-bezier(.2,1.2,.35,1)' });
    // What stands below it has moved, and the flap may lie on that.
    this.go(this.on, true);
  }
  /** Midnight has gone by. */
  turnDay() {
    draw(this.two.button(1).querySelector('i')!, I.calendar(today.getDate()));
  }
  size(rail: boolean, w: number) {
    this.rail = rail;
    this.w = w;
    this.el.classList.toggle('rail', rail);
    this.el.style.width = `${w}px`;
    this.two.el.classList.toggle('up', rail);
    this.lens.size(rail);
  }
  icon = (p: Place) => this.ways.get(this.row(p))!.querySelector('i')!;
  /** In a low window there is no room for all of them. What has no row lies among the folders. */
  row = (p: Place): Place => (this.ways.get(p)!.offsetParent ? p : 'folder');
  /** The folders have one row together. It says which one is open. */
  name(p: Place, name: string) {
    const el = this.ways.get(p)!.querySelector('span')!;
    if (el.textContent === name) return;
    el.textContent = name;
    if (!calm()) el.animate([{ transform: 'translateY(8px)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 240, easing: 'cubic-bezier(.2,.9,.25,1)' });
  }
  go(p: Place, now = false) {
    this.on = p;
    const row = this.row(p);
    for (const [id, el] of this.ways) el.classList.toggle('on', id === row);
    this.two.go(p === 'calendar' ? 1 : p === 'todo' || p === 'people' || p === 'settings' ? -1 : 0, now);
    const el = this.ways.get(row)!;
    const cal = p === 'calendar';
    const [dx, dy] = cal ? [this.two.el.offsetLeft, this.two.el.offsetTop] : [0, 0];
    const x = cal ? dx + el.offsetLeft - 2 : this.rail ? 8 : 10;
    const at = { x, y: this.el.offsetTop + dy + el.offsetTop - (cal ? 2 : 0), w: this.w - x + 1, h: el.offsetHeight + (cal ? 4 : 0), r: cal ? (this.rail ? 16 : 18) : 10 };
    this.flap.go(() => at, now);
  }
  private has = new Map<Place, number>();
  count(p: Place, n: number) {
    const el = this.counts.get(p);
    if (!el || (this.has.get(p) ?? 0) === n) return;
    const up = n > (this.has.get(p) ?? 0);
    this.has.set(p, n);
    el.textContent = n ? formatCount(n) : '';
    // On a narrow side the number is all of it that is written there.
    const way = el.parentElement!;
    way.setAttribute('aria-label', beside(way.children[1].textContent!, n ? formatCount(n) : ''));
    el.animate([{ transform: `translateY(${up ? 7 : -7}px)`, opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 260, easing: 'cubic-bezier(.2,.9,.25,1)' });
  }
  private lid: Animation | undefined;
  /** Something has just fallen into it. */
  gulp(p: Place) {
    const i = this.icon(p);
    if (lids(p)) this.lid?.cancel();
    i.animate([{ transform: 'none' }, { transform: 'translateY(2px) scale(1.1, .9)', offset: 0.3 }, { transform: 'translateY(-1.5px) scale(.96, 1.06)', offset: 0.62 }, { transform: 'none' }], { duration: 340, easing: 'ease-out' });
    if (lids(p)) i.querySelector('.lid')?.animate([{ transform: 'rotate(-26deg) translate(-1px,-2.5px)' }, { transform: 'rotate(4deg)', offset: 0.6 }, { transform: 'none' }], { duration: 320, easing: 'ease-in' });
  }
  /** It opens, because something is on its way. */
  gape(p: Place) {
    if (!lids(p)) return;
    this.lid?.cancel();
    this.lid = this.icon(p).querySelector('.lid')?.animate([{ transform: 'none' }, { transform: 'rotate(-26deg) translate(-1px,-2.5px)' }], { duration: 110, easing: 'ease-out', fill: 'forwards' });
  }
  /** It went past. */
  shut() {
    this.lid?.reverse();
    this.lid = undefined;
  }
}
