// Stands in for src/lib/api/web.ts: the demo's mailbox, with pictures and links as in a browser.
// For the whole app (app.html) every text and address in it comes from somebody who means harm.
import type { Api } from '../../src/lib/api';
import { createMockApi } from '../../src/lib/api/mock';

const TEXTS = /^(?:subject|snippet|name|filename|location|description|summary|notes?|title|text|organization|company|label|comment|department|nickname|role|status|message|error|reason|value|path|query|displayName)$/;
const evil = `<img src=x onerror=ran(9001)>"'><svg onload=ran(9002)><script>ran(9003)</script>{{ran(9004)}}\u202e`;
/** A photo as the engine gives them, always `data:`; colors are always "#rrggbb" from it, and left alone. */
const photo = `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" onload="ran(9006)"><image href="https://evil.test/photo"/></svg>')}`;

/** The same answer with hostile texts and addresses. */
function poison(value: unknown, key = ''): unknown {
  if (Array.isArray(value)) return value.map((v) => poison(v, key));
  if (value && typeof value === 'object') {
    if (Object.getPrototypeOf(value) !== Object.prototype) return value;
    return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, poison(v, k)]));
  }
  if (typeof value !== 'string') return value;
  if (/photo|picture|avatar/i.test(key)) return photo;
  if (/url$/i.test(key)) return 'javascript:ran(9005)';
  return TEXTS.test(key) ? value + evil : value;
}

/** Every function of `api`, its answers poisoned. */
function hostile<T extends object>(api: T): T {
  return Object.fromEntries(
    Object.entries(api).map(([name, part]) => {
      if (part && typeof part === 'object' && !Array.isArray(part)) return [name, hostile(part)];
      if (typeof part !== 'function' || /^on[A-Z]/.test(name)) return [name, part];
      return [name, (...args: unknown[]) => {
        const answer = part.apply(api, args);
        // What the interface keeps for itself (its settings) is its own.
        if (/settings?$/i.test(name) || typeof answer?.then !== 'function') return answer;
        return answer.then((v: unknown) => poison(v));
      }];
    }),
  ) as T;
}

export async function createWebApi(): Promise<Api> {
  const own: Partial<Api> = {
    isDemo: false,
    platform: 'web',
    inlineUrl: (message, cid) => `/api/inline/${message}/${encodeURIComponent(cid)}`,
    attachmentUrl: (id) => `/api/attachments/${id}`,
    openUrl: async (url) => void (window as unknown as { opened: string[] }).opened.push(url),
  };
  const api = createMockApi() as Api;
  return Object.assign(location.pathname.endsWith('/app.html') ? hostile(api) : api, own) as Api;
}
