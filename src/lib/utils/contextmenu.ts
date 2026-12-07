// Right-clicks the interface has no menu of its own for. The web view's menu (Back, Forward,
// Stop, Reload: a browser's) has no place in a mail app, and Reload would start the interface
// over; it shows only where it helps: in fields being typed in (spelling suggestions, cut, copy
// and paste) and on selected text (copy).

/** The kinds of `<input>` text is typed in. */
const textInputs = new Set(['text', 'search', 'email', 'url', 'tel', 'password', 'number', '']);

/** Whether a right-click should get the web view's own menu. Also for the frames mail is shown in. */
export function nativeMenu(e: MouseEvent): boolean {
  // Elements of a mail frame come from another realm: `instanceof Element` is false for them.
  const target = e.target as Element | null;
  if (typeof target?.closest !== 'function') return false;
  const field = target.closest('input, textarea, [contenteditable]');
  if (field) {
    if (field.tagName === 'INPUT') return textInputs.has((field as HTMLInputElement).type);
    return field.tagName === 'TEXTAREA' || field.getAttribute('contenteditable') !== 'false';
  }
  const selection = target.ownerDocument?.getSelection();
  return !!selection && !selection.isCollapsed && selection.toString().trim() !== '';
}

/** Keeps the web view's menu to where it helps, in a window or a mail frame. */
export function limitNativeMenu(target: Window | Document) {
  target.addEventListener('contextmenu', (e) => {
    if (!e.defaultPrevented && !nativeMenu(e as MouseEvent)) e.preventDefault();
  });
}
