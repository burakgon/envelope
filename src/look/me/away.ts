// Being away. One draws over the days on which one isn't there; whoever writes gets one answer that says when one is back.
// It is one answer for every account that is on. An account that has another one keeps it, until one opens that.
import { api } from '../../lib/api';
import type { AutoReply, AutoReplyAudience, AutoReplyInfo } from '../../lib/api/types';
import { autoReplies } from '../../lib/stores/autoReplies.svelte';
import { errorMessage } from '../../lib/stores/toasts.svelte';
import { dayKey } from '../../lib/utils/due';
import * as app from '../app';
import { Alive, scenes } from '../kit/alive';
import { calm } from '../kit/clock';
import { h } from '../kit/dom';
import { badge } from '../kit/lens';
import { toggle } from '../kit/sheet';
import { field, fill } from '../mail/text';
import { month } from '../time/days';
import { DAY3, accounts, date, dateOf, dayOf, fullDate, onDate, onDay, t, weekday, you, type Account } from '../world';
import { folds, given, one, part, row, title, words } from './kit';

/** What is known about each account. */
interface One { info: AutoReplyInfo | null; asked: boolean; error: string }
const known = new Map<number, One>();
const of = (a: Account) => known.get(a.real.id) ?? { info: null, asked: false, error: '' };
/** A shared mailbox has an answer that only its own provider can set. */
const those = () => accounts.filter((a) => !a.real.config.sharedThrough);
const toDay = (s: string | null) => (s ? dayOf(new Date(`${s}T00:00:00`)) : null);
const key = (d: number) => dayKey(dateOf(d));
const same = (a: AutoReply, b: AutoReply) => a.message.trim() === b.message.trim() && a.start === b.start && a.end === b.end;

/** The first day on which one can be expected again. */
function back(until: number) {
  let d = until + 1;
  while (weekday(d) > 4) d++;
  return d;
}
/** What it says as long as one hasn't written something oneself. */
const usual = (r: Pick<AutoReply, 'end'>) => {
  const until = toDay(r.end);
  return until === null ? t('look.away.open') : t('look.away.words', { back: onDate(back(until)) });
};
const isUsual = (r: AutoReply) => !r.message.trim() || r.message.trim() === usual(r);

/** The answer one is at right now. */
let mine: AutoReply = { enabled: false, start: null, end: null, subject: '', message: '', audience: 'everyone' };
let own = false;
const running = () => those().filter((a) => of(a).info?.reply.enabled);
/** The accounts that answer with it. */
const with_ = () => running().filter((a) => same(of(a).info!.reply, mine));

/** The calendar and the face at the bottom know it, too. */
export function spread() {
  const some = running().map((a) => of(a).info!.reply).filter((r) => !r.end || toDay(r.end)! >= 0);
  const dated = some.filter((r) => r.end).map((r) => ({ day: toDay(r.start) ?? 0, until: toDay(r.end)! })).sort((a, b) => a.day - b.day);
  const next = dated[0] ?? null;
  app.time.book.absent(next);
  const { me } = app.side;
  me.toggleAttribute('data-away', !!some.length);
  const soon = (d: number) => (d < 2 ? onDay(d) : d < 7 ? DAY3[weekday(d)] : date(d));
  const says = me.querySelector('span:not(.face)');
  says?.replaceChildren(h('b', null, you.name), some.length ? h('small', null, !next ? t('look.away.title') : next.day > 0 ? t('look.away.from', { when: soon(next.day) }) : t('look.away.until', { when: soon(next.until) })) : '');
  // It has got higher, and what lies around it, too.
  if (app.side.on === 'settings') app.side.go('settings', true);
}
/** What the accounts say about it by themselves. Those that would have to look for it are asked when one opens the page. */
export async function begins() {
  for (const a of those()) if (autoReplies.on[a.real.id] !== undefined && !of(a).info) await ask(a);
  spread();
}
async function ask(a: Account) {
  const was = of(a);
  known.set(a.real.id, { ...was, asked: true, error: '' });
  try {
    const info = await api.autoReply.get(a.real.id);
    known.set(a.real.id, { info, asked: true, error: '' });
    autoReplies.known(a.real.id, info.reply.enabled);
  } catch (e) {
    known.set(a.real.id, { info: null, asked: true, error: errorMessage(e) });
  }
}

let art: Alive | null = null;
let later = 0;
let waiting = new Set<number>();
/** Tells the accounts, one after the other. Only the last answer counts. */
async function tell() {
  clearTimeout(later);
  const some = [...waiting];
  waiting = new Set();
  for (const id of some) {
    const x = known.get(id);
    if (!x?.info) continue;
    try {
      await api.autoReply.set(id, x.info.reply);
      if (x.error) known.set(id, { ...x, error: '' });
      autoReplies.known(id, x.info.reply.enabled);
    } catch (e) {
      known.set(id, { ...x, error: errorMessage(e) });
    }
    states();
  }
}
let states = () => {};

export function away() {
  leaves();
  art = new Alive(scenes.office);
  art.dawn.jump(calm() ? 1 : 0.1).go(1, [4, 1]);
  const all = those();
  const keep = (a: Account, to: Partial<AutoReply>) => {
    const x = of(a);
    if (!x.info) return;
    known.set(a.real.id, { ...x, info: { ...x.info, reply: { ...x.info.reply, ...to } } });
    waiting.add(a.real.id);
    clearTimeout(later);
    later = window.setTimeout(() => void tell(), 'enabled' in to ? 0 : 700);
  };
  /** Something about the answer is another one. Everybody who gives it says it like this from now on. */
  const put = (to: Partial<AutoReply>) => {
    const some = with_();
    mine = { ...mine, ...to };
    if (!own) mine.message = usual(mine);
    if (says.innerText.trim() !== mine.message) fill(says, mine.message);
    // Without words nobody would get anything.
    if (mine.message.trim()) for (const a of some) keep(a, { start: mine.start, end: mine.end, subject: mine.subject, message: mine.message, audience: of(a).info!.audiences.includes(mine.audience) ? mine.audience : of(a).info!.reply.audience });
    spread();
    if (app.at.strip && mine.start && ('start' in to || 'end' in to)) app.time.show(Math.max(0, toDay(mine.start)!));
  };

  // ----- What it says -----
  const says = field('of-words.selectable', t('settings.templates.message'), () => {
    own = says.innerText.trim() !== usual(mine) && !!says.innerText.trim();
    put({ message: says.innerText.trim() });
  });
  says.dataset.esc = '';
  says.addEventListener('keydown', (e) => (e.stopPropagation(), e.key === 'Escape' && (e.preventDefault(), says.blur())));
  says.addEventListener('blur', () => !says.innerText.trim() && put({ message: usual(mine) }));
  const days = h('div', { 'data-parts': '' });
  const fillDays = () => days.replaceChildren(...(mine.end ? [month({ day: Math.max(0, toDay(mine.start) ?? 0), until: Math.max(0, toDay(mine.end)!) }, ({ day, until }) => put({ start: key(day), end: key(until) }), () => true, 0).el] : []));
  const rest = h('div', { 'data-parts': '' });
  const AUDIENCE: Record<AutoReplyAudience, (a: Account) => string> = {
    everyone: () => t('autoReply.audienceEveryone'),
    // There, colleagues always get an answer.
    contacts: (a) => t(a.real.kind === 'microsoft' || a.real.kind === 'exchange' ? 'autoReply.audienceOrganizationAndContacts' : 'autoReply.audienceContacts'),
    organization: () => t('autoReply.audienceOrganization'),
  };
  const fillRest = () => {
    const some = with_();
    const first = some[0];
    const can = first ? of(first).info!.audiences.filter((x) => some.every((a) => of(a).info!.audiences.includes(x))) : [];
    rest.replaceChildren(...[
      can.length > 1 ? one(t('autoReply.audience'), '', can.map((x) => [x, AUDIENCE[x](first)] as const), can.includes(mine.audience) ? mine.audience : can[0], (audience) => put({ audience })) : null,
      some.some((a) => of(a).info!.subject) ? row(t('composer.subject'), '', words(t('composer.subject'), mine.subject, t('autoReply.subjectPlaceholder'), (subject) => put({ subject }), { empty: true })) : null,
    ].filter((x): x is HTMLElement => !!x));
  };
  const when = h('div', { 'data-parts': '' });
  const fillWhen = () => when.replaceChildren(one(t('look.away.when'), '', [[true, t('look.away.days')], [false, t('look.away.off')]], !!mine.end, (dated) => folds.change(() => {
    put(dated ? { start: key(0), end: key(4) } : { start: null, end: null });
    fillDays();
  })));
  const answer = given(() => with_().length > 0, when, days, h('div.opt.of-words', null, says), rest);
  /** The answer of an account, to go on with. */
  const take = (r: AutoReply) => {
    mine = { ...r };
    // Days that have gone by don't say anything about the next ones.
    if (mine.end && toDay(mine.end)! < 0) mine = { ...mine, start: key(0), end: key(Math.max(0, toDay(r.end)! - (toDay(r.start) ?? toDay(r.end)!))) };
    else if (mine.start && !mine.end) mine.end = key(Math.max(0, toDay(mine.start)!) + 6);
    own = !isUsual(r);
    if (!own) mine.message = usual(mine);
    fill(says, mine.message);
    fillWhen();
    fillDays();
  };

  // ----- Who gives it -----
  const lines = new Map<number, { knob: HTMLElement; says: HTMLElement; el: HTMLElement }>();
  const turn = (a: Account, on: boolean) => folds.change(() => {
    const { info } = of(a);
    if (!info) return;
    if (on && !with_().length) {
      // The first one brings what it has said last.
      take(info.reply.message.trim() ? info.reply : { ...mine, start: mine.start ?? key(0), end: mine.end ?? key(4) });
      if (!info.reply.message.trim()) own = false;
    }
    if (on) keep(a, { ...mine, enabled: true, audience: info.audiences.includes(mine.audience) ? mine.audience : info.audiences[0] });
    else keep(a, { enabled: false });
    fillRest();
    answer.tell();
    states();
    spread();
    if (app.at.strip) app.time.show(on && mine.start ? Math.max(0, toDay(mine.start)!) : 0);
  });
  const line = (a: Account) => {
    const small = h('small');
    const knob = toggle(!!of(a).info?.reply.enabled, (on) => turn(a, on), all.length > 1 ? a.name : t('look.away.answer'));
    const el = all.length > 1
      ? h('div.opt.whole', null, h('div.with-face', null, badge(a), h('div', null, h('b', null, a.name), small)), knob)
      : h('div.opt.whole', null, h('div', null, h('b', null, t('look.away.answer')), small), knob);
    el.addEventListener('click', (e) => {
      if (knob.contains(e.target as Node)) return;
      const { info } = of(a);
      // One that says something else is opened first.
      if (info?.reply.enabled && !same(info.reply, mine)) folds.change(() => (take(info.reply), fillRest(), answer.tell(), states()));
      else if (!knob.hasAttribute('disabled')) knob.click();
    });
    lines.set(a.real.id, { knob, says: small, el });
    return el;
  };
  states = () => {
    for (const a of all) {
      const x = of(a);
      const l = lines.get(a.real.id)!;
      const on = !!x.info?.reply.enabled;
      l.knob.setAttribute('aria-checked', String(on));
      l.knob.toggleAttribute('disabled', !x.info);
      l.el.classList.toggle('busy', !x.info && !x.error);
      l.says.textContent = x.error || (!x.info ? t('look.away.asks') : on && !same(x.info.reply, mine) ? t('look.away.other') : all.length > 1 ? a.mail : t('look.away.answerText'));
    }
  };
  const head = all.length > 1 ? part(t('look.away.answer'), all.map(line)) : all.map(line);
  states();
  fill(says, mine.message);
  fillWhen();
  // Everything is asked anew: it could have been changed at the provider.
  void Promise.all(all.map(async (a) => {
    if (waiting.has(a.real.id)) return;
    await ask(a);
    if (!answer.isConnected) return;
    states();
  })).then(() => {
    const some = running();
    if (!answer.isConnected) return;
    if (some.length && !with_().length) take(of(some[0]).info!.reply);
    folds.change(() => (fillRest(), answer.tell(), states()));
    spread();
  });
  const { reply } = (running()[0] && of(running()[0]).info) ?? {};
  if (reply) take(reply), fillRest(), answer.tell(), states();
  return [title(t('look.away.title')), h('div.absent-art', null, art.el), head, answer];
}
/** Nobody looks at it any more. */
export function leaves() {
  art?.end();
  art = null;
  states = () => {};
  if (waiting.size) void tell();
}
