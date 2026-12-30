// Sentences in the language of the interface that have more in them than text.
import { t, type MessageKey } from '../../lib/i18n';

/** `woven('look.said.to', { names: el })`: the element stands where that language wants the names. */
export function woven(key: MessageKey, parts: Record<string, Node | string>, values: Record<string, string | number> = {}): (Node | string)[] {
  const names = Object.keys(parts);
  // Marks nobody can type: out of the part of Unicode that belongs to nobody.
  const marked = Object.fromEntries(names.map((n, i) => [n, String.fromCharCode(0xe000 + i)]));
  return t(key, { ...values, ...marked }).split(/([\ue000-\ue0ff])/).filter(Boolean).map((s) => (/^[\ue000-\ue0ff]$/.test(s) ? parts[names[s.charCodeAt(0) - 0xe000]] : s));
}
