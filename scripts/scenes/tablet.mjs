// A finger on a large screen: everything stands where it stands for a mouse, and a finger can do all of it.
const wide = { size: [1194, 834] };
const high = { size: [834, 1194] };
/** Where a row's words are, and how wide the list is. */
const row = async (w, subject) => {
  const [x, y] = await w.middle('.row.letter .sub', subject);
  return { x, y, list: await w.$('.list').boundingBox() };
};
/** Pulls a letter over one of the places on the left, and leaves it in the hand. */
const carry = async (w, subject, place) => {
  const { y, list } = await row(w, subject);
  const goal = await w.$(`.way[data-way="${place}"]`).boundingBox();
  const from = [list.x + list.width * 0.55, y];
  await w.down(...from);
  await w.to(from[0] - 60, y, 120);
  await w.to(goal.x + goal.width / 2, goal.y + goal.height / 2, 420);
  await w.wait(260);
};
export default [
  {
    name: 'a tap opens a letter, and a finger pushes the list and the letter',
    with: wide,
    async run(w) {
      await w.look('the inbox');
      const { list } = await row(w, 'New onboarding flow');
      const [x, y] = [list.x + list.width / 2, list.y + list.height * 0.7];
      const top = async () => (await w.$('.row.letter .sub', 'Q4 roadmap').boundingBox()).y;
      const was = await top();
      await w.down(x, y);
      await w.to(x, y - 90, 200);
      await w.wait(120);
      await w.up();
      await w.rests();
      const by = was - (await top());
      w.yes(by > 70 && by < 95, `the list has gone ${by} pixels`);
      await w.click('.row.letter .sub', 'Q4 roadmap');
      await w.sees('.page:not(.writer) h1', 'Q4 roadmap');
      await w.look('a letter beside the list');
      await w.click('.page .close');
      await w.gone('.page:not(.writer) h1');
    },
  },
  {
    name: 'a letter is pulled away to the left, and put off to the right',
    with: wide,
    async run(w) {
      const { x, y } = await row(w, 'Q4 roadmap');
      await w.drag([x + 200, y], [x + 30, y + 2], 240);
      await w.toast('Archived');
      await w.rowGone('Q4 roadmap');
      await w.undo();
      await w.rowSees('Q4 roadmap');
      const late = await row(w, 'New onboarding flow');
      await w.down(late.x, late.y);
      await w.to(late.x + 170, late.y + 2, 320);
      await w.sees('.tape');
      await w.look('how late');
      await w.up();
      await w.toast('Comes back');
      await w.rowGone('New onboarding flow');
      await w.undo();
      await w.rowSees('New onboarding flow');
    },
  },
  {
    name: 'a letter is carried into the archive, onto the stars and to what is to be done',
    with: wide,
    async run(w) {
      await carry(w, 'Q4 roadmap', 'starred');
      await w.look('a letter above a place');
      await w.up();
      await w.sees('.row.letter.starred .sub', 'Q4 roadmap');
      await carry(w, 'Offsite planning', 'todo');
      await w.up();
      await w.toast('To do today');
      await carry(w, 'Q4 roadmap', 'archive');
      await w.up();
      await w.toast('Archived');
      await w.rowGone('Q4 roadmap');
      await w.undo();
      await w.rowSees('Q4 roadmap');
    },
  },
  {
    name: 'let go of above Later it asks when, above the folders it asks which',
    with: wide,
    async run(w) {
      await carry(w, 'Q4 roadmap', 'later');
      await w.up();
      await w.item('Tomorrow');
      await w.toast('Comes back tomorrow');
      await w.rowGone('Q4 roadmap');
      await w.undo();
      await w.rowSees('Q4 roadmap');
      await carry(w, 'Q4 roadmap', 'folder');
      await w.up();
      await w.item('Releases');
      await w.toast('Moved to Releases');
      await w.rowGone('Q4 roadmap');
    },
  },
  {
    name: 'faces take several letters, and they go together',
    with: wide,
    async run(w) {
      const face = (subject) => w.page.locator('.row.letter', { has: w.page.locator('.sub', { hasText: subject }) }).locator('.face');
      for (const s of ['Q4 roadmap', 'Offsite planning']) {
        const b = await face(s).boundingBox();
        await w.tap(b.x + b.width / 2, b.y + b.height / 2);
      }
      await w.sees('.several', '2');
      await w.look('two of them');
      await carry(w, 'Q4 roadmap', 'archive');
      await w.up();
      await w.toast('2 archived');
      await w.rowGone('Q4 roadmap');
      await w.rowGone('Offsite planning');
      await w.undo();
      await w.rowSees('Q4 roadmap');
      await w.rowSees('Offsite planning');
    },
  },
  {
    name: 'a finger that lies still gets the menu, and goes on to what it wants',
    with: wide,
    async run(w) {
      await w.hold('.row.letter .sub', 'Q4 roadmap');
      await w.sees('.card .item', 'Archive');
      await w.still('.card .item');
      await w.look('the menu of a letter');
      const b = await w.$('.card .item', 'Archive').boundingBox();
      await w.to(b.x + b.width / 2, b.y + b.height / 2, 240);
      await w.up();
      await w.rowGone('Q4 roadmap');
      await w.toast('Archived');
    },
  },
  {
    name: 'a letter becomes an hour in the day beside it',
    with: wide,
    async run(w) {
      const { x, y } = await row(w, 'New onboarding flow');
      const day = await w.$('.cal').boundingBox();
      await w.down(x, y);
      await w.to(x + 80, y, 140);
      await w.to(day.x + day.width / 2, day.y + day.height * 0.6, 420);
      await w.wait(300);
      await w.look('above an hour');
      await w.up();
      await w.toast('Comes back today');
      await w.rowGone('New onboarding flow');
      await w.sees('.cal .ev.rest', 'Maya');
    },
  },
  {
    name: 'an appointment is drawn into the week and carried on',
    with: wide,
    async run(w) {
      await w.click('.two-ways button', 'Calendar');
      await w.sees('.cal .seg button');
      await w.still('.cal .seg button');
      await w.look('the week');
      const cal = await w.$('.cal').boundingBox();
      const at = [cal.x + cal.width * 0.93, cal.y + cal.height * 0.62];
      await w.hold(at, null, 640);
      await w.to(at[0], at[1] + 50, 200);
      await w.up();
      await w.sees('.card .framed .name');
      await w.type('Gardening');
      await w.key('Enter');
      await w.toast('In your calendar');
      await w.sees('.cal .ev b', 'Gardening');
      const from = await w.middle('.cal .ev b', 'Gardening');
      await w.hold(from, null, 640);
      await w.to(from[0] - 150, from[1] + 30, 380);
      await w.wait(120);
      await w.up();
      await w.wait(500);
      const now = await w.box('.cal .ev b', 'Gardening');
      w.yes(from[0] - now.x > 90, `it has gone ${from[0] - now.x} pixels to the left`);
    },
  },
  {
    name: 'two fingers go from the week to the month and back',
    with: wide,
    async run(w) {
      await w.click('.two-ways button', 'Calendar');
      await w.sees('.cal .seg button');
      await w.still('.cal .seg button');
      const which = () => w.page.locator('.cal .seg button[aria-pressed="true"]').filter({ visible: true }).innerText();
      w.is(await which(), 'Week', 'the view');
      await w.pinch(700, 480, 420, 90);
      await w.until(async () => (await which()) === 'Month', 'two fingers do not lead to the month');
      await w.look('the month');
      await w.pinch(700, 480, 90, 138);
      await w.until(async () => (await which()) === 'Week', 'two fingers do not lead back');
      // Further apart there are fewer days, and at last only the one beside the mail: how far depends on the hand.
      await w.pinch(700, 480, 60, 460);
      await w.gone('.cal .seg button[aria-pressed="true"]', 'Week');
    },
  },
  {
    name: 'held upright everything fits, and the calendar comes over it',
    with: high,
    async run(w) {
      await w.look('the inbox, upright');
      await w.click('.row.letter .sub', 'Q4 roadmap');
      await w.sees('.page:not(.writer) h1', 'Q4 roadmap');
      await w.look('a letter, upright');
      await w.click('.page .close');
      await w.gone('.page:not(.writer) h1');
      // Here the places on the left are only their signs.
      await w.click('.two-ways button >> nth=1');
      await w.sees('.cal .seg button');
      await w.still('.cal .seg button');
      await w.look('the week, upright');
      await w.click('.two-ways button >> nth=0');
      await w.rowSees('Q4 roadmap');
      await w.click('.way[data-way="todo"]');
      await w.sees('.row.task .who');
      await w.look('to do, upright');
    },
  },
  ...[['held upright', high], ['on its side', wide]].map(([how, o]) => ({
    name: `${how}, the tools of a letter one writes are pressed, and only Send sends it`,
    with: o,
    async run(w) {
      await w.key('c');
      await w.sees('.writer .about');
      await w.wait(250);
      await w.type('maya');
      await w.key('Enter');
      await w.click('.writer .about');
      await w.type('Lunch');
      await w.look('a letter one writes');
      await w.click('.writer .acts .dots');
      await w.sees('.card .item', 'Templates');
      await w.key('Escape');
      await w.gone('.card');
      await w.click('.writer .acts .clock');
      await w.sees('.card .item', 'Tomorrow');
      await w.key('Escape');
      await w.gone('.card');
      await w.sees('.writer .about', 'Lunch');
      await w.click('.writer .send');
      await w.gone('.writer .about');
    },
  })),
  {
    name: 'turned round, a letter stays and what is written stays',
    with: wide,
    async run(w) {
      await w.click('.row.letter .sub', 'Q4 roadmap');
      await w.sees('.page:not(.writer) h1', 'Q4 roadmap');
      await w.click('.page .replies .main');
      await w.sees('.page .reply.on');
      await w.type('On my way');
      await w.page.setViewportSize({ width: 834, height: 1194 });
      await w.wait(500);
      await w.sees('.page:not(.writer) h1', 'Q4 roadmap');
      await w.sees('.page .reply .words', 'On my way');
      await w.look('turned round');
      await w.page.setViewportSize({ width: 1194, height: 834 });
      await w.wait(500);
      await w.sees('.page .reply .words', 'On my way');
    },
  },
  {
    name: 'the keyboard lies on top of the window, and what is written stays above it',
    with: wide,
    async run(w) {
      await w.click('.write');
      await w.sees('.writer .to input');
      await w.still('.writer .to input');
      await w.type('Maya');
      await w.click('.guess button', 'Maya Chen');
      await w.click('.writer .about');
      await w.type('Lunch');
      await w.click('.writer .own-words');
      await w.type('See you at one');
      await w.page.setViewportSize({ width: 1194, height: 430 });
      await w.wait(500);
      await w.look('writing with the keyboard', false);
      const [words, send] = [await w.box('.writer .words'), await w.box('.writer .send')];
      w.yes(words.y > 0 && send.y + send.height < 430, `Send ends at ${send.y + send.height}`);
      await w.click('.writer .send');
      await w.toast('');
    },
  },
  {
    name: 'the window rises with the keyboard, and what one writes stays in sight',
    with: { ...wide, at: '?safe=24,20' },
    async run(w) {
      const keys = (high) => w.page.evaluate((keys) => postMessage({ keys }, '*'), high);
      /** Where the text one writes ends, and where the lower edge of its page is. */
      const ends = () => w.page.evaluate(() => {
        const at = getSelection().getRangeAt(0).cloneRange();
        const last = at.getClientRects()[0] ?? at.startContainer.parentElement.getBoundingClientRect();
        return { words: Math.round(last.bottom), page: Math.round(document.querySelector('.page.writer').getBoundingClientRect().bottom) };
      });
      await w.click('.write');
      await w.sees('.writer .to input');
      await w.still('.writer .to input');
      await w.click('.writer .own-words');
      for (let i = 1; i < 24; i++) await w.type(`${i}`), await w.key('Enter');
      await w.type('the end');
      const before = await ends();
      w.yes(before.words > 520, `the text only goes down to ${before.words}`);
      await keys(400);
      // On its way it is somewhere between: it comes along, and doesn't jump.
      const way = [];
      for (let i = 0; i < 40; i++) way.push((await ends()).page), await w.wait(16);
      await w.wait(300);
      const now = await ends();
      w.yes(now.page <= 834 - 400, `the page ends at ${now.page}`);
      w.yes(way.some((y) => y > now.page + 20 && y < before.page - 20), `it jumped: ${[...new Set(way)].join(' ')}`);
      w.yes(now.words < now.page, `the text ends at ${now.words}, the page at ${now.page}`);
      await w.look('a long letter with the keyboard', false);
      await keys(0);
      await w.wait(700);
      w.is((await ends()).page, before.page, 'where the page ends without it');
    },
  },
];
