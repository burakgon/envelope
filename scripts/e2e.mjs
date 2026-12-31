// Walks through the interface as a person would, with mouse and keys: serves the demo build (bun run build:demo) and
// tries one thing after the other in Chromium. Fails on any error of the page as well.
//
//   bun run build:demo && bun run e2e
//   ONLY="archive|writes" bun run e2e     only the scenes with one of these words in their name
//   URL=http://127.0.0.1:5173/            a demo that runs already, instead of the build
//
// Also: DIST=folder with the build, JOBS=1, SHOTS=folder, SLOW=8, HEAD=1, CHROMIUM=/path (walk.mjs).
import { fileURLToPath } from 'node:url';
import { serve, walk } from './walk.mjs';

const parts = ['basics', 'mail', 'reading', 'writing', 'calendar', 'todo', 'people', 'search', 'settings', 'accounts', 'updates', 'carry', 'window', 'edges', 'keys'];
const wanted = process.env.PARTS?.split(',') ?? parts;
const scenes = (await Promise.all(wanted.map((p) => import(`./scenes/${p}.mjs`)))).flatMap((m) => m.default);
const site = process.env.URL ? null : await serve(process.env.DIST ?? fileURLToPath(new URL('../dist-demo', import.meta.url)));
const failed = await walk(process.env.URL ?? site.url, scenes, { session: { 'envelope.demo.banner': 'hidden', 'envelope.look.opened': '1' } });
site?.close();
process.exit(failed ? 1 : 0);
