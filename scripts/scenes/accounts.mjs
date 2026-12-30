// Accounts: adding one, what goes wrong with one, its calendar, and an address of its own.
const more = '.joins';
const adds = async (w) => {
  await w.click('.lens');
  await w.item('Add account');
  await w.sees(`${more} input[type="email"]`);
  await w.still(`${more} input[type="email"]`);
};
const address = async (w, words) => {
  await w.click(`${more} input[type="email"]`);
  await w.key('Control+a');
  await w.type(words);
  await w.key('Enter');
};
const field = (w, name) => w.page.locator(`.page input[aria-label="${name}"]`).filter({ visible: true });
/** The page of one of the accounts. */
const account = async (w, name) => {
  await w.settings('Accounts');
  await w.click('.acc-head', name);
  await w.sees('.acc.on input[aria-label="Account name"]');
  await w.wait(300);
};
const trouble = (states) => ({ 'envelope.demo.sync': JSON.stringify(states) });
export default [
  {
    name: 'each provider is asked for in the way it wants',
    run: async (w) => {
      await adds(w);
      await address(w, 'someone@icloud.com');
      await w.sees(`${more} .adding-says`, 'app-specific password');
      await w.click(`${more} .icon[aria-label="Clear"]`);
      await address(w, 'someone@gmail.com');
      await w.sees(`${more} button`, 'Sign in with Google');
      await w.click(`${more} button`, 'Use an app password');
      await w.sees(`${more} input[type="password"]`);
      await w.click(`${more} button`, 'Sign in with Google');
      await w.gone(`${more} input[type="password"]`);
      w.is(await field(w, 'E-mail').inputValue(), 'someone@gmail.com', 'the address');
      await w.click(`${more} .icon[aria-label="Clear"]`);
      await address(w, 'someone@ik.me');
      await w.sees(`${more} .adding-part`, 'Calendar and contacts');
      await field(w, 'Password').first().fill('a device password');
      await field(w, 'User name').fill('AB12345');
      await w.click(`${more} button`, 'Add account');
      await w.sees(`${more} .says-no`, 'Enter both the user name and the password');
      await field(w, 'User name').fill('');
      await w.click(`${more} button`, 'Add account');
      await w.sees(`${more} .says-no`, 'disabled in the demo');
    },
  },
  {
    name: 'what one has typed for one provider is not kept for the next',
    run: async (w) => {
      await adds(w);
      await address(w, 'someone@icloud.com');
      await field(w, 'Password').fill('an-app-password');
      await w.click(`${more} .icon[aria-label="Clear"]`);
      await address(w, 'me@example.org');
      w.is(await field(w, 'Password').inputValue(), '', 'the password');
      await w.click(`${more} button`, 'Server settings');
      const server = await field(w, 'Incoming (IMAP)').inputValue();
      w.yes(!server.includes('icloud'), `the server is still ${server}`);
      await field(w, 'Incoming (IMAP)').fill('mail.example.org');
      await field(w, 'Password').fill('x');
      await w.wait(700);
      w.is(await field(w, 'Incoming (IMAP)').inputValue(), 'mail.example.org', 'the server one has typed');
    },
  },
  {
    name: 'an account another mail program knows is offered with its servers',
    run: async (w) => {
      await adds(w);
      await w.click(`${more} .knows-of button`, 'alex.morgan@posteo.test');
      await w.sees(`${more} .adding-says`, 'Thunderbird');
      w.is(await field(w, 'E-mail').inputValue(), 'alex.morgan@posteo.test', 'the address');
      w.is(await field(w, 'Your name').inputValue(), 'Alex Morgan', 'the name');
      await w.click(`${more} button`, 'Server settings');
      w.is(await field(w, 'Incoming (IMAP)').inputValue(), 'imap.posteo.test', 'the server');
    },
  },
  {
    name: 'which password a provider wants is said in the language of the interface',
    with: { lang: 'tr-TR' },
    run: async (w) => {
      await w.click('.lens');
      await w.item('Hesap ekle');
      for (const [whose, words] of [['someone@ik.me', 'cihaz parolası'], ['someone@yahoo.com', 'uygulama parolası']]) {
        await address(w, whose);
        await w.sees(`${more} .adding-says`, words);
        await w.click(`${more} .address .icon`);
      }
    },
  },
  {
    name: 'an account goes only after a question, and Escape says no',
    run: async (w) => {
      await account(w, 'Personal');
      await w.click('.acc.on .acc-ends button', 'Remove account');
      await w.sees('.question');
      await w.key('Escape');
      await w.gone('.question');
      await w.sees('.acc.on');
      await w.click('.acc.on .acc-ends button', 'Remove account');
      await w.click('.question button', 'Remove');
      await w.gone('.acc-head', 'Personal');
    },
  },
  {
    name: 'the accounts’ menu says who has to sign in again and which server cannot be reached',
    with: { session: trouble({ 1: { state: 'offline', message: 'connection refused (os error 111)', failures: 4 }, 2: { state: 'authError', message: 'Invalid credentials' } }) },
    run: async (w) => {
      await w.click('.lens');
      await w.sees('.card', 'Sign in again');
      await w.click('.card button', 'Sign in again');
      await w.sees('.question input[type="password"], .card input[type="password"], .page input[type="password"]');
      await w.type('hunter2');
      await w.key('Enter');
      await w.toast('Signed in again');
      // The menu one came from folds away as well.
      await w.gone('.card');
      await w.click('.lens');
      await w.sees('.card', 'Can’t reach its server');
      await w.gone('.card', 'Sign in again');
      await w.item('Details');
      await w.sees('.question', 'connection refused');
      await w.click('.question button', 'Retry');
      await w.toast('Trying Work again');
    },
  },
  {
    name: 'mail that is still coming is counted where the accounts are',
    with: { session: { 'envelope.demo.single': '1', ...trouble({ 1: { state: 'syncing', folder: 'All Mail', progress: null, fetched: 8400, total: 21595 } }) } },
    run: async (w) => {
      await w.click('.lens');
      await w.sees('.card', 'Syncing 38%');
    },
  },
  {
    name: 'an empty inbox whose mail is on its way says so, not that one is through',
    with: { ready: '.empty b', session: { 'envelope.demo.single': '1', 'envelope.demo.new': '1', ...trouble({ 1: { state: 'syncing', folder: 'All Mail', progress: null, fetched: 1250, total: 21595 } }) } },
    run: async (w) => {
      await w.sees('.empty', '1,250 of 21,595');
      await w.sees('.empty .far');
      w.yes(!(await w.words('.empty')).includes('caught up'), 'it says that one is through');
    },
  },
  {
    name: 'an empty inbox that waits for a password says so',
    with: { ready: '.empty b', session: { 'envelope.demo.single': '2', 'envelope.demo.new': '2', ...trouble({ 2: { state: 'authError', message: 'Invalid credentials' } }) } },
    run: async (w) => {
      await w.sees('.empty', 'isn’t here yet');
      await w.click('.empty button', 'Sign in');
      await w.sees('input[type="password"]');
    },
  },
  {
    name: 'a calendar an app password leaves out is brought by Google’s sign-in',
    with: { session: { 'envelope.demo.appPassword': '1' } },
    run: async (w) => {
      await w.calendar();
      await w.click('.cal .which');
      await w.click('.card button', 'Connect its calendar');
      await w.toast('Work signs in with Google now');
    },
  },
  {
    name: 'a calendar with a user name of its own is connected from where it is missing',
    with: { session: { 'envelope.demo.ownCalendar': '2' } },
    run: async (w) => {
      await w.calendar();
      await w.click('.cal .which');
      await w.click('.card button', 'Connect its calendar');
      await w.sees('.page.sets h1', 'Accounts');
      const user = field(w, 'User name');
      await user.waitFor();
      w.is([await user.inputValue(), await user.getAttribute('placeholder')], ['', 'AB12345'], 'the user name');
      await user.fill('AB12345');
      await field(w, 'Password').fill('the wrong one');
      await w.key('Enter');
      await w.sees('.acc.on', 'didn’t accept this user name and password');
      await field(w, 'Password').fill('the right one');
      await w.key('Enter');
      await w.toast('are on their way');
    },
  },
  {
    name: 'a calendar server that refuses is said until one has signed in again',
    with: { session: { 'envelope.demo.ownCalendar': '-2' } },
    run: async (w) => {
      await w.calendar();
      await w.click('.cal .which');
      await w.click('.card button', 'Sign in again');
      await w.sees('.page.sets h1', 'Accounts');
      const user = field(w, 'User name');
      await user.waitFor();
      w.is(await user.inputValue(), 'AB12345', 'the user name');
      await field(w, 'Password').fill('the right one');
      await w.key('Enter');
      await w.toast('are on their way');
      await w.calendar();
      await w.click('.cal .which');
      await w.gone('.card button', 'Sign in again');
    },
  },
  {
    name: 'a shared mailbox opens with one’s own account at Microsoft 365',
    with: { session: { 'envelope.demo.microsoft': '1' } },
    run: async (w) => {
      await adds(w);
      await w.click(`${more} button`, 'Shared mailbox');
      const shared = w.page.locator(`${more} input`).filter({ visible: true }).first();
      const asks = async (whose) => (await shared.fill(whose), await w.key('Enter'));
      await asks('alex.morgan@icloud.com');
      await w.sees(`${more} .says-no`, 'already in Envelope');
      await asks('nobody@lumen.example');
      await w.sees(more, 'Microsoft asks you once');
      await w.click(`${more} button`, 'Continue at Microsoft');
      await w.sees(`${more} .says-no`, 'There is no mailbox nobody@lumen.example');
      await asks('closed@lumen.example');
      await w.sees(`${more} .says-no`, 'may not open closed@lumen.example');
      await asks('info@lumen.example');
      await w.sees('.acc-head', 'info@lumen.example');
    },
  },
  {
    name: 'an address of its own at Microsoft 365 says which one people will see',
    with: { session: { 'envelope.demo.microsoft': '1' } },
    run: async (w) => {
      await account(w, 'Work');
      await field(w, 'Add alias').fill('hello@lumen.example');
      await w.key('Enter');
      await w.sees('.acc.on .writes-from', 'hello@lumen.example');
      await w.key('Escape');
      await w.key('c');
      await w.click('.writer .from');
      await w.item('hello@lumen.example');
      await w.sees('.writer', 'Microsoft sends this from');
    },
  },
  {
    name: 'a wrong server is caught before it is kept',
    run: async (w) => {
      await account(w, 'Personal');
      await w.click('.acc.on .acc-ends button', 'More');
      const host = field(w, 'Incoming (IMAP)');
      await host.waitFor();
      const was = await host.inputValue();
      await host.fill('imap.wrong.example');
      await w.click('.acc.on button', /^Connect$/);
      await w.sees('.acc.on', 'Could not connect');
      await w.sees('.acc.on button', 'Save anyway');
      // As it was there is nothing to try. Another password is.
      await host.fill(was);
      await w.until(() => w.page.evaluate(() => document.querySelector('.of-servers > .given').inert), 'it still wants to connect');
      await field(w, 'New password').fill('another one');
      await w.click('.acc.on button', /^Connect$/);
      await w.toast('Envelope signed in to the servers');
    },
  },
];
