// Phones that fold, and those with their clock at the side: what lies where in every position, and that nobody loses what
// they do when they fold or unfold one. What the phone would say of itself is said here (`?shape=`, and on the way from one
// position to the next as a message: src/lib/stores/shape.svelte.ts). The sizes are those of the phones.

const DUO = { top: 0, right: 84, bottom: 34, left: 0, bar: 'right', bends: true };
const inside = [{ x: 455, y: 0, w: 40, h: 669 }];
const across = [{ x: 0, y: 455, w: 669, h: 40 }];
const down = (h, ...at) => at.map((x) => ({ x, y: 0, w: 0, h }));
/** Its size, and what it says of itself. */
export const PHONES = {
  'a Duo, closed': [[466, 678], { ...DUO, under: 174, angle: 0 }],
  'a Duo, open': [[951, 669], { ...DUO, under: 124, folds: inside, angle: 180 }],
  'a Duo, half open': [[951, 669], { ...DUO, under: 124, folds: inside, half: true, angle: 102 }],
  'a Duo, on the table': [[669, 951], { top: 82, right: 0, bottom: 34, left: 0, bends: true, folds: across, half: true, angle: 102 }],
  'a Fold, closed': [[411, 960], { top: 40, right: 0, bottom: 24, left: 0, bends: true, angle: 0 }],
  'a Fold, open': [[830, 750], { top: 36, right: 0, bottom: 24, left: 0, folds: down(750, 415), angle: 180 }],
  'a phone with two folds': [[1080, 790], { top: 36, right: 0, bottom: 24, left: 0, folds: down(790, 360, 720), angle: 180 }],
  'a phone held sideways': [[852, 393], { top: 0, right: 59, bottom: 21, left: 59 }],
};
export const as = (name) => ({ size: PHONES[name][0], at: `?shape=${encodeURIComponent(JSON.stringify(PHONES[name][1]))}` });
/** It is folded or unfolded, with all that one has open. */
const turns = async (w, name) => {
  const [size, shape] = PHONES[name];
  await w.page.setViewportSize({ width: size[0], height: size[1] });
  await w.page.evaluate((shape) => postMessage({ shape }), shape);
  await w.wait(900);
};
export const two = (name) => /, open|half|two/.test(name);

/** What one can press and what one reads keeps off the clock, off the bar at the foot and off a fold that isn't flat. */
const free = (w, name, what) =>
  w.page.evaluate(({ shape, W, H, what }) => {
    const taken = [];
    // It stands in the middle of its column. A card comes out of the drops there, and may come as near as they are.
    if (shape.bar) taken.push(['the clock', W - shape.right + 14, 0, W, shape.under]);
    if (shape.half) for (const f of shape.folds) taken.push(['the fold', f.x + 2, f.y + 2, f.x + f.w - 2, f.y + f.h - 2]);
    const bad = [];
    for (const el of document.querySelectorAll('.phone button, .phone input, .phone h1, .phone .title')) {
      if (el.closest('[inert], [aria-hidden=true]') || !el.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
      const r = el.getBoundingClientRect();
      const top = document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2);
      if (!r.width || !top || !el.contains(top)) continue;
      // The hours go on under it, as a page does that one scrolls.
      if (el.closest('.cal .field, .cal .long')) continue;
      for (const [of, x, y, x2, y2] of taken) if (r.left < x2 && r.right > x && r.top < y2 && r.bottom > y) bad.push(`${of} is above ${el.className || el.tagName} (${what})`);
    }
    if (bad.length) throw new Error([...new Set(bad)].slice(0, 6).join('\n'));
  }, { shape: PHONES[name][1], W: PHONES[name][0][0], H: PHONES[name][0][1], what });
const looks = async (w, name, what) => {
  await w.look(what);
  await free(w, name, what);
};
const middle = async (w, selector) => {
  const b = await w.page.locator(selector).filter({ visible: true }).first().boundingBox();
  return [b.x + b.width / 2, b.y + b.height / 2];
};
/** A letter somebody wrote, by its subject. */
const opens = async (w, subject) => {
  await w.click('.row.letter .sub', subject);
  await w.sees('.page:not(.writer) h1', subject);
  await w.still('.page:not(.writer) h1');
};

export default [
  // ---------- What everything looks like ----------
  ...Object.keys(PHONES).map((name) => ({
    name: `folds: ${name}: a letter, the calendar, the places and the settings`,
    with: as(name),
    async run(w) {
      await looks(w, name, 'the inbox');
      const [, second] = await w.subjects();
      await opens(w, second);
      await looks(w, name, 'a letter');
      if (two(name)) {
        // Beside it is the list, and a letter goes away on its own page.
        const [x] = await middle(w, '.page:not(.writer) h1');
        w.yes((await middle(w, '.row.letter .sub'))[0] < x, 'the list is not beside the letter');
        await w.click('.page:not(.writer) .close');
      } else await w.click('.knob.left .go-back');
      await w.gone('.page:not(.writer) h1');
      await w.click('.knob.left .places');
      await w.sees('.places-menu .item');
      await looks(w, name, 'the places');
      await w.key('Escape');
      await w.gone('.places-menu');
      await w.settings();
      await looks(w, name, 'the settings');
      // Out again, first by its button and then by pulling it away.
      await w.click('.head .way-out');
      await w.sees('.head .title', 'Inbox');
      await w.settings();
      const l = await w.page.locator('.list').boundingBox();
      await w.drag([l.x + 60, l.y + 150], [l.x + 210, l.y + 156], 200);
      await w.sees('.head .title', 'Inbox');
      await w.rests();
    },
  })),

  // ---------- What stays when one folds or unfolds it ----------
  {
    name: 'folds: a letter stays open when the phone is unfolded, with the list beside it, and when it is shut again',
    with: as('a Duo, closed'),
    async run(w) {
      const [, second] = await w.subjects();
      await opens(w, second);
      await turns(w, 'a Duo, open');
      await w.sees('.page:not(.writer) h1', second);
      const [x] = await middle(w, '.page:not(.writer) h1');
      w.yes(x > 475, `the letter is at ${x}`);
      await w.sees('.row.letter .sub', second);
      // Another one takes its place, and the list stays where it is.
      const [first] = await w.subjects();
      await opens(w, first);
      await turns(w, 'a Duo, half open');
      await w.sees('.page:not(.writer) h1', first);
      await free(w, 'a Duo, half open', 'half open');
      await turns(w, 'a Duo, closed');
      await w.sees('.page:not(.writer) h1', first);
      await w.click('.knob.left .go-back');
      await w.gone('.page:not(.writer) h1');
      await w.sees('.row.letter .sub', first);
    },
  },
  {
    name: 'folds: what one writes is still there after folding, and so is the keyboard’s place',
    with: as('a Fold, open'),
    async run(w) {
      await w.write('maya', 'Lunch', 'At noon');
      await turns(w, 'a Fold, closed');
      await w.sees('.writer .about');
      await w.type(', by the river');
      w.yes((await w.words('.writer .words')).startsWith('At noon, by the river'), 'the text is gone');
      await turns(w, 'a Fold, open');
      w.yes((await w.words('.writer .words')).startsWith('At noon, by the river'), 'the text is gone, unfolded again');
      await looks(w, 'a Fold, open', 'writing');
    },
  },
  ...['a Fold, open', 'a Duo, closed'].map((name) => ({
    name: `folds: ${name}: a question goes along with its button when the keyboard goes`,
    with: as(name),
    async run(w) {
      const keys = (high) => w.page.evaluate((keys) => postMessage({ keys }), high);
      await w.write('maya', '', 'At noon');
      const foot = (await w.still('.knob.right .send')).y;
      await keys(300);
      await w.until(async () => (await w.box('.knob.right .send')).y < foot - 200, 'the buttons stay below the keyboard');
      await w.click('.knob.right .send');
      await w.sees('.question .asks-what', 'without a subject');
      await w.still('.question');
      const [, button] = await middle(w, '.kept.send');
      const [, question] = await middle(w, '.question');
      await keys(0);
      await w.until(async () => Math.abs((await w.box('.kept.send')).y - foot) < 1, 'the button stays where the keyboard was');
      const [[, b], [, q]] = [await middle(w, '.kept.send'), await middle(w, '.question')];
      w.yes(Math.abs(b - button - (q - question)) < 2, `the button went ${b - button} down, the question ${q - question}`);
      await looks(w, name, 'the question');
    },
  })),
  {
    name: 'folds: unfolded, the day lies on the free page until something is opened there',
    with: as('a Duo, open'),
    async run(w) {
      const onIt = () => w.page.evaluate(() => { const r = document.querySelector('.day-sheet')?.getBoundingClientRect(); return !!r && r.left > 400 && r.width > 300 && r.height > 400; });
      w.yes(await onIt(), 'the day is not there');
      const [first] = await w.subjects();
      await opens(w, first);
      await w.wait(500);
      w.yes(!(await onIt()), 'the day lies over the letter');
      await w.click('.page:not(.writer) .close');
      await w.gone('.page:not(.writer) h1');
      await w.wait(500);
      w.yes(await onIt(), 'the day did not come back');
    },
  },
  {
    name: 'folds: half open on the table the mail is above the fold and the day below it',
    with: as('a Duo, on the table'),
    async run(w) {
      const day = await w.page.locator('.day-sheet').boundingBox();
      w.yes(day.y >= 470 && day.height > 300, `the day is at ${day.y}`);
      const [first] = await w.subjects();
      await opens(w, first);
      const [, y] = await middle(w, '.page:not(.writer) h1');
      w.yes(y < 455, `the letter is at ${y}`);
    },
  },
  {
    name: 'folds: where the clock is at the side the buttons stand below it, in the order they have at the foot',
    with: as('a Duo, closed'),
    async run(w) {
      const at = [await middle(w, '.knob.left .places'), await middle(w, '.next-up'), await middle(w, '.knob.right .write')];
      w.yes(at.every(([x]) => x > 382), `not at the side: ${at}`);
      w.yes(at[0][1] > 174 && at[0][1] < at[1][1] && at[1][1] < at[2][1], `not in their order: ${at}`);
      // And the day comes out of it to the side.
      await w.day();
      await looks(w, 'a Duo, closed', 'the day');
      await w.mail();
    },
  },
];
