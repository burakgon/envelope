// The window itself: others beside it, how large everything is, the right mouse button, and that it may go while nobody
// looks at it.
const { stringify } = JSON;
/** Asks the window whether it may go, as the app does while it is hidden. What it says to that. */
const asks = async (w, n) => {
  await w.page.evaluate((n) => {
    sessionStorage.removeItem('envelope.demo.released');
    window.dispatchEvent(new CustomEvent('envelope:release', { detail: n }));
  }, n);
  await w.wait(250);
  return w.page.evaluate(() => JSON.parse(sessionStorage.getItem('envelope.demo.released') ?? 'null'));
};
const titled = (w, title) => w.until(async () => (await w.page.title()) === title, async () => `the window is called “${await w.page.title()}”, not “${title}”`);
const shuts = async (w, f) => {
  await Promise.all([w.page.waitForEvent('close'), f()]);
};
/** Whether the browser's own menu would come (Back, Reload…). */
const native = (w, selector) =>
  w.$(selector).evaluate((el) => {
    const b = el.getBoundingClientRect();
    const e = new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2, clientX: b.x + 4, clientY: b.y + 4 });
    el.dispatchEvent(e);
    return !e.defaultPrevented;
  });
export default [
  {
    name: 'the icon in the tab goes with the browser, also when that turns light while Envelope is open',
    run: async (w) => {
      /** The file that the page names, if it is there. */
      const icon = () =>
        w.page.evaluate(async () => {
          const { href } = document.querySelector('link[rel=icon]');
          const { ok, headers } = await fetch(href);
          return ok && headers.get('content-type').includes('svg') ? href.split('/').at(-1) : `no ${href}`;
        });
      const is = (name) => w.until(async () => (await icon()) === name, async () => `the icon is ${await icon()}, not ${name}`);
      await is('favicon-night.svg');
      await w.page.emulateMedia({ colorScheme: 'light' });
      await is('favicon-day.svg');
      await w.page.emulateMedia({ colorScheme: 'dark' });
      await is('favicon-night.svg');
    },
  },
  {
    name: 'a letter opens in a window of its own, which has its keys and shuts with Escape',
    run: async (w) => {
      await w.open('Q4 roadmap');
      const win = await w.window(() => w.key('Shift+Enter'));
      w.yes(/[?&]window=thread&id=\d+/.test(win.page.url()), `it opened ${win.page.url()}`);
      await win.sees('.page h1', 'Q4 roadmap');
      await titled(win, 'Q4 roadmap — final review');
      w.is(await win.page.locator('.side').filter({ visible: true }).count(), 0, 'there is more than the letter');
      await win.key('s');
      await win.sees('.page.starred');
      await shuts(win, () => win.page.keyboard.press('Escape'));
    },
  },
  {
    name: 'a letter opens in a window of its own from the search and with the right mouse button, too',
    run: async (w) => {
      await w.open('Q4 roadmap');
      await w.key('Control+k');
      await w.type('new window');
      await w.sees('.row.goes-to .who', 'Open in a new window');
      const one = await w.window(() => w.click('.row.goes-to .who', 'Open in a new window'));
      await one.sees('.page h1', 'Q4 roadmap');
      await one.page.close();
      await w.key('Escape');
      await w.key('Escape');
      await w.place('inbox');
      await w.rests();
      await w.click('.row.letter .sub', 'Offsite planning', { button: 'right' });
      await w.item('More');
      const two = await w.window(() => w.item('Open in a new window'));
      await two.sees('.page h1', 'Offsite planning');
    },
  },
  {
    name: 'what is done in a window of its own is taken back in it, or in the one it came from',
    run: async (w) => {
      await w.open('Q4 roadmap');
      const win = await w.window(() => w.key('Shift+Enter'));
      await win.sees('.page h1', 'Q4 roadmap');
      await win.wait(300);
      await win.key('e');
      await win.toast('Archived');
      await win.undo();
      await win.gone('.toast.on', 'Archived');
      // It stays here, and can be put away again.
      await win.wait(500);
      await win.sees('.page h1', 'Q4 roadmap');
      await win.sees('.page .text');
      await win.key('e');
      await win.toast('Archived');
    },
  },
  {
    name: 'a letter one is writing goes into a window of its own with everything in it',
    run: async (w) => {
      await w.write('Maya Chen', 'Picnic', 'Shall we bring the big blanket?');
      await w.click('.writer .to input');
      await w.type('sam@envelope.test');
      await w.click('.writer .dots');
      const win = await w.window(() => w.item('Pop out'));
      await win.sees('.writer .to .chip', 'Maya');
      await win.sees('.writer .to .chip', 'sam@envelope.test');
      w.is(await win.page.evaluate(() => document.querySelector('.writer .about')?.textContent), 'Picnic', 'the subject');
      await win.sees('.writer .words', 'Shall we bring the big blanket?');
      await titled(win, 'Picnic');
      await w.gone('.writer');
      await shuts(win, () => win.page.keyboard.press('Escape'));
    },
  },
  {
    name: 'a new letter in a window of its own shuts when there is nothing in it',
    run: async (w) => {
      await w.key('c');
      await w.sees('.writer');
      await w.click('.writer .dots');
      const win = await w.window(() => w.item('Pop out'));
      await win.click('.writer .words .own-words');
      await shuts(win, () => win.page.keyboard.press('Escape'));
    },
  },
  {
    name: 'a link for mail from another program begins a letter with all it says',
    run: async (w) => {
      const outside = (url) => w.page.evaluate((u) => window.dispatchEvent(new CustomEvent('envelope:mailto', { detail: u })), url);
      await outside('mailto:maya@northwind.design?Subject=Lunch%20on%20Friday%3F&cc=sam+lists@envelope.test&body=Shall%20we%3F');
      await w.sees('.writer .to .chip', 'Maya');
      w.is(await w.page.evaluate(() => document.querySelector('.writer .about')?.textContent), 'Lunch on Friday?', 'the subject');
      await w.sees('.writer .chip', 'sam+lists@envelope.test');
      await w.sees('.writer .words', 'Shall we?');
      await w.click('.writer .trash');
      await w.gone('.writer');
      // Settings stay open below it, and are there again afterwards.
      await w.settings('Reading');
      await outside('mailto:maya@northwind.design?subject=Second%20try');
      await w.sees('.writer .to .chip', 'Maya');
      w.is(await w.page.evaluate(() => document.querySelector('.writer .about')?.textContent), 'Second try', 'the second subject');
    },
  },
  {
    name: 'everything gets larger and smaller with Ctrl, and stays as large as it was',
    run: async (w) => {
      const level = () => w.page.evaluate(() => document.documentElement.dataset.zoom);
      const is = (want, else_) => w.until(async () => (await level()) === want, async () => `${else_} (it is ${await level()})`);
      await is('1', 'the window does not begin at 100%');
      await w.key('Control+=');
      await w.toast('Zoom 110%');
      await is('1.1', 'Ctrl + does nothing');
      await w.key('Control+=');
      await w.toast('Zoom 125%');
      await is('1.25', 'the second Ctrl + does nothing');
      await w.key('Control+-');
      await w.toast('Zoom 110%');
      await w.click('.toast button', 'Reset');
      await is('1', '“Reset” does not go back');
      await w.key('Control+-');
      await is('0.9', 'Ctrl − does not get smaller than 100%');
      await w.settings('Appearance');
      await w.click('.page.sets .opt button', '90%');
      await w.item('150%');
      await is('1.5', 'the settings do not change it');
      await w.key('Control+k');
      await w.type('actual size');
      await w.sees('.row.goes-to .who', 'Actual size');
      await w.key('Enter');
      await is('1', '“Actual size” does not go back');
      await w.key('Control+-');
      await is('0.9', 'Ctrl − does nothing');
      await w.key('Control+0');
      await is('1', 'Ctrl 0 does not go back');
      await w.key('Control+=');
      await is('1.1', 'Ctrl + does nothing');
      await w.page.reload();
      await w.sees('.row.letter .sub');
      await is('1.1', 'it is not kept');
    },
  },
  {
    name: 'the browser’s own menu comes only in fields and on words one has marked',
    run: async (w) => {
      for (const what of ['.side', '.list', 'header.head', '.cal']) w.yes(!(await native(w, what)), `${what} offers Back and Reload`);
      await w.key('Escape');
      await w.key('Control+k');
      await w.sees('.finder input');
      w.yes(await native(w, '.finder input'), 'the search has lost its menu (Paste, spelling)');
      await w.key('Escape');
      await w.key('Escape');
      await w.place('inbox');
      await w.open('Q4 roadmap');
      await w.$('.page .what').evaluate((el) => getSelection().selectAllChildren(el));
      w.yes(await native(w, '.page .what'), 'marked words have lost the menu that copies them');
    },
  },
  {
    name: 'a link in a letter has a menu of its own, which copies where it goes',
    chromium: true,
    run: async (w) => {
      await w.page.context().grantPermissions(['clipboard-read', 'clipboard-write']);
      await w.key('Control+k');
      await w.type('Your trip to Berlin');
      await w.click('.row.letter .sub', 'Your trip to Berlin');
      await w.sees('.page h1', 'Your trip to Berlin');
      await w.sees('.page iframe.frame');
      const link = w.page.frameLocator('.page iframe.frame').locator('a', { hasText: 'Manage booking' }).first();
      await link.waitFor();
      await w.wait(500);
      await link.click({ button: 'right' });
      await w.sees('.card .item', 'Open link');
      const [at, box] = [await link.boundingBox(), await w.$('.card').boundingBox()];
      w.yes(box.x > at.x - 30 && box.x < at.x + at.width + 30 && box.y > at.y - 30 && box.y < at.y + at.height + 40, `the menu is at ${stringify(box)}, the link at ${stringify(at)}`);
      await w.item('Copy link address');
      await w.toast('Link copied');
      w.is(await w.page.evaluate(() => navigator.clipboard.readText()), 'https://skyway-air.test/manage/SKY7Q2', 'what was copied');
    },
  },
  {
    name: 'with one account its folders are there at once, and take letters',
    with: { session: { 'envelope.demo.single': '2' } },
    run: async (w) => {
      await w.click('.way[data-way=inbox]', undefined, { button: 'right' });
      for (const what of ['Mark all as read', 'Import messages', 'Export messages', 'New subfolder']) await w.sees('.card .item', what);
      await w.key('Escape');
      await w.gone('.card');
      await w.place('archive');
      await w.rests();
      const row = w.$('.row.letter .sub');
      const subject = (await row.innerText()).trim();
      const [from, to] = [await row.boundingBox(), await w.$('.way[data-way=inbox]').boundingBox()];
      await w.page.mouse.move(from.x + 20, from.y + from.height / 2);
      await w.page.mouse.down();
      await w.page.mouse.move(from.x - 30, from.y + 20, { steps: 4 });
      await w.page.mouse.move(to.x + to.width / 2, to.y + to.height / 2, { steps: 10 });
      await w.wait(250);
      await w.page.mouse.up();
      await w.toast('Back in the inbox');
      await w.gone('.row.letter .sub', subject);
      await w.place('inbox');
      await w.sees('.row.letter .sub', subject);
    },
  },
  {
    name: 'a hidden window stays while something would be lost',
    run: async (w) => {
      await w.write('', 'Half a sentence');
      w.is(await asks(w, 1), null, 'while one is writing');
      await w.click('.writer .trash');
      await w.gone('.writer');
      await w.toast('Draft discarded');
      w.is(await asks(w, 2), null, 'while one can take something back');
      await w.click('.toast button', 'Undo');
      await w.sees('.writer');
      await w.click('.writer .trash');
      await w.gone('.writer');
      await w.gone('.toast.on');
      await w.click('.lens');
      await w.sees('.card');
      w.is(await asks(w, 3), null, 'while a menu is open');
      await w.key('Escape');
      await w.place('todo');
      await w.click('.list input');
      await w.type('Water the plants');
      w.is(await asks(w, 4), null, 'with a task typed that is not there yet');
      await w.key('Control+a', 'Delete', 'Escape');
      await w.click('.row.task .who');
      await w.sees('.page.job .name');
      w.is((await asks(w, 5))?.ask, 5, 'with a task open that is saved');
      await w.calendar();
      await w.wait(300);
      w.is((await asks(w, 6))?.ask, 6, 'in the calendar');
      await w.place('people');
      await w.click('.row.person .who');
      await w.sees('.page.somebody');
      w.is((await asks(w, 7))?.ask, 7, 'with somebody open');
    },
  },
  {
    name: 'the next window is where the last one was, or in the inbox if that is gone',
    run: async (w) => {
      await w.click('.row.bundle b', 'Newsletters');
      await w.rests();
      await w.open('This week in Rust');
      await w.wait(300);
      const { view } = await asks(w, 1);
      const again = async (what) => {
        await w.page.evaluate((v) => (sessionStorage.clear(), sessionStorage.setItem('walk', '1'), sessionStorage.setItem('envelope.demo.restore', JSON.stringify(v))), what);
        await w.page.reload();
      };
      await again(view);
      await w.sees('.page h1', 'This week in Rust');
      await again({ ...view, place: 'folder', box: 'folder', shelf: { key: '999999', name: 'Gone', folder: 999999 }, row: null, open: false, thread: null });
      await w.sees('header.head .title', 'Inbox');
      await w.sees('.row.letter .sub');
    },
  },
  {
    name: 'in the smallest window everything one can press is in it',
    with: { size: [780, 520], at: '?roof=1', session: { 'envelope.demo.release': 'any' } },
    run: async (w) => {
      const out = async (where) => {
        const all = () => w.page.evaluate(() => [...document.querySelectorAll('button:not(.ev), input, [role="switch"]')].filter((el) => {
          if (!el.checkVisibility({ opacityProperty: true, visibilityProperty: true })) return false;
          const r = el.getBoundingClientRect();
          // What lies further down in something one can move is no harm.
          return r.width > 0 && r.height > 0 && (r.right > innerWidth + 1 || r.left < -1 || (el.closest('.side') && r.bottom > innerHeight + 1));
        }).map((el) => el.getAttribute('aria-label') || el.title || el.innerText || el.className));
        await w.wait(500);
        // On a busy computer something may still be on its way in or out.
        for (let i = 0; i < 6 && (await all()).length; i++) await w.wait(300);
        w.is(await all(), [], `${where}: out of the window`);
      };
      await w.sees('.side .anew');
      await out('mail');
      await w.open('Q4 roadmap');
      await out('a letter');
      await w.key('r');
      await out('an answer');
      await w.key('Escape', 'Escape');
      await w.key('c');
      await w.sees('.writer .about');
      await out('writing');
      await w.key('Escape');
      await w.key('0');
      for (const k of ['w', 'm', 'a', 'd']) {
        await w.key(k);
        await out(`the calendar's ${k}`);
        for (let i = 0; i < 2; i++) await w.click('.cal .next');
        await out(`the calendar's ${k}, further on`);
        await w.key('t');
      }
      for (const [k, sel] of [['k', '.row.task .who'], ['p', '.row.person .who']]) {
        await w.key('g', k);
        await w.sees(sel);
        await out(sel);
        await w.click(sel);
        await w.sees('.page.job, .page.somebody');
        await out(`one of ${sel}`);
      }
      await w.settings('Reading');
      await out('settings');
    },
  },
];
