// What nobody should have to look for, on a phone: the same as on a computer (basics.mjs), in a hand. Every shape there is
// has all of it, folded or not, upright or on its side, in the languages with the longest words.
import { needs, there } from '../sight.mjs';
import { PHONES, as, two } from './folds.mjs';

const Q4 = 'Q4 roadmap';
const PLACES = ['Inbox', 'Later', 'Starred', 'Drafts', 'Sent', 'Archive', 'Spam', 'Trash', 'Folders', 'To do', 'People', 'Settings'];
const ALL = {
  'a usual phone': { size: [393, 852] },
  'a small phone': { size: [360, 640] },
  ...Object.fromEntries(Object.keys(PHONES).map((name) => [name, as(name)])),
};
/** The one that is there everywhere else as well: back to the list, from wherever one is. */
const back = async (w) => {
  await w.click((await w.$('.knob.left .go-back').count()) ? '.knob.left .go-back' : '.page:not(.writer) .close');
  await w.gone('.page:not(.writer) h1');
  await w.rests();
};
const goes = async (w, name) => {
  await w.click('.knob.left .places');
  await w.click('.places-menu .item', name);
  await w.sees('.head .title', name);
  await w.rests();
};

export default [
  ...Object.entries(ALL).map(([name, o]) => ({
    name: `hands: everything one does every day is there to see: ${name}`,
    with: o,
    async run(w) {
      const pages = two(name) && !/table/.test(name);
      await needs(w, 'the inbox', ['Places', 'Filter', 'Search', 'Settings', 'Write']);
      await w.click('.knob.left .places');
      await w.still('.places-menu .item', 'Settings');
      // A sign has its word there, and none of them is cut off.
      await needs(w, 'the places', PLACES, PLACES);
      await w.key('Escape');
      await w.gone('.places-menu');
      await w.click('.row.letter .sub', Q4);
      await w.sees('.page:not(.writer) h1', Q4);
      await w.still('.page:not(.writer) h1');
      await needs(w, 'a letter', ['Reply', 'Reply all', 'Forward', 'Archive', 'Delete', 'Later', 'More', pages ? 'Close' : 'Back'], ['Reply']);
      await back(w);
      await w.click('.knob.right .write');
      await w.sees('.writer .about');
      await needs(w, 'the writer', ['Send', 'Attach files', 'Formatting', 'Discard draft', 'Send later', 'More', 'Close']);
      await w.click('.knob.left .shuts, .writer .bar .round');
      await w.gone('.writer .about');
      await w.click('.gears');
      await w.sees('.head .title', 'Settings');
      await needs(w, 'the settings', ['Back']);
      await w.click('.head .way-out');
      await w.sees('.head .title', 'Inbox');
      await goes(w, 'To do');
      await needs(w, 'to do', ['New task', 'Filter', 'Settings', 'Places']);
      await goes(w, 'People');
      await needs(w, 'people', ['New contact', 'Filter', 'Settings', 'Places']);
      await w.key('0');
      await w.sees('.knob .seg button', 'Week');
      await needs(w, 'the calendar', ['New event', 'Day', '3 days', 'Week', 'Month', 'Calendars', 'Search', 'Back to the mail'], ['Day', '3 days', 'Week', 'Month']);
    },
  })),
  ...['a Duo, closed', 'a small phone'].map((name) => ({
    name: `hands: what one reads in the calendar is left with a button one sees: ${name}`,
    with: ALL[name],
    async run(w) {
      await w.click('.next-up');
      for (const [what, says] of [['Lunch & learn', ['Delete', 'Close']], ['Water the plants', ['Important', 'Delete task', 'Close']]]) {
        await w.click('.cal .ev', what);
        await w.still('.card header');
        await needs(w, what, says);
        await w.click('.card header button[aria-label="Close"]');
        await w.gone('.card header');
      }
    },
  })),
  ...['a Duo, closed', 'a Duo, open', 'a usual phone', 'a small phone'].map((name) => ({
    name: `hands: what was put away comes back with a button one sees: ${name}`,
    with: ALL[name],
    async run(w) {
      const of = async (place, says) => {
        await w.place(place);
        const [first] = await w.subjects();
        await w.click('.row.letter .sub', first);
        await w.still('.page:not(.writer) h1');
        await needs(w, `a letter in ${place}`, [says, 'Delete'], [says]);
        return first;
      };
      await of('Spam', 'Not spam');
      await w.click('.rests .soft', 'Not spam');
      await w.toast('Back in the inbox');
      if (!(await w.$('.head .title').count()) || !(await w.count('.places'))) await back(w);
      await w.place('Archive');
      const [first] = await w.subjects();
      await w.click('.row.letter .sub', first);
      await w.still('.page:not(.writer) h1');
      await w.click('.to-archive[aria-label="Move back to the inbox"]');
      await w.toast('Back in the inbox');
    },
  })),
  ...['a Duo, closed', 'a Duo, open', 'a Fold, open', 'a usual phone'].map((name) => ({
    name: `hands: a letter is answered, answered to all, passed on and deleted with buttons one sees: ${name}`,
    with: ALL[name],
    async run(w) {
      await w.click('.row.letter .sub', Q4);
      await w.sees('.page:not(.writer) h1', Q4);
      await w.still('.page:not(.writer) h1');
      const button = await w.middle('.replies button[aria-label="Reply"]');
      await w.click('.replies button[aria-label="Reply"]');
      await w.sees('.reply .words');
      await w.type('Thursday');
      await w.sees('.reply .words', 'Thursday');
      // Whoever changes their mind presses it while it is still coming back.
      await w.click('.reply button[aria-label="Discard draft"]');
      await w.tap(...button);
      await w.type('Thursday works');
      await w.sees('.reply .words', 'Thursday works');
      // Whoever thinks better of it throws it away, and has the buttons again.
      await w.click('.reply button[aria-label="Discard draft"]');
      await w.sees('.replies button[aria-label="Forward"]');
      await w.click('.replies button[aria-label="Reply all"]');
      await w.type('Thursday works');
      await w.until(async () => (await w.count('.reply .whom .on')) > 1, 'it does not go to everybody');
      await w.click('.reply button[aria-label="Discard draft"]');
      await w.sees('.replies button[aria-label="Forward"]');
      await w.click('.replies button[aria-label="Forward"]');
      await w.sees('.writer .about');
      await w.until(async () => (await w.words('.writer .about')).startsWith('Fwd'), 'it is not passed on');
      await w.click('.knob.left .shuts, .writer .bar .round');
      await w.gone('.writer .about');
      if (!(await w.$('.page:not(.writer) h1', Q4).count())) await w.click('.row.letter .sub', Q4);
      await w.still('.page:not(.writer) h1');
      await w.click('.page:not(.writer) .bar button[aria-label="Delete"]');
      await w.toast('Deleted');
      await w.rowGone(Q4);
      // It was open, so that is how it comes back.
      await w.undo();
      await w.sees('.page:not(.writer) h1', Q4);
    },
  })),
  {
    name: 'hands: every place in the menu leads there, and the settings have a button of their own',
    async run(w) {
      for (const name of PLACES.filter((p) => p !== 'Folders')) await goes(w, name);
      await w.click('.head .way-out');
      await w.click('.gears');
      await w.sees('.head .title', 'Settings');
    },
  },
  ...['pl-PL', 'pt-BR', 'fr-FR', 'it-IT', 'de-DE', 'es-ES'].map((lang) => ({
    name: `hands: no word is cut off where one goes from one place to the next, ${lang}`,
    with: { ...as('a Duo, closed'), lang },
    async run(w) {
      const cut = () => w.page.evaluate(() => {
        const words = document.createRange();
        return [...document.querySelectorAll('.places-menu .item > span, .knob .seg span')].filter((el) => el.checkVisibility({ opacityProperty: true, visibilityProperty: true })).filter((el) => (words.selectNodeContents(el), words.getBoundingClientRect().width > el.getBoundingClientRect().width + 0.05)).map((el) => el.textContent);
      });
      await w.click('.knob.left .places');
      await w.wait(500);
      w.is(await cut(), [], 'what is cut off in the menu');
      await w.key('Escape');
      await w.gone('.places-menu');
      await w.key('0');
      await w.sees('.knob .seg button');
      await w.wait(500);
      w.is(await cut(), [], 'what is cut off in the calendar');
    },
  })),
  {
    name: 'hands: several are chosen from the menu of the filter, and all of them with one press',
    async run(w) {
      await w.click('.head .sieve');
      await w.click('.sifts .item', 'Select several');
      await w.sees('.several-acts');
      await needs(w, 'choosing several', ['Close', 'Select all', 'Archive']);
      const [first, second, third] = await w.subjects();
      await w.click('.row.letter .sub', second);
      await w.click('.row.letter .sub', third);
      await w.sees('.several-acts b', '2');
      await w.look('two are chosen');
      await w.click('.knob.right .to-archive');
      await w.rowGone(second);
      await w.rowGone(third);
      await w.rowSees(first);
      await w.undo();
      await w.rowSees(second);
      await w.click('.head .sieve');
      await w.click('.sifts .item', 'Select several');
      await w.click('.head .takes-all');
      await w.until(async () => parseInt(await w.words('.several-acts b')) > 5, 'not all of them are chosen');
      await w.click('.knob.left .shuts');
      await w.sees('.knob.left .places');
      w.yes(!(await there(w)).some((x) => x.name === 'Select all'), 'one is still choosing');
    },
  },
  {
    name: 'hands: somebody new is added with the button on the right',
    async run(w) {
      await goes(w, 'People');
      await w.click('.knob.right .adds-one');
      await w.sees('.newcomer .name');
      await w.wait(300);
      await w.type('Robin Hale');
      await w.click('.newcomer input[type=email]');
      await w.type('robin@hale.example');
      await w.look('somebody new');
      await w.click('.card .push', 'Add to contacts');
      await w.sees('.page h1', 'Robin Hale');
      await w.toast('Robin Hale');
      await w.undo();
      await w.gone('.page h1', 'Robin Hale');
    },
  },
];
