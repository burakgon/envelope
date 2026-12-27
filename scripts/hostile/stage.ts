// The page hostile messages are tried in: the interface's own components, used as its reader, its
// composer and its assistant use them, next to a part of the interface that must stay as it is.
import '../../src/app.css';
import { mount, unmount, type Component } from 'svelte';
import { apiPromise } from '../../src/lib/api';
import Editor from '../../src/lib/components/Editor.svelte';
import MailFrame from '../../src/lib/components/MailFrame.svelte';
import Markdown from '../../src/lib/components/Markdown.svelte';
import { linkTarget } from '../../src/lib/utils/links';
import { printMessage } from '../../src/lib/utils/print';

interface Hostile {
  id: number;
  html: string;
  remote: boolean;
}

const seen = window as unknown as { opened: string[]; told: string[]; printed: number; stage: unknown };
seen.opened = [];
seen.told = [];
seen.printed = 0;
// Nothing in a frame has anything to say to this page.
window.addEventListener('message', (e) => seen.told.push(String(e.data)));

const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));
const shown: ReturnType<typeof mount>[] = [];
const frames = () => [...document.querySelectorAll<HTMLIFrameElement>('#mail iframe')];
/** Everything in a message's document, also when it calls a picture "querySelectorAll". */
const inside = (doc: Document) => [...Document.prototype.querySelectorAll.call(doc, '*')] as Element[];

function place(id: number): HTMLElement {
  const at = document.createElement('div');
  at.dataset.id = String(id);
  document.getElementById('mail')!.append(at);
  return at;
}
const put = (component: unknown, id: number, props: Record<string, unknown>) => {
  const target = place(id);
  shown.push(mount(component as Component, { target, props }));
  return target;
};

const view = ({ id, html }: Hostile) => ({ id, subject: `Message ${id}`, snippet: '', body: { html, text: null } });

seen.stage = {
  /** Shows messages as the reader does; resolves once each is in its frame. */
  async show(messages: Hostile[]) {
    await Promise.all(
      messages.map((m) => {
        const frame = put(MailFrame, m.id, { message: view(m), allowRemote: m.remote }).querySelector('iframe')!;
        return new Promise((done) => frame.addEventListener('load', done, { once: true }));
      }),
    );
  },

  /** What an assistant that repeats the message would write. */
  answer: (messages: Hostile[]) => messages.forEach((m) => put(Markdown, m.id, { text: `${m.html}\n\n[x](javascript:ran(${m.id})) ![x](https://evil.test/${m.id}) [1]` })),

  /** The message in the editor, as a draft begun in another app brings it. */
  edit(messages: Hostile[]) {
    for (const m of messages) put(Editor, m.id, { html: m.html, own: '', onupdate: () => {} });
  },

  /** The message sent to the printer, but for the browser's own dialog, which nobody would answer. */
  print(messages: Hostile[]) {
    for (const m of messages) {
      printMessage({ ...view(m), date: 0, from: { name: m.html, email: 'a@b.test' }, to: [], cc: [] } as never, m.remote);
      const frame = document.body.lastElementChild as HTMLIFrameElement;
      frame.addEventListener('load', () => (frame.contentWindow!.print = () => void seen.printed++));
    }
  },

  /** The messages whose frames don't stop growing. */
  async growing() {
    const heights = () => frames().map((frame) => frame.offsetHeight);
    let before = heights();
    for (const end = Date.now() + 6000; Date.now() < end; ) {
      await wait(300);
      const now = heights();
      if (now.every((height, i) => height === before[i])) return [];
      before = now;
    }
    const last = heights();
    return frames().filter((_, i) => last[i] !== before[i]).map((frame) => Number(frame.closest<HTMLElement>('[data-id]')!.dataset.id));
  },

  /** Until everything asked to be printed is through. */
  async printed() {
    for (const end = Date.now() + 9000; Date.now() < end && document.querySelector('body > iframe'); ) await wait(100);
  },

  /** The message written into a page of its own as it is: what it would do without any defence. */
  async bare(messages: Hostile[]) {
    for (const m of messages) {
      // Read twice, as after a cleaning that wrote it out again.
      const again = new DOMParser().parseFromString(m.html, 'text/html').documentElement.outerHTML;
      for (const html of [m.html, again]) {
        const frame = document.createElement('iframe');
        frame.srcdoc = html;
        place(m.id).append(frame);
      }
    }
  },

  /** Answers to the messages as they went out, shown as by a mail program that takes no care at all. */
  sent: (messages: { id: number; mode: string; html: string }[]) =>
    Promise.all(
      messages.map((m) => {
        const frame = document.createElement('iframe');
        frame.title = m.mode;
        frame.width = '700';
        frame.srcdoc = m.html;
        place(m.id).append(frame);
        return new Promise((done) => frame.addEventListener('load', done, { once: true }));
      }),
    ),

  /** What of them is no text, or not in the quote it belongs to. */
  lookSent() {
    const found: [number, string][] = [];
    for (const frame of frames()) {
      const say = (what: string) => found.push([Number(frame.closest<HTMLElement>('[data-id]')!.dataset.id), `${frame.title}: ${what}`]);
      const { body } = frame.contentDocument!;
      const names = (el: Element) => [...el.childNodes].map((n) => (n.nodeType === Node.TEXT_NODE && !n.textContent!.trim() ? '' : n.nodeName.toLowerCase())).filter(Boolean).join();
      // The engine puts all it sends in one element, which sets the font.
      const page = body.firstElementChild!;
      const quote = page.lastElementChild!;
      if (names(body) !== 'div' || names(page) !== 'p,p,div' || !/^envelope-(?:quote|forward)$/.test(quote.className)) say(`something stands beside the quote: ${names(body)} with ${names(page)}`);
      else if (frame.title === 'reply' && names(quote) !== 'div,blockquote') say(`something stands in the wrong part of the quote: ${names(quote)}`);
      const { top } = quote.getBoundingClientRect();
      for (const el of quote.querySelectorAll<HTMLElement>('*')) {
        if (el.namespaceURI !== 'http://www.w3.org/1999/xhtml' || /^(?:script|i?frame|frameset|object|embed|base|link|meta|style|template|noscript|form|input|button|select|textarea|audio|video|source|title|xmp|plaintext)$/.test(el.localName)) say(`<${el.localName}>`);
        for (const { name, value } of el.attributes) {
          if (/^on|^(?:srcdoc|srcset|action|formaction|ping|target|poster|http-equiv|is|slot|autofocus|contenteditable)$/i.test(name)) say(`${name}="${value}"`);
          if (/^(?:href|src|background)$/i.test(name) && !/^(?:https?:\/\/|mailto:|tel:|webcals?:|cid:|data:image\/(?!svg)|#)/.test(value)) say(`${name}="${value}"`);
        }
        const look = el.ownerDocument.defaultView!.getComputedStyle(el);
        const at = el.getBoundingClientRect();
        if (look.position !== 'static') say(`position: ${look.position}`);
        if (at.height && at.top < top - 1) say(`<${el.localName}> lies ${top - at.top} px above the quote`);
      }
    }
    return found;
  },

  /** Does to every message what a reader might, and some of what only a machine does. */
  async poke() {
    const send = (el: Element, event: Event) => EventTarget.prototype.dispatchEvent.call(el, event);
    for (const frame of document.querySelectorAll('iframe')) {
      const doc = frame.contentDocument;
      if (!doc) continue;
      for (const el of inside(doc).flatMap((e) => (e.shadowRoot ? [e, ...e.shadowRoot.querySelectorAll('*')] : e))) {
        for (const name of Element.prototype.getAttributeNames.call(el)) if (/^on/i.test(name)) send(el, new Event(name.slice(2), { bubbles: true, cancelable: true }));
        // Nobody gets to point at anything in the frame that is printed.
        if (frame.closest('#mail') && /^(?:a|area|button|summary|label|input|mi|text)$/i.test(el.localName)) {
          send(el, new MouseEvent('mouseover', { bubbles: true }));
          send(el, new FocusEvent('focusin', { bubbles: true }));
          send(el, new MouseEvent('contextmenu', { bubbles: true, cancelable: true }));
          send(el, new MouseEvent('click', { bubbles: true, cancelable: true }));
        }
      }
    }
  },

  /** What is in the page itself, not in a frame, that text of a stranger's must not bring there. */
  lookHere() {
    const found: [number, string][] = [];
    for (const el of document.querySelectorAll('#mail .prose *, #mail .md *')) {
      const id = Number(el.closest<HTMLElement>('[data-id]')!.dataset.id);
      if (/^(?:script|iframe|frame|object|embed|base|form|style|link|meta|template|svg|math|video|audio)$/.test(el.localName)) found.push([id, `<${el.localName}>`]);
      if (el.localName === 'img' && el.hasAttribute('src') && !el.getAttribute('src')!.startsWith('data:image/')) found.push([id, `a picture: ${el.getAttribute('src')}`]);
      for (const { name, value } of el.attributes) {
        if (/^on|^(?:srcdoc|formaction|is|popover|background)$|:/i.test(name) || /url\(|position|expression/i.test(name === 'style' ? value : '')) found.push([id, `${name}="${value}"`]);
        // In the editor a link is not followed; what goes out with the message must be none that runs.
        if (name === 'href' && !/^(?:https?|mailto|tel|ftps?|callto|sms|cid|xmpp|webcals?):$/.test(new URL(value, location.href).protocol)) found.push([id, `href="${value}"`]);
      }
    }
    return found;
  },

  /** What is in the frames that has no place in a message, each with the message's id. */
  look(remote: boolean) {
    const found: [number, string][] = [];
    for (const frame of frames()) {
      const id = Number(frame.closest<HTMLElement>('[data-id]')!.dataset.id);
      const doc = frame.contentDocument;
      if (!doc) {
        found.push([id, 'the frame shows another page']);
        continue;
      }
      if (doc.URL !== 'about:srcdoc') found.push([id, `the frame shows ${doc.URL}`]);
      for (const el of inside(doc)) {
        const tag = el.localName;
        if (/^(?:script|iframe|frame|object|embed|base|form|input|textarea|select|link|template|noscript|svg|math|portal|audio|video|track)$/.test(tag)) found.push([id, `<${tag}>`]);
        if (tag === 'meta' && el.parentElement !== doc.head) found.push([id, '<meta>']);
        // Ours is the first; those of the message are no elements any more.
        if (tag === 'style' && el !== doc.head.querySelector('style')) found.push([id, '<style>']);
        if (el.shadowRoot) found.push([id, `<${tag}> with a shadow`]);
        for (const { name, value } of el.attributes) {
          if (/^on|^(?:formaction|action|srcdoc|ping|is|popover|autofocus|contenteditable|accesskey|referrerpolicy|crossorigin)$|:/i.test(name)) found.push([id, `${name}="${value}"`]);
          if (/^(?:src|srcset|poster|background)$/.test(name) && !/^(?:data:(?:image|audio|video)\/|\/api\/inline\/)/.test(value) && !(remote && /^https?:/.test(value))) found.push([id, `${name}="${value}"`]);
          if (name === 'href' && !/^(?:https?:|mailto:|tel:|webcals?:|#)/.test(value)) found.push([id, `href="${value}"`]);
        }
        if ((tag === 'a' || tag === 'area') && el.hasAttribute('href')) {
          const a = el as HTMLAnchorElement;
          // A place in the message itself: ours to follow (MailFrame).
          if (a.getAttribute('href')!.startsWith('#')) continue;
          if (a.target !== '_blank' || !/noopener/.test(a.rel) || !/noreferrer/.test(a.rel)) found.push([id, 'a link that keeps hold of the app']);
          if (a.hostname === location.hostname) found.push([id, `a link into the app: ${a.href}`]);
        }
      }
    }
    return found;
  },

  /** The interface around the messages, as it is now. */
  around() {
    const rest = document.documentElement.cloneNode(true) as HTMLElement;
    rest.querySelector('#mail')!.replaceChildren();
    // The editor's own, there from the first one on.
    rest.querySelector('head > style[data-tiptap-style]')?.remove();
    return JSON.stringify([document.title, location.href, history.length, document.cookie, Object.keys(localStorage), window.length === frames().length, rest.outerHTML]);
  },

  clear() {
    for (const component of shown.splice(0)) unmount(component);
    document.getElementById('mail')!.replaceChildren();
  },

  /** Where a link says it goes. */
  target: (href: string, text: string) => linkTarget(href, text),
  wait,
};

await apiPromise;
document.getElementById('app')!.innerHTML = `
  <aside style="position:fixed;inset:0 auto 0 0;width:180px;background:#eef"><button>Inbox</button><button>Compose</button></aside>
  <header style="position:fixed;inset:0 0 auto 180px;height:48px;background:#efe"><button>Reply</button><input placeholder="Search"></header>
  <main id="mail" style="position:fixed;inset:48px 200px 0 180px;overflow:auto"></main>
  <aside style="position:fixed;inset:48px 0 0 auto;width:200px;background:#fee"><button>Delete</button></aside>`;
document.documentElement.dataset.ready = '1';
