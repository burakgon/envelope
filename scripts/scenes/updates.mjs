// A newer version: how one hears of it, how one gets it, and that nothing is lost on the way.
const release = (w) => w.page.evaluate(() => sessionStorage.getItem('envelope.demo.release'));
const is = (w, kind) => w.until(async () => (await release(w)) === kind, async () => `it is ${await release(w)}, not ${kind}`);
/** The backend asks whether it may start the new version now, while nobody is here. */
const asked = async (w) => {
  await w.page.evaluate(() => window.dispatchEvent(new Event('envelope:restart-asked')));
  await w.wait(300);
  return release(w);
};
const comes = (kind) => ({ session: { 'envelope.demo.release': kind } });
export default [
  {
    name: 'a version Envelope cannot install is said at the bottom, and can be put away',
    with: comes('page'),
    run: async (w) => {
      await w.settings('About', 'Envelope');
      await w.sees('.page.sets', 'Envelope 9.0.0 is available');
      await w.sees('.page.sets button', 'Download');
      await w.key('Escape');
      await w.sees('.side .anew', 'Envelope 9.0.0');
      await w.click('.side .anew .icon[aria-label="Dismiss"]');
      await w.gone('.side .anew', 'Envelope 9.0.0');
    },
  },
  {
    name: 'a newer version comes by itself, and one press starts it',
    with: comes('any'),
    run: async (w) => {
      await w.sees('.side .anew', 'Envelope 9.0.0');
      await w.settings('About', 'Envelope');
      await w.sees('.page.sets', 'Keep Envelope up to date');
      await w.sees('.page.sets', 'Envelope 9.0.0 is ready');
      await w.click('.page.sets button', 'Restart to update');
      await is(w, 'restarted');
    },
  },
  {
    name: 'one that has to be asked for is fetched and started, and what one writes is open again afterwards',
    with: comes('metered'),
    run: async (w) => {
      await w.open('Q4 roadmap');
      await w.write('', 'Written before the update');
      await w.click('.side .anew .way');
      await w.sees('.side .anew', '42%');
      await is(w, 'restarted');
      const left = JSON.parse(await w.page.evaluate(() => sessionStorage.getItem('envelope.demo.restore')));
      w.is(left.writing.length, 1, 'what is being written');
      await w.page.reload();
      await w.sees('.writer .about');
      await w.until(() => w.page.evaluate(() => document.querySelector('.writer .about')?.textContent === 'Written before the update'), 'the letter one was writing is not open again');
      await w.key('Escape');
      await w.sees('.page:not(.writer) h1', 'Q4 roadmap');
    },
  },
  {
    name: 'an update that fails says why, and is offered again',
    with: comes('fails'),
    run: async (w) => {
      await w.click('.side .anew .way');
      await w.toast('Couldn’t update Envelope: the connection broke off');
      await w.sees('.side .anew .way', 'Update');
      w.is(await release(w), 'fails', 'the release');
    },
  },
  {
    name: 'one that did not run on this computer is not offered again',
    with: comes('refused'),
    run: async (w) => {
      await w.settings('About', 'Envelope');
      await w.sees('.page.sets', 'Envelope 9.0.0 did not run on this computer');
      w.yes(!(await w.words('.side')).includes('9.0.0'), 'it is still offered at the bottom');
    },
  },
  {
    name: 'an update waits while something is being written, and goes when nothing is',
    with: comes('any'),
    run: async (w) => {
      await w.sees('.side .anew', 'Envelope 9.0.0');
      await w.write('', 'Half a sentence');
      w.is(await asked(w), 'installed', 'while one writes');
      await w.click('.writer .trash');
      await w.gone('.writer');
      w.is(await asked(w), 'installed', 'while one can take it back');
      await w.page.locator('.toast.on').waitFor({ state: 'detached', timeout: 12_000 }).catch(() => {});
      await w.until(async () => (await asked(w)) === 'restarted', 'it waits for nothing');
    },
  },
  {
    name: 'after an update one can read what is new',
    with: { local: { 'envelope.demo.settings': JSON.stringify({ lastVersion: '0.6.1' }) } },
    run: async (w) => {
      await w.toast('Envelope was updated to');
      await w.click('.toast button', 'See what’s new');
      await w.sees('.page.sets .of-version li');
      w.yes(!/unreleased/i.test(await w.words('.page.sets')), 'it tells of what is not out yet');
      const leads = await w.page.locator('.page.sets .of-version a').evaluateAll((all) => all.map((a) => a.getAttribute('href')));
      w.yes(leads.every((href) => href?.startsWith('https://')), `links lead to ${leads}`);
    },
  },
  {
    name: 'every version one had is there to read, from the search too',
    run: async (w) => {
      await w.key('Control+k');
      await w.type('What’s new');
      await w.sees('.row.goes-to .who', 'What’s new');
      await w.key('Enter');
      await w.sees('.page.sets .of-version li');
      // The last time it is pressed it folds away itself.
      const more = w.page.locator('.page.sets button:not([inert] *)', { hasText: 'Earlier versions' });
      for (let i = 0; i < 6 && (await more.count()); i++) await more.click(), await w.wait(500);
      await w.click('.page.sets .fold-head', '0.1.0');
      await w.until(async () => (await w.page.locator('.page.sets .of-version').count()) === 2, 'the first version has nothing to say');
    },
  },
];
