// Pictures inside the composer's editor. One on the web that the text came with waits until the
// person clicks it: a draft begun in another app can quote a stranger's mail, whose sender would
// see that it was opened. In the message that is sent it stays as it is.

import Image, { type ImageOptions } from '@tiptap/extension-image';

/**
 * Which pictures wait: those on the web that the editor finds in the text it starts with, but for
 * the ones in `own`. Those that come later the person has put there. Without `own`, none wait.
 */
export function waitingPictures(own: string | null | undefined) {
  const doc = own === undefined ? null : new DOMParser().parseFromString(own ?? '', 'text/html');
  const known = new Set([...(doc?.querySelectorAll('img') ?? [])].map((img) => img.getAttribute('src')));
  const waiting = new Set<string>();
  let starting = !!doc;
  return {
    waits(src: string) {
      if (starting && !/^data:/i.test(src) && !known.has(src)) waiting.add(src);
      return waiting.has(src);
    },
    wanted: (src: string) => void waiting.delete(src),
    started: () => (starting = false),
  };
}

export interface PictureOptions extends ImageOptions {
  /** Whether a picture waits for a click. */
  waits: (src: string) => boolean;
  /** It was clicked. */
  wanted: (src: string) => void;
  /** What the click does. */
  label: () => string;
}

export const Picture = Image.extend<PictureOptions>({
  addOptions() {
    return { ...this.parent!(), waits: () => false, wanted: () => {}, label: () => '' };
  },

  addNodeView() {
    return ({ node, HTMLAttributes }) => {
      const picture = document.createElement('img');
      for (const [name, value] of Object.entries(HTMLAttributes)) if (value != null && name !== 'src') picture.setAttribute(name, String(value));
      const src = String(node.attrs.src ?? '');
      if (!this.options.waits(src)) {
        picture.src = src;
        return { dom: picture };
      }
      const dom = document.createElement('span');
      const button = document.createElement('button');
      button.type = 'button';
      button.className = 'waiting';
      button.textContent = String(node.attrs.alt ?? '').trim() || this.options.label();
      button.title = `${this.options.label()}: ${src}`;
      button.onclick = () => {
        this.options.wanted(src);
        picture.src = src;
        button.replaceWith(picture);
      };
      dom.append(button);
      return { dom };
    };
  },
});
