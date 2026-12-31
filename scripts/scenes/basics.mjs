// What nobody should have to look for. Whatever one does every day with mail and a calendar is there to see as soon as one
// is where one needs it, without a menu, a key or a gesture, and it does what it says. On phones: hands.mjs.
import { needs } from '../sight.mjs';

const Q4 = 'Q4 roadmap';
const PLACES = ['Inbox', 'Later', 'Starred', 'Drafts', 'Sent', 'Archive', 'Spam', 'Trash', 'Folders', 'To do', 'People', 'Settings'];
const SIZES = { 'a large window': [1440, 900], 'a small window': [1100, 700], 'the smallest window': [780, 520] };

export default [
  ...Object.entries(SIZES).map(([name, size]) => ({
    name: `everything one does every day is there to see: ${name}`,
    with: { size },
    async run(w) {
      const large = size[0] > 1200;
      const small = size[0] < 800;
      // The smallest one has no room for all of them: those are behind the folders.
      const places = small ? PLACES.filter((p) => !['Starred', 'Drafts', 'Sent', 'Archive', 'Spam', 'Trash'].includes(p)) : PLACES;
      await needs(w, 'the inbox', [...places, 'Search', 'Write', 'Filter', 'Mail', 'Calendar'], large ? [...places, 'Write', 'Filter', 'Mail', '14 Calendar', 'Search /'] : ['Write']);
      await w.click('.row.letter .sub', Q4);
      await w.sees('.page h1', Q4);
      await w.still('.page h1');
      await needs(w, 'a letter', ['Reply', 'Reply all', 'Forward', 'Archive', 'Delete', 'Later', 'Star', 'More', 'Close'], ['Reply']);
      if (large) await needs(w, 'a letter', ['Move'], ['Reply', 'Reply all', 'Forward']);
      await w.key('Escape');
      await w.gone('.page h1', Q4);
      await w.key('c');
      await w.sees('.writer .about');
      await needs(w, 'the writer', ['Send', 'Attach files', 'Formatting', 'Discard draft', 'Send later', 'More', 'Close'], ['Send']);
      await w.key('Escape');
      await w.gone('.writer .about');
      await w.click('.two-ways button', 'Calendar').catch(() => w.key('0'));
      await w.sees('.cal.own .seg button', 'Week');
      await needs(w, 'the calendar', ['New event', 'Today', 'Previous', 'Next', 'Week', 'Month', 'Calendars'], ['Week', 'Month', 'Today']);
      await w.key('g', 'k');
      await needs(w, 'to do', ['New task', 'Filter', 'Write']);
      await w.key('g', 'p');
      await needs(w, 'people', ['New contact', 'Write'], large ? ['New contact'] : []);
    },
  })),
  {
    name: 'the buttons below a letter answer it, answer everybody, and pass it on',
    async run(w) {
      await w.open(Q4);
      await w.click('.replies button', 'Reply all');
      await w.sees('.reply .words');
      await w.until(async () => /Daniel|2/.test(await w.words('.reply')), 'it does not go to everybody');
      await w.key('Escape');
      await w.sees('.replies button', 'Reply');
      await w.click('.replies button', 'Forward');
      await w.sees('.writer .about');
      await w.until(async () => (await w.words('.writer .about')).startsWith('Fwd'), 'it is not passed on');
      await w.key('Escape');
      await w.gone('.writer .about');
    },
  },
  {
    name: 'the trash is a button above a letter and in its row, and Undo brings the letter back',
    async run(w) {
      await w.open(Q4);
      await w.click('.page:not(.writer) .bar button[aria-label="Delete"]');
      await w.toast('Deleted');
      await w.rowGone(Q4);
      await w.undo();
      await w.rowSees(Q4);
      await w.key('Escape');
      await w.gone('.page:not(.writer) h1');
      await w.rests();
      const [first] = await w.subjects();
      await w.row(first).hover();
      await needs(w, 'a row under the pointer', ['Archive', 'Later', 'Delete']);
      await w.click('.tools button[aria-label="Delete"]');
      await w.rowGone(first);
      await w.undo();
      await w.rowSees(first);
    },
  },
  {
    name: 'what was put away comes back with a button one sees, and the same one in its row and for several',
    run: async (w) => {
      const back = async (id, says) => {
        await w.place(id);
        const [first] = await w.subjects();
        await w.click('.row.letter .sub', first);
        await w.sees('.page:not(.writer) h1', first);
        await needs(w, `a letter in ${id}`, [says, 'Delete'], [says]);
        return first;
      };
      // Where nobody looks for it, it says where it lies, and how it gets out of there.
      const spam = await back('spam', 'Not spam');
      await w.click('.rests .soft', 'Not spam');
      await w.toast('Back in the inbox');
      await w.key('Escape');
      await w.place('inbox');
      await w.find('.row.letter .sub', spam);
      await w.key('Home');
      await w.rests();
      await w.open(Q4);
      await w.key('#');
      await w.toast('Deleted');
      await w.key('Escape');
      const gone = await back('trash', 'Move back to the inbox');
      w.yes(gone.includes(Q4), `what lies in the trash is “${gone}”`);
      await w.click('.page:not(.writer) .bar button[aria-label="Move back to the inbox"]');
      await w.toast('Back in the inbox');
      await w.key('Escape');
      await w.place('inbox');
      await w.rowSees(Q4);
      // In the archive there is nothing more to put away.
      await w.place('archive');
      const [first, second] = await w.subjects();
      await w.page.locator('.row.letter .sub', { hasText: first }).first().hover();
      await w.click('.tools button[aria-label="Move back to the inbox"]');
      await w.toast('Back in the inbox');
      await w.page.locator('.row.letter', { hasText: second }).first().locator('.face').click();
      await w.click('.pill.several button[aria-label="Move back to the inbox"]');
      await w.toast('Back in the inbox');
      await w.place('inbox');
      await w.page.locator('.row.letter .sub', { hasText: Q4 }).first().hover();
      await w.sees('.tools button[aria-label="Archive"]');
      // What was found stays where it is, and its buttons know where the letter lies now.
      await w.key('/');
      await w.type('Q4 roadmap');
      await w.rowSees(Q4);
      await w.click('.row.letter .sub', Q4);
      await w.still('.page:not(.writer) h1', Q4);
      await w.click('.page:not(.writer) .bar button[aria-label="Delete"]');
      await w.sees('.rests .soft', 'Move back to the inbox');
      await w.sees('.page:not(.writer) .bar button[aria-label="Move back to the inbox"]');
      await w.click('.rests .soft', 'Move back to the inbox');
      await w.gone('.rests');
      await w.sees('.page:not(.writer) .bar button[aria-label="Archive"]');
      await w.undo();
      await w.sees('.rests .soft', 'Move back to the inbox');
      w.is(await w.count('.tools button[aria-label="Move back to the inbox"]'), 0, 'the button for a letter in the inbox');
    },
  },
  {
    name: 'the settings, the drafts, the spam and the trash are one press away',
    async run(w) {
      for (const [id, title] of [['settings', 'Settings'], ['drafts', 'Drafts'], ['spam', 'Spam'], ['trash', 'Trash'], ['inbox', 'Inbox']]) {
        await w.click(`.way[data-way="${id}"]`);
        await w.sees('.head .title', title);
      }
      // What one can do with all of it is behind the other button of the mouse, too.
      await w.click('.way[data-way="trash"]', undefined, { button: 'right' });
      await w.sees('.card .item', 'Empty');
      await w.key('Escape');
    },
  },
  {
    name: 'the week before and the one after are one press away, and Today leads back',
    async run(w) {
      const shows = (day) => w.sees('.cal .cell', new RegExp(`(^|\\D)${day}$`));
      // Beside the mail, and where the calendar has the window.
      await shows(14);
      await w.click('.a-week.after');
      await shows(21);
      await w.click('.a-week.before');
      await shows(14);
      await w.calendar();
      await w.click('.cal header button[aria-label="Next"]');
      await shows(21);
      await w.click('.cal .home', 'Today');
      await shows(14);
      await w.click('.cal header button[aria-label="Previous"]');
      await shows(7);
      await w.click('.cal .home', 'Today');
      await shows(14);
    },
  },
  {
    name: 'a button asks for new mail, and says that it has looked',
    async run(w) {
      await w.click('.head .again');
      await w.sees('.head .again.done');
      await w.sees('.head .again:not(.done)');
    },
  },
  {
    name: 'several are chosen from the menu of the filter, all of them, and let go of again',
    async run(w) {
      await w.click('.head .sieve');
      await w.item('Select several');
      await w.sees('.several', '0 selected');
      const [first, second, third] = await w.subjects();
      // From now on a press takes one, and doesn't open it.
      await w.row(second).click();
      await w.row(third).click();
      await w.sees('.several', '2 selected');
      w.is(await w.count('.page:not(.writer) h1'), 0, 'what was opened');
      await w.click('.several button[aria-label="Archive"]');
      await w.rowGone(second);
      await w.rowGone(third);
      await w.rowSees(first);
      await w.undo();
      await w.rowSees(second);
      await w.click('.head .sieve');
      await w.item('Select several');
      await w.click('.several .rest', 'Select all');
      await w.until(async () => parseInt(await w.words('.several .how-many')) > 5, 'not all of them are chosen');
      await w.key('Escape');
      await w.gone('.several');
      // And from the menu of one of them, which is the first then.
      await w.row(first).click({ button: 'right' });
      await w.item('More');
      await w.item('Select several');
      await w.sees('.several', '1 selected');
      await w.key('Escape');
      await w.gone('.several');
    },
  },
  {
    name: 'somebody new is added with a button that asks who it is',
    async run(w) {
      await w.key('g', 'p');
      await w.click('.head .newcomes', 'New contact');
      await w.sees('.newcomer .name');
      await w.wait(200);
      await w.type('Robin Hale');
      await w.key('Enter');
      await w.type('robin@');
      await w.click('.card .push', 'Add to contacts');
      // That isn't one yet. It is said, and nothing is lost.
      await w.sees('.newcomer .fact.wrong');
      await w.key('End');
      await w.type('hale.example');
      await w.key('Tab');
      await w.type('+44 20 7946 0000');
      await w.key('Enter');
      await w.sees('.page h1', 'Robin Hale');
      await w.sees('.somebody .fact', '+44 20 7946 0000');
      await w.toast('Robin Hale');
      await w.undo();
      await w.gone('.page h1', 'Robin Hale');
      await w.gone('.row.person .who', 'Robin Hale');
      await w.rests();
      // Whoever thinks better of it leaves nothing behind.
      await w.click('.head .newcomes');
      await w.sees('.newcomer .name');
      await w.wait(200);
      await w.type('Nobody');
      await w.click('.card .soft', 'Discard');
      await w.gone('.newcomer');
      w.is(await w.count('.row.person .who', 'Nobody'), 0, 'somebody nobody wanted');
    },
  },
  {
    name: 'words are made bold with the button for it',
    async run(w) {
      await w.write('maya', 'Lunch', 'At noon');
      await w.key('Control+a');
      await w.click('.writer button[aria-label="Formatting"]');
      await w.click('.card button[aria-label^="Bold"]');
      await w.sees('.writer .words strong', 'At noon');
    },
  },
];
