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
    name: 'who wants it so deletes a letter by pulling it to the left',
    with: { set: { swipeLeft: 'trash' } },
    async run(w) {
      const [first] = await w.subjects();
      await w.swipe(first, -190);
      await w.rowGone(first);
      await w.toast('Deleted');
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
      // Held still before it is let go of, it goes nowhere by itself.
      for (const [from, to] of [[[200, 600], [214, 420]], [[200, 420], [190, 600]]]) {
        await w.down(...from);
        await w.to(...to, 220);
        await w.wait(120);
        await w.up();
        await w.rests();
      }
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
      await w.click('.deck .replies .main');
      await w.sees('.deck .reply.on');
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
      const [back, field] = [await w.box('.knob.left'), await w.box('.knob.quill')];
      w.yes(field.x > back.x + back.width && field.x + field.width < 393, `the field lies from ${field.x} to ${field.x + field.width}, the button ends at ${back.x + back.width}`);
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
    name: 'one leaves the settings by the button where the account stood, by pulling to the right, and by going back',
    async run(w) {
      await w.place('Archive');
      const goes = {
        'the button': () => w.click('.head .way-out'),
        'a pull to the right': () => w.drag([90, 420], [250, 428], 200),
        'going back': () => w.back(),
      };
      for (const [what, does] of Object.entries(goes)) {
        await w.settings();
        await w.sees('.head .title', 'Settings');
        await w.gone('.head .lens');
        if (what === 'the button') await w.look('the settings');
        await does();
        await w.sees('.head .title', 'Archive');
        await w.sees('.head .lens .badge');
        await w.gone('.head .way-out');
        await w.rests();
        w.is(Math.round((await w.box('.head .title')).x), 70, `where the title is after ${what}`);
      }
      // A little is not enough, and a page of the settings leads back to them.
      await w.settings('Reading');
      await w.leaves();
      await w.sees('.head .title', 'Settings');
      await w.drag([90, 420], [140, 424], 260);
      await w.wait(400);
      await w.sees('.head .title', 'Settings');
      await w.back();
      await w.sees('.head .title', 'Archive');
      await w.back();
      await w.sees('.head .title', 'Inbox');
    },
  },
  {
    name: 'the accounts open where their button is, and nothing is out of its place',
    async run(w) {
      const at = async (selector) => { const b = await w.still(selector); return [b.x, b.y, b.width].map(Math.round); };
      const tile = await at('.head .lens .pile, .head .lens .badge');
      const words = (await at('.head .title'))[0];
      await w.click('.head .lens');
      await w.sees('.menu.of-accounts .item.own');
      await w.look('the accounts');
      const own = await at('.menu.of-accounts .item.own :is(.pile, .badge)');
      w.is(own, tile, 'the first account’s picture');
      w.is((await at('.menu.of-accounts .item.own .says-who'))[0], words, 'the first account’s name');
      await w.click('.menu.of-accounts .item.own', 'Personal');
      await w.gone('.menu.of-accounts');
      await w.wait(300);
      w.is(await at('.head .lens .badge'), tile, 'the picture of the one that was chosen');
    },
  },
  {
    name: 'what springs back is only held up by a finger, not left where the finger was',
    async run(w) {
      await w.place('Starred');
      await w.wait(500);
      const was = await lies(w);
      // The list, pulled down and let go of, is touched on its way back where there is nothing to press.
      for (const far of [380, 410]) {
        await w.drag([200, 300], [200, far], 120);
        await w.down(200, 620);
        await w.wait(90);
        await w.up();
        await w.wait(700);
        w.is(await lies(w), was, 'the list');
        await w.gone('.mouth');
      }
      // And a row, which opens: what is above the first one doesn't stay on the letter.
      const [first] = await w.subjects();
      const [x, y] = await w.middle('.row.letter .sub', first);
      await w.drag([200, 300], [200, 390], 120);
      await w.down(x, y + 30);
      await w.wait(40);
      await w.up();
      await w.sees('.page:not(.writer) h1');
      await w.wait(700);
      await w.gone('.mouth');
      await w.leaves();
      w.is(await lies(w), was, 'the list, after the letter');
      // The same with a page.
      await w.settings('Reading');
      const title = (await w.box('.page h1')).y;
      await w.drag([200, 300], [200, 350], 200);
      await w.down(200, 760);
      await w.wait(90);
      await w.up();
      await w.wait(700);
      w.is(Math.round((await w.box('.page h1')).y), Math.round(title), 'the page');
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
  {
    name: 'a tap beside what is open only shuts it, whatever lies there',
    async run(w) {
      const title = () => w.words('.cal .title');
      const beside = async (x, y) => {
        await w.click('.cal .ev', 'Lunch & learn');
        await w.sees('.card .note');
        await w.wait(400);
        await w.drag([x, y], [x, y], 0);
        await w.gone('.card');
        await w.wait(500);
      };
      await w.day();
      const today = await title();
      const next = await w.page.locator('.cal .days b, .cal button.cell').filter({ hasText: '15' }).first().boundingBox();
      await beside(next.x + next.width / 2, next.y + next.height / 2);
      w.is(await title(), today, 'the day after a tap on another one');
      await beside(...(await w.middle('.cal .seek-day')));
      w.is(await w.count('.knob.right .new'), 1, 'what one can do in the calendar, after a tap on the search');
      // Without anything open the same tap goes there.
      await w.drag([next.x + next.width / 2, next.y + next.height / 2], [next.x + next.width / 2, next.y + next.height / 2], 0);
      await w.until(async () => (await title()) !== today, 'the other day did not come');
    },
  },
  {
    name: 'an invitation shows its hours, leads into the day and is answered where it is',
    async run(w) {
      await w.click('.row.letter .sub', 'Invitation: Product sync');
      await w.sees('.page .piece .ev', 'Product sync');
      await w.still('.page .piece');
      await w.click('.page .piece');
      await w.sees('.day-sheet .title', 'Tomorrow');
      await w.sees('.cal .ev.asked b', 'Product sync');
      await w.look('the day below a letter');
      await w.back();
      await w.gone('.knob.mid .seg button', 'Day');
      await w.still('.page .ask');
      await w.click('.page .ask button', 'Accept');
      await w.toast('Daniel');
      await w.sees('.page .ask .seg button[aria-pressed="true"]', 'Accept');
      await w.look('answered');
      await w.undo();
    },
  },
  {
    name: 'two fingers push a letter together until only what is asked stays',
    async run(w) {
      await w.click('.row.letter .sub', 'New onboarding flow');
      await w.sees('.page:not(.writer) .text');
      await w.still('.page:not(.writer) .text');
      const level = () => w.page.evaluate(() => document.querySelector('.page:not(.writer) .inner')?.dataset.level ?? '0');
      const high = () => w.page.evaluate(() => Math.round(document.querySelector('.page:not(.writer) .said .text').getBoundingClientRect().height));
      const was = await high();
      await w.pinch(195, 420, 240, 60, 500);
      await w.until(async () => +(await level()) > 0, 'it is still as long as it was');
      w.yes((await high()) < was, `it takes as much room as before: ${await high()} of ${was}`);
      await w.look('in short');
      await w.pinch(195, 420, 60, 330, 600);
      await w.until(async () => +(await level()) <= 0, 'it stays short');
    },
  },
  {
    name: 'any other time is a roll of days and hours',
    async run(w) {
      await w.click('.row.letter .sub', 'New onboarding flow');
      await w.click('.page .bar .later');
      await w.item('Any other time');
      await w.sees('.when-else .soft.push', 'Back today');
      await w.still('.when-else');
      await w.click('.roll-day[data-day="3"]');
      await w.sees('.when-else .soft.push', 'Back Saturday');
      const before = await w.words('.when-else .soft.push');
      const [x, y] = await w.middle('.when-else .roll');
      await w.drag([x + 60, y + 30], [x - 100, y + 30], 260);
      await w.rests();
      w.yes((await w.words('.when-else .soft.push')) !== before, 'the hours cannot be pulled');
      await w.look('any other time');
      await w.click('.when-else .soft.push');
      await w.toast('Saturday');
      await w.sees('.page:not(.writer) h1', 'Hafta sonu');
      // One is back in it, and not in the one that opened after it.
      await w.undo();
      await w.sees('.page:not(.writer) h1', 'New onboarding flow');
      await w.leaves();
      await w.rowSees('New onboarding flow');
    },
  },
  {
    name: 'something new is put into the calendar, gets what it needs and goes again',
    async run(w) {
      await w.day();
      await w.view(0);
      await w.click('.knob.right .new');
      await w.sees('.card .framed .name');
      await w.type('Dentist');
      await w.key('Enter');
      await w.toast('In your calendar');
      await w.click('.cal .ev b', 'Dentist');
      await w.sees('.card .note .name');
      await w.still('.card .note');
      await w.click('.card .note .extra[data-id="note"]');
      await w.type('Bring the card');
      await w.look('an appointment of one\'s own');
      await w.click('.card .note header .icon[title="Delete"]');
      await w.gone('.cal .ev b', 'Dentist');
      await w.sees('.toast');
    },
  },
  {
    name: 'a finger that stays on an hour makes something new there, and carries what is there',
    async run(w) {
      await w.day();
      await w.view(0);
      const [x, y] = await w.middle('.cal .ev b', 'Lunch & learn');
      await w.hold([x, y - 108]);
      await w.up();
      await w.sees('.card .framed .name');
      await w.type('Call the bank');
      await w.key('Enter');
      await w.sees('.cal .ev b', 'Call the bank');
      await w.wait(400);
      const was = await w.box('.cal .ev', 'Call the bank');
      await w.hold([was.x + was.width / 2, was.y + was.height / 2]);
      await w.to(was.x + was.width / 2, was.y + was.height / 2 - 54, 300);
      await w.up();
      await w.rests();
      const now = await w.box('.cal .ev', 'Call the bank');
      w.yes(now.y < was.y - 30, `it has not gone up: ${was.y} to ${now.y}`);
      await w.toast('Moved');
    },
  },
  {
    name: 'something to do is added with what one says, and ticked off',
    async run(w) {
      await w.place('To do');
      await w.click('.adds-one');
      await w.type('Buy flowers tomorrow at 5pm');
      await w.sees('.add .means', 'Tomorrow');
      await w.look('adding something to do');
      await w.key('Enter');
      await w.toast('Added');
      await w.find('.row.task .who', 'Buy flowers');
      await w.still('.row.task .who', 'Buy flowers');
      const box = await w.box('.row.task .who', 'Buy flowers');
      await w.tap(34, box.y + box.height / 2);
      await w.gone('.row.task .who', 'Buy flowers');
      await w.toast('Done');
      await w.undo();
      await w.find('.row.task .who', 'Buy flowers');
    },
  },
  {
    name: 'somebody is written to from their page, and somebody new is added',
    async run(w) {
      await w.place('People');
      await w.click('.row.person .who', 'Priya');
      await w.sees('.page.somebody h1', 'Priya');
      await w.still('.page.somebody h1');
      await w.click('.page.somebody .two .soft', 'Write');
      await w.sees('.writer .to .chip', 'Priya');
      await w.back();
      await w.gone('.writer .to .chip');
      await w.until(async () => (await w.count('.page.somebody h1')) || (await w.count('.row.person .who')), 'one is nowhere');
    },
  },
  {
    name: 'loading the page again leads back to the letter one was in',
    async run(w) {
      await w.click('.row.letter .sub', 'Q4 roadmap');
      await w.sees('.page:not(.writer) h1', 'Q4 roadmap');
      await w.wait(600);
      await w.page.reload();
      await w.sees('.page:not(.writer) h1', 'Q4 roadmap');
      await w.sees('.page:not(.writer) .said');
      await w.leaves();
      await w.sees('.row.letter .sub', 'Q4 roadmap');
    },
  },
  {
    name: 'an address leads to a letter, and is clean afterwards',
    with: { at: '?open=thread&id=6', ready: '.page:not(.writer) h1' },
    async run(w) {
      await w.sees('.page:not(.writer) h1', 'Interview loop');
      w.is(new URL(w.page.url()).search, '', 'the address');
      await w.leaves();
      await w.sees('.row.letter .sub', 'Interview loop');
    },
  },
  {
    name: 'held sideways everything is still there',
    with: { size: [844, 390] },
    async run(w) {
      await w.look('the list, sideways');
      await w.click('.row.letter .sub');
      await w.sees('.page:not(.writer) .said');
      await w.look('a letter, sideways');
      await w.click('.deck .replies .main');
      await w.sees('.deck .reply.on');
      await w.type('Hello');
      await w.look('an answer, sideways');
      await w.back();
      await w.sees('.row.letter .sub');
      await w.day();
      await w.look('the day, sideways');
      await w.view(2);
      await w.look('a week, sideways');
      await w.view(3);
      await w.look('a month, sideways');
      await w.mail();
      await w.click('.knob.right .write');
      await w.sees('.writer .to input');
      await w.look('a new letter, sideways');
    },
  },
  {
    name: 'turned while one reads, the letter stays',
    async run(w) {
      await w.click('.row.letter .sub', 'New onboarding flow');
      await w.sees('.page:not(.writer) h1', 'New onboarding flow');
      await w.wait(500);
      await w.page.setViewportSize({ width: 844, height: 390 });
      await w.wait(700);
      await w.sees('.page:not(.writer) h1', 'New onboarding flow');
      await w.look('turned');
      await w.page.setViewportSize({ width: 390, height: 844 });
      await w.wait(700);
      await w.sees('.page:not(.writer) h1', 'New onboarding flow');
      await w.leaves();
      await w.look('turned back');
    },
  },
  {
    name: 'where the keyboard takes half of the screen one still sees what one writes, and Send',
    async run(w) {
      await w.write('Maya', 'Lunch', 'See you at one');
      await w.page.setViewportSize({ width: 390, height: 500 });
      await w.wait(700);
      const inside = async (selector) => { const b = await w.box(selector); w.yes(b.y >= 0 && b.y + b.height <= 500, `${selector} is at ${b.y}, ${b.height} high`); };
      await inside('.writer .own-words');
      await inside('.knob.right .send');
      await w.look('writing with the keyboard open');
    },
  },
  {
    name: 'whoever wants less motion gets everything at once',
    with: { calm: true },
    async run(w) {
      await w.click('.row.letter .sub', 'New onboarding flow');
      await w.sees('.page:not(.writer) h1', 'New onboarding flow');
      await w.leaves();
      await w.swipe('Q4 roadmap', -190);
      await w.rowGone('Q4 roadmap');
      await w.undo();
      await w.rowSees('Q4 roadmap');
      await w.day();
      await w.view(3);
      await w.view(0);
      await w.mail();
      await w.write('Maya', 'Lunch', 'See you at one');
      await w.click('.knob.right .send');
      await w.toast('');
      await w.gone('.writer .about');
    },
  },
  {
    name: 'what fingers can do lies on top once, and goes to the left',
    with: { local: { 'envelope.look.ways': '' } },
    async run(w) {
      await w.sees('.row.outside .who', 'Getting around');
      await w.click('.row.outside .who', 'Getting around');
      await w.sees('.page.outside .ways');
      await w.look('getting around');
      await w.leaves();
      await w.gone('.row.outside .who', 'Getting around');
      await w.page.reload();
      await w.sees('.row.letter .sub');
      await w.wait(500);
      w.is(await w.count('.row.outside .who'), 0, 'it is there again');
      await w.settings('Getting around');
      await w.sees('.page.sets .ways');
    },
  },
  {
    name: 'the first start asks for an address, knows who it is with, and opens',
    with: { ready: '.first input', session: { 'envelope.demo.single': '99', 'envelope.look.opened': '' } },
    async run(w) {
      const add = '.first';
      await w.look('the first start');
      await w.click(`${add} input[type="email"]`);
      await w.type('someone@icloud.com');
      await w.key('Enter');
      await w.sees(`${add} .adding-says`, 'app-specific password');
      await w.look('a password');
      await w.click(`${add} .icon[aria-label="Clear"]`);
      await w.click(`${add} button`, 'Google');
      await w.sees(`${add} button`, 'Sign in with Google');
      await w.click(`${add} button`, 'Use an app password');
      await w.sees(`${add} input[type="password"]`);
      await w.click(`${add} .icon[aria-label="Clear"]`);
      await w.click(`${add} input[type="email"]`);
      await w.type('me@example.org');
      await w.key('Enter');
      await w.click(`${add} button`, 'Server settings');
      await w.sees(`${add} input[aria-label="Incoming (IMAP)"]`);
      await w.look('the servers');
      await w.click(`${add} button`, 'Not now');
      await w.gone(add);
      await w.sees('.empty b', 'Add an account');
      await w.look('nothing here yet');
      // And from there it can be asked for again.
      await w.click('.empty button', 'Add account');
      await w.sees(`${add} input[type="email"]`);
    },
  },
  {
    name: 'one more account is added from where the accounts are',
    async run(w) {
      await w.click('.head .lens');
      await w.item('Add account');
      await w.sees('.joins input[type="email"]');
      await w.look('one more account');
      await w.click('.joins input[type="email"]');
      await w.type('someone@ik.me');
      await w.key('Enter');
      await w.sees('.joins .adding-part', 'Calendar and contacts');
      await w.look('a mailbox and its calendar');
      // One step back is the page's list, the next one where one was.
      await w.leaves();
      await w.sees('.row.set .who', 'Accounts');
      await w.back();
      await w.sees('.row.letter .sub');
      await w.click('.head .lens');
      await w.click('.card .item', 'alex.morgan@icloud.com');
      await w.rowSees('Hafta sonu');
      await w.rowGone('New onboarding flow');
    },
  },
  {
    name: 'from the menu of a letter one answers it at once',
    async run(w) {
      const [, , third] = await w.subjects();
      await w.hold('.row.letter .sub', third);
      await w.sees('.card .item', 'Reply');
      await w.up();
      await w.click('.card .item', 'Reply');
      await w.sees('.page:not(.writer) h1', third);
      await w.until(() => w.page.evaluate(() => !!document.activeElement?.closest('.reply')), 'the line one answers in should have the keyboard');
      await w.type('See you there');
      await w.sees('.deck .reply .words', 'See you there');
      await w.look('an answer from the menu');
    },
  },
];
