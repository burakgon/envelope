// What can be done with something comes as a drop out of the point one pressed on.
import { card, over } from './card';
import { after } from './clock';
import { h } from './dom';

/** The point. Whatever opens there hangs on it. */
export const spot = (x: number, y: number) => h('i.spot', { style: { left: `${x - 5}px`, top: `${y - 5}px` } });
/** `f` opens something on the point; `about` is marked for as long as that is there. */
export function drops(dot: HTMLElement, f: () => void, about: Element | null = null) {
  over.append(dot);
  f();
  after(60, () => {
    const c = card;
    // A row reaches as far as the window does. Its list may not.
    if (about?.matches('.row')) (about as HTMLElement).style.setProperty('--list', `${about.closest('.list')?.clientWidth ?? 0}px`);
    about?.classList.add('meant');
    const done = () => (about?.classList.remove('meant'), after(900, () => dot.remove()));
    if (!c) return done();
    const { onshut } = c;
    c.onshut = (...x) => (onshut(...x), done());
  });
}
