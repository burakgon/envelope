// Walks through the interface on a phone, with a finger: serves the demo build (bun run build:demo) and tries one thing
// after the other in Chromium. Fails on any error of the page as well, on what is wider than the screen, and on whatever a
// finger would miss.
//
//   bun run build:demo && bun run e2e:phone
//   PARTS=phone              only what a finger does there; `folds` are phones that fold, `tablet` is a finger on a large screen,
//                            `fields` whatever one writes in with the keyboard up, `screens` what everything looks like
//   ONLY="archive|writes"    only the scenes with one of these words in their name
//   URL=http://127.0.0.1:5173/
//
// Also: DIST=folder with the build, JOBS=1, SHOTS=folder, SLOW=8, HEAD=1, CHROMIUM=/path (walk.mjs).
import { fileURLToPath } from 'node:url';
import { Thumb } from './thumb.mjs';
import { serve, walk } from './walk.mjs';

const wanted = process.env.PARTS?.split(',') ?? ['hands', 'phone', 'folds', 'tablet', 'fields', 'screens'];
const scenes = (await Promise.all(wanted.map((p) => import(`./scenes/${p}.mjs`)))).flatMap((m) => m.default);
const site = process.env.URL ? null : await serve(process.env.DIST ?? fileURLToPath(new URL('../dist-demo', import.meta.url)));
const failed = await walk(process.env.URL ?? site.url, scenes, {
  hand: Thumb,
  touch: true,
  size: [390, 844],
  session: { 'envelope.demo.banner': 'hidden', 'envelope.look.opened': '1' },
  local: { 'envelope.look.ways': '1' },
});
site?.close();
process.exit(failed ? 1 : 0);
