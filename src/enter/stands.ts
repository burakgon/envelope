/**
 * A page outside the app is an ordinary one: longer than the window, it scrolls as a whole (src/web/page.css). The styles
 * could see for themselves that one is there (`:has`), but they stay when the app has taken its place, and then everything
 * in it would be looked through again at every change.
 */
let there = 0;
const tell = (n: number) => document.documentElement.classList.toggle('outside', (there += n) > 0);
export function stands(el: HTMLElement) {
  // Above the app, where somebody signs in again, it is only a part of the page.
  if (el.parentElement?.id !== 'app') return;
  tell(1);
  return { destroy: () => tell(-1) };
}
