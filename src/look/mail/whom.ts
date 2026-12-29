// Whom one means. A few letters of a name or an address are enough: the address books and everybody one has written with
// are looked through, and groups. Whoever isn't known yet is known as soon as their address is there.
import { api } from '../../lib/api';
import type { Address } from '../../lib/api/types';
import { parseAddresses } from '../../lib/utils/compose';
import { people, person, type Id } from '../world';
import { flat } from './list';

/** One of them, or everybody in a group. `of`: where each of them can be reached. */
export interface Found { ids: Id[]; of: Address[]; name?: string }
/** Until one really means them they are only there to be looked at. */
const looked = (a: Address): Id => {
  const known = people[a.email.trim().toLowerCase()];
  const id = person(a);
  if (!known && people[id].id !== 'you') people[id].fresh = true;
  return id;
};
/** Now they are meant. */
export const means = (ids: Id[]) => ids.forEach((id) => (people[id].fresh = undefined));
const human = (id: Id) => !people[id].machine && id !== 'you' && id !== 'us' && !people[id].fresh;
const reach = (id: Id): Address => ({ name: people[id].name === people[id].mail ? null : people[id].name, email: people[id].mail });
/** Of those one has seen already. */
export function guess(q: string, not: Id[] = []): Id[] {
  const s = flat(q.trim());
  if (!s) return [];
  return Object.values(people).filter((p) => human(p.id) && !not.includes(p.id) && (flat(p.name).split(/[\s,]+/).some((w) => w.startsWith(s)) || flat(p.name).startsWith(s) || p.mail.toLowerCase().startsWith(s)))
    .sort((a, b) => +flat(b.name).startsWith(s) - +flat(a.name).startsWith(s)).map((p) => p.id);
}
export async function find(q: string, not: Id[] = [], most = 5): Promise<Found[]> {
  const s = q.trim();
  if (!s) return [];
  const one = (a: Address): Found => ({ ids: [looked(a)], of: [a] });
  const typed = parseAddresses(s).map(one);
  const [some, groups] = await Promise.all([api.suggestContacts(s).catch(() => null), api.suggestGroups(s).catch(() => [])]);
  // Without a connection it is whoever is here.
  const all = some ? some.map((a) => one({ name: a.name, email: a.email })) : guess(s, not).map((id) => ({ ids: [id], of: [reach(id)] }));
  // One rarely writes to a newsletter: only if nobody else is called that.
  const human = all.some((f) => !people[f.ids[0]].machine) ? all.filter((f) => !people[f.ids[0]].machine) : all;
  const sets = groups.slice(0, 2).map((g): Found => {
    const of = g.addresses.filter((a) => { const id = looked(a); return id !== 'you' && !not.includes(id); });
    return { name: g.name, of, ids: [...new Set(of.map(looked))] };
  }).filter((g) => g.ids.length);
  const seen = new Set(not);
  const each = [...typed, ...human].filter((f) => { const k = f.ids[0] === 'you' ? f.of[0].email.toLowerCase() : f.ids[0]; return !seen.has(k) && seen.add(k); });
  return [...sets, ...each].slice(0, most);
}
/** Looks for them while one types. Only the last question counts. */
export function seeker(not: () => Id[], show: (f: Found[]) => void, most?: number) {
  let n = 0;
  let last: Promise<Found[]> = Promise.resolve([]);
  return {
    type(q: string) {
      const k = ++n;
      last = find(q, not(), most);
      last.then((f) => k === n && show(f));
    },
    /** Whom one has typed, also if they are still being looked for. */
    first: async (): Promise<Found | undefined> => (await last)[0],
    stop: () => void n++,
  };
}
