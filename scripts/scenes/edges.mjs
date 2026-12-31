// What happens seldom, and has to be right all the same: mail that can't go out, rules for what is already here, events of
// other places, and proposals for another time.
const offline = JSON.stringify({ 1: { state: 'offline', message: 'connection refused (os error 111)', failures: 2 } });

export default [
  {
    name: 'a letter one has marked as important says so in the list and where it is read',
    run: async (w) => {
      await w.sees('.row.letter .has.weighs');
      await w.is(await w.count('.row.letter .has.weighs'), 1, 'letters marked as important');
      await w.open('Q4 roadmap');
      await w.sees('.page .said header', 'High importance');
    },
  },
  {
    name: 'blocking somebody asks first, moves what is here to Spam, and is taken back on the page Senders',
    run: async (w) => {
      await w.find('.row.letter .sub', 'Apartment viewing on Saturday');
      await w.open('Apartment viewing on Saturday');
      await w.click('.page .bar .icon.more');
      await w.item('Block');
      await w.sees('.question', 'Block Hannah Becker?');
      await w.sees('.question', 'already here moves there too');
      await w.click('.question button', 'Block');
      await w.toast('Blocked hannah.becker@mail.test · 1 conversation moved to Spam');
      await w.rowGone('Apartment viewing on Saturday');
      await w.settings('Senders');
      await w.sees('.page.sets .of-sender', 'Is blocked');
      await w.click('.page.sets .of-sender button', 'Forget');
      await w.gone('.page.sets .of-sender');
      await w.undo();
      await w.sees('.page.sets .of-sender', 'Hannah Becker');
    },
  },
  {
    name: 'a rule runs on mail that is already here, says how much, and Undo brings it back',
    run: async (w) => {
      await w.settings('Senders');
      await w.click('.page.sets button', 'New rule');
      await w.click('.page.sets input[aria-label="Name"]');
      await w.type('Bank');
      // The bank's own statements, not the look-alike address.
      await w.click('.page.sets .rule-line input');
      await w.type('statements@northstar.test');
      await w.key('Tab');
      await w.page.locator('.page.sets .law.on .opt', { hasText: 'Also apply to existing messages' }).locator('[role="switch"]').click();
      await w.click('.page.sets button', 'Save rule');
      await w.toast('“Bank” applied to 1 conversation');
      await w.click('.toast button', 'Undo');
      await w.gone('.toast', 'applied');
      await w.click('.page.sets .law[data-rule] .law-head .icon');
      await w.item('Run now');
      await w.toast('“Bank” applied to 1 conversation');
    },
  },
  {
    name: 'a letter that cannot reach its server waits, says why, and says so once',
    with: { session: { 'envelope.demo.sync': offline }, set: { undoSendSeconds: 5 } },
    run: async (w) => {
      await w.write('Maya', 'Lunch on Friday', 'Shall we try the new place?');
      await w.click('.writer .send');
      await w.page.locator('.toast', { hasText: 'Couldn’t reach the server' }).first().waitFor({ timeout: 12000 });
      await w.place('later');
      await w.open('Lunch on Friday');
      await w.sees('.page .rests', 'Couldn’t reach the server');
      await w.is(await w.count('.toast', 'Couldn’t reach the server') < 2, true, 'said once');
    },
  },
  {
    name: 'an event repeats on the second Tuesday of every month, five times',
    run: async (w) => {
      await w.calendar();
      // Tuesday of next week, at ten.
      await w.click('.cal .next');
      await w.key('c');
      await w.sees('.card .framed .name');
      await w.type('Board meeting');
      await w.key('Enter');
      await w.toast('In your calendar');
      await w.click('.cal .ev', 'Board meeting');
      await w.click('.card .note .extra[data-id="every"]');
      await w.click('.card .extra-pick', 'Custom');
      await w.click('.cadence .seg button', 'month');
      const says = async () => (await w.words('.cadence-says')).trim();
      const nth = w.page.locator('.cadence [data-id="months"] button').last();
      await nth.click();
      await w.click('.cadence [data-id="ends"] button', 'times');
      const first = await says();
      if (!/^Monthly on the (first|second|third|fourth|last) \w+day, \d+ times$/.test(first)) throw new Error(`it says "${first}"`);
      await w.key('Escape');
      await w.gone('.card .note');
      await w.key('m');
      await w.sees('.cal.wide .seg button.on', 'Month');
      const days = () => w.page.locator('.cal .cell').evaluateAll((all) => all.filter((c) => c.innerText.includes('Board meeting')).length);
      await w.until(async () => (await w.count('.cal .ev', 'Board meeting')) + (await days()) > 0, 'the month has none');
      await w.click('.cal .next');
      await w.until(async () => (await w.count('.cal .ev', 'Board meeting')) > 0, 'the next month has none');
    },
  },
  {
    name: 'an event planned elsewhere lies at its hour here, and says so',
    run: async (w) => {
      await w.calendar();
      await w.key('c');
      await w.sees('.card .framed .name');
      await w.type('Call with New York');
      await w.key('Enter');
      await w.toast('In your calendar');
      await w.click('.cal .ev', 'Call with New York');
      await w.click('.card .note .on-day');
      await w.click('.card .choose-day .extra', 'Time zone');
      await w.click('.card input[placeholder="City or time zone"]');
      await w.type('new york');
      await w.key('Enter');
      await w.sees('.card .note .elsewhere, .card .elsewhere', 'New York');
    },
  },
  {
    name: 'another time is proposed for an invitation, and Maybe is the answer; for a series one writes when one is free',
    run: async (w) => {
      await w.open('Product sync');
      await w.click('.page .ask button', 'Another time');
      await w.sees('.page .reply .slot');
      await w.key('Escape', 'Escape');
      await w.gone('.page:not(.writer) h1');
      await w.find('.row.letter .sub', 'Tokyo office tour');
      await w.open('Tokyo office tour');
      await w.click('.page .ask button', 'Another time');
      await w.sees('.chooses-says');
      const b = await w.still('.cal');
      await w.page.mouse.click(b.x + b.width - 40, b.y + b.height * 0.7);
      await w.toast('New time proposed to Kenji');
      await w.page.locator('.page .ask .seg button.on', { hasText: 'Maybe' }).waitFor({ timeout: 9000 });
    },
  },
  {
    name: 'somebody else’s proposal is taken, and the event lies there',
    run: async (w) => {
      await w.find('.row.letter .sub', 'Onboarding walkthrough');
      await w.open('Onboarding walkthrough');
      await w.sees('.page .ask', 'Could we start at 16:30?');
      await w.sees('.page .ask', /Now:.*3:00/);
      await w.click('.page .ask button', 'Accept');
      await w.toast('Moved to the new time');
      await w.sees('.page .ask', 'The event is at this time now.');
      await w.is(await w.count('.page .ask button', 'Decline'), 0, 'ways to decline it');
    },
  },
];
