// What one types about time, in one line: "coffee with Maya on Thursday at 3 for an hour".
import { intlLocale } from '../../lib/i18n';
import { ui } from '../../lib/stores/ui.svelte';
import { pattern } from '../../lib/utils/pattern';
import { NOW, big, today, type Id } from '../world';
import { lasts, times, type Found } from './tongue';

export interface Plan { d: number; from: number; to: number; title: string; who: Id[] }
/** What stands at the edge of what is left when the time is taken out, and says nothing without it. */
const LEFT = pattern(String.raw`^(?:[\s,.;:–—-]|(?:at|on|by|for|um|am|ab|à|le|el|a|al|alle|il|o|w|we|em|no|na|às|saat|günü)(?=\s|$))+|(?:[\s,;:–—-]|(?<=\s)(?:at|on|by|for|um|am|ab|à|le|el|a|al|alle|il|o|w|we|em|no|na|às|saat|günü|に|の))+$`, 'giu');
const long = () => ui.settings.defaultEventMinutes || 60;

/** The day, the hour and how long, and what is left of the line without them. */
function find(s: string) {
  const all = times(s, intlLocale(), today);
  const hour = all.find((f) => f.from !== null && f.day !== null) ?? all.find((f) => f.from !== null);
  const day = hour?.day == null ? all.find((f) => f.day !== null) : hour;
  let rest = s;
  for (const f of [...new Set([hour, day])].filter((f): f is Found => !!f).sort((a, b) => b.at - a.at)) rest = `${rest.slice(0, f.at)} ${rest.slice(f.end)}`;
  const l = lasts(rest);
  if (l) rest = `${rest.slice(0, l.at)} ${rest.slice(l.end)}`;
  const from = hour?.from ?? null;
  return { d: day?.day ?? null, from, to: from === null ? 0 : Math.min(1440, hour?.to ?? from + (l?.min ?? long())), title: big(rest.replace(/\s+/g, ' ').replace(LEFT, '').trim()) };
}
/** Tomorrow, where today it is over already. */
const soon = (d: number | null, from: number) => d ?? (from > NOW ? 0 : 1);
/** A day and an hour in the middle of a letter. The last one counts. */
export function when(s: string): Plan | null {
  const f = times(s, intlLocale(), today).filter((x) => x.day !== null && x.from !== null).at(-1);
  return f ? { d: f.day!, from: f.from!, to: Math.min(1440, f.to ?? f.from! + (lasts(s)?.min ?? long())), title: '', who: [] } : null;
}
/** A whole appointment in one line: something is left over that says what it is. */
export function plan(s: string, named: (s: string) => Id[]): Plan | null {
  const f = find(s);
  return f.from === null || !f.title ? null : { d: soon(f.d, f.from), from: f.from, to: f.to, title: f.title, who: named(f.title) };
}
/** Only a day: "friday", "14 January". */
export const dayOf = (s: string) => find(s).d;
