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
  doc.body?.replaceChildren();
  doc.documentElement.replaceChildren();
}
