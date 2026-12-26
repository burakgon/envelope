// Envelope as an app of its own on a phone. Chromium offers that with an event that comes once and early:
// src/web/main.ts loads this first. On an iPhone it is done by hand, in the browser's Share menu.

interface Offer extends Event {
  prompt(): Promise<unknown>;
}

class Install {
  #offer = $state.raw<Offer | null>(null);
  /** An iPhone or iPad, in a tab of its browser. */
  readonly byHand = __TARGET__ === 'web' && (navigator as { standalone?: boolean }).standalone === false;
  /** The steps for that are on screen (components/phone/InstallSheet). */
  explaining = $state(false);

  constructor() {
    if (__TARGET__ !== 'web') return;
    addEventListener('beforeinstallprompt', (e) => {
      // A computer's browser has a place of its own for it. On a phone it would come over the mail: we ask instead.
      if (matchMedia('(pointer: coarse)').matches) e.preventDefault();
      this.#offer = e as Offer;
    });
    addEventListener('appinstalled', () => (this.#offer = null));
  }

  get possible(): boolean {
    return this.byHand || this.#offer != null;
  }

  /** To be called by a tap: the browser asks for one, and takes each offer once. */
  start() {
    if (this.byHand) this.explaining = true;
    else {
      this.#offer?.prompt().catch(() => {});
      this.#offer = null;
    }
  }
}

export const install = new Install();
