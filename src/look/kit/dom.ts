// Small pieces of the page.
import { ownPage } from '../../lib/utils/trusted';
import { hear } from './ears';

/** Markup that is written in this source, a drawing for the most part. What comes from outside is never that: it is put in as text. */
export type Own = string & { readonly own: unique symbol };
export const own = (s: string) => s as Own;
const parsed = new Map<string, DocumentFragment>();
/** Read once, however often it is needed. */
export function mark(s: Own): DocumentFragment {
  let f = parsed.get(s);
  if (!f) {
    const el = document.createElement('template');
    el.innerHTML = ownPage(s);
    parsed.set(s, (f = el.content));
  }
  return f.cloneNode(true) as DocumentFragment;
}
/** Another drawing in the place of the one that is there. */
export const draw = (el: Element, s: Own) => el.replaceChildren(mark(s));

type Child = Node | string | number | null | undefined | false | Child[];
type Props = { html?: Own | null | false; [k: string]: unknown };

/** h('button.press.strong', { onclick, title }, 'Send') */
export function h<T extends HTMLElement = HTMLElement>(what: string, props?: Props | null, ...children: Child[]): T {
  const [tag, ...cls] = what.split('.');
  const el = document.createElement(tag || 'div');
  if (cls.length) el.className = cls.join(' ');
  if (props) set(el, props);
  put(el, children);
  return el as T;
}
export function set(el: HTMLElement, props: Props) {
  for (const [k, v] of Object.entries(props)) {
    if (v === undefined || v === null || v === false) continue;
    if (k.startsWith('onpointer')) hear(el, k.slice(2) as Parameters<typeof hear>[1], v as Parameters<typeof hear>[2]);
    else if (k.startsWith('on')) el.addEventListener(k.slice(2), v as EventListener);
    else if (k === 'style') typeof v === 'string' ? (el.style.cssText = v) : Object.entries(v as Props).forEach(([p, x]) => (p.startsWith('--') ? el.style.setProperty(p, String(x)) : ((el.style as unknown as Props)[p] = x)));
    else if (k === 'html') draw(el, v as Own);
    else if (k in el && k !== 'list') (el as unknown as Props)[k] = v;
    else el.setAttribute(k, v === true ? '' : String(v));
  }
}
export function put(el: HTMLElement, children: Child[]) {
  for (const c of children) {
    if (c === null || c === undefined || c === false) continue;
    if (Array.isArray(c)) put(el, c);
    else el.append(c instanceof Node ? c : String(c));
  }
}
/** Exactly these, in this order. What is there already isn't touched: what one writes in would forget that one does. */
export function lay(into: HTMLElement, want: HTMLElement[]) {
  for (const c of [...into.children]) if (!want.includes(c as HTMLElement)) c.remove();
  want.forEach((el, i) => into.children[i] !== el && into.insertBefore(el, into.children[i] ?? null));
}
/** It was a finger or a pen, no mouse. */
export const thumb = (e: Event) => ['touch', 'pen'].includes((e as PointerEvent).pointerType);
/**
 * What one presses under a field that keeps the focus meanwhile. A mouse has it at once. A finger may as well have come to
 * pull at what it lies on, so it has it when it lets go; what went away under it before that would leave the rest of the
 * tap to whatever lies below.
 */
export const takes = (take: () => void): Props => {
  let had = false;
  return {
    onpointerdown: (e: Event) => ((had = !thumb(e)), had && (e.preventDefault(), take())),
    onmousedown: (e: Event) => e.preventDefault(),
    onclick: () => (had ? (had = false) : take()),
  };
};
/** The same for a place one begins to write in by pressing beside its words. */
export function begins(el: HTMLElement, f: (e: MouseEvent) => void) {
  let finger = false;
  el.addEventListener('pointerdown', (e) => ((finger = thumb(e)), finger || f(e)));
  el.addEventListener('click', (e) => finger && ((finger = false), f(e)));
}
export const $ = <T extends HTMLElement = HTMLElement>(q: string, at: ParentNode = document) => at.querySelector<T>(q)!;
