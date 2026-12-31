// What an account is told by: one of a few hundred signs, one's own letters, or one's own picture. All of them have one
// colour, so that they go together and so that the other colours stay with the people.
import { t } from '../../lib/i18n';
import { SIGNS, type Drawn } from './signset';
import { own, type Own } from './dom';
import { I } from './icons';

const known = new Map<string, Drawn>(SIGNS.flatMap(([, some]) => some.map((s) => [s[0], s] as [string, Drawn])));
export const groups = SIGNS.map(([name, some]) => [name, some.map((s) => s[0])] as const);
export const many = known.size;

/** `=AB` are letters. `~data:…` is a picture of which only the shape is left, `+data:…` one that is a photo. */
const LETTERS = /^=([\p{L}\p{N}]{1,2})$/u;
const PICTURE = /^([~+])(data:image\/(?:png|jpeg);base64,[A-Za-z0-9+/=]+)$/;
const solid = (inside: string, box: string, more = '') => own(`<svg class="solid${more}" width="16" height="16" viewBox="${box}" fill="currentColor" aria-hidden="true">${inside}</svg>`);

let ruler: CanvasRenderingContext2D | null = null;
/** Two letters are as large as there is room for both. */
function letters(s: string) {
  ruler ??= document.createElement('canvas').getContext('2d')!;
  ruler.font = "700 100px 'Inter Variable', system-ui, sans-serif";
  const size = Math.min([...s].length > 1 ? 13 : 17, 1850 / Math.max(1, ruler.measureText(s).width));
  return solid(`<text x="10" y="${(10 + size * 0.364).toFixed(2)}" text-anchor="middle" font-size="${size.toFixed(2)}" font-weight="700" letter-spacing="0">${s}</text>`, '0 0 20 20');
}
/** Whatever a sign says, only what is known here becomes a drawing: letters, digits, and the data of a picture. */
export function drawn(sign: string): Own {
  const s = known.get(sign);
  if (s) return solid(`<path d="${s[4]}"/>`, '10 10 236 236');
  const l = LETTERS.exec(sign);
  if (l) return letters(l[1]);
  const p = PICTURE.exec(sign);
  if (!p) return I.logo;
  return own(p[1] === '~'
    ? `<svg class="solid" width="16" height="16" viewBox="0 0 20 20" aria-hidden="true" style="background:currentColor;-webkit-mask:url(${p[2]}) center/contain no-repeat;mask:url(${p[2]}) center/contain no-repeat"></svg>`
    : `<svg class="solid shot" width="16" height="16" viewBox="0 0 20 20" aria-hidden="true" style="background:url(${p[2]}) center/cover"></svg>`);
}
export const called = (sign: string) => known.get(sign)?.[1] ?? LETTERS.exec(sign)?.[1] ?? t('look.sign.yours');
export const real = (sign: unknown): sign is string => typeof sign === 'string' && (known.has(sign) || LETTERS.test(sign) || PICTURE.test(sign));

// ---------- Finding one ----------

const plain = (s: string) => s.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().replace(/ı/g, 'i');
const split = (s: string) => plain(s).split(/[^\p{L}\p{N}]+/u).filter(Boolean);
interface Words { id: string; name: string[]; own: string[]; more: string[]; group: string[] }
let words: Words[] | null = null;
const all = () => (words ??= SIGNS.flatMap(([g, some]) => some.map(([id, name, own, more]) => ({ id, name: split(name), own: split(own), more: split(more), group: split(g) }))));

/** How well one word says it. What it is called comes first, then what one also says, then everything else. */
function says(s: Words, w: string) {
  if (s.name[0] === w) return s.name.length > 1 ? 9.5 : 10;
  if (s.name.includes(w)) return 9;
  if (w.length > 1 && s.own[0] === w) return 8.6;
  if (w.length > 1 && s.more[0] === w) return 8.3;
  if (s.name.some((x) => x.startsWith(w))) return 8;
  // Of one letter one only knows with what it begins.
  if (w.length < 2) return 0;
  const i = s.own.indexOf(w);
  if (i >= 0) return 7 - Math.min(9, i) * 0.05;
  const m = s.more.indexOf(w);
  if (m >= 0) return 6.4 - Math.min(9, m) * 0.05;
  if (s.own.some((x) => x.startsWith(w))) return 5;
  if (s.more.some((x) => x.startsWith(w))) return 4;
  if (w.length > 2 && s.group.some((x) => x.startsWith(w))) return 2;
  return 0;
}
/** One letter too many, too few, or another one. */
function near(a: string, b: string) {
  if (Math.abs(a.length - b.length) > 1 || a === b) return a === b;
  let i = 0;
  while (i < a.length && a[i] === b[i]) i++;
  let j = 0;
  while (j < a.length - i && j < b.length - i && a[a.length - 1 - j] === b[b.length - 1 - j]) j++;
  return Math.max(a.length, b.length) - i - j <= 1 || (a.length === b.length && a.length - i - j === 2 && a[i] === b[i + 1] && a[i + 1] === b[i]);
}
export function find(q: string): string[] {
  const ws = split(q);
  if (!ws.length) return [];
  const rank = (how: (s: Words, w: string) => number) =>
    all().map((s) => ({ id: s.id, n: ws.reduce((n, w) => { const k = n < 0 ? 0 : how(s, w); return k ? n + k : -1; }, 0) })).filter((x) => x.n > 0).sort((a, b) => b.n - a.n).map((x) => x.id);
  const some = rank(says);
  // Mistyped it is still found.
  return some.length || ws.some((w) => w.length < 4) ? some : rank((s, w) => (s.name.some((x) => near(x, w)) ? 3 : s.own.some((x) => near(x, w)) ? 2 : s.more.some((x) => near(x, w)) ? 1 : 0));
}

/** What says nothing about an address. */
const EMPTY = new Set('gmail googlemail outlook hotmail live msn icloud me mac yahoo fastmail proton protonmail gmx aol zoho mail email com net org info hello hi contact office admin post test example co io eu uk de tr www my the of and'.split(' '));
/** What accounts are for most of the time. */
const USUAL = ['briefcase', 'house', 'user', 'graduation-cap', 'heart', 'storefront', 'users-three', 'paint-brush', 'globe', 'music-notes', 'star', 'airplane-tilt', 'code', 'leaf'];
interface Whose { name: string; mail: string }
/** What its name and its address speak of, the best one first. */
function told(a: Whose): string[] {
  const [who, where = ''] = a.mail.split('@');
  const from: [string[], number][] = [[split(a.name), 1], [split(where), 0.8], [split(who), 0.6]];
  const score = (s: Words) => {
    let best = 0;
    for (const [ws, k] of from)
      for (const w of ws) {
        if (w.length < 2 || EMPTY.has(w)) continue;
        const v = says(s, w);
        // Only whole words count, and in an address they are often written as one.
        const glued = w.length > 5 && [...s.name, ...s.own].some((x) => x.length > 3 && w !== x && (w.startsWith(x) || w.endsWith(x)));
        best = Math.max(best, k * (v >= 6 && v !== 8 ? v : glued ? 5.5 : 0));
      }
    return best;
  };
  return all().map((s) => ({ id: s.id, n: score(s) })).filter((x) => x.n > 0).sort((x, y) => y.n - x.n).map((x) => x.id);
}
/** The ones that go with it, and after them what accounts are for most of the time. `not`: the ones others have already. */
export const fits = (a: Whose, not: string[] = [], n = 6) => [...new Set([...told(a), ...USUAL])].filter((x) => !not.includes(x)).slice(0, n);
/** The best one, if its name or its address says anything at all. */
export const guess = (a: Whose, not: string[] = []) => told(a).find((x) => !not.includes(x));
/** The letters it begins with. */
export const initials = (name: string) => `=${name.split(/[^\p{L}\p{N}]+/u).filter(Boolean).slice(0, 2).map((w) => [...w][0]).join('').toLocaleUpperCase() || 'A'}`;
/** Somebody who types a whole word means what is called so. */
export const meant = (id: string, q: string) => split(q).every((w) => { const v = says(all().find((s) => s.id === id)!, w); return v >= 6 && v !== 8; });
/** What was typed, if it can be a sign itself. */
export const typed = (q: string) => {
  const s = q.trim();
  const x = `=${s === s.toLowerCase() ? s.toLocaleUpperCase() : s}`;
  return LETTERS.test(x) ? x : null;
};

// ---------- A picture of one's own ----------

const SIDE = 96;
type Px = [number, number, number, number];
const bright = ([r, g, b]: Px) => (0.3 * r + 0.59 * g + 0.11 * b) / 255;
const grey = ([r, g, b]: Px) => Math.max(r, g, b) - Math.min(r, g, b) < 26;
const apart = (a: Px, b: Px) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
const ease = (a: number, b: number, v: number) => ((k) => k * k * (3 - 2 * k))(Math.min(1, Math.max(0, (v - a) / (b - a))));
function board(w: number, h: number) {
  const c = document.createElement('canvas');
  c.width = Math.max(1, Math.round(w));
  c.height = Math.max(1, Math.round(h));
  return [c, c.getContext('2d', { willReadFrequently: true })!] as const;
}
/** A logo becomes a shape of one colour like every other icon: what lies on an even ground, or on none, is taken off it.
    Of a photo a square is left. */
export async function fromPicture(file: Blob): Promise<string> {
  const url = URL.createObjectURL(file);
  try {
    const img = new Image();
    img.src = url;
    await img.decode();
    // A drawing may not say how large it is.
    const [iw, ih] = [img.naturalWidth || 256, img.naturalHeight || 256];
    const k = 256 / Math.max(iw, ih);
    const [c, g] = board(iw * k, ih * k);
    g.imageSmoothingQuality = 'high';
    g.drawImage(img, 0, 0, c.width, c.height);
    const cut = off(g.getImageData(0, 0, c.width, c.height));
    const [o, og] = board(SIDE, SIDE);
    og.imageSmoothingQuality = 'high';
    if (cut) {
      const [x, y, w, h] = cut.box;
      const [m, mg] = board(c.width, c.height);
      mg.putImageData(cut.data, 0, 0);
      const s = (SIDE * 0.94) / Math.max(w, h);
      og.drawImage(m, x, y, w, h, (SIDE - w * s) / 2, (SIDE - h * s) / 2, w * s, h * s);
      return `~${o.toDataURL('image/png')}`;
    }
    const s = Math.min(iw, ih);
    og.drawImage(img, (iw - s) / 2, (ih - s) / 2, s, s, 0, 0, SIDE, SIDE);
    return `+${o.toDataURL('image/jpeg', 0.86)}`;
  } finally {
    URL.revokeObjectURL(url);
  }
}
/** The middle of a photo, as large as an address book keeps it. */
export async function square(file: Blob, size = 256): Promise<string> {
  const url = URL.createObjectURL(file);
  try {
    const img = new Image();
    img.src = url;
    await img.decode();
    const s = Math.min(img.naturalWidth, img.naturalHeight);
    const [o, g] = board(size, size);
    g.imageSmoothingQuality = 'high';
    g.drawImage(img, (img.naturalWidth - s) / 2, (img.naturalHeight - s) / 2, s, s, 0, 0, size, size);
    return o.toDataURL('image/jpeg', 0.86);
  } finally {
    URL.revokeObjectURL(url);
  }
}
/** The shape that lies on the ground, or nothing where there is no ground. */
function off(d: ImageData): { data: ImageData; box: [number, number, number, number] } | null {
  const { width: w, height: h, data } = d;
  const px = (i: number): Px => [data[i * 4], data[i * 4 + 1], data[i * 4 + 2], data[i * 4 + 3]];
  const rim: Px[] = [];
  for (let x = 0; x < w; x++) rim.push(px(x), px((h - 1) * w + x));
  for (let y = 0; y < h; y++) rim.push(px(y * w), px(y * w + w - 1));
  const seen = rim.filter((p) => p[3] > 24);
  let ground: Px | null = null;
  if (seen.length > rim.length * 0.4) {
    const mid = (n: 0 | 1 | 2) => seen.map((p) => p[n]).sort((a, b) => a - b)[seen.length >> 1];
    ground = [mid(0), mid(1), mid(2), 255];
    if (seen.filter((p) => apart(p, ground!) < 34).length < seen.length * 0.86) return null;
  }
  // Without a ground, white in something dark is a hole in it, and the other way round.
  const count = new Map<number, number>();
  const key = (p: Px) => ((p[0] >> 5) << 10) | ((p[1] >> 5) << 5) | (p[2] >> 5);
  if (!ground) for (let i = 0; i < w * h; i++) if (data[i * 4 + 3] > 200) count.set(key(px(i)), (count.get(key(px(i))) ?? 0) + 1);
  const most = [...count].sort((a, b) => b[1] - a[1])[0]?.[0] ?? 0;
  const main: Px = [((most >> 10) << 5) + 16, (((most >> 5) & 31) << 5) + 16, ((most & 31) << 5) + 16, 255];
  const [pale, dark] = [bright(main) > 0.85 && grey(main), bright(main) < 0.8];
  let [x0, y0, x1, y1] = [w, h, -1, -1];
  for (let i = 0; i < w * h; i++) {
    const p = px(i);
    let a = p[3] / 255;
    if (ground) a *= ease(20, 84, apart(p, ground));
    else if (dark && grey(p)) a *= 1 - ease(0.82, 0.96, bright(p));
    else if (pale) a *= ease(0.1, 0.4, bright(p));
    data[i * 4] = data[i * 4 + 1] = data[i * 4 + 2] = 255;
    data[i * 4 + 3] = Math.round(a * 255);
    if (a > 0.2) (x0 = Math.min(x0, i % w)), (x1 = Math.max(x1, i % w)), (y0 = Math.min(y0, (i / w) | 0)), (y1 = Math.max(y1, (i / w) | 0));
  }
  return x1 < x0 || (x1 - x0) * (y1 - y0) < 30 ? null : { data: d, box: [x0, y0, x1 - x0 + 1, y1 - y0 + 1] };
}
