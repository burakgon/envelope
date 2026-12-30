// What a finger can do in here, each of them shown by a small finger on a small piece of the app. They are seen in the
// first letter and in the settings. Each one plays when it comes into sight, and again when one touches it.
import { h, type Own } from '../kit/dom';
import { I } from '../kit/icons';
import { set } from '../set';
import { t } from '../world';

type Way = readonly [id: 'tap' | 'right' | 'left' | 'hold' | 'faces' | 'mouth' | 'day' | 'put' | 'two', stage: () => (Node | null)[]];
const bit = (cls: string, ...in_: (Node | string)[]) => h(`i.${cls}`, null, ...in_);
const icon = (cls: string, svg: Own) => h(`i.${cls}`, { html: svg });
const slip = () => bit('w-row', bit('w-face'), bit('w-line'), bit('w-line.w-short'));
const WAYS: Way[] = [
  ['tap', () => [slip()]],
  ['right', () => [icon('w-behind', I.clock), slip()]],
  ['left', () => [icon('w-behind', set.left === 'trash' ? I.trash : I.archive), slip()]],
  ['hold', () => [slip(), bit('w-menu', bit('w-line'), bit('w-line'), bit('w-line.w-short'))]],
  ['faces', () => [bit('w-face.w-a'), bit('w-face.w-b'), bit('w-face.w-c')]],
  ['mouth', () => [bit('w-lining'), bit('w-flap'), slip()]],
  ['day', () => [bit('w-day', bit('w-ruler', bit('w-dot'), bit('w-dot.w-two')))]],
  ['put', () => [bit('w-hours', bit('w-line'), bit('w-line'), bit('w-line')), slip()]],
  ['two', () => [bit('w-page', bit('w-line'), bit('w-line'), bit('w-line.w-short')), bit('w-finger.w-second')]],
];
const seen = new IntersectionObserver((all) => all.forEach((x) => x.isIntersecting && (play(x.target as HTMLElement), seen.unobserve(x.target))), { threshold: 0.9 });
const play = (el: HTMLElement) => (el.classList.remove('plays'), void el.offsetWidth, el.classList.add('plays'));
/** One after the other, so that one can follow them. */
export function ways(some = WAYS): HTMLElement {
  return h('div.ways', null, some.map(([id, stage], i) => {
    const el = h(`div.way-to.w-${id}`, { style: { '--n': i % 4 }, onclick: () => (el.style.setProperty('--n', '0'), play(el)) }, h('span.w-stage', { 'aria-hidden': 'true' }, stage(), bit('w-finger')), h('span', null, h('b', null, t(`look.ways.${id}`)), h('small', null, t(id === 'left' && set.left === 'trash' ? 'look.ways.leftTrash' : `look.ways.${id}Text`))));
    seen.observe(el);
    return el;
  }));
}
