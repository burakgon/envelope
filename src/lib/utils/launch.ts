// How a browser opens the app at a certain place: by a notification clicked (src/service-worker.ts), a
// shortcut of its icon, a `mailto:` link or something shared (the manifest in vite.pwa.ts), or a link.
// The desktop app hears of these from the backend (`api.ready`, `api.onOpenThread`…).

import { api, type Pending } from '../api';
import { ui, type Shown } from '../stores/ui.svelte';

/** A place in the app: `/?open=thread&id=12`, `/?open=event&id=3&start=1766680000000`, `/?open=calendar`… */
interface Open {
  open: string;
  id: number;
  start: number;
}

const PLACES: readonly string[] = ['mail', 'calendar', 'contacts', 'tasks'] satisfies Shown[];

function pendingOf({ open, id, start }: Open): Pending[] {
  const known = Number.isSafeInteger(id) && id > 0;
  if (open === 'thread' && known) return [{ event: 'open-thread', payload: id }];
  if (open === 'task' && known) return [{ event: 'open-task', payload: id }];
  if (open === 'event' && known) return [{ event: 'open-event', payload: { id, start: Number.isFinite(start) && start > 0 ? start : Date.now() } }];
  if (open === 'compose') return [{ event: 'mailto', payload: 'mailto:' }];
  if (open === 'mail') return [{ event: 'open-thread', payload: null }];
  // From the desktop app: what only a browser can do with the account (passkeys, other ways to sign in).
  if (open === 'account' && api.cloud) ui.open('settings', 'cloud');
  if (open === 'agents' && api.cloud) ui.open('settings', 'agents');
  if (PLACES.includes(open)) ui.open(open as Shown);
  return [];
}

/** What the address asks for. It is taken out of the address: loading the page again does not ask for it again. */
export function launched(): Pending[] {
  if (__TARGET__ === 'desktop' || ui.window !== 'main') return [];
  const params = new URLSearchParams(location.search);
  const pending: Pending[] = [];
  const open = params.get('open') ?? (params.get('window') === 'thread' ? 'thread' : params.get('window') === 'compose' ? 'compose' : null);
  if (open) pending.push(...pendingOf({ open, id: Number(params.get('id')), start: Number(params.get('start')) }));
  const mailto = params.get('mailto');
  if (mailto && /^(web\+)?mailto:/i.test(mailto)) pending.push({ event: 'mailto', payload: mailto.replace(/^web\+/i, '') });
  const webcal = params.get('webcal');
  if (webcal && /^webcals?:/i.test(webcal)) pending.push({ event: 'webcal', payload: webcal });
  // Shared from another app: its title, text and link become a new message.
  const [title, text, link] = ['share-title', 'share-text', 'share-url'].map((name) => params.get(name)?.trim() ?? '');
  if (title || text || link) {
    const body = [text, link && !text.includes(link) ? link : ''].filter(Boolean).join('\n\n');
    pending.push({ event: 'mailto', payload: `mailto:?subject=${encodeURIComponent(title)}&body=${encodeURIComponent(body)}` });
  }
  const ours = ['open', 'id', 'start', 'window', 'mailto', 'webcal', 'share-title', 'share-text', 'share-url'];
  if (ours.some((name) => params.has(name))) {
    ours.forEach((name) => params.delete(name));
    const rest = params.toString();
    history.replaceState(history.state, '', location.pathname + (rest ? `?${rest}` : '') + location.hash);
  }
  return pending;
}

/** A notification clicked while the app is open: the worker brings the window to the front and says what to show. Returns how to stop. */
export function onLaunch(take: (pending: Pending[]) => void): () => void {
  const worker = 'serviceWorker' in navigator ? navigator.serviceWorker : null;
  if (!worker) return () => {};
  const heard = (e: MessageEvent) => {
    const m = e.data as { type?: string; kind?: string; id?: number; start?: number } | null;
    if (m?.type === 'open' && typeof m.kind === 'string') take(pendingOf({ open: m.kind, id: Number(m.id), start: Number(m.start) }));
  };
  worker.addEventListener('message', heard);
  worker.startMessages();
  return () => worker.removeEventListener('message', heard);
}
