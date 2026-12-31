// The sheet with something on it that is not a letter: a person, something to do, settings. It has its flap on the row
// it came from, as every sheet has.
import { t } from '../../lib/i18n';
import { h } from './dom';
import { I } from './icons';
import { calm } from './clock';
import type { Box } from './liquid';
import { lies } from './bed';

export class Sheet {
  readonly inner = h('div.inner');
  readonly body = h('div.body', null, this.inner);
  readonly left = h('div.lefts');
  readonly pill = h('div.pill');
  readonly bar = h('div.bar', null, this.left, this.pill, h('button.round.close', { type: 'button', title: `${t('common.close')}  Esc`, 'aria-label': t('common.close'), html: I.close, onclick: () => this.onclose() }));
  readonly el: HTMLElement;
  private readonly bed: HTMLElement;
  row = true;
  onclose = () => {};
  constructor(cls: string, into: HTMLElement) {
    this.bed = h('div.bed', null, this.body, this.bar);
    // What goes by below the buttons fades before it gets there.
    this.body.addEventListener('scroll', () => this.bar.style.setProperty('--away', String(Math.min(1, this.body.scrollTop / 28))), { passive: true });
    this.el = h(`article.page.out-of-sight.${cls}`, null, this.bed);
    into.append(this.el);
  }
  /** `way`: from which side it comes, when one goes through the rows. */
  fill(content: (Node | null | false | undefined)[], tools: HTMLElement[] = [], way = 0) {
    this.inner.replaceChildren(...content.filter((x): x is Node => !!x));
    this.pill.replaceChildren(...tools);
    this.pill.hidden = !tools.length;
    this.body.scrollTop = 0;
    if (calm()) return;
    if (way) this.inner.animate([{ transform: `translateY(${way * 26}px)`, opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 230, easing: 'cubic-bezier(.2,.9,.25,1)' });
    else [...this.inner.children].slice(0, 7).forEach((c, i) => c.animate([{ transform: 'translateY(12px)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 300, delay: 30 + i * 26, easing: 'cubic-bezier(.2,.9,.25,1)', fill: 'backwards' }));
  }
  place = (s: Box, full: number, clear: number, tall = s.h) => lies(this.el, this.bed, s, full, tall, [this.body, this.bar], clear);
}
/** One of two: the knob turns into a drop of glass while it goes over. */
export function toggle(on: boolean, change: (on: boolean) => void, label = '') {
  const knob = h('i');
  const el = h('button.switch', { type: 'button', role: 'switch', 'aria-checked': String(on), 'aria-label': label, onclick: () => {
    on = !on;
    el.setAttribute('aria-checked', String(on));
    if (!calm()) knob.animate([{ scale: '1' }, { scale: '1.3 1.36', background: 'rgb(255 255 255 / .34)', offset: 0.3 }, { scale: '1.26 1.3', background: 'rgb(255 255 255 / .34)', offset: 0.55 }, { scale: '1' }], { duration: 380, easing: 'ease-in-out' });
    change(on);
  } }, knob);
  return el;
}
