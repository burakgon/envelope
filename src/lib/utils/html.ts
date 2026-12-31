// Email HTML preparation: sanitizing, privacy protection and presentation.
//
// Mail is written by strangers, and the page that shows it can read all of a person's mail and
// send as them. Each of these keeps a message from running a script there, by itself:
//
// 1. DOMPurify, held to the lists of elements and attributes below.
// 2. `settle`, which goes over every element that is left by rules of its own. Once parsed, a
//    message stays a tree of elements: it is never written out and read again, which is where
//    cleaned HTML has come alive before.
// 3. The content security policy of the frame. The frame starts with a page of ours, and the
//    message is put into it when that policy already holds.
// 4. The sandbox of the frame, which allows no scripts wherever our own listeners work without
//    (frames.ts).
//
// `bun run test:hostile` sends some hundreds of hostile messages through each of them alone.

import DOMPurify from 'dompurify';
import { t } from '../i18n';
import { addSheets, grows, hasRemotePictures, measuresHeight, tameStyle, type MayLoad } from './mailcss';
import { ownPage, quiet } from './trusted';

export interface PreparedEmail {
  /** The page the message's frame starts with: ours, without a word of the message. */
  shell: string;
  /** Puts the message into that page, once it has loaded. */
  fill: (doc: Document) => void;
  /** Tells one message, and one way to show it, from another. */
  key: string;
  blockedRemote: number;
  trackers: number;
  /** The email paints its own backgrounds/colors (newsletters, receipts). */
  designed: boolean;
}

export interface PrepareOptions {
  allowRemote: boolean;
  inlineUrl: (cid: string) => string;
  dark: boolean;
  darkenDesigned: boolean;
  collapseQuotes: boolean;
  /** For the printer, which leaves out the colour of a page: then only the direction of its text is taken. */
  paper?: boolean;
}

const words = (list: string) => list.trim().split(/\s+/);

/** What mail may consist of. Nothing that runs, asks for input, or holds another page. */
const TAGS = words(`
  html head body a abbr acronym address area article aside audio b bdi bdo big blink blockquote br caption center cite code
  col colgroup data dd del details dfn dir div dl dt em figcaption figure font footer h1 h2 h3 h4 h5 h6 header hgroup hr i
  img ins kbd label li main map mark marquee menu nav nobr ol p picture pre q rp rt ruby s samp section small source span
  strike strong style sub summary sup table tbody td tfoot th thead time tr tt u ul var video wbr
`);
const ATTRIBUTES = words(`
  align alt axis background bgcolor border bordercolor bottommargin cellpadding cellspacing class clear color cols
  colspan compact coords datetime dir face headers height hidden href hreflang hspace id lang leftmargin marginheight
  marginwidth media name noshade nowrap open poster reversed rightmargin role rowspan rules scope shape size sizes span
  src srcset start style summary text title topmargin type usemap valign value vspace width
`);
const tags = new Set(TAGS);
const attributes = new Set(ATTRIBUTES);
/** Kinds of links that go somewhere. */
const LINKS = new Set(['http:', 'https:', 'mailto:', 'tel:', 'webcal:', 'webcals:']);

const TRACKER_HOSTS = [
  'list-manage.com/track', 'mailchimp.com/track', 'sendgrid.net/wf/open', 'mandrillapp.com/track', 'open.convertkit',
  'track.hubspot', 'hubspotlinks', 't.co/i/', 'pixel.', 'mailtrack.io', 'mixmax.com/api/track', 'yesware.com/t',
  'streak.com/pixel', 'bananatag', 'getnotify.com', 'superhuman.com', 'mailstat.us', 'email.mg.', '/open.aspx',
  'tracking.', 'trk.', '/wf/open', 'beacon', 'emltrk', 'facebook.com/tr', 'google-analytics.com/collect',
];

function isTracker(img: Element): boolean {
  const src = img.getAttribute('src') ?? '';
  const w = img.getAttribute('width');
  const h = img.getAttribute('height');
  const style = (img.getAttribute('style') ?? '').replace(/\s/g, '').toLowerCase();
  const tiny = (w === '1' || w === '0') && (h === '1' || h === '0');
  const hidden = style.includes('display:none') || style.includes('width:1px;height:1px') || style.includes('visibility:hidden');
  const known = TRACKER_HOSTS.some((host) => src.toLowerCase().includes(host));
  return tiny || (hidden && /^https?:/i.test(src)) || (known && (tiny || !w));
}

/**
 * An address in a message as the browser reads it. Null for one that leads nowhere: a message has
 * no place of its own that "page.html" could be next to, and in a browser that would be the app's,
 * where an address does things in the person's name. Nothing of a stranger's points there.
 */
function address(text: string): URL | null {
  try {
    const url = new URL(text, 'https://nowhere.invalid/');
    const ours = location.protocol.startsWith('http') && url.hostname === location.hostname;
    return ours || url.hostname === 'nowhere.invalid' ? null : url;
  } catch {
    return null;
  }
}

/** Where a link goes, as the browser would follow it; null when it goes nowhere it may. */
export function linkAddress(href: string): string | null {
  const url = address(href);
  return url && LINKS.has(url.protocol) ? url.href : null;
}

/** The address of something on the web, or null. */
function onTheWeb(text: string): string | null {
  const url = address(text);
  return url && (url.protocol === 'https:' || url.protocol === 'http:') ? url.href : null;
}

/** DOMPurify's part: from text to a tree of what mail may consist of. */
function purify(raw: string): HTMLElement {
  return DOMPurify.sanitize(quiet(raw), {
    WHOLE_DOCUMENT: true,
    RETURN_DOM: true,
    ALLOWED_TAGS: [...TAGS, '#text'],
    ALLOWED_ATTR: ATTRIBUTES,
    // For every attribute: a scheme of these, or no scheme. `settle` looks at the addresses.
    ALLOWED_URI_REGEXP: /^(?:(?:https?|mailto|tel|cid|webcals?):|[^a-z]|[a-z+.-]+(?:[^a-z+.\-:]|$))/i,
  }) as HTMLElement;
}

/**
 * Goes over the message once more, without trusting that anything was cleaned: takes out every
 * element and attribute that is not on the lists, and settles where links go and what is loaded.
 */
function settle(root: Element, opts: PrepareOptions): { blocked: number; trackers: number } {
  let blocked = 0;
  let trackers = 0;

  /** Where to load a picture from: the message itself, or the web when that is allowed. */
  const picture = (value: string | null): string | null => {
    const text = value?.trim() ?? '';
    if (/^cid:/i.test(text)) return opts.inlineUrl(text.slice(4));
    if (/^data:image\//i.test(text)) return text;
    const url = onTheWeb(text);
    if (url && !opts.allowRemote) blocked++;
    return opts.allowRemote ? url : null;
  };
  /** A list of pictures for different screens: all of them or none. */
  const choices = (value: string): string | null => {
    const list: string[] = [];
    for (const [, from, size] of value.matchAll(/\s*(\S*[^\s,])((?:\s+[\d.]+[wx])?)\s*(?:,|$)/g)) {
      const url = opts.allowRemote ? onTheWeb(from) : null;
      if (!url) return null;
      list.push(url + size);
    }
    return list.join(', ') || null;
  };
  const set = (el: Element, name: string, value: string | null) => (value ? el.setAttribute(name, value) : el.removeAttribute(name));
  const may = mayLoad(opts.allowRemote);

  const all: Element[] = [root, ...root.querySelectorAll('*')];
  for (const el of all) {
    const tag = el.localName;
    // A form can call its fields "remove" or "attributes": its own properties are not to be trusted.
    if (el.namespaceURI !== 'http://www.w3.org/1999/xhtml' || !tags.has(tag)) {
      Element.prototype.remove.call(el);
      continue;
    }
    for (const { name } of [...el.attributes]) {
      if (!attributes.has(name) && !/^(?:data|aria)-[\w.-]+$/.test(name)) el.removeAttribute(name);
    }
    // Sound and film are not played. In their place comes what the message has for mail apps that
    // can't, or the picture that stands for the film.
    if (tag === 'video' || tag === 'audio') {
      const poster = el.querySelector('img') ? null : el.getAttribute('poster');
      if (!poster) {
        el.replaceWith(...el.childNodes);
        continue;
      }
      const still = el.ownerDocument.createElement('img');
      for (const name of ['width', 'height', 'style', 'class']) if (el.hasAttribute(name)) still.setAttribute(name, el.getAttribute(name)!);
      still.setAttribute('src', poster);
      el.replaceWith(still);
      all.push(still);
      continue;
    }
    el.removeAttribute('poster');
    // Named pictures would stand in for the document's own properties.
    if (el.hasAttribute('name') && tag !== 'a' && tag !== 'map') el.removeAttribute('name');

    if (tag === 'a' || tag === 'area') {
      const href = el.getAttribute('href')?.trim();
      if (href && !href.startsWith('#')) {
        set(el, 'href', linkAddress(href));
        el.setAttribute('target', '_blank');
      }
      el.setAttribute('rel', 'noopener noreferrer');
    } else {
      el.removeAttribute('href');
    }
    if (tag === 'img') {
      if (isTracker(el)) {
        trackers++;
        el.remove();
        continue;
      }
      const before = blocked;
      const src = picture(el.getAttribute('src'));
      set(el, 'src', src);
      if (blocked > before) el.classList.add('env-blocked');
      // Pictures of the message wait until they are near. Those of others don't: their server
      // would see how far the message is read.
      if (!src || !/^https?:/i.test(src)) el.setAttribute('loading', 'lazy');
    } else if (tag === 'style') {
      if (!opts.allowRemote && hasRemotePictures(el.textContent ?? '')) blocked++;
    }
    if (tag !== 'img') el.removeAttribute('src');
    if (el.hasAttribute('background')) set(el, 'background', picture(el.getAttribute('background')));
    if (el.hasAttribute('srcset')) set(el, 'srcset', choices(el.getAttribute('srcset')!));
    // A picture chosen by how tall its page is would tell how much is written there.
    if (tag === 'source' && grows(el.getAttribute('media') ?? '')) el.remove();
    if (/auto|height|orientation|aspect/i.test(el.getAttribute('sizes') ?? '')) el.removeAttribute('sizes');
    const style = el.getAttribute('style');
    if (style && (/[(\\]/.test(style) || measuresHeight(style))) {
      if (!opts.allowRemote && hasRemotePictures(style)) blocked++;
      tameStyle((el as HTMLElement).style, may, opts.allowRemote);
    }
  }
  return { blocked, trackers };
}

const mayLoad =
  (allowRemote: boolean): MayLoad =>
  (from) =>
    /^data:image\//i.test(from) || (allowRemote && !!onTheWeb(from));

/** What `<body>` says about the text in it, and not about its own place on the page. */
const OF_TEXT = /^(?:background|color$|font|letter-spacing|line-height|margin|max-width$|padding|text|word|--)/;

/** The margins of a page, as `<body>` had them before there were styles. */
const EDGES = [
  ['top', 'marginheight', 'topmargin'],
  ['bottom', 'marginheight', 'bottommargin'],
  ['left', 'marginwidth', 'leftmargin'],
  ['right', 'marginwidth', 'rightmargin'],
];

/**
 * What a message says about its whole page, for the page of ours it is shown in: without it, a dark
 * message would be white on white. Taken from `<body>` when that is settled like everything else.
 */
function wholePage(html: HTMLElement, body: HTMLElement, opts: PrepareOptions, designed: boolean): (doc: Document, content: DocumentFragment) => void {
  const { style, id, className } = body;
  const [dir, lang] = ['dir', 'lang'].map((name) => body.getAttribute(name) ?? html.getAttribute(name));
  const direction = style.getPropertyValue('direction') || dir;
  for (const name of [...style]) if (!OF_TEXT.test(name)) style.removeProperty(name);
  // Given up when something on the page is wider (`env-fit`), whatever weight it was given.
  const width = style.getPropertyValue('max-width');
  if (width) style.setProperty('max-width', width);
  // Some give it to `<html>`: what is around the text, and what the text has from it.
  if (html !== body) for (const name of [...html.style]) if (/^(?:background|color$|font)/.test(name) && !style.getPropertyValue(name)) style.setProperty(name, html.style.getPropertyValue(name));
  // Its attributes count for less than any style, also one in a sheet.
  const hints = html.ownerDocument.createElement('div').style;
  const colour = (name: string, value: string | null) => {
    if (!value) return;
    hints.setProperty(name, value);
    if (!hints.getPropertyValue(name)) hints.setProperty(name, `#${value}`);
  };
  colour('background-color', body.getAttribute('bgcolor'));
  colour('color', body.getAttribute('text'));
  const picture = body.getAttribute('background')?.replace(/["\\\s]/g, (c) => `\\${c.charCodeAt(0).toString(16)} `);
  if (picture) hints.setProperty('background-image', `url("${picture}")`);
  for (const [side, ...names] of EDGES) {
    const wide = parseInt(names.map((name) => body.getAttribute(name)).find(Boolean) ?? '', 10);
    if (wide >= 0) hints.setProperty(`margin-${side}`, `${wide}px`);
  }
  tameStyle(hints, mayLoad(opts.allowRemote), opts.allowRemote);
  // Dark words on a page that isn't given: ours is dark too in the dark theme.
  if (opts.dark && !designed) for (const from of [style, hints]) from.removeProperty('color');
  // As tall as what is in it, whatever a sheet says: its frame goes by that (MailFrame).
  const tall = 'height: auto !important; min-height: 0 !important;';
  const look = `${style.cssText} ${tall}`;

  return (doc, content) => {
    // Not for the page itself: what is too wide for it would stick out on the left, out of reach.
    if (direction && direction.toLowerCase() !== 'ltr') {
      const text = doc.createElement('div');
      text.className = 'env-page';
      text.dir = direction;
      text.append(content);
      content.append(text);
    }
    if (opts.paper) return;
    const page = doc.body;
    if (id) page.id = id;
    page.classList.add(...className.split(/\s+/).filter(Boolean));
    if (lang) page.lang = lang;
    page.style.cssText = look;
    doc.documentElement.style.cssText = tall;
    if (!hints.length) return;
    // What the page looks like with the message's sheets and without them.
    const sheets = [...(doc.adoptedStyleSheets ?? [])];
    const now = doc.defaultView!.getComputedStyle(page);
    const names = [...hints].filter((name) => !page.style.getPropertyValue(name));
    const said = names.map((name) => now.getPropertyValue(name));
    if (sheets.length) doc.adoptedStyleSheets = [];
    const free = names.filter((name, i) => now.getPropertyValue(name) === said[i]);
    if (sheets.length) doc.adoptedStyleSheets = sheets;
    for (const name of free) page.style.setProperty(name, hints.getPropertyValue(name));
  };
}

export function prepareHtml(raw: string, opts: PrepareOptions): PreparedEmail {
  const build = () => {
    const html = purify(raw);
    const found = settle(html, opts);
    const designed = isDesigned(html);
    // Apart from the rest: the page is given what is left of them (mailcss.ts).
    const styles = [...html.querySelectorAll('style')];
    for (const style of styles) style.remove();
    const body = html.querySelector('body') ?? html;
    const page = wholePage(html, body, opts, designed);
    const edge = designed && isWritten(body) ? EDGE : 0;
    if (opts.collapseQuotes) collapseQuotes(body);
    const content = html.ownerDocument.createDocumentFragment();
    content.append(...body.childNodes);
    return { ...found, designed, edge, styles, page, content };
  };

  const first = build();
  const { designed, edge } = first;
  // Let go of once it is shown: a frame that is moved about loads again, and then it is made again.
  let next: typeof first | null = first;
  return {
    shell: shell(designed, edge, opts),
    fill(doc) {
      // Its policy holds, or nothing of the message goes in.
      if (!doc.querySelector('meta[http-equiv="Content-Security-Policy"]')) throw new Error('The page for a message came without its policy');
      const { styles, page, content } = next ?? build();
      next = null;
      addSheets(doc, styles, mayLoad(opts.allowRemote), opts.allowRemote);
      const shown = doc.importNode(content, true);
      page(doc, shown);
      doc.body.append(shown);
    },
    key: `${raw.length}.${+opts.allowRemote}${+designed}${+opts.dark}`,
    blockedRemote: first.blocked,
    trackers: first.trackers,
    designed,
  };
}

/** What a message says, cleaned, as elements that are in no page yet. */
export interface Written {
  body: HTMLElement;
  /** It is laid out like a page of its own: then it is shown in one (`prepareHtml`). */
  designed: boolean;
  blockedRemote: number;
  trackers: number;
}

/**
 * For writing a message anew out of elements of the app (look/mail/plain.ts). What comes back is cleaned like any other
 * message, but it isn't meant to be put into a page of the app: only its words are taken from it.
 */
export function written(raw: string, opts: PrepareOptions): Written {
  const html = purify(raw);
  const found = settle(html, opts);
  const designed = isLaidOut(html);
  for (const style of html.querySelectorAll('style')) style.remove();
  const body = html.querySelector('body') ?? html;
  if (opts.collapseQuotes) collapseQuotes(body);
  return { body, designed, blockedRemote: found.blocked, trackers: found.trackers };
}

/** Whether a message has a layout, and not only marked words or the white of the page it was copied from. */
function isLaidOut(root: HTMLElement): boolean {
  if (root.querySelector('table table, [background]')) return true;
  if (/background(-color|-image)?\s*:/i.test([...root.querySelectorAll('style')].map((s) => s.textContent ?? '').join(' '))) return true;
  const plain = (colour: string) => !colour || /^(?:transparent|inherit|initial|unset|none|white|#fff(?:fff)?|rgba?\(\s*(?:2[45]\d[\s,]+){3}.*|.*,\s*0\s*\))$/i.test(colour.trim());
  for (const el of root.querySelectorAll('[bgcolor]')) if (!plain(el.getAttribute('bgcolor') ?? '')) return true;
  for (const el of [root, ...root.querySelectorAll<HTMLElement>('[style]')]) {
    if (/^(?:span|font|b|strong|i|em|u|a|mark|code|s|small)$/.test(el.localName)) continue;
    if (el.style.backgroundImage && el.style.backgroundImage !== 'none') return true;
    if (!plain(el.style.backgroundColor)) return true;
  }
  return false;
}

/**
 * What the message's page may do, whatever has got into it: draw, with styles written into it, its
 * own pictures and, once allowed, those on the web. No scripts, forms, frames, fonts or sheets
 * from elsewhere, and nothing of the app but the pictures that belong to messages.
 */
function policy(allowRemote: boolean): string {
  // The app's pictures: `att:` on the desktop, a path of the server in a browser.
  const own = __TARGET__ === 'web' ? `${location.origin}/api/inline/` : 'att: http://att.localhost';
  return [
    "default-src 'none'",
    "script-src 'none'",
    `img-src data: ${own}${allowRemote ? ' https: http:' : ''}`,
    "style-src 'unsafe-inline'",
    'font-src data:',
    "form-action 'none'",
    "base-uri 'none'",
    // Phones load nothing that isn't encrypted. Most servers have it encrypted, too.
    ...(__TARGET__ === 'phone' ? ['upgrade-insecure-requests'] : []),
  ].join('; ');
}

let shells = 0;

/** The page a message is put into. Numbered: each message gets one of its own, also after one that looks the same. */
function shell(designed: boolean, edge: number, opts: PrepareOptions): string {
  return ownPage(
    `<!DOCTYPE html><html data-page="${++shells}"><head><meta charset="utf-8">` +
      `<meta http-equiv="Content-Security-Policy" content="${policy(opts.allowRemote)}">` +
      `<meta name="referrer" content="no-referrer"><meta http-equiv="x-dns-prefetch-control" content="off">` +
      `<style>${baseCss(opts.dark, designed, edge, opts.darkenDesigned)}</style></head><body class="${designed ? 'designed' : 'plain'}"></body></html>`,
  );
}

/** The margin of a page that is only written on, unless the message says another. */
const EDGE = 12;
/**
 * Whether a page of a message's own is only written on: the words would stand at its very edge. What is laid out begins with a
 * table, or with a box on a ground of its own, and goes from edge to edge.
 */
function isWritten(body: HTMLElement): boolean {
  let at: HTMLElement = body;
  for (;;) {
    if ([...at.childNodes].some((n) => n.nodeType === 3 && n.textContent?.trim())) return true;
    const [first, second] = at.children as HTMLCollectionOf<HTMLElement>;
    if (!first || /^(?:table|center)$/.test(first.localName) || first.hasAttribute('bgcolor') || first.style.background || first.style.backgroundColor) return false;
    if (second || !/^(?:div|section|article|main)$/.test(first.localName)) return true;
    at = first;
  }
}

function isDesigned(root: HTMLElement): boolean {
  if (root.querySelector('[bgcolor], [background]')) return true;
  const styles = [...root.querySelectorAll('style')].map((s) => s.textContent ?? '').join(' ');
  if (/background(-color)?\s*:/i.test(styles)) return true;
  let count = 0;
  for (const el of [root, ...root.querySelectorAll('[style]')]) {
    const s = el.getAttribute('style') ?? '';
    if (/background(-color)?\s*:\s*(?!transparent|none|inherit|initial)/i.test(s)) count++;
    if (count >= 1) return true;
  }
  return false;
}

/** Hides quoted history behind a toggle (Gmail, Apple Mail, Outlook, Thunderbird styles). */
function collapseQuotes(body: HTMLElement) {
  const selectors = [
    '.gmail_quote',
    'blockquote[type="cite"]',
    '.envelope-quote',
    '#divRplyFwdMsg',
    '#appendonsend',
    '.moz-cite-prefix',
    'div[class*="yahoo_quoted"]',
    '.protonmail_quote',
  ];
  let target: Element | null = null;
  for (const sel of selectors) {
    const found = body.querySelector(sel);
    if (found) {
      target = found;
      break;
    }
  }
  if (!target) {
    // A trailing top-level blockquote is almost always quoted history.
    const last = [...body.children].reverse().find((c) => c.textContent?.trim());
    if (last?.tagName === 'BLOCKQUOTE') target = last;
  }
  if (!target || !target.parentElement) return;
  // Include the "On … wrote:" line right before the quote, if that block is only that line.
  const prev = target.previousElementSibling;
  const wrapper = body.ownerDocument.createElement('div');
  wrapper.className = 'env-quote';
  wrapper.hidden = true;
  if (target.id === 'divRplyFwdMsg' || target.id === 'appendonsend') {
    // Outlook: everything after the marker is history.
    let node: ChildNode | null = target;
    const parent = target.parentElement;
    const nodes: ChildNode[] = [];
    while (node) {
      nodes.push(node);
      node = node.nextSibling;
    }
    parent.insertBefore(wrapper, target);
    nodes.forEach((n) => wrapper.appendChild(n));
  } else {
    target.parentElement.insertBefore(wrapper, target);
    if (prev && attributionOnly(blockLines(prev.innerHTML))) wrapper.appendChild(prev);
    wrapper.appendChild(target);
  }
  const toggle = body.ownerDocument.createElement('button');
  toggle.className = 'env-quote-toggle';
  toggle.type = 'button';
  toggle.title = t('mailFrame.showQuotedText');
  toggle.textContent = '•••';
  wrapper.parentElement?.insertBefore(toggle, wrapper);
}

function baseCss(dark: boolean, designed: boolean, edge: number, darken: boolean): string {
  const textColor = dark ? '#e6e6eb' : '#1d1e24';
  const linkColor = dark ? '#a99cff' : '#5b48e8';
  const quoteBorder = dark ? '#3a3b44' : '#d6d8de';
  const adaptPlain = !designed;
  // The document's color scheme must match the iframe element's, otherwise
  // engines paint an opaque canvas behind the message.
  const scheme = designed || !dark ? 'light' : 'dark';
  return `
:root{color-scheme:${scheme};}
html,body{margin:0;padding:0;}
body{margin:${edge}px;}
body{font:14px/1.6 'Inter Variable',Inter,-apple-system,'Segoe UI',Roboto,'Noto Sans',sans-serif;word-wrap:break-word;overflow-wrap:anywhere;
  ${adaptPlain ? `color:${textColor};background:transparent;` : 'color:#1d1e24;background:#ffffff;'}
  -webkit-font-smoothing:antialiased;}
body.plain{padding:2px 0;}
body.designed{border-radius:10px;}
:root.env-fit body{max-width:none!important;}
${designed && dark && darken ? 'html{filter:invert(.9) hue-rotate(180deg);} img,video,picture,[style*="background-image"]:not(body){filter:invert(1) hue-rotate(180deg);}' : ''}
a{color:${adaptPlain ? linkColor : '#3b5bdb'};}
img{max-width:100%;height:auto;}
table{max-width:100%;}
pre,code{white-space:pre-wrap;font-family:'JetBrains Mono',ui-monospace,monospace;font-size:12.5px;}
blockquote{margin:6px 0 6px 2px;padding-left:12px;border-left:2px solid ${quoteBorder};color:${adaptPlain ? (dark ? '#a0a3ae' : '#5d6170') : 'inherit'};}
.env-plain{white-space:pre-wrap;font:inherit;margin:0;}
.env-plain+.env-plain{margin-top:1.6em;}
.env-plain+.env-attribution{margin-top:.8em;}
.env-blocked{display:inline-block;min-width:24px;min-height:24px;background:${dark ? '#24252c' : '#eef0f3'};border-radius:6px;}
.env-quote-toggle{all:unset;cursor:pointer;display:inline-block;margin:8px 0 2px;padding:0 9px;height:18px;line-height:16px;border-radius:9px;
  font-size:13px;letter-spacing:1px;color:${dark ? '#a0a3ae' : '#6b6f7c'};background:${dark ? '#2a2b33' : '#eceef2'};}
.env-quote-toggle:hover{background:${dark ? '#34353e' : '#e1e4ea'};}
.env-quote[hidden]{display:none;}
`;
}

const URL_RE = /\b((?:https?:\/\/|www\.)[^\s<>"')\]]+[^\s<>"').,;:!?\]])/gi;
const EMAIL_RE = /\b([A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,})\b/gi;

function escapeHtml(s: string): string {
  return s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

/** Words that introduce quoted mail ("On Monday, Alex wrote:"), in the interface languages and a few more. */
const QUOTE_INTRO = /(wrote|schrieb|écrit|escribió|scritto|napisał|escreveu|yazdı|skrev|schreef|kirjoitti|написал|書きました|写道|寫道)/i;

/** Whether a line introduces quoted mail: short, naming who wrote, ending in a colon. */
export function isAttribution(line: string): boolean {
  const s = line.trim();
  return s.length > 0 && s.length < 300 && /[:：]$/.test(s) && QUOTE_INTRO.test(s);
}

/**
 * Whether lines of text are only the line that introduces quoted mail, possibly wrapped as
 * Gmail does ("On …, Alex <alex@example.com>", then "wrote:" alone). A reply that ends with
 * that line is more than that, and stays in view.
 */
export function attributionOnly(lines: string[]): boolean {
  if (lines.length === 1) return isAttribution(lines[0]);
  if (lines.length !== 2) return false;
  const [first, last] = lines.map((l) => l.trim());
  // Wrapped: the last line is only the verb, the first names a date or an address and ends no sentence.
  return isAttribution(last) && last.length < 24 && !/[,\d<@]/.test(last) && /[\d@<]/.test(first) && !/[.!?…]$/.test(first);
}

/** The lines of text of a block of HTML. */
export function blockLines(html: string): string[] {
  return html
    .replace(/<br\s*\/?>|<\/(?:p|div|li|h[1-6])>/gi, '\n')
    .replace(/<[^>]+>/g, '')
    .split('\n')
    .map((l) => l.trim())
    .filter(Boolean);
}

/**
 * Plain text → HTML with links: a block per paragraph (blank lines between), quoted lines as
 * blockquotes, and the line introducing a quote as a block of its own, so that folding the
 * quote away takes that line along and nothing else.
 */
export function textToHtml(text: string): string {
  const lines = text.replace(/\r\n?/g, '\n').split('\n');
  const out: string[] = [];
  let quote: string[] = [];
  let para: string[] = [];
  const flushQuote = () => {
    if (quote.length) {
      out.push(`<blockquote type="cite">${textToHtml(quote.join('\n'))}</blockquote>`);
      quote = [];
    }
  };
  const flushPara = (beforeQuote: boolean) => {
    while (para.length && !para[0].trim()) para.shift();
    while (para.length && !para[para.length - 1].trim()) para.pop();
    let intro: string[] = [];
    if (beforeQuote && para.length) {
      // "wrote:" wrapped onto a line of its own takes the line before along.
      const n = para.length > 1 && para[para.length - 2].trim() && attributionOnly(para.slice(-2)) ? 2 : 1;
      if (attributionOnly(para.slice(-n))) intro = para.splice(para.length - n, n);
    }
    let block: string[] = [];
    const emit = (lines: string[], extra = '') => {
      if (lines.length) out.push(`<div class="env-plain${extra}">${lines.map(linkify).join('\n')}</div>`);
    };
    for (const line of para) {
      if (line.trim()) block.push(line);
      else {
        emit(block);
        block = [];
      }
    }
    emit(block);
    emit(intro, ' env-attribution');
    para = [];
  };
  for (const line of lines) {
    const m = /^\s*>\s?(.*)$/.exec(line);
    if (m) {
      flushPara(true);
      quote.push(m[1]);
    } else {
      flushQuote();
      para.push(line);
    }
  }
  flushPara(false);
  flushQuote();
  return out.join('');
}

function linkify(line: string): string {
  const escaped = escapeHtml(line);
  return escaped
    .replace(URL_RE, (url) => {
      const href = url.startsWith('www.') ? `https://${url}` : url;
      return `<a href="${href}">${url}</a>`;
    })
    .replace(EMAIL_RE, (e) => (escaped.includes(`href="mailto:${e}`) ? e : `<a href="mailto:${e}">${e}</a>`));
}

/** Plain-text excerpt of HTML (for AI context and previews). */
export function htmlToText(html: string): string {
  const doc = new DOMParser().parseFromString(html, 'text/html');
  doc.querySelectorAll('style,script,head').forEach((n) => n.remove());
  // What isn't on the page has no lines of its own: they end where one would see them end.
  doc.querySelectorAll('br').forEach((n) => n.replaceWith('\n'));
  doc.querySelectorAll('p,div,li,tr,h1,h2,h3,h4,h5,h6,blockquote,pre,table').forEach((n) => n.append('\n'));
  return (doc.body?.textContent || '').replace(/[ \t\u00a0]+\n/g, '\n').replace(/\n{3,}/g, '\n\n').trim();
}
