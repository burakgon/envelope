// What was just done, and the way back. One at a time; the same thing done again only counts up.
import { t } from '../../lib/i18n';
import { h } from './dom';
import { after } from './clock';
import { I } from './icons';

export class Toast {
  readonly el = h('div.toast', { role: 'status' });
  private stop = () => {};
  private kind = '';
  private n = 0;
  private words = h('span');
  private back = h('button', { type: 'button' }, t('common.undo'), h('kbd', null, 'Z'));
  /** The same, but for more than one has touched. */
  private more = h('button.also', { type: 'button', hidden: true });
  /** What stays until it is read goes when one says so. */
  private off = h('button.put-by', { type: 'button', title: t('toasts.dismiss'), 'aria-label': t('toasts.dismiss'), html: I.close, hidden: true });
  private does = () => {};
  private read = () => {};
  /** How long one can take it back. */
  ms = 5200;
  onundo = () => {};
  /** The pointer has come to it. One that only lies there where it comes up doesn't count. */
  private on = false;
  constructor() {
    this.el.append(this.words, this.more, this.back, this.off);
    this.el.addEventListener('pointermove', (e) => e.pointerType === 'mouse' && (e.movementX || e.movementY) && (this.on = true));
    this.el.addEventListener('pointerleave', () => (this.on = false));
    this.off.addEventListener('click', () => (this.shut(), this.read()));
    this.more.addEventListener('click', () => this.does());
    this.back.addEventListener('click', () => this.onundo());
  }
  /** `read`: it stays until one puts it away, and this is told. */
  say(kind: string, words: (n: number) => string, undo = true, ms = this.ms, more?: [string, () => void], read?: () => void) {
    this.stop();
    const same = kind === this.kind && this.el.classList.contains('on');
    this.n = same ? this.n + 1 : 1;
    this.kind = kind;
    this.words.textContent = words(this.n);
    this.back.hidden = !undo;
    this.more.hidden = !more;
    this.off.hidden = !read;
    this.el.classList.toggle('bare', !undo && !more && !read);
    if (read) this.read = read;
    if (more) (this.more.textContent = more[0]), (this.does = more[1]);
    if (same) this.words.animate([{ transform: 'translateY(-5px)', opacity: 0.3 }, { transform: 'none', opacity: 1 }], { duration: 220, easing: 'cubic-bezier(.2,.9,.25,1)' });
    this.el.classList.add('on');
    this.goes(ms);
  }
  /** It goes after a while, but not from under the hand that wants to take something back. */
  private goes(ms: number) {
    this.stop();
    this.stop = after(ms, () => (this.on || this.el.contains(document.activeElement) ? this.goes(900) : this.shut()));
  }
  /** One of them has been taken back. */
  less(words: (n: number) => string) {
    this.n = Math.max(1, this.n - 1);
    this.words.textContent = words(this.n);
    this.goes(this.ms);
  }
  shut() {
    this.stop();
    this.on = false;
    this.el.classList.remove('on');
  }
}
