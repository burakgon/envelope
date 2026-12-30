// Whether there is a connection. Without one everything that is here can still be read, moved and written. What has to go
// out waits, and goes by itself as soon as there is one again.
import { api } from '../lib/api';
import { t } from '../lib/i18n';

/** Envelope Cloud knows itself whether it can be reached. */
const cloud = api.cloud;
export const net = {
  on: cloud ? cloud.online() : navigator.onLine,
  /** That there is none is worth a word by now. */
  away: false,
  /** There is one, and it is Envelope that doesn't answer. */
  ours: false,
  /** What was changed without one, and is changed everywhere as soon as it is back. */
  waits: cloud?.waiting() ?? 0,
};
const tells: (() => void)[] = [];
export const onnet = (f: () => void) => void tells.push(f);
const told = () => tells.forEach((f) => f());
let later = 0;
function lasts() {
  if (net.on) return;
  net.away = true;
  net.ours = !!cloud && navigator.onLine;
  told();
}
function say(on: boolean) {
  if (on === net.on) return;
  net.on = on;
  window.clearTimeout(later);
  if (on) (net.away = net.ours = false), told();
  // Somebody's server that starts anew is only gone for a moment.
  else if (cloud && navigator.onLine) later = window.setTimeout(lasts, 2500);
  else lasts();
}
if (cloud) {
  cloud.onOnline(say);
  cloud.onWaiting((n) => ((net.waits = n), net.away && told()));
  addEventListener('offline', () => net.on || net.away || lasts());
} else {
  addEventListener('online', () => say(true));
  addEventListener('offline', () => say(false));
}
if (!net.on) later = window.setTimeout(lasts, 600);
/** What there is to know without one: how much of what one has done waits for it. */
export const noNet = () => (net.waits ? t(net.ours ? 'cloud.awayWaiting' : 'cloud.offlineWaiting', { count: net.waits }) : t(net.ours ? 'cloud.away' : 'cloud.offline'));
