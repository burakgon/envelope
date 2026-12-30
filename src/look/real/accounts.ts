// The accounts of the app, and who one is oneself.
import { mail } from '../../lib/stores/mail.svelte';
import { ui } from '../../lib/stores/ui.svelte';
import type { Account as Real } from '../../lib/api/types';
import { t } from '../../lib/i18n';
import { LININGS } from '../kit/lining';
import * as signs from '../kit/signs';
import { accounts, people, you, type Account } from '../world';

const BY: Record<string, string> = { gmail: 'Google', microsoft: 'Microsoft', exchange: 'Exchange', icloud: 'iCloud', yahoo: 'Yahoo', aol: 'AOL', fastmail: 'Fastmail', infomaniak: 'Infomaniak', imap: 'IMAP' };
/** Mailboxes that many people have are called what everybody calls them. */
const WELL: [RegExp, string][] = [
  [/^(gmail|googlemail)\./, 'Gmail'], [/^(outlook|hotmail|live|msn)\./, 'Outlook'], [/^(icloud|me|mac)\.com$/, 'iCloud'], [/^(yahoo|ymail|rocketmail)\./, 'Yahoo'], [/^aol\./, 'AOL'], [/^fastmail\./, 'Fastmail'],
  [/^gmx\./, 'GMX'], [/^web\.de$/, 'WEB.DE'], [/^t-online\.de$/, 'T-Online'], [/^(proton|protonmail|pm)\.(me|com)$/, 'Proton'], [/^yandex\./, 'Yandex'], [/^mail\.ru$/, 'Mail.ru'], [/^qq\.com$/, 'QQ'], [/^zoho\w*\./, 'Zoho'],
];
const local = (a: Real) => a.email.slice(0, a.email.lastIndexOf('@'));
/** Where it is, or whose it is where others look into it as well. */
function place(a: Real): string {
  if (a.config.sharedThrough) return a.name && a.name !== a.email ? a.name : local(a);
  const domain = a.email.slice(a.email.lastIndexOf('@') + 1).toLowerCase();
  const well = WELL.find(([is]) => is.test(domain));
  if (well) return well[1];
  const parts = domain.split('.').slice(0, -1);
  if (parts.length > 1 && /^(com?|net|org|gov|edu|ac|gen|web|or|ne|go)$/.test(parts.at(-1)!)) parts.pop();
  const s = parts.at(-1) ?? '';
  return !s || s.startsWith('xn--') ? local(a) : s.length < 4 ? s.toUpperCase() : s[0].toUpperCase() + s.slice(1);
}
/** What accounts are called when nobody gave them a name: where they are. Two in the same place are told apart by what stands before that. */
function called(all: Real[]): string[] {
  const by = all.map((a) => a.label?.trim() || place(a));
  return all.map((a, i) => {
    const others = (is: (b: Real, n: number) => boolean) => all.some((b, n) => n !== i && is(b, n));
    if (a.label?.trim() || !others((_, n) => by[n].toLowerCase() === by[i].toLowerCase())) return by[i];
    return others((b) => local(b).toLowerCase() === local(a).toLowerCase()) ? a.email : local(a);
  });
}
/** What this one would be called without the name it has. */
export const unnamed = (a: Real) => called(mail.accounts.map((x) => (x.id === a.id ? { ...x, label: null } : x)))[mail.accounts.findIndex((x) => x.id === a.id)] ?? a.email;
const keyOf = (a: Real) => a.email.toLowerCase();

/** Puts the accounts of the app into the ones the window knows. The same one stays the same object. */
export function syncAccounts() {
  const looks = ui.settings.accountLooks;
  const taken: string[] = [];
  const names = called(mail.accounts);
  const now = mail.accounts.map((real, i): Account => {
    const id = String(real.id);
    const a = accounts.find((x) => x.id === id) ?? ({ id } as Account);
    const look = looks[keyOf(real)] ?? {};
    const name = names[i];
    const says = { name: real.label?.trim() || real.email, mail: real.email };
    const sign = look.sign && signs.real(look.sign) ? look.sign : (signs.guess(says, taken) ?? signs.fits(says, taken, 1)[0]);
    taken.push(sign);
    const also = mail.identities.filter((x) => x.accountId === real.id && x.email.toLowerCase() !== keyOf(real)).map((x) => x.email);
    return Object.assign(a, { real, name, mail: real.email, also: also.length ? also : undefined, sign, lining: look.lining ?? i % LININGS.length, by: BY[real.kind] ?? real.kind });
  });
  accounts.splice(0, accounts.length, ...now);
  const me = mail.identities.find((x) => x.accountId === mail.accounts[0]?.id && x.isDefault) ?? mail.identities[0];
  you.name = me?.name || t('common.me');
  you.mail = me?.email ?? mail.accounts[0]?.email ?? '';
  // Whoever was somebody else until this address was one's own.
  for (const a of mail.meEmails) if (people[a]) delete people[a];
}
/** How an account looks from now on, on every device. */
export function relook(a: Account, to: { sign?: string; lining?: number }) {
  const all = ui.settings.accountLooks;
  const k = keyOf(a.real);
  ui.set('accountLooks', { ...all, [k]: { ...all[k], ...to } });
  Object.assign(a, to);
}
