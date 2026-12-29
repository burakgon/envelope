// The hours somebody names in a letter can be pressed: they are the appointment already, it only has to go over into the
// calendar. Only what has a day and an hour and lies ahead is one of them.
import type { MessageView } from '../../lib/api/types';
import { intlLocale } from '../../lib/i18n';
import { ui } from '../../lib/stores/ui.svelte';
import { h } from '../kit/dom';
import { NOW, dayOf, t, type About, type Letter } from '../world';
import { lasts, times } from './tongue';

const of = new WeakMap<Element, About>();
/** "Re: AW: Lunch" is about lunch. */
export const topic = (subject: string) => subject.replace(/^(?:\s*(?:re|aw|antw|sv|vs|ynt|yanıt|ilt|odp|pd|tr|fwd?|wg|rv|enc|i|rif|回复|答复|转发|返信|転送)\s*(?:\[\d+\])?\s*[:：])+/i, '').trim();
const LONGEST = 40_000;
export function dates(text: HTMLElement, l: Letter, m: MessageView) {
  if ((text.textContent?.length ?? 0) > LONGEST) return;
  const written = new Date(m.date);
  const base = dayOf(m.date);
  const walk = document.createTreeWalker(text, NodeFilter.SHOW_TEXT);
  const all: Text[] = [];
  // Not what is quoted, and not within a link.
  while (walk.nextNode()) if (!walk.currentNode.parentElement!.closest('a, pre, code, .signature, .before, .table')) all.push(walk.currentNode as Text);
  let last: About | undefined;
  for (const node of all) {
    const s = node.data;
    if (!/\d|noon|mittag|midi/i.test(s)) continue;
    const found = times(s, intlLocale(), written).filter((f) => f.day !== null && f.from !== null && (base + f.day > 0 || (base + f.day === 0 && f.from > NOW)));
    for (const f of found.reverse()) {
      // How long it takes is said in the same sentence, if at all.
      const rest = /^[^.!?\n]*/.exec(s.slice(f.end))?.[0] ?? '';
      const about: About = { words: s.slice(f.at, f.end), day: base + f.day!, from: f.from!, to: Math.min(1440, f.to ?? f.from! + (lasts(rest)?.min ?? (ui.settings.defaultEventMinutes || 60))), title: topic(l.subject) || t('common.noSubject') };
      const words = node.splitText(f.at);
      words.splitText(f.end - f.at);
      const el = h('span.when', { role: 'button', tabIndex: 0 }, words.data);
      words.replaceWith(el);
      of.set(el, about);
      last ??= about;
    }
    if (last && found.length) l.about = last;
    last = undefined;
  }
}
