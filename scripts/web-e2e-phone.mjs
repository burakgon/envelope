// The first minutes of somebody who opens Envelope on a phone: the built web app (bun run build:web) against
// the stand-in server (web-server.mjs) in Chromium, with a finger, at 390x844: an account with a passkey, a
// mailbox, reading, answering, the calendar, installing it, and opening it again without a network.
//
// Usage: bun run build:web && bun scripts/web-e2e-phone.mjs
//   DIST=folder of the build   SHOTS=folder for pictures   LANGUAGE=tr   THEME=dark   SIZE=360x740
//   JOBS=1   one after the other instead of the settings beside the rest
//   BASE=address of a server that runs already, with MAIL='{"imap":…,"smtp":…,"caldav":…}': ports of a mail
//   server on this computer (scripts/devserver), whose mailbox is added by hand.
import { spawn } from 'node:child_process';
import { mkdirSync } from 'node:fs';
import { chromium } from 'playwright';
import { small, wide } from './fingers.mjs';
import { inParts } from './parts.mjs';

const PORT = Number(process.env.PORT ?? 18730);
const real = process.env.BASE;
// The settings have many pages to look at. Both parts sign in and add a mailbox first.
if (!real && !process.env.PART && process.env.JOBS !== '1') {
  await inParts(import.meta.url, ['rest', 'settings'], 2, (i) => ({ PORT: String(PORT + i) }));
}
const part = process.env.PART;
const base = real ?? `http://localhost:${PORT}`;
const language = process.env.LANGUAGE ?? 'en';
const theme = process.env.THEME ?? 'light';
const [width, height] = (process.env.SIZE ?? '390x844').split('x').map(Number);
const words = await Bun.file(new URL(`../src/lib/i18n/locales/${language}.json`, import.meta.url)).json();
const shots = process.env.SHOTS;
if (shots) mkdirSync(shots, { recursive: true });

let server;
if (!real) {
  server = spawn('bun', [new URL('./web-server.mjs', import.meta.url).pathname], { env: { ...process.env, PORT: String(PORT) }, stdio: ['ignore', 'pipe', 'inherit'] });
  await new Promise((ready, no) => {
    server.stdout.on('data', ready);
    server.on('exit', () => no(new Error('the stand-in server did not start')));
  });
}

const browser = await chromium.launch({ executablePath: process.env.CHROMIUM || undefined });
const context = await browser.newContext({
  viewport: { width, height },
  deviceScaleFactor: 2,
  isMobile: true,
  hasTouch: true,
  colorScheme: theme,
  locale: language,
  timezoneId: 'Europe/Istanbul',
});
context.setDefaultTimeout(12_000);
const page = await context.newPage();
const cdp = await context.newCDPSession(page);
await cdp.send('WebAuthn.enable');
await cdp.send('WebAuthn.addVirtualAuthenticator', {
  options: { protocol: 'ctap2', transport: 'internal', hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true },
});

const problems = [];
/** What the browser reports by itself: that nobody is signed in yet, and what a step provokes. */
let expected = /$^/;
// An answer of the server that nobody took is an object, of which the browser only says that.
await context.addInitScript(() => addEventListener('unhandledrejection', (e) => e.reason instanceof Error || console.error(`nobody took ${JSON.stringify(e.reason)}`)));
page.on('pageerror', (e) => problems.push(`page error: ${e.message}`));
page.on('console', (m) => {
  if (m.type() !== 'error' || expected.test(m.text())) return;
  if (/401/.test(m.text()) && m.location().url.endsWith('/api/session')) return;
  if (/base URI to .* violates/.test(m.text())) return;
  problems.push(`console error: ${m.text()} (${m.location().url})`);
});

const $ = (selector, options) => page.locator(selector, options);
const say = (key) => words[key];
const button = (key) => page.getByRole('button', { name: say(key), exact: true });
const wait = (ms) => page.waitForTimeout(ms);
const shown = (selector) => $(selector).first().waitFor({ state: 'visible' });
const gone = (selector) => $(selector).first().waitFor({ state: 'hidden' });
/** As soon as somebody can who has seen the screen: its entry in the history comes with the frame after it. */
const back = async () => {
  await wait(150);
  await page.evaluate(() => history.back());
};
const rows = $('.tab:not(.away) .row');
async function until(check, failure, ms = 8000) {
  for (const end = Date.now() + ms; Date.now() < end; await wait(80)) if (await check()) return;
  throw new Error(typeof failure === 'function' ? await failure() : failure);
}
let seen = 0;
async function look(what) {
  await wait(420);
  const [out, missed] = [await page.evaluate(wide), await page.evaluate(small)];
  if (shots) await page.screenshot({ path: `${shots}/${String(++seen).padStart(2, '0')}-${what}.png` });
  if (out.length) problems.push(`${what}: wider than the screen: ${out.join(', ')}`);
  if (missed.length) problems.push(`${what}: too small for a finger: ${missed.join(', ')}`);
}
let failed = 0;
async function step(what, run, only) {
  if (part && only && part !== only) return;
  problems.length = 0;
  const from = performance.now();
  try {
    await run();
    if (problems.length) throw new Error(problems.join('\n     '));
    console.log(`ok   ${what} (${Math.round(performance.now() - from)} ms)`);
  } catch (e) {
    failed++;
    console.log(`FAIL ${what}\n     ${String(e.message ?? e).split('\n').slice(0, 8).join('\n     ')}`);
    if (shots) await page.screenshot({ path: `${shots}/FAIL-${what.replace(/\W+/g, '-').slice(0, 60)}.png` }).catch(() => {});
    await context.setOffline(false);
  }
  expected = /$^/;
}

// ----- an account, and a mailbox -------------------------------------------------------------

await step('the page to sign in', async () => {
  await page.goto(base);
  await button('cloud.signIn.passkey').waitFor();
  await look('sign-in');
});

await step('an account with a passkey', async () => {
  await page.goto(`${base}/?invite=dev`);
  await page.getByLabel(say('cloud.create.name'), { exact: true }).fill('Alex Morgan');
  await look('create');
  await button('cloud.create.passkey').tap();
  await button('cloud.recovery.written').waitFor();
  await look('recovery');
  await button('cloud.recovery.written').tap();
  await shown('.screen .welcome');
  await look('welcome');
});

await step('a mailbox', async () => {
  await $('.welcome .btn.primary').tap();
  await shown('.prov');
  await look('providers');
  if (!real) {
    await $('.prov').filter({ hasText: 'Google' }).tap();
    await shown('.actions .btn.primary');
    await look('google');
    // On a phone the provider's page comes in this tab: a second window would hide what waits for it.
    await $('.actions .btn.primary').tap();
    await page.getByRole('link', { name: 'Allow' }).tap();
    await page.waitForURL(`${base}/`);
  } else {
    const { imap, smtp, caldav } = JSON.parse(process.env.MAIL);
    await $('.prov').last().tap();
    await shown('#pw-name');
    await look('password');
    await $('#pw-name').fill('Alex Morgan');
    await $('#pw-email').fill('alex@envelope.test');
    await $('#pw-pass').fill('password');
    if (!(await $('.adv').count())) await $('.adv-toggle').tap();
    await shown('.adv');
    // The servers of an address are looked for as it is typed; ours are put in after that.
    await wait(2500);
    const srv = $('.srv');
    for (const [i, port] of [imap, smtp].entries()) {
      await srv.nth(i).locator('.sec').selectOption(i ? 'none' : 'tls');
      await srv.nth(i).locator('input').first().fill('127.0.0.1');
      await srv.nth(i).locator('.port').fill(String(port));
    }
    await $('#pw-caldav').fill(`http://127.0.0.1:${caldav}/`);
    await $('.check input').last().check();
    await look('servers');
    await $('.actions .btn.primary').tap();
  }
  await shown('.screen .success');
  await look('done');
  await $('.screen .actions .btn.primary, .screen .welcome .btn.primary').first().tap();
  await gone('.screen .success');
  await rows.nth(2).waitFor({ timeout: 25_000 });
  await look('inbox');
});

// ----- reading, answering, the calendar -----------------------------------------------------------

await step('reading, and back', async () => {
  await rows.nth(1).tap();
  await shown('.screen .reader .card');
  await $('.screen .reader iframe').first().waitFor();
  await look('conversation');
  await back();
  await gone('.screen');
}, 'rest');

await step('answering', async () => {
  await rows.nth(1).tap();
  await shown('.screen .reader .quick .qr');
  await $('.reader .quick .qr').first().tap();
  await shown('.screen.writing .ProseMirror');
  await $('.screen.writing .ProseMirror').tap();
  await page.keyboard.type('Thank you, see you then.');
  await look('answer');
  await $('.screen.writing footer .send-main').tap();
  await gone('.screen.writing');
  await shown('.toast');
  // As long as it can still be taken back.
  await until(async () => !(await $('.toast .action').count()), 'it was not sent', 20_000);
  if (await $('.toast.error').count()) throw new Error(await $('.toast.error').innerText());
  await back();
  await gone('.screen');
}, 'rest');

await step('the calendar, with something new in it', async () => {
  await $('.tabbar button').nth(1).tap();
  await shown('.calendar');
  await look('calendar');
  await $('.fab').tap();
  await shown('.editor');
  await $('.editor header input').first().fill('Dentist');
  await look('event');
  await $('.editor footer .btn.primary').tap();
  await gone('.editor');
  await until(async () => (await page.locator('.calendar', { hasText: 'Dentist' }).count()) > 0, 'the event is not there');
  await look('calendar-after');
  await back();
  await shown('.tab:not(.away) .row');
}, 'rest');

await step('the settings of the account', async () => {
  await $('.tab:not(.away) header .icon-btn').first().tap();
  await shown('.drawer');
  await $('.drawer footer .item').last().tap();
  await shown('.window .tab');
  const names = ['cloud.account.title', 'cloud.devices.title', 'cloud.agents.title', 'settings.tab.notifications'];
  const tabs = await $('.window .tab').allInnerTexts();
  for (const [i, tab] of tabs.entries()) {
    await $('.window .tab').nth(i).tap();
    await wait(500);
    await look(`settings-${i + 1}`);
    await back();
    await until(async () => (await $('.window .tab').count()) === tabs.length, `${tab}: back did not lead to the list`);
  }
  if (tabs.length < names.length) throw new Error(`only ${tabs.join(', ')}`);
  await back();
  await gone('.window');
}, 'settings');

// ----- as an app of its own ---------------------------------------------------------------------------

await step('it can be installed', async () => {
  await page.evaluate(() => navigator.serviceWorker.ready.then(() => {}));
  const { errors, url } = await cdp.send('Page.getAppManifest');
  if (errors.length) throw new Error(errors.map((e) => e.message).join('; '));
  if (!url) throw new Error('there is no manifest');
  const { installabilityErrors } = await cdp.send('Page.getInstallabilityErrors');
  // A context of a test keeps nothing, as a private window: that is the only thing that may be in the way.
  const other = installabilityErrors.filter((e) => e.errorId !== 'in-incognito');
  if (other.length) throw new Error(JSON.stringify(other));
}, 'rest');

await step('it opens again, and without a network too', async () => {
  await page.reload();
  await rows.nth(2).waitFor();
  await until(() => page.evaluate(() => !!navigator.serviceWorker.controller), 'the worker does not have the page');
  // What is on the screen is kept a moment later.
  await wait(2000);
  expected = /ERR_INTERNET_DISCONNECTED|ERR_FAILED|Failed to load|Failed to fetch/;
  await context.setOffline(true);
  await page.reload();
  await rows.nth(2).waitFor();
  await look('offline');
  await rows.nth(1).tap();
  await $('.screen .reader iframe').first().waitFor();
  await look('offline-conversation');
  await back();
  await gone('.screen');
  await context.setOffline(false);
  await wait(600);
}, 'rest');

const drawer = async () => {
  await $('.tab:not(.away) header .icon-btn').first().tap();
  await shown('.drawer footer');
  await wait(300);
};
await step('the keyboard does not cover the field it is for', async () => {
  await drawer();
  await $('.drawer footer .item').last().tap();
  await page.locator('.window .tab', { hasText: say('cloud.account.title') }).first().tap();
  await page.getByRole('button', { name: say('cloud.account.deleteOpen'), exact: true }).tap();
  const field = $('.cloud-section form input.name').last();
  await field.waitFor();
  if (!(await field.evaluate((el) => el === document.activeElement))) throw new Error('the field does not have the focus');
  await page.setViewportSize({ width, height: height - 340 });
  await until(() => page.evaluate(() => document.documentElement.hasAttribute('data-keyboard')), 'the keyboard was not noticed');
  await wait(400);
  await look('keyboard');
  const { top, bottom } = await field.evaluate((el) => { const { top, bottom } = el.getBoundingClientRect(); return { top, bottom }; });
  const seen = await field.evaluate((el) => { const { left, top, width, height } = el.getBoundingClientRect(); return el === document.elementFromPoint(left + width / 2, top + height / 2); });
  if (!seen || top < 0 || bottom > height - 340) throw new Error(`the field is at ${Math.round(top)} to ${Math.round(bottom)} of ${height - 340}`);
  await page.setViewportSize({ width, height });
  await page.goto(base);
  await rows.nth(2).waitFor();
}, 'rest');

await step('an address of another app opens a message to it', async () => {
  await page.goto(`${base}/?mailto=${encodeURIComponent('mailto:maya@example.com?subject=Hello')}`);
  await shown('.screen.writing');
  await until(async () => (await $('.screen.writing .subject input').inputValue()) === 'Hello', 'the subject is missing');
  await look('mailto');
  await back();
  await gone('.screen.writing');
}, 'rest');

await step('the drawer offers to install it', async () => {
  await page.evaluate(() => {
    const offer = new Event('beforeinstallprompt', { cancelable: true });
    offer.prompt = async () => void (window.asked = (window.asked ?? 0) + 1);
    dispatchEvent(offer);
    if (!offer.defaultPrevented) throw new Error('the browser would show it over the mail');
  });
  await drawer();
  await look('drawer');
  await page.locator('.drawer footer .item', { hasText: say('phone.install') }).tap();
  await until(() => page.evaluate(() => window.asked === 1), 'the browser was not asked');
  await drawer();
  if (await page.locator('.drawer footer .item', { hasText: say('phone.install') }).count()) throw new Error('an offer that was taken is still there');
  await back();
  await gone('.drawer');
}, 'rest');

await step('on an iPhone it says how', async () => {
  await page.addInitScript(() => Object.defineProperty(navigator, 'standalone', { value: false }));
  await page.reload();
  await rows.nth(2).waitFor();
  await drawer();
  await page.locator('.drawer footer .item', { hasText: say('phone.install') }).tap();
  await page.getByText(say('phone.installAdd')).waitFor();
  await look('install');
  await back();
  await gone('.sheet-layer');
}, 'rest');

await step('an installed app stays when back would lead to the page of a provider', async () => {
  await page.addInitScript(() => {
    const asked = window.matchMedia.bind(window);
    window.matchMedia = (query) => (/display-mode/.test(query) ? Object.assign(new EventTarget(), { matches: true, media: query }) : asked(query));
    // The small Chromium of the tests has no badge, and ends when it is asked for one.
    for (const name of ['setAppBadge', 'clearAppBadge']) Object.defineProperty(Navigator.prototype, name, { value: undefined });
  });
  await page.goto('data:text/html,<title>Provider</title>');
  await page.goto(base);
  await rows.nth(2).waitFor();
  await page.evaluate(() => (window.still = true));
  await rows.nth(1).tap();
  await shown('.screen .reader .card');
  await back();
  await gone('.screen');
  for (let i = 0; i < 2; i++) {
    await back();
    await wait(500);
    if (!(await page.evaluate(() => window.still))) throw new Error('back left the app');
  }
  await rows.nth(1).tap();
  await shown('.screen .reader .card');
  await page.reload();
  await shown('.screen .reader .card');
  await back();
  await gone('.screen');
}, 'rest');

await browser.close();
server?.kill();
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
