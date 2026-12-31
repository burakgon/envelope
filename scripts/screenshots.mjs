// The pictures of the README (WebP, at twice the size) and of the app's page in software centres (PNG), out of the
// demo. scripts/tour.mjs makes the moving one.
//
//   bun run build:demo && bun scripts/screenshots.mjs [folder] [names]
//
// Needs cwebp. With this computer's graphics card, for the glass; GL=0 without one. CHROMIUM=/path for a system
// browser, AT=2026-12-28T09:12 for another day.
import { execFileSync } from 'node:child_process';
import { mkdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { Thumb } from './thumb.mjs';
import { Hand, launch, serve, visit } from './walk.mjs';

const [out = 'docs/screenshots', ...only] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const site = await serve(process.env.DIST ?? fileURLToPath(new URL('../dist-demo', import.meta.url)));
const browser = await launch(process.env.GL !== '0');
const kept = { session: { 'envelope.demo.banner': 'hidden', 'envelope.look.opened': '1' }, local: { 'envelope.look.ways': '1' } };

const webp = (name, png) => execFileSync('cwebp', ['-quiet', '-q', '84', '-m', '6', '-alpha_q', '90', '-o', `${out}/${name}.webp`, '--', '-'], { input: png });
/** The page for software centres names those it shows. */
const centres = readFileSync(fileURLToPath(new URL('../packaging/linux/io.github.burakgon.Envelope.metainfo.xml', import.meta.url)), 'utf8');

/** A letter that is open, with the day beside it. */
const letter = (w) => w.open('New onboarding flow');
const asks = async (w, words) => {
  await w.key('Control+k');
  await w.type(words);
};

/** What each shows: how it is reached, and what else is different about it. */
const pictures = {
  'inbox-dark': { run: letter },
  'inbox-light': { theme: 'light', run: letter },
  invite: { run: (w) => w.open('Tokyo office tour') },
  compose: {
    run: async (w) => {
      await w.write('priya', 'Roadmap review', 'Hi Priya,\n\nthe draft reads well. Could we go through the milestones together?');
      await w.click('.writer .acts .icon[title="Suggest free times"]');
      await w.wait(900);
    },
  },
  'calendar-week': { run: (w) => w.calendar() },
  'calendar-month': {
    theme: 'light',
    run: async (w) => {
      await w.calendar();
      await w.click('.cal .seg button', 'Month');
      await w.wait(900);
    },
  },
  scheduling: {
    run: async (w) => {
      await w.calendar();
      await w.click('.cal .write.new');
      await w.sees('.card .framed .name');
      await w.type('Design review');
      await w.key('Enter');
      await w.wait(500);
      await w.page.locator('.cal .ev', { hasText: 'Design review' }).filter({ hasText: '10:00 AM' }).click();
      await w.sees('.card .note .name');
      await w.wait(300);
      await w.click('.card .note .extra[data-id=invite]');
      for (const who of ['maya', 'daniel']) await w.type(who), await w.wait(500), await w.key('Enter'), await w.wait(400);
      await w.wait(900);
    },
  },
  tasks: {
    run: async (w) => {
      await w.place('todo');
      await w.click('.row.task .who', 'Send onboarding notes');
      await w.sees('.page.job .name');
      await w.wait(700);
    },
  },
  contacts: {
    run: async (w) => {
      await w.place('people');
      await w.click('.row.person .who', 'Priya Raman');
      await w.sees('.page.somebody h1');
      await w.wait(900);
    },
  },
  accounts: {
    run: async (w) => {
      await w.settings('Accounts');
      await w.click('.page .acc-head', 'Work');
      await w.wait(900);
    },
  },
  search: {
    run: async (w) => {
      await asks(w, 'from:maya');
      await w.wait(900);
    },
  },
  'ai-summary': {
    theme: 'light',
    run: async (w) => {
      await w.open('Offsite planning');
      await w.click('.page button', 'Summarize');
      await w.wait(2600);
    },
  },
  'ai-ask': {
    run: async (w) => {
      await asks(w, 'When is my flight to Berlin?');
      await w.sees('.row b, .row .who', 'Ask');
      await w.key('Enter');
      await w.wait(3200);
    },
  },
};

/** Phones beside each other: the inbox, an invitation, the day pulled up below the letters, and the week. */
const phones = [
  async () => {},
  async (w) => {
    await (await w.find('.row.letter .sub', 'Tokyo office tour')).tap();
    await w.sees('.page:not(.writer) .ask');
  },
  async (w) => {
    const [x, y] = await w.middle('.next-up');
    await w.down(x, y);
    await w.to(x, y - 330, 700);
    await w.wait(250);
    await w.up();
  },
  async (w) => {
    await w.day();
    await w.view(2);
  },
];
async function phone() {
  const size = [390, 844];
  const all = await Promise.all(phones.map(async (run) => {
    const o = { ...kept, size, touch: true, sharp: 2, set: { theme: 'dark' } };
    const { context, page } = await visit(browser, o);
    const w = new Thumb(page, context, { ...o, name: 'phone' });
    await page.goto(site.url);
    await w.sees('.row.letter .sub');
    await w.wait(500);
    await run(w);
    await w.wait(1200);
    const picture = await page.screenshot();
    await context.close();
    return `data:image/png;base64,${picture.toString('base64')}`;
  }));
  const page = await browser.newPage({ viewport: { width: 1260, height: 640 }, deviceScaleFactor: 2 });
  await page.setContent(`<style>body { margin: 0; padding: 10px; display: flex; gap: 20px; } img { width: 290px; border-radius: 36px; box-shadow: 0 0 0 1px #6668, 0 0 0 5px #111, 0 0 0 6px #6666; }</style>${all.map((src) => `<img src="${src}">`).join('')}`);
  await page.waitForTimeout(300);
  webp('phone', await page.screenshot({ omitBackground: true, clip: { x: 0, y: 0, width: 4 * 290 + 3 * 20 + 20, height: Math.round((290 * 844) / 390) + 20 } }));
  await page.close();
  console.log('saved', 'phone');
}

if (!only.length || only.includes('phone')) await phone();
for (const [name, { run, theme = 'dark', size = [1440, 900], set }] of Object.entries(pictures)) {
  if (only.length && !only.includes(name)) continue;
  const { context, page } = await visit(browser, { ...kept, size, theme, sharp: 2, set: { theme, ...set } });
  const w = new Hand(page);
  try {
    await page.goto(site.url);
    await w.sees('.row.letter .sub');
    await w.wait(500);
    await run(w);
    // Nothing is under the pointer.
    await page.mouse.move(size[0] - 3, size[1] - 3);
    await w.wait(700);
  } catch (e) {
    console.log(`FAIL ${name}: ${String(e.message ?? e).split('\n')[0]}`);
    process.exitCode = 1;
  }
  webp(name, await page.screenshot());
  if (centres.includes(`/${name}.png`)) await page.screenshot({ path: `${out}/${name}.png`, scale: 'css' });
  await context.close();
  console.log('saved', name);
}
await browser.close();
site.close();
