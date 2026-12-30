// What a browser gives an installed app, for the web app: the colour around it, the number on its icon,
// and its next version. The worker itself is src/service-worker.ts, registered by src/web/main.ts.

import { i18n, t } from '../i18n';
import { compose } from '../stores/compose.svelte';
import { mail } from '../stores/mail.svelte';
import { toasts } from '../stores/toasts.svelte';
import { ui } from '../stores/ui.svelte';
import { install } from './install.svelte';

type Badging = Navigator & { setAppBadge?: (n?: number) => Promise<void>; clearAppBadge?: () => Promise<void> };

/** Started from an icon of its own, not from a tab. */
const isInstalled = () => matchMedia('(display-mode: standalone)').matches;

/** That the app can be installed was said on this phone. */
const SAID = 'envelope.install.said';

/** Follows the app until told to stop. */
export function startPwa(): () => void {
  const installed = isInstalled();
  const off = $effect.root(() => {
    // The bars of the phone around the app have its background.
    $effect(() => {
      void [ui.isDark, ui.phone];
      // The app takes its colours first.
      const soon = requestAnimationFrame(paint);
      return () => cancelAnimationFrame(soon);
    });
    // Unread in the inboxes, on the icon if there is one.
    $effect(() => {
      if (installed) badge(mail.inboxUnread);
    });
    // Once, and after a while: there is mail to come back for by then.
    const offer = $derived(!installed && ui.phone && install.possible && mail.accounts.length > 0);
    $effect(() => {
      if (!offer || localStorage.getItem(SAID)) return;
      const soon = setTimeout(() => {
        localStorage.setItem(SAID, '1');
        toasts.show(t('phone.installOffer'), { duration: 12_000, action: { label: t('phone.installNow'), run: () => install.start() } });
      }, 30_000);
      return () => clearTimeout(soon);
    });
    // Notifications are written while no page is open: the worker is told the language now. The
    // shortcuts of the app's icon have their words from its manifest, one for each language (vite.pwa.ts).
    $effect(() => {
      const language = i18n.lang;
      const manifest = document.querySelector<HTMLLinkElement>('link[rel="manifest"]');
      if (manifest) manifest.href = language === 'en' ? '/manifest.webmanifest' : `/manifest.${language}.webmanifest`;
      navigator.serviceWorker?.ready.then((r) => r.active?.postMessage({ type: 'language', language, installed })).catch(() => {});
    });
  });
  const stop = watchUpdates();
  // A phone ends an app that it put away without another word.
  const away = () => document.visibilityState === 'hidden' && compose.saveNow();
  document.addEventListener('visibilitychange', away);
  return () => {
    off();
    stop();
    document.removeEventListener('visibilitychange', away);
  };
}

/** The colour of the browser's own bars: the background of the app as it is now. */
export function paint() {
  const color = getComputedStyle(document.querySelector('.look') ?? document.documentElement).getPropertyValue('--night').trim();
  if (!color) return;
  let meta = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]:not([media])');
  if (!meta) {
    // The two of the page (one for each theme of the system) give way to the theme chosen here.
    document.querySelectorAll('meta[name="theme-color"]').forEach((m) => m.remove());
    meta = document.createElement('meta');
    meta.name = 'theme-color';
    document.head.append(meta);
  }
  meta.content = color;
}

function badge(count: number) {
  const nav = navigator as Badging;
  // Refused by a phone that may not notify: the number is a kind of notification there.
  (count > 0 ? nav.setAppBadge?.(count) : nav.clearAppBadge?.())?.catch(() => {});
}

/**
 * A new version waits until every window of the old one is gone, which is the next start. Whoever does
 * not want to wait says so in a toast; then the page is loaded again, after what is written is saved.
 */
function watchUpdates(): () => void {
  const sw = navigator.serviceWorker;
  if (!sw) return () => {};
  let accepted = false;
  let gone = false;
  // What is being written is saved first.
  const again = () => compose.closeAll().finally(() => location.reload());
  const offer = (worker: ServiceWorker) => {
    // The very first one: there is no older version to replace.
    if (gone || !sw.controller) return;
    toasts.show(t('phone.updateReady'), {
      duration: 0,
      action: {
        label: t('phone.updateNow'),
        run: () => {
          // Accepted in another window already: it is only this page that is old.
          if (worker.state !== 'installed') return void again();
          accepted = true;
          worker.postMessage({ type: 'take-over' });
        },
      },
    });
  };
  const watch = (r: ServiceWorkerRegistration) => {
    if (r.waiting) offer(r.waiting);
    r.addEventListener('updatefound', () => {
      const next = r.installing;
      next?.addEventListener('statechange', () => next.state === 'installed' && offer(next));
    });
  };
  sw.ready.then(watch).catch(() => {});
  const changed = () => {
    if (!accepted) return;
    accepted = false;
    void again();
  };
  sw.addEventListener('controllerchange', changed);
  // A phone keeps the app for days without loading it: it asks for a new version as it comes back, not more than hourly.
  let asked = Date.now();
  const back = () => {
    if (document.visibilityState !== 'visible' || Date.now() - asked < 3_600_000) return;
    asked = Date.now();
    sw.getRegistration().then((r) => r?.update()).catch(() => {});
  };
  document.addEventListener('visibilitychange', back);
  return () => {
    gone = true;
    sw.removeEventListener('controllerchange', changed);
    document.removeEventListener('visibilitychange', back);
  };
}
