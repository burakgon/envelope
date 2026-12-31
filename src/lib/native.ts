// The app of a phone: what the interface asks of the phone itself, and what it hears of it (crates/envelope-phone).

import { invoke } from '@tauri-apps/api/core';
import { told as heard, type Told } from './stores/shape.svelte';

/** In the app of a phone. That one can also be made with the mailbox of the demo, to look at it. */
export const native = __TARGET__ === 'phone' || (__TARGET__ === 'demo' && typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window);
export const ios = native && import.meta.env.TAURI_ENV_PLATFORM === 'ios';

const ask = <T>(what: string, args: Record<string, unknown> = {}) => invoke<T>(`plugin:envelope-phone|${what}`, args);

/** One feels that something has clicked, where the phone can do that. `ms`: how much. */
export function touch(ms = 8) {
  if (!native) return void navigator.vibrate?.(ms);
  void ask('touch', { kind: ms < 7 ? 'tick' : ms < 10 ? 'light' : 'firm' }).catch(() => {});
}

/** That something is done, or could not be. */
export const feels = (how: 'done' | 'no') => void (native && ask('touch', { kind: how }).catch(() => {}));

/** The clock, the keyboard and whatever the phone shows by itself are dark or light as Envelope is. The pages before the
    app are dark whatever one has chosen (`data-night`): there only the clock goes by them. */
function dress() {
  let theme = 'system';
  try {
    theme = localStorage.getItem('envelope.theme') || theme;
  } catch {
    /* as the phone is */
  }
  const { theme: now, night } = document.documentElement.dataset;
  void ask('dress', { dark: now !== 'light', auto: theme === 'system', night: now !== 'light' || night !== undefined }).catch(() => {});
}

/** Before anything is laid out: what the window is like. */
export async function begins(): Promise<void> {
  if (!native) return;
  dress();
  new MutationObserver(dress).observe(document.documentElement, { attributeFilter: ['data-theme', 'data-night'] });
  // Without an answer the page knows the edges, at least.
  await ask<Told>('shaped').then((s) => heard(s), (e) => console.warn('envelope: the phone does not say what shape it has', e));
}

/** Android's own way back: how far its gesture from the edge has come (`far`, up to 1) and from which side, and at last
    whether it was meant. */
export interface Back { how: 'moves' | 'stays' | 'goes'; far?: number; side?: number }
/** Hears of it. Gives back what to call as soon as a step back leads somewhere, and when it doesn't any more. Elsewhere
    there is no such thing. */
export function onback(f: (b: Back) => void): ((leads: boolean) => void) | null {
  if (!native || ios) return null;
  window.onback = f;
  return (leads) => void ask('back', { leads }).catch(() => {});
}
const hear = new Set<(high: number) => void>();
/** Hears how high the keyboard comes, as soon as it sets off; 0 when it goes. */
export function onkeyboard(f: (high: number) => void): () => void {
  if (native) window.onkeyboard = (high) => { for (const f of hear) f(high); };
  hear.add(f);
  return () => void hear.delete(f);
}
declare global {
  interface Window { onback?: (b: Back) => void; onkeyboard?: (high: number) => void }
}

/** There is something to see: what the phone shows while an app starts goes away. */
export const shown = () => void (native && setTimeout(() => void ask('shown').catch(() => {}), 0));
