// A question about one's mail, for whoever has somebody who helps with it (the settings say so). The answer lies on a sheet
// of its own, and each thing it says leads to the letter it comes from.
import type { AiRun, AiSource } from '../../lib/api/types';
import { ai } from '../../lib/stores/ai.svelte';
import { errorMessage, toasts } from '../../lib/stores/toasts.svelte';
import * as app from '../app';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { face } from '../kit/face';
import { Sheet } from '../kit/sheet';
import { sight } from '../kit/sight';
import { prose } from '../real/borrow.svelte';
import { letter } from '../time/note';
import { date3, dayOf, people, person, t } from '../world';
import * as boxes from './boxes';
import { short } from './boxes';
import type { Row } from './list';

const sheet = new Sheet('answer', app.pane);
sheet.onclose = () => app.shut();
let run: AiRun | null = null;
let end = () => {};
let asks = 0;
const stop = () => (run?.cancel(), (run = null));

/** One of the letters it comes from. What it says about itself is there at once, the rest as soon as it is known. */
function source(s: AiSource) {
  const el = h('button.source', { type: 'button', 'data-nth': s.index, onclick: () => void opens(s) }, h('span.nth', null, String(s.index)), h('span.face-is', null, face(person({ name: s.from, email: s.from.includes('@') ? s.from : '' }), 30)),
    h('span.lines', null, h('b', null, s.from), h('span', null, s.subject || t('common.noSubject'))), h('time', null, date3(dayOf(s.date))));
  void boxes.fetch(s.threadId).then((l) => {
    if (!l) return;
    el.querySelector('.face-is')!.replaceChildren(face(l.who, 30));
    el.querySelector('b')!.textContent = people[l.who].name;
    el.querySelector('time')!.textContent = short(l);
  });
  return el;
}
async function opens(s: AiSource) {
  const l = await boxes.fetch(s.threadId);
  if (l) void letter(l);
}

function open(question: string, row: Row) {
  stop();
  end();
  const words = h('div.answer-words.selectable.thinks');
  const from = h('div.sources');
  const again = h('button.soft', { type: 'button', hidden: true, onclick: () => open(question, row) }, t('aiCompose.tryAgain'));
  const halt = h('button.soft', { type: 'button', onclick: stop }, t('aiCompose.stop'));
  sheet.fill([h('h1', null, question), words, h('div.two', null, halt, again), from, h('p.hint', null, t('askAi.intro'))]);
  app.lay({ el: sheet.el, of: () => null, place: sheet.place, shut: () => (stop(), app.fold()) }, row);
  /** What it says it has from there: that letter shows itself. */
  const out = prose(words, (n) => {
    const el = from.querySelector<HTMLElement>(`[data-nth="${n}"]`);
    sight(el);
    el?.classList.add('meant');
    window.setTimeout(() => el?.classList.remove('meant'), 900);
  });
  end = out.end;
  let text = '';
  const nth = ++asks;
  const mine = (run = ai.run({ kind: 'ask', question }, (e) => {
    if (nth !== asks) return;
    if (e.type === 'delta') words.classList.remove('thinks'), out.say((text += e.text), true);
    else if (e.type === 'sources' && e.sources.length) from.replaceChildren(h('b.small-head', null, t('askAi.sources')), ...e.sources.map(source));
  }));
  const done = (all: string, wrong = false) => {
    if (nth !== asks) return;
    words.classList.remove('thinks');
    words.classList.toggle('wrong', wrong);
    out.say(all, false);
    halt.hidden = true;
    again.hidden = false;
  };
  mine.promise.then((all) => done(all), (e) => done(text || errorMessage(e), !text));
}
/** The words the search knows for what somebody has said in their own. */
const words = (question: string) => ai.run({ kind: 'searchQuery', question }).promise.then((s) => s.trim(), (e) => (toasts.error(errorMessage(e)), ''));
/** Whether there is anybody to ask. */
export const asked = { can: () => ai.ready, open, words, icon: I.spark };
