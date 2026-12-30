// The clocks of somewhere else. One types the name of a city.
import { zoneChoices, zoneCity, zoneName, type ZoneChoice } from '../../lib/utils/timezone';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { beside, t } from '../world';

const known = (zone: string): ZoneChoice => ({ id: zone, city: zoneCity(zone), name: zoneName(zone), offset: zoneName(zone, 'shortOffset'), minutes: 0, search: '' });
/** `now`: the one that is chosen. `none`: what one presses to have none, if one can. `fit`: there are more or fewer of them. */
export function cities(now: () => string, none: string, pick: (zone: string) => void, fit = () => {}) {
  const input = h<HTMLInputElement>('input', { type: 'text', placeholder: t('look.cal.city'), 'aria-label': t('look.cal.city'), spellcheck: false, autocomplete: 'off' });
  const found = h('div.zones');
  const one = (z: ZoneChoice | null, on: boolean) => h(`button.zone${on ? '.on' : ''}`, { type: 'button', title: z ? beside(z.name, z.offset) : null, onclick: () => {
    pick(z?.id ?? '');
    input.value = '';
    fill();
  } }, z?.city ?? none);
  function fill() {
    const words = input.value.trim().toLowerCase().split(/\s+/).filter(Boolean);
    const zone = now();
    if (!words.length) found.replaceChildren(...(none ? [one(null, !zone)] : []), ...(zone ? [one(known(zone), true)] : []));
    else {
      // The cities that begin with it come first.
      const some = zoneChoices().filter((z) => words.every((w) => z.search.includes(w)));
      const first = (z: ZoneChoice) => +!z.city.toLowerCase().startsWith(words[0]);
      found.replaceChildren(...some.sort((a, b) => first(a) - first(b)).slice(0, 6).map((z) => one(z, z.id === zone)));
      if (!some.length) found.append(h('small', null, t('look.cal.noCity')));
    }
    fit();
  }
  input.addEventListener('input', fill);
  input.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter') return;
    e.preventDefault();
    e.stopPropagation();
    found.querySelector<HTMLElement>('.zone')?.click();
  });
  fill();
  return { el: h('div.clocks', null, h('label.city', null, h('i', { html: I.search }), input), found), input };
}
