import type { ToastStep } from '../api';
import { t } from '../i18n';
import { kindInWords } from '../utils/refusals';

export interface Toast {
  id: number;
  message: string;
  kind: 'info' | 'success' | 'error' | 'progress';
  /** `undo` marks the action that the `z` shortcut repeats. */
  action?: { label: string; run: () => void; key?: string; undo?: boolean };
  /** What its button does, for whoever shows more of it than words. */
  step?: ToastStep;
  /** Milliseconds until the toast disappears (0 = sticky). */
  duration: number;
  createdAt: number;
}

let seq = 1;

class Toasts {
  items = $state<Toast[]>([]);
  /** The most recent undoable action (bound to the `z` shortcut). */
  lastUndo: (() => void) | null = null;

  show(message: string, opts: Partial<Omit<Toast, 'id' | 'message' | 'createdAt'>> = {}): number {
    const toast: Toast = {
      id: seq++,
      message,
      kind: opts.kind ?? 'info',
      action: opts.action,
      step: opts.step,
      duration: opts.duration ?? (opts.action ? 6000 : 3500),
      createdAt: Date.now(),
    };
    // Keep the stack short: newest wins, but work under way keeps its toast (and its Cancel).
    const items = [...this.items, toast];
    while (items.length > 3) {
      const old = items.findIndex((x) => x.kind !== 'progress');
      items.splice(old === -1 || old === items.length - 1 ? 0 : old, 1);
    }
    this.items = items;
    if (toast.duration > 0) setTimeout(() => this.dismiss(toast.id), toast.duration);
    if (opts.action?.undo) this.lastUndo = opts.action.run;
    return toast.id;
  }

  undoable(message: string, undo: () => void, duration = 6000, step?: ToastStep): number {
    let used = false;
    const run = () => {
      if (used) return;
      used = true;
      this.dismiss(id);
      undo();
    };
    const id = this.show(message, { action: { label: t('common.undo'), run, key: 'Z', undo: true }, duration, step });
    this.lastUndo = run;
    return id;
  }

  error(message: string): number {
    // The same trouble again while it still shows is no news.
    const there = this.items.find((x) => x.kind === 'error' && x.message === message);
    if (there) return there.id;
    return this.show(message, { kind: 'error', duration: 7000 });
  }

  update(id: number, patch: Partial<Toast>) {
    this.items = this.items.map((t) => (t.id === id ? { ...t, ...patch } : t));
    if (patch.duration && patch.duration > 0) setTimeout(() => this.dismiss(id), patch.duration);
  }

  dismiss(id: number) {
    this.items = this.items.filter((t) => t.id !== id);
  }
}

export const toasts = new Toasts();

/** The person changed their mind: nobody has to be told of that. */
export const gaveUp = (e: unknown) => !!e && typeof e === 'object' && (e as { kind?: unknown }).kind === 'cancelled';

/** The server is out of reach. Where nobody waits for what was asked, the notice about that says enough. */
export const outOfReach = (e: unknown) => !!e && typeof e === 'object' && (e as { kind?: unknown }).kind === 'network';

/** The engine's words for a mailbox on a server that has reached its size; it has no kind of its own for it. */
export const MAILBOX_FULL = 'Your mailbox on the server is full. Delete some mail in Envelope to make room.';

/** And for a mail server that answers nobody for a while (`NotNow` in `envelope-imap`). */
export const SERVER_WAITS = 'The mail server wants a break, which can take an hour or more. Envelope goes on by itself after it.';

/** What it says before the reason why a server of a provider could not be reached. */
const UNREACHABLE = /^network error: /i;

export function errorMessage(e: unknown): string {
  if (typeof e === 'string') {
    if (e === MAILBOX_FULL) return t('accountAlert.full');
    if (e === SERVER_WAITS) return t('accountAlert.serverWaits');
    return UNREACHABLE.test(e) ? t('common.serverUnreachable', { error: e.replace(UNREACHABLE, '') }) : e;
  }
  // Errors that mean one thing only are said in the interface language.
  const kind = e && typeof e === 'object' && 'kind' in e ? (e as { kind: unknown }).kind : null;
  if (kind === 'badPassphrase') return t('crypto.passphrase.wrong');
  if (kind === 'badPassword') return t('settings.encryption.wrongPassword');
  const said = kindInWords(kind);
  if (said) return said;
  if (e && typeof e === 'object' && 'message' in e) return errorMessage(String((e as { message: unknown }).message));
  return t('common.somethingWentWrong');
}
