#!/usr/bin/env bun
// What would make everything that moves stutter, and is easily written without noticing.
//
//   bun run smooth:check          errors fail the run (exit code 1)
//
// - `:has(` and `[style` in a stylesheet: with one of them anywhere, browsers look through the rules of the whole page
//   again at every change of a class or of an inline style, and what moves changes those in every picture. A class says
//   the same.
// - A blur behind something nobody sees (`opacity: 0`, `visibility: hidden`): it costs as much as if one saw it.
// - `innerWidth` and `innerHeight` in src/look: on Android the whole page is laid out anew for each time they are asked
//   for. src/look/kit/win.ts knows them.
import { readFileSync, readdirSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('..', import.meta.url));
const files = (dir, ends) => readdirSync(join(root, dir), { recursive: true, withFileTypes: true }).filter((f) => f.isFile() && ends.test(f.name)).map((f) => join(f.parentPath, f.name));
let errors = 0;
const error = (file, text, at, says) => {
  errors++;
  console.error(`  ✗ ${relative(root, file)}:${text.slice(0, at).split('\n').length}: ${says}`);
};
/** Without its comments, but as long as before, so that the lines stay the same. */
const bare = (css) => css.replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, ' '));

const styles = files('src', /\.(css|svelte)$/).map((file) => {
  const text = readFileSync(file, 'utf8');
  if (file.endsWith('.css')) return { file, text: bare(text) };
  // In a component only what is between <style> and </style>
  const own = [...text.matchAll(/<style[^>]*>([\s\S]*?)<\/style>/g)];
  let out = text.replace(/[^\n]/g, ' ');
  for (const m of own) out = out.slice(0, m.index) + bare(m[0]) + out.slice(m.index + m[0].length);
  return { file, text: out.replace(/<\/?style[^>]*>/g, (t) => ' '.repeat(t.length)) };
});
for (const { file, text } of styles) {
  for (const m of text.matchAll(/:has\(|\[style\b/g)) error(file, text, m.index, `"${m[0]}" in a selector. Give it a class instead.`);
  for (const m of text.matchAll(/\{([^{}]*)\}/g))
    if (/(^|[;\s])backdrop-filter:(?!\s*none)/.test(m[1]) && /(^|[;\s])(opacity:\s*0|visibility:\s*hidden)\s*(;|$)/.test(m[1])) error(file, text, m.index, 'a blur behind something nobody sees. Give it one only while it is seen.');
}
const asks = /(?<![\w.])(?:window\.)?inner(?:Width|Height)\b/g;
for (const file of files('src/look', /\.(ts|svelte)$/)) {
  if (/look\/(kit\/win|phone\/safe)\.ts$/.test(file.replaceAll('\\', '/'))) continue;
  const text = readFileSync(file, 'utf8');
  for (const m of text.matchAll(asks)) error(file, text, m.index, `"${m[0]}". Ask \`win\` in src/look/kit/win.ts instead.`);
}
console.log(errors ? `${errors} would make it stutter.` : `${styles.length} files with styles, and nothing in them that would make it stutter.`);
process.exit(errors ? 1 : 0);
