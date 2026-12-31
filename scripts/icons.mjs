// Draws Envelope's icon into every file that shows it: an envelope of glass with the Moon in it. By night the Moon is
// white, by day it is black, as what one presses in the app. All of it is one drawing of paths and gradients, without
// filters, masks or clips, which Qt, librsvg and browsers each draw in their own way. What is small is not made smaller:
// it is drawn for its size, with a larger Moon and edges on whole pixels.
//
//   bun scripts/icons.mjs           writes all of it (needs rsvg-convert)
//   bun scripts/icons.mjs --check   says whether the drawings that are there are the ones this makes
//
// The icon for macOS and iOS (Envelope.icon) is put together by Xcode while the app is bundled.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const say = (x) => String(+x.toFixed(3));

// ---- Shapes

/** A corner of the square as Apple rounds it, in parts of its width: from the top edge to the right one. */
const CORNER = [[0.65604, 0], [[0.75516, 0], [0.80463, 0], [0.85797, 0.01688]], [[0.91621, 0.03802], [0.96198, 0.08386], [0.98312, 0.14208]], [[1, 0.19542], [1, 0.2449], [1, 0.34396]]];
const turned = ([x, y], times) => (times ? turned([1 - y, x], times - 1) : [x, y]);

/** The outline, clockwise from the top: each part a line (two points) or a curve (four). */
function outline([left, top, width], round) {
  const at = (p) => [left + p[0] * width, top + p[1] * width];
  if (!round) return [[0, 0], [1, 0], [1, 1], [0, 1]].map((p, i, all) => [at(p), at(all[(i + 1) % 4])]);
  const parts = [];
  for (let side = 0; side < 4; side++) {
    let from = turned(CORNER[0], side);
    for (const curve of CORNER.slice(1)) {
      const points = curve.map((p) => turned(p, side));
      parts.push([from, ...points].map(at));
      from = points[2];
    }
    parts.push([at(from), at(turned(CORNER[0], (side + 1) % 4))]);
  }
  return parts;
}

const between = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);
/** A line or a curve in two. */
function halves(points, t) {
  const [before, after] = [[points[0]], [points.at(-1)]];
  while (points.length > 1) {
    points = points.slice(1).map((p, i) => between(points[i], p, t));
    before.push(points[0]);
    after.unshift(points.at(-1));
  }
  return [before, after];
}
const drawn = (points) => (points.length === 2 ? 'L' : 'C') + points.slice(1).flat().map(say).join(' ');
const closed = (parts) => `M${parts[0][0].map(say).join(' ')}${parts.map(drawn).join('')}Z`;

/** The upper edge of the envelope: it falls from both sides to its tip in the middle, which is round. */
function edge({ x, tip, slope, soft }, left, right) {
  const off = soft / Math.hypot(1, slope);
  const [y, up] = [say(tip), say(tip - off * slope)];
  return `M${left.map(say).join(' ')}L${say(x - off)} ${up}Q${say(x)} ${y} ${say(x + off)} ${up}L${right.map(say).join(' ')}`;
}

/** What of the outline is below that edge: the front of the envelope. */
function front(parts, fold) {
  const isAbove = ([x, y]) => y < fold.tip - Math.abs(x - fold.x) * fold.slope;
  const cuts = parts.flatMap((points, part) => {
    const starts = isAbove(points[0]);
    if (starts === isAbove(points.at(-1))) return [];
    let [from, to] = [0, 1];
    for (let i = 0; i < 50; i++) {
      const middle = (from + to) / 2;
      if (isAbove(halves(points, middle)[0].at(-1)) === starts) from = middle;
      else to = middle;
    }
    return [{ part, t: from, at: halves(points, from)[0].at(-1) }];
  });
  const [right, left] = cuts[0].at[0] > cuts[1].at[0] ? cuts : [cuts[1], cuts[0]];
  const way = [halves(parts[right.part], right.t)[1]];
  for (let i = (right.part + 1) % parts.length; i !== left.part; i = (i + 1) % parts.length) way.push(parts[i]);
  way.push(halves(parts[left.part], left.t)[0]);
  const top = edge(fold, left.at, right.at);
  return { top, whole: `${top}${way.map(drawn).join('')}Z` };
}

// ---- Colours

const stops = (all) => all.map(([at, colour, much = 1]) => `<stop offset="${say(at)}" stop-color="${colour}"${much === 1 ? '' : ` stop-opacity="${say(much)}"`}/>`).join('');
const down = (id, from, to, all) => `<linearGradient id="${id}" gradientUnits="userSpaceOnUse" x1="0" y1="${say(from)}" x2="0" y2="${say(to)}">${stops(all)}</linearGradient>`;
const around = (id, x, y, r, all) => `<radialGradient id="${id}" gradientUnits="userSpaceOnUse" cx="${say(x)}" cy="${say(y)}" r="${say(r)}">${stops(all)}</radialGradient>`;

/** How much of a blurred edge is still there, `x` standard deviations from it (the error function, by Abramowitz and Stegun). */
function blurred(x) {
  const z = Math.abs(x) / Math.SQRT2;
  const t = 1 / (1 + 0.3275911 * z);
  const erf = 1 - ((((1.061405429 * t - 1.453152027) * t + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * Math.exp(-z * z);
  return (1 - Math.sign(x) * erf) / 2;
}
/** Something round behind frosted glass. That is a gradient as well. */
function frosted(id, x, y, r, blur, colour, much) {
  const steps = Array.from({ length: 15 }, (_, i) => -3 + (6 * i) / 14);
  return around(id, x, y, r + 3 * blur, [[0, colour, much], ...steps.map((s) => [(r + s * blur) / (r + 3 * blur), colour, much * blurred(s)])]);
}

/** What the two have of their own. All gradients go down, but the Moon's, which is lit from the upper left. */
const LOOKS = {
  night: {
    inside: ['#2b2b2b', '#1c1c1c', '#151515'],
    glass: ['#3d3d3d', '#282828', '#131313'],
    moon: [[0, '#fff'], [0.45, '#fff'], [0.68, '#ededed'], [1, '#b9b9b9']],
    behind: ['#fff', 0.68],
    depth: ['#1a1a1a', 0.2, 0.72],
    shine: [1, 0.74, 0.34, 0.2],
    rim: [0.27, 0.09, 0.05],
  },
  day: {
    inside: ['#f7f7f7', '#dcdcdc', '#cfcfcf'],
    glass: ['#fff', '#f6f6f6', '#e4e4e4'],
    moon: [[0, '#434343'], [0.42, '#2a2a2a'], [0.72, '#171717'], [1, '#0a0a0a']],
    behind: ['#000', 0.6],
    depth: ['#f4f4f4', 0.22, 0.74],
    shine: [1, 1, 1, 1],
    rim: [1, 0.8, 0.5],
    line: 0.09,
  },
};

/** The proportions, in parts of the square's width: the Moon, and how far above and below its middle (in parts of its
 * radius) the edge of the envelope crosses its rim and has its tip. */
const FORM = { r: 0.305, y: 0.476, crosses: 0.2, tip: 0.4, soft: 0.052, blur: 0.018, larger: 1.035, lower: 0.008, edge: 0.0062, rim: 0.0052 };

/** By the width of the square in pixels, for what is that small or smaller. */
const SMALL = [
  [18, { r: 0.355, y: 0.482, crosses: 0.2, tip: 0.36, soft: 0.03, blur: 0.012, larger: 1, lower: 0, edge: 1 / 18, rim: 1 / 16 }, { night: { rim: [0.2, 0.12, 0.08], gap: ['#1c1c1c', 0.85], shine: [1, 0.7, 0.42, 0.3], depth: ['#1a1a1a', 0.1, 0.36] }, day: { line: 0.1, depth: ['#f4f4f4', 0.18, 0.5] } }],
  [26, { r: 0.342, y: 0.48, crosses: 0.2, tip: 0.37, soft: 0.036, blur: 0.012, larger: 1.01, lower: 0.004, edge: 1 / 26, rim: 1 / 24 }, { night: { rim: [0.2, 0.12, 0.08], gap: ['#1c1c1c', 0.75], shine: [1, 0.7, 0.42, 0.3], depth: ['#1a1a1a', 0.18, 0.5] }, day: { line: 0.1, depth: ['#f4f4f4', 0.18, 0.5] } }],
  [36, { r: 0.332, y: 0.479, crosses: 0.2, tip: 0.38, soft: 0.042, blur: 0.014, larger: 1.02, lower: 0.006, edge: 1 / 38, rim: 1 / 32 }, { night: { rim: [0.22, 0.1, 0.06], shine: [1, 0.72, 0.38, 0.26] } }],
  [54, { r: 0.32, y: 0.478, crosses: 0.2, tip: 0.39, soft: 0.047, blur: 0.016, larger: 1.03, lower: 0.007, edge: 1 / 59, rim: 1 / 48 }, {}],
  [72, { r: 0.312, y: 0.477, crosses: 0.2, tip: 0.4, soft: 0.05, blur: 0.017, larger: 1.033, lower: 0.008, edge: 1 / 80, rim: 1 / 64 }, {}],
];

// ---- The drawing

/** `box`: where the square lies on a canvas of `canvas`. `round`: without it, the square fills what the system cuts out.
 * `seen`: the part of it that one sees, where the system cuts off more than corners. `pixels`: how wide the square will
 * be. `parts`: which of `back`, `moon` and `front` are drawn. */
function drawing(look, { canvas = 1024, box = [24, 24, 976], seen = box, round = true, pixels = Infinity, form = {}, parts = ['back', 'moon', 'front'], id = '' } = {}) {
  const [, forms, colours] = SMALL.find(([most]) => pixels <= most) ?? [0, {}, {}];
  const F = { ...FORM, ...forms, ...form };
  const L = { ...LOOKS[look], ...colours[look] };
  const [left, top, w] = seen;
  const [x, y, r] = [left + w / 2, top + F.y * w, F.r * w];
  const half = Math.sqrt(1 - F.crosses ** 2) * r;
  const fold = { x, tip: y + F.tip * r, slope: ((F.crosses + F.tip) * r) / half, soft: F.soft * w };
  const square = outline(box, round);
  const within = (by) => outline([left + by * w, top + by * w, w * (1 - 2 * by)], round);
  const envelope = front(square, fold);
  const [from, to] = [[x - half, y - F.crosses * r], [x + half, y - F.crosses * r]];
  const has = (part) => parts.includes(part);
  const fill = (name) => `url(#${id}${name})`;
  const defs = [];
  const shapes = [];
  if (has('back')) {
    defs.push(down(`${id}inside`, top, top + w, [[0, L.inside[0]], [0.5, L.inside[1]], [1, L.inside[2]]]));
    shapes.push(`<path d="${closed(square)}" fill="${fill('inside')}"/>`);
  }
  if (has('moon')) {
    // All of it where it lies on its own, else what looks out of the envelope.
    const moon = has('front') ? `<path d="${edge(fold, from, to)}A${say(r)} ${say(r)} 0 0 0 ${from.map(say).join(' ')}Z"` : `<circle cx="${say(x)}" cy="${say(y)}" r="${say(r)}"`;
    defs.push(around(`${id}moon`, x - r * 0.32, y - r * 0.5, r * 1.75, L.moon));
    shapes.push(`${moon} fill="${fill('moon')}"/>`);
  }
  if (has('front')) {
    const [veil, some, much] = L.depth;
    defs.push(
      down(`${id}glass`, fold.tip - (fold.slope * w) / 2, top + w, [[0, L.glass[0]], [0.42, L.glass[1]], [1, L.glass[2]]]),
      frosted(`${id}behind`, x, y + F.lower * w, r * F.larger, F.blur * w, ...L.behind),
      down(`${id}depth`, y - F.crosses * r, y + r * 1.05, [[0, veil, 0], [0.45, veil, some], [1, veil, much]]),
      around(`${id}shine`, x, fold.tip, w * 0.62, L.gap ? [[0, ...L.gap], [(F.r * 1.08) / 0.62, ...L.gap], [(F.r * 1.1) / 0.62, '#fff', L.shine[2]], [1, '#fff', L.shine[3]]] : [0, 0.46, 0.62, 1].map((at, i) => [at, '#fff', L.shine[i]])),
    );
    shapes.push(
      ...['glass', 'behind', 'depth'].map((name) => `<path d="${envelope.whole}" fill="${fill(name)}"/>`),
      `<path d="${round ? front(within(F.rim), fold).top : envelope.top}" fill="none" stroke="${fill('shine')}" stroke-width="${say(F.edge * w)}"/>`,
    );
  }
  if (has('back') && round) {
    const rim = `<path d="${closed(within(F.rim / 2))}" fill="none" stroke-width="${say(F.rim * w)}"`;
    defs.push(down(`${id}rim`, top, top + w, [0, 0.4, 1].map((at, i) => [at, '#fff', L.rim[i]])));
    shapes.push(`${rim} stroke="${fill('rim')}"/>`);
    // White on white needs a line around it.
    if (L.line) shapes.push(`${rim} stroke="#000" stroke-opacity="${L.line}"/>`);
  }
  return { defs: defs.join(''), shapes: shapes.join('') };
}
const svg = (canvas, inside, head = '') => `<svg xmlns="http://www.w3.org/2000/svg" width="${canvas}" height="${canvas}" viewBox="0 0 ${canvas} ${canvas}"${head}>${inside}</svg>\n`;
function icon(look, options = {}) {
  const { defs, shapes } = drawing(look, options);
  return svg(options.canvas ?? 1024, `<defs>${defs}</defs>${shapes}`);
}
/** The icon at a size in pixels, from edge to edge as the small ones are, or with a little air around it. */
const sized = (look, size) => icon(look, { box: size <= 64 ? [0, 0, 1024] : [24, 24, 976], pixels: size });

/** The mark, for where the system gives the colour: the Moon with the edge of the envelope cut through it, and what is
 * in the envelope half as strong. In pixels, for the size at which it is on whole ones. These are its two outlines. */
function halfMoons(size, { r, gap = 1.1 }) {
  const [x, y] = [size / 2, size / 2];
  const [crosses, tip, soft] = [0.24, 0.3, r * 0.13];
  const slope = (crosses + tip) / Math.sqrt(1 - crosses ** 2);
  /** The edge, moved up by `up`, from rim to rim. */
  const at = (up) => {
    const low = tip * r - up;
    // Where it meets the rim: low - slope·h and h are the sides of a triangle with the radius.
    const h = (slope * low + Math.sqrt(r * r * (1 + slope * slope) - low * low)) / (1 + slope * slope);
    const [from, to] = [[x - h, y + low - slope * h], [x + h, y + low - slope * h]];
    return { path: edge({ x, tip: y + low, slope, soft }, from, to), from };
  };
  const off = (gap / 2) * Math.hypot(1, slope);
  const [over, under] = [at(off), at(-off)];
  const arc = (large, way, { from }) => `A${say(r)} ${say(r)} 0 ${large} ${way} ${from.map(say).join(' ')}Z`;
  return [over.path + arc(0, 0, over), under.path + arc(1, 1, under)];
}
function mark(size, { colour = '#fff', kde = false, ...form }) {
  const [over, under] = halfMoons(size, form);
  const paint = kde ? 'class="ColorScheme-Text" fill="currentColor"' : `fill="${colour}"`;
  const style = kde ? `<style type="text/css" id="current-color-scheme">.ColorScheme-Text{color:${colour}}</style>` : '';
  return svg(size, `${style}<path d="${over}" ${paint}/><path d="${under}" ${paint} fill-opacity=".5"/>`);
}
/** The same as Android draws it. */
function vector(size, form) {
  const [over, under] = halfMoons(size, form);
  return `<?xml version="1.0" encoding="utf-8"?>
<!-- Drawn by scripts/icons.mjs. -->
<vector xmlns:android="http://schemas.android.com/apk/res/android" android:width="${size}dp" android:height="${size}dp" android:viewportWidth="${size}" android:viewportHeight="${size}">
    <path android:fillColor="#fff" android:pathData="${over}" />
    <path android:fillColor="#fff" android:fillAlpha=".5" android:pathData="${under}" />
</vector>
`;
}

// ---- The files

/** Drawings, which are compared, and pictures, which are made of them. */
const drawings = new Map();
const pictures = new Map();
const picture = (file, size, drawing) => pictures.set(file, [size, drawing]);

const ID = 'io.github.burakgon.Envelope';
drawings.set('packaging/icons/envelope.svg', icon('night'));
drawings.set('packaging/icons/envelope-light.svg', icon('day'));
picture('packaging/icons/envelope-1024.png', 1024, icon('night'));

// Linux. The two at the front of an AppImage's entry in the menu are the ones above.
drawings.set(`packaging/icons/hicolor/scalable/apps/${ID}.svg`, icon('night'));
for (const size of [16, 24, 32, 48, 64, 128, 256, 512]) picture(`packaging/icons/hicolor/${size}x${size}/apps/${ID}.png`, size, sized('night', size));
// The panel: by name, so that the desktop can colour it.
for (const [place, size, r] of [['16', 16, 7], ['22', 22, 9], ['24', 24, 10], ['32', 32, 14], ['48', 48, 20]]) {
  drawings.set(`packaging/icons/panel/${place}.svg`, mark(size, { r, gap: Math.max(1.1, size / 20), colour: '#f2f2f2', kde: true }));
}

// The desktop app.
for (const [file, size] of [['32x32', 32], ['64x64', 64], ['128x128', 128], ['128x128@2x', 256], ['icon', 512]]) picture(`src-tauri/icons/${file}.png`, size, sized('night', size));
// 18 points high, for screens with two dots to a point. The system only takes the shape.
picture('src-tauri/icons/menu-bar.png', 36, mark(36, { r: 15, gap: 2.2, colour: '#000' }));

// The web: what is in a tab is as light or dark as the browser. A page with a script says itself which one it is, for
// browsers that don't ask (src/lib/utils/tab.ts). The rest cannot change, and is the night's.
const tab = ['night', 'day'].map((look) => {
  const { defs, shapes } = drawing(look, { box: [0, 0, 1024], pixels: 24, id: look[0] });
  drawings.set(`public/favicon-${look}.svg`, svg(1024, `<defs>${defs}</defs>${shapes}`));
  return `<g class="${look}"><defs>${defs}</defs>${shapes}</g>`;
});
drawings.set('public/favicon.svg', svg(1024, `<style>.day{display:none}@media (prefers-color-scheme:light){.night{display:none}.day{display:inline}}</style>${tab.join('')}`));
const whole = (form) => icon('night', { box: [0, 0, 1024], round: false, form });
picture('packaging/icons/web/icon-192.png', 192, icon('night'));
picture('packaging/icons/web/icon-512.png', 512, icon('night'));
// Phones cut out a shape of their own.
picture('packaging/icons/web/apple-touch-180.png', 180, whole({}));
for (const size of [192, 512]) picture(`packaging/icons/web/maskable-${size}.png`, size, whole({ r: 0.262, y: 0.484, blur: 0.0155, soft: 0.045 }));
picture('packaging/icons/web/monochrome-512.png', 512, mark(512, { r: 150, gap: 22 }));
picture('packaging/icons/web/badge-96.png', 96, mark(96, { r: 42, gap: 6.4 }));
/** What one can start with from the icon: a glyph on the same glass. */
const shortcut = (glyph) => {
  const { defs, shapes } = drawing('night', { box: [0, 0, 1024], parts: ['back'], pixels: 96 });
  return svg(1024, `<defs>${defs}</defs>${shapes}<g transform="translate(272 272) scale(20)" fill="none" stroke="#fff" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">${glyph}</g>`);
};
picture('packaging/icons/web/compose-96.png', 96, shortcut('<path d="m14.6 5.1 4.3 4.3M4.4 15.5 15.7 4.2a3 3 0 0 1 4.3 4.3L8.7 19.7l-5.3 1Z"/>'));
picture('packaging/icons/web/calendar-96.png', 96, shortcut('<rect x="3.5" y="4.5" width="17" height="16" rx="4.2"/><path d="M3.5 9.8h17M8 2.7v3.6M16 2.7v3.6"/>'));

// Android: what is behind, and what lies in front of it, which a launcher moves a little against each other. It cuts its
// own shape out of the middle, two thirds of the width, and both go on beyond that. By night there is another one.
const res = 'src-tauri/gen/android/app/src/main/res';
for (const [look, when] of [['day', ''], ['night', '-night']]) {
  const seen = [1024 / 6, 1024 / 6, 2048 / 3];
  const layer = (...parts) => icon(look, { box: [0, 0, 1024], seen, round: false, parts, form: { r: 0.28, y: 0.482 } });
  for (const [density, size] of [['hdpi', 162], ['xhdpi', 216], ['xxhdpi', 324], ['xxxhdpi', 432]]) {
    picture(`${res}/mipmap${when}-${density}/ic_launcher_background.png`, size, layer('back'));
    picture(`${res}/mipmap${when}-${density}/ic_launcher_foreground.png`, size, layer('moon', 'front'));
  }
  // It stands on the screen until the interface is there.
  picture(`${res}/drawable${when}-xxxhdpi/envelope.png`, 480, icon(look));
}
drawings.set(`${res}/drawable/ic_launcher_monochrome.xml`, vector(108, { r: 20, gap: 2.6 }));
drawings.set('crates/envelope-phone/android/src/main/res/drawable/ic_note.xml', vector(24, { r: 10, gap: 1.4 }));

// macOS and iOS: the parts, one above the other. From 26 on the systems round the corners, lay their light on them and
// change between day and night by themselves.
const part = (look, ...parts) => icon(look, { box: [0, 0, 1024], round: false, parts });
const srgb = (hex) => `srgb:${hex.slice(1).match(/../g).map((c) => (parseInt(c, 16) / 255).toFixed(5)).join(',')},1.00000`;
/** It goes from the top to the bottom, whatever one asks for, and only the uppermost third of it is seen: there it is what
 * the inside is elsewhere. */
const ground = { day: { 'linear-gradient': ['#f7f7f7', '#b3b3b3'].map(srgb) }, night: { 'linear-gradient': ['#2b2b2b', '#070707'].map(srgb) } };
const layer = (name) => {
  for (const look of ['day', 'night']) drawings.set(`packaging/icons/Envelope.icon/Assets/${name}-${look}.svg`, part(look, name));
  // Where the system gives the colour, what is bright is what one sees.
  const night = ['dark', 'tinted'].map((appearance) => ({ appearance, value: `${name}-night.svg` }));
  return { name, glass: false, 'image-name-specializations': [{ value: `${name}-day.svg` }, ...night] };
};
drawings.set('packaging/icons/Envelope.icon/icon.json', `${JSON.stringify({
  'fill-specializations': [{ value: ground.day }, { appearance: 'dark', value: ground.night }],
  groups: ['front', 'moon'].map((name) => ({ name, layers: [layer(name)], shadow: { kind: 'none', opacity: 0.5 }, specular: false, translucency: { enabled: false, value: 0.5 } })),
  'supported-platforms': { squares: ['iOS', 'macOS'] },
}, null, 2)}\n`);

// ---- Making them

const repo = fileURLToPath(new URL('..', import.meta.url));
const old = [...drawings].filter(([file, text]) => !existsSync(join(repo, file)) || readFileSync(join(repo, file), 'utf8') !== text).map(([file]) => file);
if (process.argv.includes('--check')) {
  if (old.length) console.error(`not what scripts/icons.mjs draws:\n  ${old.join('\n  ')}`);
  else console.log(`${drawings.size} drawings are as they should be`);
  process.exit(old.length ? 1 : 0);
}

const made = mkdtempSync(join(tmpdir(), 'icons-'));
const png = (size, text) => {
  writeFileSync(join(made, 'one.svg'), text);
  return execFileSync('rsvg-convert', ['-w', String(size), '-h', String(size), join(made, 'one.svg')], { maxBuffer: 1 << 26 });
};
const put = (file, content) => {
  mkdirSync(dirname(join(repo, file)), { recursive: true });
  writeFileSync(join(repo, file), content);
};
for (const [file, text] of drawings) put(file, text);
for (const [file, [size, text]] of pictures) put(file, png(size, text));

// For a Mac that does not take the one above; macOS 15 does, and shows the day's there. On the grid that Apple gives
// icons, 824 of 1024, and on whole pixels where it is small.
const onGrid = (size) => {
  const air = Math.floor((size * 100) / 1024);
  const unit = 1024 / size;
  return png(size, icon('day', { box: [air * unit, air * unit, (size - 2 * air) * unit], pixels: size - 2 * air }));
};
/** A file of pieces with four letters and a length before each. */
const pieces = (all) => Buffer.concat(all.map(([type, data]) => {
  const head = Buffer.alloc(8);
  head.write(type, 'latin1');
  head.writeUInt32BE(data.length + 8, 4);
  return Buffer.concat([head, data]);
}));
const icns = [['icp4', 16], ['icp5', 32], ['icp6', 64], ['ic07', 128], ['ic08', 256], ['ic09', 512], ['ic10', 1024], ['ic11', 32], ['ic12', 64], ['ic13', 256], ['ic14', 512]];
put('src-tauri/icons/icon.icns', pieces([['icns', pieces(icns.map(([type, size]) => [type, onGrid(size)]))]]));

/** One file with several sizes, as Windows has them, and browsers that take no drawings. */
function ico(sizes) {
  const all = sizes.map((size) => [size, png(size, sized('night', size))]);
  const list = Buffer.alloc(6 + 16 * all.length);
  list.writeUInt16LE(1, 2);
  list.writeUInt16LE(all.length, 4);
  let at = list.length;
  all.forEach(([size, data], i) => {
    const o = 6 + 16 * i;
    list.writeUInt8(size % 256, o);
    list.writeUInt8(size % 256, o + 1);
    list.writeUInt16LE(1, o + 4);
    list.writeUInt16LE(32, o + 6);
    list.writeUInt32LE(data.length, o + 8);
    list.writeUInt32LE(at, o + 12);
    at += data.length;
  });
  return Buffer.concat([list, ...all.map(([, data]) => data)]);
}
put('src-tauri/icons/icon.ico', ico([16, 24, 32, 48, 64, 256]));
put('public/favicon.ico', ico([16, 32, 48]));
rmSync(made, { recursive: true });
console.log(`${drawings.size} drawings, ${pictures.size + 3} pictures`);
