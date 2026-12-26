// Files in a browser: chosen with its own dialog, sent to the server, and saved as downloads.

import type { FileInfo } from '../api/types';
import { toasts } from '../stores/toasts.svelte';
import { t } from '../i18n';
import { fileSize } from '../utils/format';
import { failureOf, signedInAgain, unreachable, whose, type Failure } from './http';

/** The server takes files up to this size. */
export const LARGEST = 50 * 1024 * 1024;
/** From this size on it is said how far an upload is. */
const LARGE = 1024 * 1024;

/** The browser's dialog for files; none when it is closed without one. */
export function chooseFiles(multiple: boolean, accept = ''): Promise<File[]> {
  return new Promise((resolve) => {
    const input = document.createElement('input');
    input.type = 'file';
    input.multiple = multiple;
    input.accept = accept;
    input.hidden = true;
    const finish = () => {
      input.remove();
      resolve([...(input.files ?? [])]);
    };
    input.addEventListener('change', finish);
    input.addEventListener('cancel', finish);
    document.body.append(input);
    input.click();
  });
}

/** The server may be away for a moment: a chosen file is not to be chosen again for that. */
const PATIENCE = 60_000;

/** Sends a file; how far it is shows in a toast, with Cancel, when that takes a while. */
export async function upload(name: string, data: Blob): Promise<FileInfo> {
  if (data.size > LARGEST) throw { kind: 'invalid', message: t('cloud.fileTooLarge', { name, size: fileSize(LARGEST) }) };
  const abort = new AbortController();
  let toast: number | null = null;
  const show = (part: number) => {
    const message = t('cloud.uploading', { name, percent: Math.floor(part * 100) });
    if (toast == null) toast = toasts.show(message, { kind: 'progress', duration: 0, action: { label: t('common.cancel'), run: () => abort.abort() } });
    else toasts.update(toast, { message });
  };
  if (data.size > LARGE) show(0);
  try {
    let since = 0;
    for (let tries = 1; ; tries++) {
      try {
        return await put(name, data, abort.signal, (part) => toast != null && show(part));
      } catch (e) {
        const failure = e as Failure;
        if (failure.kind === 'signedOut') await signedInAgain();
        // Sending a file again only makes another copy, which nothing uses.
        else if (failure.kind !== 'network' || !navigator.onLine || Date.now() - (since ||= Date.now()) > PATIENCE) throw e;
        else {
          if (tries > 1 && toast == null) show(0);
          await new Promise((r) => setTimeout(r, Math.min(500 * tries, 5000)));
          if (abort.signal.aborted) throw e;
        }
      }
    }
  } finally {
    if (toast != null) toasts.dismiss(toast);
  }
}

/** One attempt. Not with `fetch`, which does not say how far it is. */
function put(name: string, data: Blob, signal: AbortSignal, progress: (part: number) => void): Promise<FileInfo> {
  return new Promise((resolve, reject) => {
    const request = new XMLHttpRequest();
    request.open('POST', `/api/files?name=${encodeURIComponent(name)}`);
    request.setRequestHeader('content-type', 'application/octet-stream');
    for (const [name, value] of Object.entries(whose())) request.setRequestHeader(name, value);
    request.upload.onprogress = (e) => e.lengthComputable && progress(e.loaded / e.total);
    request.onload = async () => {
      if (request.status < 400) resolve(JSON.parse(request.responseText));
      else reject(await failureOf(new Response(request.responseText, { status: request.status })));
    };
    request.onerror = () => reject(unreachable());
    request.onabort = () => reject({ kind: 'cancelled', message: t('cloud.uploadCancelled') });
    signal.addEventListener('abort', () => request.abort());
    request.send(data);
  });
}

/** Saves what is at an address of ours, as the browser saves things. */
export function download(url: string) {
  const a = document.createElement('a');
  a.href = url;
  a.download = '';
  a.hidden = true;
  document.body.append(a);
  a.click();
  a.remove();
}
