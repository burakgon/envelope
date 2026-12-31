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
import { inParts } from './parts.mjs';
import { Thumb } from './thumb.mjs';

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
const catalog = (code) => Bun.file(new URL(`../src/lib/i18n/locales/${code}.json`, import.meta.url)).json();
const words = { ...(await catalog('en')), ...(await catalog(language)) };
const shots = process.env.SHOTS;
if (shots) mkdirSync(shots, { recursive: true });

let server;
if (!real) {
  server = spawn('bun', [new URL('./web-server.mjs', import.meta.url).pathname], { env: { ...process.env, PORT: String(PORT), FOR: String(process.pid) }, stdio: ['ignore', 'pipe', 'inherit'] });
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

const w = new Thumb(page, context, { size: [width, height], lang: language, shots, name: part ?? 'phone' });
const say = (key) => words[key];
const button = (key) => page.getByRole('button', { name: say(key), exact: true });
const LETTER = '.row.letter .sub';
const PAGE = '.page:not(.writer)';
/** Which letter is so far down, by its subject. */
const nth = async (n) => {
  await w.until(async () => (await w.subjects()).length > n, async () => `there are too few letters${(await page.evaluate(() => navigator.onLine)) ? '' : ' without a network'}: ${JSON.stringify(await w.subjects())}, and it says “${await w.words('.head')}”`);
  return (await w.subjects())[n];
};
async function until(check, failure, ms = 8000) {
  for (const end = Date.now() + ms; Date.now() < end; await w.wait(80)) if (await check()) return;
  throw new Error(typeof failure === 'function' ? await failure() : failure);
}
/** Nothing sticks out, and everything is large enough for a finger. */
async function look(what) {
  await w.look(what);
  const bad = [...w.bad.values()].map(([x]) => x);
  w.bad.clear();
  for (const x of bad) problems.push(`${what}: ${x}`);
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
  await w.sees('.first .from-whom button');
  await look('welcome');
});

await step('a mailbox', async () => {
  if (!real) {
    await w.click('.first .from-whom button', 'Google');
    await w.sees('.first form .push', say('onboarding.oauthTitle').replace('{provider}', 'Google'));
    await look('google');
    // On a phone the provider's page comes in this tab: a second window would hide what waits for it.
    await w.click('.first form .push');
    await page.getByRole('link', { name: 'Allow' }).tap();
    await page.waitForURL(`${base}/`);
  } else {
    const { imap, smtp, caldav } = JSON.parse(process.env.MAIL);
    const field = (key) => page.getByLabel(say(key), { exact: true });
    await w.click('.first .from-whom button', say('onboarding.providerOther'));
    await page.locator('.first input[type=email]').fill('alex@envelope.test');
    await field('onboarding.yourName').fill('Alex Morgan');
    await field('onboarding.passwordLabel').fill('password');
    // The servers of an address are looked for as it is typed; ours are put in after that.
    await w.wait(2500);
    if (!(await page.locator('.of-server').count())) await w.click('.adding-ends button', say('onboarding.serverSettings'));
    await w.sees('.of-server');
    for (const [i, port] of [imap, smtp].entries()) {
      const server = page.locator('.of-server').nth(i);
      await server.locator('input').first().fill('127.0.0.1');
      await server.locator('button').first().tap();
      await w.item(i ? say('onboarding.securityNone') : 'SSL/TLS');
      await server.locator('input').nth(1).fill(String(port));
    }
    await field('onboarding.caldavLabel').fill(`http://127.0.0.1:${caldav}/`);
    await page.getByRole('switch', { name: say('onboarding.acceptSelfSigned') }).tap();
    await look('servers');
    await w.click('.first form .push');
  }
  await page.locator(LETTER).nth(2).waitFor({ timeout: 25_000 });
  await w.gone('.first');
  await w.rests();
  await look('inbox');
});

// ----- reading, answering, the calendar -----------------------------------------------------------

await step('reading, and back', async () => {
  await w.open(await nth(1));
  await until(async () => (await w.words(`${PAGE} .said:last-of-type`)).length > 40, 'it does not show');
  await look('conversation');
  await w.back();
  await w.gone(`${PAGE} h1`);
}, 'rest');

await step('answering', async () => {
  await w.open(await nth(1));
  await w.click('.deck .replies .main');
  await w.sees('.deck .reply.on');
  await w.type('Thank you, see you then.');
  await look('answer');
  await w.click('.reply .send');
  await w.sees('.toast.on button');
  // As long as it can still be taken back.
  await until(async () => !(await page.locator('.toast.on button').count()), 'it was not sent', 20_000);
  if (!real) await until(async () => (await page.evaluate(() => fetch('/stand-in/state').then((r) => r.json()))).sent.length === 1, 'the server has not sent it');
  await w.back();
  await w.gone(`${PAGE} h1`);
}, 'rest');

await step('the calendar, with something new in it', async () => {
  await w.day();
  await look('calendar');
  await w.click('.knob.right .new');
  await w.sees('.card .framed .name');
  await w.type('Dentist');
  await look('event');
  await w.key('Enter');
  await w.sees('.cal .ev b', 'Dentist');
  await look('calendar-after');
  await w.back();
  await w.sees(LETTER);
  await w.sees('.next-up');
}, 'rest');

await step('the settings of the account', async () => {
  await w.settings();
  await w.rests();
  const names = await page.locator('.row.set .who, .row.set b').evaluateAll((all) => [...new Set(all.map((x) => x.textContent.trim()))].filter(Boolean));
  const all = [...new Set([...names, ...['cloud.account.title', 'look.set.assistant', 'settings.tab.notifications'].map(say)])];
  for (const [i, name] of all.entries()) {
    await (await w.find('.row.set .who, .row.set b', name)).waitFor();
    await w.click('.row.set .who, .row.set b', name);
    await w.sees('.page.sets h1');
    await w.wait(500);
    await look(`settings-${i + 1}-${name}`);
    await w.back();
    await w.gone('.page.sets h1');
    await w.rests();
  }
  if (all.length < 10) throw new Error(`only ${all.join(', ')}`);
  await w.back();
  await w.sees(LETTER);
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
  await nth(2);
  await until(() => page.evaluate(() => !!navigator.serviceWorker.controller), 'the worker does not have the page');
  // What is on the screen is kept a moment later.
  await w.wait(2500);
  expected = /ERR_INTERNET_DISCONNECTED|ERR_FAILED|Failed to load|Failed to fetch/;
  await context.setOffline(true);
  await page.reload();
  await w.open(await nth(1));
  await until(async () => (await w.words(`${PAGE} .said:last-of-type`)).length > 40, 'it does not show');
  await look('offline-conversation');
  await w.back();
  await w.gone(`${PAGE} h1`);
  // Where the phone is narrow, it only says this.
  const off = new RegExp(`${say('look.lens.offline')}|${say('look.lens.noNet')}`, 'i');
  await w.sees('.head', off);
  await look('offline');
  await context.setOffline(false);
  await w.gone('.head', off);
}, 'rest');

/** The places, and what else there is to do: to put the app on the phone, for one. */
const own = async () => {
  await w.click('.knob.left .places');
  await w.sees('.places-menu .item');
  await w.wait(350);
};
await step('the keyboard does not cover the field it is for', async () => {
  await w.settings(say('cloud.account.title'));
  const open = button('cloud.account.deleteOpen');
  await open.scrollIntoViewIfNeeded();
  await open.tap();
  const field = page.locator('.page.sets .opt input').last();
  await field.waitFor();
  if (!(await field.evaluate((el) => el === document.activeElement))) throw new Error('the field does not have the focus');
  await page.setViewportSize({ width, height: height - 340 });
  await w.wait(700);
  await look('keyboard');
  const { top, bottom, seen } = await field.evaluate((el) => {
    const { left, top, bottom, width, height } = el.getBoundingClientRect();
    return { top, bottom, seen: el === document.elementFromPoint(left + width / 2, top + height / 2) };
  });
  if (!seen || top < 0 || bottom > height - 340) throw new Error(`the field is at ${Math.round(top)} to ${Math.round(bottom)} of ${height - 340}`);
  await page.setViewportSize({ width, height });
  await w.back();
  await w.back();
  await w.sees(LETTER);
}, 'rest');

await step('an address of another app opens a message to it', async () => {
  await page.goto(`${base}/?mailto=${encodeURIComponent('mailto:maya@example.com?subject=Hello')}`);
  await until(async () => (await w.words('.writer .about').catch(() => '')) === 'Hello', 'the subject is missing');
  await w.sees('.writer .to .chip', 'maya');
  await look('mailto');
  await w.back();
  await w.gone('.writer .about');
}, 'rest');

await step('it offers to be installed', async () => {
  await page.evaluate(() => {
    const offer = new Event('beforeinstallprompt', { cancelable: true });
    offer.prompt = async () => void (window.asked = (window.asked ?? 0) + 1);
    dispatchEvent(offer);
    if (!offer.defaultPrevented) throw new Error('the browser would show it over the mail');
  });
  await own();
  await look('own');
  await w.item(say('phone.install'));
  await until(() => page.evaluate(() => window.asked === 1), 'the browser was not asked');
  await w.gone('.card');
  await own();
  if (await page.locator('.card .item', { hasText: say('phone.install') }).count()) throw new Error('an offer that was taken is still there');
  await w.back();
  await w.gone('.card');
}, 'rest');

await step('on an iPhone it says how', async () => {
  await page.addInitScript(() => Object.defineProperty(navigator, 'standalone', { value: false }));
  await page.reload();
  await nth(2);
  await own();
  await w.item(say('phone.install'));
  await w.sees('.installs', say('phone.installAdd'));
  await look('install');
  await w.back();
  await w.gone('.installs');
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
  await nth(2);
  await page.evaluate(() => (window.still = true));
  await w.open(await nth(1));
  await w.back();
  await w.gone(`${PAGE} h1`);
  for (let i = 0; i < 2; i++) {
    await w.back();
    await w.wait(500);
    if (!(await page.evaluate(() => window.still))) throw new Error('back left the app');
  }
  await w.open(await nth(1));
  await page.reload();
  await w.sees(`${PAGE} h1`);
  await w.back();
  await w.gone(`${PAGE} h1`);
}, 'rest');

await browser.close();
server?.kill();
console.log(failed ? `${failed} failed` : 'all passed');
process.exit(failed ? 1 : 0);
