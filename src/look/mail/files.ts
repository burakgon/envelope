// What lies in a letter. A picture shows what it is and comes out of the letter to stand in front of everything, together
// with the others. Any other file opens in whatever this computer opens it with.
import { api } from '../../lib/api';
import type { AttachmentInfo, DraftAttachment } from '../../lib/api/types';
import { chooseFiles } from '../../lib/cloud/files';
import { errorMessage, gaveUp, toasts } from '../../lib/stores/toasts.svelte';
import { fileIconKind, fileSize } from '../../lib/utils/format';
import { saved, showInFolder } from '../../lib/utils/saved';
import { calm } from '../kit/clock';
import { h } from '../kit/dom';
import type { Folds } from '../kit/folds';
import { I } from '../kit/icons';
import { show, type Thing } from '../kit/photo';
import { t, type Piece } from '../world';

export type { Piece };
const what = new WeakMap<Element, Piece>();
export const size = (n: number) => fileSize(n);
export const isPicture = (p: Pick<Piece, 'mime' | 'name'>) => fileIconKind(p.mime, p.name) === 'image' && !/heic|heif|tiff?$/i.test(`${p.mime} ${p.name}`);
export const pieceOf = (a: AttachmentInfo): Piece => {
  // What has only just been sent isn't stored anywhere yet.
  const p: Piece = { id: `a${a.id}`, name: a.filename, size: fileSize(a.size), bytes: a.size, mime: a.mimeType, real: a.id > 0 ? a : undefined };
  if (!p.real) return p;
  // The demo has names of pictures and no pictures.
  if (isPicture(p) && !api.isDemo) p.src = api.attachmentUrl(a.id);
  return p;
};
const fails = (e: unknown) => gaveUp(e) || toasts.error(errorMessage(e));
/** Lets the computer open it. */
export const openWith = (p: Piece) => (p.does ? p.does.open() : p.real && api.attachmentOpen(p.real.id).catch(fails));
export async function save(p: Piece) {
  if (p.does) return p.does.save();
  if (!p.real) return;
  const to = await api.pickSavePath(p.name);
  if (to) await api.attachmentSave(p.real.id, to).then(() => saved(p.name, to), fails);
}
let saving = false;
/** All of them into one folder. */
export async function saveAll(some: Piece[]) {
  if (saving) return;
  const into = await api.pickFolder(t('message.saveAllTitle'));
  if (!into) return;
  saving = true;
  const goes = toasts.show(t('message.savingAll', { count: some.length }), { kind: 'progress', duration: 0 });
  try {
    const at = await api.attachmentsSaveAll(some.flatMap((p) => (p.real ? [p.real.id] : [])), into);
    // A browser shows by itself what it brings down, and on a phone one has just said where to.
    if (api.windowed) toasts.show(t('message.savedAll', { count: at.length, folder: into.split(/[\\/]/).filter(Boolean).pop() ?? into }), { kind: 'success', action: showInFolder(at[0] ?? into), duration: 8000 });
  } catch (e) {
    if (!gaveUp(e)) toasts.error(t('message.saveAllFailed', { error: errorMessage(e) }));
  } finally {
    toasts.dismiss(goes);
    saving = false;
  }
}
/** What it is, by the end of its name: three or four letters say more than any drawing. */
const kind = (p: Piece) => (/\.([a-z0-9]{1,4})$/i.exec(p.name)?.[1] ?? '').toUpperCase();
/** One of them, as it lies in the letter. `out`: one can take it out again. */
export function chip(p: Piece, out?: () => void) {
  const end = kind(p);
  const thumb = p.src ? h<HTMLImageElement>('img', { src: p.src, alt: '', loading: 'lazy', draggable: false }) : null;
  const sign = h('i.kind', { html: p.src ? null : I.file }, end && !p.src ? h('em', null, end) : null);
  // A picture this computer can't draw is a file like the others.
  thumb?.addEventListener('error', () => ((p.src = undefined), thumb.replaceWith(h('i.kind', { html: I.file }, end ? h('em', null, end) : null))));
  const act = (name: string, icon: typeof I.close, does: () => void) => h('button.icon', { type: 'button', title: name, 'aria-label': `${name} ${p.name}`, html: icon, onclick: (e: Event) => (e.stopPropagation(), does()) });
  const el = h('div.file', { role: 'button', tabIndex: 0, title: p.name }, thumb ?? sign, h('span', null, h('b', null, p.name), h('small', null, p.size)), out ? act(t('common.remove'), I.close, out) : p.real || p.does ? act(t('attachment.saveAs'), I.save, () => void save(p)) : null);
  what.set(el, p);
  el.addEventListener('click', () => opens(el));
  el.addEventListener('keydown', (e) => e.target === el && (e.key === 'Enter' || e.key === ' ') && (e.preventDefault(), e.stopPropagation(), opens(el)));
  return el;
}
/** All pictures that lie together stand up together. */
function opens(el: HTMLElement) {
  const p = what.get(el)!;
  if (!p.src) return void openWith(p);
  const all = [...el.parentElement!.querySelectorAll<HTMLElement>('.file')].filter((x) => what.get(x)?.src);
  show(all.indexOf(el), all.map((x): Thing => {
    const one = what.get(x)!;
    return { from: x.querySelector('img') ?? x, name: one.name, says: one.size, src: one.src!, save: one.real ? () => void save(one) : undefined };
  }));
}
/** What lies in a letter. */
export const pieces = (some: Piece[]) =>
  h('div.files', null, some.map((p) => chip(p)), some.filter((p) => p.real).length > 1 ? h('div.all', null, h('button.save-all', { type: 'button', onclick: () => void saveAll(some) }, t('message.saveAll'))) : null);

// ---------- One's own ----------

/** What a server for mail takes, at most. */
const MOST = 35 * 1024 * 1024;
/** What a picture looks like that was only just put in: it is still here, whatever has been uploaded. */
const looks = new Map<string, string>();
/** What goes along with a letter. One lets it fall anywhere onto the letter, pastes it, or looks for it. */
export class Files {
  all: DraftAttachment[] = [];
  readonly el = h('div.files.own', { 'data-parts': 'pop' });
  readonly button = h('button.icon.big', { type: 'button', title: t('composer.attachFiles'), 'aria-label': t('composer.attachFiles'), html: I.clip, onpointerdown: (e: Event) => e.preventDefault(), onclick: () => void this.pick() });
  private comes = new Set<Promise<unknown>>();
  /** `folds`: of the sheet they lie on. Everything below them makes room. */
  constructor(private change: () => void, private folds: () => Folds) {}
  /** How many there are, with those that are still on their way. */
  get some() {
    return this.all.length + this.comes.size;
  }
  /** Once all of them are here. */
  ready = async () => { while (this.comes.size) await Promise.allSettled([...this.comes]); };
  async pick() {
    // A page gets the files themselves: what somebody chooses there lies here at once.
    if (api.platform === 'phone' || api.platform === 'web') return this.add(await chooseFiles(true));
    try {
      const paths = await api.pickFiles();
      if (paths.length) this.put((await api.fileInfo(paths)).map((f) => ({ filename: f.filename, mimeType: f.mimeType, size: f.size, path: f.path })));
    } catch (e) {
      fails(e);
    }
  }
  add(files: File[]) {
    for (const f of files) {
      if (f.size > MOST) {
        toasts.error(t('composer.fileTooLarge', { name: f.name }));
        continue;
      }
      // It lies there at once. Until it has got to where it is kept, it is only pale.
      const src = f.type.startsWith('image/') ? URL.createObjectURL(f) : undefined;
      const wait = chip({ id: '', name: f.name || 'Picture.png', size: size(f.size), bytes: f.size, mime: f.type, src });
      wait.classList.add('comes');
      this.lies(wait);
      const goes: Promise<void> = (async () => {
        try {
          const info = await api.stashFile(f.name, new Uint8Array(await f.arrayBuffer()));
          const a: DraftAttachment = { filename: f.name, mimeType: f.type || info.mimeType, size: f.size, path: info.path };
          if (src) looks.set(info.path, src);
          this.all = [...this.all, a];
          wait.replaceWith(this.chip(a));
        } catch (e) {
          wait.remove();
          fails(e);
        }
      })().then(() => (this.comes.delete(goes), this.change()));
      this.comes.add(goes);
    }
  }
  put(all: DraftAttachment[]) {
    for (const a of all) (this.all = [...this.all, a]), this.lies(this.chip(a));
    this.change();
  }
  private lies(el: HTMLElement) {
    this.folds().change(() => this.el.append(el));
    if (!calm()) el.animate([{ transform: 'translateY(-14px) scale(.9)', opacity: 0 }, { transform: 'translateY(2px) scale(1.02)', opacity: 1, offset: 0.6 }, { transform: 'none' }], { duration: 320, delay: (this.el.childElementCount - 1) % 6 * 40, easing: 'ease-out', fill: 'backwards' });
  }
  private chip(a: DraftAttachment) {
    const mime = a.mimeType ?? '';
    const real: AttachmentInfo | undefined = a.attachmentId != null ? { id: a.attachmentId, filename: a.filename, mimeType: mime, size: a.size ?? 0, inline: false } as AttachmentInfo : undefined;
    const p: Piece = real ? pieceOf(real) : { id: a.path ?? a.filename, name: a.filename, size: size(a.size ?? 0), bytes: a.size ?? 0, mime };
    if (a.path && !real) p.src = looks.get(a.path) ?? ((fileIconKind(mime, p.name) === 'image' && api.sentUrl(a.path)) || undefined);
    const el = chip(p, () => {
      this.all = this.all.filter((x) => x !== a);
      this.folds().change(() => el.remove());
      this.change();
    });
    return el;
  }
  /** As it is with this letter. */
  set(all: DraftAttachment[]) {
    this.all = [...all];
    this.el.replaceChildren(...all.map((a) => this.chip(a)));
  }
  /** As long as something is held above it, it says what happens when one lets go. */
  static over(el: HTMLElement, files: () => Files | null) {
    let deep = 0;
    const has = (e: DragEvent) => !!e.dataTransfer?.types.includes('Files') && !!files();
    const off = () => ((deep = 0), el.classList.remove('drops'));
    el.addEventListener('dragenter', (e) => has(e) && (e.preventDefault(), deep++, el.classList.add('drops')));
    el.addEventListener('dragover', (e) => has(e) && e.preventDefault());
    el.addEventListener('dragleave', (e) => has(e) && --deep <= 0 && off());
    el.addEventListener('drop', (e) => {
      if (!has(e)) return;
      e.preventDefault();
      e.stopPropagation();
      off();
      files()!.add([...e.dataTransfer!.files]);
    }, true);
  }
}
export const lets = () => h('div.drop-here', null, h('i', { html: I.clip }), t('composer.dropFiles'));
