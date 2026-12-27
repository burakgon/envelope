import type { Plugin } from 'vite';

/** The routes of the server (docs/CLOUD.md) that the web app and its pages use. */
const ROUTES = ['/api', '/auth', '/oauth/', '/connect', '/mcp', '/.well-known', '/privacy', '/terms', '/changelog'];

/** What the page says of itself to whoever reads it without running it. */
const ABOUT = 'Envelope brings your mail, calendars, contacts and tasks together in one app, on every device.';

/**
 * Envelope Cloud's web app. It has an entry of its own (src/web/main.ts), which finds out who is
 * signed in before it loads the app. `bun run dev:web` serves it with the routes of a server on
 * this computer (ENVELOPE_SERVER, else scripts/web-server.mjs).
 */
export function web(): Plugin {
  const server = process.env.ENVELOPE_SERVER ?? 'http://localhost:18600';
  return {
    name: 'envelope-web',
    config: ({ build }) => ({
      build: { outDir: build?.outDir ?? 'dist-web', emptyOutDir: true },
      server: {
        port: Number(process.env.PORT ?? 1421),
        // Passkeys are made for a name, not for an address.
        host: 'localhost',
        proxy: Object.fromEntries(ROUTES.map((route) => [route, { target: server, bypass: page }])),
      },
    }),
    transformIndexHtml: {
      order: 'pre',
      handler: (html) =>
        html
          .replace('/src/main.ts', '/src/web/main.ts')
          .replace('<title>', `<meta name="description" content="${ABOUT}" />\n    <title>`)
          .replace('<div id="app"></div>', `<div id="app"></div>\n    <noscript>${ABOUT} It needs JavaScript. <a href="/privacy">Privacy</a> <a href="/terms">Terms</a></noscript>`),
    },
  };

  /** The page an agent sends the person to is the app's own. */
  function page(req: { url?: string; method?: string }) {
    if (req.method === 'GET' && req.url?.startsWith('/oauth/authorize')) return '/index.html';
  }
}
