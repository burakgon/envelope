// What happens in the mailbox, as it happens: `/api/events`, kept open while the window is looked at.
//
// It is read with `fetch` and not with an EventSource, which cannot send `Last-Event-ID` from a new
// object, hides that a session ended, and does not notice a connection that went quiet.

import type { EngineEvent } from '../api/types';
import { lines, reach, whose } from './http';

export interface Hello {
  epoch: string;
  seq: number;
  version: string;
  stream?: string;
  /** What was missed follows. */
  resumed?: boolean;
}

/** Where in the mailbox's events something stands. */
export interface Position {
  epoch: string;
  seq: number;
}

export function positionOf(id: string): Position | null {
  const dot = id.lastIndexOf('.');
  const seq = Number(id.slice(dot + 1));
  return dot > 0 && Number.isSafeInteger(seq) ? { epoch: id.slice(0, dot), seq } : null;
}

export interface StreamHandlers {
  hello(hello: Hello): void;
  engine(event: EngineEvent, at: Position | null): void;
  /** `value` is left out when it is large. */
  setting(change: { key: string; value?: unknown; from: string | null }, at: Position | null): void;
  connect(message: unknown): void;
  /** What was missed is gone: everything held may be stale. */
  reset(at: Position | null): void;
  /** The connection was lost, or is closed for a while. */
  lost(): void;
  /** The session ended: resolves when there is one again. */
  signedOut(): Promise<void>;
}

/** The server says something every 20 seconds; quiet for this long, the connection is gone. */
const QUIET = 45_000;
/** Somebody looks at the window again: quiet for longer than this, it slept, and the connection with it. */
const MISSED = 25_000;
/**
 * Of the windows nobody looks at only one keeps its connection: the others let go of theirs after
 * this long, as browsers allow few to one server, and catch up when they are looked at again.
 */
const HIDDEN = 60_000;
const BACKGROUND = 'envelope-events-in-background';
/** The server forgets that a window is in front unless it is told again. */
const IN_FRONT = 60_000;

export class Stream {
  private lastId: string | null;
  private abort: AbortController | null = null;
  private wake: (() => void) | null = null;
  private hiddenTimer: ReturnType<typeof setTimeout> | null = null;
  private resting = false;
  private stopped = false;
  /** The next attempt does not wait. */
  private hurry = false;
  /** Events are heard, as far as is known. */
  private live = false;
  /** When the server said something last. */
  private heard = 0;
  private streamId: string | null = null;
  /** Ends this window's turn as the one connected in the background. */
  private release: (() => void) | null = null;

  constructor(
    private handlers: StreamHandlers,
    from: Position | null,
  ) {
    this.lastId = from ? `${from.epoch}.${from.seq}` : null;
  }

  start() {
    document.addEventListener('visibilitychange', this.looked);
    document.addEventListener('resume', this.revive);
    window.addEventListener('focus', () => (this.revive(), this.presence()));
    window.addEventListener('blur', this.presence);
    window.addEventListener('online', this.anew);
    window.addEventListener('pageshow', this.revive);
    window.addEventListener('pagehide', () => this.presence(true));
    // A request got no answer while this one seems to live: a new connection says which of them is
    // right. Not in a hurry when that goes on, for then it is about the request.
    let checks = 0;
    let checked = 0;
    reach.on((online) => {
      if (online || !this.live || !navigator.onLine) return;
      if (Date.now() - checked > 60_000) checks = 0;
      checked = Date.now();
      setTimeout(() => this.live && !reach.online && this.anew(), Math.min(30_000, 300 * 2 ** checks++));
    });
    setInterval(() => this.inFront() && this.presence(), IN_FRONT);
    void this.run();
  }

  stop() {
    this.stopped = true;
    this.abort?.abort();
    this.now();
  }

  /** Tries again at once: somebody looks at the window again. */
  private now = () => this.wake?.();

  /**
   * The browser found a network. A connection from before it was gone may live or be dead without
   * knowing it, and an attempt under way was made without one: a new one settles it.
   */
  private anew = () => {
    if (this.resting) return;
    this.hurry = true;
    this.abort?.abort();
    this.now();
  };

  /** Somebody is back. */
  private revive = () => {
    if (this.live && Date.now() - this.heard > MISSED) this.anew();
    else this.now();
  };

  private looked = () => {
    if (this.hiddenTimer) clearTimeout(this.hiddenTimer);
    if (document.visibilityState === 'hidden') {
      this.hiddenTimer = setTimeout(() => void this.background(), HIDDEN);
    } else {
      this.resting = false;
      this.release?.();
      this.revive();
    }
    this.presence();
  };

  private async background() {
    const rest = () => {
      this.resting = true;
      this.abort?.abort();
    };
    if (!navigator.locks) return rest();
    await navigator.locks.request(BACKGROUND, { ifAvailable: true }, (lock) => {
      if (!lock) return rest();
      return new Promise<void>((resolve) => (this.release = resolve));
    });
    this.release = null;
  }

  private inFront = () => document.visibilityState === 'visible' && document.hasFocus();

  /** Says whether somebody looks at this window: nothing is pushed to the person's devices while one does. */
  private presence = (leaving: unknown = false) => {
    if (!this.streamId) return;
    const focused = leaving !== true && this.inFront();
    fetch('/api/presence', {
      method: 'POST',
      headers: { ...whose(), 'content-type': 'application/json' },
      body: JSON.stringify({ focused, stream: this.streamId }),
      credentials: 'same-origin',
      keepalive: true,
    }).catch(() => {});
  };

  private sleep(ms: number): Promise<void> {
    return new Promise((resolve) => {
      const timer = Number.isFinite(ms) ? setTimeout(done, ms) : null;
      const self = this;
      function done() {
        if (timer) clearTimeout(timer);
        self.wake = null;
        resolve();
      }
      this.wake = done;
    });
  }

  private async run() {
    let failures = 0;
    while (!this.stopped) {
      if (this.resting) await this.sleep(Infinity);
      if (this.stopped) return;
      const ended = await this.connect();
      this.streamId = null;
      this.live = false;
      if (this.stopped) return;
      this.handlers.lost();
      if (ended === 'signedOut') {
        await this.handlers.signedOut().catch(() => {});
        failures = 0;
        continue;
      }
      if (ended === 'resting') continue;
      if (this.hurry) {
        failures = 0;
        continue;
      }
      if (ended === 'closed') failures = 0;
      else reach.set(false);
      // Sooner than later, but not all at once when the server starts again.
      const wait = Math.min(30_000, 400 * 2 ** failures++) * (0.6 + Math.random() * 0.8);
      await this.sleep(wait);
    }
  }

  /** One connection, from beginning to end; says how it ended. */
  private async connect(): Promise<'signedOut' | 'resting' | 'closed' | 'failed'> {
    const abort = (this.abort = new AbortController());
    this.hurry = false;
    let greeted = false;
    let quiet = setTimeout(() => abort.abort(), QUIET);
    const alive = () => {
      clearTimeout(quiet);
      quiet = setTimeout(() => abort.abort(), QUIET);
      this.heard = Date.now();
      // Whatever the browser says of its network: the server is heard.
      if (greeted) reach.set(true);
    };
    try {
      const tz = Intl.DateTimeFormat().resolvedOptions().timeZone;
      const res = await fetch(`/api/events?tz=${encodeURIComponent(tz)}`, {
        headers: { ...whose(), accept: 'text/event-stream', ...(this.lastId ? { 'last-event-id': this.lastId } : {}) },
        credentials: 'same-origin',
        cache: 'no-store',
        signal: abort.signal,
      });
      if (res.status === 401) return 'signedOut';
      if (!res.ok || !res.body) return 'failed';
      let event = '';
      let id: string | null = null;
      let data: string[] = [];
      for await (let line of lines(res, alive)) {
        if (line.endsWith('\r')) line = line.slice(0, -1);
        if (line === '') {
          if (event === 'bye') return 'signedOut';
          if (data.length) {
            if (id) this.lastId = id;
            if (event === 'hello') greeted = this.live = true;
            this.hear(event, data.join('\n'), id);
          }
          event = '';
          id = null;
          data = [];
          continue;
        }
        if (line.startsWith(':')) continue;
        const colon = line.indexOf(':');
        const field = colon < 0 ? line : line.slice(0, colon);
        const value = colon < 0 ? '' : line.slice(colon + 1).replace(/^ /, '');
        if (field === 'event') event = value;
        else if (field === 'data') data.push(value);
        else if (field === 'id') id = value;
      }
      return 'closed';
    } catch {
      if (this.resting) return 'resting';
      return greeted ? 'closed' : 'failed';
    } finally {
      clearTimeout(quiet);
      abort.abort();
    }
  }

  private hear(event: string, data: string, id: string | null) {
    const at = id ? positionOf(id) : null;
    const said = JSON.parse(data);
    switch (event) {
      case 'hello':
        reach.set(true);
        this.streamId = (said as Hello).stream ?? null;
        this.handlers.hello(said);
        this.presence();
        break;
      case 'engine':
        this.handlers.engine(said, at);
        break;
      case 'setting':
        this.handlers.setting(said, at);
        break;
      case 'connect':
        this.handlers.connect(said);
        break;
      case 'reset':
        this.handlers.reset(at);
        break;
    }
  }
}
