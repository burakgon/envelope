// What makes the web app one that a phone installs: the manifest, the icons, the tags that browsers read
// before any script runs, and the service worker (src/service-worker.ts). The demo gets the tags of the page.

import { createHash } from 'node:crypto';
import { readFileSync, readdirSync } from 'node:fs';
import { build, type HtmlTagDescriptor, type Plugin } from 'vite';

const here = (path: string) => new URL(path, import.meta.url);
const ICONS = here('./packaging/icons/web/');
const LOCALES = here('./src/lib/i18n/locales/');

/** `--night` on a phone (src/look/style/phone.css). The app sets the colour of the theme chosen in it as it starts (src/lib/utils/pwa.svelte.ts). */
const BACKGROUND = { light: '#f3f3f3', dark: '#050505' };

/** What the worker says by itself: the keys it uses. */
const WORDS = [
  'native.notify.newMessages',
  'native.notify.archive',
  'native.notify.markRead',
  'native.notify.noReply',
  'native.notify.followUp',
  'native.notify.notSent',
  'native.notify.unclear',
  'native.notify.unclearText',
  'native.reminder.now',
  'native.reminder.inOneMinute',
  'native.reminder.inMinutes',
  'native.reminder.inHours',
  'native.reminder.inWholeHours',
  'native.task.dueNow',
  'native.task.overdue',
  'native.task.complete',
];

/** Letters that every language of the interface needs; those of other scripts are kept when mail has them. */
const LATIN = /inter-latin-/;

type Catalog = Record<string, string>;
const catalogs = () =>
  Object.fromEntries(
    readdirSync(LOCALES)
      .filter((name) => name.endsWith('.json'))
      .map((name) => [name.slice(0, -5), JSON.parse(readFileSync(new URL(name, LOCALES), 'utf8')) as Catalog]),
  );

/** One for each language: browsers take the names of the shortcuts from it. All are the same app, by their `id`. */
const manifestOf = (language: string, words: Catalog) => ({
  id: '/',
  name: 'Envelope',
  short_name: 'Envelope',
  lang: language,
  start_url: '/',
  scope: '/',
  display: 'standalone',
  // Seen while it starts, before anything knows which theme it has. Dark hurts nobody's eyes at night, and so is the page to sign in.
  background_color: BACKGROUND.dark,
  theme_color: BACKGROUND.dark,
  categories: ['productivity', 'utilities'],
  icons: [
    { src: '/icons/icon-192.png', sizes: '192x192', type: 'image/png' },
    { src: '/icons/icon-512.png', sizes: '512x512', type: 'image/png' },
    { src: '/icons/maskable-192.png', sizes: '192x192', type: 'image/png', purpose: 'maskable' },
    { src: '/icons/maskable-512.png', sizes: '512x512', type: 'image/png', purpose: 'maskable' },
    // For home screens that give all icons one colour.
    { src: '/icons/monochrome-512.png', sizes: '512x512', type: 'image/png', purpose: 'monochrome' },
  ],
  // The addresses are read in src/lib/utils/launch.ts.
  shortcuts: [
    { name: words['native.tray.compose'], url: '/?open=compose', icons: [{ src: '/icons/compose-96.png', sizes: '96x96', type: 'image/png' }] },
    { name: words['sidebar.modeCalendar'], url: '/?open=calendar', icons: [{ src: '/icons/calendar-96.png', sizes: '96x96', type: 'image/png' }] },
  ],
  share_target: { action: '/', method: 'GET', enctype: 'application/x-www-form-urlencoded', params: { title: 'share-title', text: 'share-text', url: 'share-url' } },
  protocol_handlers: [
    { protocol: 'mailto', url: '/?mailto=%s' },
    { protocol: 'webcal', url: '/?webcal=%s' },
  ],
});

export const manifestName = (language: string) => (language === 'en' ? 'manifest.webmanifest' : `manifest.${language}.webmanifest`);

const meta = (name: string, content: string, more = {}): HtmlTagDescriptor => ({ tag: 'meta', attrs: { name, content, ...more }, injectTo: 'head' });

export function pwa(mode: string): Plugin | false {
  if (mode !== 'web' && mode !== 'demo') return false;
  const installed = mode === 'web';
  return {
    name: 'envelope-pwa',
    // After the page and the styles are written: the worker names them.
    enforce: 'post',

    transformIndexHtml: {
      order: 'pre',
      handler: (html) => ({
        // Up to the edges of the screen: the app keeps away from the camera by itself, and makes room for the keyboard (src/look/phone/safe.ts).
        html: html.replace(
          /<meta name="viewport"[^>]*>/,
          '<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover, interactive-widget=resizes-visual" />',
        ),
        tags: [
          meta('theme-color', BACKGROUND.light, { media: '(prefers-color-scheme: light)' }),
          meta('theme-color', BACKGROUND.dark, { media: '(prefers-color-scheme: dark)' }),
          // A number in a subject is not a phone number.
          meta('format-detection', 'telephone=no'),
          ...(installed
            ? [
                { tag: 'link', attrs: { rel: 'manifest', href: '/manifest.webmanifest' }, injectTo: 'head' as const },
                { tag: 'link', attrs: { rel: 'apple-touch-icon', href: '/icons/apple-touch-180.png' }, injectTo: 'head' as const },
                meta('apple-mobile-web-app-title', 'Envelope'),
                meta('mobile-web-app-capable', 'yes'),
              ]
            : []),
        ],
      }),
    },

    async generateBundle(_, bundle) {
      if (!installed) return;
      const words = catalogs();
      for (const name of readdirSync(ICONS)) this.emitFile({ type: 'asset', fileName: `icons/${name}`, source: readFileSync(new URL(name, ICONS)) });
      for (const [language, catalog] of Object.entries(words)) {
        this.emitFile({ type: 'asset', fileName: manifestName(language), source: JSON.stringify(manifestOf(language, catalog)) });
      }

      const files = ['/', '/favicon-night.svg', '/favicon-day.svg', '/icons/icon-192.png', '/icons/badge-96.png'];
      const later: string[] = [];
      const languages: Record<string, string> = {};
      let entry = '';
      for (const file of Object.values(bundle)) {
        if (!file.fileName.startsWith('assets/')) continue;
        const path = `/${file.fileName}`;
        const language = file.type === 'chunk' && /\/locales\/([\w-]+)\.json$/.exec(file.facadeModuleId ?? '')?.[1];
        if (language) languages[language] = path;
        if (file.type === 'chunk' && file.isEntry) entry = path;
        const notes = file.type === 'chunk' && !!file.facadeModuleId?.includes('/CHANGELOG.md');
        // Pictures are for places where there is nothing: the app fetches them once it has started (src/look/empty.ts).
        (language || notes || path.endsWith('.webp') || (path.endsWith('.woff2') && !LATIN.test(path)) ? later : files).push(path);
      }
      const page = bundle['index.html'];
      if (!entry || page?.type !== 'asset') this.error('The service worker needs the page and its script.');

      const version = createHash('sha256').update(JSON.stringify([files.sort(), later.sort(), String(page.source)])).digest('hex').slice(0, 12);
      const said = Object.fromEntries(Object.entries(words).map(([l, catalog]) => [l, Object.fromEntries(WORDS.map((key) => [key, catalog[key]]))]));
      this.emitFile({ type: 'asset', fileName: 'service-worker.js', source: await worker({ version, entry, files, later, languages, words: said }) });
    },
  };
}

/** The worker, in one file of its own: it runs apart from the app. */
async function worker(knows: object): Promise<string> {
  const result = await build({
    configFile: false,
    publicDir: false,
    logLevel: 'warn',
    define: { __WORKER__: JSON.stringify(knows) },
    build: {
      target: 'safari16',
      write: false,
      rolldownOptions: {
        input: here('./src/service-worker.ts').pathname,
        output: { format: 'iife', entryFileNames: 'service-worker.js' },
      },
    },
  });
  const [output] = [result].flat();
  if (!output || !('output' in output) || output.output.length !== 1) throw new Error('The service worker did not become one file.');
  return output.output[0].code;
}
