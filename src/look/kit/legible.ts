// Nobody can be sure of a word that is cut off, and what is long in one language is short in another. As long as one of
// these words has no room, all of them get smaller, half a pixel at a time.
const words = document.createRange();
/** Half a pixel too much is enough for the end of a word to go, and that isn't in the whole numbers. */
const cut = (el: HTMLElement) => (words.selectNodeContents(el), words.getBoundingClientRect().width > el.getBoundingClientRect().width + 0.02);
/** `on` gets the size as `--of`, and nothing when there is room for all of them as they are. */
export function legible(all: HTMLElement[], on: HTMLElement, least: number) {
  on.style.removeProperty('--of');
  if (!all.length) return;
  for (let s = parseFloat(getComputedStyle(all[0]).fontSize); s > least && all.some(cut); ) on.style.setProperty('--of', `${(s -= 0.5)}px`);
}
