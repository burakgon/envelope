// What there is to press on a page right now: seen, not covered, and not only for whoever knows a key or a gesture. The
// scenes ask with it for everything nobody should have to look for (scenes/basics.mjs, scenes/hands.mjs).

/** By the name everybody hears, and with the words one sees on it. */
export const there = (w) => w.page.evaluate(() => {
  const seen = (el) => {
    if (el.closest('[inert], [aria-hidden=true]') || el.matches(':disabled') || !el.checkVisibility({ opacityProperty: true, visibilityProperty: true })) return false;
    const r = el.getBoundingClientRect();
    const [x, y] = [r.x + r.width / 2, r.y + r.height / 2];
    if (r.width < 10 || r.height < 10 || x < 0 || y < 0 || x > innerWidth || y > innerHeight) return false;
    const top = document.elementFromPoint(x, y);
    return !!top && (el.contains(top) || top.closest('button, a, label') === el);
  };
  return [...document.querySelectorAll('button, a[href], [role=button], input')].filter(seen).map((el) => {
    // A word that is cut off is one that isn't read.
    const whole = [...el.querySelectorAll('span, b')].every((x) => !x.children.length || x.scrollWidth <= x.clientWidth + 1);
    return { name: (el.getAttribute('aria-label') || el.innerText || el.placeholder || el.title || '').replace(/\s+/g, ' ').trim(), says: whole ? el.innerText.replace(/\s+/g, ' ').trim() : '' };
  });
});
const has = (all, want, key) => all.some((x) => x[key] === want || x[key].startsWith(`${want}, `) || (key === 'says' && x[key].replace(/ \d+$/, '') === want));
/**
 * Each of `names` is a button one sees. Those in `words` have their word on them, too: a sign alone is understood by
 * whoever has used it before.
 */
export async function needs(w, where, names, words = []) {
  let all = [];
  let none = [];
  // What comes in after something else is waited for, as one does oneself.
  await w.until(async () => {
    all = await there(w);
    none = [...names.filter((n) => !has(all, n, 'name') && !has(all, n, 'says')).map((n) => `“${n}”`), ...words.filter((n) => !has(all, n, 'says')).map((n) => `the word “${n}”`)];
    return !none.length;
  }, () => `${where}: one does not see ${none.join(', ')}. There is ${all.map((x) => x.name || '?').join(' · ')}`);
}
