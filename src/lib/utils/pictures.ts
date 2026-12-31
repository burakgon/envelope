// Whether the pictures of a message come from the internet by themselves.
import type { DraftInput, MessageView } from '../api/types';
import { isEncrypted } from '../stores/pgp.svelte';
import { ui } from '../stores/ui.svelte';

/** One has said so of whoever sent it. */
export const trusts = (m: Pick<MessageView, 'from'>): boolean => !!m.from && ui.settings.trustedSenders.includes(m.from.email.toLowerCase());

/**
 * They do, unless one would rather be asked. Never in spam: its sender would hear that somebody reads this address. Nor
 * in what was encrypted: whoever changed that on its way could have a picture's address carry off what is written there.
 */
export const loads = (m: Pick<MessageView, 'from' | 'crypto'>, spam = false): boolean =>
  trusts(m) || (ui.settings.loadRemoteImages === 'always' && !spam && !isEncrypted(m));

/** And those of what one answers or sends on, which stands below what one writes. */
export const quotes = (d: Pick<DraftInput, 'encrypt'>, m?: Pick<MessageView, 'from' | 'crypto'> | null, spam = false): boolean =>
  !d.encrypt && (m ? loads(m, spam) : ui.settings.loadRemoteImages === 'always');
