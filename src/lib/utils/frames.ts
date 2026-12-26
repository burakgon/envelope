/**
 * Lets go of the document of a frame that is no longer shown. The web view keeps a document that
 * script has touched until a full garbage collection, which can be a long way off, and with it
 * every picture of the document as still in use: each newsletter read kept its pictures in memory.
 * With their sources gone the pictures count as unused and are dropped a minute later, and the
 * rest of the document goes at once.
 */
export function releaseDocument(doc: Document | null | undefined) {
  if (!doc?.documentElement) return;
  for (const source of Array.from(doc.querySelectorAll('source'))) source.removeAttribute('srcset');
  for (const img of Array.from(doc.images)) {
    img.removeAttribute('srcset');
    img.removeAttribute('src');
  }
  if (doc.adoptedStyleSheets?.length) doc.adoptedStyleSheets = [];
  doc.body?.replaceChildren();
  doc.documentElement.replaceChildren();
}

let sandbox: string | undefined;

/**
 * What the frame of a message is allowed. No scripts: then the browser runs none in it, whatever
 * has got past everything else. But WebKit (Safari, every browser on an iPhone, WebKitGTK) then
 * leaves out our own listeners on the frame's document too, and links, shortcuts and folded quotes
 * need those (https://bugs.webkit.org/show_bug.cgi?id=218086, still so in WebKit 27.2). So the
 * browser is asked, once, whether it does.
 */
export function mailSandbox(): string {
  return (sandbox ??= `allow-same-origin allow-popups allow-popups-to-escape-sandbox${listens() ? '' : ' allow-scripts'}`);
}

/** Whether our listeners run in a frame without scripts. */
function listens(): boolean {
  const frame = document.createElement('iframe');
  frame.setAttribute('sandbox', 'allow-same-origin');
  frame.hidden = true;
  document.documentElement.append(frame);
  let heard = false;
  const doc = frame.contentDocument;
  doc?.addEventListener('ping', () => (heard = true));
  doc?.dispatchEvent(new Event('ping'));
  frame.remove();
  return heard;
}
