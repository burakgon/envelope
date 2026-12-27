// The interface on a phone: serves the demo build (bun run build:demo) and uses it with a finger in
// Chromium, at two sizes, light and dark, in English, Turkish and German. Fails on any page error, on
// anything wider than the screen and on targets smaller than a fingertip.
//
// Usage: bun run build:demo && bun run e2e:phone
//   SHOTS=folder   keeps a picture of every screen      ALL=1   every size with every theme and language
//   DEMO=folder    another build of the demo            CHROMIUM=/path/to/chromium   a system browser
import { mkdirSync } from 'node:fs';
import { availableParallelism } from 'node:os';
import { chromium } from 'playwright';
import { small, wide } from './fingers.mjs';

const root = process.env.DEMO ?? new URL('../dist-demo', import.meta.url).pathname;
const shots = process.env.SHOTS;
if (shots) mkdirSync(shots, { recursive: true });

const SIZES = [[390, 844], [360, 740]];
const THEMES = ['light', 'dark'];
const LANGUAGES = ['en', 'tr', 'de'];
const every = SIZES.flatMap((size) => THEMES.flatMap((theme) => LANGUAGES.map((lang) => ({ size, theme, lang }))));
// Every size meets every theme and every language, and every language both themes.
const some = [[0, 'light', 'en'], [0, 'dark', 'tr'], [0, 'light', 'de'], [1, 'dark', 'en'], [1, 'light', 'tr'], [1, 'dark', 'de']];
const runs = process.env.ALL ? every : some.map(([size, theme, lang]) => ({ size: SIZES[size], theme, lang }));

const server = Bun.serve({
  port: 0,
  hostname: '127.0.0.1',
  async fetch(req) {
    const path = decodeURIComponent(new URL(req.url).pathname);
    const file = Bun.file(`${root}${path === '/' ? '/index.html' : path}`);
    return (await file.exists()) ? new Response(file) : new Response('none', { status: 404 });
  },
});
const url = `http://127.0.0.1:${server.port}/`;
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined });

let failed = 0;

async function walk({ size: [width, height], theme, lang }) {
  const name = `${width}x${height}-${theme}-${lang}`;
  const lines = [];
  const context = await browser.newContext({
    viewport: { width, height },
    deviceScaleFactor: 2,
    isMobile: true,
    hasTouch: true,
    colorScheme: theme,
    locale: lang,
    timezoneId: 'Europe/Istanbul',
  });
  await context.addInitScript(
    ([theme, language]) => {
      sessionStorage.setItem('envelope.demo.banner', 'hidden');
      localStorage.setItem('envelope.theme', theme);
      localStorage.setItem('envelope.demo.settings', JSON.stringify({ theme, language }));
    },
    [theme, lang],
  );
  const page = await context.newPage();
  page.setDefaultTimeout(5000);
  const problems = [];
  page.on('pageerror', (e) => problems.push(`page error: ${e.message}`));
  page.on('console', (m) => m.type() === 'error' && problems.push(`console error: ${m.text()}`));
  page.on('dialog', (d) => (problems.push(`browser dialog: ${d.message()}`), d.dismiss()));

  const cdp = await context.newCDPSession(page);
  const wait = (ms) => page.waitForTimeout(ms);
  const at = async (target) => {
    const box = await target.boundingBox();
    if (!box) throw new Error('not on the screen');
    return { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  };
  const touch = (type, points) => cdp.send('Input.dispatchTouchEvent', { type, touchPoints: points });
  /** A finger put down, moved and lifted. */
  async function drag(from, dx, dy, { steps = 14, hold = 0 } = {}) {
    await touch('touchStart', [from]);
    if (hold) await wait(hold);
    for (let i = 1; i <= steps; i++) {
      await touch('touchMove', [{ x: from.x + (dx * i) / steps, y: from.y + (dy * i) / steps }]);
      await wait(12);
    }
    await touch('touchEnd', []);
  }
  async function press(from, ms = 600) {
    await touch('touchStart', [from]);
    await wait(ms);
    await touch('touchEnd', []);
  }
  const $ = (selector, options) => page.locator(selector, options);
  const rows = $('.tab:not(.away) .row');
  const shown = (selector) => $(selector).first().waitFor({ state: 'visible' });
  const gone = (selector) => $(selector).first().waitFor({ state: 'hidden' });
  /** As soon as somebody can who has seen the screen: its entry in the history comes with the frame after it. */
  const back = async () => {
    await wait(150);
    await page.evaluate(() => history.back());
  };
  async function until(check, failure) {
    for (const end = Date.now() + 5000; Date.now() < end; await wait(60)) if (await check()) return;
    throw new Error(typeof failure === 'function' ? await failure() : failure);
  }
  /** One step at a time: what a finger did is over before the next. */
  let seen = 0;
  async function look(what) {
    await wait(420);
    const [out, missed] = [await page.evaluate(wide), await page.evaluate(small)];
    if (shots) await page.screenshot({ path: `${shots}/${name}-${String(++seen).padStart(2, '0')}-${what}.png` });
    if (out.length) problems.push(`${what}: wider than the screen: ${out.join(', ')}`);
    if (missed.length) problems.push(`${what}: too small for a finger: ${missed.join(', ')}`);
  }
  let broken = 0;
  async function step(what, run) {
    problems.length = 0;
    try {
      await run();
      if (problems.length) throw new Error(problems.join('\n       '));
      if (process.env.VERBOSE) lines.push(`  ok   ${what}`);
    } catch (e) {
      broken++;
      lines.push(`  FAIL ${what}\n       ${String(e.message ?? e).split('\n').slice(0, 6).join(' ')}`);
      if (shots) await page.screenshot({ path: `${shots}/${name}-FAIL-${what.replace(/\W+/g, '-')}.png` }).catch(() => {});
      // The next step starts from the list again.
      await page
        .evaluate(() => {
          addEventListener('pagehide', (e) => e.stopImmediatePropagation(), true);
          sessionStorage.removeItem('envelope.place');
        })
        .catch(() => {});
      await page.goto(url);
      await rows.first().waitFor().catch(() => {});
    }
  }
  const ids = () => rows.evaluateAll((all) => all.map((r) => r.id));

  await step('the list', async () => {
    await page.goto(url);
    await rows.first().waitFor();
    if ((await rows.count()) < 5) throw new Error('hardly any conversations');
    await look('list');
  });

  await step('a conversation opens, and back leads to the list where it was', async () => {
    const scroller = $('.tab:not(.away) .viewport');
    await scroller.evaluate((el) => el.scrollTo(0, 300));
    await wait(200);
    const top = await scroller.evaluate((el) => el.scrollTop);
    const third = rows.nth(4);
    await third.tap();
    await shown('.screen .reader .card');
    await $('.screen .reader iframe').first().waitFor({ state: 'visible' });
    await look('conversation');
    await back();
    await gone('.screen');
    const now = await scroller.evaluate((el) => el.scrollTop);
    if (Math.abs(now - top) > 2) throw new Error(`the list was at ${top} and is at ${now}`);
    await scroller.evaluate((el) => el.scrollTo(0, 0));
    await wait(200);
  });

  await step('a swipe archives, and Undo brings it back', async () => {
    const [first] = await ids();
    await drag(await at($(`#${first}`)), -Math.round(width * 0.6), 4);
    await until(async () => !(await ids()).includes(first), 'it is still in the list');
    await shown('.toast .action');
    await look('undo');
    await $('.toast .action').last().tap();
    await until(async () => (await ids()).includes(first), 'it did not come back');
  });

  await step('a swipe the other way marks as read or unread', async () => {
    const [first] = await ids();
    const unread = () => $(`#${first}`).evaluate((el) => el.classList.contains('unread'));
    const before = await unread();
    await drag(await at($(`#${first}`)), Math.round(width * 0.55), 3);
    await until(async () => (await unread()) !== before, 'nothing changed');
    await wait(350);
    await drag(await at($(`#${first}`)), Math.round(width * 0.55), 3);
    await until(async () => (await unread()) === before, 'it did not change back');
  });

  await step('a short swipe, and scrolling, do nothing', async () => {
    const before = await ids();
    await drag(await at(rows.first()), -30, 2);
    await wait(350);
    if ((await ids())[0] !== before[0] || (await $('.screen').count())) throw new Error('a short swipe did something');
    await drag(await at(rows.nth(5)), 6, -260);
    await wait(300);
    const top = await $('.tab:not(.away) .viewport').evaluate((el) => el.scrollTop);
    if (top < 100) throw new Error(`the list did not scroll (${top})`);
    if (await $('.screen').count()) throw new Error('scrolling opened a conversation');
    await $('.tab:not(.away) .viewport').evaluate((el) => el.scrollTo(0, 0));
    await wait(200);
  });

  await step('a long press starts to choose, and back ends it', async () => {
    await press(await at(rows.nth(1)));
    await shown('.acts');
    await rows.nth(2).tap();
    await until(async () => (await $('.row.checked').count()) === 2, async () => `${await $('.row.checked').count()} chosen`);
    await look('choosing');
    await back();
    await gone('.acts');
    if (await $('.row.checked').count()) throw new Error('some are still chosen');
  });

  await step('pulling the list down checks for mail', async () => {
    await drag(await at(rows.nth(1)), 0, 230, { steps: 20 });
    await until(async () => (await $('.puller').count()) > 0, 'nothing to pull');
  });

  await step('an answer is written, kept and found again', async () => {
    await rows.first().tap();
    await shown('.screen .reader .card');
    await wait(350);
    await $('.thumbs button').nth(4).tap();
    await shown('.screen.writing .ProseMirror');
    await $('.screen.writing .ProseMirror').tap();
    await page.keyboard.type('Thank you');
    await look('answer');
    await back();
    await gone('.screen.writing');
    await shown('.screen .reader');
    await back();
    await gone('.screen');
  });

  await step('a message with a file', async () => {
    await $('.fab').tap();
    await shown('.screen.writing');
    await $('.screen.writing .chips input').first().tap();
    await page.keyboard.type('maya');
    await shown('.suggest .opt');
    await look('suggestions');
    await $('.suggest .opt').first().tap();
    // Two quick taps at one place are a double tap, which Chromium takes for something else.
    await wait(400);
    await until(async () => (await $('.screen.writing .chip-addr').count()) === 1, 'nobody was added');
    await $('.screen.writing .subject input').tap();
    await page.keyboard.type('Plans');
    await $('.screen.writing .ProseMirror').tap();
    await page.keyboard.type('See the file.');
    await $('.screen.writing .ProseMirror').evaluate((el) => {
      const clipboardData = new DataTransfer();
      clipboardData.items.add(new File(['%PDF-1.4'], 'A plan with quite a long name for a phone.pdf', { type: 'application/pdf' }));
      el.dispatchEvent(new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }));
    });
    await shown('.screen.writing .att');
    await look('writing');
    await $('.screen.writing footer .send').tap();
    await gone('.screen.writing');
    await shown('.toast .action');
    await $('.toast .action').last().tap();
    await shown('.screen.writing');
    await back();
    await gone('.screen.writing');
  });

  await step('search', async () => {
    await $('.list .tools .icon-btn').last().tap();
    await shown('.list .search input');
    await page.keyboard.type('design');
    await page.keyboard.press('Enter');
    await wait(500);
    if (!(await rows.count())) throw new Error('nothing was found');
    await look('found');
    await rows.first().tap();
    await shown('.screen .reader .card');
    await back();
    await gone('.screen');
    if (!(await rows.count())) throw new Error('the results are gone');
    await back();
    await until(async () => (await $('.tabbar').count()) > 0, 'still searching');
  });

  await step('the mailboxes', async () => {
    await $('.list > header .icon-btn').first().tap();
    await shown('.drawer .sidebar');
    await look('mailboxes');
    await back();
    await gone('.drawer .sidebar');
  });

  await step('the settings, and back all the way', async () => {
    await $('.list > header .icon-btn').first().tap();
    await shown('.drawer .sidebar');
    await wait(300);
    await $('.drawer footer .item').last().tap();
    await shown('.window .tab');
    await look('settings');
    const tabs = await $('.window .tab').count();
    for (let i = 0; i < tabs; i++) {
      await $('.window .tab').nth(i).tap();
      await shown('.window .content h2');
      await look(`settings-${i + 1}`);
      await back();
      await until(async () => !(await $('.window .content h2').first().isVisible().catch(() => false)), 'still in the section');
    }
    await back();
    await gone('.window');
    await rows.first().waitFor();
  });

  await step('the calendar, in all of its views', async () => {
    await $('.tabbar button').nth(1).tap();
    for (const [i, view] of ['agenda', 'day', 'week', 'month'].entries()) {
      await $('.calendar .seg button').nth(i).tap();
      await wait(300);
      await look(view);
    }
    // A day of the month opens as the day, and back returns to the month.
    await $('.month .cell').nth(10).tap();
    await shown('.grid-wrap');
    await back();
    await shown('.month');
    await $('.calendar .seg button').nth(1).tap();
  });

  await step('a task with a time stands at its hour, and a tap opens it', async () => {
    await $('.tabbar button').nth(1).tap();
    await $('.calendar .seg button').nth(1).tap();
    await shown('.grid-wrap');
    const task = $('.ev .tchip', { hasText: 'Call Mom about her birthday dinner' }).first();
    await task.scrollIntoViewIfNeeded();
    await look('task-in-the-day');
    // Nothing can be dragged with a finger, so nothing says so.
    const tip = $('.grid-wrap .tip');
    if (await tip.count()) {
      if (/drag/i.test(await tip.innerText())) throw new Error('the tip speaks of dragging');
      await tip.locator('button').tap();
      await gone('.grid-wrap .tip');
    }
    await task.locator('.open').tap();
    await shown('.detail .times');
    await $('.detail .times .link').first().tap();
    await until(async () => (await $('.detail .times input').count()) === 2, 'no end was added');
    await look('task-times');
    await back();
    await gone('.detail');
  });

  await step('an event is added', async () => {
    await $('.tabbar button').nth(1).tap();
    await $('.fab').tap();
    await shown('.editor .title');
    await look('event');
    await $('.editor .title').tap();
    await page.keyboard.type('Dentist');
    await $('.editor footer .btn.primary').tap();
    await gone('.editor');
    await $('.calendar .seg button').nth(0).tap();
    await until(async () => (await $('.agenda .row', { hasText: 'Dentist' }).count()) > 0, 'it is not in the calendar');
    await $('.agenda .row', { hasText: 'Dentist' }).first().tap();
    await shown('.popover');
    await look('an-event');
    await back();
    await gone('.popover');
  });

  await step('an event for another day is shown once it is added', async () => {
    await $('.calendar .seg button').nth(1).tap();
    await shown('.grid-wrap');
    await $('.fab').tap();
    await shown('.editor .title');
    await $('.editor .title').tap();
    await page.keyboard.type('Another day');
    // The field shows the month below it; the first of the next one is another day whenever this runs.
    await $('.editor .dt .field').first().tap();
    await $('.mini .icon-btn').last().tap();
    await $('.mini .d:not(.other)').first().tap();
    await gone('.mini');
    await $('.editor footer .btn.primary').tap();
    await gone('.editor');
    const event = $('.grid-wrap .ev', { hasText: 'Another day' }).first();
    await event.waitFor();
    // On the screen, and not only in the page: its hour may be far below the one that was shown.
    const seen = () => event.evaluate((el) => { const { left, top, width } = el.getBoundingClientRect(); return el.contains(document.elementFromPoint(left + width / 2, top + 6)); });
    await until(seen, 'the event is not on the screen');
    await look('event-another-day');
    await $('.calendar .seg button').nth(0).tap();
  });

  await step('the contacts', async () => {
    await $('.tabbar button').nth(2).tap();
    await shown('.contacts .list .row');
    await look('contacts');
    await $('.contacts .list .row').first().tap();
    await shown('.contacts .hero');
    await look('contact');
    await back();
    await gone('.contacts .hero');
    await $('.fab').tap();
    await shown('.contacts .editor');
    await look('new-contact');
    await back();
    await gone('.contacts .editor');
  });

  await step('the tasks', async () => {
    await $('.tabbar button').nth(3).tap();
    await shown('.tasks .task');
    await look('tasks');
    await $('.tasks .task').nth(2).tap();
    await shown('.tasks .detail .head');
    await look('task');
    await back();
    await gone('.tasks .detail .head');
    // The tab was opened from the mail: back is there again.
    await back();
    await until(async () => (await $('.tab:not(.away) .row').count()) > 0, 'not back in the mail');
  });

  await step('loading the page again shows the same conversation', async () => {
    const [, second] = await ids();
    await $(`#${second}`).tap();
    await shown('.screen .reader h2');
    const subject = await $('.screen .reader h2').first().textContent();
    await wait(200);
    await page.reload();
    await shown('.screen .reader h2');
    const now = await $('.screen .reader h2').first().textContent();
    if (now !== subject) throw new Error(`"${now}" instead of "${subject}"`);
    await back();
    await gone('.screen');
  });

  await step('a link opens a conversation over the list', async () => {
    const [, , third] = await ids();
    await page.goto(`${url}?open=thread&id=${third.replace('thread-', '')}`);
    await shown('.screen .reader h2');
    if (new URL(page.url()).search) throw new Error(`the address still says ${new URL(page.url()).search}`);
    await back();
    await gone('.screen');
    await rows.first().waitFor();
  });

  await context.close();
  failed += broken;
  console.log([`${broken ? 'FAIL' : 'ok  '} ${name}`, ...lines].join('\n'));
}

const only = process.argv[2];
// They wait more than they work.
const jobs = Number(process.env.JOBS) || Math.max(3, Math.min(6, Math.floor(availableParallelism() / 3)));
const queue = runs.filter(({ size, theme, lang }) => !only || `${size.join('x')}-${theme}-${lang}`.includes(only));
await Promise.all(
  Array.from({ length: jobs }, async () => {
    for (let run = queue.shift(); run; run = queue.shift()) await walk(run);
  }),
);
await browser.close();
server.stop(true);
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
