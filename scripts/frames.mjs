/**
 * Where WebKit says that a button is, to whoever has the page read out: it adds what lies inside, and gets that wrong
 * for something with a layer of its own as soon as what is around it was moved by a transform. Such a button seems to
 * reach across half the page, and a press on it lands on another one. Whatever cuts off what sticks out isn't asked for
 * what is inside, so `overflow: clip` mends it. (OutlinePainter::collectFocusRingRects)
 */
export async function astray(page) {
  // What is still on its way has a layer only until it is there.
  for (let more = 6; ; more--) {
    const found = await look(page);
    if (!found.length || !more) return found;
    await page.waitForTimeout(250);
  }
}
const look = (page) => page.evaluate(() => {
  const ACTS = 'button, a[href], [role=button], [role=option], [role^=menuitem], [role=switch], [role=checkbox], [role=radio], [role=tab], [role=link], [role=treeitem], [role=gridcell]';
  const flat = (s) => s.overflowX === 'visible' && s.overflowY === 'visible';
  const moved = (el) => {
    let [x, y] = [0, 0];
    for (let e = el; e; e = e.parentElement) {
      const s = getComputedStyle(e);
      if (s.transform !== 'none') { const m = new DOMMatrix(s.transform); (x += m.e), (y += m.f); }
      if (s.translate !== 'none') { const [a, b = '0'] = s.translate.split(' '); (x += parseFloat(a)), (y += parseFloat(b)); }
    }
    return [x, y];
  };
  const layer = (el, s) => s.position !== 'static' || s.transform !== 'none' || s.translate !== 'none' || s.scale !== 'none' || s.rotate !== 'none' || s.opacity !== '1' || s.filter !== 'none' || s.maskImage !== 'none' || s.clipPath !== 'none'
    || s.mixBlendMode !== 'normal' || s.isolation === 'isolate' || (s.backdropFilter ?? 'none') !== 'none' || s.zIndex !== 'auto' || /transform|opacity|filter|scale|translate|rotate/.test(s.willChange) || /paint|layout|strict|content/.test(s.contain) || (!flat(s) && !(el instanceof SVGElement) && !/^(IMG|VIDEO|CANVAS)$/.test(el.tagName));
  /** The first thing in it that WebKit looks for in the wrong place. */
  const lost = (el) => {
    for (const c of el.children) {
      const s = getComputedStyle(c);
      if (s.display === 'none' || s.position === 'absolute' || s.position === 'fixed') continue;
      const b = c.getBoundingClientRect();
      if (s.display !== 'contents' && b.width && b.height && layer(c, s)) return c;
      if (c instanceof SVGElement) continue;
      const in_ = flat(s) || s.display === 'inline' || s.display === 'contents' ? lost(c) : null;
      if (in_) return in_;
    }
    return null;
  };
  const says = (el) => `${el.tagName.toLowerCase()}${[...el.classList].slice(0, 3).map((c) => `.${c}`).join('')}`;
  const all = new Map();
  for (const el of document.querySelectorAll(ACTS)) {
    if (!el.checkVisibility({ visibilityProperty: true, opacityProperty: true }) || el.closest('[aria-hidden=true], [inert]')) continue;
    const s = getComputedStyle(el);
    if (s.display !== 'inline' && s.display !== 'contents' && !flat(s)) continue;
    const c = lost(el);
    if (!c) continue;
    const [x, y] = moved(el);
    if (Math.hypot(x, y) < 12) continue;
    const k = `${says(el.parentElement)} > ${says(el)}, for its ${says(c)}`;
    all.set(k, (all.get(k) ?? 0) + 1);
  }
  return [...all].map(([k, n]) => (n > 1 ? `${k} (${n})` : k));
});
