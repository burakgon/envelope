// Everything there is to see on a phone, on small and large ones, in light and dark and in several languages: nothing is
// wider than the screen, and whatever one presses is large enough for a finger. Nothing here goes by its words.

const SIZES = { small: [360, 740], usual: [390, 844], tiny: [320, 568] };
const AS = [
  ['usual', 'dark', 'en-US'],
  ['small', 'light', 'en-US'],
  ['usual', 'light', 'tr-TR'],
  ['small', 'dark', 'tr-TR'],
  ['usual', 'dark', 'de-DE'],
  ['small', 'light', 'de-DE'],
  ['tiny', 'dark', 'en-US'],
  // LANGS="pl-PL ja-JP": in these languages as well.
  ...(process.env.LANGS ?? '').split(' ').filter(Boolean).flatMap((lang) => [['usual', 'dark', lang], ['small', 'light', lang]]),
];

/** Shuts what lies above everything, as the button of the phone does. */
const shut = async (w) => {
  await w.back();
  await w.gone('.card');
  await w.wait(150);
};
const nth = async (w, selector, i) => {
  const el = w.page.locator(selector).filter({ visible: true }).nth(i);
  await el.tap();
  await w.wait(500);
};

const walks = {
  mail: async (w) => {
    await w.look('the list');
    await w.click('.knob.left .places');
    await w.look('the places');
    await nth(w, '.places-menu .item', 5);
    await w.look('the folders');
    await shut(w);
    await w.click('.head .round.sieve, .head .sieve');
    await w.look('what one wants to see');
    await shut(w);
    // A letter somebody has asked something in.
    await nth(w, '.row.letter .sub', 3);
    await w.sees('.page .ask');
    await w.look('an invitation');
    await w.click('.page .bar .more');
    await w.look('more about it');
    await shut(w);
    await w.click('.page .bar .later');
    await w.look('when it comes back');
    await shut(w);
    await w.click('.crown-sub');
    await w.look('its details');
    await w.back();
    await w.gone('.page:not(.writer) h1');
    await w.rests();
    await nth(w, '.row.letter .sub', 0);
    await w.sees('.page:not(.writer) .said');
    await w.look('a letter with labels');
    await w.click('.deck .reply .words');
    await w.wait(400);
    await w.type('Hello');
    await w.look('an answer');
    await w.back();
    await w.rests();
    await w.hold([200, 330], undefined, 620);
    await w.up();
    await w.look('the menu of a letter');
  },
  writing: async (w) => {
    await w.click('.knob.right .write');
    await w.sees('.writer .about');
    await w.wait(300);
    await w.type('ma');
    await w.sees('.guess button');
    await w.look('who it goes to');
    await w.click('.guess button');
    await w.click('.writer .about');
    await w.type('Lunch');
    await w.click('.writer .words');
    await w.type('Hello');
    await w.look('a new letter');
    await w.click('.knob.quill .acts .dots');
    await w.look('what else it can have');
    await shut(w);
    await w.click('.knob.quill .acts .clock');
    await w.look('when it goes out');
    await shut(w);
    await w.click('.writer .from');
    await w.look('who it is from');
    await shut(w);
    await w.click('.writer .copies');
    await w.look('copies');
    await w.back();
    await w.gone('.writer .about');
  },
  calendar: async (w) => {
    await w.day();
    for (const [i, name] of ['a day', 'three days', 'a week', 'a month'].entries()) {
      await w.view(i);
      await w.look(name);
    }
    await w.click('.as-list');
    await w.sees('.cal .list-day b');
    await w.wait(400);
    await w.look('the list');
    await w.click('.as-list');
    await w.view(0);
    await w.click('.cal .which');
    await w.look('the calendars');
    await shut(w);
    await w.click('.cal .ev:not(.past) b');
    await w.look('an appointment');
    await shut(w);
    await w.click('.knob.right .new');
    await w.look('a new one');
  },
  things: async (w) => {
    const place = async (i) => {
      await w.click('.knob.left .places');
      await nth(w, '.places-menu .item', i);
      await w.rests();
    };
    await place(6);
    await w.look('to do');
    await nth(w, '.row.task .who', 1);
    await w.sees('.page.job');
    await w.look('something to do');
    await w.back();
    await w.gone('.page.job');
    await place(7);
    await w.look('people');
    await nth(w, '.row.person .who', 1);
    await w.sees('.page.somebody');
    await w.look('somebody');
    await w.back();
    await w.gone('.page.somebody');
    await w.back();
    await w.click('.head .seek');
    await w.wait(400);
    await w.look('nothing asked yet');
    await w.type('a');
    await w.sees('.row.letter .sub, .row.goes-to .who');
    await w.look('what was found');
  },
  settings: async (w) => {
    await w.click('.knob.left .places');
    await w.click('.places-menu .me-line');
    await w.sees('.card .seg');
    await w.look('what is mine');
    await nth(w, '.card .item', 0);
    await w.sees('.row.set .who');
    await w.gone('.card');
    await w.rests();
    await w.look('the settings');
    const names = [...new Set(await w.page.locator('.row.set .who').allInnerTexts())];
    for (const name of names) {
      const row = await w.find('.row.set .who', name);
      await row.tap();
      await w.sees('.page h1, .page .of-version');
      await w.wait(300);
      // From its top to its end.
      for (let i = 0; i < 9; i++) {
        await w.look(`${name} ${i + 1}`);
        const more = await w.page.evaluate(() => {
          const b = [...document.querySelectorAll('.page .body')].find((x) => x.checkVisibility({ visibilityProperty: true }) && x.clientHeight > 100);
          const was = b.scrollTop;
          b.scrollTop += b.clientHeight * 0.75;
          return b.scrollTop - was > 4;
        });
        if (!more) break;
      }
      await w.back();
      await w.gone('.page h1');
      await w.rests();
    }
  },
};

export default AS.flatMap(([size, theme, lang]) => Object.entries(walks).map(([name, run]) => ({
  name: `screens: ${name}, ${size}, ${theme}, ${lang.slice(0, 2)}`,
  with: { size: SIZES[size], theme, lang },
  run,
})));
