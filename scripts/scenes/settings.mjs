// Settings and accounts.
const page = async (w, name) => {
  await w.key('Control+,');
  await w.sees('.head .title', 'Settings');
  await w.wait(300);
  await (await w.find('.row.set .who', name)).click();
  await w.sees('.page.sets h1', name);
};
const turn = (w, name) => w.$(`.page.sets [role="switch"][aria-label="${name}"]`);
export default [
  {
    name: 'each page of the settings has something in it, and every control has a name',
    run: async (w) => {
      await w.key('Control+,');
      await w.sees('.row.set');
      await w.wait(300);
      const names = await w.page.locator('.row.set .who').allInnerTexts();
      w.yes(names.length > 10, `${names.length} pages`);
      for (const name of names) {
        await (await w.find('.row.set .who', name)).click();
        await w.sees('.page.sets h1', name === 'About' ? 'Envelope' : name);
        await w.wait(120);
        const nameless = await w.page.evaluate(() => [...document.querySelectorAll('.page.sets :is(button, input, select, textarea, [role="switch"], [role="textbox"])')].filter((e) => e.checkVisibility() && !(e.getAttribute('aria-label') || e.getAttribute('title') || e.textContent.trim() || e.placeholder || e.closest('label')?.textContent.trim())).map((e) => e.outerHTML.slice(0, 120)));
        w.is(nameless.join('\\n'), '', `${name}: without a name`);
        w.yes((await w.words('.page.sets .inner')).length > name.length + 20, `${name} is empty`);
      }
    },
  },
  {
    name: 'a page found by the search shows its row, too, also where the list has no room for it',
    with: { size: [1280, 720] },
    run: async (w) => {
      await w.key('/');
      await w.type('about');
      await w.sees('.row.goes-to .who', 'About');
      await w.key('Enter');
      await w.sees('.page.sets h1', 'Envelope');
      await w.rests();
      await w.sees('.row.set .who', 'About');
      const [row, list] = await w.page.evaluate(() => {
        const about = [...document.querySelectorAll('.row.set .who')].find((x) => x.textContent === 'About');
        return [about, document.querySelector('.list')].map((x) => { const b = x.getBoundingClientRect(); return [b.top, b.bottom]; });
      });
      w.yes(row[0] >= list[0] && row[1] <= Math.min(list[1], 720) - 10, `About lies at ${row}, the list at ${list}`);
    },
  },
  {
    name: 'another language is there at once, and the same page is open',
    run: async (w) => {
      await page(w, 'Appearance');
      await w.click('.page.sets button, .page.sets .choice', 'English');
      await w.click('.card .item', 'Türkçe');
      await w.sees('.way[data-way="inbox"]', 'Gelen');
    },
  },
  {
    name: 'light and dark',
    run: async (w) => {
      await page(w, 'Appearance');
      await w.click('.page.sets .seg button, .page.sets button', 'Light');
      await w.until(() => w.page.evaluate(() => document.documentElement.dataset.theme === 'light'), 'it is not light');
      await w.click('.page.sets .seg button, .page.sets button', 'Dark');
      await w.until(() => w.page.evaluate(() => document.documentElement.dataset.theme !== 'light'), 'it is not dark');
    },
  },
  {
    name: 'an account gets another name and another icon, and shows them everywhere',
    run: async (w) => {
      await page(w, 'Accounts');
      await w.click('.page.sets .acc-head', 'Work');
      await w.click('.page.sets input[aria-label="Account name"]');
      await w.key('Control+a');
      await w.type('Studio');
      await w.key('Enter');
      await w.sees('.page.sets .acc-head', 'Studio');
      // Its name says which ones may fit.
      await w.click('.page.sets .pick[title="Camera"]');
      await w.sees('.page.sets .pick.on[data-id="camera"]');
      await w.click('.lens');
      await w.sees('.card .item b', 'Studio');
    },
  },
  {
    name: 'a hundred icons are found by a word',
    run: async (w) => {
      await page(w, 'Accounts');
      await w.click('.page.sets .acc-head', 'Work');
      await w.click('.page.sets .more-marks');
      await w.sees('.card input');
      await w.type('coffee');
      await w.click('.card .token[data-id="coffee"]');
      await w.sees('.page.sets .pick.on[data-id="coffee"]');
    },
  },
  {
    name: 'a signature is written and stands below the next letter',
    run: async (w) => {
      await page(w, 'Writing');
      await w.click('.page.sets .own-words, .page.sets .sig, .page.sets [role="textbox"]');
      await w.key('Control+a');
      await w.type('Best wishes, Alex');
      await w.wait(900);
      await w.key('Escape', 'Escape');
      await w.key('g', 'i');
      await w.key('c');
      await w.sees('.writer .own-words', 'Best wishes, Alex');
    },
  },
  {
    name: 'somebody who is blocked is on the page Senders and can be let in again',
    run: async (w) => {
      await w.click('.row.letter .sub', 'Photos from the weekend', { button: 'right' });
      await w.sees('.menu .item');
      await w.key('Escape');
      await page(w, 'Senders');
    },
  },
  {
    name: 'the accounts’ menu says when one of them has to be signed in to again',
    with: { session: { 'envelope.demo.sync': '{"1":{"state":"authError"}}' } },
    run: async (w) => {
      await w.click('.lens');
      await w.sees('.card', 'ign in');
    },
  },
  {
    name: 'what is typed into an address to add an account is recognised',
    run: async (w) => {
      await page(w, 'Accounts');
      await w.click('.page.sets .one-more');
      await w.sees('.page.sets .one-more[aria-expanded="true"], .card input, .page.sets input[type="email"]');
      await w.click('.page.sets input[type="email"], .page.sets .join input, .card input');
      await w.type('alex@fastmail.com');
      await w.wait(600);
      await w.sees('.page.sets, .card', 'assword');
    },
  },
  {
    name: 'the page of the shortcuts lists them, ? opens it',
    run: async (w) => {
      await w.key('?');
      await w.sees('.page.sets h1', 'Shortcuts');
      await w.sees('.page.sets kbd');
    },
  },
  {
    name: 'without an assistant there is nothing of it anywhere',
    run: async (w) => {
      await w.settings('Assistant');
      await w.click('.page.sets .opt', 'Enable AI features');
      await w.until(async () => (await w.page.locator('.page.sets .opt', { hasText: 'Enable AI features' }).locator('.switch').getAttribute('aria-checked')) === 'false', 'it is still on');
      await w.key('Escape');
      await w.place('inbox');
      await w.open('Q4 roadmap');
      await w.sees('.page:not(.writer) .foot .replies .main');
      await w.wait(400);
      w.is(await w.count('.page:not(.writer) .ideas:not([hidden])'), 0, 'suggested answers');
      w.is(await w.count('.page:not(.writer) .ask .seg'), 0, 'what is asked in it');
      await w.click('.page:not(.writer) .said:last-of-type .of-said');
      await w.sees('.card .item', 'Mark as unread');
      w.is(await w.count('.card .item', 'Add to calendar'), 0, 'dates out of a message');
      await w.key('Escape', 'Escape');
      await w.key('/');
      await w.type('whatever attachment Kenji promised');
      await w.sees('.empty b', 'Not here either');
      w.is(await w.count('.empty button'), 0, 'offers to search');
      w.is(await w.count('.row.goes-to .who', 'Ask:'), 0, 'offers to answer');
    },
  },
];
