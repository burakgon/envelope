// Checks before sending: addresses, and attachments the text talks about; `mailto:` links.
// No DOM here, so that `bun run test:mail` can run it outside a web view.

import type { Address } from '../api';
import { pattern } from './pattern';

/** What an e-mail address looks like: something@domain.tld. */
export const EMAIL = /^[^\s@<>()]+@[^\s@<>()]+\.[^\s@<>()]+$/;

/** Whether an address can be sent to at all (the engine refuses others). */
export function sendable(email: string): boolean {
  return /^[^\s@]+@[^\s@]+$/.test(email.trim());
}

/** The editable part of a message, without quoted mail and the signature. */
export function ownText(html: string): string {
  const cut = html.search(/<div class="envelope-(?:quote|forward)"|<blockquote\b|<div class="gmail_quote"|<div id="divRplyFwdMsg"/i);
  const mine = cut >= 0 ? html.slice(0, cut) : html;
  return mine
    // The signature closes what was written.
    .replace(/<div class="envelope-signature">[\s\S]*$/i, '')
    .replace(/<(br|\/p|\/div|\/li|\/h[1-6])\b[^>]*>/gi, '\n')
    .replace(/<[^>]+>/g, ' ')
    .replace(/&nbsp;/g, ' ')
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&amp;/g, '&')
    .split('\n')
    // Quoted lines of a plain-text reply.
    .filter((line) => !/^\s*>/.test(line))
    .join('\n');
}

/** Words of a catalog list: "attached, attachment, see attached". */
export function wordList(...lists: string[]): string[] {
  const words = lists.flatMap((l) => l.split(',')).map((w) => w.trim().toLowerCase()).filter(Boolean);
  return [...new Set(words)];
}

const CJK = /[぀-ヿ㐀-鿿豈-﫿]/;

function escape(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

/**
 * The first word of `words` the text of `html` uses outside quoted mail and the signature,
 * as a whole word ("attached", not "unattached"); a trailing `*` matches any ending
 * ("anhäng*"). Words in Chinese or Japanese match anywhere, as those languages don't
 * separate words.
 */
export function mentionedAttachment(html: string, words: string[]): string | null {
  const text = ownText(html).toLowerCase();
  if (!text.trim()) return null;
  // Longer phrases first: "in allegato" says more than "allegato".
  for (const raw of [...words].sort((a, b) => b.length - a.length)) {
    const prefix = raw.endsWith('*');
    const word = (prefix ? raw.slice(0, -1) : raw).trim();
    if (!word) continue;
    if (CJK.test(word)) {
      if (text.includes(word)) return word;
      continue;
    }
    const re = pattern(`(?<![\\p{L}\\p{N}])${escape(word).replace(/\s+/g, '\\s+')}${prefix ? '' : '(?![\\p{L}\\p{N}])'}`, 'u');
    if (re.test(text)) return word;
  }
  return null;
}

/** Parses "Name <a@b.c>, d@e.f" (commas or semicolons between them) into addresses. */
export function parseAddresses(raw: string): Address[] {
  const out: Address[] = [];
  const re = /\s*(?:"?([^"<,;]*?)"?\s*<([^>]+)>|([^\s,;<>]+@[^\s,;<>]+))\s*[,;]?/g;
  let m: RegExpExecArray | null;
  while ((m = re.exec(raw))) {
    const email = (m[2] ?? m[3] ?? '').trim();
    if (!email) continue;
    const name = (m[1] ?? '').trim();
    out.push({ email, name: name || null });
  }
  return out;
}

/** What a `mailto:` link asks to write. */
export interface Mailto {
  to: Address[];
  cc: Address[];
  bcc: Address[];
  subject: string;
  /** Plain text, its lines ending in \n. */
  body: string;
}

/** A part of a link with its %-escapes decoded; one that is not UTF-8 stays as written. */
function decodePart(s: string): string {
  try {
    return decodeURIComponent(s);
  } catch {
    return s.replace(/(?:%[0-9a-f]{2})+/gi, (run) => {
      try {
        return decodeURIComponent(run);
      } catch {
        return run;
      }
    });
  }
}

/**
 * The message a `mailto:` link asks for (RFC 6068): the addresses before the `?`, and the To, Cc,
 * Bcc, Subject and Body after it, whatever their case (Subject= as much as subject=). A `+` is a
 * plus, as in alex+news@example.com, not a space as in a web form.
 */
export function parseMailto(url: string): Mailto {
  const out: Mailto = { to: [], cc: [], bcc: [], subject: '', body: '' };
  const rest = url.replace(/^mailto:/i, '');
  const q = rest.indexOf('?');
  out.to.push(...parseAddresses(decodePart(q < 0 ? rest : rest.slice(0, q))));
  if (q < 0) return out;
  for (const pair of rest.slice(q + 1).split('&')) {
    const eq = pair.indexOf('=');
    const key = decodePart(eq < 0 ? pair : pair.slice(0, eq)).toLowerCase();
    const value = decodePart(eq < 0 ? '' : pair.slice(eq + 1));
    if (key === 'to' || key === 'cc' || key === 'bcc') out[key].push(...parseAddresses(value));
    else if (key === 'subject') out.subject ||= value;
    else if (key === 'body') out.body ||= value.replace(/\r\n?/g, '\n');
  }
  return out;
}
