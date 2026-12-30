import { api } from '../api';
import type { Address, MessageView } from '../api';
import { intlLocale, t } from '../i18n';
import { releaseDocument } from './frames';
import { prepareHtml, textToHtml } from './html';

const people = (list: Address[]) => list.map((a) => (a.name ? `${a.name} <${a.email}>` : a.email)).join(', ');
const wait = (ms: number) => new Promise((done) => setTimeout(done, ms));

const HEAD_CSS = `
  .head { font: 13px/1.45 Inter, system-ui, sans-serif; color: #111; border-bottom: 1px solid #ccc; padding-bottom: 10px; margin-bottom: 16px; }
  h1 { font-size: 19px; margin: 0 0 8px; }
  th { text-align: left; color: #666; font-weight: 500; padding-right: 12px; vertical-align: top; }
`;

/** Prints one message (headers and body) through the system print dialog. */
export function printMessage(message: MessageView, allowRemote: boolean) {
  const body = message.body;
  const raw = body?.html?.trim() ? body.html : textToHtml(body?.text ?? message.snippet ?? '');
  const prepared = prepareHtml(raw, {
    allowRemote,
    inlineUrl: (cid) => api.inlineUrl(message.id, cid),
    dark: false,
    darkenDesigned: false,
    collapseQuotes: false,
    paper: true,
  });

  const frame = document.createElement('iframe');
  frame.style.cssText = 'position:fixed;right:0;bottom:0;width:0;height:0;border:0;visibility:hidden';
  // Nothing listens to this page, so no browser needs scripts allowed in it (frames.ts).
  frame.setAttribute('sandbox', 'allow-same-origin allow-modals');
  frame.referrerPolicy = 'no-referrer';
  frame.srcdoc = prepared.shell;
  frame.onload = async () => {
    const doc = frame.contentDocument;
    if (doc?.URL !== 'about:srcdoc') return;
    prepared.fill(doc);
    doc.body.prepend(heading(doc, message));
    const page = doc.createElement('style');
    page.textContent = '@page { margin: 16mm; }';
    doc.head.append(page);
    // Pictures are there before the page is drawn for the printer, but it doesn't wait for ever.
    for (const img of doc.images) img.loading = 'eager';
    for (const end = Date.now() + 5000; Date.now() < end && [...doc.images].some((img) => !img.complete); ) await wait(50);
    await wait(100);
    frame.contentWindow?.focus();
    frame.contentWindow?.print();
    // Else keys would go to the paper for as long as it is still there.
    window.focus();
    await wait(1000);
    releaseDocument(doc);
    frame.remove();
  };
  document.body.appendChild(frame);
}

/** Who wrote to whom and when, above the message, where the message's own styles don't reach it. */
function heading(doc: Document, message: MessageView): HTMLElement {
  const date = new Date(message.date).toLocaleString(intlLocale(), { dateStyle: 'full', timeStyle: 'short' });
  const element = (tag: string, ...content: (Node | string)[]) => {
    const el = doc.createElement(tag);
    el.append(...content);
    return el;
  };
  const rows = [
    [t('message.headerFrom'), message.from ? people([message.from]) : ''],
    [t('message.headerTo'), people(message.to)],
    [t('message.headerCc'), people(message.cc)],
    [t('message.headerDate'), date],
  ].filter(([, value]) => value);
  const head = element(
    'div',
    element('h1', message.subject || t('common.noSubject')),
    element('table', ...rows.map(([name, value]) => element('tr', element('th', name), element('td', value)))),
  );
  head.className = 'head';
  const host = element('div');
  host.style.cssText = 'all: initial !important; display: block !important;';
  host.attachShadow({ mode: 'closed' }).append(element('style', HEAD_CSS), head);
  return host;
}
