// What one writes a few words in. Letters are written with the editor (mail/write.ts).
import { h } from '../kit/dom';

/** Only words. `hint`: what it is for, as long as there are none. */
export const field = (cls: string, hint: string, change: () => void) => {
  const el = h(`div.${cls}.blank`, { contentEditable: 'plaintext-only', spellcheck: false, 'data-hint': hint, role: 'textbox', 'aria-label': hint });
  el.addEventListener('input', () => (blank(el), change()));
  return el;
};
export const blank = (el: HTMLElement) => el.classList.toggle('blank', !el.textContent);
export const fill = (el: HTMLElement, s: string) => ((el.innerText = s), blank(el));
/** One goes on writing at its end. */
export const end = (el: HTMLElement) => {
  el.focus({ preventScroll: true });
  const s = getSelection();
  s?.selectAllChildren(el);
  s?.collapseToEnd();
};
