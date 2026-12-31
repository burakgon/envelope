// One field for everything one looks for or wants to do.
const field = '.finder input';
const says = (w) => w.$(field).inputValue();
export default [
  {
    name: '/ looks for words, Escape clears and then goes back',
    run: async (w) => {
      await w.key('/');
      await w.type('roadmap');
      await w.rowSees('Q4 roadmap');
      await w.key('Escape');
      w.is(await says(w), '', 'the field');
      await w.key('Escape');
      await w.sees('.head .title', 'Inbox');
    },
  },
  {
    name: 'whoever comes from the calendar types what they look for at once',
    run: async (w) => {
      for (const goes of [() => w.key('/'), () => w.click('.side .find')]) {
        await w.key('g', 'c');
        await w.still('.cal');
        await goes();
        await w.type('roadmap');
        await w.rowSees('Q4 roadmap');
        await w.key('Escape', 'Escape');
      }
    },
  },
  {
    name: 'beside a page in a narrow window there are only faces left: whoever looks for something gets the whole list back',
    with: { size: [834, 900] },
    run: async (w) => {
      for (const goes of [() => w.key('/'), () => w.click('.side .find')]) {
        await w.open('Q4 roadmap');
        await w.sees('.head.thin');
        await goes();
        await w.type('roadmap');
        await w.rowSees('Q4 roadmap');
        await w.key('Escape', 'Escape');
      }
    },
  },
  {
    name: 'from: finds somebody, Enter takes them, and has: goes on',
    run: async (w) => {
      await w.key('/');
      await w.type('from:pri');
      await w.sees('.row.goes-to .who', 'Priya');
      await w.key('Enter');
      await w.until(async () => /^from:\S+ $/.test(await says(w)), 'the name is not in the field');
      await w.type('has:attachment');
      await w.rowSees('Q4 roadmap');
      await w.rowGone('Hafta sonu planı?');
    },
  },
  {
    name: 'a command is found by its name and run with Enter',
    run: async (w) => {
      await w.key('Control+k');
      await w.type('light');
      await w.sees('.row .who', 'Switch to light theme');
      await w.key('Escape', 'Escape');
      await w.key('Control+k');
      await w.type('calendar');
      await w.key('Enter');
      await w.sees('.cal.wide');
    },
  },
  {
    name: 'a letter opens out of what was found, and one goes back into it',
    run: async (w) => {
      await w.key('/');
      await w.type('tokyo');
      await w.open('Tokyo office visit');
      await w.key('Escape');
      await w.gone('.page:not(.writer) h1', 'Tokyo');
      w.is(await says(w), 'tokyo', 'the field');
    },
  },
  {
    name: 'a search is kept, lies behind Folders, and is forgotten again',
    run: async (w) => {
      await w.key('/');
      await w.type('from:priya');
      await w.rowSees('Q4 roadmap');
      await w.click('.finder .keeps');
      await w.toast('');
      await w.key('g', 'i').catch(() => {});
      await w.key('Escape', 'Escape', 'Escape');
      await w.click('.way[data-way="folder"]');
      await w.sees('.card .item', 'priya');
    },
  },
  {
    name: 'the filter writes what one picks into the search',
    run: async (w) => {
      await w.key('/');
      await w.type('budget');
      await w.click('.sieve');
      await w.click('.card .item', 'With attachments');
      await w.until(async () => (await says(w)).includes('has:attachment') || (await w.count('.sieved .sieved-one, .sieved button')) > 0, 'nothing says so');
    },
  },
  {
    name: 'words with a time are an event',
    run: async (w) => {
      await w.key('/');
      await w.type('Dinner with Elif friday 8 PM');
      await w.sees('.row .who', 'Dinner with Elif');
      await w.key('Enter');
      await w.toast('');
      await w.until(async () => (await w.count('.cal .ev', 'Dinner with Elif')) > 0, 'it is not in the calendar');
    },
  },
  {
    name: 'nothing found says so',
    run: async (w) => {
      await w.key('/');
      await w.type('xyzzyplugh');
      await w.sees('b, h2, p', 'Not here either');
      await w.until(async () => !(await w.subjects()).length, 'there are still letters');
      // One word is no question to anybody.
      w.is(await w.count('.empty button'), 0, 'offers of help');
    },
  },
  {
    name: 'what nobody has said like that the assistant puts into the words of the search',
    run: async (w) => {
      await w.key('/');
      await w.type('whatever attachment Kenji promised');
      await w.sees('.empty b', 'Not here either');
      await w.click('.empty button', 'Let the assistant search');
      await w.until(async () => (await says(w)) === 'has:attachment', 'the search says something else');
      await w.until(async () => (await w.subjects()).length > 0, 'nothing is found');
    },
  },
  {
    name: 'a search that is kept leaves nothing behind in the next one',
    run: async (w) => {
      await w.key('/');
      await w.type('roadmap');
      await w.sees('.list mark', 'roadmap');
      await w.click('.finder .keeps');
      await w.toast('Saved');
      await w.key('Escape');
      await w.key('Escape');
      await w.sees('#place', 'Inbox');
      await w.key('/');
      await w.sees('.often button');
      await w.wait(400);
      w.is(await w.page.locator('.finder button').filter({ visible: true }).count(), 0, 'buttons beside an empty search');
      w.is(await w.page.locator('.list mark').filter({ visible: true }).count(), 0, 'words still marked');
      await w.click('.looked-one', 'roadmap');
      await w.sees('.list mark', 'roadmap');
      w.is(await w.page.locator('.finder .keeps').getAttribute('aria-pressed'), 'true', 'its star');
    },
  },
];
