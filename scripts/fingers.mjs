// What makes a screen no good for a phone. They run in the page (page.evaluate), so each has all it needs; the walks on a
// phone use them (thumb.mjs, web-e2e-phone.mjs).

/** Targets that a finger misses: under 44 px, also with what they reach past themselves. A `large` screen is held still, or
 *  lies on a table: there a finger meets a little less. */
export function small(large = false) {
  const [narrow, tall] = large ? [32, 40] : [36, 43];
  const found = [];
  const targets = 'button, a[href], input:not([type=hidden]), select, textarea, [role=button], [role=tab], [role=option], [role=checkbox], [role=switch], [role=menuitem], [contenteditable=true]';
  // What lies over everything for a while, or over what goes on below it.
  const ABOVE = '.toast, .knob, .day-sheet, .head, .crown, .bar, .foot, .card, .kept';
  for (const el of document.querySelectorAll(targets)) {
    if (el.disabled || el.closest('[inert], [aria-hidden=true]') || !el.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    // An appointment is as tall as it is long, and a day of the small month has a seventh of the width. A date or a link
    // stands in the middle of what somebody has written.
    // Beside a field and a switch all of the line is for them.
    if (el.matches('.to input, .onoff .switch, .ev, .ev input, .cal .long *, .when, .text a, .said a, .prose a, .months button, .own-words, .own-words *')) continue;
    const r = el.getBoundingClientRect();
    const [x, y] = [r.left + r.width / 2, r.top + r.height / 2];
    if (r.width < 1 || r.height < 1 || x < 0 || y < 0 || x > innerWidth || y > innerHeight) continue;
    const label = el.closest('label');
    const mine = (x, y) => {
      const at = document.elementFromPoint(x, y);
      return !!at && (el.contains(at) || (!!label && at.closest('label') === label) || at === el.parentElement?.closest('button, [role=button]'));
    };
    if (!mine(x, y)) continue;
    const reach = (dx, dy) => {
      let n = 0;
      for (; n < 44; n++) {
        const [px, py] = [x + dx * (n + 0.5), y + dy * (n + 0.5)];
        const over = document.elementFromPoint(px, py)?.closest(ABOVE);
        if (!mine(px, py) && !(over && !over.contains(el))) break;
      }
      return n;
    };
    const w = r.width >= 43.5 ? r.width : reach(-1, 0) + reach(1, 0);
    const h = r.height >= 43.5 ? r.height : reach(0, -1) + reach(0, 1);
    // Side by side in one drop some are a little narrower.
    if (Math.min(w, h) >= narrow && Math.max(w, h) >= tall) continue;
    // Cut by the edge of what scrolls: whole once it is scrolled.
    const box = (() => {
      for (let up = el.parentElement; up; up = up.parentElement) if (/auto|scroll/.test(getComputedStyle(up).overflow) || up.matches('.list, .card')) return up.getBoundingClientRect();
      return null;
    })();
    if (box && (y - 22 < box.top || y + 22 > box.bottom || r.left < box.left - 1 || r.right > box.right + 1)) continue;
    const name = (el.getAttribute('aria-label') || el.title || el.textContent || el.placeholder || '').trim().slice(0, 30);
    const said = `${el.parentElement?.classList[0] ? `.${el.parentElement.classList[0]} ` : ''}${el.tagName.toLowerCase()}.${[...el.classList].join('.')} "${name}" ${Math.round(w)}x${Math.round(h)}`;
    if (!found.includes(said)) found.push(said);
  }
  return found;
}

/** What a finger doesn't get though it meets the very middle of it: the invisible edge of another button lies there. */
export function taken() {
  const found = [];
  for (const el of document.querySelectorAll('button, a[href], input:not([type=hidden]), select, textarea, [role=button], [role=option], [role=checkbox], [role=switch], [role=menuitem]')) {
    if (el.disabled || el.closest('[inert], [aria-hidden=true]') || !el.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    const r = el.getBoundingClientRect();
    const [x, y] = [r.left + r.width / 2, r.top + r.height / 2];
    if (r.width < 1 || r.height < 1 || x < 0 || y < 0 || x > innerWidth || y > innerHeight) continue;
    // A row is large enough to be met beside its middle.
    if (r.width > 200 || r.height > 64) continue;
    const other = document.elementFromPoint(x, y)?.closest('button, a[href], [role=button]');
    if (!other || other.contains(el) || el.contains(other)) continue;
    // What one sees lie there may take it: the button itself, or the menu it is in.
    const lies = (e) => ((b) => x > b.left - 1 && x < b.right + 1 && y > b.top - 1 && y < b.bottom + 1)(e.getBoundingClientRect());
    let seen = other;
    while (seen && !lies(seen)) seen = seen.parentElement;
    if (seen === other || !seen?.contains(el)) continue;
    const called = (e) => `${e.tagName.toLowerCase()}.${[...e.classList].join('.')} "${(e.getAttribute('aria-label') || e.title || e.textContent || '').trim().slice(0, 24)}"`;
    found.push(`${called(el)} by ${called(other)}`);
  }
  return found;
}

/** What sticks out of the screen, or is cut off at its side without a way to scroll to it. */
export function wide() {
  const found = [];
  if (document.documentElement.scrollWidth > innerWidth || window.scrollX) found.push(`the page: ${document.documentElement.scrollWidth}`);
  for (const el of document.querySelectorAll('.phone *, .enter *, body > :not(#app) *')) {
    if (el.closest('[inert], svg, [aria-hidden=true]') || el.matches('i, u')) continue;
    // The days before and after lie beside the one that is there.
    if (el.closest('.cal .field, .cal .long, .cal .days, .reel')) continue;
    const r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1 || r.bottom < 0 || r.top > innerHeight) continue;
    if (!el.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    // What scrolls up and down moves sideways as well when something in it is too wide. A bar of tabs or tools may.
    if (el.scrollWidth > el.clientWidth + 1 && /auto|scroll/.test(getComputedStyle(el).overflowX) && !el.matches('[role=tablist], [data-sideways], .files, .acts, .whose-row, .roll-days, .often, .texts, .looked, .names, .quick')) {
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
      own = (/auto|scroll/.test(s.overflowX) || (!control && (s.textOverflow === 'ellipsis' || /hidden|clip/.test(s.overflowX)))) && b.right <= innerWidth + 1 && b.left >= -1 && !up.matches('.look, .phone, .list, .page, main, .body, body');
    }
    if (!own) found.push(`${el.parentElement?.classList[0] ? `.${el.parentElement.classList[0]} ` : ''}${el.tagName.toLowerCase()}.${[...el.classList].join('.')} "${(el.textContent ?? '').trim().slice(0, 24)}" ${Math.round(r.left)}..${Math.round(r.right)}`);
  }
  return found.slice(0, 8);
}
