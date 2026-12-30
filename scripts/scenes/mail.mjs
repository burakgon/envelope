// Reading, putting away, looking for.
const FIRST = 'New onboarding flow';
export default [
  {
    name: 'the inbox lists letters, the newest first, and bundles below',
    run: async (w) => {
      const all = await w.subjects();
      w.yes(all.length >= 8, `only ${all.length} letters`);
      w.yes(all[0].startsWith(FIRST), `the first is ${all[0]}`);
      await w.sees('.row.bundle b', 'Newsletters');
      await w.sees('.row.bundle b', 'Notifications');
      w.is(await w.words('.tally'), '8', 'unread');
    },
  },
  {
    name: 'a letter opens, j and k go on, Escape puts it back',
    run: async (w) => {
      await w.open(FIRST);
      await w.sees('.page .text', 'Hey Alex!');
      await w.key('j');
      await w.sees('.page h1', 'Hafta sonu planı?');
      await w.key('k');
      await w.sees('.page h1', FIRST);
      await w.key('Escape');
      await w.gone('.page h1', FIRST);
    },
  },
  {
    name: 'an open letter counts as read, and u says that it is not',
    run: async (w) => {
      await w.open(FIRST);
      await w.until(async () => (await w.words('.tally')) === '7', 'it still counts as unread');
      await w.key('u');
      await w.until(async () => (await w.words('.tally')) === '8', 'it still counts as read');
    },
  },
  {
    name: 'e archives and shows the next one, z brings it back',
    run: async (w) => {
      await w.open(FIRST);
      await w.key('e');
      await w.toast('Archived');
      await w.rowGone(FIRST);
      await w.key('z');
      await w.rowSees(FIRST);
      await w.place('archive');
      await w.rowGone(FIRST);
    },
  },
  {
    name: 'the letter one presses is the one that opens, also when another comes in above it before one lets go',
    run: async (w) => {
      await w.open(FIRST);
      await w.key('e');
      await w.toast('Archived');
      await w.key('Escape');
      await w.rowGone(FIRST);
      await w.wait(500);
      const subject = (await w.subjects())[1];
      const b = await w.$('.row.letter .sub', subject).boundingBox();
      await w.page.mouse.move(b.x + 30, b.y + b.height / 2);
      await w.page.mouse.down();
      await w.key('z');
      await w.rowSees(FIRST);
      await w.wait(500);
      await w.page.mouse.up();
      await w.sees('.page h1', subject);
    },
  },
  {
    name: 'an archived letter lies in Archive and goes back from there',
    run: async (w) => {
      await w.open(FIRST);
      await w.key('e');
      await w.toast('Archived');
      await w.key('Escape');
      await w.place('archive');
      await w.rowSees(FIRST);
      await w.open(FIRST);
      await w.key('.');
      await w.item('Move');
      await w.item('Inbox');
      await w.toast('Inbox');
      await w.place('inbox');
      await w.rowSees(FIRST);
    },
  },
  {
    name: 'h puts a letter off, and it lies under Later and in the calendar',
    run: async (w) => {
      await w.open(FIRST);
      await w.key('h');
      await w.sees('.card .item', 'Tomorrow');
      await w.key('2');
      await w.toast('Comes back');
      await w.rowGone(FIRST);
      await w.place('later');
      await w.rowSees(FIRST);
      await w.key('z');
      await w.place('inbox');
      await w.rowSees(FIRST);
    },
  },
  {
    name: 'any other time is an hour of the calendar one presses on',
    run: async (w) => {
      await w.open(FIRST);
      await w.key('h');
      await w.item('Any other time');
      await w.sees('.chooses-says');
      const cal = await w.$('.cal').boundingBox();
      await w.page.mouse.move(cal.x + cal.width / 2, cal.y + 520, { steps: 4 });
      await w.page.mouse.click(cal.x + cal.width / 2, cal.y + 520);
      await w.toast('Comes back');
      await w.rowGone(FIRST);
    },
  },
  {
    name: 'm mutes a letter, and z takes that back',
    run: async (w) => {
      await w.open(FIRST);
      await w.key('m');
      await w.toast('Muted');
      await w.rowGone(FIRST);
      await w.key('z');
      await w.rowSees(FIRST);
    },
  },
  {
    name: 's gives a letter a star, and Starred has it',
    run: async (w) => {
      await w.open('Hafta sonu planı?');
      await w.key('s', 'Escape');
      await w.place('starred');
      await w.rowSees('Hafta sonu planı?');
    },
  },
  {
    name: '# moves to the trash, and there it goes for good only after a question',
    run: async (w) => {
      await w.open(FIRST);
      await w.key('#');
      await w.toast('Deleted');
      await w.key('Escape');
      await w.folder('Trash');
      await w.rowSees(FIRST);
      await w.open(FIRST);
      await w.key('#');
      await w.sees('.question', '?');
      await w.click('.question button', 'Delete');
      await w.rowGone(FIRST);
    },
  },
  {
    name: '! says that something is spam, and in Spam that it is not',
    run: async (w) => {
      await w.open(FIRST);
      await w.key('!');
      await w.toast('Spam');
      await w.key('Escape');
      await w.folder('Spam');
      await w.open(FIRST);
      await w.key('!');
      await w.toast('Inbox');
      await w.place('inbox');
      await w.rowSees(FIRST);
    },
  },
  {
    name: 'v moves into a folder one makes on the way',
    run: async (w) => {
      await w.open(FIRST);
      await w.key('v');
      await w.sees('.card input');
      await w.type('Launch party');
      await w.item('Launch party');
      await w.toast('Launch party');
      await w.rowGone(FIRST);
      await w.folder('Launch party');
      await w.rowSees(FIRST);
    },
  },
  {
    name: 'l gives a letter a label and takes it off again',
    run: async (w) => {
      await w.open(FIRST);
      await w.sees('.lies', 'Design');
      await w.key('l');
      await w.sees('.card .item', 'Design');
      await w.item('Design');
      await w.gone('.lies', 'Design');
      await w.item('Design');
      await w.sees('.lies', 'Design');
    },
  },
  {
    name: 'some are taken with x and Shift, and archived together',
    run: async (w) => {
      await w.key('j', 'j');
      const [a, b] = (await w.subjects()).slice(0, 2);
      await w.key('x', 'Shift+J');
      await w.sees('.several', '2 selected');
      await w.key('e');
      await w.toast('2');
      await w.rowGone(a);
      await w.rowGone(b);
      await w.key('z');
      await w.rowSees(a);
      await w.rowSees(b);
    },
  },
  {
    name: 'some are taken by drawing over their faces',
    run: async (w) => {
      const [a, , c] = await Promise.all([0, 1, 2].map((i) => w.page.locator('.row.letter .face').nth(i).boundingBox()));
      await w.page.mouse.move(a.x + 12, a.y + 12);
      await w.page.mouse.down();
      await w.page.mouse.move(c.x + 12, c.y + 12, { steps: 8 });
      await w.page.mouse.up();
      await w.sees('.several', '3 selected');
      await w.key('Escape');
      await w.gone('.several', 'selected');
    },
  },
  {
    name: 'Ctrl A takes all of them, and archiving takes all of the place',
    run: async (w) => {
      await w.place('starred');
      const n = (await w.subjects()).length;
      await w.key('Control+a');
      await w.sees('.several', 'selected');
      await w.key('e');
      await w.toast('Archived');
      await w.until(async () => (await w.subjects()).length <= n, 'nothing happened');
    },
  },
  {
    name: 'the filter shows only what one asks for, and says so in the header',
    run: async (w) => {
      await w.key('f');
      await w.item('With attachments');
      await w.key('Escape');
      await w.sees('.head .sieved', 'attachments');
      await w.rowGone(FIRST);
      await w.rowSees('Q4 roadmap');
      await w.click('.head .sieved button');
      await w.rowSees(FIRST);
    },
  },
  {
    name: 'a list keeps the order one gives it, and others keep theirs',
    run: async (w) => {
      await w.key('f');
      await w.click('.card .seg button', 'Oldest');
      await w.key('Escape');
      await w.rowGone(FIRST);
      await w.sees('.head', 'Oldest');
      await w.place('archive');
      await w.gone('.head .sieved', 'Oldest');
      await w.place('inbox');
      await w.sees('.head', 'Oldest');
      await w.page.reload();
      await w.sees('.head', 'Oldest');
    },
  },
  {
    name: 'a bundle opens where it lies, and is put away as a whole',
    run: async (w) => {
      await w.click('.row.bundle b', 'Newsletters');
      await w.rowSees('The Daily Byte');
      await w.$('.row.bundle b', 'Newsletters').click({ button: 'right' });
      await w.item('Archive all');
      await w.toast('Archived');
      await w.gone('.row.bundle b', 'Newsletters');
      await w.key('z');
      await w.sees('.row.bundle b', 'Newsletters');
    },
  },
  {
    name: 'without bundles every letter is one of the list',
    with: { set: { splitInbox: false } },
    run: async (w) => {
      w.is(await w.count('.row.bundle b', 'Newsletters'), 0, 'bundles');
      await w.rowSees('Daily Byte');
    },
  },
  {
    name: 'a letter nobody has replied to lies on top, comes back later, or is done',
    run: async (w) => {
      await w.click('.row.bundle b', 'Follow up');
      await w.open('Contract renewal');
      await w.sees('.rests', 'Nobody has replied yet');
      await w.click('.rests button', 'Remind me again');
      await w.item('Tomorrow');
      await w.gone('.rests', 'Nobody has replied yet');
      await w.key('z');
      await w.sees('.rests', 'Nobody has replied yet');
      await w.click('.rests button', 'Done');
      await w.gone('.rests', 'Nobody has replied yet');
    },
  },
  {
    name: 'a finger’s way to archive also works with two on a touchpad',
    run: async (w) => {
      await w.sees('.row.bundle b', 'Follow up');
      await w.wait(300);
      const b = await w.row(FIRST).boundingBox();
      await w.page.mouse.move(b.x + 40, b.y + 6);
      await Promise.all(Array.from({ length: 14 }, () => w.page.mouse.wheel(12, 0)));
      await w.toast('Archived');
      await w.rowGone(FIRST);
    },
  },
  {
    name: 'the messages of a conversation fold, ; unfolds them, n and p go through them',
    run: async (w) => {
      await w.open('Offsite planning');
      const folded = await w.count('.page .said.folded, .page .said.shut');
      await w.key(';');
      await w.until(async () => (await w.count('.page .said.folded, .page .said.shut')) < Math.max(1, folded), 'they are still folded');
      const top = () => w.page.evaluate(() => document.querySelector('.page:not(.writer) .body').scrollTop);
      await w.key('n', 'n');
      let [low, same] = [-1, 0];
      await w.until(async () => (same = low === (low = await top()) ? same + 1 : 0) > 4, 'n does not come to rest');
      await w.key('p');
      await w.until(async () => (await top()) <= low, 'p goes the wrong way');
    },
  },
  {
    name: 'Space reads on, and at the end opens the next unread letter',
    with: { size: [1440, 620] },
    run: async (w) => {
      await w.open(FIRST);
      const top = () => w.page.evaluate(() => document.querySelector('.page:not(.writer) .body').scrollTop);
      await w.key('Space');
      await w.until(async () => (await top()) > 60, 'Space does not scroll');
      await w.key('Home');
      await w.until(async () => (await top()) < 2, 'Home does not go to the top');
      await w.key('End');
      await w.until(() => w.page.evaluate(() => { const b = document.querySelector('.page:not(.writer) .body'); return b.scrollTop + b.clientHeight > b.scrollHeight - 2; }), 'End does not go to the end');
      await w.key('Space');
      await w.sees('.page h1', 'Hafta sonu planı?');
    },
  },
  {
    name: 'the menu key and Shift F10 open a letter’s menu, and the arrows go through it',
    run: async (w) => {
      await w.key('j', 'j', 'Shift+F10');
      await w.sees('.menu .item', 'Reply');
      const at = () => w.page.evaluate(() => document.querySelector('.menu .item.cur')?.textContent ?? '');
      await w.key('ArrowDown');
      const first = await at();
      await w.key('End');
      w.yes((await at()) !== first, 'End stays where it was');
      await w.key('Home');
      w.is(await at(), first, 'Home');
      await w.key('Tab');
      w.yes((await at()) !== first, 'Tab leaves the menu');
      await w.key('Escape');
      await w.gone('.menu');
    },
  },
  {
    name: 'a right click offers what belongs to the thing below it',
    run: async (w) => {
      await w.row(FIRST).click({ button: 'right' });
      await w.sees('.menu .item', 'Archive');
      await w.item('Star');
      await w.gone('.menu');
      await w.row(FIRST).click({ button: 'right' });
      await w.item('Archive');
      await w.rowGone(FIRST);
    },
  },
  {
    name: 'one account at a time, by its number and from the menu',
    run: async (w) => {
      await w.key('3');
      await w.sees('.lens b', 'Personal');
      await w.rowGone(FIRST);
      await w.click('.lens');
      await w.click('.card .item b', /^Work$/);
      await w.sees('.lens b', 'Work');
      await w.rowSees(FIRST);
      await w.click('.lens');
      await w.item('All accounts');
      await w.rowSees('Hafta sonu planı?');
    },
  },
  {
    name: 'everything in the inbox is marked as read from its menu, and undone',
    run: async (w) => {
      await w.$('.way[data-way="inbox"]').click({ button: 'right' });
      await w.item('Mark all as read');
      await w.until(async () => !(await w.page.locator('.head .tally').textContent()).trim(), 'some are still unread');
      await w.undo();
      await w.until(async () => (await w.words('.tally')) === '8', 'they are still read');
    },
  },
  {
    name: 'one by one, a letter leads to the conversation it belongs to',
    with: { set: { conversationView: false } },
    run: async (w) => {
      const all = async () => (await w.subjects()).filter((s) => s.includes('Q4 roadmap')).length;
      const top = async () => {
        // Not on the time itself: under the pointer its place is taken by what one can do with the row.
        await w.page.locator('.row.letter', { hasText: '8:03 AM' }).first().locator('.sub').click();
        await w.sees('.page:not(.writer) h1', 'Q4 roadmap');
        await w.still('.page:not(.writer) h1');
      };
      await top();
      w.is(await w.count('.page:not(.writer) .said'), 1, 'messages of a single letter');
      await w.click('.page .more-said', '3 more messages in this conversation');
      await w.until(async () => (await w.count('.page:not(.writer) .said')) === 4, 'the whole conversation does not open');
      await w.key('Escape');
      await w.wait(400);
      // Only this one of them is archived.
      const before = await all();
      await top();
      await w.key('e');
      await w.toast('Archived');
      await w.until(async () => (await all()) < before, 'it is still in the list');
    },
  },
  {
    name: 'Undo leads back into the letter one was in, also when the next one is open by now',
    run: async (w) => {
      await w.open('New onboarding flow');
      await w.key('e');
      await w.sees('.page:not(.writer) h1', 'Hafta sonu');
      await w.key('z');
      await w.sees('.page:not(.writer) h1', 'New onboarding flow');
      await w.rowSees('New onboarding flow');
      // Whoever has gone on by themselves stays where they are.
      await w.key('e');
      await w.sees('.page:not(.writer) h1', 'Hafta sonu');
      await w.key('j');
      await w.sees('.page:not(.writer) h1', 'Q4 roadmap');
      await w.key('z');
      await w.rowSees('New onboarding flow');
      await w.sees('.page:not(.writer) h1', 'Q4 roadmap');
    },
  },
  {
    name: 'a letter is taken to an hour with the mouse, also when one begins straight down',
    run: async (w) => {
      const b = await w.$('.row.letter .sub', 'Hafta sonu').boundingBox();
      const c = await w.$('.cal').boundingBox();
      const { mouse } = w.page;
      await mouse.move(b.x + 40, b.y + 6);
      await mouse.down();
      await mouse.move(b.x + 42, b.y + 90, { steps: 6 });
      await mouse.move(c.x + c.width * 0.6, c.y + c.height * 0.6, { steps: 14 });
      await w.wait(300);
      await mouse.up();
      await w.toast('Comes back');
      await w.rowGone('Hafta sonu');
      await w.sees('.cal .ev.rest', 'Elif');
      await w.undo();
      await w.rowSees('Hafta sonu');
    },
  },
  {
    name: 'one of several that were picked takes the others along, wherever it is pulled',
    run: async (w) => {
      const face = (subject) => w.page.locator('.row.letter', { has: w.page.locator('.sub', { hasText: subject }) }).locator('.face');
      const pull = async (subject, by) => {
        const b = await w.$('.row.letter .sub', subject).boundingBox();
        await w.page.mouse.move(b.x + 40, b.y + b.height / 2);
        await w.page.mouse.down();
        await w.page.mouse.move(b.x + 40 + by, b.y + b.height / 2 + 1, { steps: 12 });
        await w.wait(120);
        await w.page.mouse.up();
      };
      for (const [by, says] of [[-130, '2 archived'], [150, '2 come back later']]) {
        for (const s of ['Q4 roadmap', 'Offsite planning']) await face(s).click();
        await w.sees('.several', '2 selected');
        await pull('Q4 roadmap', by);
        await w.toast(says);
        await w.rowGone('Q4 roadmap');
        await w.rowGone('Offsite planning');
        await w.undo();
        await w.rowSees('Q4 roadmap');
        await w.rowSees('Offsite planning');
      }
    },
  },
  {
    name: 'any other time is given up with its × and with Escape, and the letter stays',
    run: async (w) => {
      await w.open('Interview loop');
      for (const off of [() => w.click('.chooses-says button'), () => w.key('Escape')]) {
        await w.key('h');
        await w.item('Any other time');
        await w.sees('.chooses-says');
        await off();
        await w.gone('.chooses-says');
      }
      w.yes((await w.subjects()).some((s) => s.startsWith('Interview loop')), 'the letter should still be in the inbox');
    },
  },
];
