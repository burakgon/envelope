// Everything can be reached with the keys, and whoever hears the page instead of seeing it is told what is there.
const at = (w) => w.page.evaluate(() => {
  const e = document.activeElement;
  if (!e || e === document.body) return null;
  const n = (e.dataset.nth ??= String((window.nth = (window.nth ?? 0) + 1)));
  const r = e.getBoundingClientRect();
  const name = (e.getAttribute('aria-label') || e.title || e.textContent || e.placeholder || '').trim();
  const seen = e.checkVisibility({ opacityProperty: true, visibilityProperty: true }) && r.width > 1 && r.height > 1;
  return { n, name, seen, says: `${e.tagName.toLowerCase()}.${String(e.className).trim().replace(/\s+/g, '.')} “${name.slice(0, 40)}”` };
});
const inside = (w, selector) => w.page.evaluate((s) => !!document.activeElement?.closest(s), selector);
/** Goes through it with Tab until it begins again, and gives back what it came by. */
const round = async (w, most = 90) => {
  const all = new Map();
  for (let i = 0; i < most; i++) {
    await w.page.keyboard.press('Tab');
    let a = await at(w);
    if (a && all.has(a.n)) break;
    // It may just be fading in.
    for (let i = 0; i < 6 && a && !a.seen; i++) await w.wait(200), (a = await at(w));
    if (!a) continue;
    if (!a.seen) throw new Error(`Tab goes to something one cannot see: ${a.says}`);
    if (!a.name) throw new Error(`Tab goes to something without a name: ${a.says}`);
    all.set(a.n, a.says);
  }
  return [...all.values()];
};

export default [
  {
    name: 'Tab gets to everything one can see, and to nothing else',
    run: async (w) => {
      const home = (await round(w)).join('\n');
      for (const part of ['button.lens', 'Inbox', 'Filter', 'Write', 'div.list', 'New event', 'Daily standup']) if (!home.includes(part)) throw new Error(`Tab does not get to ${part}:\n${home}`);
      await w.open('Q4 roadmap');
      const letter = (await round(w)).join('\n');
      for (const part of ['Archive', 'Details of this message', 'button.lens']) if (!letter.includes(part)) throw new Error(`Tab does not get to ${part}:\n${letter}`);
      await w.calendar();
      const week = (await round(w)).join('\n');
      for (const part of ['Month', 'Calendars', 'Lunch & learn']) if (!week.includes(part)) throw new Error(`Tab does not get to ${part}:\n${week}`);
      if (week.includes('div.list')) throw new Error('Tab goes to the list below the calendar');
    },
  },
  {
    name: 'what opens takes the keys, keeps Tab inside, and gives the focus back',
    run: async (w) => {
      for (const from of ['.head .sieve', '.lens', '.way[data-way=folder]']) {
        await w.page.locator(from).focus();
        await w.key('Enter');
        await w.sees('.card');
        await w.until(() => inside(w, '.card'), `${from}: what opened has not got the focus`);
        for (let i = 0; i < 24; i++) {
          await w.page.keyboard.press(i % 4 === 3 ? 'Shift+Tab' : 'Tab');
          if (!(await inside(w, '.card'))) throw new Error(`${from}: Tab left it after ${i + 1}`);
        }
        await w.key('Escape');
        await w.gone('.card');
        await w.until(() => inside(w, from), `${from}: it has not got the focus back`);
      }
    },
  },
  {
    name: 'an event is opened with Enter, and Escape goes back to it',
    run: async (w) => {
      await w.calendar();
      await w.page.locator('.cal .ev', { hasText: 'Lunch & learn' }).focus();
      await w.key('Enter');
      await w.sees('.card .note', 'Lunch & learn');
      await w.until(() => inside(w, '.card'), 'its card has not got the focus');
      await w.key('Escape');
      await w.gone('.card');
      await w.until(() => inside(w, '.cal .ev'), 'the event has not got the focus back');
    },
  },
  {
    name: 'a question has the keys until it is answered, and the way back is under the hand',
    run: async (w) => {
      await w.folder('Spam');
      await w.page.locator('.look button', { hasText: 'Empty Spam' }).focus();
      await w.key('Enter');
      await w.sees('.question');
      await w.until(() => inside(w, '.question button'), 'no answer has the focus');
      for (let i = 0; i < 5; i++) {
        await w.key('Tab');
        if (!(await inside(w, '.question'))) throw new Error('Tab left the question');
      }
      await w.key('Escape');
      await w.gone('.question');
    },
  },
  {
    name: 'the list says which letter one is at, and Tab goes on from there',
    run: async (w) => {
      await w.key('j', 'j');
      const list = w.page.getByRole('listbox', { name: 'Inbox' });
      const id = await list.getAttribute('aria-activedescendant');
      const words = await w.page.locator(`#${id}`).innerText();
      await w.key('Enter');
      await w.sees('.page h1');
      const h1 = await w.words('.page h1');
      if (!words.includes(h1.trim())) throw new Error(`the list says “${words}”, and “${h1}” is open`);
      if (!(await inside(w, '.list'))) throw new Error('the list has not got the focus');
      await w.key('Tab');
      if (await inside(w, '.list')) throw new Error('Tab does not leave the list');
    },
  },
  {
    name: 'what one writes in says what it is for',
    run: async (w) => {
      await w.key('c');
      await w.sees('.writer');
      await w.sees('.writer .own-words[aria-label]:not([aria-label=""])');
      for (const name of ['To', 'Subject']) await w.page.locator('.writer').getByRole('textbox', { name, exact: true }).or(w.page.locator('.writer').getByRole('combobox', { name, exact: true })).first().waitFor({ timeout: 5000 });
    },
  },
  {
    name: 'what is typed right after a key is for what that opens, however busy the computer is',
    chromium: true,
    run: async (w) => {
      const slow = await w.page.context().newCDPSession(w.page);
      await slow.send('Emulation.setCPUThrottlingRate', { rate: 6 });
      /** One key after the other, without waiting for anything to come up. */
      const fast = async (...keys) => {
        for (const k of keys) if (k.length > 1 && !/^(Shift|Control)\+|^(Enter|Escape)$/.test(k)) for (const c of k) await w.page.keyboard.press(c === ' ' ? 'Space' : c);
        else await w.page.keyboard.press(k);
      };
      const own = (s) => w.page.evaluate((s) => { const el = document.querySelector(s); return (el?.value ?? el?.innerText ?? '').trim(); }, s);
      const says = (s, words) => w.until(async () => (await own(s)) === words, `${s} should say “${words}”`, 9000);
      // The letter has to open first, and E alone would archive it.
      await fast('j', 'j', 'j', 'r', 'Yes, see you there');
      await says('.foot .reply .words', 'Yes, see you there');
      await fast('Escape', 'Escape');
      await w.gone('.page:not(.writer) h1');
      await fast('j', 'j', 'Shift+F', 'maya');
      await says('.writer .to input', 'maya');
      await fast('Escape', 'Escape');
      await w.gone('.writer .about');
      await fast('/', 'roadmap');
      await says('.finder input', 'roadmap');
      await fast('Escape', 'Escape', 'Escape');
      await fast('0', 'c', 'Lunch with Maya', 'Enter');
      await w.sees('.cal .ev', 'Lunch with Maya');
      await w.gone('.cal .ev.names');
      w.is(await w.count('.cal .ev.names'), 0, 'events without a name');
    },
  },
  {
    name: 'a press beside a card shuts it, however soon it comes',
    run: async (w) => {
      await w.sees('.row.letter .who');
      for (const ms of [0, 20, 40, 80, 160, 320]) {
        await w.click('.head .sieve');
        await w.wait(ms);
        // There is nothing at that place but the ground of the list.
        await w.page.mouse.click(640, 20);
        await w.until(async () => !(await w.page.locator('.card').count()), `the card stays when one presses ${ms} ms after it opened`);
      }
      // Its own button shuts it as well, and the card has a picture of that above it.
      const b = await w.$('.head .sieve').boundingBox();
      for (let i = 0; i < 2; i++) await w.page.mouse.click(b.x + b.width / 2, b.y + b.height / 2), await w.wait(500);
      w.is(await w.page.locator('.card').count(), 0, 'cards that opened again');
    },
  },
  {
    name: 'what is said below waits for the hand that is on it',
    run: async (w) => {
      await w.open('Interview loop');
      await w.key('e');
      await w.toast('Archived');
      const b = await w.still('.toast.on');
      await w.page.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps: 4 });
      await w.wait(7000);
      await w.undo();
      await w.rowSees('Interview loop');
    },
  },
];
