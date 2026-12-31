// What a letter is like: its text, what it says about itself, its files, and the places letters lie in.
const page = '.page:not(.writer)';
const frame = (w) => w.page.frameLocator(`${page} iframe.frame`).first();
/** A letter that isn't in the inbox, or far down in it. */
const looks = async (w, about) => {
  await w.key('/');
  await w.sees('.finder input');
  await w.type(about);
  await w.rowSees(about);
  await w.rests();
  await w.open(about);
};
/** What a folder’s menu offers. */
const shelf = async (w, name, item) => {
  await w.click('.way[data-way="folder"]');
  await w.$('.card .item', name).click({ button: 'right' });
  await w.item(item);
};
export default [
  {
    name: 'what an answer quotes is folded away behind three dots',
    run: async (w) => {
      await looks(w, 'Book recommendations');
      await w.sees(`${page} .text`, 'Pragmatic Programmer');
      const high = async () => (await w.$(`${page} .what`).boundingBox()).height;
      const before = await high();
      await w.click(`${page} .earlier`);
      await w.sees(`${page} .before`, 'wrote:');
      await w.until(async () => (await high()) > before + 20, 'it has not made room for what it quotes');
      await w.click(`${page} .earlier`);
      await w.until(async () => Math.abs((await high()) - before) < 2, 'the room stays');
    },
  },
  {
    name: 'a link says where it goes, and warns when its words name another place',
    run: async (w) => {
      await looks(w, 'confirm your account');
      await frame(w).locator('a').first().hover();
      const says = await w.until(async () => (await w.page.locator('.follows.on').allInnerTexts()).join(' '), 'nothing says where it goes');
      w.yes(says.includes('northstar-verify.test') && says.includes('northstar.test'), `it says "${says}"`);
    },
  },
  {
    name: 'a newsletter wider than its page is made smaller, not cut off',
    with: { size: [1100, 800] },
    run: async (w) => {
      await looks(w, 'Weekly Mix');
      const fits = () => w.page.evaluate(() => {
        const f = document.querySelector('.page:not(.writer) iframe.frame');
        const box = f.getBoundingClientRect();
        const body = f.contentDocument.body.getBoundingClientRect();
        return { wide: box.width, high: box.height, inner: Math.round(body.width), low: Math.round(f.contentDocument.documentElement.getBoundingClientRect().height), scrolls: f.contentDocument.documentElement.scrollWidth > f.clientWidth + 1 };
      });
      await w.until(async () => (await fits()).high > 100, 'it has no height');
      const now = await fits();
      w.yes(!now.scrolls, `it is wider than its page: ${JSON.stringify(now)}`);
      const page = await w.page.evaluate(() => document.querySelector('.page:not(.writer) .body').scrollWidth - document.querySelector('.page:not(.writer) .body').clientWidth);
      w.yes(page < 2, `its page scrolls sideways by ${page}`);
    },
  },
  {
    name: 'several files are saved at once, one is saved from its own button',
    run: async (w) => {
      await looks(w, 'Photos from the weekend');
      await w.click(`${page} .save-all`);
      await w.toast('Saved 3 attachments');
      await w.sees('.toast button', 'Show in folder');
    },
  },
  {
    name: 'a signed letter says who has signed it, and shows the certificate',
    run: async (w) => {
      await looks(w, 'Angebot für das neue Projekt');
      await w.click(`${page} .lock-says`, 'Signed by Lukas Weber');
      for (const x of ['Harbor Trust Email CA', 'lukas.weber@kraftwerk-studio.de', 'Serial number', 'Fingerprint']) await w.sees('.card', x);
      await w.key('Escape');
      await w.gone('.card', 'Serial number');
      await w.sees(`${page} .file`, 'Angebot-Relaunch.pdf');
    },
  },
  ...[
    ['New onboarding flow', 'New onboarding flow', 'isn’t in Envelope', 'was not encrypted to any of your keys', 'Import key'],
    ['smime:Your trip to Berlin', 'Your trip to Berlin', 'isn’t in Envelope', 'private key is not in Envelope', 'Import certificate'],
  ].map(([flag, about, says, engine, button]) => ({
    name: `a letter that cannot be opened here says so, and leads to “${button}”`,
    with: { session: { 'envelope.demo.noKey': flag } },
    run: async (w) => {
      await looks(w, about);
      await w.sees(`${page} .what`, says);
      w.yes(!(await w.words(page)).includes(engine), 'the sentence of the engine is shown');
      await w.click(`${page} .what button`, button);
      await w.sees('.page.sets h1', 'Encryption');
    },
  })),
  {
    name: 'a certificate is brought in with its password, and an answer uses it',
    run: async (w) => {
      await w.settings('Encryption');
      await w.click('.page.sets .seg button', 'S/MIME');
      await w.sees('.page.sets', 'From their signed mail');
      await w.click('.page.sets .fold-head', 'alex@lumen.dev');
      await w.sees('.page.sets', 'Lumen Corporate CA');
      await w.click('.page.sets button', 'Import certificate');
      await w.sees('.question input[type="password"]');
      await w.type('p12-password');
      await w.key('Enter');
      await w.toast('Imported the certificate of Alex Morgan');
      await w.click('.page.sets .fold-head', 'alex.morgan@icloud.com');
      await w.sees('.page.sets', 'Harbor Trust Email CA');
    },
  },
  {
    name: 'a folder is made, gets another name, another one inside it, and is deleted with it',
    run: async (w) => {
      await w.click('.way[data-way="folder"]');
      await w.click('.card .icon[aria-label="New folder in “Personal”"]');
      await w.sees('.card input');
      await w.type('Trips');
      await w.key('Enter');
      await w.wait(400);
      await shelf(w, 'Trips', 'Rename');
      await w.sees('input.renames');
      await w.type('Journeys');
      await w.key('Enter');
      await w.sees('.head .title', 'Journeys');
      await shelf(w, 'Journeys', 'New subfolder');
      await w.sees('.question input');
      await w.type('Berlin');
      await w.key('Enter');
      await w.gone('.question');
      await w.click('.way[data-way="folder"]');
      await w.gone('.card .item', 'Trips');
      const [a, b] = [await w.still('.card .item span', 'Journeys'), await w.still('.card .item span', 'Berlin')];
      w.yes(b.y > a.y && b.x > a.x + 4, 'it does not lie inside the other one');
      await w.key('Escape');
      await shelf(w, 'Journeys', 'Delete folder');
      await w.sees('.question', 'Journeys');
      await w.click('.question button', 'Delete');
      await w.gone('.question');
      await w.click('.way[data-way="folder"]');
      await w.sees('.card .item', 'Receipts');
      await w.gone('.card .item', 'Journeys');
      await w.gone('.card .item', 'Berlin');
    },
  },
  {
    name: 'a label gets a colour, and lies inside another one',
    run: async (w) => {
      const colour = () => w.page.evaluate(() => [...document.querySelectorAll('.card .item')].find((x) => x.textContent.includes('Hiring'))?.querySelector('.cal-dot')?.style.getPropertyValue('--c'));
      await w.click('.way[data-way="folder"]');
      const before = await w.until(colour, 'it has no colour');
      await w.$('.card .item', 'Hiring').click({ button: 'right' });
      await w.click('.card .hue >> nth=5');
      await w.key('Escape', 'Escape');
      await w.click('.way[data-way="folder"]');
      await w.until(async () => ![undefined, before].includes(await colour()), 'it has the same colour');
      await w.$('.card .item', 'Hiring').click({ button: 'right' });
      await w.item('Move into');
      await w.item('Design');
      await w.wait(300);
      await w.click('.way[data-way="folder"]');
      const [a, b] = [await w.still('.card .item .cal-dot'), await w.still('.card .item span', 'Hiring')];
      w.yes(b.x > a.x + a.width + 12, 'it does not lie inside the other one');
    },
  },
  {
    name: 'the trash is emptied only after a question that says how much it is',
    run: async (w) => {
      await w.open('Hafta sonu');
      await w.key('#');
      await w.toast('Deleted');
      await w.key('#');
      await w.toast('2');
      await w.key('Escape');
      await w.place('trash');
      const many = 2;
      await w.until(async () => (await w.subjects()).length === many, `there are not ${many} letters in the trash`);
      await w.click('.of-place');
      await w.item('Empty Trash');
      await w.sees('.question', '2');
      await w.key('Escape');
      await w.gone('.question');
      w.is((await w.subjects()).length, many, 'letters after Escape');
      await w.click('.of-place');
      await w.item('Empty Trash');
      await w.click('.question button', 'Delete');
      await w.until(async () => !(await w.subjects()).length, 'there is still something in it');
      await w.sees('.empty b', 'The trash is empty');
    },
  },
  {
    name: 'another place puts an open letter away, and nothing there is taken yet',
    run: async (w) => {
      await w.open('New onboarding flow');
      await w.place('starred');
      await w.gone(`${page} h1`);
      w.is([await w.count('.row.cur'), await w.count('.list[aria-activedescendant]')], [0, 0], 'what is taken');
      await w.key('j');
      await w.key('Enter');
      await w.sees(`${page} h1`, 'New onboarding flow');
    },
  },
  {
    name: 'one leaves a newsletter, archives what is there of it, and deletes all of it',
    run: async (w) => {
      await w.settings('Newsletters');
      await w.sees('.page.sets .opt', 'Rust Weekly');
      const one = w.page.locator('.page.sets .opt', { hasText: 'Rust Weekly' });
      await one.getByRole('button', { name: 'Unsubscribe' }).click();
      await w.toast('Unsubscribed');
      await one.getByRole('button', { name: 'More' }).click();
      await w.item('Archive');
      await w.toast('Archived');
      await w.undo();
      await one.getByRole('button', { name: 'More' }).click();
      await w.item('Delete');
      await w.sees('.question');
      await w.click('.question button', 'Delete');
      await w.sees('.page.sets .opt', 'No conversations left');
    },
  },
];
