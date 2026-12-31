// The calendar: beside the mail and as wide as the window.
const ev = (w, name) => w.$('.cal .ev', name);
const box = async (w, name) => {
  await w.wait(200);
  return w.still('.cal .ev', name);
};
/** Drags with the mouse, as a hand does it: not all at once. */
const drag = async (w, from, to, hold) => {
  await w.page.mouse.move(...from);
  await w.page.mouse.down();
  await w.page.mouse.move(from[0] + (to[0] - from[0]) * 0.3, from[1] + (to[1] - from[1]) * 0.3, { steps: 4 });
  await w.page.mouse.move(...to, { steps: 8 });
  await w.wait(hold ?? 120);
  await w.page.mouse.up();
  await w.wait(300);
};
/** The calendar’s own words for when something is, from its card. */
const when = async (w, name) => {
  await ev(w, name).click();
  await w.sees('.card .note');
  const all = await w.page.locator('.card .note .hour-of').allInnerTexts();
  const day = await w.words('.card .note .on-day');
  await w.key('Escape');
  await w.gone('.card .note');
  return [day.split('\n')[0], ...all].join(' | ');
};
export default [
  {
    name: '0 goes to the calendar and back, d x w m a are its views, t is today',
    run: async (w) => {
      await w.key('0');
      await w.sees('.cal.wide .seg button.on', 'Week');
      for (const [k, name] of [['m', 'Month'], ['a', 'List'], ['x', '3 days'], ['w', 'Week']]) await w.key(k), await w.sees('.cal.wide .seg button.on', name);
      // A single day has the week above it, and one goes on from day to day.
      await w.key('d');
      await w.sees('.cal.own .seg button.on', 'Day');
      await w.sees('.cal header .title', 'Today');
      await w.click('.cal .next');
      await w.sees('.cal header .title', 'Tomorrow');
      await w.click('.cal .home.on', 'Today');
      await w.sees('.cal header .title', 'Today');
      await w.key('w');
      const month = await w.words('.cal header .title');
      for (let i = 0; i < 3; i++) await w.click('.cal .next');
      await w.sees('.cal header .title', 'November');
      await w.key('t');
      await w.sees('.cal header .title', month);
      await w.key('0');
      await w.gone('.cal.wide .seg');
    },
  },
  {
    name: 'an event gets its name with C and Enter, and is gone again with z',
    run: async (w) => {
      await w.calendar();
      await w.key('c');
      await w.sees('.card .framed .name');
      await w.type('Dentist');
      await w.key('Enter');
      await w.toast('In your calendar');
      await w.sees('.ev', 'Dentist');
      await w.key('z');
      await w.gone('.ev', 'Dentist');
    },
  },
  {
    name: 'something new opens its card at once, with all there is to say about it and a button that adds it',
    run: async (w) => {
      await w.calendar();
      await w.click('.cal .write.new');
      await w.sees('.card .framed .name');
      // It lies in the calendar already, and says there what one types.
      await w.sees('.cal .ev', 'New event');
      await w.type('Haircut');
      await w.sees('.cal .ev b', 'Haircut');
      await w.click('.card .extra[data-id="place"]');
      await w.type('Rosenthaler Str. 12');
      await w.click('.card .framed .push', 'Add to the calendar');
      await w.gone('.card');
      await w.toast('In your calendar');
      await w.click('.cal .ev b', 'Haircut');
      await w.sees('.card .note .at', 'Rosenthaler Str. 12');
      w.is(await w.count('.card .framed'), 0, 'buttons to add what is there already');
    },
  },
  {
    name: 'something new is let go of: without a word it was never there, with words one can still have it back',
    run: async (w) => {
      await w.calendar();
      const were = await w.count('.cal .ev');
      for (const how of ['button', 'Escape', 'beside']) {
        await w.click('.cal .write.new');
        await w.sees('.card .framed .name');
        await w.still('.card .framed');
        if (how === 'button') await w.click('.card .framed .two button', 'Discard');
        else if (how === 'Escape') await w.key('Escape');
        else await w.page.mouse.click(700, 20);
        await w.gone('.card');
        await w.until(async () => (await w.count('.cal .ev')) === were, `it is still there after ${how}`);
      }
      w.is(await w.page.locator('.toast.on').count(), 0, 'words about nothing');
      await w.click('.cal .write.new');
      await w.sees('.card .framed .name');
      await w.type('Never mind');
      await w.key('Escape');
      await w.gone('.cal .ev', 'Never mind');
      await w.toast('Deleted');
      await w.key('z');
      await w.sees('.cal .ev b', 'Never mind');
    },
  },
  {
    name: 'whoever is in the name of something new is asked with one press, in its card or right after',
    run: async (w) => {
      await w.calendar();
      await w.click('.cal .write.new');
      await w.sees('.card .framed .name');
      await w.sees('.card .extra[data-id="invite"]', 'Invite');
      await w.type('Coffee with Priya');
      await w.click('.card .extra[data-id="invite"]', 'Invite Priya');
      await w.sees('.card .guest', 'Priya Raman');
      await w.click('.card .framed .push');
      await w.toast('Priya will be invited');
      await w.key('z');
      await w.gone('.cal .ev b', 'Coffee with Priya');
      await w.key('c');
      await w.sees('.card .framed .name');
      await w.type('Walk with Priya');
      await w.key('Enter');
      await w.click('.toast button', 'Invite Priya');
      await w.toast('Priya will be invited');
    },
  },
  {
    name: 'an event is drawn, moved, made longer, and each of it is undone',
    run: async (w) => {
      await w.calendar();
      const f = await w.$('.cal').boundingBox();
      const x = f.x + 60 + ((f.width - 60) / 7) * 1.5;
      await drag(w, [x, 520], [x, 590]);
      await w.sees('.card .framed .name');
      await w.type('Draw');
      await w.key('Enter');
      const a = await box(w, 'Draw');
      await drag(w, [a.x + a.width / 2, a.y + 8], [a.x + a.width / 2 + (f.width - 60) / 7, a.y + 60]);
      await w.until(async () => (await box(w, 'Draw')).x > a.x + 40, 'it has not moved to the next day');
      const b = await box(w, 'Draw');
      await drag(w, [b.x + b.width / 2, b.y + b.height - 3], [b.x + b.width / 2, b.y + b.height + 60]);
      await w.until(async () => (await box(w, 'Draw')).height > b.height + 30, 'it is not longer');
      await w.key('z');
      await w.until(async () => Math.abs((await box(w, 'Draw')).height - b.height) < 3, 'it is still longer');
    },
  },
  {
    name: 'its card changes what it is, where, and when',
    run: async (w) => {
      await w.calendar();
      await ev(w, 'Lunch & learn').click();
      await w.sees('.card .note');
      await w.click('.card .note .at', 'Kitchen');
      await w.key('Control+a');
      await w.type('Roof');
      await w.key('Enter');
      await w.click('.card .note .hour-of');
      await w.key('Control+a');
      await w.type('1:30 PM');
      await w.key('Enter');
      await w.sees('.card .note .hour-of', '2:30');
      await w.key('Escape', 'Escape');
      await w.gone('.card .note');
      w.yes((await when(w, 'Lunch & learn')).includes('1:30 PM | 2:30 PM'), await when(w, 'Lunch & learn'));
      await w.sees('.ev', 'Roof');
    },
  },
  {
    name: 'it repeats after a rule in words, and only this one or all of them change',
    run: async (w) => {
      await w.calendar();
      await ev(w, 'Lunch & learn').click();
      await w.click('.card .note .extra[data-id="every"]');
      await w.click('.card .extra-pick', 'Every day');
      await w.key('Escape');
      await w.gone('.card .note');
      await w.until(async () => (await w.count('.cal .ev', 'Lunch & learn')) > 2, 'it does not repeat');
      await w.key('z');
      await w.until(async () => (await w.count('.cal .ev', 'Lunch & learn')) === 1, 'it still repeats');
    },
  },
  {
    name: 'who is busy then is said, and the card gets as tall as that takes',
    run: async (w) => {
      await w.calendar();
      await w.click('.cal .write.new');
      await w.sees('.card .framed .name');
      await w.type('Going through it');
      await w.key('Enter');
      await w.click('.cal .ev', 'Going through it');
      await w.click('.card .note .extra[data-id="invite"]');
      await w.type('Daniel');
      await w.key('Enter');
      await w.sees('.card .note .guest', 'Daniel');
      await w.sees('.card .suits-at');
      await w.until(() => w.page.evaluate(() => document.querySelector('.card').getBoundingClientRect().bottom + 1 >= document.querySelector('.card .note').getBoundingClientRect().bottom), 'the end of the card is cut off');
    },
  },
  {
    name: 'somebody is invited: only after one has said so',
    run: async (w) => {
      await w.calendar();
      await ev(w, 'Focus time').click();
      await w.click('.card .note .extra[data-id="invite"]');
      await w.type('Priya');
      await w.key('Enter');
      await w.sees('.card .note .guest', 'Priya Raman');
      await w.key('Escape', 'Escape');
      await w.gone('.card .note');
      await w.toast('Priya');
    },
  },
  {
    name: 'an event is deleted, and Undo brings it back',
    run: async (w) => {
      await w.calendar();
      await ev(w, 'Gym').click();
      await w.click('.card .note header .icon[title="Delete"]');
      await w.click('.card .extra-pick', 'This event');
      await w.gone('.card .note');
      await w.undo();
      await w.sees('.cal .ev', 'Gym');
    },
  },
  {
    name: 'an invitation is answered in the letter, and its event takes on what one said',
    run: async (w) => {
      await w.open('Product sync');
      await w.click('.page .ask .seg button', 'Accept');
      await w.sees('.page .ask .seg button.on', 'Accept');
      await w.toast('coming');
      await w.key('z');
      await w.until(async () => !(await w.count('.page .ask .seg button.on')), 'the answer is still there');
      await w.click('.page .ask .seg button', 'Decline');
      await w.sees('.page .ask .seg button.on', 'Decline');
    },
  },
  {
    name: 'an answer in the calendar is given in its card',
    run: async (w) => {
      await w.calendar();
      await ev(w, 'Product').click();
      await w.click('.card .note .seg button', 'Maybe');
      await w.sees('.card .note .seg button.on', 'Maybe');
    },
  },
  {
    name: 'a calendar is hidden and shown again',
    run: async (w) => {
      await w.calendar();
      await w.sees('.cal .ev', 'Dinner at Mom');
      await w.click('.cal .which');
      await w.click('.card .onoff', 'Family');
      await w.gone('.cal .ev', 'Dinner at Mom');
      await w.click('.card .onoff', 'Family');
      await w.sees('.cal .ev', 'Dinner at Mom');
    },
  },
  {
    name: 'weekends go away, week numbers and a second clock come',
    run: async (w) => {
      await w.calendar();
      await w.click('.cal .which');
      await w.click('.card .onoff', 'Weekends');
      await w.sees('.cal .crease');
      await w.click('.card .onoff', 'Week numbers');
      await w.click('.card input[placeholder="City or time zone"]');
      await w.type('Tokyo');
      await w.key('Enter');
      await w.key('Escape', 'Escape');
      await w.sees('.cal .weekno', '42');
      await w.sees('.cal .there', 'Tok');
    },
  },
  {
    name: 'a task lies on its day, is ticked there and dragged to an hour',
    run: async (w) => {
      await w.calendar();
      const a = await w.$('.cal .ev', 'Prepare for the Q4').boundingBox();
      await drag(w, [a.x + a.width / 2, a.y + a.height / 2], [a.x + a.width / 2, a.y + 330]);
      await w.until(async () => (await w.$('.cal .ev', 'Prepare for the Q4').boundingBox()).y > a.y + 200, 'it does not lie in the day');
      // Half an hour is low, but its lower edge makes it longer, too.
      await w.wait(600);
      const b = await w.$('.cal .ev', 'Prepare for the Q4').boundingBox();
      await drag(w, [b.x + b.width / 2, b.y + b.height - 3], [b.x + b.width / 2, b.y + b.height + 50]);
      await w.until(async () => (await w.$('.cal .ev', 'Prepare for the Q4').boundingBox()).height > b.height + 30, 'it is not longer');
      await w.key('z');
      await w.until(async () => Math.abs((await w.$('.cal .ev', 'Prepare for the Q4').boundingBox()).height - b.height) < 3, 'it is not as long as before');
      await w.key('z');
      await w.until(async () => Math.abs((await w.$('.cal .ev', 'Prepare for the Q4').boundingBox()).y - a.y) < 12, 'it is not back');
    },
  },
  {
    name: 'over the days of the week an event goes with its hour, in the month with its time',
    run: async (w) => {
      await w.calendar();
      const was = await when(w, 'Dinner at Mom');
      await w.key('m');
      await w.sees('.cal .seg button.on', 'Month');
      const a = await box(w, 'Dinner at Mom');
      await drag(w, [a.x + a.width / 2, a.y + a.height / 2], [a.x - a.width * 0.5, a.y + a.height / 2]);
      const is = await when(w, 'Dinner at Mom');
      w.yes(is !== was && is.split(' | ')[1] === was.split(' | ')[1], `${was} has become ${is}`);
    },
  },
  {
    name: 'beside the mail it is today: it goes to another day and back',
    run: async (w) => {
      await w.sees('.cal .title', 'Today');
      await w.click('.cal .cell >> nth=3');
      await w.sees('.cal .title', 'Tomorrow');
      await w.click('.cal .cell >> nth=2');
      await w.sees('.cal .title', 'Today');
    },
  },
  {
    name: 'right click on an hour and on an event offers what belongs there',
    run: async (w) => {
      await w.calendar();
      await ev(w, 'Focus time').click({ button: 'right' });
      await w.sees('.menu .item', 'Delete');
      await w.key('Escape');
      const f = await w.$('.cal').boundingBox();
      await w.page.mouse.click(f.x + 60 + ((f.width - 60) / 7) * 1.5, 560, { button: 'right' });
      await w.sees('.menu .item', 'event');
    },
  },
  {
    name: 'above the hours a double click adds what takes all day',
    run: async (w) => {
      await w.calendar();
      const f = await w.$('.cal').boundingBox();
      await w.page.mouse.dblclick(f.x + 60 + ((f.width - 60) / 7) * 1.5, 136);
      await w.sees('.card .framed .name');
      await w.sees('.cal .long .ev', 'New event');
      await w.type('Holiday');
      await w.key('Enter');
      await w.toast('In your calendar');
      await w.sees('.cal .long .ev.allday', 'Holiday');
    },
  },
  {
    name: 'what lasts for days is moved as a whole',
    run: async (w) => {
      await w.calendar();
      await w.key('m');
      await w.sees('.cal .seg button.on', 'Month');
      const a = await box(w, 'Team offsite');
      await drag(w, [a.x + a.width * 0.75, a.y + a.height / 2], [a.x + a.width * 0.25, a.y + a.height / 2]);
      const b = await box(w, 'Team offsite');
      w.yes(b.x < a.x - 100 && b.width > a.width, `it lies at ${b.x}, ${b.width} wide, and lay at ${a.x}, ${a.width} wide`);
    },
  },
  {
    name: 'a birthday stands in the calendar, leads to who it is, and can be hidden',
    with: { clock: '2026-11-02T09:00:00+03:00' },
    run: async (w) => {
      await w.calendar();
      await w.key('m');
      await w.click('.cal .ev.birthday', 'Linda Morgan');
      await w.sees('.card .note.born', 'in 9 days');
      await w.click('.card .note.born button', 'Open contact');
      await w.sees('.page.somebody h1', 'Linda Morgan');
      await w.calendar();
      await w.key('m');
      await w.sees('.cal .ev.birthday', 'Linda Morgan');
      await w.click('.cal .which');
      await w.click('.card .onoff', 'Birthdays');
      await w.gone('.cal .ev.birthday', 'Linda Morgan');
      await w.click('.card .onoff', 'Birthdays');
      await w.sees('.cal .ev.birthday', 'Linda Morgan');
    },
  },
  {
    name: 'the day goes on while something is held at its edge',
    run: async (w) => {
      await w.calendar();
      const a = await box(w, 'Focus time');
      const hours = await w.$('.cal').boundingBox();
      const top = () => w.page.evaluate(() => document.querySelector('.cal .there')?.innerText);
      await w.page.mouse.move(a.x + a.width / 2, a.y + 8);
      await w.page.mouse.down();
      await w.page.mouse.move(a.x + a.width / 2, a.y + 60, { steps: 5 });
      await w.page.mouse.move(a.x + a.width / 2, hours.y + hours.height - 8, { steps: 8 });
      // Until when it lasts is there also where only its beginning has room.
      const says = () => w.$('.cal .ev', 'Focus time').textContent();
      await w.until(async () => /1[01]:\d\d PM|12:\d\d AM/.test(await says()), async () => `it says ${await says()} ${await top()}`);
      await w.page.mouse.up();
      await w.undo();
      await w.until(async () => (await w.words('.cal .ev', 'Focus time')).includes('1:00 PM'), 'it did not go back');
    },
  },
  {
    name: 'the list begins with the day one was at, also when what was before it comes later',
    with: { size: [900, 560] },
    run: async (w) => {
      // The date that stands on top beside the list.
      const top = () => w.page.evaluate(() => {
        const y0 = document.querySelector('.cal .field').getBoundingClientRect().top;
        const all = [...document.querySelectorAll('.cal .list-day')].map((el) => ({ y: el.getBoundingClientRect().top - y0, day: el.querySelector('b').innerText }));
        return all.sort((a, b) => Math.abs(a.y) - Math.abs(b.y))[0]?.day;
      });
      const begins = async (day) => {
        await w.wait(900);
        await w.until(async () => (await top()) === day, async () => `it begins with the ${await top()}`);
      };
      await w.key('0', 'a');
      await begins('14');
      await w.key('w');
      await w.click('.cal .next');
      await w.key('a');
      await begins('21');
      await w.key('m');
      await w.click('.cal .next');
      await w.key('a');
      await w.sees('.cal header .title', 'November');
    },
  },
  {
    name: 'one day of a series is deleted from its menu, and Undo brings it back',
    run: async (w) => {
      await w.calendar();
      await w.sees('.cal .ev', 'Daily standup');
      await w.wait(400);
      const all = w.page.locator('.cal .ev', { hasText: 'Daily standup' }).filter({ visible: true });
      const n = await all.count();
      await all.last().click({ button: 'right' });
      await w.item('Delete');
      await w.item('This event');
      await w.toast('Deleted');
      await w.until(async () => (await all.count()) === n - 1, `one of ${n} should be gone`);
      await w.undo();
      await w.until(async () => (await all.count()) === n, 'Undo should bring it back');
    },
  },
];
