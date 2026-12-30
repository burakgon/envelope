// Where something lands its colour runs through all of it, from the side it has come from.
import { h } from './dom';
import { calm } from './clock';

export function splash(el?: HTMLElement, much = 1) {
  if (!el || calm()) return;
  const drop = h('i.splash');
  el.append(drop);
  drop.animate([{ clipPath: 'circle(12% at 0% 50%)', opacity: much }, { clipPath: 'circle(150% at 0% 50%)', opacity: 0.75 * much, offset: 0.45 }, { clipPath: 'circle(150% at 0% 50%)', opacity: 0 }], { duration: 520, easing: 'cubic-bezier(.2,.7,.3,1)' }).onfinish = () => drop.remove();
}
