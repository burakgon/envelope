// What there is to do.
const task = (w, title) => w.$('.row.task .who', title);
const add = async (w, words) => {
  await w.$('.row.add input, .list input').first().click();
  await w.type(words);
  await w.key('Enter');
};
export default [
  {
    name: 'g k goes there, one types and it is on the list, with its day and hour',
    run: async (w) => {
      await w.key('g', 'k');
      await w.sees('.head .title', 'To do');
      await add(w, 'Call the bank tomorrow at 4 PM');
      await w.sees('.row.task .who', 'Call the bank');
      await w.sees('.row.task .at', '4:00 PM');
    },
  },
  {
    name: 'several are typed one after the other',
    run: async (w) => {
      await w.place('todo');
      for (const x of ['Milk', 'Bread', 'Eggs']) await add(w, x);
      for (const x of ['Milk', 'Bread', 'Eggs']) await (await w.find('.row.task .who', x)).waitFor();
    },
  },
  {
    name: 'one is ticked, and Undo brings it back',
    run: async (w) => {
      await w.place('todo');
      const row = w.page.locator('.row.task', { hasText: 'Pick up the dry cleaning' });
      await row.locator('.tick').click();
      await w.gone('.row.task .who', 'Pick up the dry cleaning');
      await w.undo();
      await w.sees('.row.task .who', 'Pick up the dry cleaning');
    },
  },
  {
    name: 'what is there again and again goes on to its next day, and Undo brings it back to today',
    run: async (w) => {
      await w.place('todo');
      const due = () => w.words('.way[data-way="todo"]');
      const before = await due();
      await w.page.locator('.row.task', { hasText: 'Water the plants' }).locator('.tick').click();
      await w.toast('Done, again Saturday');
      await w.until(async () => (await due()) !== before, 'it still counts for today');
      await w.sees('.row.task .who', 'Water the plants');
      await w.undo();
      await w.until(async () => (await due()) === before, 'it is not back');
    },
  },
  {
    name: 't makes a task of a letter, and the letter is found from there',
    run: async (w) => {
      await w.open('Hafta sonu planı?');
      await w.key('t');
      await w.toast('');
      await w.key('Escape');
      await w.place('todo');
      await (await w.find('.row.task .who', 'Hafta sonu')).click();
      await w.sees('.page.job');
      await w.click('.page.job button', 'Elif');
      await w.sees('.page:not(.writer) .said', 'Selam');
    },
  },
  {
    name: 'a page of its own changes its words, its day, its steps and its notes',
    run: async (w) => {
      await w.place('todo');
      await task(w, 'Water the plants').click();
      await w.sees('.page.job .name', 'Water the plants');
      await w.click('.page.job .name');
      await w.key('Control+a');
      await w.type('Water all the plants');
      await w.key('Enter');
      await w.sees('.row.task .who', 'Water all the plants');
      await w.click('.page.job .steps input');
      await w.type('Kitchen');
      await w.key('Enter');
      await w.type('Balcony');
      await w.key('Enter');
      await w.sees('.page.job .steps', 'Balcony');
      await w.click('.page.job .steps .tick');
      await w.click('.page.job .whens .seg button', 'Next week');
      await w.until(async () => !(await w.words('.page.job .whens')).startsWith('Today'), 'its day is the same');
      await w.click('.page.job .says');
      await w.type('Not too much');
      await w.key('Escape', 'Escape');
      await w.key('g', 'i');
      await w.place('todo');
      await (await w.find('.row.task .who', 'Water all the plants')).click();
      await w.sees('.page.job .says', 'Not too much');
      await w.sees('.page.job .steps', 'Balcony');
    },
  },
  {
    name: 'a deleted task comes back with its steps',
    run: async (w) => {
      await w.place('todo');
      await task(w, 'Water the plants').click();
      await w.sees('.page.job');
      await w.click('.page.job .steps input');
      await w.type('Kitchen');
      await w.key('Enter');
      await w.key('Escape');
      await w.click('.page.job .icon[title^="Delete task"]');
      await w.gone('.row.task .who', 'Water the plants');
      await w.undo();
      await task(w, 'Water the plants').click();
      await w.sees('.page.job .steps', 'Kitchen');
    },
  },
  {
    name: 'j and k go through them, Space ticks, # throws away',
    run: async (w) => {
      await w.place('todo');
      await w.key('j', 'j');
      await w.sees('.row.task.cur .who');
      const title = await w.words('.row.task.cur .who');
      await w.key('#');
      await w.gone('.row.task .who', title);
      await w.key('z');
      await w.sees('.row.task .who', title);
    },
  },
  {
    name: 'one is dragged to an hour of the calendar beside it',
    run: async (w) => {
      await w.place('todo');
      await w.wait(400);
      const a = await task(w, 'Water the plants').boundingBox();
      const c = await w.$('.cal').boundingBox();
      await w.page.mouse.move(a.x + 20, a.y + 8);
      await w.page.mouse.down();
      await w.page.mouse.move(a.x + 60, a.y + 20, { steps: 4 });
      await w.page.mouse.move(c.x + c.width / 2, c.y + 520, { steps: 10 });
      await w.wait(200);
      await w.page.mouse.up();
      await w.until(async () => /\d:\d\d/.test(await w.page.locator('.row.task', { hasText: 'Water the plants' }).locator('.at').innerText()), 'it has no time');
    },
  },
  {
    name: 'what is done lies below all of them, and of one list it is cleared',
    run: async (w) => {
      await w.place('todo');
      await w.click('.head .sieve');
      await w.item('Show completed tasks');
      await w.item('Reminders');
      await w.key('Escape');
      await w.find('.list .label', 'completed');
      await w.sees('.row.task .who', 'Pay the October credit card bill');
      await w.click('.list .label button', 'Clear completed');
      await w.sees('.question', 'completed task');
      await w.click('.question button', 'Delete');
      await w.gone('.list .label', 'completed');
      await w.gone('.row.task .who', 'Pay the October');
      await w.sees('.row.task .who', 'Pick up the frame');
    },
  },
  {
    name: 'at midnight tomorrow becomes today',
    with: { clock: '2026-10-14T23:59:56+03:00' },
    run: async (w) => {
      await w.place('todo');
      const day = () => w.page.evaluate(() => {
        // The heading the task stands below.
        const all = [...document.querySelectorAll('.list .row, .list .label')].map((r) => ({ y: new DOMMatrix(getComputedStyle(r).transform).m42, el: r })).sort((a, b) => a.y - b.y);
        let head = '';
        for (const { el } of all) {
          if (el.classList.contains('label')) head = el.innerText.trim();
          else if (el.innerText.includes('Prepare for the Q4 roadmap review')) return head;
        }
      });
      await w.until(async () => (await day()) === 'Today', async () => `it is below ${await day()}`);
      await w.sees('.cal .title', 'Today');
      await w.sees('.cal .date', 'Oct 15');
      await w.sees('.cal .cell.today', '15');
    },
  },
  {
    name: 'nothing left to do has a picture of its own, and there one can switch off the Moon',
    run: async (w) => {
      await w.place('todo');
      await w.click('.head .sieve');
      await w.click('.card button[title="New list"]');
      await w.wait(300);
      await w.type('Garden');
      await w.key('Enter', 'Escape');
      await w.sees('.empty b', 'Nothing left to do');
      await w.sees('.empty .alive[aria-label="Last one out."]');
      w.is(Math.round((await w.box('.empty .alive')).width), 560, 'the width of the picture');
      // In a low window it makes room for the line above it.
      await w.page.setViewportSize({ width: 780, height: 520 });
      let [line, art] = [];
      await w.until(async () => {
        [line, art] = [await w.box('.list .add'), await w.box('.empty .alive')];
        // Above the Moon there is a little of the dark.
        return art.width < 500 && art.y + art.height * 0.07 >= line.y + line.height * 0.75;
      }, () => `the picture reaches into the line where one adds something: ${JSON.stringify([line, art])}`);
      await w.page.setViewportSize({ width: 1440, height: 900 });
      await w.wait(300);
      // Without a graphics card it holds still, and then there is nothing to press either.
      if (await w.page.evaluate(() => !!document.querySelector('.empty .alive.still'))) return w.is(await w.count('.empty .lit'), 0, 'places to press on a still picture');
      const lit = async (much) => {
        let is = 0;
        await w.until(async () => {
          const png = (await w.$('.empty .alive').screenshot()).toString('base64');
          is = await w.page.evaluate(async (s) => {
            const img = Object.assign(new Image(), { src: `data:image/png;base64,${s}` });
            await img.decode();
            const on = Object.assign(document.createElement('canvas'), { width: 1, height: 1 }).getContext('2d');
            // The middle of the Moon.
            on.drawImage(img, img.width * 0.42, img.height * 0.2, img.width * 0.15, img.height * 0.3, 0, 0, 1, 1);
            return on.getImageData(0, 0, 1, 1).data[0];
          }, png);
          return much ? is > 120 : is < 50;
        }, () => `the Moon is ${is} bright`);
      };
      await lit(true);
      const { x, y, width, height } = await w.box('.empty .lit i');
      const at = [x + width / 2, y + height * 0.8];
      // Whoever goes elsewhere before letting go has not pulled.
      await w.page.mouse.move(...at);
      await w.page.mouse.down();
      await w.page.mouse.move(x + width / 2, y + height + 60);
      await w.page.mouse.up();
      await w.wait(300);
      await lit(true);
      await w.page.mouse.click(...at);
      await lit(false);
      await w.page.mouse.click(...at);
      await lit(true);
    },
  },
  {
    name: 'a list is made, gets another name and is deleted',
    run: async (w) => {
      await w.place('todo');
      await w.click('.head .sieve');
      await w.click('.card button[title="New list"]');
      await w.wait(300);
      await w.type('Garden');
      await w.key('Enter');
      await w.sees('.head .sieved-one', 'Garden');
      await w.key('Escape');
      const about = async (name) => {
        await w.click('.head .sieve');
        await w.sees('.card .item', name);
        await w.$('.card .item', name).click({ button: 'right' });
      };
      await about('Garden');
      await w.item('Rename list');
      await w.sees('.question input');
      await w.key('Control+a');
      await w.type('Balcony');
      await w.key('Enter');
      await w.sees('.head .sieved-one', 'Balcony');
      await about('Balcony');
      await w.item('Delete list');
      await w.click('.question button', 'Delete list');
      await w.gone('.head .sieved-one');
      await w.click('.head .sieve');
      await w.sees('.card .item', 'Tasks');
      w.is(await w.page.locator('.card .item', { hasText: 'Balcony' }).count(), 0, 'lists that should be gone');
    },
  },
];
