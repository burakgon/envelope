// The back button and the back gesture of a phone. Each goes back one screen: the menu closes, then
// the conversation, then a folder other than the inbox, and only the first screen leaves the app.
//
// Whatever back closes says so as it opens (`nav.layer(close)`): the screens in PhoneShell, dialogs
// in actions/modal.ts, menus in Popover. The browser's history is then kept as long as there are
// layers, one entry for each. The history follows the app, never the other way round, so the two stay
// in step whatever closes a layer: back, Cancel, or an archived conversation.

import { ui } from './ui.svelte';

interface Layer {
  close: () => void;
}

/** What an entry of the history says: how many layers it has below it, and itself; `floor` as in Nav. */
type Entry = { envelope?: number; floor?: number } | null;

class Nav {
  private layers: Layer[] = [];
  /** The entries of the history above the first screen's. */
  private depth = 0;
  /**
   * 1 for an installed app that went to a provider's page to sign in and came back: below the first
   * screen lies that page now, and back would lead there. One more entry over it keeps back in the app.
   */
  private floor = 0;
  /** A `history.go` of our own is on its way: its popstate is nobody going back. */
  private going = false;
  private lost: ReturnType<typeof setTimeout> | null = null;
  private planned = false;
  private started = false;
  /** Says to the phone whether there is a step back, where the phone asks for one itself (`back`). */
  shell: ((leads: boolean) => void) | null = null;
  private leads = false;
  /** The browser has drawn the way back itself (a swipe from the edge): the screen need not slide away again. */
  drawn = false;

  /** Something back closes has opened, over everything opened before it. Returns what to call once it is gone. */
  layer(close: () => void): () => void {
    const layer = { close };
    this.layers.push(layer);
    this.plan();
    return () => {
      this.layers = this.layers.filter((l) => l !== layer);
      this.plan();
    };
  }

  /** One step back, asked for by the phone. */
  back() {
    this.layers.at(-1)?.close();
    this.plan();
  }

  /** Follows the history from now on (the app is there, with the screens a reload brought back). Returns how to stop. */
  start(): () => void {
    if (this.shell) return () => {};
    this.started = true;
    const here = history.state as Entry;
    this.depth = here?.envelope ?? 0;
    this.floor = here?.floor ?? 0;
    if (!here) {
      const own = matchMedia('(display-mode: standalone), (display-mode: fullscreen), (display-mode: minimal-ui)').matches;
      if (own && history.length > 1) this.floor = 1;
      history.replaceState({ envelope: 0, floor: this.floor }, '');
    }
    const pop = (e: PopStateEvent) => this.popped(e);
    window.addEventListener('popstate', pop);
    this.plan();
    return () => {
      this.started = false;
      window.removeEventListener('popstate', pop);
    };
  }

  /** Later, so that a menu closing as it opens a dialog leaves the history alone. */
  private plan() {
    if (this.planned) return;
    this.planned = true;
    setTimeout(() => {
      this.planned = false;
      this.settle();
    });
  }

  private settle() {
    if (this.shell) {
      const leads = !!this.layers.length;
      if (leads !== this.leads) this.shell((this.leads = leads));
      return;
    }
    if (!this.started || this.going) return;
    const want = ui.phone ? this.floor + this.layers.length : 0;
    while (this.depth < want) history.pushState({ envelope: ++this.depth, floor: this.floor }, '');
    if (this.depth > want) {
      this.going = true;
      // A browser that has nothing to go back to says nothing.
      this.lost = setTimeout(() => this.arrived((history.state as Entry)?.envelope ?? want), 1000);
      history.go(want - this.depth);
    }
  }

  private arrived(depth: number) {
    if (this.lost) clearTimeout(this.lost);
    this.lost = null;
    this.going = false;
    this.depth = depth;
    this.plan();
  }

  private popped(e: PopStateEvent) {
    const depth = (e.state as Entry)?.envelope ?? 0;
    if (this.going) return this.arrived(depth);
    this.depth = depth;
    this.drawn = !!(e as PopStateEvent & { hasUAVisualTransition?: boolean }).hasUAVisualTransition;
    // The last opened first. One that asks before it closes (an editor with changes) stays, and gets its entry back.
    for (const layer of this.layers.slice(Math.max(0, depth - this.floor)).reverse()) layer.close();
    this.plan();
    setTimeout(() => (this.drawn = false), 100);
  }
}

export const nav = new Nav();
