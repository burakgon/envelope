// What lies above everything else right now, the last one on top, and how each of it goes away again. Whoever goes back a
// step begins with that (phone/back.ts).
export const above: (() => void)[] = [];
/** Something has come, or gone. */
export const onabove = { f: () => {} };
/** It lies there from now on. Gives back what to call when it is gone. */
export function lies(away: () => void): () => void {
  above.push(away);
  onabove.f();
  return () => {
    const i = above.indexOf(away);
    if (i < 0) return;
    above.splice(i, 1);
    onabove.f();
  };
}
