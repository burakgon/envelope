// Who is signed in in this browser, and whether it is their own: remembered, so that the app opens
// at once and without a network, and forgotten with everything else at sign-out.

import type { CloudSession } from '../api/types';
import { emptyDisk, forgetPeople, forgetPerson } from './disk';
import { json } from './http';

export interface Person {
  session: CloudSession;
  /** Their own device: mail is kept on it for the next visit. */
  own: boolean;
}

const KEY = 'envelope.cloud.person';
const SHARED = 'envelope.cloud.shared';
/** In this window's storage: who has been shown a first recovery code and has not said yet that it is written down. Never the code. */
export const UNWRITTEN = 'envelope.unwritten';

let arrive!: (person: Person) => void;
/** Resolves once somebody is signed in: the interface waits for it. */
export const signedIn = new Promise<Person>((resolve) => (arrive = resolve));
/** Whose window this is. */
let here: Person | null = null;

/** Whoever was signed in here last, on their own device. */
export function remembered(): Person | null {
  try {
    const session = JSON.parse(localStorage.getItem(KEY) ?? 'null');
    return session?.user?.id ? { session, own: true } : null;
  } catch {
    return null;
  }
}

/** Whether people who sign in here say that the device is theirs. */
export const isOwn = () => localStorage.getItem(SHARED) !== '1';
export function setOwn(own: boolean) {
  if (own) localStorage.removeItem(SHARED);
  else localStorage.setItem(SHARED, '1');
}

/** Keeps who is signed in; on a device that is not theirs, only until the page closes. */
export async function remember(session: CloudSession) {
  const own = isOwn();
  // Nothing of anybody else stays, nor of them where it must not.
  await forgetPeople(own ? session.user.id : null).catch(() => {});
  if (own) localStorage.setItem(KEY, JSON.stringify(session));
  else localStorage.removeItem(KEY);
}

let kept = false;
/** Whether changes that wait for the server outlive this page. */
export const keepsHere = () => kept;
export const setKeepsHere = (keeps: boolean) => void (kept = keeps);

export function start(person: Person) {
  here = person;
  arrive(person);
}

/** The same person signed in again: a new session, with another name for this device. */
export function renewed(session: CloudSession) {
  if (here) Object.assign(here.session, session);
}

/**
 * Tells the worker that shows notifications who is here. With nobody it takes down what it shows: names
 * and subjects of somebody's mail.
 */
export function tellWorker(person: string | null) {
  // Not its `controller`: a page loaded with Shift held has none.
  void navigator.serviceWorker?.ready.then((r) => r.active?.postMessage(person ? { type: 'person', person } : { type: 'sign-out' }));
}

/**
 * The session ended, here or from another device: what is kept of their mail goes. Changes that wait
 * for the server stay for when they sign in again.
 */
export async function endedHere(person: string) {
  localStorage.removeItem(KEY);
  tellWorker(null);
  await emptyDisk(person).catch(() => {});
  // Only an answer of the server empties the browser's own store of pictures and attachments. One of
  // somebody who signed in here since stays as it is: it is asked as the person who is gone.
  await json('/api/session/sign-out', { body: {}, headers: { 'x-envelope-person': person }, anybody: true }).catch(() => {});
}

/** Whose visit it is, and where they were (`stores/release.ts`): in this tab's storage, and for longer on a phone. */
const VISIT = 'envelope.person';
const PLACE = 'envelope.place';

/** What is kept of a visit, down to the words searched for, is for the same person only; null: nobody is signed in. */
export function visitOf(person: string | null) {
  const kept = __TARGET__ === 'phone' ? localStorage : sessionStorage;
  if (person && kept.getItem(VISIT) === person) return;
  kept.removeItem(PLACE);
  if (person) kept.setItem(VISIT, person);
  else kept.removeItem(VISIT);
}

/** Forgets the person on this device, with their mail. */
export async function forgetHere(person: string) {
  localStorage.removeItem(KEY);
  await forgetPerson(person).catch(() => {});
}

/** What the windows of this browser tell each other when somebody comes or goes. */
export interface Coming {
  type: 'signed-in' | 'signed-out';
  person: string;
}

export const windows = typeof BroadcastChannel === 'function' ? new BroadcastChannel('envelope-session') : null;
