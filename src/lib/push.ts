// Notifications while Envelope is closed, sent by the server through the browser (web push).
//
// What shows them is the service worker (`src/service-worker.ts`); this only signs up and off.

import type { CloudApi } from './api';
import { json } from './cloud/http';
import { isOwn } from './cloud/person';
import { t } from './i18n';

/** Whose notifications this browser gets, and since which session of theirs. */
const WHOSE = 'envelope.cloud.push';

const works = () => 'serviceWorker' in navigator && 'PushManager' in window && 'Notification' in window;

/** Without the person's yes there is no subscription, and nothing to ask the browser: WebKit without push ends the page over it. */
const allowed = () => works() && Notification.permission === 'granted';

/** The worker, once there is one: in development there is none, and nothing would ever answer. */
async function worker(): Promise<ServiceWorkerRegistration | null> {
  if (!works() || !(await navigator.serviceWorker.getRegistration())) return null;
  return navigator.serviceWorker.ready;
}

/**
 * At the start. A session that was ended took its notifications with it at the server, and the browser knows
 * nothing of that: for the same person it is signed up again, and nobody else gets them.
 */
export async function keepPush(person: string, session: string): Promise<void> {
  const subscription = allowed() ? await (await worker())?.pushManager.getSubscription() : null;
  if (!subscription) return;
  const [whose, since] = (localStorage.getItem(WHOSE) ?? '').split(' ');
  if (!isOwn() || (whose && whose !== person)) return dropPush();
  if (since === session) return;
  await json('/api/push', { body: subscription.toJSON() });
  localStorage.setItem(WHOSE, `${person} ${session}`);
}

/** After signing out: the server forgot this browser with the session. */
export async function dropPush(): Promise<void> {
  localStorage.removeItem(WHOSE);
  if (allowed()) await (await (await worker())?.pushManager.getSubscription())?.unsubscribe();
}

export async function pushState(): ReturnType<CloudApi['push']['state']> {
  if (!isOwn()) return 'shared';
  const registration = await worker();
  if (!registration) return 'unsupported';
  if (Notification.permission === 'denied') return 'denied';
  return allowed() && (await registration.pushManager.getSubscription()) ? 'on' : 'off';
}

/** Call from a click: browsers only ask then. */
export async function enablePush(person: string, session: string): Promise<void> {
  // Asked first, while it is still the click that asks.
  const answer = await Notification.requestPermission();
  // The question was closed without an answer: nothing is blocked, and the next click asks again.
  if (answer === 'default') return;
  if (answer !== 'granted') throw { kind: 'cancelled', message: t('cloud.push.denied') };
  const registration = await worker();
  if (!registration) throw { kind: 'error', message: t('cloud.push.unsupported') };
  const { key } = await json<{ key: string | null }>('/api/push/key');
  if (!key) throw { kind: 'error', message: t('cloud.push.notOffered') };
  // One made for another key does not work, and stands in the way of a new one.
  await (await registration.pushManager.getSubscription())?.unsubscribe();
  const subscription = await registration.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key });
  await json('/api/push', { body: subscription.toJSON() });
  localStorage.setItem(WHOSE, `${person} ${session}`);
}

export async function disablePush(): Promise<void> {
  localStorage.removeItem(WHOSE);
  const subscription = await (await worker())?.pushManager.getSubscription();
  if (!subscription) return;
  // The browser first: when the server is away, its next push says that nobody is there.
  await subscription.unsubscribe();
  await json('/api/push', { method: 'DELETE', body: { endpoint: subscription.endpoint } });
}
