// A field is on its way here. What is typed until it is there is meant for it: after R those keys are words, not
// shortcuts (E would archive the letter one answers).

/** From something coming up until its field has the keyboard. Should it not get it, the keys are shortcuts again. */
const COMES_UP = 1000;

/** What is typed meanwhile; null when nothing is on its way. */
let words: string | null = null;
let last = 0;

/** Opens something one writes in. What is typed until it is there goes into it. */
export async function coming(open: () => Promise<unknown>) {
  const me = ++last;
  words ??= '';
  try {
    await open();
  } catch (e) {
    if (me === last) words = null;
    throw e;
  }
  setTimeout(() => me === last && (words = null), COMES_UP);
}

/** A key goes down. Returns whether it is taken. */
export function typedAhead(e: KeyboardEvent): boolean {
  if (words == null || e.ctrlKey || e.metaKey || e.altKey) return false;
  // Something else asks for words meanwhile, as a passphrase: they are for that.
  if ((e.target as HTMLElement | null)?.closest?.('input, textarea, select, [contenteditable]:not([contenteditable="false"])')) return false;
  const key = e.key === 'Enter' ? '\n' : e.key;
  if (key === 'Backspace') words = words.slice(0, -1);
  else if ([...key].length !== 1) return false;
  // A key held a little too long is the one that asked for it.
  else if (!e.repeat) words += key;
  e.preventDefault();
  return true;
}

/** What was typed on the way here, for the field that has the keyboard now. */
export function takeAhead(): string {
  const all = words ?? '';
  words = null;
  return all;
}
