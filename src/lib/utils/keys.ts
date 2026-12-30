// What keys are called, and which one makes a command of another: Ctrl, and on a Mac ⌘.
import { t, type MessageKey } from '../i18n';

export const mac = typeof navigator !== 'undefined' && /^mac|iphone|ipad/i.test(navigator.platform);
/** Whether the key is held that makes a command of what is pressed. */
export const ctrl = (e: { ctrlKey: boolean; metaKey: boolean }) => (mac ? e.metaKey : e.ctrlKey);

const WORDS: Record<string, MessageKey> = { Ctrl: 'keys.ctrl', Shift: 'keys.shift', Enter: 'keys.enter', Esc: 'keys.esc', Delete: 'keys.delete', Space: 'tasks.keySpace', PageUp: 'keys.pageUp', PageDown: 'keys.pageDown', Home: 'keys.home', End: 'keys.end' };
/** A Mac has signs for them, in all of its menus. It has no keys for the top and the bottom: ⌘ and an arrow go there. */
const SIGNS: Record<string, string> = { Ctrl: '⌘', Shift: '⇧', Alt: '⌥', Enter: '↵', Delete: '⌫', PageUp: '⇞', PageDown: '⇟', Home: '⌘↑', End: '⌘↓' };
/** What stands on a key, by its name here. */
export const key = (name: string) => (mac && SIGNS[name]) || (WORDS[name] ? t(WORDS[name]) : name);
/** Keys one presses at once, in a line: `Ctrl A`, or ⌘A. */
export const chord = (keys: string, by = ' ') => keys.split(' ').map(key).join(mac ? '' : by);
