// Captures README screenshots from the in-browser demo.
// Usage: bun run demo (in another terminal), then: bun scripts/screenshots.mjs [outDir]
// (CHROMIUM=/path/to/chromium to use a system browser instead of Playwright's,
// NOW=2026-12-28T09:12 for another day than today)
import { chromium } from 'playwright';
import { mkdirSync } from 'node:fs';

const out = process.argv[2] ?? 'docs/screenshots';
const url = process.env.DEMO_URL ?? 'http://127.0.0.1:1420/';
mkdirSync(out, { recursive: true });

const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM || undefined,
  args: ['--font-render-hinting=none'],
});

async function shot(name, { theme = 'light', width = 1440, height = 900, actions = async () => {} } = {}) {
  const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: 2, colorScheme: theme });
  if (process.env.NOW) await page.clock.install({ time: new Date(process.env.NOW) });
  await page.addInitScript((t) => {
    localStorage.setItem('envelope.theme', t);
    localStorage.setItem('envelope.demo.settings', JSON.stringify({ theme: t, taskTimeTip: false }));
    sessionStorage.setItem('envelope.demo.banner', 'hidden');
  }, theme);
  await page.goto(url);
  await page.waitForSelector('.row', { timeout: 15000 });
  await page.waitForTimeout(400);
  await actions(page);
  if (!name.includes('compose') && !name.includes('palette')) await page.mouse.move(width - 5, height - 5);
  await page.waitForTimeout(500);
  await page.screenshot({ path: `${out}/${name}.png` });
  await page.close();
  console.log('saved', name);
}

const openFirst = async (page) => {
  await page.locator('.row').first().click();
  await page.waitForTimeout(700);
};

const only = process.argv[3];
const jobs = {
  'inbox-light': () => shot('inbox-light', { actions: openFirst }),
  'inbox-dark': () => shot('inbox-dark', { theme: 'dark', actions: openFirst }),
  thread: () => shot('thread', { actions: async (p) => { await p.locator('.row', { hasText: 'Q4 roadmap' }).click(); await p.waitForTimeout(600); } }),
  compose: () => shot('compose', { actions: async (p) => { await openFirst(p); await p.keyboard.press('c'); await p.waitForTimeout(300); await p.keyboard.type('pri'); await p.mouse.move(1100, 160); await p.waitForTimeout(400); } }),
  palette: () => shot('palette', { theme: 'dark', actions: async (p) => { await openFirst(p); await p.keyboard.press('Control+k'); await p.keyboard.type('arch'); } }),
  'ai-summary': () => shot('ai-summary', { actions: async (p) => { await p.locator('.row', { hasText: 'Q4 roadmap' }).click(); await p.waitForTimeout(400); await p.locator('.pill', { hasText: 'Summarize' }).click(); await p.waitForTimeout(3500); await p.locator('.pill', { hasText: 'Suggest replies' }).click(); await p.waitForTimeout(2000); } }),
  'ai-ask': () => shot('ai-ask', { theme: 'dark', actions: async (p) => { await openFirst(p); await p.keyboard.press('Control+k'); await p.keyboard.type('When is my flight to Berlin?'); await p.waitForTimeout(300); await p.locator('.row', { hasText: 'Ask AI' }).click(); await p.waitForTimeout(3500); } }),
  'calendar-week': () => shot('calendar-week', { actions: async (p) => { await p.locator('.modes button', { hasText: 'Calendar' }).click(); await p.waitForTimeout(900); } }),
  'calendar-month': () => shot('calendar-month', { theme: 'dark', actions: async (p) => { await p.locator('.modes button', { hasText: 'Calendar' }).click(); await p.waitForTimeout(400); await p.keyboard.press('m'); await p.waitForTimeout(800); } }),
  'calendar-event': () => shot('calendar-event', { actions: async (p) => { await p.locator('.modes button', { hasText: 'Calendar' }).click(); await p.waitForTimeout(900); await p.locator('.ev .evc', { hasText: 'Roadmap' }).first().click(); await p.waitForTimeout(700); } }),
  'calendar-editor': () => shot('calendar-editor', { theme: 'dark', actions: async (p) => { await p.locator('.modes button', { hasText: 'Calendar' }).click(); await p.waitForTimeout(600); await p.keyboard.press('c'); await p.waitForTimeout(200); await p.keyboard.type('Design review'); await p.waitForTimeout(200); await p.locator('.editor input.field').nth(1).click(); await p.waitForTimeout(400); } }),
  contacts: () => shot('contacts', { actions: async (p) => { await p.locator('.modes button[aria-label="Contacts"]').click(); await p.waitForTimeout(500); await p.locator('.contacts .row', { hasText: 'Maya Chen' }).click(); await p.waitForTimeout(800); } }),
  tasks: () => shot('tasks', { actions: async (p) => { await p.locator('.modes button[aria-label="Tasks"]').click(); await p.waitForTimeout(500); await p.locator('.tasks .task', { hasText: 'Send onboarding notes' }).click(); await p.waitForTimeout(800); } }),
  'tasks-upcoming': () => shot('tasks-upcoming', { theme: 'dark', actions: async (p) => {
    await p.locator('.modes button[aria-label="Tasks"]').click();
    await p.waitForTimeout(500);
    await p.locator('.sidebar .item', { hasText: 'Upcoming' }).first().click();
    await p.waitForTimeout(500);
    await p.locator('.quick input').click();
    await p.keyboard.type('Book the flights for Cappadocia friday 10am !');
    await p.waitForTimeout(600);
  } }),
  invite: () => shot('invite', { actions: async (p) => { await p.locator('.row', { hasText: 'Product sync' }).first().click(); await p.waitForTimeout(900); } }),
  settings: () => shot('settings', { actions: async (p) => { await p.keyboard.press('Control+,'); await p.waitForTimeout(200); await p.locator('.tab', { hasText: 'Appearance' }).click(); } }),
  scheduling: () => shot('scheduling', { actions: async (p) => {
    await p.locator('.modes button', { hasText: 'Calendar' }).click();
    await p.waitForTimeout(600);
    await p.locator('button.compose').first().click();
    await p.waitForTimeout(300);
    await p.keyboard.type('Design review');
    const guests = p.locator('.people input').first();
    for (const email of ['maya@northwind.design', 'daniel@northwind.design']) {
      await guests.click();
      await guests.type(email);
      await p.keyboard.press('Enter');
    }
    await p.waitForTimeout(900);
    await p.locator('button', { hasText: 'Next time everyone is free' }).click();
    await p.waitForTimeout(900);
  } }),
  encryption: () => shot('encryption', { theme: 'dark', actions: async (p) => { await p.keyboard.press('Control+,'); await p.waitForTimeout(200); await p.locator('.tab', { hasText: 'Encryption' }).click(); await p.waitForTimeout(400); } }),
};
for (const [name, job] of Object.entries(jobs)) {
  if (!only || only === name) await job();
}
await browser.close();
