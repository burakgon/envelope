// Every place one writes in, with the keyboard up: one sees what one writes, above the keyboard and beside the buttons.
// How high the keyboard comes is said here (`?shape=`, and then a message: src/look/phone/safe.ts).
// All of it is tried where there is the least room, and what one does every day everywhere. `EVERY=1` tries everything everywhere.

const DUO = { top: 0, right: 84, bottom: 34, left: 0, bar: 'right', bends: true };
/** Its size, what it says of itself, and how high its keyboard is. */
const PHONES = {
  'a phone': [[393, 852], { top: 59, right: 0, bottom: 34, left: 0 }, 336],
  'a small phone': [[360, 640], { top: 24, right: 0, bottom: 24, left: 0 }, 288],
  'a Duo, closed': [[466, 678], { ...DUO, under: 174, angle: 0 }, 306],
  'a Duo, open': [[951, 669], { ...DUO, under: 124, folds: [{ x: 455, y: 0, w: 40, h: 669 }], angle: 180 }, 330],
  'a Fold, open': [[830, 750], { top: 36, right: 0, bottom: 24, left: 0, folds: [{ x: 415, y: 0, w: 0, h: 750 }], angle: 180 }, 330],
};

/** Whether one is somewhere where one writes. */
const has = (w) => w.page.evaluate(() => { const on = document.activeElement; return !!on && (on.matches('input, textarea') || on.isContentEditable); });
/** The keyboard comes. What has the keys is above it, and nothing lies on it. */
const above = async (w, what, high) => {
  await w.until(() => has(w), `nothing to write in: ${what}`);
  await w.page.evaluate((keys) => postMessage({ keys }, '*'), high);
  await w.wait(900);
  await w.look(what, false);
  const says = await w.page.evaluate((high) => {
    const on = document.activeElement;
    // In a long text it is the line one writes in.
    const at = on.isContentEditable && getSelection().rangeCount ? getSelection().getRangeAt(0).getClientRects()[0] : null;
    const r = at ?? on.getBoundingClientRect();
    const name = `${on.tagName.toLowerCase()}.${on.className} "${on.placeholder || on.ariaLabel || on.dataset.hint || ''}"`;
    const free = innerHeight - high;
    if (r.top < 0 || r.bottom > free + 0.5) return `${name} goes from ${Math.round(r.top)} to ${Math.round(r.bottom)}, and the keyboard begins at ${free}`;
    for (const x of [r.left + 5, (r.left + Math.min(r.right, r.left + 160)) / 2]) {
      const it = document.elementFromPoint(Math.max(2, Math.min(innerWidth - 2, x)), (r.top + r.bottom) / 2);
      if (it && it !== on && !on.contains(it) && !(it.contains(on) && it.matches('label, .field, .knob, .finder, .add, .to, .note, .ev'))) return `${it.tagName.toLowerCase()}.${it.className} lies on ${name}`;
    }
    return '';
  }, high);
  w.yes(!says, says);
};

const letter = async (w, subject) => {
  await w.click('.row.letter .sub', subject);
  await w.sees('.page:not(.writer) h1', subject);
  await w.still('.page:not(.writer) h1');
};

/** One of one's own, and its card. */
const event = async (w) => {
  if (w.o.size[0] > 800) await w.click('.day-sheet .grow');
  else await w.day();
  await w.click('.knob.right .new');
  await w.sees('.card .framed .name');
  await w.type('Dentist');
  await w.key('Enter');
  await w.toast('In your calendar');
  await w.click('.cal .ev b', 'Dentist');
  await w.sees('.card .note .name');
  await w.still('.card .note');
};

const places = {
  'the search': async (w, above) => {
    await w.click('.head .seek');
    await w.sees('.finder input');
    await above();
  },
  'an answer': async (w, above) => {
    await letter(w, 'Q4 roadmap');
    await w.click('.deck .replies .main');
    await w.sees('.deck .reply.on');
    await w.type('Hello');
    await above();
    // What one answers stays in sight above it.
    const [end, line] = [await w.box('.page:not(.writer) .said:last-of-type .text'), await w.box('.deck .reply')];
    w.yes(end.y + end.height < line.y + 4, `what one answers ends at ${end.y + end.height}, and the answer begins at ${line.y}`);
  },
  'who a letter goes to': async (w, above) => {
    await w.click('.knob.right .write');
    await w.sees('.writer .about');
    await w.wait(300);
    await above();
  },
  'a long letter': async (w, above) => {
    await w.write('Maya', 'Lunch', 'See you at one');
    for (let i = 0; i < 24; i++) await w.key('Enter');
    await w.type('the end');
    await above();
  },
  'something to do': async (w, above) => {
    await w.place('To do');
    await w.click('.adds-one');
    await w.type('Buy flowers');
    await above();
  },
  'a note to something to do': async (w, above) => {
    await w.place('To do');
    await w.click('.row.task .who', 'Water the plants');
    await w.sees('.page.job');
    await w.still('.page.job .name');
    await w.click('.page.job .note-text, .page.job .words, .page.job [data-hint]');
    await above();
  },
  'who one looks for': async (w, above) => {
    await w.place('People');
    await w.click('.add input, .people-find input, .row.find input');
    await above();
  },
  'where a letter goes': async (w, above) => {
    await letter(w, 'Q4 roadmap');
    await w.click('.page .bar .more');
    await w.click('.top', 'Move');
    await w.click('.card input');
    await above();
  },
  'a step of something to do': async (w, above) => {
    await w.place('To do');
    await w.click('.row.task .who', 'Water the plants');
    await w.sees('.page.job');
    await w.still('.page.job .name');
    await w.click('.page.job input[placeholder="Add a step"]');
    await w.type('Fill the can');
    await above();
  },
  'what is written about somebody': async (w, above) => {
    await w.place('People');
    await w.click('.row.person .who', 'Priya');
    await w.sees('.page.somebody h1', 'Priya');
    await w.still('.page.somebody h1');
    const note = w.page.locator('.page.somebody [contenteditable="plaintext-only"]').filter({ visible: true }).last();
    await note.evaluate((el) => el.scrollIntoView({ block: 'center' }));
    await w.wait(300);
    await note.tap();
    await above();
  },
  'the search for an icon': async (w, above) => {
    await w.settings('Accounts');
    await w.click('.page .acc-head', 'Work');
    await w.click('.page button', 'All icons');
    await w.click('.tokens-find input');
    await above();
  },
  'the name of a new folder': async (w, above) => {
    await letter(w, 'Q4 roadmap');
    await w.click('.page .bar .more');
    await w.click('.top', 'Move');
    await w.click('.card .item-head button, .card .item-head .icon');
    await above();
  },
  'the hours of somewhere else': async (w, above) => {
    if (w.o.size[0] > 800) await w.click('.day-sheet .grow');
    else await w.day();
    await w.click('.day-sheet .names .which, .cal header .which, .names.which, .head .which');
    await w.click('.card .city input');
    await w.type('Tok');
    await above();
  },
  'a note to an appointment': async (w, above) => {
    await event(w);
    await w.click('.card .note .extra', 'Note');
    await above();
  },
  'where an appointment is': async (w, above) => {
    await event(w);
    await w.click('.card .note .extra', 'Place');
    await above();
  },
  'whom one invites': async (w, above) => {
    await event(w);
    await w.click('.card .note .extra', 'Invite');
    await above();
  },
  'a new appointment': async (w, above) => {
    // Unfolded the day is there already, and gets both pages.
    if (w.o.size[0] > 800) await w.click('.day-sheet .grow');
    else await w.day();
    await w.click('.knob.right .new');
    await above();
  },
};

/** Every field there is on this page of the settings, one after the other. */
const fields = async (w, name, high) => {
  // What is folded away isn't there.
  const next = (i) => w.page.evaluate((i) => {
    const all = [...document.querySelectorAll('.page:is(input, textarea, [contenteditable]), .page :is(input:not([type=file], [type=checkbox], [type=radio]), textarea, [contenteditable]:not([contenteditable=false]))')];
    const folded = (el) => { for (let e = el; e; e = e.parentElement) if (e.clientHeight < 2 && getComputedStyle(e).overflowY !== 'visible' && e !== el) return true; };
    const el = all.filter((e) => e.checkVisibility({ visibilityProperty: true, opacityProperty: true }) && e.getBoundingClientRect().height && !folded(e) && !e.disabled && !e.readOnly)[i];
    if (!el) return null;
    el.scrollIntoView({ block: 'center' });
    const b = el.getBoundingClientRect();
    return { says: el.ariaLabel || el.placeholder || el.className, x: b.x + Math.min(40, b.width / 2), y: b.y + Math.min(20, b.height / 2) };
  }, i);
  let i = 0;
  for (let at; (at = await next(i)); i++) {
    // What unfolds beside it may still move it.
    for (let n = 0; n < 4 && at && !(await has(w)); n++) {
      await w.wait(120 + n * 300);
      at = await next(i);
      await w.tap(at.x, at.y);
      await w.wait(80);
    }
    await above(w, `${name}, ${at.says}`, high);
    await w.page.evaluate(() => (document.activeElement?.blur(), postMessage({ keys: 0 }, '*')));
    await w.wait(500);
  }
  return i;
};

/** The pages with something to write in, and what one presses to get to it. */
const PAGES = [
  ['Accounts', ['.page .acc-head', 'Work'], ['.page .acc-ends button', 'More']],
  ['Away', ['.page .switch']],
  ['Senders'],
  ['Calendar', ['.page button', 'Subscribe to a calendar']],
  ['Encryption', ['.page .acc-ends button', 'Import…']],
  ['Assistant'],
];
const as = (size, shape) => ({ size, at: `?shape=${encodeURIComponent(JSON.stringify(shape))}` });
const NARROW = ['a small phone', 'a Duo, closed'];
const DAILY = ['the search', 'an answer', 'a long letter', 'something to do', 'a new appointment'];
const all = (name) => !!process.env.EVERY || NARROW.includes(name);
export default Object.entries(PHONES).flatMap(([name, [size, shape, high]]) => [
  ...Object.entries(places).filter(([what]) => all(name) || DAILY.includes(what)).map(([what, run]) => ({
    name: `${what} stays above the keyboard: ${name}`,
    with: as(size, shape),
    run: (w) => run(w, () => above(w, what, high)),
  })),
  ...(all(name) ? [{
    name: `every field in the settings stays above the keyboard: ${name}`,
    with: as(size, shape),
    async run(w) {
      await w.settings();
      for (const [page, ...presses] of PAGES) {
        await w.find('.row.set .who', page);
        await w.click('.row.set .who', page);
        await w.wait(700);
        for (const [selector, text] of presses) {
          await w.click(selector, text);
          await w.wait(500);
        }
        w.yes(await fields(w, page, high), `nothing to write in: ${page}`);
        if (size[0] < 800) await w.click('.knob.left .go-back'), await w.wait(500);
      }
    },
  }] : []),
]);
