// Trusted Types: with `require-trusted-types-for 'script'` in the server's policy, the browser takes
// text for HTML or for the address of a script only from the policies named there. So a text that
// reaches `innerHTML` by mistake, now or in some later version, is refused or cleaned, not run.
//
//   envelope-frame    the page a message is put into (html.ts): ours, nothing of the message in it
//   default           whatever else comes as text (what the editor is given, templates): cleaned here
//   svelte-trusted-html, dompurify, ProseMirrorClipboard    the libraries' own
//   envelope-worker   the service worker's address (src/web/main.ts)

import DOMPurify from 'dompurify';

interface Policy {
  createHTML(text: string): unknown;
}
interface Factory {
  createPolicy(name: string, rules: { createHTML: (text: string) => string }): Policy;
}

/** A policy, or null where the browser has none or the page may not have this one. */
function policy(name: string, createHTML: (text: string) => string): Policy | null {
  const factory = (globalThis as { trustedTypes?: Factory }).trustedTypes;
  try {
    return factory?.createPolicy(name, { createHTML }) ?? null;
  } catch (e) {
    console.error(`envelope: no Trusted Types policy "${name}"`, e);
    return null;
  }
}

/**
 * HTML that is about to be read. Chromium loads the subtitles of a film (`<track>`) already then,
 * from a document that is never shown, so there are none in it.
 */
export const quiet = (html: string) => html.replace(/<track\b/gi, '<x-track');

const frame = policy('envelope-frame', (html) => html);
policy('default', (html) => DOMPurify.sanitize(quiet(html)) as string);

/** Marks a page written by this app, for `srcdoc`. Never with anything of a message in it. */
export const ownPage = (html: string) => (frame?.createHTML(html) ?? html) as string;
