const KEEP = 'envelope.writer';
let name = '';

/** What drafts know this device by (`DraftInput.writer`): a name made up here once, which says nothing else. */
export function writer(): string {
  if (name) return name;
  try {
    name = localStorage.getItem(KEEP) ?? '';
  } catch {
    /* a browser that keeps nothing: for this visit */
  }
  if (!name) {
    name = Array.from(crypto.getRandomValues(new Uint8Array(12)), (b) => b.toString(16).padStart(2, '0')).join('');
    try {
      localStorage.setItem(KEEP, name);
    } catch {
      /* as above */
    }
  }
  return name;
}
