// Who it is: a flat round colour with a letter, or a picture if there is one. Full while something of theirs waits for
// you, pale when it doesn't. Machines are grey, and have a sign. Whoever hears the page hears the name beside it.
import { h, mark, type Own } from './dom';
import { I } from './icons';
import { colourOf, people, type Id, type Person } from '../world';
import { initials } from '../../lib/utils/format';

/** What a machine writes about most of the time, by what it is called and where it is. */
const SIGNS: [RegExp, Own][] = [
  [/github|gitlab|bitbucket|codeberg|sentry|vercel|netlify|\bnpm\b|docker|circleci|jenkins|cloudflare/i, I.code],
  [/bank|paypal|stripe|\bwise\b|revolut|visa|mastercard|amex|klarna|invoice|billing|rechnung|fatura|finans|finance/i, I.bank],
  [/air(line|ways|bnb|canada|france)|lufthansa|\bthy\b|turkishairlines|pegasus|easyjet|ryanair|booking|expedia|flight|\bbahn\b|trainline|eurostar/i, I.plane],
  [/\bups\b|\bdhl\b|fedex|usps|\bdpd\b|\bgls\b|hermes|kargo|parcel|shipping|amazon|ebay|etsy|zalando|trendyol|hepsiburada|\border|\bshop\b|\bstore\b/i, I.parcel],
  [/security|status|uptime|firewall|account-?(security|verif)|\baws\b/i, I.shield],
  [/notes?\b|notion|evernote/i, I.note],
];
const signOf = (p: Person): Own | null => SIGNS.find(([re]) => re.test(`${p.name} ${p.mail}`))?.[1] ?? (p.paper ? I.paper : null);
export function face(id: Id, size = 34, cls = '') {
  const p = people[id];
  const el = h(`span.face${p.machine ? '.machine' : ''}${id === 'you' ? '.you' : ''}${id === 'us' ? '.us' : ''}${cls}`, { 'aria-hidden': 'true', style: { '--s': `${size}px`, '--who': p.colour } });
  if (id === 'us') return el.append(mark(I.logo)), el;
  const sign = p.machine && !p.photo ? signOf(p) : null;
  if (sign) el.append(mark(sign));
  else el.textContent = letter(p);
  if (p.photo) el.append(h('img', { src: p.photo, alt: '', draggable: false, onerror: (e: Event) => (e.target as Element).remove() }), h('i'));
  return el;
}
/** Somebody of whom one only knows what they are called. */
export const called = (name: string, size = 34) => unlike(name, name, size);
/** Somebody who isn't here yet, in the colour they are going to have. */
export const unlike = (name: string, by: string, size: number) => h('span.face', { 'aria-hidden': 'true', style: { '--s': `${size}px`, '--who': colourOf(by.toLowerCase()) } }, [...initials({ name, email: '' })][0] ?? '?');
const letter = (p: Person) => [...initials({ name: p.name, email: p.mail })][0] ?? '?';
export const faces = (ids: Id[], size = 20, most = 4) => h('span.faces', null, ids.slice(0, most).map((x) => face(x, size)));
