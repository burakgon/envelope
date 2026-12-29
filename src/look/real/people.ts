// Everybody in the address books, and what is written down about them. Whoever is in more than one address book is there
// once: it is the same somebody, with a card in each of them.
import { api } from '../../lib/api';
import type { Contact, ContactBook, ContactInput, ContactSummary } from '../../lib/api/types';
import { fold, people as store } from '../../lib/stores/contacts.svelte';
import { vips } from '../../lib/stores/vips.svelte';
import { nameless, people, person, type Id } from '../world';

export { store };
const cards = new Map<Id, ContactSummary[]>();
const byCard = new Map<number, Id>();
let all: Id[] = [];
let read: ContactSummary[] | null = null;

export const bookOf = (c: { bookId: number }): ContactBook | undefined => store.books.find((b) => b.id === c.bookId);
const accountOf = (c: ContactSummary): Id => String(bookOf(c)?.accountId ?? '');
/** Everybody who has a card, each of them once. */
export function known(): Id[] {
  if (read === store.items) return all;
  read = store.items;
  // Whoever isn't written down any more is again only who they are in their letters.
  for (const id of cards.keys()) people[id].photo = people[id].role = undefined;
  cards.clear();
  byCard.clear();
  // Of two cards with the same address the one that says the whole name is them.
  const first = new Map<string, string>();
  for (const c of store.items) if (c.email && c.name.length > (first.get(c.email.toLowerCase()) ?? '').length) first.set(c.email.toLowerCase(), c.name);
  for (const c of [...store.items].sort((a, b) => +(first.get(b.email?.toLowerCase() ?? '') === b.name) - +(first.get(a.email?.toLowerCase() ?? '') === a.name))) {
    const by = accountOf(c);
    let id = c.email ? person({ name: c.name, email: c.email }, null, by) : 'you';
    // Two of them may share an address, as in a family. They stay two.
    const other = cards.get(id)?.[0];
    if (id === 'you' || (other && fold(other.name) !== fold(c.name))) id = nameless(`c${c.id}`, c.name, by, c.email ?? '');
    const p = people[id];
    byCard.set(c.id, id);
    const mine = cards.get(id);
    if (mine) {
      mine.push(c);
      p.photo ??= c.photo ?? undefined;
      p.role ??= c.organization ?? undefined;
      continue;
    }
    cards.set(id, [c]);
    p.fresh = undefined;
    // What one has called them oneself counts more than how they sign.
    if (c.name.trim()) p.name = c.name.trim();
    p.photo = c.photo ?? undefined;
    p.role = c.organization ?? undefined;
    if (by) p.by = by;
  }
  all = [...cards.keys()];
  return all;
}
export const cardsOf = (id: Id): ContactSummary[] => (known(), cards.get(id) ?? []);
export const ofCard = (n: number): Id | undefined => (known(), byCard.get(n));
/** Whoever matters most, whether they are written down or not. */
export const important = (): Id[] => vips.list.map((v) => person({ name: v.name, email: v.email })).filter((id) => id !== 'you');

// ---------- What is on a card ----------

const whole = new Map<number, Contact>();
/** The whole card, if it is here. */
export const got = (n: number | null | undefined): Contact | undefined => (n == null ? undefined : whole.get(n));
export async function card(n: number): Promise<Contact> {
  const c = await api.contacts.get(n);
  whole.set(n, c);
  return c;
}
export const forget = () => whole.clear();
/** The address books and the groups anew, as they are now. */
export async function again() {
  forget();
  await Promise.all([store.load(), store.loadGroups()]);
}
export const blank = (bookId: number, name = '', email = ''): ContactInput => ({
  id: null, bookId, name, ...parts(name, null), emails: email ? [{ value: email, label: 'work' }] : [],
  phones: [], addresses: [], urls: [], organization: null, title: null, birthday: null, notes: null, photo: null,
});
/** Address books keep a first and a last name. The last word is the last name, unless one has said otherwise before. */
export function parts(name: string, was: { familyName: string | null } | null): { givenName: string; familyName: string } {
  const s = name.replace(/\s+/g, ' ').trim();
  const last = was?.familyName?.trim();
  if (last && s.length > last.length && s.toLowerCase().endsWith(` ${last.toLowerCase()}`)) return { givenName: s.slice(0, -last.length - 1), familyName: s.slice(-last.length) };
  const at = s.lastIndexOf(' ');
  return at < 0 ? { givenName: s, familyName: '' } : { givenName: s.slice(0, at), familyName: s.slice(at + 1) };
}
/** The address book somebody new comes into: of the account one looks at, else the first one can write in. */
export const usual = (account: Id | null, book: number | null = null): ContactBook | undefined =>
  store.writable.find((b) => b.id === book) ?? store.writable.find((b) => account !== null && String(b.accountId) === account) ?? store.writable[0];
