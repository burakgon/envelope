// What a finger does on a phone: through the mail, into a letter and out of it, and up into the day.

/** Where the first rows lie, to see whether one comes back to the same place. */
const lies = (w) => w.page.evaluate(() => [...document.querySelectorAll('.row.letter')].filter((r) => r.querySelector('.sub')).map((r) => `${r.querySelector('.sub').textContent} ${Math.round(r.querySelector('.sub').getBoundingClientRect().y)}`).filter((x) => { const y = Number(x.split(' ').pop()); return y > 100 && y < 700; }).sort());

export default [
  {
    name: 'a tap opens a letter, and one comes back to the list where one was',
    async run(w) {
      await w.drag([200, 640], [200, 330], 260);
      await w.rests();
      const was = await lies(w);
      const [first] = (await w.subjects()).slice(2);
      await w.click('.row.letter .sub', first);
      await w.sees('.page:not(.writer) h1', first);
      await w.still('.page:not(.writer) h1');
      await w.look('a letter');
      await w.back();
      await w.gone('.page:not(.writer) h1');
      await w.rests();
      w.is(await lies(w), was, 'the list');
      await w.click('.row.letter .sub', first);
      await w.sees('.page:not(.writer) h1', first);
      await w.leaves();
      w.is(await lies(w), was, 'the list, after the arrow');
    },
  },
  {
    name: 'pulled to the left a letter is archived, and Undo brings it back',
    async run(w) {
      const [first] = await w.subjects();
      await w.swipe(first, -190);
      await w.rowGone(first);
      await w.toast('Archived');
      await w.undo();
      await w.rowSees(first);
    },
  },
  {
    name: 'pulled to the right it comes back later, and how far says when',
    async run(w) {
      const [first] = await w.subjects();
      const [, y] = await w.middle('.row.letter .sub', first);
      await w.down(110, y);
      await w.to(200, y, 200);
      await w.sees('.tape');
      const near = await w.words('.said-when b');
      await w.to(330, y, 200);
      await w.wait(250);
      const far = await w.words('.said-when b');
      w.yes(near && far && near !== far, `the same time wherever one pulls it to: ${near}, ${far}`);
      await w.look('how late');
      await w.up();
      await w.rowGone(first);
      await w.sees('.toast');
      await w.undo();
      await w.rowSees(first);
    },
  },
  {
    name: 'a short pull does nothing, and neither does going through the list',
    async run(w) {
      const was = await w.subjects();
      await w.swipe(was[0], -40);
      await w.swipe(was[1], 34);
      await w.drag([200, 600], [214, 420], 200);
      await w.rests();
      await w.drag([200, 420], [190, 640], 200);
      await w.rests();
      w.is((await w.subjects()).slice(0, 5), was.slice(0, 5), 'the list');
      w.is(await w.page.locator('.toast').filter({ visible: true }).count(), 0, 'what was said');
    },
  },
  {
    name: 'in the archive it goes back to the inbox',
    async run(w) {
      await w.place('Archive');
      await w.sees('.head .title', 'Archive');
      // Many letters in there have the same subject.
      const [first] = await w.subjects();
      const row = `.row.letter[data-key="${await w.page.locator('.row.letter', { hasText: first }).first().getAttribute('data-key')}"] .sub`;
      await w.swipe(first, -190);
      await w.toast('Back in the inbox');
      await w.gone(row);
      await w.back();
      await w.sees('.head .title', 'Inbox');
      await w.find(row, first);
    },
  },
  {
    name: 'a finger that stays gets the menu, slides on to what it wants and lets go there',
    async run(w) {
      const [, first] = await w.subjects();
      await w.hold('.row.letter .sub', first);
      await w.sees('.card .item', 'Forward');
      await w.look('the menu');
      const b = await w.still('.card .item', 'Star');
      await w.to(b.x + b.width / 2, b.y + b.height / 2, 240);
      await w.wait(80);
      await w.up();
      await w.gone('.card .item');
      await w.place('Starred');
      await w.rowSees(first);
    },
  },
  {
    name: 'faces take several letters, and what one does happens to all of them',
    async run(w) {
      const [one, two, three] = await w.subjects();
      const face = async (s) => {
        const [, y] = await w.middle('.row.letter .sub', s);
        await w.tap(34, y - 8);
      };
      await face(one);
      await w.sees('.several-acts b', '1');
      await face(three);
      await w.sees('.several-acts b', '2');
      await w.look('two of them');
      await w.back();
      await w.gone('.several-acts b');
      await w.sees('.head .title', 'Inbox');
      await face(one);
      await w.click('.takes-all');
      await w.until(async () => Number(await w.words('.several-acts b')) > 10, 'not all of them are taken');
      await w.click('.takes-all');
      await face(one);
      await face(two);
      await w.click('.to-archive');
      await w.rowGone(one);
      await w.rowGone(two);
      await w.undo();
      await w.rowSees(one);
      await w.rowSees(two);
    },
  },
  {
    name: 'the list pulled down opens the envelope and looks for mail',
    async run(w) {
      const { page } = w;
      await page.evaluate(() => (window.asked = 0));
      await w.down(210, 260);
      await w.to(200, 470, 300);
      await w.sees('.mouth');
      await w.look('the open envelope');
      await w.up();
      await w.gone('.mouth');
      await w.rests();
      const [first] = await w.subjects();
      await w.rowSees(first);
    },
  },
  {
    name: 'a letter pulled down goes back into its row, and to the right as well',
    async run(w) {
      const [first, second] = await w.subjects();
      for (const [subject, from, to] of [[first, [200, 260], [205, 520]], [second, [60, 400], [320, 410]]]) {
        await w.click('.row.letter .sub', subject);
        await w.sees('.page:not(.writer) h1', subject);
        await w.still('.page:not(.writer) h1');
        await w.drag(from, to, 260);
        await w.gone('.page:not(.writer) h1');
        await w.rests();
        await w.rowSees(subject);
      }
    },
  },
  {
    name: 'pulled on beyond its end the next letter opens',
    async run(w) {
      const [first, second] = await w.subjects();
      await w.click('.row.letter .sub', first);
      await w.sees('.page:not(.writer) h1', first);
      await w.still('.page:not(.writer) h1');
      // Down to its end first: only from there it goes on.
      for (let i = 0; i < 8; i++) {
        const more = await w.page.evaluate(() => { const b = document.querySelector('.page:not(.writer) .body'); return b.scrollHeight - b.clientHeight - b.scrollTop; });
        if (more < 4) break;
        await w.drag([200, 620], [200, 260], 200);
        await w.wait(500);
      }
      await w.drag([200, 640], [200, 250], 420);
      await w.sees('.page:not(.writer) h1', second);
      await w.leaves();
    },
  },
  {
    name: 'an answer is written, kept and found again',
    async run(w) {
      const [first] = await w.subjects();
      await w.click('.row.letter .sub', first);
      await w.sees('.page:not(.writer) h1', first);
      await w.still('.page:not(.writer) h1');
      await w.click('.deck .reply .words, .deck .reply');
      await w.wait(350);
      await w.type('Thursday works for me.');
      await w.look('an answer');
      await w.back();
      await w.gone('.page:not(.writer) h1');
      await w.rests();
      await w.click('.row.letter .sub', first);
      await w.sees('.deck .reply', 'Thursday works for me.');
      await w.click('.deck .reply .words, .deck .reply');
      await w.click('.reply .send');
      await w.sees('.toast');
      await w.undo();
      await w.sees('.deck .reply', 'Thursday works for me.');
    },
  },
  {
    name: 'a letter is written, sent and called back',
    async run(w) {
      await w.click('.knob.right .write');
      await w.sees('.writer .about');
      await w.wait(300);
      await w.type('maya');
      await w.click('.guess button');
      await w.sees('.writer .to .chip', 'Maya');
      await w.click('.writer .about');
      await w.type('Lunch');
      await w.click('.writer .words');
      await w.type('Shall we have lunch tomorrow?');
      await w.look('writing');
      await w.click('.knob.right .send');
      await w.gone('.writer .about');
      await w.sees('.toast');
      await w.undo();
      await w.sees('.writer .about', 'Lunch');
      await w.sees('.writer .words', 'Shall we have lunch tomorrow?');
      await w.back();
      await w.gone('.writer .about');
      await w.sees('.head .title', 'Inbox');
    },
  },
  {
    name: 'one searches, opens what was found and comes back to it',
    async run(w) {
      await w.click('.head .seek');
      await w.sees('.finder input');
      await w.wait(350);
      await w.look('nothing asked yet');
      await w.type('roadmap');
      await w.sees('.row.letter .sub', 'roadmap');
      await w.wait(300);
      await w.look('what was found');
      const [found] = await w.subjects();
      await w.click('.row.letter .sub', found);
      await w.sees('.page:not(.writer) h1', found);
      await w.back();
      await w.gone('.page:not(.writer) h1');
      await w.sees('.row.letter .sub', found);
      w.is(await w.page.locator('.finder input').inputValue(), 'roadmap', 'what was asked for');
      await w.back();
      await w.sees('.head .title', 'Inbox');
    },
  },
  {
    name: 'every place is in the left drop, and so are the accounts',
    async run(w) {
      await w.click('.knob.left .places');
      await w.sees('.places-menu .item', 'Archive');
      await w.look('the places');
      await w.click('.places-menu .item', 'Sent');
      await w.sees('.head .title', 'Sent');
      await w.back();
      await w.sees('.head .title', 'Inbox');
      await w.click('.knob.left .places');
      await w.click('.whose-one', 'Work');
      await w.gone('.places-menu');
      await w.rests();
      await w.sees('.head .title', 'Inbox');
      // Slid onto a place without letting go before.
      await w.hold('.knob.left .places', undefined, 420);
      const b = await w.still('.places-menu .item', 'To do');
      await w.to(b.x + 60, b.y + b.height / 2, 260);
      await w.wait(60);
      await w.up();
      await w.sees('.head .title', 'To do');
      await w.look('to do');
    },
  },
  {
    name: 'the day comes up out of its drop, half of it or all',
    async run(w) {
      const strip = await w.still('.next-up');
      const from = [strip.x + strip.width / 2, strip.y + strip.height / 2];
      await w.down(...from);
      await w.to(from[0], from[1] - 300, 260);
      await w.wait(120);
      await w.up();
      await w.sees('.cal .ev');
      const half = await w.still('.day-sheet');
      w.yes(half.y > 250 && half.y < 520, `half of the screen: ${half.y}`);
      await w.sees('.row.letter .sub');
      await w.look('half the day');
      await w.drag([200, half.y + 12], [200, 60], 300);
      await w.sees('.knob.mid .seg button');
      const all = await w.still('.day-sheet');
      w.yes(all.y < 2, `all of it: ${all.y}`);
      await w.look('the whole day');
      await w.back();
      await w.sees('.next-up');
      await w.sees('.head .title', 'Inbox');
    },
  },
  {
    name: 'a letter is taken out of the list and put into an hour',
    async run(w) {
      const strip = await w.still('.next-up');
      await w.down(strip.x + 100, strip.y + 27);
      await w.to(strip.x + 100, strip.y - 270, 260);
      await w.wait(120);
      await w.up();
      await w.still('.day-sheet');
      const [first] = await w.subjects();
      await w.hold('.row.letter .sub', first);
      await w.sees('.lifted');
      await w.to(230, 560, 300);
      await w.to(230, 640, 200);
      await w.sees('.lifted.lands');
      await w.wait(150);
      await w.look('in the hand');
      const says = await w.words('.lifted small');
      await w.up();
      await w.rowGone(first);
      await w.sees('.toast');
      w.yes(/\d/.test(says), `it doesn't say when: ${says}`);
      await w.undo();
      await w.rowSees(first);
    },
  },
  {
    name: 'two fingers go from a day to the month and back',
    async run(w) {
      await w.day();
      const on = () => w.page.evaluate(() => [...document.querySelectorAll('.knob.mid .seg button')].findIndex((b) => b.classList.contains('on') || b.getAttribute('aria-pressed') === 'true' || b.getAttribute('aria-checked') === 'true'));
      const views = [await on()];
      for (let i = 0; i < 3; i++) {
        await w.pinch(200, 480, 300, 170, 420);
        await w.wait(700);
        views.push(await on());
      }
      w.is(views, [0, 1, 2, 3], 'the views');
      await w.look('the month');
      await w.pinch(200, 480, 90, 330, 420);
      await w.wait(700);
      w.yes((await on()) < 3, 'it stays the month');
    },
  },
  {
    name: 'every view of the calendar',
    async run(w) {
      await w.day();
      for (const [i, name] of ['a day', 'three days', 'a week', 'a month'].entries()) {
        await w.view(i);
        await w.look(name);
      }
      await w.click('.as-list');
      await w.sees('.cal .list-day b');
      await w.wait(500);
      await w.look('the list');
      await w.back();
      await w.sees('.next-up');
    },
  },
];
