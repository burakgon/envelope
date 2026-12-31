// What one does with a letter one has read: answer whoever wrote it, answer everybody who has it, pass it on. The three
// stand below every letter. The one that is pressed becomes the line in which one writes (reply.ts), and that becomes the
// button again.
import { at } from '../app';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { clamp } from '../kit/spring';
import { set } from '../set';
import { t } from '../world';

export type Way = 'reply' | 'all' | 'forward';
const WAYS: Way[] = ['reply', 'all', 'forward'];
const WORDS = { reply: t('threadList.reply'), all: t('settings.general.replyAll'), forward: t('threadList.forward') };
/** Where there is no room for more than that. */
const SHORT = { ...WORDS, all: t('threadList.tabAll') };

/** How large such a button is, as the styles have it: its height, what is around its word at least, its sign with the gap
    behind it, the type, and what is between two of them. */
interface Cut { high: number; pad: number; sign: number; font: string; gap: number }
const MOUSE: Cut = { high: 40, pad: 30, sign: 25, font: '560 14px', gap: 8 };
const HAND: Cut = { high: 44, pad: 34, sign: 26, font: '560 15px', gap: 8 };
const PHONE: Cut = { high: 54, pad: 27, sign: 28, font: '580 16px', gap: 8 };
const cut = () => (at.phone ? PHONE : at.broad ? HAND : MOUSE);

const pen = document.createElement('canvas').getContext('2d')!;
const known = new Map<string, number>();
function long(word: string, font: string) {
  const key = `${font} ${word}`;
  let w = known.get(key);
  if (w === undefined) {
    pen.font = `${font} 'Inter Variable', system-ui, sans-serif`;
    known.set(key, (w = Math.ceil(pen.measureText(word).width) + 1));
  }
  return w;
}

class Replies {
  onpress = (_: Way) => {};
  readonly one = Object.fromEntries(WAYS.map((w) => [w, h('button.replies-one', { type: 'button', title: `${WORDS[w]}  ${{ reply: 'R', all: 'A', forward: 'F' }[w]}`, 'aria-label': WORDS[w], onclick: () => this.onpress(w) }, h('i', { html: { reply: I.reply, all: I.replies, forward: I.forward }[w] }), h('span', null, WORDS[w]))])) as Record<Way, HTMLElement>;
  readonly el = h('div.replies', { role: 'group', 'aria-label': WORDS.reply }, ...WAYS.map((w) => this.one[w]));
  /** One more, so long as there is room for it: what one could say. */
  private more: HTMLElement | null = null;
  private wanted = false;
  private wide = 0;
  /** What the words were chosen for. */
  private last = '';
  /** One of them is the line one writes in. Until it is back they stay as they are. */
  private held = false;
  constructor() {
    this.one.all.hidden = true;
    new ResizeObserver(([e]) => ((this.wide = e.contentRect.width), this.fits())).observe(this.el);
    // Until its letters are here every word is as wide as in another type.
    void document.fonts.ready.then(() => (known.clear(), (this.last = ''), this.fits()));
  }
  get high() {
    return cut().high;
  }
  /** What answering is if nobody says anything else. */
  get main(): Way {
    return set.all && !this.one.all.hidden ? 'all' : 'reply';
  }
  of(all: boolean | null) {
    return this.one[all && !this.one.all.hidden ? 'all' : all === false ? 'reply' : this.main];
  }
  /** Whether there is anybody else who has it. */
  many(on: boolean) {
    this.one.all.hidden = !on;
    this.fits();
  }
  beside(el: HTMLElement) {
    this.more = el;
    this.el.append(el);
  }
  /** That one, if it is wanted and there is no room for it here. Then it is among everything else one can do. */
  get left() {
    return this.wanted && this.more?.hidden ? this.more : null;
  }
  offers(on: boolean) {
    this.wanted = on;
    this.fits();
  }
  /** Nobody can be sure of a word that is cut off. First the long one gets short, then the others are only their signs, and
      in the end one of them is only among everything else one can do. */
  private fits() {
    const { main, wide, more } = this;
    if (!wide || this.held) return;
    const c = cut();
    const id = `${wide} ${main} ${this.one.all.hidden} ${this.wanted} ${c.font}`;
    if (id === this.last) return;
    this.last = id;
    const word = (s: string) => c.pad + long(s, c.font);
    const full = (s: string) => word(s) + c.sign;
    let some = WAYS.filter((w) => !this.one[w].hidden);
    const need = (how: number) => some.reduce((n, w) => n + (how < 2 ? full((how ? SHORT : WORDS)[w]) : w !== main ? c.high : how < 3 ? full(SHORT[w]) : word(SHORT[w])), c.gap * (some.length - 1));
    const best = () => [0, 1, 2, 3].find((how) => need(how) <= wide);
    let how = best();
    if (how === undefined && some.length > 1) (some = some.filter((w) => w !== 'forward')), (how = best());
    how ??= 3;
    for (const w of WAYS) {
      const el = this.one[w];
      el.classList.toggle('main', w === main);
      el.classList.toggle('only-sign', how > 1 && w !== main);
      el.classList.toggle('only-word', how > 2 && w === main);
      el.classList.toggle('no-room', !some.includes(w));
      el.lastElementChild!.textContent = (how ? SHORT : WORDS)[w];
    }
    if (more) more.hidden = !this.wanted || need(how) + c.gap + c.high > wide;
  }
  /** `k`: how much of the line there is already, or still. It covers the others, and it is the one it was made of. `null`: all of them are here. */
  gives(k: number | null, from: HTMLElement) {
    this.held = k !== null;
    for (const el of this.el.children as unknown as Iterable<HTMLElement>) {
      const o = k === null ? 1 : el === from ? 0 : clamp(1 - k * 2.6);
      el.style.opacity = o === 1 ? '' : o.toFixed(3);
      el.classList.toggle('out-of-sight', o === 0);
    }
    if (!this.held) this.fits();
  }
}
export const replies = new Replies();
