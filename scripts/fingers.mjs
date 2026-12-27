// What makes a screen no good for a phone. Both run in the page (page.evaluate), so each has all it needs;
// the tests on a phone's screen use them (e2e-phone.mjs, web-e2e-phone.mjs).

/** Targets that a finger misses: under 44 px, also with what they reach past themselves. */
export function small() {
  const found = [];
  const targets = 'button, a[href], input:not([type=hidden]), select, textarea, [role=button], [role=tab], [role=option], [role=checkbox], [role=switch]';
  for (const el of document.querySelectorAll(targets)) {
    if (el.disabled || el.closest('[inert]') || el.closest('[aria-hidden=true]')) continue;
    // An event is as tall as it is long, a task with a time too, and a week has seven columns.
    if (el.matches('.evc, .ev .tchip .open')) continue;
    const r = el.getBoundingClientRect();
    const [x, y] = [r.left + r.width / 2, r.top + r.height / 2];
    if (r.width < 1 || r.height < 1 || x < 0 || y < 0 || x > innerWidth || y > innerHeight) continue;
    // What is under the finger there is this, or the label it belongs to.
    const label = el.closest('label');
    // In part under a toast, for a moment, or under the button that floats over what scrolls.
    if ([...document.querySelectorAll('.toast, .fab')].some((t) => !t.contains(el) && t.getBoundingClientRect().top < r.bottom && t.getBoundingClientRect().bottom > r.top)) continue;
    const mine = (x, y) => {
      const at = document.elementFromPoint(x, y);
      return !!at && (el.contains(at) || (!!label && at.closest('label') === label));
    };
    if (!mine(x, y)) continue;
    const reach = (dx, dy) => {
      let n = 0;
      for (; n < 44; n++) {
        const [px, py] = [x + dx * (n + 0.5), y + dy * (n + 0.5)];
        if (!mine(px, py) && !document.elementFromPoint(px, py)?.closest('.toast, .fab')) break;
      }
      return n;
    };
    const w = r.width >= 43.5 ? r.width : reach(-1, 0) + reach(1, 0);
    const h = r.height >= 43.5 ? r.height : reach(0, -1) + reach(0, 1);
    if (w >= 43 && h >= 43) continue;
    // Cut by the edge of what scrolls: whole once it is scrolled.
    const box = (() => {
      for (let up = el.parentElement; up; up = up.parentElement) if (/auto|scroll/.test(getComputedStyle(up).overflow)) return up.getBoundingClientRect();
      return null;
    })();
    if (box && (y - 22 < box.top || y + 22 > box.bottom || r.left < box.left - 1 || r.right > box.right + 1)) continue;
    const name = (el.getAttribute('aria-label') || el.title || el.textContent || el.placeholder || '').trim().slice(0, 30);
    found.push(`${el.tagName.toLowerCase()}.${[...el.classList].filter((c) => !c.startsWith('svelte-')).join('.')} "${name}" ${Math.round(w)}x${Math.round(h)}`);
  }
  return found;
}

/** What sticks out of the screen, or is cut off at its side without a way to scroll to it. */
export function wide() {
  const found = [];
  if (document.documentElement.scrollWidth > innerWidth || window.scrollX) found.push(`the page: ${document.documentElement.scrollWidth}`);
  for (const el of document.querySelectorAll('.phone *, main.page *, body > :not(#app) *')) {
    if (el.closest('[inert]') || el.closest('svg')) continue;
    const r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1 || r.bottom < 0 || r.top > innerHeight) continue;
    // What scrolls up and down moves sideways as well when something in it is too wide. A bar of tabs or tools may.
    if (el.scrollWidth > el.clientWidth + 1 && /auto|scroll/.test(getComputedStyle(el).overflowX) && !el.matches('[role=tablist], .toolbar, footer')) {
      found.push(`inside ${el.tagName.toLowerCase()}.${el.classList[0]}: ${el.scrollWidth} of ${el.clientWidth}`);
    }
    if (r.right <= innerWidth + 1 && r.left >= -1) continue;
    // Inside something that scrolls or swipes sideways by itself, or that cuts a long line on purpose.
    let own = false;
    // Nobody reaches a button or a field that is cut off.
    const control = el.matches('button, a, input, select, textarea');
    for (let up = el.parentElement; up && !own; up = up.parentElement) {
      const s = getComputedStyle(up);
      const b = up.getBoundingClientRect();
      own = (/auto|scroll/.test(s.overflowX) || (!control && (s.textOverflow === 'ellipsis' || s.overflowX === 'hidden'))) && b.right <= innerWidth + 1 && b.left >= -1 && !up.matches('.phone, .base, main, .tab, .screen');
    }
    if (!own) found.push(`${el.tagName.toLowerCase()}.${[...el.classList].filter((c) => !c.startsWith('svelte-')).join('.')} ${Math.round(r.left)}..${Math.round(r.right)}`);
  }
  return found.slice(0, 6);
}
