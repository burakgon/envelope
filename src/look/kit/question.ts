// A question that has to be answered before it goes on. It hangs on what one has pressed, like everything else, and if
// that is gone by now it stands in the middle. Whoever is about to lose something has the way back under the hand.
import { dialogs, type Ask } from '../../lib/stores/dialogs.svelte';
import { t } from '../../lib/i18n';
import { composing } from '../../lib/utils/format';
import { h } from './dom';
import { Card, over, source } from './card';
import { win } from './win';

/** What one has pressed last. */
let pressed: HTMLElement | null = null;
addEventListener('pointerdown', (e) => {
  const el = (e.target as Element).closest?.<HTMLElement>('button, a, .row');
  // A whole row would lie on top of what it asks: there it hangs on the face.
  const on = el?.matches('.row') ? el.querySelector<HTMLElement>('.face') : el;
  pressed = on && !on.closest('.card') ? on : null;
}, true);
const there = (el: HTMLElement | null) => {
  if (!el?.isConnected) return false;
  const b = el.getBoundingClientRect();
  return b.width > 2 && b.height > 2 && b.bottom > 0 && b.top < win.h && b.right > 0 && b.left < win.w;
};
let now: { ask: Ask; stop: () => void } | null = null;
/** Something stands there until it is answered. Gives back how it goes again; `left`: somebody has only turned away from it. */
export function waits(content: HTMLElement, left: () => void): () => void {
  // Nothing else can be pressed as long as it waits.
  const veil = h('div.asks-veil');
  over.append(veil);
  const from = [pressed, source].find(there) ?? null;
  const middle = from ? null : h('i.asks-middle');
  if (middle) over.append(middle);
  const card = new Card(from ?? middle!, content, { w: 330, way: from ? ['down', 'up', 'right', 'left'] : ['over'], align: from && from.getBoundingClientRect().right > win.w * 0.62 ? 'end' : 'start', copy: !!from, shift: [165, 90], pad: from ? 2 : 0 });
  card.onshut = left;
  // Nothing one types here is meant for what lies below.
  card.onkey = (e) => e.key.length === 1 && e.key !== ' ';
  return () => {
    veil.remove();
    middle?.remove();
    card.onshut = () => {};
    card.shut();
  };
}
/** Shows the one that waits for an answer, or none. */
export function asks(ask: Ask | null) {
  if (now?.ask === ask) return;
  const was = now;
  now = null;
  was?.stop();
  if (!ask) return;
  const input = ask.kind === 'prompt' ? h<HTMLInputElement>('input', { type: ask.type ?? 'text', value: ask.value ?? '', placeholder: ask.placeholder ?? '', 'aria-label': ask.title, autocomplete: 'off', spellcheck: false }) : null;
  const danger = ask.kind !== 'prompt' && ask.danger;
  const yes = h(`button.soft${danger ? '' : '.push'}`, { type: 'button', onclick: () => dialogs.answer(true, input?.value ?? '') }, ask.confirmLabel ?? t('common.ok'));
  const no = h(`button.soft${danger ? '.push' : ''}`, { type: 'button', onclick: () => dialogs.answer(false) }, (ask.kind !== 'prompt' && ask.cancelLabel) || t('common.cancel'));
  const content = h('div.note.question', { role: ask.kind === 'prompt' ? 'dialog' : 'alertdialog', 'aria-label': ask.title },
    h('b.asks-what', null, ask.title),
    ask.message ? h('p', null, ask.message) : null,
    ask.kind !== 'prompt' && ask.detail ? h('code.selectable', null, ask.detail) : null,
    input && h('label.city', null, input),
    h('div.two', null, no, yes));
  const mine = { ask, stop: () => {} };
  now = mine;
  mine.stop = waits(content, () => now === mine && dialogs.dismiss());
  input?.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter' || composing(e)) return;
    e.preventDefault();
    e.stopPropagation();
    dialogs.answer(true, input.value);
  });
  input ? (input.focus({ preventScroll: true }), input.select()) : (danger ? no : yes).focus({ preventScroll: true });
}
