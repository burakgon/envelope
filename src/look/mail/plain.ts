// What somebody has written, set in our own type. A letter comes in the clothes of whatever program it was written with:
// here its words, its lists and its pictures are taken out of those, one by one, and put into elements that are made here.
// Nothing a stranger has sent gets into the page itself: no element, no attribute and no style of theirs, only text, and
// addresses that `written` has let through.
import { t } from '../../lib/i18n';
import { linkStatus } from '../../lib/stores/linkStatus.svelte';
import { nativeMenu } from '../../lib/utils/contextmenu';
import { linkAddress } from '../../lib/utils/html';
import { linkTarget } from '../../lib/utils/links';
import { h } from '../kit/dom';
import { follow, link as menu } from './link';

const WORDS: Record<string, string> = { b: 'b', strong: 'b', i: 'i', em: 'i', cite: 'i', dfn: 'i', var: 'i', u: 'u', ins: 'u', s: 's', strike: 's', del: 's', code: 'code', tt: 'code', kbd: 'code', samp: 'code', sub: 'sub', sup: 'sup', small: 'small', mark: 'mark' };
const BLOCKS: Record<string, string> = { ul: 'ul', menu: 'ul', dir: 'ul', ol: 'ol', blockquote: 'blockquote', h1: 'h2', h2: 'h2', h3: 'h3', h4: 'h3', h5: 'h3', h6: 'h3', pre: 'pre', hr: 'hr', table: 'table' };
const HOLDS = new Set('div p section article main header footer aside center address details summary figure figcaption hgroup nav dl dt dd li body html td th tr tbody thead tfoot caption fieldset'.split(' '));
const isBlock = (n: Node) => n instanceof Object && n.nodeType === 1 && (HOLDS.has((n as Element).localName) || (n as Element).localName in BLOCKS || (n as Element).localName === 'button');
const holdsBlocks = (el: Element): boolean => [...el.childNodes].some((n) => n.nodeType === 1 && (isBlock(n) || (!((n as Element).localName in WORDS) && holdsBlocks(n as Element))));
const SIGNED = /(?:^|\s)(?:gmail_signature|moz-signature|x_signature|elementToProof_signature)(?:\s|$)/;
const signs = (el: Element) => SIGNED.test(el.getAttribute('class') ?? '') || /^(?:x_)*(?:Signature|AppleMailSignature|ms-outlook-mobile-signature)$/i.test(el.id) || el.getAttribute('data-smartmail') === 'gmail_signature';

/** Red is what somebody wrote into the middle of my words. Black, white and grey are only how their program looks. */
function hue(colour: string): string {
  const m = /^rgba?\(\s*([\d.]+)[\s,]+([\d.]+)[\s,]+([\d.]+)/.exec(colour);
  if (!m) return '';
  const [r, g, b] = [+m[1] / 255, +m[2] / 255, +m[3] / 255];
  const [max, min] = [Math.max(r, g, b), Math.min(r, g, b)];
  const d = max - min;
  if (d < 0.28) return '';
  const at = max === r ? ((g - b) / d + 6) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return String(Math.round(at * 60));
}
const PLAIN = new Map<string, string>();
/** A colour by whatever name it goes. */
function rgb(value: string): string {
  if (!value) return '';
  if (/^rgb/.test(value)) return value;
  let c = PLAIN.get(value);
  if (c === undefined) {
    const el = new Option().style;
    el.color = value;
    const ctx = document.createElement('canvas').getContext('2d');
    if (ctx && el.color) {
      ctx.fillStyle = el.color;
      const hex = ctx.fillStyle;
      c = /^#/.test(hex) ? `rgb(${parseInt(hex.slice(1, 3), 16)}, ${parseInt(hex.slice(3, 5), 16)}, ${parseInt(hex.slice(5, 7), 16)})` : hex;
    }
    PLAIN.set(value, (c ??= ''));
  }
  return c;
}

/** Where a link goes that one presses on. */
export let opens = follow;
/** Letters one writes from a link are written here. */
export const writes = (f: (href: string) => boolean) => (opens = (href) => void (f(href) || follow(href)));
function link(el: Element, inside: Node[]): Node {
  const href = linkAddress(el.getAttribute('href') ?? '');
  if (!href) return h('span', null, inside);
  const words = el.textContent ?? '';
  const where = linkTarget(href, words);
  const a: HTMLElement = h('a', {
    href, rel: 'noopener noreferrer', target: '_blank', draggable: false,
    onclick: (e: MouseEvent) => (e.preventDefault(), linkStatus.hide(a), opens(href)),
    onauxclick: (e: MouseEvent) => e.button === 1 && (e.preventDefault(), opens(href)),
    oncontextmenu: (e: MouseEvent) => nativeMenu(e) || e.shiftKey || (e.preventDefault(), e.stopPropagation(), linkStatus.hide(a), menu(href, e.clientX, e.clientY, opens)),
    onpointerenter: () => linkStatus.show(a, where), onpointerleave: () => linkStatus.hide(a), onfocus: () => linkStatus.show(a, where), onblur: () => linkStatus.hide(a),
  }, inside);
  // It says one place and goes to another one.
  if (where?.claimed) a.classList.add('lies');
  return a;
}
function picture(el: Element): Node | null {
  const src = el.getAttribute('src');
  const alt = el.getAttribute('alt')?.trim() ?? '';
  if (!src) return el.classList.contains('env-blocked') ? h('span.unseen', { title: alt || undefined }) : alt ? document.createTextNode(alt) : null;
  const size = (name: string) => { const n = parseInt(el.getAttribute(name) ?? '', 10); return n > 0 && n < 6000 ? n : 0; };
  const [w, high] = [size('width') || parseInt((el as HTMLElement).style.width, 10) || 0, size('height') || parseInt((el as HTMLElement).style.height, 10) || 0];
  const img = h<HTMLImageElement>('img', { alt, draggable: false, referrerPolicy: 'no-referrer', style: { width: w && w < 6000 ? `${w}px` : undefined, 'aspect-ratio': w && high ? `${w} / ${high}` : undefined } });
  if (!/^https?:/i.test(src)) img.loading = 'lazy';
  img.src = src;
  // Small ones are part of a line, like a face in a sentence.
  if ((w && w <= 28) || (high && high <= 28)) img.classList.add('tiny');
  return img;
}

/** What is within a line. */
function words(nodes: Iterable<Node>): Node[] {
  const out: Node[] = [];
  for (const n of nodes) {
    if (n.nodeType === 3) { out.push(document.createTextNode((n as Text).data)); continue; }
    if (n.nodeType !== 1) continue;
    const el = n as HTMLElement;
    const tag = el.localName;
    if (tag === 'br') { out.push(h('br')); continue; }
    if (tag === 'wbr') { out.push(h('wbr')); continue; }
    if (tag === 'img') { const p = picture(el); if (p) out.push(p); continue; }
    if (tag === 'style' || tag === 'map' || tag === 'colgroup') continue;
    let inside = words(el.childNodes);
    if (!inside.length) continue;
    if (tag === 'a') { out.push(link(el, inside)); continue; }
    // How it is written matters only where it says something.
    const { style } = el;
    const weight = style.fontWeight;
    if (/^(?:bold|bolder|[6-9]00)$/.test(weight)) inside = [h('b', null, inside)];
    if (style.fontStyle === 'italic') inside = [h('i', null, inside)];
    const line = style.textDecorationLine || style.textDecoration;
    if (/underline/.test(line)) inside = [h('u', null, inside)];
    if (/line-through/.test(line)) inside = [h('s', null, inside)];
    const colour = hue(rgb(style.color || (tag === 'font' ? el.getAttribute('color') ?? '' : '')));
    if (colour) inside = [h('span.inked', { style: { '--hue': colour } }, inside)];
    const back = hue(rgb(style.backgroundColor));
    if (back && tag !== 'mark') inside = [h('mark', null, inside)];
    if (tag in WORDS) out.push(h(WORDS[tag], null, inside));
    else out.push(...inside);
  }
  return out;
}
const says = (nodes: Node[]) => nodes.some((n) => (n.nodeType === 3 ? /\S/.test((n as Text).data) : (n as Element).localName !== 'br' && ((n as Element).localName === 'img' || !!(n as Element).textContent?.trim() || !!(n as Element).querySelector?.('img, .unseen') || (n as Element).classList.contains('unseen'))));
const tidy = (nodes: Node[]) => {
  const idle = (n: Node) => (n.nodeType === 3 ? !(n as Text).data.trim() : (n as Element).localName === 'br');
  while (nodes.length && idle(nodes[0])) nodes.shift();
  while (nodes.length && idle(nodes.at(-1)!)) nodes.pop();
  return nodes;
};

interface Way { /** Something empty lay between them. */ gap: boolean; signed: boolean; pre: boolean }
/** Everything as one paragraph below the other, however deep it lay in boxes. */
function blocks(nodes: Iterable<Node>, way: Way): HTMLElement[] {
  const out: HTMLElement[] = [];
  let line: Node[] = [];
  const put = (el: HTMLElement, tight = false) => {
    if (tight && !way.gap && out.length) el.classList.add('line');
    if (way.signed) el.classList.add('signature');
    way.gap = false;
    out.push(el);
  };
  /** What stands in one line, or in several with an empty one between them. */
  const flush = (paragraph = false) => {
    if (!line.length) return;
    const some = words(line);
    line = [];
    let part: Node[] = [];
    let first = true;
    const end = () => {
      if (says(part)) {
        const p = h('p', { dir: 'auto' }, tidy(part));
        if (way.pre) p.classList.add('as-is');
        put(p, first && !paragraph);
        first = false;
      } else if (part.some((n) => n.nodeType === 1)) way.gap = true;
      part = [];
    };
    some.forEach((n, i) => {
      const br = (x: Node | undefined) => x?.nodeType === 1 && (x as Element).localName === 'br';
      let j = i + 1;
      while (some[j]?.nodeType === 3 && !(some[j] as Text).data.trim()) j++;
      if (br(n) && br(some[j])) return end(), void (way.gap = true);
      part.push(n);
    });
    end();
  };
  for (const n of nodes) {
    if (!isBlock(n) && !(n.nodeType === 1 && !((n as Element).localName in WORDS) && holdsBlocks(n as Element))) { line.push(n); continue; }
    const el = n as HTMLElement;
    const tag = el.localName;
    if (tag === 'button') { flush(); continue; }
    if (el.classList.contains('env-quote')) { flush(); out.push(quote(el)); continue; }
    const signed = way.signed;
    if (signs(el)) flush(), (way.signed = true);
    const pre = way.pre;
    if (el.classList.contains('env-plain') || /^(?:pre|pre-wrap|break-spaces)$/.test(el.style.whiteSpace)) flush(), (way.pre = true);
    if (tag in BLOCKS) flush(), put(block(el, BLOCKS[tag]));
    else if (holdsBlocks(el)) {
      flush();
      const some = blocks(el.childNodes, way);
      if (tag === 'p' || tag === 'dl') some[0]?.classList.remove('line');
      else if (some.length && out.length && !some[0].classList.contains('line') && some[0].localName === 'p' && !way.gap && !some[0].dataset.apart) some[0].classList.add('line');
      out.push(...some);
    } else {
      flush();
      line = [...el.childNodes];
      if (!says(words(line))) (way.gap ||= tag !== 'p' || !!el.querySelector('br')), (line = []);
      else flush(tag === 'p' || el.classList.contains('env-plain'));
    }
    way.pre = pre;
    way.signed = signed;
  }
  flush();
  return out;
}
const fresh = (): Way => ({ gap: false, signed: false, pre: false });
function block(el: HTMLElement, as: string): HTMLElement {
  if (as === 'hr') return h('hr');
  if (as === 'pre') return h('pre', null, el.textContent ?? '');
  if (as === 'table') return table(el);
  if (as === 'ul' || as === 'ol') {
    const from = parseInt(el.getAttribute('start') ?? '', 10);
    const items = [...el.children].map((li) => {
      if (li.localName !== 'li') return h('li.none', null, blocks([li], fresh()));
      return h('li', { dir: 'auto' }, holdsBlocks(li) ? blocks(li.childNodes, fresh()) : tidy(words(li.childNodes)));
    });
    return h(as, from > 1 ? { start: from } : null, items);
  }
  if (as === 'blockquote') return h('blockquote', null, blocks(el.childNodes, fresh()));
  return h(as, { dir: 'auto' }, tidy(words(el.childNodes)));
}
/** A table with figures stays one. One that only holds words together is taken away. */
function table(el: HTMLElement): HTMLElement {
  const rows = [...el.querySelectorAll('tr')];
  const wide = Math.max(0, ...rows.map((r) => r.children.length));
  if (wide < 2 || rows.length < 2) return h('div.cells', null, blocks(rows.flatMap((r) => [...r.children]), fresh()));
  const whole = (x: Element, name: string) => { const n = parseInt(x.getAttribute(name) ?? '', 10); return n > 1 && n < 100 ? n : undefined; };
  return h('div.table', { 'data-sideways': '' }, h('table', null, rows.map((r) => h('tr', null, [...r.children].map((c) => h(c.localName === 'th' ? 'th' : 'td', { colSpan: whole(c, 'colspan') ?? 1, rowSpan: whole(c, 'rowspan') ?? 1, dir: 'auto' }, holdsBlocks(c) ? blocks(c.childNodes, fresh()) : tidy(words(c.childNodes))))))));
}
/** What was said before lies folded below it. */
function quote(el: HTMLElement): HTMLElement {
  const box = h('div.before');
  const b: HTMLElement = h('button.earlier', { type: 'button', title: t('mailFrame.showQuotedText'), 'aria-label': t('mailFrame.showQuotedText'), 'aria-expanded': 'false', onclick: () => b.dispatchEvent(new CustomEvent('unfold', { bubbles: true, detail: () => {
    const shut = box.childElementCount > 1;
    if (shut) box.lastElementChild!.remove();
    else box.append(h('div.quoted', null, blocks(el.childNodes, fresh())));
    b.setAttribute('aria-expanded', String(!shut));
  } })) }, h('i'), h('i'), h('i'));
  box.append(b);
  return box;
}
/** A form answers with its fields when it is asked for something of its own, as what is in it. What a letter has of them
    only holds words together. */
function formless(body: HTMLElement) {
  const inside = Object.getOwnPropertyDescriptor(Node.prototype, 'childNodes')!.get!;
  // The one furthest inside first, or it would be moved with the one around it.
  for (const f of [...body.querySelectorAll('form')].reverse()) Element.prototype.replaceWith.call(f, h('div', null, [...(inside.call(f) as NodeListOf<ChildNode>)]));
}
/** The whole letter, in paragraphs. */
export function rebuild(body: HTMLElement): HTMLElement[] {
  formless(body);
  const out = blocks(body.childNodes, fresh());
  out[0]?.classList.remove('line');
  return out;
}
