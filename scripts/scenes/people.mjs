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
];
