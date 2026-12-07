// The interface's i18n module keeps its state in Svelte runes and finds its catalogs through Vite,
// which only a build provides; the tests that run the interface's own modules in Bun put a
// stand-in in its place.
import { plugin } from 'bun';
import { fileURLToPath } from 'node:url';

const index = fileURLToPath(new URL('../src/lib/i18n/index.ts', import.meta.url));

/** Loads the module whose source is `source` wherever the interface imports its i18n module. */
export function i18nStandIn(source) {
  plugin({
    name: 'i18n stand-in',
    setup(build) {
      const filter = new RegExp(`^${index.replace(/[.*+?^${}()|[\]\\/]/g, '\\$&')}$`);
      build.onLoad({ filter }, () => ({ contents: source, loader: 'js' }));
    },
  });
}
