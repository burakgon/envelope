// The app on a phone: the shell is the one of the computer (`shell.ts`), without windows, menus and folders. What
// somebody chooses is copied to where the shell can read it, and what somebody keeps is written there first; then the
// phone asks where to put it (src-tauri/src/phone/files.rs).

import type { Call } from './engine';
import type { Api } from './index';
import { invoke, shellApi, type Shell } from './shell';
import { chooseFiles, LARGEST } from '../cloud/files';
import { t } from '../i18n';
import { fileSize } from '../utils/format';

/** So much goes over at once. */
const PIECE = 768 * 1024;
const android = /android/i.test(navigator.userAgent);
/** Where the shell answers with pictures and files: Android has no schemes of an app's own in a page. */
const FILES = android ? 'http://att.localhost' : 'att://localhost';

const base64 = (piece: Blob) =>
  new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve((reader.result as string).split(',', 2)[1] ?? '');
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(piece);
  });

/** Copies a file to where the shell can read it; answers with its path there. */
async function bring(name: string, data: Blob): Promise<string> {
  if (data.size > LARGEST) throw { kind: 'invalid', message: t('cloud.fileTooLarge', { name, size: fileSize(LARGEST) }) };
  const path = await invoke<string>('file_begin', { name });
  for (let at = 0; at < data.size; at += PIECE) await invoke('file_piece', { path, piece: await base64(data.slice(at, at + PIECE)) });
  return path;
}

const never = () => () => {};

export function phoneApi(command: Call): Shell {
  /** Places that the phone still has to be told of. */
  const places = new Set<string>();
  const place = async (name: string | null) => {
    const path = await invoke<string>('file_place', { name });
    places.add(path);
    return path;
  };
  const shell = shellApi(async (name, args) => {
    const answer = await command(name, args);
    const written = Object.values(args ?? {}).find((v): v is string => typeof v === 'string' && places.has(v));
    if (written) {
      places.delete(written);
      await invoke('file_keep', { path: written });
    }
    return answer as never;
  });
  const pick = async (multiple: boolean, accept?: string) => {
    const paths: string[] = [];
    // Android knows few of the kinds of files by their ends, and would not show the others.
    for (const file of await chooseFiles(multiple, android ? '' : accept)) paths.push(await bring(file.name, file));
    return paths;
  };
  const api: Partial<Api> = {
    platform: 'phone',
    windowed: false,
    // Apple brings new versions to iPhones. On Android they come as on a computer, where no shop brings them, and it
    // is the phone that knows when nobody looks (src-tauri/src/phone/updates.rs).
    updates: android
      ? { ...shell.updates, restart: () => invoke('restart'), onRestartAsked: never }
      : { find: async () => null, onFound: never, install: () => Promise.reject(new Error('not here')), onProgress: never, restart: async () => {}, onRestartAsked: never },
    main: { restored: async () => null, onRelease: never, release: async () => false },
    autostart: { get: async () => false, set: async () => {} },
    mailLinks: null,
    accountsElsewhere: async () => [],

    stashFile: async (name, data) => (await shell.fileInfo([await bring(name, new Blob([data as Uint8Array<ArrayBuffer>]))]))[0],
    pickFiles: () => pick(true),
    pickFile: async (_title, kinds) => (await pick(false, kinds.flatMap((k) => k.extensions.map((end) => `.${end}`)).join(',')))[0] ?? null,
    pickSavePath: place,
    pickFolder: () => place(null),
    revealPath: async () => {},
    attachmentUrl: (id) => `${FILES}/file/${id}`,
    inlineUrl: (message, cid) => `${FILES}/inline/${message}/${encodeURIComponent(cid)}`,

    setDecorations: async () => {},
    window: {
      minimize: async () => {},
      toggleMaximize: async () => {},
      close: async () => {},
      isMaximized: async () => false,
      onResized: never,
      setTitle: async () => {},
      setTheme: async () => {},
      setZoom: async () => {},
      onCloseRequested: never,
    },
    // There is one window: what asks for another opens in it (utils/launch.ts).
    windows: { ...shell.windows, open: async () => {}, focus: async () => false, handOver: async () => false },
  };
  return { ...shell, ...api };
}
