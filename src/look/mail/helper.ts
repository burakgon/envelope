// Somebody who helps with writing, for whoever has asked for that in the settings. It writes a first draft out of a few words,
// or says what one has written another way. What it writes stands in a card until one wants it.
import type { AiEvent, AiRun, DraftInput } from '../../lib/api/types';
import { ai } from '../../lib/stores/ai.svelte';
import { errorMessage } from '../../lib/stores/toasts.svelte';
import { ui } from '../../lib/stores/ui.svelte';
import { Card } from '../kit/card';
import { h } from '../kit/dom';
import { Folds } from '../kit/folds';
import { I } from '../kit/icons';
import { t } from '../world';

export interface Desk {
  data: () => DraftInput;
  /** What one has written so far, only the words. */
  text: () => string;
  /** The conversation it answers in. */
  thread: () => number | null;
  subject: (s: string) => void;
  /** `instead`: in the place of what is written. */
  put: (html: string, instead: boolean) => void;
}
const LANGUAGES = ['English', 'Türkçe', 'Deutsch', 'Español', 'Français', 'Italiano', 'Português', '日本語', '中文', 'Русский', 'العربية'];
const STYLES = [['improve', 'aiCompose.styleImprove'], ['shorter', 'aiCompose.styleShorter'], ['longer', 'aiCompose.styleLonger'], ['formal', 'aiCompose.styleFormal'], ['friendly', 'aiCompose.styleFriendly'], ['fixGrammar', 'aiCompose.styleFixGrammar']] as const;
const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;');
export const paragraphs = (s: string) => s.split(/\n{2,}/).map((p) => `<p>${esc(p).replace(/\n/g, '<br>')}</p>`).join('');

export function helper(from: HTMLElement, w: Desk) {
  if (!ai.ready) {
    const c = new Card(from, h('div.note', null, h('b.asks-what', null, t('aiCompose.setupTitle')), h('p', null, t('aiCompose.setupText')), h('div.two', null, h('button.soft.push', { type: 'button', onclick: () => (c.shut(), ui.open('settings', 'ai')) }, t('aiCompose.setUp')))), { w: 300, way: ['up', 'down'] });
    return;
  }
  const d = w.data();
  const answers = !!d.replyToMessageId && d.mode !== 'forward' && w.thread() !== null;
  const written = w.text();
  let run: AiRun | null = null;
  let last = () => {};
  const input = h<HTMLInputElement>('input', { type: 'text', placeholder: t(answers ? 'aiCompose.replyPlaceholder' : 'aiCompose.newPlaceholder'), autocomplete: 'off', 'aria-label': t('composer.writeWithAi') });
  const chips = (all: [string, () => void][]) => h('div.extras', null, all.map(([name, does]) => h('button.extra', { type: 'button', onclick: does }, h('span', null, name))));
  const words = h('div.helped.selectable');
  const says = h('div.two');
  const box = h('div.note.helps', { 'data-parts': '' });
  const c = new Card(from, box, { w: 380, way: ['up', 'down'] });
  const folds = new Folds(box, () => c.fit());
  const go = h('button.send.round.ready', { type: 'button', 'aria-label': t('aiCompose.write'), title: t('aiCompose.write'), html: I.up, onclick: () => write(input.value) });
  const ask = h('label.city.asks-for', { 'data-id': 'ask' }, h('i', { html: I.spark }), input, go);
  const soft = (name: string, does: () => void, push = false) => h(`button.soft${push ? '.push' : ''}`, { type: 'button', onclick: does }, name);
  const begins = () => {
    const ideas = answers ? (['aiCompose.replyIdeaAccept', 'aiCompose.replyIdeaDecline', 'aiCompose.replyIdeaDetails', 'aiCompose.replyIdeaAnotherTime'] as const) : (['aiCompose.newIdeaFollowUp', 'aiCompose.newIdeaIntroduce', 'aiCompose.newIdeaCall'] as const);
    box.replaceChildren(ask, ...(written
      ? [h('b.small-head', null, t('aiCompose.rewriteTitle')), chips([...STYLES.map(([style, name]): [string, () => void] => [t(name), () => goes(() => ai.run({ kind: 'rewrite', text: written, style }, comes), true)]), [t('aiCompose.translate'), () => folds.change(() => box.append(chips(LANGUAGES.map((language) => [language, () => goes(() => ai.run({ kind: 'translate', text: written, language }, comes), true)]))))]])]
      : [chips(ideas.map((k) => [t(k), () => write(t(k))]))]));
  };
  const comes = (e: AiEvent) => {
    if (e.type !== 'delta') return;
    words.classList.remove('thinks');
    words.textContent += e.text;
    c.fit();
    words.scrollTop = words.scrollHeight;
  };
  /** What comes is seen as it comes. */
  async function goes(f: () => AiRun, instead: boolean, reads: (s: string) => string = (s) => s) {
    last = () => void goes(f, instead, reads);
    run?.cancel();
    words.textContent = '';
    words.classList.remove('wrong');
    words.classList.add('thinks');
    says.replaceChildren(soft(t('aiCompose.stop'), () => run?.cancel()));
    if (!words.isConnected) folds.change(() => box.replaceChildren(ask, words, says));
    const mine = (run = f());
    try {
      const s = reads(await mine.promise);
      if (mine !== run) return;
      words.textContent = s;
      says.replaceChildren(soft(t('aiCompose.tryAgain'), () => last()), soft(t(instead ? 'aiCompose.replace' : 'aiCompose.insert'), () => (c.shut(), w.put(paragraphs(s), instead)), true));
    } catch (e) {
      if (mine !== run) return;
      const why = errorMessage(e);
      if (why === 'Cancelled') return folds.change(begins);
      words.textContent = why;
      words.classList.add('wrong');
      says.replaceChildren(soft(t('aiCompose.tryAgain'), () => last()));
    } finally {
      if (mine === run) words.classList.remove('thinks');
      c.fit();
    }
  }
  function write(s: string) {
    if (!s.trim()) return input.focus();
    if (answers) return void goes(() => ai.run({ kind: 'draftReply', threadId: w.thread()!, instruction: s }, comes), false);
    const recipients = d.to.map((a) => (a.name ? `${a.name} <${a.email}>` : a.email));
    void goes(() => ai.run({ kind: 'compose', instruction: s, recipients }), false, (out) => {
      try {
        const x = JSON.parse(out) as { subject: string; body: string };
        if (x.subject) w.subject(x.subject);
        return x.body;
      } catch {
        return out;
      }
    });
  }
  input.addEventListener('keydown', (e) => e.key === 'Enter' && (e.preventDefault(), e.stopPropagation(), write(input.value)));
  c.onshut = () => run?.cancel();
  begins();
  c.fit();
  input.focus({ preventScroll: true });
}
