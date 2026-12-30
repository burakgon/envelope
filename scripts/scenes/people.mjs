// The people one writes to.
const somebody = async (w, name) => {
  await w.click('.row.person .who', name);
  await w.sees('.page.somebody h1', name);
};
export default [
  {
    name: 'g p shows them, and what one has with them',
    run: async (w) => {
      await w.key('g', 'p');
      await w.sees('.head .title', 'People');
      await somebody(w, 'Maya Chen');
      await w.sees('.page.somebody', 'Design review');
      await w.sees('.page.somebody', 'New onboarding flow');
    },
  },
  {
    name: 'somebody new is added by their address, deleted, and comes back',
    run: async (w) => {
      await w.place('people');
      await w.click('.list input');
      await w.type('ada@analytical.example');
      await w.key('Enter');
      await w.sees('.page.somebody', 'ada@analytical.example');
      await w.click('.page.somebody .name');
      await w.key('Control+a');
      await w.type('Ada Lovelace');
      await w.key('Enter');
      await w.wait(400);
      await w.click('.page.somebody .icon[aria-label="Delete contact"]');
      await w.undo();
      await w.find('.list input');
      await w.click('.list input');
      await w.type('Ada');
      await w.sees('.row.person .who', 'Ada Lovelace');
    },
  },
  {
    name: 'one writes to somebody from their page, and meets them',
    run: async (w) => {
      await w.place('people');
      await somebody(w, 'Priya Raman');
      await w.click('.page.somebody .two .soft', 'Write');
      await w.sees('.writer .chip', 'Priya Raman');
      await w.key('Escape');
      await w.gone('.writer');
      await w.place('people');
      await somebody(w, 'Priya Raman');
      await w.click('.page.somebody .two .soft', 'Meet');
      await w.sees('.cal .ev', 'Alex and Priya');
      await w.click('.toast button', 'Invite');
      await w.toast('Priya');
    },
  },
  {
    name: 'a phone number is changed and kept',
    run: async (w) => {
      await w.place('people');
      await somebody(w, 'Maya Chen');
      await w.click('.page.somebody .at[aria-label="Phone"]');
      await w.key('Control+a');
      await w.type('+90 212 555 0101');
      await w.key('Enter');
      await w.key('Escape');
      await w.place('people');
      await somebody(w, 'Priya Raman');
      await somebody(w, 'Maya Chen');
      await w.sees('.page.somebody', '+90 212 555 0101');
    },
  },
  {
    name: 'somebody becomes a VIP, and VIPs has their letters',
    run: async (w) => {
      await w.open('Q4 roadmap');
      await w.click('.page .said > header .face');
      await w.click('.card [aria-label*="VIP"]');
      await w.key('Escape');
      await w.gone('.card');
      await w.key('Escape');
      await w.folder('VIPs');
      await w.rowSees('Q4 roadmap');
    },
  },
  {
    name: 'somebody who is there twice becomes one, and it is the fuller card that stays',
    run: async (w) => {
      await w.place('people');
      await w.sees('.is-twice', 'Okafor');
      await w.click('.is-twice button', 'Merge');
      await w.sees('.card .same-one.on', 'Daniel Okafor');
      await w.click('.card button.push', 'Merge');
      await w.toast('Merged 1 duplicate');
      await w.gone('.is-twice');
      await w.click('.list input');
      await w.type('Okafor');
      await w.sees('.row.person .who', 'Daniel Okafor');
      await w.gone('.row.person .who', 'Dan Okafor');
    },
  },
  {
    name: 'a group is made, gets people, another name, loses somebody, and is deleted',
    run: async (w) => {
      await w.place('people');
      const group = async (name) => {
        await w.click('.head .sieve');
        await w.item(name);
        await w.sees('.head', name);
      };
      await w.click('.head .sieve');
      await w.click('.card .icon[aria-label*="iCloud"]');
      await w.type('family');
      await w.key('Enter');
      await w.toast('already a group called “family”');
      await w.gone('.card');
      await w.click('.head .sieve');
      await w.click('.card .icon[aria-label*="iCloud"]');
      await w.type('Climbing');
      await w.key('Enter');
      await w.gone('.card');
      for (const name of ['Zoe Garcia', 'Ben Cohen']) {
        await w.type(name);
        await w.sees('.row.person .who', name);
        await w.key('Enter');
        await w.toast('“Climbing”');
      }
      await w.sees('.row.person .who', 'Zoe Garcia');
      await w.until(async () => (await w.page.locator('.row.person .who').filter({ visible: true }).count()) === 2, 'the group has not two people');
      // Another name.
      await w.click('.on-group .icon[aria-label="More"]');
      await w.item('Rename');
      await w.sees('.question input');
      await w.key('Control+a');
      await w.type('Bouldering');
      await w.key('Enter');
      await w.toast('Renamed to “Bouldering”');
      // Somebody's page says which groups they are in.
      await w.click('.row.person .who', 'Zoe Garcia');
      await w.sees('.page.somebody', 'Bouldering');
      await w.key('Escape');
      await w.gone('.page.somebody h1');
      await w.$('.row.person .who', 'Ben Cohen').hover();
      await w.click('.row.person .takes-out[aria-label*="Ben Cohen"]');
      await w.toast('Removed Ben Cohen from “Bouldering”');
      await w.gone('.row.person .who', 'Ben Cohen');
      await w.click('.on-group .icon[aria-label="More"]');
      await w.item('Delete');
      await w.sees('.question', 'Delete group “Bouldering”?');
      await w.sees('.question', 'The person in it stays in your contacts');
      await w.click('.question button', 'Delete');
      await w.toast('Deleted “Bouldering”');
      await group('Design team');
      // Somebody else keeps this one: one can write to it.
      await w.sees('.on-group', 'Read-only');
      await w.click('.on-group button', 'Write');
      await w.until(async () => (await w.page.locator('.writer .to .chip').count()) === 5, 'the letter does not go to all five');
    },
  },
  {
    name: 'people from a file are looked at first, and only who is new is added',
    run: async (w) => {
      await w.settings('Import and export');
      await w.page.locator('.page.sets .opt', { hasText: 'Appointments and people' }).getByRole('button').click();
      await w.sees('.page.outside h1', '3 contacts');
      await w.sees('.page.outside .one-of', 'Already in your contacts');
      await w.click('.page.outside .one-of', 'Jonas Lindqvist');
      await w.click('.page.outside button', 'Add 1 contact');
      await w.toast('contact');
      await w.place('people');
      await w.click('.list input');
      await w.type('Amara');
      await w.sees('.row.person .who', 'Amara Nwosu');
      await w.key('Control+a');
      await w.type('Jonas');
      await w.wait(300);
      w.is(await w.count('.row.person .who', 'Jonas Lindqvist'), 0, 'people one has left out');
    },
  },
  {
    name: 'a note about somebody is kept',
    run: async (w) => {
      const who = async (name) => {
        await (await w.find('.row.person .who', name)).click();
        await w.sees('.page.somebody h1', name);
        await w.wait(500);
      };
      await w.place('people');
      await who('Lukas Weber');
      await w.click('.page.somebody .extra', 'Note');
      await w.wait(300);
      await w.type('Likes coffee');
      await w.key('Escape');
      await w.wait(500);
      await who('Zoe Garcia');
      await who('Lukas Weber');
      await w.sees('.page.somebody .fact-note', 'Likes coffee');
    },
  },
];
