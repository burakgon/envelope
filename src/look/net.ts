// Whether there is a connection. Without one everything that is here can still be read, moved and written. What has to go
// out waits, and goes by itself as soon as there is one again.
import { api } from '../lib/api';

/** Envelope Cloud knows itself whether it can be reached. */
const cloud = api.cloud;
export const net = { on: cloud ? cloud.online() : navigator.onLine };
const tells: (() => void)[] = [];
export const onnet = (f: () => void) => void tells.push(f);
function say(on: boolean) {
  if (on === net.on) return;
  net.on = on;
  for (const f of tells) f();
}
if (cloud) cloud.onOnline(say);
else {
  addEventListener('online', () => say(true));
  addEventListener('offline', () => say(false));
}
