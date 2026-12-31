// A letter that opens on a phone. It is the row all the time: the face and the name go up to the top, every word of the
// subject goes to its own place in the title, and what is written comes in below. Shut, they all go back into their line.
import { h } from '../kit/dom';
import { face } from '../kit/face';
import { first as before, now } from '../kit/clock';
import { sign } from '../kit/lens';
import { clamp, mix, smooth } from '../kit/spring';
import { woven } from '../kit/words';
import { accounts, big, clock, dayOf, minOf, ownName, t, when as at_, type Letter } from '../world';
import { geo, named, type Row } from '../mail/list';
import { at as win, open, page } from '../app';
import { safe } from './safe';

export const FACE = 40;
export const LEFT = 16;
/** Below the camera, before the first line: in the middle of what stands beside it (phone.css). */
export const above = () => safe.top + 12;

interface Word { el: HTMLElement; x: number; y: number; w: number; from: number; line: number }
let words: Word[] = [];
let small = 1;
let title: HTMLElement | null = null;
let rest: HTMLElement[] = [];
let first: HTMLElement;
let when: HTMLElement;
let sub: HTMLElement;
let measured = false;
let was = -1;
/** How far down in the page the title lies, and how far that is scrolled. */
let [lies, up] = [0, 0];
let looked = -1;
const looks = () => ((lies = title!.offsetTop), (up = page.body.scrollTop), (looked = now()));
// Before anything else moves as it begins to shut
before(() => title && was === 1 && open.to < 1 && looks());
page.body.addEventListener('scroll', () => title && was < 1 && (up = page.body.scrollTop), { passive: true });

let shown: Letter | null = null;
let read = 0;
page.onlaid = (l: Letter) => {
  if (!win.phone) return;
  const h1 = page.inner.querySelector('h1');
  if (l !== shown || h1 !== title || l.row.lastDate !== read) crowns(l);
  page.el.classList.toggle('alone', l.many < 2);
  if (h1 !== title) {
    title = h1;
    words = [];
    measured = false;
    // What is written from the right to the left would come from the wrong side.
    if (title && getComputedStyle(title).direction !== 'rtl')
      title.replaceChildren(...l.subject.split(/\s+/).filter(Boolean).flatMap((w, i) => {
        const el = h('span.w', null, w);
        words.push({ el, x: 0, y: 0, w: 0, from: 0, line: 0 });
        return i ? [' ', el] : [el];
      }));
  }
  rest = ([...page.inner.children] as HTMLElement[]).filter((x) => x !== title || !words.length);
  was = -1;
};
/** Who it is from, above it. */
function crowns(l: Letter) {
  [shown, read] = [l, l.row.lastDate];
  const [day, min] = [dayOf(read), minOf(read)];
  const name = named(l);
  page.crown.replaceChildren(
    h('span.crown-face', { 'data-sees': l.who }, face(l.who, FACE)),
    h('b.crown-name', { 'data-sees': l.who }, name),
    (sub = h('button.crown-sub', { type: 'button', 'aria-label': t('look.letter.details'), onclick: () => page.details() },
      h('span', null, day ? big(at_(day, min)) : clock(min)),
      accounts.length > 1 ? h('span.for', null, woven('message.recipients', { names: h('span.for-own', null, sign(l.to, 12), h('span', null, ownName(l))) })) : null)),
    (first = h('span.crown-first', null, l.first)),
    (when = h('span.crown-when', null, l.at)),
  );
}
function measure() {
  measured = true;
  // Beside a whole date there isn't room for the name of the account. Its sign says the same.
  sub.classList.remove('tight');
  const own = sub.querySelector<HTMLElement>('.for-own');
  sub.classList.toggle('tight', !!own && own.scrollWidth > own.clientWidth + 1);
  if (!title || !words.length) return;
  small = 14.5 / parseFloat(getComputedStyle(title).fontSize);
  const gap = 4 * small * 1.6;
  let x = 0;
  for (const w of words) {
    w.el.style.transform = '';
    [w.x, w.y, w.w] = [w.el.offsetLeft, w.el.offsetTop, w.el.offsetWidth * small];
    w.from = x;
    x += w.w + gap;
  }
}
/** `k`: 0 it is the row, 1 it is open. `w`: how wide the sheet is. */
export function morph(k: number, r: Row | null, w: number, shuts: boolean) {
  if (!title) return;
  if (!measured) measure();
  if (k === was && k === 1) return;
  if (was < 0 || (was === 1 && looked !== now())) looks();
  was = k;
  const done = k > 0.999;
  const s = page.crown.style;
  const top = above();
  s.transform = done ? '' : `translate3d(${mix(geo.fx - LEFT, 0, k).toFixed(2)}px,${mix(geo.fy - top, 0, k).toFixed(2)}px,0)`;
  const early = 1 - smooth(0.02, 0.3, k);
  first.style.opacity = when.style.opacity = String(early);
  first.style.visibility = when.style.visibility = early < 0.01 ? 'hidden' : '';
  first.style.transform = `translate3d(0,${((1 - early) * 8).toFixed(1)}px,0)`;
  sub.style.opacity = done ? '' : String(smooth(0.45, 0.9, k));
  // Each word has its own way, and those further on in the line set out a little later.
  const room = w - geo.x - geo.right;
  words.forEach((q, i) => {
    if (done) return void ((q.el.style.transform = ''), (q.el.style.opacity = ''));
    const e = clamp(k * (1 + 0.012 * Math.min(i, 9)) - 0.012 * Math.min(i, 9), -0.1, 1.2);
    const dx = geo.x + q.from - LEFT - 4 - q.x;
    const dy = geo.y[1] + 1.4 - (lies - up + q.y);
    q.el.style.transform = `translate3d(${(dx * (1 - e)).toFixed(2)}px,${(dy * (1 - e)).toFixed(2)}px,0) scale(${mix(small, 1, e).toFixed(4)})`;
    // What has no room in the row can't be seen there.
    q.el.style.opacity = q.from + q.w > room ? String(smooth(0.2, 0.8, e)) : '';
  });
  const o = shuts ? smooth(0.55, 0.98, k) : smooth(0.3, 0.86, k);
  for (const e of rest) {
    e.style.opacity = done ? '' : String(o);
    e.style.transform = done ? '' : `translate3d(0,${((1 - k) * -34).toFixed(1)}px,0)`;
  }
  page.bar.style.opacity = done ? '' : String(smooth(0.5, 1, k));
}
