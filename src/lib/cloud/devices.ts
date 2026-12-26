import { t } from '../i18n';

/** What the server calls a browser that nobody has named (envelope-accounts, session.rs). */
const NAME = /^(Edge|Opera|Samsung Internet|Vivaldi|Yandex Browser|Firefox|Chrome|Chromium|Safari|Browser)(?: on (iPhone|iPad|Android|ChromeOS|Windows|macOS|Linux|FreeBSD))?$/;

/** That name in the language of the person. One they gave it themselves stays as it is. */
export function deviceName(name: string): string {
  const [, browser, system] = NAME.exec(name) ?? [];
  if (!browser) return name;
  const app = browser === 'Browser' ? t('cloud.deviceBrowser') : browser;
  return system ? t('cloud.deviceName', { app, system }) : app;
}
