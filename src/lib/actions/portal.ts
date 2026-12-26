/**
 * Puts an element at the end of the page while it is there (`use:portal`), where no screen that slides
 * or is a container of its own clips it or moves it along. The element is the only one of its block.
 */
export function portal(node: HTMLElement) {
  document.body.append(node);
  return { destroy: () => node.remove() };
}
