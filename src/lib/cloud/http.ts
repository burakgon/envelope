// Requests to Envelope's server: JSON both ways, errors as the engine gives them ({ message, kind }),
// and whether the server can be reached at all.

import { t } from '../i18n';
import { kindInWords } from '../utils/refusals';

export interface Failure {
  message: string;
  kind: string;
  /** The HTTP status, when there was an answer. */
  status?: number;
  /** The request surely did not reach the server: asking again does nothing twice. */
  unsent?: boolean;
}

export const isFailure = (e: unknown): e is Failure => !!e && typeof e === 'object' && 'kind' in e && 'message' in e;

/** No answer: the network, or the server for a moment. */
export const isNetwork = (e: unknown): boolean => isFailure(e) && e.kind === 'network';

export const unreachable = (unsent = false): Failure => ({ message: t('cloud.unreachable'), kind: 'network', unsent });

// ----- whether the server answers --------------------------------------------------

class Reach {
  online = typeof navigator === 'undefined' || navigator.onLine;
  private listeners = new Set<(online: boolean) => void>();

  set(online: boolean) {
    if (online === this.online) return;
    this.online = online;
    for (const cb of this.listeners) cb(online);
  }

  on(cb: (online: boolean) => void): () => void {
    this.listeners.add(cb);
    return () => this.listeners.delete(cb);
  }
}

export const reach = new Reach();
if (typeof window !== 'undefined') window.addEventListener('offline', () => reach.set(false));

// ----- signed out ------------------------------------------------------------------

let asking: Promise<void> | null = null;
let ask: (() => Promise<void>) | null = null;
/** The person signs out, or deletes their account: that the session ends is no news then. */
let going: Promise<void> | null = null;

/** Says what asks the person to sign in again when the session has ended. */
export function onSignedOut(run: () => Promise<void>) {
  ask = run;
}

/** Runs what ends the session here, until this page is gone; when it fails the person is still here. */
export async function endingSession(run: () => Promise<void>): Promise<void> {
  let stay!: () => void;
  going = new Promise((resolve) => (stay = resolve));
  try {
    await run();
  } catch (e) {
    going = null;
    stay();
    throw e;
  }
}

/** Waits until the person is signed in again; what they were writing stays where it is. */
export function signedInAgain(): Promise<void> {
  if (going) return going;
  if (!ask) return Promise.reject({ message: t('cloud.signedOut'), kind: 'signedOut', status: 401 } satisfies Failure);
  return (asking ??= ask().finally(() => (asking = null)));
}

// ----- requests ----------------------------------------------------------------------

let person: string | null = null;

/**
 * Whose requests these are. Somebody else may have signed in meanwhile in another window of this
 * browser, and the cookie is theirs then: the server refuses instead of giving their mail.
 */
export function asPerson(id: string | null) {
  person = id;
}

/** The headers every request has. */
export const whose = (): Record<string, string> => (person ? { 'x-envelope-person': person } : {});

/** What a proxy says for a server that does not answer: as good as no answer. */
const AWAY = new Set([502, 503, 504, 520, 521, 522, 523, 524, 530]);
/** What something on the way says that lets a request not pass (a company's proxy, a guard against floods): the server never saw it. */
const STOPPED = new Set([403, 407, 429, 451, 511]);

/** The error of an answer that is not a good one. */
export async function failureOf(res: Response): Promise<Failure> {
  let said: Partial<Failure> = {};
  try {
    said = await res.json();
  } catch {
    /* not ours: a proxy's page */
  }
  // Said by our server, 503 means that nothing was done; a proxy cannot know.
  if (AWAY.has(res.status)) return { ...unreachable(res.status === 503 && !!said.kind), status: res.status };
  if (!said.kind && STOPPED.has(res.status)) return { ...unreachable(true), status: res.status };
  const kind = said.kind || 'error';
  return {
    // What means one thing only is said in the interface language.
    message: kindInWords(kind) ?? (said.message || t('common.somethingWentWrong')),
    kind,
    status: res.status,
    unsent: res.status === 401 || res.status === 429,
  };
}

export interface Ask {
  method?: string;
  body?: unknown;
  /** The body as JSON text already. */
  raw?: string;
  signal?: AbortSignal;
  headers?: Record<string, string>;
  keepalive?: boolean;
  priority?: 'high' | 'low' | 'auto';
  /** Asked as whoever is signed in now, not as the person this window is for. */
  anybody?: boolean;
}

/** Sends a request and gives a good answer, or throws a `Failure`. */
export async function send(path: string, { body, raw, headers, anybody, ...init }: Ask = {}): Promise<Response> {
  let res: Response;
  const text = raw ?? (body === undefined ? undefined : JSON.stringify(body));
  const offline = typeof navigator !== 'undefined' && !navigator.onLine;
  try {
    res = await fetch(path, {
      ...init,
      method: init.method ?? (text === undefined ? 'GET' : 'POST'),
      headers: { ...(anybody ? {} : whose()), ...(text === undefined ? {} : { 'content-type': 'application/json' }), ...headers },
      body: text,
      credentials: 'same-origin',
      cache: 'no-store',
    });
  } catch (e) {
    if (init.signal?.aborted) throw e;
    reach.set(false);
    // Without a network all along, nothing was sent; else nobody knows.
    throw unreachable(offline && !navigator.onLine);
  }
  if (!res.ok) {
    const failure = await failureOf(res);
    if (failure.kind !== 'network') reach.set(true);
    throw failure;
  }
  reach.set(true);
  return res;
}

/** An address on our own server that `next` may name; null for anything else. */
export function ownPath(address: string | null): string | null {
  if (!address) return null;
  try {
    const url = new URL(address, location.origin);
    return url.origin === location.origin && /^\/(connect\/callback|oauth\/authorize)$/.test(url.pathname) ? url.pathname + url.search : null;
  } catch {
    return null;
  }
}

/** A request answered with JSON (or with nothing). */
export async function json<T>(path: string, options: Ask = {}): Promise<T> {
  const res = await send(path, options);
  if (res.status === 204) return undefined as T;
  const text = await res.text().catch(() => {
    throw unreachable();
  });
  return (text.trim() ? JSON.parse(text) : undefined) as T;
}

/** The lines of an answer as they arrive; blank ones only keep the connection open. */
export async function* lines(res: Response, alive?: () => void): AsyncGenerator<string> {
  const reader = res.body!.pipeThrough(new TextDecoderStream()).getReader();
  let rest = '';
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      alive?.();
      rest += value;
      for (let at = rest.indexOf('\n'); at >= 0; at = rest.indexOf('\n')) {
        const line = rest.slice(0, at);
        rest = rest.slice(at + 1);
        yield line;
      }
    }
    if (rest) yield rest;
  } finally {
    reader.cancel().catch(() => {});
  }
}
