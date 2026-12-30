// The moving picture of the README: a walk through the demo, filmed picture by picture. The app's own clock is led by
// hand for it (`?film`), so every movement is there as it is, however long a picture takes.
//
//   bun run build:demo && bun scripts/tour.mjs [out.webp]
//
// It takes about two minutes. FPS=10 SHARP=1 makes a rough one quickly, FRAMES=/folder keeps the single pictures. Needs
// img2webp and a graphics card for the glass (GL=0 does without).
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { Hand, launch, serve, visit } from './walk.mjs';

const [out = 'docs/screenshots/tour.webp'] = process.argv.slice(2);
const fps = Number(process.env.FPS) || 25;
const sharp = Number(process.env.SHARP) || 1.5;
const size = [1200, 750];
const kept = process.env.FRAMES;
const folder = kept ?? mkdtempSync(join(tmpdir(), 'envelope-tour-'));
mkdirSync(folder, { recursive: true });

const site = await serve(process.env.DIST ?? fileURLToPath(new URL('../dist-demo', import.meta.url)));
const browser = await launch(process.env.GL !== '0');
const { context, page } = await visit(browser, {
  size,
  sharp,
  stands: true,
  session: { 'envelope.demo.banner': 'hidden', 'envelope.look.opened': '1' },
  set: { theme: 'dark' },
});
const w = new Hand(page);
const sees = await context.newCDPSession(page);
await page.goto(`${site.url}?film`);
await page.waitForFunction(() => window.__go);
// Until everything has come and lies still.
for (let i = 0; i < 40; i++) await page.evaluate(() => window.__go(50)), await page.waitForTimeout(20);

await page.evaluate(() => {
  const arrow = document.createElement('div');
  arrow.id = 'arrow';
  arrow.style.cssText = 'position:fixed;left:0;top:0;z-index:99999;pointer-events:none;transform-origin:3px 2px';
  arrow.innerHTML = '';
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  svg.setAttribute('width', '20');
  svg.setAttribute('height', '24');
  svg.setAttribute('viewBox', '0 0 20 24');
  svg.style.cssText = 'display:block;filter:drop-shadow(0 2px 3px #0009)';
  const path = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  path.setAttribute('d', 'M3 2v16.2l3.9-3.7 2.6 6.1 3-1.3-2.6-6h5.4z');
  path.setAttribute('fill', '#fff');
  path.setAttribute('stroke', '#111');
  path.setAttribute('stroke-width', '1.3');
  path.setAttribute('stroke-linejoin', 'round');
  svg.append(path);
  arrow.append(svg);
  document.body.append(arrow);
});

const clip = { x: 0, y: 0, width: size[0], height: size[1], scale: sharp };
let n = 0;
let [x, y] = [880, 560];
let down = 0;
const writes = [];
/** One picture further. */
async function next() {
  await page.evaluate(
    ([x, y, down, ms]) => {
      window.__go(ms);
      document.getElementById('arrow').style.transform = `translate(${x - 3}px, ${y - 2}px) scale(${1 - down * 0.14})`;
    },
    [x, y, down, 1000 / fps],
  );
  const { data } = await sees.send('Page.captureScreenshot', { format: 'png', optimizeForSpeed: true, clip });
  writes.push(writeFile(join(folder, `${String(n++).padStart(4, '0')}.png`), Buffer.from(data, 'base64')));
}
const rest = async (ms) => {
  for (let i = 0; i < Math.max(1, Math.round((ms * fps) / 1000)); i++) await next();
};
/** The way a hand moves: off quickly, and it arrives gently, on a slight arc. */
async function moves(to, ms, bend = 0.06) {
  const [a, b] = [[x, y], to];
  const steps = Math.max(2, Math.round((ms * fps) / 1000));
  for (let i = 1; i <= steps; i++) {
    const k = i / steps;
    const e = k * k * k * (k * (6 * k - 15) + 10);
    const arc = Math.sin(Math.PI * e) * bend;
    x = a[0] + (b[0] - a[0]) * e - (b[1] - a[1]) * arc;
    y = a[1] + (b[1] - a[1]) * e + (b[0] - a[0]) * arc;
    await page.mouse.move(x, y);
    await next();
  }
}
async function press() {
  down = 1;
  await page.mouse.down();
  await rest(70);
  await page.mouse.up();
  down = 0;
}
/** The middle of something, or a point in it. */
async function where(what, words, [kx, ky] = [0.5, 0.5]) {
  const b = await w.$(what, words).boundingBox();
  return [b.x + b.width * kx, b.y + b.height * ky];
}
const clicks = async (what, words, ms, at) => (await moves(await where(what, words, at), ms), await press());
async function types(words, each) {
  for (const c of words) await page.keyboard.type(c), await rest(each);
}

await page.mouse.move(x, y);
await rest(500);
const first = `data:image/png;base64,${(await sees.send('Page.captureScreenshot', { format: 'png', clip })).data}`;

// An invitation: the day it is about lies beside it, and the hour flows into it.
await clicks('.row.letter .sub', 'Product sync', 900, [0.6, 0.5]);
await rest(1000);
await clicks('.page .ask .seg button', 'Accept', 650);
await rest(1500);
await clicks('.page:not(.writer) .close', undefined, 600);
await rest(500);

// A letter is taken to an hour: it comes back then.
await moves(await where('.row.letter .sub', 'Photos from the weekend', [0.7, 0.5]), 650);
down = 1;
await page.mouse.down();
await rest(100);
await moves(await where('.cal', undefined, [0.6, 0.72]), 1000, 0.05);
// The day has moved on the way there.
const [hour] = await page.evaluate(() => [...document.querySelectorAll('.cal *')].filter((e) => !e.children.length && /^11\sAM$/.test(e.textContent)).map((e) => e.getBoundingClientRect()).filter((b) => b.width).map((b) => b.top + b.height / 2 + 5));
await moves([x + 6, hour], 520, 0.12);
await rest(300);
await page.mouse.up();
down = 0;
await rest(1000);

// A letter is written. The calendar reads along and says whether one is free then. When the letter is sent, the paper
// folds and becomes an envelope.
await clicks('.head .write', undefined, 700);
await moves([x - 70, y + 330], 620);
await types('pri', 80);
await rest(150);
await page.keyboard.press('Enter');
await rest(150);
await page.keyboard.press('Tab');
await types('Roadmap', 40);
await page.keyboard.press('Tab');
await types('It reads well. Tomorrow at ten?', 34);
await rest(1100);
for (let i = 0; i < 4; i++) await page.keyboard.press('Backspace'), await rest(50);
await types('eleven?', 50);
await rest(700);
await clicks('.writer .send', undefined, 650);
await rest(1500);

// The day becomes the week, the week the month.
await clicks('.two-ways button', 'Calendar', 800);
await rest(1100);
await clicks('.cal .seg button', 'Month', 700);
await rest(1100);
await clicks('.two-ways button', 'Mail', 800);
await rest(700);

// And from the beginning.
await page.evaluate((src) => {
  const img = document.createElement('img');
  img.src = src;
  img.id = 'first';
  img.style.cssText = 'position:fixed;inset:0;width:100vw;height:100vh;z-index:99998;opacity:0;pointer-events:none';
  document.body.append(img);
  return img.decode();
}, first);
const fades = Math.round(fps * 0.4);
const [a, b] = [[x, y], [880, 560]];
for (let i = 1; i <= fades; i++) {
  const k = i / fades;
  [x, y] = [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k];
  await page.evaluate((k) => (document.getElementById('first').style.opacity = String(k)), k);
  await next();
}
await Promise.all(writes);
await browser.close();
site.close();
console.log(`${n} pictures, ${(n / fps).toFixed(1)} s`);

if (out.endsWith('.webp')) {
  const all = Array.from({ length: n }, (_, i) => join(folder, `${String(i).padStart(4, '0')}.png`));
  execFileSync('img2webp', ['-loop', '0', '-lossy', '-q', process.env.Q ?? '55', '-m', '4', '-d', String(Math.round(1000 / fps)), ...all, '-o', out]);
  console.log('saved', out);
}
if (!kept) rmSync(folder, { recursive: true, force: true });
