// What is said once a file was saved.

import { api } from '../api';
import { t } from '../i18n';
import { errorMessage, toasts } from '../stores/toasts.svelte';

/** “Show in folder” for a toast about a saved file. A browser shows its downloads itself, and a phone asked where to. */
export function showInFolder(path: string, label = t('message.showInFolder')) {
  if (!api.windowed) return undefined;
  return { label, run: () => void api.revealPath(path).catch((e) => toasts.error(errorMessage(e))) };
}

/** Says that a file was saved, with the way to it. In a browser the download has only begun, and it says so itself. */
export function saved(file: string, path: string, label = t('attachment.showInFolder')) {
  if (api.platform === 'web') return;
  toasts.show(t('attachment.saved', { file }), { kind: 'success', action: showInFolder(path, label) });
}
