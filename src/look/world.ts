// What there is: accounts, people, letters and hours, as this interface sees them. The stores of the app have them
// (src/lib/stores), and real/ puts them in here. A day is a number: 0 is today, -1 was yesterday. An hour is a number,
// too, of minutes since midnight.
import type { Account as RealAccount, Address, AttachmentInfo, EventTime, Folder, InviteInfo, MessageView, Occurrence, OutboxItem, PartStat, ProposalInfo, Task as RealTask, ThreadSummary } from '../lib/api/types';
import { i18n, intlLocale, t } from '../lib/i18n';
import { mail } from '../lib/stores/mail.svelte';
import { vips } from '../lib/stores/vips.svelte';
import { dateFormat, displayName, timeOf } from '../lib/utils/format';
import type { Box } from './mail/boxes';

export type Id = string;

// ---------- Days and hours ----------

const midnight = (at: number | Date) => {
  const d = new Date(at);
  return new Date(d.getFullYear(), d.getMonth(), d.getDate());
};
export let today = midnight(Date.now());
export const dateOf = (day: number) => new Date(today.getFullYear(), today.getMonth(), today.getDate() + day);
/** Days don't all have 24 hours, so they are counted where they do. */
const number = (d: Date) => Date.UTC(d.getFullYear(), d.getMonth(), d.getDate()) / 864e5;
export const dayOf = (at: number | Date) => Math.round(number(new Date(at)) - number(today));
export const minOf = (at: number | Date) => new Date(at).getHours() * 60 + new Date(at).getMinutes();
/** The moment itself. */
export const moment = (day: number, min: number) => new Date(today.getFullYear(), today.getMonth(), today.getDate() + day, 0, min).getTime();
/** 0 is Monday. */
export const weekday = (day: number) => (dateOf(day).getDay() + 6) % 7;
export let NOW = minOf(Date.now());
/** What time it is now. Gives back how many days have gone by since it was asked last: nearly always none. */
export const pass = () => {
  NOW = minOf(Date.now());
  const days = dayOf(Date.now());
  if (days) today = midnight(Date.now());
  return days;
};

// ---------- How one says that ----------

/** Monday to Sunday and the months, in the language of the interface. The short ones are as short as that language has them. */
export const DAYS: string[] = [];
export const DAY3: string[] = [];
export const DAY1: string[] = [];
export const MONTHS: string[] = [];
export const MONTH3: string[] = [];
/** Whether one says "3 PM". */
export const form = { h12: false };
const clocks: string[] = [];
let spoken = '';
/** All of these words anew when the language is another one. */
export function speak() {
  if (spoken === intlLocale()) return;
  spoken = intlLocale();
  clocks.length = 0;
  const [long, short, one, month, month3] = [{ weekday: 'long' }, { weekday: 'short' }, { weekday: 'narrow' }, { month: 'long' }, { month: 'short' }].map((o) => dateFormat(o as Intl.DateTimeFormatOptions));
  // 1 January 2024 was a Monday.
  for (let i = 0; i < 7; i++) (DAYS[i] = big(long.format(new Date(2024, 0, 1 + i)))), (DAY3[i] = big(short.format(new Date(2024, 0, 1 + i)))), (DAY1[i] = big(one.format(new Date(2024, 0, 1 + i))));
  for (let i = 0; i < 12; i++) (MONTHS[i] = big(month.format(new Date(2024, i, 1)))), (MONTH3[i] = big(month3.format(new Date(2024, i, 1))));
  form.h12 = !!dateFormat({ hour: 'numeric' }).resolvedOptions().hour12;
}
/** As it stands at the beginning of a line. */
export const big = (s: string) => s.replace(/^\p{Ll}/u, (c) => c.toLocaleUpperCase(intlLocale()));
export const clock = (min: number) => (clocks[((min % 1440) + 1440) % 1440 | 0] ??= timeOf(new Date(2024, 0, 1, 0, min)));
/** Only the hour, where there is no room for more: "15" or "3 PM". */
export const oclock = (hour: number) => (form.h12 ? dateFormat({ hour: 'numeric' }).format(new Date(2024, 0, 1, hour % 24)) : clock(hour * 60));
/** From when to when. */
export const span = (from: number, to: number) => dateFormat({ hour: 'numeric', minute: '2-digit' }).formatRange(new Date(2024, 0, 1, 0, from), new Date(2024, 0, 1, 0, to));
/** As a time is kept. */
export const stamp = (min: number) => `${String(Math.floor(min / 60) % 24).padStart(2, '0')}:${String(Math.floor(min % 60)).padStart(2, '0')}`;
const near = (day: number) => new Intl.RelativeTimeFormat(intlLocale(), { numeric: 'auto' }).format(day, 'day');
const thisYear = (day: number) => dateOf(day).getFullYear() === today.getFullYear();
/** "29 December", with the year if it isn't this one. */
export const date = (day: number) => dateFormat({ day: 'numeric', month: 'long', ...(thisYear(day) || (day > 0 && day < 180) ? {} : { year: 'numeric' }) }).format(dateOf(day));
/** "29 Dec" */
export const date3 = (day: number) => dateFormat({ day: 'numeric', month: 'short', ...(thisYear(day) || (day > 0 && day < 180) ? {} : { year: 'numeric' }) }).format(dateOf(day));
/** "Tuesday, 29 December" */
export const fullDate = (day: number) => big(onDate(day));
/** The same within a sentence. */
export const onDate = (day: number) => dateFormat({ weekday: 'long', day: 'numeric', month: 'long' }).format(dateOf(day));
/** "Tue, 29 Dec" */
export const fullDate3 = (day: number) => big(dateFormat({ weekday: 'short', day: 'numeric', month: 'short' }).format(dateOf(day)));
export const monthOf = (day: number) => big(dateFormat({ month: 'long', ...(thisYear(day) ? {} : { year: 'numeric' }) }).format(dateOf(day)));
export const dayName = (day: number) => (Math.abs(day) < 2 ? big(near(day)) : DAYS[weekday(day)]);
/** What is further away than a week has a date: there is more than one Tuesday. */
export const dated = (day: number) => (day > -2 && day < 7 ? dayName(day) : date(day));
/** The same within a sentence. */
export const onDay = (day: number) => (Math.abs(day) < 2 ? near(day) : day > 0 && day < 7 ? dateFormat({ weekday: 'long' }).format(dateOf(day)) : date(day));
/** What stands between two words. Chinese and Japanese have a comma of their own, and none in front of an hour. */
const comma = () => ({ zh: '，', ja: '、' })[intlLocale().slice(0, 2)] ?? ', ';
/** "Personal, offline" */
export const beside = (...words: (string | false | null | undefined)[]) => words.filter(Boolean).join(comma());
/** "Tuesday, 08:00" */
export const timed = (day: string, time: string) => day + (comma() === ', ' ? ', ' : ' ') + time;
/** "tomorrow, 08:00" */
export const when = (day: number, min: number) => timed(onDay(day), clock(min));
const unit = (n: number, of: 'hour' | 'minute') => new Intl.NumberFormat(intlLocale(), { style: 'unit', unit: of, unitDisplay: 'short' }).format(n);
/** "45 min", "1 hr 30 min". */
export const lasts = (min: number) => [min >= 60 ? unit(Math.floor(min / 60), 'hour') : '', min % 60 || min < 60 ? unit(min % 60, 'minute') : ''].filter(Boolean).join(' ');
/** "Maya, Priya and Arjun", as each language does it. */
export const listed = (names: string[]) => new Intl.ListFormat(intlLocale(), { type: 'conjunction' }).format(names);

// ---------- People ----------

export interface Person {
  id: Id; name: string; mail: string;
  colour: string;
  /** Nobody is behind it: a newsletter, a shop, a server. */
  machine?: boolean;
  /** It writes to many: a newsletter. */
  paper?: boolean;
  /** A picture, if there is one of them in an address book. */
  photo?: string;
  role?: string;
  /** From which account one knows them. */
  by: Id;
  vip?: boolean;
  /** One has only typed the address so far. */
  fresh?: boolean;
  /** Nothing they write comes in any more. */
  off?: boolean;
}
/** Colour is only for people. They keep theirs, on every device: it comes out of the address. */
const COLOURS = '#fe9b8d #ffd16a #d393e8 #ff8f9f #e58ba8 #d8b592 #f78bb8 #b49ac0 #f3a27a #ffb08a #f1e4c3 #f2b04e #c9a2f0 #ffbe5c #e6c39a #e9a48f #f0c15a #c99be6 #e0b0c8 #d9a6d9 #f1c48a'.split(' ');
const GREY = '#aeb2b8';
export const colourOf = (id: string) => {
  let n = 2166136261;
  for (const c of id) n = Math.imul(n ^ c.codePointAt(0)!, 16777619) >>> 0;
  return COLOURS[n % COLOURS.length];
};
export const people: Record<Id, Person> = Object.create(null);
people.you = { id: 'you', name: '', mail: '', colour: '#eef1f4', by: '' };
people.us = { id: 'us', name: 'Envelope', mail: '', colour: '#dfe6ee', by: '' };
people.nobody = { id: 'nobody', name: '', mail: '', colour: GREY, machine: true, by: '' };
export const you = people.you;
/** These are ours. An address can be spelled like one of them, and must not pass for it. */
const OURS = new Set(Object.keys(people));
/** Who that is. Whoever is new is known from here on. */
export function person(a: Address | null | undefined, category?: string | null, by: Id = ''): Id {
  let id = a?.email.trim().toLowerCase() ?? '';
  if (!id) return a?.name ? person({ name: a.name, email: a.name }, category, by) : 'nobody';
  if (mail.meEmails.has(id)) return 'you';
  if (OURS.has(id)) id += '@';
  const p = (people[id] ??= { id, name: displayName(a), mail: a!.email.trim(), colour: colourOf(id), by });
  // Some write their name only now and then.
  if (a?.name?.trim() && p.name === p.mail) p.name = displayName(a);
  if (category) (p.machine = category !== 'people'), (p.paper = category === 'newsletters');
  p.by ||= by;
  const vip = vips.has(id);
  if (!!p.vip !== vip) p.vip = vip;
  return id;
}
/** Somebody one only knows by their card: without an address, or with one that is somebody else's, too. */
export function nameless(id: Id, name: string, by: Id, mail = ''): Id {
  const p = (people[id] ??= { id, name, mail, colour: colourOf(mail.toLowerCase() || name.toLowerCase()), by });
  Object.assign(p, { name, mail });
  return id;
}
/** Whoever is called by their first name. A company has none. */
export const brief = (id: Id) => {
  const p = people[id];
  if (p.machine || p.name.includes('@')) return p.name.split('@')[0];
  // "Okafor, Daniel" is how a company writes it.
  const [last, first] = p.name.split(',').map((s) => s.trim());
  return (first || last).split(/\s+/)[0];
};

// ---------- Accounts ----------

/** One of the mailboxes one has. Its sign is on what came to it, and its lining is the inside of its envelopes. */
export interface Account {
  id: Id; name: string; mail: string;
  /** Its other addresses. What is written to them comes in here, too. */
  also?: string[];
  sign: string; lining: number;
  /** Where it is. */
  by: string;
  real: RealAccount;
}
/** What one has changed about how it looks. */
export interface AccountLook { sign?: string; lining?: number }
export const accounts: Account[] = [];
const none: Account = { id: '', name: '', mail: '', sign: 'envelope', lining: 0, by: '', real: null as unknown as RealAccount };
export const account = (id: Id) => accounts.find((a) => a.id === id) ?? accounts[0] ?? none;
/** How one says it: by the name of the account, unless it is one of its other addresses. */
export const ownName = (l: Letter) => l.via ?? account(l.to).name;

// ---------- Letters ----------

/** What lies in a letter. */
export interface Piece { id: Id; name: string; size: string; bytes: number; mime: string; /** It is stored with the message, and this is which. */ real?: AttachmentInfo; /** It lies in a file, or was put in here. */ path?: string; src?: string; /** It is in a file from outside, which knows how to bring it out. */ does?: { open: () => void; save: () => Promise<void> } }
export type Bundle = 'news' | 'notices' | 'waits';
/** A conversation, or one message of it where they are listed one by one. The same one is always the same object. */
export interface Letter {
  id: Id;
  /** Who one has to do with here: whoever wrote last, or whom it goes to. */
  who: Id;
  also?: Id[];
  subject: string;
  /** How it begins. */
  first: string;
  day: number; min: number;
  /** When it came, for the list. */
  at: string;
  unread?: boolean; ear?: boolean; mute?: boolean;
  /** Something lies in it. */
  clip?: boolean;
  invite?: boolean;
  bundle?: Bundle;
  mine?: boolean;
  /** How many messages are in it. */
  many: number;
  /** To which account. */
  to: Id;
  /** The address of one's own, if it isn't the first one of its account. */
  via?: string;
  /** It is written and goes out later. */
  goes?: boolean;
  /** It was sent, and one wants to know if nobody answers. */
  waits?: boolean;
  /** Its sender says that it matters. */
  high?: boolean;
  /** Where it is. */
  box: Box;
  /** In which folder, if one has just put it there. */
  shelf?: string;
  /** When it comes back, or goes out. */
  until?: number;
  outbox?: OutboxItem;
  /** What is in it, as soon as it is here. */
  messages?: MessageView[];
  /** Not all of it is here, and without a connection it can't come. */
  lacks?: boolean;
  /** All of what it belongs to, when messages are listed one by one. */
  whole?: ThreadSummary;
  about?: About;
  /** The time it asks one for. It says so itself (an invitation), and one can answer. */
  asks?: Ask;
  /** The answers that somebody (or a machine, if one has one) would give. */
  quick?: string[];
  row: ThreadSummary;
}
/** An invitation, as an appointment that isn't in the calendar yet. */
export interface Ask extends Ev {
  uid: string; message: number; info: InviteInfo;
  /** Somebody who is invited would rather have it at this time. */
  counter?: ProposalInfo;
}
/** What a letter is about, if it is about a time. */
export interface About { words: string; day: number; from: number; to: number; title: string }

// ---------- Hours ----------

export interface Ev {
  id: Id; day: number; from: number; to: number; title: string; who: Id[];
  place?: string; note?: string; link?: string; maybe?: boolean; no?: boolean; allDay?: boolean;
  /** The last day of something that takes several. */
  until?: number;
  letter?: Id; ghost?: boolean; cal?: Id;
  every?: string; series?: Id;
  /** How long before it begins one is told, in minutes. Without it nobody has said anything about it. */
  alarms?: number[];
  says?: Record<Id, 'asked' | 'yes' | 'maybe' | 'no'>;
  colour?: string;
  /** One can't change it. */
  fixed?: boolean;
  /** Somebody else has planned it: when and where it is only they can change. */
  theirs?: boolean;
  /** It lasts for days, but begins and ends at an hour. */
  hours?: boolean;
  /** On which clocks it was planned, if not on those here. */
  zone?: string;
  /** Its calendar is to make a call for it. */
  calls?: boolean;
  /** It takes up no time. */
  free?: boolean;
  gone?: boolean;
  /** One is asked whether one comes, and hasn't said it yet. */
  open?: boolean;
  /** What is left of it after midnight. */
  tail?: boolean;
  /** How often it is there, as calendars write it. */
  rule?: string;
  real?: Occurrence;
}
export interface Task { id: Id; title: string; day: number | null; min?: number; to: Id; who?: Id; letter?: Letter; note?: string; steps?: { title: string; done: boolean }[]; every?: string; done?: boolean; real: RealTask }

export type { EventTime, Folder, MessageView, PartStat };
export { i18n, intlLocale, t };
