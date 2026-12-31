// What one writes a letter in: the editor of the app, with the same rules about what a letter may hold. What one marks gets
// a small piece of glass above it, with the few things one does most; everything else there is to a text lies in one card.
import { Editor, type AnyExtension } from '@tiptap/core';
import TextAlign from '@tiptap/extension-text-align';
import { BackgroundColor, Color, FontSize, TextStyle } from '@tiptap/extension-text-style';
import StarterKit from '@tiptap/starter-kit';
import { Picture, waitingPictures } from './picture';
import { Signature, focusAboveSignature, replaceSignature, signatureRange } from './signature';
import { lands } from './text';
import { toasts } from '../../lib/stores/toasts.svelte';
import { chord } from '../../lib/utils/keys';
import { quiet } from '../../lib/utils/trusted';
import { Card, over } from '../kit/card';
import { after, calm, run } from '../kit/clock';
import { h, type Own } from '../kit/dom';
import { hear } from '../kit/ears';
import { I } from '../kit/icons';
import { Seg } from '../kit/seg';
import { Spring, clamp, mix } from '../kit/spring';
import { win } from '../kit/win';
import { t } from '../world';

/** A picture larger than that makes a letter heavy to send and to open. */
const HEAVY = 10 * 1024 * 1024;
const ctrl = (letter: string) => chord(`Ctrl ${letter}`, '+');

/** What one marks has a light ground, and words without a colour of their own would be as light in the dark. Only what one
 *  sees while one writes says so, not the letter. A rule about `style` could do it, too, but as long as there is one of
 *  those, Safari's engine compares every rule there is again for whatever moves. */
const Marked = TextStyle.extend({
  addMarkView: () => ({ mark, HTMLAttributes }) => {
    const dom = document.createElement('span');
    for (const [k, v] of Object.entries(HTMLAttributes)) if (v !== null && v !== undefined) dom.setAttribute(k, String(v));
    dom.classList.toggle('marked', !!mark.attrs.backgroundColor && !mark.attrs.color);
    return { dom };
  },
});

export interface Hand {
  /** What it is for, as long as nothing is written. */
  hint: () => string;
  change: () => void;
  send: () => void;
  files: (f: File[]) => void;
  /** Whether one is in it. */
  focus?: (on: boolean) => void;
  /** Escape: one wants out of it. */
  leave?: () => void;
  /** What else can lie between the words. */
  also?: AnyExtension[];
}
export class Pen {
  readonly el = h('div.words.blank');
  private it: Editor | null = null;
  constructor(readonly hand: Hand) {
    this.el.addEventListener('mousedown', (e) => this.aims(e));
    this.hints();
  }
  hints() {
    const s = this.hand.hint();
    this.el.dataset.hint = s;
    this.it?.view.dom.setAttribute('aria-label', s);
  }
  /** It is made when one begins, and each letter has one of its own: what one takes back belongs to that letter. */
  get editor() {
    return this.it ?? this.begin('');
  }
  get begun() {
    return !!this.it;
  }
  /** `own`: the part of it that is surely one's own. Pictures from elsewhere in the rest wait until one wants to see them. */
  begin(html: string, own?: string | null): Editor {
    this.stop();
    const { waits, wanted, started } = waitingPictures(own);
    const it = (this.it = new Editor({
      element: this.el,
      // Its few rules are in base.css. It would put them into the page whenever somebody begins to write, and take them out
      // again after: then all of the page's rules are read anew, which takes three pictures.
      injectCSS: false,
      content: quiet(html),
      extensions: [
        StarterKit.configure({ link: { openOnClick: false, autolink: true, linkOnPaste: true, HTMLAttributes: { rel: 'noopener noreferrer' } }, heading: { levels: [1, 2, 3] } }),
        Picture.configure({ inline: true, allowBase64: true, waits, wanted, label: () => t('message.loadImages') }),
        Marked,
        Color,
        BackgroundColor,
        FontSize,
        TextAlign.configure({ types: ['heading', 'paragraph'] }),
        Signature,
        ...(this.hand.also ?? []),
      ],
      editorProps: {
        // The line one is in is seen as a whole.
        scrollThreshold: 14,
        scrollMargin: 18,
        attributes: { class: 'own-words', role: 'textbox', 'aria-multiline': 'true', 'aria-label': this.hand.hint(), spellcheck: 'true' },
        handleKeyDown: (_, e) => {
          if (e.key === 'Escape' && !e.isComposing && this.hand.leave) return e.stopPropagation(), this.hand.leave(), true;
          if (!(e.ctrlKey || e.metaKey)) return false;
          if (e.key === 'Enter') return this.hand.send(), true;
          if (e.key.toLowerCase() === 'k' && !e.shiftKey) return shape.link(this), true;
          return false;
        },
        handlePaste: (_, e) => {
          const files = [...(e.clipboardData?.files ?? [])];
          if (!files.length) return false;
          this.pictures(files.filter((f) => f.type.startsWith('image/')));
          const rest = files.filter((f) => !f.type.startsWith('image/'));
          if (rest.length) this.hand.files(rest);
          return true;
        },
      },
      onUpdate: () => (this.look(), this.hand.change()),
      onSelectionUpdate: () => shape.look(this),
      onTransaction: () => shape.tell(this),
      onFocus: () => (shape.look(this), this.hand.focus?.(true), lands(it.view.dom, () => it.view.focus())),
      onBlur: () => (shape.leave(this), this.hand.focus?.(false)),
    }));
    started();
    this.look();
    return it;
  }
  stop() {
    shape.leave(this);
    const { it } = this;
    this.it = null;
    this.el.replaceChildren();
    // To end it takes a whole picture. That can wait until nothing moves any more.
    if (it) after(calm() ? 0 : 900, () => it.destroy());
    this.el.classList.add('blank');
  }
  /** Where the signature begins, or the end. */
  private get end() {
    return this.it ? (signatureRange(this.it)?.from ?? this.it.state.doc.content.size) : 0;
  }
  /** Whether there is anything one has written. */
  get some() {
    return this.has();
  }
  private has(lists = false) {
    if (!this.it) return false;
    let some = false;
    this.it.state.doc.nodesBetween(0, this.end, (n) => {
      if (n.isText ? n.text!.trim() : n.type.name === 'image' || n.type.name === 'times' || n.type.name === 'horizontalRule' || (lists && /list|quote|code|heading/i.test(n.type.name))) some = true;
      return !some;
    });
    return some;
  }
  private look() {
    this.el.classList.toggle('blank', !this.has(true) && (this.it?.state.doc.firstChild?.nodeSize ?? 0) <= 2);
  }
  html = () => this.it?.getHTML() ?? '';
  /** Only the words, without the signature. */
  text = () => (this.it ? this.it.state.doc.textBetween(0, this.end, '\n', ' ').trim() : '');
  /** One goes on where one has stopped: at the end of what is written, above the signature. */
  /** `end`: at the end of what is written, wherever one was in it. */
  focus(end = false) {
    const it = this.editor;
    if (end || !it.view.hasFocus()) focusAboveSignature(it);
  }
  get focused() {
    return !!this.it?.view.hasFocus();
  }
  blur = () => this.it?.view.dom.blur();
  sign = (html: string | null) => replaceSignature(this.editor, html);
  /** Something that is written already, where one is. */
  put = (html: string) => void this.editor.chain().focus().insertContent(quiet(html)).run();
  /** What was typed before one could write here. */
  types(words: string) {
    const lines = words.split('\n').map((text) => (text ? [{ type: 'text', text }] : []));
    if (words) this.editor.chain().focus().insertContent(lines.length > 1 ? lines.map((content) => ({ type: 'paragraph', content })) : lines[0]).run();
  }
  /** Something in the place of all of it. The signature stays. */
  instead(html: string) {
    const it = this.editor;
    it.chain().insertContentAt({ from: 0, to: this.end }, quiet(html)).run();
    focusAboveSignature(it);
  }
  /** Somebody has gone on with it elsewhere. */
  renew(html: string) {
    this.editor.commands.setContent(quiet(html), { emitUpdate: false });
    this.look();
  }
  /** Nobody means the last line of a signature by pressing below it, or on it while nothing is written yet. */
  private aims(e: MouseEvent) {
    const it = this.it;
    if (!it || e.button || e.shiftKey || (e.detail > 1 && it.view.hasFocus())) return;
    const r = signatureRange(it);
    if (!r) return;
    const at = it.view.posAtCoords({ left: e.clientX, top: e.clientY })?.pos ?? it.state.doc.content.size;
    if (at < r.to && !(at > r.from && !this.some)) return;
    e.preventDefault();
    focusAboveSignature(it);
  }
  pictures(files: File[]) {
    for (const f of files) {
      if (f.size > HEAVY) {
        toasts.error(t('composer.fileTooLarge', { name: f.name }));
        continue;
      }
      const reader = new FileReader();
      reader.onload = () => this.it?.chain().focus().setImage({ src: String(reader.result), alt: f.name }).run();
      reader.readAsDataURL(f);
    }
  }
}

// ---------- How it looks ----------

interface Tool { id: string; name: string; icon: Own; is?: (e: Editor) => boolean; does: (p: Pen, el: HTMLElement) => void }
const chain = (p: Pen) => p.editor.chain().focus();
const TOOLS = {
  bold: { name: t('editor.bold', { shortcut: ctrl('B') }), icon: I.bold, is: (e: Editor) => e.isActive('bold'), does: (p: Pen) => void chain(p).toggleBold().run() },
  italic: { name: t('editor.italic', { shortcut: ctrl('I') }), icon: I.italic, is: (e: Editor) => e.isActive('italic'), does: (p: Pen) => void chain(p).toggleItalic().run() },
  under: { name: t('editor.underline', { shortcut: ctrl('U') }), icon: I.under, is: (e: Editor) => e.isActive('underline'), does: (p: Pen) => void chain(p).toggleUnderline().run() },
  strike: { name: t('editor.strikethrough'), icon: I.strike, is: (e: Editor) => e.isActive('strike'), does: (p: Pen) => void chain(p).toggleStrike().run() },
  codes: { name: t('editor.code'), icon: I.codes, is: (e: Editor) => e.isActive('code'), does: (p: Pen) => void chain(p).toggleCode().run() },
  rows: { name: t('editor.bulletedList'), icon: I.rows, is: (e: Editor) => e.isActive('bulletList'), does: (p: Pen) => void chain(p).toggleBulletList().run() },
  numbers: { name: t('editor.numberedList'), icon: I.numbers, is: (e: Editor) => e.isActive('orderedList'), does: (p: Pen) => void chain(p).toggleOrderedList().run() },
  quote: { name: t('editor.quote'), icon: I.quote, is: (e: Editor) => e.isActive('blockquote'), does: (p: Pen) => void chain(p).toggleBlockquote().run() },
  link: { name: t('editor.link', { shortcut: ctrl('K') }), icon: I.link, is: (e: Editor) => e.isActive('link'), does: (p: Pen) => shape.link(p) },
  letters: { name: t('composer.formatting'), icon: I.letters, does: (p: Pen, el: HTMLElement) => void format(p, el) },
} satisfies Record<string, Omit<Tool, 'id'>>;
const tool = (id: keyof typeof TOOLS): Tool => ({ id, ...TOOLS[id] });
const press = (x: Tool, pen: () => Pen | null) => {
  const el = h('button.icon', { type: 'button', title: x.name, 'aria-label': x.name, 'data-id': x.id, html: x.icon, onpointerdown: (e: Event) => e.preventDefault(), onclick: () => { const p = pen(); if (p) x.does(p, el), tell(el, x, p); } });
  return el;
};
const tell = (el: HTMLElement, x: Tool, p: Pen) => {
  if (!x.is) return;
  const on = x.is(p.editor);
  el.classList.toggle('on', on);
  el.setAttribute('aria-pressed', String(on));
};

/** The glass above what is marked. It goes along with it. */
class Shape {
  private on = false;
  private pen: Pen | null = null;
  private x = new Spring(0, [38, 0.86]);
  private y = new Spring(0, [38, 0.86]);
  private k = new Spring(0, [38, 0.72]);
  private address = h<HTMLInputElement>('input', { type: 'text', inputMode: 'url', placeholder: t('editor.linkUrl'), spellcheck: false, autocomplete: 'off', 'aria-label': t('editor.linkUrl'), 'data-esc': '' });
  private tools = (['bold', 'italic', 'under', 'rows', 'quote', 'link', 'letters'] as const).map((id) => {
    const x = tool(id);
    return { x, el: press(x, () => this.pen) };
  });
  readonly el = h('div.pill.shape', { role: 'toolbar', 'aria-label': t('composer.formatting') }, ...this.tools.map((x) => x.el), this.address);
  constructor() {
    over.append(this.el);
    this.address.addEventListener('keydown', (e) => {
      e.stopPropagation();
      if (e.key !== 'Enter' && e.key !== 'Escape') return;
      e.preventDefault();
      const s = this.address.value.trim();
      const p = this.pen;
      this.el.classList.remove('asks');
      if (!p) return;
      if (e.key === 'Escape') return void p.editor.commands.focus();
      const href = !s || /^[a-z][a-z0-9+.-]*:/i.test(s) ? s : /^[^\s@/]+@[^\s@/]+\.[^\s@/]+$/.test(s) ? `mailto:${s}` : `https://${s}`;
      const c = p.editor.chain().focus().extendMarkRange('link');
      if (!href) c.unsetLink().run();
      // Without any words the address stands there itself.
      else if (p.editor.state.selection.empty && !p.editor.isActive('link')) c.insertContent({ type: 'text', text: s, marks: [{ type: 'link', attrs: { href } }] }).run();
      else c.setLink({ href }).setTextSelection(p.editor.state.selection.to).run();
    });
    this.address.addEventListener('blur', () => (this.el.classList.remove('asks'), this.shut()));
  }
  /** Where it leads. */
  link(p: Pen) {
    this.pen = p;
    if (p.editor.isActive('link')) p.editor.chain().extendMarkRange('link').run();
    this.el.classList.add('asks');
    this.address.value = (p.editor.getAttributes('link').href as string | undefined) ?? '';
    this.comes();
    this.address.focus({ preventScroll: true });
    this.address.select();
  }
  /** Something in it is another one, or was only pressed. */
  tell(p: Pen) {
    if (p !== this.pen || !p.begun) return;
    for (const { x, el } of this.tools) tell(el, x, p);
    parts?.();
  }
  look(p: Pen) {
    if (this.el.classList.contains('asks')) return;
    const e = p.editor;
    const { from, to, empty } = e.state.selection;
    // With everything there is to it open, a part of that would only be in the way.
    if (empty || parts || !e.view.hasFocus() || !e.state.doc.textBetween(from, to, ' ').trim()) return this.shut();
    this.pen = p;
    this.comes();
  }
  private comes() {
    const e = this.pen!.editor;
    const { from, to } = e.state.selection;
    const [a, b] = [e.view.coordsAtPos(from), e.view.coordsAtPos(to)];
    // Of several lines the first one is as wide as it goes.
    const one = Math.abs(a.top - b.top) < 4;
    const [left, right] = one ? [a.left, b.right] : [a.left, Math.max(a.left, e.view.dom.getBoundingClientRect().right)];
    const w = this.el.offsetWidth || 230;
    const x = clamp((left + right) / 2, w / 2 + 10, win.w - w / 2 - 10);
    const y = a.top > 70 ? a.top - 26 : b.bottom + 26;
    if (!this.on && this.k.x < 0.1) this.x.jump(x), this.y.jump(y);
    else this.x.go(x), this.y.go(y);
    this.on = true;
    this.el.classList.add('on');
    this.k.go(1, [38, 0.72]);
    if (calm()) for (const s of [this.x, this.y, this.k]) s.jump(s.to);
    this.tell(this.pen!);
    run(this.step);
  }
  leave(p: Pen) {
    if (p === this.pen && !this.el.classList.contains('asks')) this.shut();
  }
  private shut() {
    if (!this.on) return;
    this.on = false;
    this.el.classList.remove('on');
    this.k.go(0, [52, 1]);
    run(this.step);
  }
  private step = (dt: number) => {
    for (const s of [this.x, this.y, this.k]) s.step(dt);
    const s = this.el.style;
    s.transform = `translate3d(${this.x.x.toFixed(2)}px,${this.y.x.toFixed(2)}px,0) translate(-50%,-50%) scale(${mix(0.72, 1, this.k.x).toFixed(3)})`;
    s.opacity = String(clamp(this.k.x * 1.5));
    s.visibility = this.k.x < 0.01 ? 'hidden' : 'visible';
    return ![this.x.still(0.05), this.y.still(0.05), this.k.still(0.002)].every(Boolean);
  };
}
export const shape = new Shape();

/** What is open in the card right now is told what one is in. */
let parts: (() => void) | null = null;
/** Read on white by most people, whatever one looks at oneself. */
const INKS = ['#d93025', '#e8710a', '#188038', '#1a73e8', '#9334e6', '#c2185b', '#5f6368'];
const MARKS = ['#fff59d', '#ffe0b2', '#c8e6c9', '#bbdefb', '#e1bee7', '#f8bbd0'];
/** Everything there is to a text. It stays open while one tries what fits. */
export function format(p: Pen, from: HTMLElement) {
  const e = p.editor;
  const style = (k: 'color' | 'backgroundColor' | 'fontSize') => (e.getAttributes('textStyle')[k] as string | undefined) ?? null;
  const all: (() => void)[] = [];
  const one = (id: keyof typeof TOOLS) => {
    const x = tool(id);
    const el = press(x, () => p);
    all.push(() => tell(el, x, p));
    return el;
  };
  const line = (name: string, ...els: (HTMLElement | null)[]) => h('div.format-line', { role: 'group', 'aria-label': name }, els);
  const sizes = [['editor.sizeSmall', '12px'], ['editor.sizeNormal', null], ['editor.sizeLarge', '18px'], ['editor.sizeHuge', '24px']] as const;
  const at = () => Math.max(0, sizes.findIndex(([, v]) => v === style('fontSize')));
  const seg = new Seg(sizes.map(([k]) => t(k)), (i) => void (sizes[i][1] ? chain(p).setFontSize(sizes[i][1]!).run() : chain(p).unsetFontSize().run()), at());
  hear(seg.el, 'pointerdown', (x) => x.preventDefault());
  all.push(() => at() !== seg.at && seg.go(at()));
  const dots = (name: string, k: 'color' | 'backgroundColor', some: string[], set: (c: string | null) => void) =>
    line(name, ...[null, ...some].map((c) => {
      const el = h(`button.dab${c ? '' : '.none'}${k === 'backgroundColor' ? '.wide' : ''}`, { type: 'button', style: c ? { '--c': c } : null, title: c ? name : t('editor.noColor'), 'aria-label': c ? `${name} ${c}` : t('editor.noColor'), onpointerdown: (x: Event) => x.preventDefault(), onclick: () => set(c) });
      all.push(() => el.classList.toggle('on', (style(k) ?? null) === c));
      return el;
    }));
  const lines = [['lefts', 'left', 'editor.alignLeft'], ['centers', 'center', 'editor.alignCenter'], ['rights', 'right', 'editor.alignRight'], ['fulls', 'justify', 'editor.alignJustify']] as const;
  const input = h<HTMLInputElement>('input', { type: 'file', accept: 'image/*', multiple: true, hidden: true });
  input.addEventListener('change', () => (p.pictures([...(input.files ?? [])]), c.shut()));
  const soft = (name: string, icon: Own, does: () => void) => h('button.icon', { type: 'button', title: name, 'aria-label': name, html: icon, onpointerdown: (x: Event) => x.preventDefault(), onclick: does });
  const c = new Card(from, h('div.note.format', null,
    line(t('composer.formatting'), one('bold'), one('italic'), one('under'), one('strike'), h('i.gap'), one('rows'), one('numbers'), one('quote'), one('codes')),
    seg.el,
    dots(t('editor.textColor'), 'color', INKS, (x) => void (x ? chain(p).setColor(x).run() : chain(p).unsetColor().run())),
    dots(t('editor.highlight'), 'backgroundColor', MARKS, (x) => void (x ? chain(p).setBackgroundColor(x).run() : chain(p).unsetBackgroundColor().run())),
    line(t('editor.alignment'), ...lines.map(([icon, to, name]) => {
      const el = soft(t(name), I[icon], () => void chain(p).setTextAlign(to).run());
      all.push(() => el.classList.toggle('on', to === 'left' ? !lines.some(([, x]) => x !== 'left' && e.isActive({ textAlign: x })) : e.isActive({ textAlign: to })));
      return el;
    }), h('i.gap'), soft(t('editor.insertPicture'), I.picture, () => input.click()), soft(TOOLS.link.name, I.link, () => (c.shut(), shape.link(p))), soft(t('editor.clearFormatting'), I.plain, () => void chain(p).unsetAllMarks().clearNodes().run())),
    input), { w: 306, way: ['up', 'down'], align: 'start' });
  const now = (parts = () => e.isDestroyed || all.forEach((f) => f()));
  now();
  shape.leave(p);
  c.onshut = () => parts === now && ((parts = null), shape.look(p));
  return c;
}
