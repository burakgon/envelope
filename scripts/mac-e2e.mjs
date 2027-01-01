// Acceptance test of the app on macOS: Envelope.app as people have it, with a pointer, keys, the menus, the Dock, links and
// files, and a browser to sign in with (scripts/mac/app.mjs says how).
//
//   bunx tauri build --debug --bundles app
//   bun scripts/mac-e2e.mjs
//   ONLY="signs|menu" bun scripts/mac-e2e.mjs     only the scenes with one of these words in their name
//
// APP names another bundle. A picture of each scene is in OUT: they are there to be looked at.
import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { APP, ID, agrees, answer, choose, ended, equal, front, hand, js, labels, look, main, notices, out, page, processes, put, repo, room, root, run, seen, service, signIn, sleep, start, ui, until, walk, windows } from './mac/app.mjs';

const FIRST = 'New onboarding flow';
/** How large a page is for itself: smaller, the larger all of it is. */
const wide = (window = 'main') => js(window, () => innerWidth);
/** Where the first of the three lights is within its window: the middle of it. */
async function light() {
  const [x, y, w, h] = (await ui('get {position, size} of (first button of window 1 whose subrole is "AXCloseButton")')).split(',').map(Number);
  const [left, top] = (await ui('get position of window 1')).split(',').map(Number);
  return { x: x + w / 2 - left, y: y + h / 2 - top };
}
/** One can take the window: its strip and its lights are below the menu bar, and all of it is on the display. */
async function inReach(when) {
  const [w, free] = [await seen('main'), await room()];
  const on = w.y >= free.y - 1 && w.x >= free.x - 1 && w.x + w.width <= free.x + free.width + 1 && w.y + w.height <= free.high + 1;
  if (!on) throw new Error(`${when} the window is at ${w.x}, ${w.y} and ${w.width} by ${w.height}, and there is room at ${free.x}, ${free.y} for ${free.width} by ${free.height}`);
  const { x, y } = await light();
  if (Math.abs(x - 18) > 2 || Math.abs(y - 17) > 2) throw new Error(`${when} the lights are at ${x}, ${y} in the strip`);
  return w;
}
const notes = join(root, 'files');
mkdirSync(notes);
const given = (name, lines) => {
  writeFileSync(join(notes, name), lines.join('\r\n') + '\r\n');
  return join(notes, name);
};
const day = (days) => new Date(Date.now() + days * 864e5).toISOString().slice(0, 10).replaceAll('-', '');
/** Opens something with Envelope, as a click on it elsewhere does. */
const opens = (what) => run('open', '-a', APP, what);
const away = async () => {
  await run('open', '-a', 'Finder');
  await until(async () => (await front()) === 'Finder', 'the Finder does not come to the front');
};

await put(process.env.APP ?? join(repo, 'target/debug/bundle/macos/Envelope.app'));
await walk([
  ['the first page', async () => {
    await start();
    await main.sees('button', 'Sign in');
    await sleep(3000);
    await look('first page');
    const { x, y } = await light();
    if (Math.abs(x - 18) > 2 || Math.abs(y - 17) > 2) throw new Error(`the lights are at ${x}, ${y} in the strip`);
  }],
  ['signs in with the browser', async () => {
    await signIn();
    await sleep(1500);
    await look('the browser is done');
    await run('open', APP);
    await until(async () => (await front()) === 'envelope' || (await front()) === 'Envelope', 'Envelope does not come to the front');
    await sleep(2500);
    await look('mail');
    await look('mail alone', 'main');
  }],
  ['asks whether it may tell of new mail', async () => {
    const asks = await until(async () => (await notices()).find((n) => /Envelope.*Notifications/.test(n.words)), async () => `it does not ask: ${JSON.stringify(await notices())}`);
    console.log(`     ${asks.words}: ${asks.actions.join(', ').replaceAll('\n', ' ')}`);
    await hand('move', asks.x + asks.width / 2, asks.y + asks.height / 2);
    await sleep(700);
    await look('may it');
    await answer('Notifications', 'Allow').catch(async (e) => {
      console.log(`     ${e.message.trim()}`);
      const options = JSON.parse(await hand('things', 'com.apple.notificationcenterui')).filter((it) => /Button|Menu/.test(it.role));
      console.log(`     ${JSON.stringify(options)}`);
    });
    // What else has gathered there lies over the window.
    for (const other of await notices()) if (!other.words.includes('Envelope')) await answer(other.words, 'Close').catch(() => {});
    await sleep(700);
  }],
  ['the session is in the keychain', async () => {
    const item = await run('security', 'find-generic-password', '-l', 'Envelope');
    if (!item.includes(`"svce"<blob>="${ID}"`)) throw new Error(item);
  }],
  ['opens a letter', async () => {
    await main.click('.row.letter .sub', FIRST);
    await main.sees('.page:not(.writer) h1', FIRST);
    await sleep(1200);
    await look('a letter', 'main');
  }],
  ['prints it', async () => {
    await hand('key', 'cmd+p');
    await until(() => ui('get exists sheet 1 of window 1').then((s) => s === 'true', () => false), 'no sheet to print with');
    // It looks for printers in the network, which macOS asks about.
    if (await agrees(['Allow'])) await sleep(500);
    await sleep(1500);
    await look('printing');
    await hand('key', 'escape');
    await until(() => ui('get exists sheet 1 of window 1').then((s) => s === 'false', () => false), 'the sheet stays');
    await sleep(300);
    await hand('key', 'escape');
    await main.gone('.page:not(.writer) h1', FIRST);
  }],
  ['the places by their keys', async () => {
    for (const [key, name] of [['cmd+2', 'calendar'], ['cmd+3', 'tasks'], ['cmd+4', 'people'], ['cmd+,', 'settings'], ['cmd+1', 'mail again']]) {
      await hand('key', key);
      await sleep(1300);
      await look(name, 'main');
    }
  }],
  ['two fingers on the calendar', async () => {
    await hand('key', 'cmd+2');
    await sleep(1000);
    const w = await seen('main');
    const view = () => js('main', () => [...document.querySelectorAll('.seg button.on')].map((b) => b.textContent.trim()).join(' '));
    await js('main', () => addEventListener('gesturechange', () => (window.__pinched = (window.__pinched ?? 0) + 1), { capture: true }));
    // Once more if need be, as one does. (There is no public way to make such an event.)
    const pinch = async (by, was) => {
      for (let times = 1; ; times++) {
        await hand('pinch', w.x + w.width / 2, w.y + w.height / 2, by);
        const now = await until(async () => (await view()) !== was && (await view()), 'it stays the same', 4).catch(() => null);
        if (now) return `${now}${times > 1 ? `, the ${times}. time` : ''}`;
        if (times === 3) throw new Error(`it stays the same: ${was}, and ${await js('main', () => window.__pinched ?? 0)} pinches came to the page`);
      }
    };
    const before = await view();
    const far = await pinch(-0.8, before);
    await sleep(1000);
    await look('pinched in', 'main');
    console.log(`     ${before}, then ${far}, then ${await pinch(1.2, await view())}`);
    await sleep(1000);
    await hand('key', 'cmd+1');
    await sleep(800);
  }],
  ['writes', async () => {
    await hand('key', 'cmd+n');
    await main.sees('.writer .about');
    await sleep(500);
    await hand('type', 'Maya');
    await hand('key', 'enter');
    await main.click('.writer .about');
    await hand('type', 'Lunch');
    await main.click('.writer .words');
    await hand('type', 'At noon, somwhere quiet? ');
    await sleep(700);
    await look('writing', 'main');
    const said = () => js('main', () => document.querySelector('.writer .words').innerText);
    await hand('key', 'cmd+a');
    await hand('key', 'cmd+x');
    await sleep(200);
    const copied = await run('pbpaste');
    if (!copied.startsWith('At noon')) throw new Error(`on the clipboard: ${copied}`);
    if ((await said()).includes('At noon')) throw new Error('it was not cut');
    // What comes sooner after another change is taken back together with it.
    await sleep(700);
    await hand('key', 'cmd+v');
    await sleep(300);
    if (!(await said()).includes('At noon')) throw new Error('it was not pasted');
    await hand('key', 'cmd+z');
    await sleep(300);
    if ((await said()).includes('At noon')) throw new Error('it was not taken back');
    await hand('key', 'cmd+shift+z');
    await sleep(300);
    if (!(await said()).includes('At noon')) throw new Error('it did not come again');
    await hand('key', 'escape');
    await sleep(900);
  }],
  ['a file from a letter is saved, and the Finder shows it', async () => {
    await main.click('.row.letter .sub', 'Interview loop');
    await main.sees('.page:not(.writer) .file');
    const name = await js('main', () => document.querySelector('.page:not(.writer) .file').title);
    await js('main', () => document.querySelector('.page:not(.writer) .file button').click());
    await until(() => ui('get exists sheet 1 of window 1').then((s) => s === 'true', () => false), 'it does not ask where to');
    await sleep(900);
    await look('where to save it');
    // A folder that is typed, as one does with ⌘⇧G.
    const folder = join(notes, 'saved');
    mkdirSync(folder, { recursive: true });
    await hand('key', 'cmd+shift+g');
    await sleep(900);
    await hand('type', folder);
    await sleep(600);
    await hand('key', 'enter');
    await sleep(900);
    await hand('key', 'enter');
    await until(() => existsSync(join(folder, name)), `${name} is not there`);
    const mark = await run('xattr', '-p', 'com.apple.quarantine', join(folder, name));
    if (!mark.includes('Envelope')) throw new Error(`macOS is not told where it came from: ${mark}`);
    await sleep(500);
    await look('saved', 'main');
    await main.press('.toast button, button', 'Show');
    await until(async () => (await front()) === 'Finder', 'the Finder does not come');
    await sleep(1200);
    await look('shown in the Finder');
    equal(await run('osascript', '-e', 'tell application "Finder" to get name of (item 1 of (get selection))'), name, 'what is selected');
    await run('osascript', '-e', 'tell application "Finder" to close every window');
    await run('open', APP);
    await sleep(400);
    await hand('key', 'escape');
    await sleep(500);
  }],
  ['the menus', async () => {
    for (const [i, name] of ['Envelope', 'File', 'Edit', 'View', 'Message', 'Window', 'Help'].entries()) {
      const bar = await ui(`get {position, size} of menu bar item ${i + 2} of menu bar 1`);
      const [x, y, w, h] = bar.split(',').map(Number);
      await hand('click', x + w / 2, y + h / 2);
      await sleep(400);
      await look(`menu ${name}`);
      await hand('key', 'escape');
      await sleep(150);
    }
  }],
  ['the icon in the menu bar', async () => {
    const [x, y, w, h] = (await ui('get {position, size} of menu bar item 1 of menu bar 2')).split(',').map(Number);
    await hand('click', x + w / 2, y + h / 2);
    await sleep(400);
    await look('menu of the icon');
    await hand('key', 'escape');
  }],
  ['about Envelope', async () => {
    await choose('Envelope', 'About Envelope');
    await sleep(700);
    await look('about');
    await hand('key', 'cmd+w');
    await sleep(300);
  }],
  ['larger and smaller', async () => {
    const was = await wide();
    for (const [key, is] of [['cmd+=', (n) => n < was], ['cmd+shift+=', (n) => n < was], ['cmd+-', (n) => n < was], ['cmd+-', (n) => n === was], ['cmd+-', (n) => n > was], ['cmd+0', (n) => n === was]]) {
      await hand('key', key);
      await until(async () => is(await wide()), async () => `${key}: ${await wide()}, and it was ${was}`, 5);
      await sleep(250);
      if (key === 'cmd+shift+=') await look('larger', 'main');
    }
  }],
  ['the strip moves the window, and pressed twice makes it large', async () => {
    const was = await seen('main');
    const [x, y] = [was.x + was.width / 2, was.y + 12];
    await hand('click', x, y, 2);
    await until(async () => (await seen('main')).width !== was.width || (await seen('main')).height !== was.height, 'pressed twice, it stays as it is');
    await sleep(700);
    await look('large');
    const large = await seen('main');
    await hand('click', large.x + large.width / 2, large.y + 12, 2);
    await until(async () => (await seen('main')).width === was.width, 'it does not get its size back');
    await sleep(500);
    const from = await seen('main');
    await hand('drag', from.x + from.width / 2, from.y + 12, from.x + from.width / 2 - 60, from.y + 52);
    await sleep(400);
    const to = await seen('main');
    if (Math.abs(to.x - from.x + 60) > 4 || Math.abs(to.y - from.y - 40) > 4) throw new Error(`dragged from ${from.x}, ${from.y} to ${to.x}, ${to.y}`);
    // Also while another app is in front.
    await away();
    await hand('drag', to.x + to.width / 2, to.y + 12, to.x + to.width / 2 + 60, to.y - 28);
    await sleep(400);
    const back = await seen('main');
    if (Math.abs(back.x - to.x - 60) > 4) throw new Error(`behind others: dragged from ${to.x}, ${to.y} to ${back.x}, ${back.y}`);
  }],
  ['full screen', async () => {
    // On its way there and back the system knows of no window for a moment.
    const full = () => ui('get value of attribute "AXFullScreen" of window 1').catch(() => '');
    await run('open', APP);
    await sleep(500);
    await choose('View', 'Enter Full Screen');
    await until(async () => (await full()) === 'true', 'it does not fill the screen');
    await sleep(1800);
    await look('full screen');
    equal(await js('main', () => !document.querySelector('.roof') || document.querySelector('.roof').hidden), true, 'the strip is gone');
    await hand('key', 'cmd+ctrl+f').catch(() => {});
    await sleep(500);
    if ((await full()) === 'true') await choose('View', 'Exit Full Screen');
    await until(async () => (await full()) === 'false', 'it stays in full screen');
    await sleep(1500);
  }],
  ['quit in full screen, it comes back where one can take it', async () => {
    const was = await seen('main');
    await choose('View', 'Enter Full Screen');
    await until(async () => (await seen('main')).width > was.width, 'it does not fill the screen');
    await sleep(1800);
    await hand('key', 'cmd+q');
    await ended();
    await start();
    await main.sees('.row.letter .sub', FIRST, 40);
    await sleep(1500);
    await look('after a full screen');
    const now = await inReach('quit in full screen,');
    for (const side of ['x', 'y', 'width', 'height']) if (Math.abs(now[side] - was[side]) > 1) throw new Error(`its ${side} was ${was[side]} and is ${now[side]}`);
  }],
  ['kept in a place where nobody can take it, it comes out of there', async () => {
    const { high, wide } = await room();
    for (const [why, x, y] of [['below the menu bar', 0, 0], ['beyond the right side', wide - 90, 120], ['below the display', 200, high - 10], ['on a display that is gone', -2400, 300]]) {
      // Another app may have come in front of it, which would get the key.
      await run('open', APP);
      await until(async () => /envelope/i.test(await front()), 'Envelope does not come to the front');
      await hand('key', 'cmd+q');
      await ended();
      // As AppKit writes it down: from the bottom left, and then the display it was on.
      await run('defaults', 'write', ID, 'NSWindow Frame main', `${x} ${high - y - 820} 1280 820 0 0 ${wide} ${high} `);
      await start();
      await main.sees('.row.letter .sub', FIRST, 40);
      await sleep(900);
      await look(why);
      await inReach(`${why},`);
    }
    // And by its strip one can. It lies at the side of the display, where macOS holds it until it is pulled far enough, and
    // draws it a few points towards what is near.
    const from = await seen('main');
    await hand('drag', from.x + from.width / 2, from.y + 12, from.x + from.width / 2 - 180, from.y + 62);
    await sleep(400);
    const to = await seen('main');
    if (Math.abs(to.x - from.x + 180) > 24 || Math.abs(to.y - from.y - 50) > 24) throw new Error(`dragged from ${from.x}, ${from.y} to ${to.x}, ${to.y}`);
  }],
  ['the menu for a letter', async () => {
    const one = 'Interview loop';
    await main.click('.row.letter .sub', one);
    await main.sees('.page:not(.writer) h1', one);
    await sleep(700);
    await choose('Message', 'Reply');
    await main.sees('.page:not(.writer) .reply.on');
    await hand('type', 'From the menu');
    await sleep(400);
    await look('answered from the menu', 'main');
    // Whoever writes means what is written, and not the letter behind it.
    await choose('Message', 'Archive');
    await sleep(600);
    await main.sees('.page:not(.writer) h1', one);
    await hand('key', 'escape');
    await sleep(500);
    await choose('Message', 'Archive');
    await main.gone('.row.letter .sub', one);
    await hand('key', 'cmd+z');
    await main.sees('.row.letter .sub', one);
    await hand('key', 'escape');
    await sleep(500);
  }],
  ['links and files from elsewhere', async () => {
    await away();
    await opens('mailto:hannah@example.com?subject=The%20flat&body=Is%20it%20still%20free%3F');
    await main.sees('.writer', 'hannah@example.com');
    await sleep(700);
    await look('a link to an address');
    await hand('key', 'escape');
    await sleep(700);
    for (const [name, lines, says] of [
      ['invite.ics', ['BEGIN:VCALENDAR', 'VERSION:2.0', 'PRODID:-//Test//EN', 'BEGIN:VEVENT', 'UID:mac-1@example.com', `DTSTAMP:${day(0)}T080000Z`, `DTSTART:${day(1)}T100000Z`, `DTEND:${day(1)}T110000Z`, 'SUMMARY:Choir rehearsal', 'LOCATION:Old mill', 'END:VEVENT', 'END:VCALENDAR'], 'Choir rehearsal'],
      ['letter.eml', ['From: Ada Example <ada@example.com>', 'To: alex@lumen.app', 'Subject: A letter from a file', `Date: ${new Date().toUTCString()}`, 'Message-ID: <mac-1@example.com>', 'Content-Type: text/plain; charset=utf-8', '', 'It was saved long ago.'], 'A letter from a file'],
      ['card.vcf', ['BEGIN:VCARD', 'VERSION:3.0', 'FN:Ada Example', 'N:Example;Ada;;;', 'EMAIL:ada@example.com', 'ORG:Mill Street Choir', 'END:VCARD'], 'Ada Example'],
    ]) {
      await opens(given(name, lines));
      await main.sees('.outside h1', says);
      await sleep(900);
      await look(name, 'main');
      await hand('key', 'escape');
      await sleep(500);
    }
    await opens('webcal://calendars.example.com/holidays.ics');
    await sleep(1500);
    await look('a calendar to follow', 'main');
    await hand('key', 'escape');
    await sleep(500);
  }],
  ['the default app for mail', async () => {
    await hand('key', 'cmd+,');
    await main.click('.row.set .who', 'Writing');
    await main.sees('.opt', 'Default mail app');
    console.log(`     before: ${await main.words('.opt', 'Default mail app').then((w) => w.replaceAll('\n', ' '))}`);
    await main.press('button', 'Use Envelope');
    await sleep(1200);
    await look('macOS asks');
    console.log(`     ${await agrees(['Use “…', 'Use "…', 'Use'])}`);
    await main.sees('.opt', 'start a message in Envelope');
    await sleep(700);
    await look('the default app', 'main');
    await away();
    await run('open', 'mailto:sam@example.com');
    await main.sees('.writer', 'sam@example.com');
    await hand('key', 'escape');
    await sleep(700);
  }],
  ['starts when somebody signs in', async () => {
    const known = async () => (await run('sudo', 'sfltool', 'dumpbtm')).split(/\n\s*#\d+:/).filter((item) => item.includes(ID) && item.includes('Disposition: [enabled')).map((item) => item.replace(/\s*\n\s*/g, ', ').trim());
    await hand('key', 'cmd+,');
    await main.click('.row.set .who', 'Notifications');
    const on = () => js('main', () => [...document.querySelectorAll('.opt.whole')].find((o) => o.textContent.includes('Envelope starts quietly'))?.querySelector('.switch').getAttribute('aria-checked'));
    await until(async () => (await on()) === 'false', async () => `at the beginning it says ${await on()}`);
    await main.press('.opt.whole', 'Envelope starts quietly');
    await until(async () => (await on()) === 'true', async () => `then it says ${await on()}`);
    await sleep(1500);
    await look('starts by itself');
    const items = await known();
    if (!items.length) throw new Error('macOS does not know it');
    console.log(`     ${items.join('\n     ')}`);
    await main.press('.opt.whole', 'Envelope starts quietly');
    await until(async () => (await on()) === 'false', async () => `and at last ${await on()}`);
    await until(async () => !(await known()).length, async () => `macOS still knows it: ${(await known()).join('\n')}`);
    await hand('key', 'escape');
  }],
  ['new mail is told, and leads to the letter', async () => {
    await hand('key', 'cmd+1');
    await sleep(500);
    await away();
    const { items } = await service.call('threads', { query: { mailbox: { kind: 'unified', role: 'inbox' }, filter: {}, sort: 'newest', messages: false, offset: 0, limit: 5 } });
    const one = items.find((t) => t.subject.includes('Q4 roadmap')) ?? items[0];
    await service.tell('event', { type: 'newMail', accountId: one.accountId, threads: [one] });
    await sleep(2500);
    await look('told of new mail');
    const told = await notices();
    console.log(told.map((n) => `     ${n.words}: ${n.actions.join(', ').replaceAll('\n', ' ')}`).join('\n'));
    if (!told.some((n) => n.words.includes(one.subject))) throw new Error('no notification says it');
    await answer(one.subject, 'AXPress');
    await main.sees('.page:not(.writer) h1', one.subject);
    await until(async () => /envelope/i.test(await front()), 'Envelope does not come to the front');
    await sleep(900);
    await look('the letter it was about');
    await hand('key', 'escape');
  }],
  ['the count on the icon in the Dock', async () => {
    const says = () => ui('get value of attribute "AXStatusLabel" of UI element "Envelope" of list 1', 'Dock');
    await until(async () => /^\d+$/.test(await says()), async () => `the icon says ${await says()}`);
  }],
  ['closed, it stays, and comes back from the Dock', async () => {
    await run('open', APP);
    await sleep(400);
    await hand('key', 'cmd+w');
    await until(async () => !(await windows()).length, 'the window stays');
    equal((await processes()).length, 1, 'Envelopes that run');
    await sleep(500);
    await look('no window');
    await ui('click UI element "Envelope" of list 1', 'Dock');
    await until(async () => (await windows()).length, 'the window does not come back');
    await main.sees('.row.letter .sub', FIRST);
    // The red light does the same.
    await sleep(600);
    await ui('click (first button of window 1 whose subrole is "AXCloseButton")');
    await until(async () => !(await windows()).length, 'the red light does not close it');
    await run('open', APP);
    await until(async () => (await windows()).length, 'opened again, it does not come back');
  }],
  ['a window of its own', async () => {
    await main.click('.row.letter .sub', FIRST);
    await main.sees('.page:not(.writer) h1', FIRST);
    await sleep(700);
    await hand('key', 'shift+enter');
    const label = await until(async () => (await labels()).find((l) => l.startsWith('message-')), 'no window of its own');
    const own = page(label);
    await own.sees('h1', FIRST);
    await until(async () => (await windows()).length === 2, 'it does not show');
    await sleep(1200);
    await look('a window of its own');
    await look('own window alone', label);
    const { x, y } = await light();
    if (Math.abs(x - 18) > 2 || Math.abs(y - 17) > 2) throw new Error(`the lights are at ${x}, ${y} in the strip`);
    await hand('key', 'cmd+n');
    const writes = await until(async () => (await labels()).find((l) => l.startsWith('compose-')), 'no window to write in');
    await page(writes).sees('.about');
    await sleep(900);
    await hand('type', 'maya@northwind.design');
    await hand('key', 'enter');
    await page(writes).click('.about');
    await hand('type', 'Kept as it was');
    await sleep(500);
    await look('a window to write in');
  }],
  ['quits with a letter half written, and has it the next time', async () => {
    await hand('key', 'cmd+q');
    await ended();
    await start();
    await main.sees('.row.letter .sub', FIRST);
    equal(await js('main', () => /Sign in/.test(document.body.innerText)), false, 'it asks to sign in again');
    const drafts = await service.call('drafts');
    if (!drafts.some((d) => d.data.subject === 'Kept as it was')) throw new Error(`the drafts are ${JSON.stringify(drafts)}`);
  }],
  ['there is one of it', async () => {
    await run('open', '-n', APP);
    await sleep(3000);
    equal((await processes()).length, 1, 'Envelopes that run');
  }],
  ['dark', async () => {
    await service.call('settings_set', { key: 'theme', value: 'dark' });
    await until(() => js('main', () => document.documentElement.dataset.theme === 'dark'), 'it does not get dark');
    await sleep(1500);
    await main.click('.row.letter .sub', FIRST);
    await main.sees('.page:not(.writer) h1', FIRST);
    await sleep(1500);
    await look('dark');
    await hand('key', 'escape');
    await hand('key', 'cmd+2');
    await sleep(1500);
    await look('dark calendar', 'main');
    await hand('key', 'cmd+1');
  }],
  ['in another language', async () => {
    await service.call('settings_set', { key: 'language', value: 'tr' });
    await sleep(800);
    await hand('key', 'cmd+q');
    await ended();
    // As one says it of one app in the settings of the system: what macOS adds to the menus goes by that.
    await run('defaults', 'write', ID, 'AppleLanguages', '-array', 'tr');
    await start();
    await main.sees('.row.letter .sub', FIRST);
    await sleep(1500);
    for (const name of ['Envelope', 'Dosya', 'Düzenle', 'Görüntü']) {
      const [x, y, w, h] = (await ui(`get {position, size} of menu bar item "${name}" of menu bar 1`)).split(',').map(Number);
      await hand('click', x + w / 2, y + h / 2);
      await sleep(400);
      await look(`menu ${name}`);
      await hand('key', 'escape');
      await sleep(150);
    }
  }],
]);
