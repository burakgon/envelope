// Where the look touches the runes of the app: it watches them, and it borrows two components.
import { mount, unmount } from 'svelte';
import type { MessageView } from '../../lib/api/types';
import { link } from '../mail/link';
import MailFrame from '../mail/MailFrame.svelte';
import Markdown from '../mail/Markdown.svelte';

/** Runs now, and again whenever something it has looked at is another one. Gives back what ends that. */
export const watch = (f: () => void): (() => void) => $effect.root(() => {
    $effect(f);
  });

export interface Frame { remote: (on: boolean) => void; end: () => void }
/** How many of these are there. They are white, as a rule, and the glass above them is darker in the dark. */
let sheets = 0;
const count = (by: number) => document.documentElement.toggleAttribute('data-sheet', (sheets += by) > 0);
/** Mail that is laid out like a page is shown on a page of its own, which can do nothing but be looked at. */
export function frame(into: HTMLElement, message: MessageView, allow: boolean, on: { stats: (s: { blocked: number; trackers: number }) => void; image: (all: { src: string; filename: string }[], at: number) => void }): Frame {
  let remote = $state(allow);
  const it = mount(MailFrame, { target: into, props: { message, get allowRemote() { return remote; }, onstats: on.stats, onimage: on.image, onlink: link } });
  count(1);
  return { remote: (v) => (remote = v), end: () => (count(-1), void unmount(it)) };
}
/** What an assistant writes, as it comes: text with some structure, and nothing that could reach out of it. */
export function prose(into: HTMLElement, oncite: (n: number) => void) {
  let text = $state('');
  let streaming = $state(true);
  const it = mount(Markdown, { target: into, props: { get text() { return text; }, get streaming() { return streaming; }, oncite } });
  return { say: (s: string, more: boolean) => ((text = s), (streaming = more)), end: () => void unmount(it) };
}
