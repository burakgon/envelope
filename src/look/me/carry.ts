// Bringing in what one has somewhere else, and taking along what is here. All of it as ordinary files.
import { api } from '../../lib/api';
import { bookName } from '../../lib/stores/contacts.svelte';
import * as store from '../../lib/stores/folders.svelte';
import { errorMessage, gaveUp, toasts } from '../../lib/stores/toasts.svelte';
import { showInFolder } from '../../lib/utils/saved';
import { open, shelf } from '../given';
import { menu } from '../kit/card';
import * as real from '../real/people';
import { t } from '../world';
import { lead, part, press, row, title, waits } from './kit';

const KINDS = ['ics', 'ical', 'vcf', 'vcard', 'csv', 'eml'];
/** All people, or one address book of them. */
async function people(book: number | null, name: string) {
  const path = await api.pickSavePath(`${name}.vcf`);
  if (!path) return;
  try {
    const count = await api.contacts.export(book, path);
    toasts.show(t('contacts.exported', { count }), { kind: 'success', action: showInFolder(path), duration: 8000 });
  } catch (e) {
    if (!gaveUp(e)) toasts.error(errorMessage(e));
  }
}
export function carry() {
  if (!real.store.books.length) void real.store.loadBooks().catch(() => {});
  return [
    title(t('look.carry.title')),
    lead(t('look.carry.lead')),
    part(t('look.carry.in'),
      row(t('look.carry.mail'), t('look.carry.mailIn'), press(t('look.carry.folder'), (el) => shelf(el, (f) => void store.importInto(f)))),
      row(t('look.carry.rest'), t('look.carry.restIn'), press(t('look.carry.file'), (el) => void waits(el, async () => {
        const path = await api.pickFile(t('look.carry.rest'), [{ name: t('look.carry.rest'), extensions: KINDS }]);
        if (path) await open(path);
      })))),
    part(t('look.carry.out'),
      row(t('look.carry.mail'), t('look.carry.mailOut'), press(t('look.carry.folder'), (el) => shelf(el, (f) => void store.exportFolder(f)))),
      row(t('search.people'), t('look.carry.peopleOut'), press(t('common.save'), (el) => {
        const all = t('sidebar.allContacts');
        const { books } = real.store;
        if (books.length < 2) return void people(null, t('search.people'));
        menu(el, [{ label: all, does: () => void people(null, t('search.people')) }, ...books.map((b, i) => ({ label: bookName(b), line: !i, does: () => void people(b.id, bookName(b)) }))], { w: 230, align: 'end', bare: true });
      }))),
  ];
}
