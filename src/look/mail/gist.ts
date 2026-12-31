// What somebody who helps makes of a conversation, for whoever has asked for one in the settings: what it comes down to, below
// its title, and what one could answer, above the line in which one answers. Nothing of it happens before one asks for it.
import type { AiRun } from '../../lib/api/types';
import { ai } from '../../lib/stores/ai.svelte';
import { errorMessage } from '../../lib/stores/toasts.svelte';
import * as app from '../app';
import { calm, run } from '../kit/clock';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { Spring } from '../kit/spring';
import { prose } from '../real/borrow.svelte';
import { people, t, type Letter } from '../world';
import { paragraphs } from './helper';
import { reply } from './desks';
import { replies } from './replies';

const { page } = app;
/** Shorter than that one reads it oneself. */
const LONG = 1100;
const talk = (l: Letter) => l.row.threadId ?? l.row.id;
const size = (l: Letter) => (l.messages ?? []).reduce((n, m) => n + (m.flags.draft ? 0 : (m.body?.text ?? m.snippet).length), 0);
const worth = (l: Letter) => ai.ready && !l.outbox && l.box !== 'drafts' && ((l.messages ?? []).filter((m) => !m.flags.draft).length > 2 || size(l) > LONG);
/** What was said of it, and of how much: more letters, and it is said anew. */
const known = new Map<number, { of: number; text: string }>();
const wrong = (e: unknown) => {
  const why = errorMessage(e);
  return why === 'Cancelled' ? null : why;
};

// ---------- What it comes down to ----------

let now: { l: Letter; run: AiRun | null; end: () => void } | null = null;
const place = h('div.gists', { 'data-parts': '' });
function stop() {
  now?.run?.cancel();
  now?.end();
  now = null;
}
/** One may ask for it. */
const offers = (l: Letter) => h('div.extras', null, h('button.extra', { type: 'button', onclick: () => tells(l) }, h('i', { html: I.spark }), h('span', null, t('aiSummary.summarize'))));
const folds = (f: () => void) => page.inner.dispatchEvent(new CustomEvent('unfold', { detail: f }));
function tells(l: Letter, had = '') {
  stop();
  const words = h('div.answer-words.selectable');
  const box = h('div.gist-words', null, words);
  const again = h('button.icon', { type: 'button', title: t('aiSummary.regenerate'), 'aria-label': t('aiSummary.regenerate'), html: I.again, onclick: () => tells(l) });
  const over = h('button.icon', { type: 'button', title: t('common.close'), 'aria-label': t('common.close'), html: I.close, onclick: () => {
    stop();
    folds(() => place.replaceChildren(offers(l)));
  } });
  const el = h('section.gist', { 'aria-label': t('aiSummary.title') }, h('header', null, h('i', { html: I.spark }), h('b', null, t('aiSummary.title')), again, over), box);
  const out = prose(words, () => {});
  const mine = (now = { l, run: null as AiRun | null, end: out.end });
  if (had) return out.say(had, false), void place.replaceChildren(el);
  words.classList.add('thinks');
  again.hidden = true;
  folds(() => place.replaceChildren(el));
  // It gets longer as it comes, and what is below goes down as if it were one thing.
  const high = new Spring(24, [26, 1]);
  let grows = !calm();
  const step = (dt: number) => {
    if (!grows) return false;
    high.go(Math.max(24, words.offsetHeight));
    high.step(dt);
    box.style.height = `${high.x.toFixed(1)}px`;
    return now === mine && (mine.run !== null || !high.still(0.4)) || (grows = false, box.style.removeProperty('height'), false);
  };
  let text = '';
  mine.run = ai.run({ kind: 'summarize', threadId: talk(l) }, (e) => {
    if (now !== mine || e.type !== 'delta') return;
    words.classList.remove('thinks');
    out.say((text += e.text), true);
  });
  run(step);
  const done = (all: string, bad = false) => {
    if (now !== mine) return;
    mine.run = null;
    words.classList.remove('thinks');
    words.classList.toggle('wrong', bad);
    out.say(all, false);
    again.hidden = false;
    run(step);
  };
  mine.run.promise.then((all) => {
    known.set(talk(l), { of: l.row.messageCount, text: all });
    ai.summaries.set(talk(l), all);
    done(all);
  }, (e) => {
    const why = wrong(e);
    if (now !== mine) return;
    if (why === null && !text) return stop(), folds(() => place.replaceChildren(offers(l)));
    done(text || why!, !text);
  });
}
/** Below the title: what it comes down to if that was asked before, or that one can ask. */
function lies(l: Letter) {
  if (now?.l === l) return;
  stop();
  const had = known.get(talk(l));
  if (had?.of === l.row.messageCount && ai.ready) tells(l, had.text);
  else place.replaceChildren(...(worth(l) ? [offers(l)] : []));
}
page.gist = (l) => (lies(l), place);

// ---------- What one could answer ----------

const quick = h('div.quick');
const ideas = h('button.round.ideas', { type: 'button', title: t('aiSummary.suggestReplies'), 'aria-label': t('aiSummary.suggestReplies'), html: I.spark, onpointerdown: (e: Event) => (e.preventDefault(), e.stopPropagation()), onclick: () => void suggests() });
page.foot.prepend(quick);
replies.beside(ideas);
let asked: { l: Letter; run: AiRun } | null = null;
function forget() {
  asked?.run.cancel();
  asked = null;
  ideas.classList.remove('busy');
  reply.above(0);
  quick.replaceChildren();
}
async function suggests() {
  const l = page.letter;
  if (!l || !ai.ready || asked) return;
  if (quick.childElementCount) return forget();
  const mine = (asked = { l, run: ai.run({ kind: 'quickReplies', threadId: talk(l) }) });
  ideas.classList.add('busy');
  try {
    const all = JSON.parse(await mine.run.promise) as { label: string; text: string }[];
    if (asked !== mine) return;
    quick.replaceChildren(...all.slice(0, 5).map(({ label, text }, i) => {
      const el = h('button', { type: 'button', title: text, onclick: () => (forget(), reply.begins_(paragraphs(text))) }, label);
      if (!calm()) el.animate([{ transform: 'translateY(22px) scale(.7)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 420, delay: i * 55, easing: 'cubic-bezier(.2,1.4,.4,1)', fill: 'backwards' });
      return el;
    }));
    reply.above(quick.childElementCount ? 42 : 0);
  } catch (e) {
    const why = wrong(e);
    if (asked === mine && why) app.toast.say('ideas', () => why, false, 4200);
  } finally {
    if (asked === mine) (asked = null), ideas.classList.remove('busy');
  }
}
/** Another letter lies here, or more is known of the one that does. */
function about(l: Letter, other: boolean) {
  if (other) forget();
  else if (now?.l !== l) lies(l);
  replies.offers(ai.ready && !people[l.who]?.machine);
}
const [opens, fills] = [page.onopen, page.onfill];
page.onopen = (l) => (opens(l), about(l, true));
page.onfill = (l) => (fills(l), about(l, false));
// Nobody looks at it any more.
app.onfold.push(() => (now?.run && stop(), forget()));
