// How often something is there, if it is neither every day nor every week. It is said in one sentence, and what one
// presses below changes that sentence.
import { h, draw } from '../kit/dom';
import { I } from '../kit/icons';
import { calm } from '../kit/clock';
import type { Folds } from '../kit/folds';
import { Seg } from '../kit/seg';
import { ui } from '../../lib/stores/ui.svelte';
import { DAY_CODES, buildRule, describeRule, monthlyChoices, repeatChoice, ruleNote, ruleProblem, type Freq } from '../../lib/utils/rrule';
import { ymd } from '../../lib/stores/calendar.svelte';
import { DAYS, DAY1, date, dateOf, dayOf, t } from '../world';
import { month } from './days';

const UNITS: [Freq, 'calendar.recurrence.unitDay' | 'calendar.recurrence.unitWeek' | 'calendar.recurrence.unitMonth' | 'calendar.recurrence.unitYear'][] = [['DAILY', 'calendar.recurrence.unitDay'], ['WEEKLY', 'calendar.recurrence.unitWeek'], ['MONTHLY', 'calendar.recurrence.unitMonth'], ['YEARLY', 'calendar.recurrence.unitYear']];
/** One more or one less. */
export function steps(at: number, min: number, max: number, put: (n: number) => void, name: string) {
  const n = h('b', null, String(at));
  const by = (d: number) => {
    const next = Math.max(min, Math.min(max, at + d));
    if (next === at) return;
    at = next;
    n.textContent = String(at);
    if (!calm()) n.animate([{ transform: `translateY(${-6 * d}px)`, opacity: 0.2 }, { transform: 'none', opacity: 1 }], { duration: 170, easing: 'ease-out' });
    put(at);
  };
  const one = (d: number) => h('button', { type: 'button', 'aria-label': `${name} ${d > 0 ? '+' : '−'}`, onclick: () => by(d) }, d > 0 ? '+' : '−');
  return h('div.stepper', { role: 'group', 'aria-label': name }, one(-1), n, one(1));
}
/** `day`: when it is there for the first time. `kind`: which calendar has to keep it: not every one can keep everything. */
export function often(rule: string | null, day: number, zone: string, kind: () => string, folds: () => Folds, put: (rule: string) => void) {
  const start = ymd(dateOf(day));
  const c = repeatChoice(rule, start, zone);
  const says = h('b.cadence-says');
  const hint = h('small');
  const parts = h('div.cadence-parts', { 'data-parts': '' });
  const chip = (name: string, on: boolean, does: () => void, cls = '') => h(`button.extra-pick${cls}${on ? '.on' : ''}`, { type: 'button', 'aria-pressed': String(on), onclick: does }, name);
  const told = (first = false) => {
    const built = buildRule(c);
    says.textContent = describeRule(built, start, zone);
    const wrong = ruleProblem(built, kind());
    hint.textContent = wrong ?? ruleNote(built, start, kind()) ?? '';
    hint.classList.toggle('wrong', !!wrong);
    hint.hidden = !hint.textContent;
    if (!first && !wrong) put(built);
  };
  const change = (f: () => void) => folds().change(() => (f(), fill(), told()));
  let ends: ReturnType<typeof month> | null = null;
  function fill() {
    const rows: (HTMLElement | null)[] = [];
    if (c.freq === 'WEEKLY') {
      const codes = Array.from({ length: 7 }, (_, i) => (ui.settings.weekStart + i) % 7);
      rows.push(h('div.cadence-days', { 'data-id': 'days', role: 'group', 'aria-label': t('calendar.recurrence.repeatOn') }, codes.map((i) => {
        const code = DAY_CODES[i];
        const on = c.days.includes(code);
        // Monday is the first one of ours.
        return h(`button${on ? '.on' : ''}`, { type: 'button', title: DAYS[(i + 6) % 7], 'aria-label': DAYS[(i + 6) % 7], 'aria-pressed': String(on), onclick: () => {
          if (on && c.days.length === 1) return;
          c.days = on ? c.days.filter((x) => x !== code) : [...c.days, code];
          change(() => {});
        } }, DAY1[(i + 6) % 7]);
      })));
    }
    if (c.freq === 'MONTHLY') rows.push(h('div.cadence-chips', { 'data-id': 'months' }, monthlyChoices(start).map((m) => chip(m.label, c.monthly === m.value, () => change(() => (c.monthly = m.value))))));
    const last = dayOf(new Date(`${c.until}T00:00:00`));
    rows.push(h('div.cadence-chips', { 'data-id': 'ends', role: 'group', 'aria-label': t('calendar.recurrence.ends') },
      chip(t('look.often.always'), c.end === 'never', () => change(() => (c.end = 'never'))),
      chip(t('look.often.until', { date: date(last) }), c.end === 'until', () => change(() => (c.end = 'until'))),
      chip(t('look.often.times', { count: c.count }), c.end === 'count', () => change(() => (c.end = 'count')))));
    if (c.end === 'count') rows.push(steps(c.count, 1, 999, (n) => {
      c.count = n;
      parts.querySelectorAll('[data-id="ends"] button')[2].textContent = t('look.often.times', { count: n });
      told();
    }, t('calendar.recurrence.ends')));
    if (c.end === 'until') {
      ends ??= month({ day: last, until: last }, ({ day }) => {
        c.until = ymd(dateOf(day));
        parts.querySelectorAll('[data-id="ends"] button')[1].textContent = t('look.often.until', { date: date(day) });
        told();
      }, () => false, day);
      rows.push(ends.el);
    }
    parts.replaceChildren(...rows.filter((x): x is HTMLElement => !!x));
  }
  const unit = new Seg(UNITS.map(([, key]) => t(key, { count: c.interval })), (i) => change(() => (c.freq = UNITS[i][0])), UNITS.findIndex(([f]) => f === c.freq));
  const every = steps(c.interval, 1, 99, (n) => {
    c.interval = n;
    UNITS.forEach(([, key], i) => (unit.button(i).textContent = t(key, { count: n })));
    told();
  }, t('calendar.recurrence.repeats'));
  const icon = h('i');
  draw(icon, I.repeat);
  const el = h('div.cadence', null, h('header', null, icon, says), hint, h('div.cadence-row', null, every, unit.el), parts);
  fill();
  told(true);
  return { el, rule: () => buildRule(c), wrong: () => ruleProblem(buildRule(c), kind()) };
}
