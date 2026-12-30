// Where the system leaves the frame of its windows to us, there is a strip above everything. One moves the window with
// it, and three buttons lie at its end, where everybody looks for them. The ground goes up into it, and it is the ground
// that draws the round corners, too (kit/liquid.ts).
//
// On a Mac the corners are the system's, and so are the buttons: three lights at the beginning of the strip
// (src-tauri/src/mac/window.rs). They stay as large as they are when everything else is made larger, and so does it.
import { api } from '../lib/api';
import { t } from '../lib/i18n';
import { ui } from '../lib/stores/ui.svelte';
import { mac } from '../lib/utils/keys';
import { draw, h, type Own } from './kit/dom';
import { I } from './kit/icons';

/** `?roof=1` shows it in the demo, too. */
const shown = __TARGET__ === 'demo' && new URLSearchParams(location.search).has('roof');
const button = (name: string, icon: Own, does: () => unknown) => h('button', { type: 'button', tabIndex: -1, title: name, 'aria-label': name, onclick: does }, h('i', { html: icon }));
const larger = button(t('window.maximize'), I.larger, () => api.window.toggleMaximize());
const lights = __TARGET__ === 'desktop' && mac;
/** Pressed twice it makes the window as large as it can be: that is how it is everywhere. */
export const roof = h('div.roof', { 'data-tauri-drag-region': '', hidden: true }, ...(lights ? [] : [button(t('window.minimize'), I.lower, () => api.window.minimize()), larger, button(t('common.close'), I.close, () => api.window.close())]));

let full = false;
/** How high it is now, and how round the corners of the window are: -1 where the system draws them. */
export function roofed(): [high: number, round: number] {
  if (lights) return [(roof.hidden = ui.maximized) ? 0 : 26 / ui.settings.zoom, -1];
  const on = shown || (__TARGET__ === 'desktop' && !ui.settings.nativeTitlebar);
  roof.hidden = !on;
  if (full !== ui.maximized) (full = ui.maximized), draw(larger.firstElementChild!, full ? I.smaller : I.larger);
  roof.classList.toggle('full', full);
  const root = document.documentElement;
  on ? (root.dataset.roof = full ? 'full' : '') : delete root.dataset.roof;
  return on ? [26, full ? 0 : 16] : [0, -1];
}
