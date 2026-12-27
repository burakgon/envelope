// Newer versions of Envelope: looked for a little after start and then once a day, unless turned off
// in Settings → About. Only GitHub is asked for the latest release; nothing about the user goes out.
// Where Envelope can put it in its own place it does so meanwhile, and a restart is all that is left.

import { api } from '../api';
import type { Release } from '../api';
import { t } from '../i18n';
import { compose } from './compose.svelte';
import { errorMessage, toasts } from './toasts.svelte';
import { ui } from './ui.svelte';

const DAY = 86_400_000;

class Updates {
  available = $state<Release | null>(null);
  checking = $state(false);
  /** It is being fetched: because the person said so, or by itself. */
  fetching = $state<'asked' | 'quietly' | null>(null);
  private started = false;

  /** The notice for the sidebar: a newer version that was not put away, once there is something to do about it. */
  notice = $derived(
    this.available && this.fetching !== 'quietly' && ui.settings.dismissedUpdate !== this.available.version ? this.available : null,
  );

  start() {
    if (this.started) return;
    this.started = true;
    // What was found before this main window was made, at once (the backend keeps it).
    if (ui.settings.checkUpdates) api.newerRelease('known').then((r) => (this.available ??= r), () => {});
    setTimeout(() => this.check(), 20_000);
    setInterval(() => this.check(), DAY);
  }

  /** Looks (unless it looked lately); asked for by the user (`manual`), it looks now and says what it found. */
  async check(manual = false) {
    if ((!manual && !ui.settings.checkUpdates) || this.checking) return;
    this.checking = true;
    try {
      this.available = await api.newerRelease(manual ? 'now' : 'kept');
      if (manual) toasts.show(this.available ? t('updates.available', { version: this.available.version }) : t('updates.upToDate'), { kind: 'success' });
    } catch (e) {
      if (manual) toasts.error(t('updates.failed', { error: errorMessage(e) }));
    } finally {
      this.checking = false;
    }
    if (ui.settings.checkUpdates) await this.install(false);
  }

  /** Puts it in the place of this Envelope. What went wrong is said to who asked for it. */
  async install(asked = true) {
    if (!this.available?.installs || this.available.installed) return;
    if (this.fetching) {
      if (asked) this.fetching = 'asked';
      return;
    }
    this.fetching = asked ? 'asked' : 'quietly';
    try {
      this.available = await api.installRelease(asked);
    } catch (e) {
      if (this.fetching === 'asked') toasts.error(t('updates.installFailed', { error: errorMessage(e) }));
    } finally {
      this.fetching = null;
    }
  }

  /** Starts Envelope anew, with what is being written saved. */
  async restart() {
    await compose.closeAll();
    await api.restart();
  }

  /** What there is to do about it. */
  act(release: Release) {
    if (release.installed) return this.restart();
    if (release.installs) return this.install();
    return api.openUrl(release.url);
  }
}

export const updates = new Updates();
