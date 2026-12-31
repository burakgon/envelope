// Newer versions of Envelope. The backend looks for them, fetches them and starts them when nobody
// would notice (src-tauri/src/updates.rs), unless that is turned off in Settings → About. Here the
// person hears of one, and has it now with a click.

import { api } from '../api';
import type { Release } from '../api';
import { t } from '../i18n';
import { zoomPercent as percent } from '../utils/zoom';
import { compose } from './compose.svelte';
import { mail } from './mail.svelte';
import { quiet, shown } from './release';
import { errorMessage, toasts } from './toasts.svelte';
import { ui } from './ui.svelte';

/** Resolves once somebody can see the window, which may be hidden while it loads. */
const seen = () =>
  new Promise<void>((resolve) => {
    const look = () => {
      if (document.hidden) return;
      document.removeEventListener('visibilitychange', look);
      resolve();
    };
    document.addEventListener('visibilitychange', look);
    look();
  });

class Updates {
  available = $state<Release | null>(null);
  checking = $state(false);
  /** The person wants it now: it is fetched, unless it is here, and started. */
  coming = $state(false);
  /** How much of it is here, from 0 to 1. */
  part = $state(0);
  private started = false;

  /** The notice for the sidebar: a newer version that was not put away, once there is something to do about it. */
  notice = $derived.by(() => {
    const release = this.available;
    if (!release || (release.fetching && !this.coming) || release.refused) return null;
    return ui.settings.dismissedUpdate === release.version ? null : release;
  });

  start() {
    if (this.started) return;
    this.started = true;
    void this.welcome().catch(() => {});
    // The server has the newest one, and a browser gets it from there.
    if (api.platform === 'web') return;
    api.updates.onFound((release) => this.found(release));
    api.updates.onProgress((done) => (this.part = done / 100));
    // Nobody is at the computer. What would be lost can only be known here.
    api.updates.onRestartAsked(() => {
      if (quiet()) void api.updates.restart(shown());
    });
    // Found before this main window was made.
    api.updates.find('known').then((release) => (this.available ??= release), () => {});
  }

  /** On a phone there is no sidebar, where the notice would stand. It is said once; the menu of the places keeps it. */
  private found(release: Release | null) {
    this.available = release;
    // One that is here takes the place of this one by itself, once nobody looks.
    if (!ui.phone || !this.notice || !release?.installs || release.installed) return;
    ui.set('dismissedUpdate', release.version);
    const action = { label: t('updates.install'), run: () => this.shows(release) };
    toasts.show(t('updates.available', { version: release.version }), { duration: 12_000, action });
  }

  /** Does it where one sees how far it is. */
  shows(release: Release) {
    ui.open('settings', 'about');
    void this.act(release);
  }

  /** Says once that this is a newer Envelope than the last one: here, or with this account on the web. */
  private async welcome() {
    const web = api.platform === 'web';
    // What a server says of itself may be newer than the page that is open here.
    const version = web ? __VERSION__ : (await api.info()).version;
    const last = ui.settings.lastVersion;
    if (last === version) return;
    await seen();
    const older = !!last && version.localeCompare(last, 'en', { numeric: true }) < 0;
    // An account may be open somewhere in an older one, for as long as nobody loads that again.
    if (older && web) return;
    ui.set('lastVersion', version);
    // Whoever has just come has not seen another. Before 0.9.0, nothing was kept on the web.
    if (older || (!last && !(web && mail.accounts.length))) return;
    const action = { label: t('updates.whatsNew'), run: () => ui.open('news') };
    toasts.show(t('updates.updated', { version }), { kind: 'success', duration: 12_000, action });
  }

  /** Looks now, as the person asks, and says what was found. */
  async check() {
    if (this.checking) return;
    this.checking = true;
    let found: Release | null = null;
    try {
      found = await api.updates.find('now');
      toasts.show(found ? t('updates.available', { version: found.version }) : t('updates.upToDate'), { kind: 'success' });
    } catch (e) {
      toasts.error(t('updates.failed', { error: errorMessage(e) }));
      return;
    } finally {
      this.checking = false;
    }
    this.available = found;
    if (!found?.installs || found.installed || found.refused || !ui.settings.checkUpdates) return;
    this.available = { ...found, fetching: true };
    // What fails here waits for the next look, or for the person.
    this.available = await api.updates.install(false).catch(() => found);
  }

  /** What there is to do about it: everything, up to the new version on screen. */
  async act(release: Release) {
    if (!release.installs) return api.openUrl(release.url);
    if (this.coming) return;
    this.coming = true;
    this.part = 0;
    try {
      if (!release.installed) this.available = await api.updates.install(true);
      // What is being written is saved, and open again afterwards. What cannot be saved has said so.
      const writing = await compose.saveAll();
      if (!writing) return;
      // By then this one has ended, unless a phone has asked the person, and they thought better of it.
      if ((await api.updates.restart(shown(writing))) !== false) await new Promise((r) => setTimeout(r, 10_000));
    } catch (e) {
      toasts.error(t('updates.installFailed', { error: errorMessage(e) }));
    } finally {
      this.coming = false;
    }
  }

  /** What the button for it says: what comes next, or how far it is. */
  label(release: Release): string {
    // A phone puts it in the place of this one, and does not start it.
    const phone = api.platform === 'phone';
    if (this.coming) return release.installed ? t(phone ? 'updates.taking' : 'updates.starting') : t('updates.fetching', { percent: percent(this.part) });
    if (release.installed) return t(phone ? 'updates.install' : 'updates.restart');
    return t(release.installs ? 'updates.install' : 'updates.download');
  }
}

export const updates = new Updates();
