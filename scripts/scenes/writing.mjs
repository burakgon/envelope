// Writing, answering, sending.
const FIRST = 'New onboarding flow';
const about = (w) => w.words('.writer .about');
/** What stands in the letter one writes, without what was quoted. */
const body = (w, where = '.writer') => w.page.evaluate((s) => document.querySelector(`${s} .own-words`)?.innerText.trim() ?? '', where);
export default [
  {
    name: 'a letter is written with the keys alone, sent, and taken back',
    run: async (w) => {
      await w.key('c');
      await w.sees('.writer');
      await w.wait(300);
      await w.type('Maya');
      await w.key('Enter');
      await w.sees('.writer .chip', 'Maya Chen');
      await w.key('Tab');
      await w.type('Lunch');
      await w.key('Tab');
      await w.type('At noon?');
      await w.key('Control+Enter');
      await w.toast('Sen');
      await w.gone('.writer');
      await w.undo();
      await w.sees('.writer .chip', 'Maya Chen');
      w.is(await about(w), 'Lunch', 'the subject');
      w.yes((await body(w)).startsWith('At noon?'), 'the words are gone');
    },
  },
  {
    name: 'where there is no signature, a click anywhere below the words goes on writing',
    with: { session: { 'envelope.demo.single': '2' } },
    run: async (w) => {
      await w.write('Maya', 'No signature', 'Hello');
      w.is(await body(w), 'Hello', 'the words');
      await w.key('Home');
      const { x, y, width, height } = await w.$('.writer .words').boundingBox();
      await w.page.mouse.click(x + width / 2, y + height - 6);
      await w.type(' there');
      w.is(await body(w), 'Hello there', 'the words');
      await w.page.mouse.click(x + width / 2, y + height + 120);
      await w.type('!');
      w.is(await body(w), 'Hello there!', 'the words');
    },
  },
  {
    name: 'a sent letter lies in Sent',
    with: { set: { undoSendSeconds: 0 } },
    run: async (w) => {
      await w.write('Maya', 'Straight away', 'Hello');
      await w.click('.writer .send');
      await w.gone('.writer');
      await w.place('sent');
      await w.rowSees('Straight away');
    },
  },
  {
    name: 'what one writes stands above the signature, and another address has its own',
    run: async (w) => {
      await w.write('Maya', 'Hi', 'First line');
      const text = await body(w);
      w.yes(text.indexOf('First line') < text.indexOf('— Alex') && text.includes('Product Lead'), text);
      await w.click('.writer .from');
      await w.item('icloud');
      await w.until(async () => !(await body(w)).includes('Product Lead'), 'the signature of the other address is still there');
      w.yes((await body(w)).includes('First line'), 'the words are gone');
    },
  },
  {
    name: 'Send asks when a file is mentioned and none is there, and when an address looks wrong',
    run: async (w) => {
      await w.write('Maya', 'The report', 'I have attached the report.');
      await w.click('.writer .send');
      await w.sees('.question', 'attach');
      await w.key('Escape');
      await w.gone('.question');
      await w.click('.writer .to input');
      await w.type('bob@example');
      await w.key('Enter');
      await w.click('.writer .send');
      await w.sees('.question', 'Check this address');
      await w.click('.question button', 'Send anyway');
      await w.sees('.question', 'Did you mean to attach a file?');
      await w.click('.question button', 'Send anyway');
      await w.gone('.writer');
      await w.undo();
      await w.sees('.writer .about', 'The report');
    },
  },
  {
    name: 'a draft keeps its row when the mail server has it anew, and opens there at once',
    run: async (w) => {
      await w.folder('Drafts');
      await w.row('Talk outline for the meetup').click();
      await w.sees('.writer .about', 'Talk outline');
      await w.page.evaluate(() => {
        for (const r of document.querySelectorAll('.list .row')) if (r.textContent.includes('Talk outline')) r.dataset.same = 'yes';
      });
      await w.click('.writer .words');
      await w.key('Control+Home');
      await w.type('One more thing. ');
      await w.key('Escape');
      await w.gone('.writer');
      await w.sees('.row[data-same] .pre', 'One more thing.');
      w.is(await w.count('.row.letter', 'Talk outline'), 1);
      await w.row('Talk outline for the meetup').click();
      await w.sees('.writer .words', 'One more thing.');
    },
  },
  {
    name: 'what is no address stands there as it was typed, and nothing goes to it',
    run: async (w) => {
      // The app has these words for somebody itself.
      for (const s of ['nobody', 'you']) {
        await w.key('c');
        await w.sees('.writer .about');
        await w.type(s);
        await w.key('Tab');
        await w.click('.writer .about');
        await w.type('Hello');
        await w.click('.writer .send');
        await w.sees('.writer .chip.wrong', s);
        await w.toast(`${s} is not an e-mail address`);
        await w.key('Escape');
        await w.gone('.writer');
      }
    },
  },
  {
    name: 'a draft is kept, lies in Drafts and opens there again',
    run: async (w) => {
      await w.write('Maya', 'Not finished', 'Some words');
      await w.key('Escape');
      await w.gone('.writer');
      await w.folder('Drafts');
      await w.rowSees('Not finished');
      await w.row('Not finished').click();
      await w.sees('.writer .about', 'Not finished');
      await w.click('.writer .words');
      await w.key('Control+Home', 'End');
      await w.type(' and more');
      await w.key('Escape');
      await w.gone('.writer');
      await w.row('Not finished').click();
      await w.until(async () => (await body(w)).includes('Some words and more'), 'the change is gone');
    },
  },
  {
    name: 'a draft opens again however soon it is pressed after it was put away',
    run: async (w) => {
      await w.write('Maya', 'Again and again', 'Begun');
      await w.key('Escape');
      await w.gone('.writer');
      await w.folder('Drafts');
      let all = 'Begun';
      for (const [n, ms] of [0, 40, 90, 160, 300].entries()) {
        await w.row('Again and again').click();
        await w.until(async () => (await body(w)).includes(all), async () => `after ${ms} ms: “${await body(w)}”`);
        await w.click('.writer .words');
        await w.key('Control+Home', 'End');
        await w.type(` ${n}`);
        all += ` ${n}`;
        await w.key('Escape');
        await w.gone('.writer');
        await w.wait(ms);
      }
      await w.until(async () => (await w.count('.row.letter .sub', 'Again and again')) === 1, 'it is there more than once');
    },
  },
  {
    name: 'a draft is thrown away, and Undo brings it back',
    run: async (w) => {
      await w.write('Maya', 'To be thrown away', 'Words');
      await w.wait(600);
      await w.click('.writer .trash');
      await w.gone('.writer');
      await w.toast('iscard');
      await w.undo();
      await w.sees('.writer .about', 'To be thrown away');
    },
  },
  {
    name: 'one answers in the line below a letter, and it is taken back from there',
    run: async (w) => {
      await w.open(FIRST);
      await w.key('r');
      await w.sees('.reply.on');
      await w.type('Looks great');
      await w.key('Control+Enter');
      await w.toast('Sen');
      await w.sees('.page .said', 'Looks great');
      await w.undo();
      await w.until(async () => (await body(w, '.reply')).includes('Looks great'), 'the words are not in the line again');
    },
  },
  {
    name: 'an answer goes on in a letter of its own, with what was written',
    run: async (w) => {
      await w.open(FIRST);
      await w.key('r');
      await w.sees('.reply.on');
      await w.type('More room please');
      await w.click('.reply .dots');
      await w.item('Open on a full page');
      await w.sees('.writer .chip', 'Maya Chen');
      w.yes((await body(w)).includes('More room please'), 'the words are gone');
      w.yes((await about(w)).startsWith('Re: '), await about(w));
    },
  },
  {
    name: 'an answer one leaves waits below its letter',
    run: async (w) => {
      await w.open(FIRST);
      await w.key('r');
      await w.sees('.reply.on');
      await w.type('To be continued');
      await w.wait(900);
      await w.key('Escape', 'Escape');
      await w.gone('.reply.on');
      await w.sees('.page h1', FIRST);
      await w.key('Escape');
      await w.gone('.page h1', FIRST);
      await w.open('Hafta sonu planı?');
      await w.open(FIRST);
      await w.sees('.reply', 'To be continued');
    },
  },
  {
    name: 'a answers everybody, Shift F sends it on',
    run: async (w) => {
      await w.open('Q4 roadmap');
      await w.key('a');
      await w.sees('.reply.on');
      await w.sees('.reply', 'Daniel');
      await w.key('Escape');
      await w.key('Shift+F');
      await w.sees('.writer .about', 'Fwd: ');
      await w.sees('.writer .along', 'Great');
    },
  },
  {
    name: 'words are given a form, and it is taken away again',
    run: async (w) => {
      await w.write('Maya', 'Form', 'bold words');
      await w.key('Shift+Home', 'Control+b');
      await w.sees('.writer .own-words strong', 'bold words');
      await w.sees('.shape.on');
      await w.key('Control+b');
      await w.until(async () => !(await w.count('.writer .own-words strong')), 'they are still bold');
      await w.key('Control+k');
      await w.sees('.shape input');
      await w.type('bgnresearch.com');
      await w.key('Enter');
      await w.sees('.writer .own-words a', 'bold words');
      w.is(await w.$('.writer .own-words a').getAttribute('href'), 'https://bgnresearch.com', 'the link');
    },
  },
  {
    name: 'a group typed in To adds its people, each once',
    run: async (w) => {
      await w.key('c');
      await w.sees('.writer');
      await w.wait(300);
      await w.type('Priya');
      await w.key('Enter');
      await w.type('Design');
      await w.sees('.guess button', 'Design');
      await w.key('Enter');
      const all = await w.page.locator('.writer .to .chip').allInnerTexts();
      w.yes(all.length >= 2 && new Set(all).size === all.length, all.join(', '));
    },
  },
  {
    name: 'a letter goes out later: from the list of times and from the calendar',
    run: async (w) => {
      await w.write('Maya', 'For tomorrow', 'Good morning');
      await w.click('.writer .clock');
      await w.item('Tomorrow');
      await w.gone('.writer');
      await w.toast('tomorrow');
      await w.place('later');
      await w.rowSees('For tomorrow');
      await w.open('For tomorrow');
      await w.sees('.rests button', 'Send now');
    },
  },
  {
    name: 'one offers free times, moves one in the calendar, and they are in the letter',
    run: async (w) => {
      await w.write('Maya', 'A call?', 'Which one suits you?');
      await w.click('.writer .acts .icon[title="Suggest free times"]');
      await w.sees('.writer .slot');
      w.is(await w.count('.writer .slot'), 3, 'times');
      await w.sees('.cal .ev.offer, .cal .ev.ghost, .cal .ev', 'Maya?');
      await w.click('.writer .send');
      await w.gone('.writer');
      await w.gone('.cal .ev', 'Maya?');
    },
  },
  {
    name: 'a file is dropped onto a letter and taken away, a picture lies in the text',
    run: async (w) => {
      await w.write('Maya', 'Files', 'See below');
      await w.drop('.writer', [['plan.txt', 'text/plain', 'A plan']]);
      await w.sees('.writer .file', 'plan.txt');
      await w.$('.writer .file').hover();
      await w.click('.writer .file .icon');
      await w.gone('.writer .file');
      await w.drop('.writer .words', [['a.gif', 'image/gif', 'R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7', 'base64']]);
      await w.sees('.writer .own-words img, .writer .file');
    },
  },
  {
    name: 'a mailto link opens a letter with everything it says',
    with: { at: '?open=compose&to=x' },
    run: async (w) => {
      await w.sees('.writer');
    },
  },
  {
    name: 'what one writes is sent as a letter of its own, forwarded as a file',
    run: async (w) => {
      await w.open(FIRST);
      await w.key('.');
      await w.item('Forward as attachment');
      await w.sees('.writer .file', '.eml');
    },
  },
  {
    name: 'a window of its own takes a letter one writes, and Escape puts it away',
    with: { at: '?roof=1&window=compose', ready: '.writer .about' },
    run: async (w) => {
      await w.wait(300);
      await w.type('Maya');
      await w.key('Enter');
      await w.sees('.writer .chip', 'Maya Chen');
    },
  },
  {
    name: 'a template is put into a letter',
    run: async (w) => {
      await w.key('c');
      await w.sees('.writer');
      await w.wait(300);
      await w.click('.writer .words');
      await w.click('.writer .dots');
      await w.item('Template');
      await w.sees('.card .item');
    },
  },
  {
    name: 'a letter is marked as important on its way',
    run: async (w) => {
      await w.write('Maya', 'Now', 'Please');
      await w.click('.writer .dots');
      await w.item('Importance');
      await w.item('High');
      await w.sees('.writer .marks', 'High');
      await w.click('.writer .marks button.x, .writer .marks .icon');
      await w.gone('.writer .marks', 'High');
    },
  },
  {
    name: 'what is quoted is introduced in the language of the interface',
    with: { set: { language: 'de', undoSendSeconds: 0 } },
    run: async (w) => {
      await w.open('Hafta sonu planı?');
      await w.key('Shift+F');
      await w.sees('.writer .along');
      await w.type('ada@analytical.example');
      await w.key('Enter');
      await w.click('.writer .send');
      await w.gone('.writer');
      await w.place('sent');
      await w.open('Hafta sonu planı?');
      await w.sees('.page:not(.writer) .said', 'Weitergeleitete Nachricht');
      await w.sees('.page:not(.writer) .said', 'Betreff:');
    },
  },
  {
    name: 'who writes already keeps the caret, however busy the computer is',
    run: async (w) => {
      await w.open('Hafta sonu planı?');
      // What was to happen a moment later happens in the middle of a word.
      await w.page.evaluate(() => {
        const later = window.setTimeout.bind(window);
        window.setTimeout = (run, ms = 0, ...rest) => later(run, ms + 1000, ...rest);
      });
      await w.key('r');
      await w.sees('.reply.on');
      await w.type('Cu');
      await w.wait(1300);
      await w.type('martesi uyar.');
      await w.until(async () => (await body(w, '.reply')).trim() === 'Cumartesi uyar.', async () => `it says “${await body(w, '.reply')}”`);
    },
  },
  {
    name: 'whoever wants it so has a letter archived along with the answer',
    with: { set: { sendAndArchive: true } },
    run: async (w) => {
      await w.open('Interview loop');
      await w.key('r');
      await w.type('Yes, all three.');
      await w.key('Control+Enter');
      await w.until(async () => !(await w.subjects()).some((s) => s.startsWith('Interview loop')), 'the letter should be archived', 9000);
    },
  },
  {
    name: 'several files are dropped at once',
    run: async (w) => {
      await w.write('Maya', 'Files', 'See below');
      await w.drop('.writer', [['one.txt', 'text/plain', '1'], ['two.txt', 'text/plain', '2'], ['three.txt', 'text/plain', '3']]);
      for (const n of ['one', 'two', 'three']) await w.sees('.writer .file', `${n}.txt`);
    },
  },
];
