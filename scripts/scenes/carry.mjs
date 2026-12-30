// What comes in from somewhere else, and what one takes along.
export default [
  {
    name: 'messages from a file are brought into a folder, and those it has are not brought twice',
    run: async (w) => {
      await w.settings('Import and export');
      await w.click('.page.sets .part >> nth=0 >> button >> nth=0');
      await w.item('Receipts');
      await w.toast('Importing');
      await w.toast('62 messages imported into Receipts · 3 were already there');
    },
  },
  {
    name: 'a folder is written into a file, which counts, and can be stopped on its way',
    with: { session: { 'envelope.demo.bulk': '40' } },
    run: async (w) => {
      const exports = async () => {
        await w.folder('Receipts');
        await w.click('.head .of-place');
        await w.item('Export messages');
      };
      await exports();
      await w.toast('Exporting Receipts');
      await w.click('.toast button', 'Cancel');
      await w.toast('Export of Receipts cancelled');
      await exports();
      await w.sees('.toast', /Exporting Receipts: \d+ of 40 messages/);
      await w.page.locator('.toast', { hasText: '40 messages exported from Receipts' }).waitFor({ timeout: 9000 });
      await w.sees('.toast button', 'Show in folder');
    },
  },
  {
    name: 'a letter is saved as a file of its own',
    run: async (w) => {
      await w.open('Q4 roadmap');
      await w.click('.page .said:last-of-type .of-said');
      await w.item('Save as');
      await w.sees('.toast', /Saved .+\.eml/);
      await w.sees('.toast button', 'Show in folder');
    },
  },
  {
    name: 'people are written into a file, all of them or one address book',
    run: async (w) => {
      await w.settings('Import and export');
      await w.click('.page.sets .part >> nth=1 >> button >> nth=1');
      await w.item('iCloud');
      await w.sees('.toast', /Exported \d+ contacts/);
    },
  },
];
