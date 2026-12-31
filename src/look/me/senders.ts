// What one has said about whoever writes, and the rules for everything one can't say about somebody alone. A sender stands
// here once, with all of it in one sentence.
import type { Folder } from '../../lib/api/types';
import { intlLocale, tParts } from '../../lib/i18n';
import { mail, roleLabel } from '../../lib/stores/mail.svelte';
import { blockedSenders, runRule, runsOnExisting, unblock } from '../../lib/stores/rules.svelte';
import { ui, type MailRule, type RuleAction, type RuleCondition } from '../../lib/stores/ui.svelte';
import * as app from '../app';
import { menu, type Item } from '../kit/card';
import { after, calm } from '../kit/clock';
import { h } from '../kit/dom';
import { face } from '../kit/face';
import { I } from '../kit/icons';
import { sign } from '../kit/lens';
import { toggle } from '../kit/sheet';
import { sight } from '../kit/sight';
import { person as about, saidOf, say } from '../mail/more';
import { account, accounts, listed, people, person, t } from '../world';
import { bool, folds, lead, link, opt, own, part, picks, press, row, sheet, small, title, words } from './kit';
import { important } from './time';

const upper = (s: string) => s.slice(0, 1).toLocaleUpperCase(intlLocale()) + s.slice(1);
/** These three rules are made of what one has said about somebody. */
const SAID = ['blocked-senders', 'quiet-senders', 'past-the-inbox'];
const trusted = () => ui.settings.trustedSenders;

// ---------- Senders ----------

/** Everybody about whom one has said something. */
function told(): string[] {
  const all = ui.settings.rules.filter((r) => SAID.includes(r.id)).flatMap((r) => r.conditions.map((c) => c.value));
  return [...new Set([...all, ...trusted()])];
}
function sentence(email: string) {
  const some = [
    blockedSenders().includes(email) && t('look.said.blocked'),
    saidOf('past', email) && t('look.said.past'),
    saidOf('quiet', email) && t('look.said.quiet'),
    trusted().includes(email) && t('look.said.pictures'),
  ].filter((x): x is string => !!x);
  return upper(listed(some));
}
/** Nothing has been said about them any more. Gives back how it all is as before. */
function forget(email: string) {
  const { rules, trustedSenders } = ui.settings;
  if (blockedSenders().includes(email)) unblock(email, true);
  for (const k of ['past', 'quiet'] as const) if (saidOf(k, email)) say(k, email, false);
  if (trusted().includes(email)) ui.set('trustedSenders', trusted().filter((x) => x !== email));
  return () => (ui.set('rules', rules), ui.set('trustedSenders', trustedSenders));
}
const MOST = 24;
let everybody = false;
function sender(email: string) {
  const id = person({ email, name: null });
  const who = h('button.with-face', { type: 'button', onclick: () => about(id, who.firstElementChild as HTMLElement, null) }, face(id, 32), h('div', null, h('b', null, people[id].name), h('small', null, sentence(email))));
  const el: HTMLElement = opt('.of-sender', { 'data-email': email }, who, press(t('look.set.forget'), () => {
    const back = forget(email);
    const next = el.nextElementSibling;
    const into = el.parentElement!;
    folds.change(() => el.remove());
    app.did('said', () => t('look.said.gone', { name: people[id].name }), () => (back(), into.isConnected && folds.change(() => into.insertBefore(el, next?.parentElement === into ? next : null))));
  }));
  return el;
}

// ---------- Rules ----------

const FIELDS: [RuleCondition['field'], 'settings.rules.fieldFrom' | 'settings.rules.fieldTo' | 'settings.rules.fieldSubject' | 'settings.rules.fieldAny'][] = [['from', 'settings.rules.fieldFrom'], ['to', 'settings.rules.fieldTo'], ['subject', 'settings.rules.fieldSubject'], ['any', 'settings.rules.fieldAny']];
const OPS: [RuleCondition['op'], 'settings.rules.opContains' | 'settings.rules.opNotContains' | 'settings.rules.opIs' | 'settings.rules.opEndsWith'][] = [['contains', 'settings.rules.opContains'], ['notContains', 'settings.rules.opNotContains'], ['is', 'settings.rules.opIs'], ['endsWith', 'settings.rules.opEndsWith']];
const ACTIONS = [['move', 'settings.rules.actionMove'], ['label', 'settings.rules.actionLabel'], ['archive', 'settings.rules.actionArchive'], ['read', 'settings.rules.actionRead'], ['star', 'settings.rules.actionStar'], ['mute', 'settings.rules.actionMute'], ['spam', 'settings.rules.actionSpam'], ['trash', 'common.delete']] as const;

const shelvesOf = (r: MailRule, labels: boolean) => mail.folders.filter((f) => (r.accountId == null || f.accountId === r.accountId) && (labels ? f.kind === 'label' : f.selectable && f.kind !== 'label'));
const called = (f: Folder | undefined) => (!f ? t('settings.rules.missingFolder') : f.role ? roleLabel(f.role) : f.path);
const folderName = (r: MailRule, id: number) => {
  const f = mail.folderById.get(id);
  return f && mail.multiAccount && !r.accountId ? `${called(f)} (${account(String(f.accountId)).name})` : called(f);
};
const joined = (type: 'conjunction' | 'disjunction', some: string[]) => new Intl.ListFormat(intlLocale(), { type }).format(some);
/** All of it as one would say it. */
function summary(r: MailRule): string {
  const when = r.conditions.filter((c) => c.value.trim()).map((c) => t('settings.rules.summaryCondition', { field: c.field, op: c.op, value: c.value }));
  const then = joined('conjunction', r.actions.map((a) => t('settings.rules.summaryAction', { kind: a.kind, folder: 'folderId' in a ? folderName(r, a.folderId) : null })));
  return when.length ? t('settings.rules.summary', { conditions: joined(r.match === 'all' ? 'conjunction' : 'disjunction', when), actions: then }) : t('settings.rules.summaryAlways', { actions: then });
}
const isNew = (r: MailRule) => !ui.settings.rules.some((x) => x.id === r.id);
const holds = (r: MailRule) => r.conditions.some((c) => c.value.trim()) && r.actions.every((a) => !('folderId' in a) || a.folderId > 0);
const clean = (r: MailRule): MailRule => {
  const conditions = r.conditions.filter((c) => c.value.trim());
  return own({ ...r, name: r.name.trim() || conditions.map((c) => c.value.trim()).join(', '), conditions });
};
let editing: string | null = null;

function which(from: HTMLElement, r: MailRule, labels: boolean, put: (id: number) => void) {
  const all = shelvesOf(r, labels);
  const items: Item[] = accounts.filter((a) => all.some((f) => f.accountId === a.real.id)).flatMap((a) => [
    ...(mail.multiAccount && !r.accountId ? [{ label: a.name, head: sign(a.id, 12) }] : []),
    ...all.filter((f) => f.accountId === a.real.id).map((f): Item => ({ label: called(f), icon: labels ? I.tagged : I.folder, also: a.name, does: () => put(f.id) })),
  ]);
  if (!items.length) items.push({ label: t(labels ? 'settings.rules.noLabels' : 'settings.rules.noFolders'), icon: I.info });
  menu(from, items, { w: 250, align: 'start', way: ['down', 'up'], ...(all.length > 9 ? { find: { holder: t('common.search') } } : {}) });
}
function rule(first: MailRule): HTMLElement {
  let r = own(first);
  const fresh = isNew(r);
  const on = editing === r.id;
  const says = h('small', null, summary(r));
  const name = h('b', null, r.name || t('settings.rules.new'));
  const again = (f: () => void) => folds.change(() => (f(), el.replaceWith(rule(r))));
  /** What is changed about one that holds already holds at once. */
  const put = (to: Partial<MailRule>) => {
    r = { ...r, ...to };
    says.textContent = summary(r);
    if (!fresh && holds(r)) ui.set('rules', ui.settings.rules.map((x) => (x.id === r.id ? clean(r) : x)));
    save.disabled = !holds(r);
  };
  const run = { also: false };
  const save = press(t('settings.rules.save'), () => {
    const x = clean(r);
    ui.set('rules', [...ui.settings.rules, x]);
    folds.change(() => ((editing = null), el.replaceWith(rule(x))));
    if (run.also && runsOnExisting(x)) void runRule(x);
  }, '.push');
  save.disabled = !holds(r);
  const conditions = () => h('div.rule-lines', { 'data-parts': '' }, r.conditions.map((c, i) => h('div.rule-line', null,
    picks(t('settings.rules.field'), FIELDS.map(([v, k]) => [v, t(k)] as const), c.field, (field) => put({ conditions: r.conditions.with(i, { ...r.conditions[i], field }) })),
    picks(t('settings.rules.comparison'), OPS.map(([v, k]) => [v, t(k)] as const), c.op, (op) => put({ conditions: r.conditions.with(i, { ...r.conditions[i], op }) })),
    (() => {
      const el = words(t('settings.rules.value'), c.value, t(c.field === 'subject' ? 'settings.rules.subjectPlaceholder' : 'settings.rules.addressPlaceholder'), (value) => put({ conditions: r.conditions.with(i, { ...r.conditions[i], value }) }));
      // Whoever goes from here to the button has said all of it.
      if (fresh) el.addEventListener('input', () => put({ conditions: r.conditions.with(i, { ...r.conditions[i], value: el.value }) }));
      return el;
    })(),
    r.conditions.length > 1 ? small(I.close, t('settings.rules.removeCondition'), () => again(() => put({ conditions: r.conditions.toSpliced(i, 1) }))) : null)));
  const actions = () => h('div.rule-lines', { 'data-parts': '' }, r.actions.map((a, i) => {
    const to = 'folderId' in a ? h('button.soft.picks-one', { type: 'button', 'aria-haspopup': 'menu', 'data-to': i, onclick: () => which(to!, r, a.kind === 'label', (folderId) => again(() => put({ actions: r.actions.with(i, { kind: a.kind, folderId } as RuleAction) }))) }, h('span', null, a.folderId ? folderName(r, a.folderId) : t(a.kind === 'label' ? 'settings.rules.labelTarget' : 'mailbox.folder')), h('i', { html: I.down })) : null;
    return h('div.rule-line', null,
      picks<RuleAction['kind']>(t('settings.rules.action'), ACTIONS.map(([v, k]) => [v, t(k)] as const), a.kind, (kind) => {
        const where = kind === 'move' || kind === 'label';
        again(() => put({ actions: r.actions.with(i, (where ? { kind, folderId: 0 } : { kind }) as RuleAction) }));
        // Into which one is the very next thing one is asked.
        if (where) after(calm() ? 0 : 140, () => document.querySelector<HTMLElement>(`[data-rule="${CSS.escape(r.id)}"] .rule-line [data-to="${i}"]`)?.click());
      }),
      to,
      r.actions.length > 1 ? small(I.close, t('settings.rules.removeAction'), () => again(() => put({ actions: r.actions.toSpliced(i, 1) }))) : null);
  }));
  const inside = () => h('div.law-more', { 'data-parts': '' },
    row(t('settings.rules.name'), '', words(t('settings.rules.name'), r.name, t('settings.rules.namePlaceholder'), (s) => (put({ name: s }), (name.textContent = s)), { empty: true })),
    accounts.length > 1 ? row(t('settings.rules.account'), '', picks<number | null>(t('settings.rules.account'), [[null, t('settings.rules.allAccounts')], ...accounts.map((a) => [a.real.id, a.name] as const)], r.accountId, (accountId) => again(() => put({ accountId, actions: r.actions.map((a) => ('folderId' in a && accountId !== null && mail.folderById.get(a.folderId)?.accountId !== accountId ? { ...a, folderId: 0 } : a)) })))) : null,
    h('p.rule-says', null, tParts('settings.rules.matchSentence').map((x) => (typeof x === 'string' ? x : picks<'all' | 'any'>(t('settings.rules.match'), [['all', t('settings.rules.matchAll')], ['any', t('settings.rules.matchAny')]], r.match, (match) => put({ match }))))),
    conditions(),
    link(I.plus, t('settings.rules.addCondition'), () => again(() => put({ conditions: [...r.conditions, { field: 'subject', op: 'contains', value: '' }] }))),
    h('p.rule-says', null, t('settings.rules.then')),
    actions(),
    link(I.plus, t('settings.rules.addAction'), () => again(() => put({ actions: [...r.actions, { kind: 'read' }] }))),
    bool(t('look.set.stops'), t('look.set.stopsText'), r.stop, (stop) => put({ stop })),
    fresh ? bool(t('rules.applyExisting'), '', false, (v) => (run.also = v)) : null,
    fresh
      ? h('div.two', null, press(t('common.cancel'), () => folds.change(() => ((editing = null), el.remove()))), save)
      : h('div.acc-ends', null,
          runsOnExisting(r) ? link(I.again, t('rules.runNowTitle'), () => void runRule(clean(r))) : null,
          link(I.trash, t('common.delete'), () => {
            const all = ui.settings.rules;
            const i = all.findIndex((x) => x.id === r.id);
            const next = el.nextElementSibling;
            const into = el.parentElement!;
            ui.set('rules', all.filter((x) => x.id !== r.id));
            editing = null;
            folds.change(() => el.remove());
            app.did('rule', () => t('look.set.gone', { name: r.name }), () => {
              ui.set('rules', ui.settings.rules.toSpliced(Math.max(0, i), 0, clean(r)));
              if (into.isConnected) folds.change(() => into.insertBefore(rule(r), next?.parentElement === into ? next : null));
            });
          })));
  const moves = (by: number) => {
    // Those that are made of what one has said stay where they are.
    const mine = ui.settings.rules.filter((x) => !SAID.includes(x.id));
    const i = mine.findIndex((x) => x.id === r.id);
    const other = mine[i + by];
    if (!other) return;
    ui.set('rules', ui.settings.rules.map((x) => (x.id === r.id ? other : x.id === other.id ? clean(r) : x)));
    const to = by < 0 ? el.previousElementSibling : el.nextElementSibling;
    if (to) folds.change(() => (by < 0 ? to.before(el) : to.after(el)));
  };
  const at = () => { const mine = ui.settings.rules.filter((x) => !SAID.includes(x.id)); return [mine.findIndex((x) => x.id === r.id), mine.length]; };
  const more: HTMLElement = small(I.more, t('common.more'), () => {
    const [i, n] = at();
    menu(more, [
      ...(i > 0 ? [{ label: t('settings.rules.moveUp'), icon: I.up, does: () => moves(-1) }] : []),
      ...(i < n - 1 ? [{ label: t('settings.rules.moveDown'), icon: I.down, does: () => moves(1) }] : []),
      ...(runsOnExisting(r) ? [{ label: t('rules.runNow'), icon: I.again, does: () => void runRule(clean(r)) }] : []),
    ], { w: 210, align: 'end' });
  });
  const knob = toggle(r.enabled, (enabled) => (put({ enabled }), el.classList.toggle('off', !enabled)), t('settings.rules.enabled'));
  const el: HTMLElement = h(`div.law${on ? '.on' : ''}${r.enabled ? '' : '.off'}`, { 'data-parts': '', 'data-rule': r.id },
    h('div.law-head', null,
      h('button.law-name', { type: 'button', 'aria-expanded': String(on), onclick: () => !fresh && folds.change(() => ((editing = on ? null : r.id), el.replaceWith(rule(own(ui.settings.rules.find((x) => x.id === r.id) ?? r))))) }, name, on ? null : says),
      fresh ? null : at()[1] > 1 || runsOnExisting(r) ? more : null, fresh ? null : knob),
    on ? inside() : null);
  return el;
}
const blank = (): MailRule => ({ id: crypto.randomUUID(), name: '', enabled: true, accountId: null, match: 'all', conditions: [{ field: 'from', op: 'contains', value: '' }], actions: [{ kind: 'archive' }], stop: false });

export function senders(news: () => void) {
  const some = told();
  const draft = ui.rulesDraft;
  ui.rulesDraft = null;
  const all = h('div.laws', { 'data-parts': '' });
  const begins = (r: MailRule) => {
    editing = r.id;
    const el = rule(r);
    folds.change(() => (all.querySelectorAll('.law.on').forEach((x) => x.replaceWith(rule(ui.settings.rules.find((y) => y.id === (x as HTMLElement).dataset.rule) ?? r))), all.append(el)));
    setTimeout(() => (sight(el), el.querySelector<HTMLInputElement>('.rule-line input')?.focus({ preventScroll: true })), 60);
  };
  editing = null;
  all.append(...ui.settings.rules.filter((r) => !SAID.includes(r.id)).map((r) => rule(own(r))));
  if (draft) setTimeout(() => begins({ ...own(draft), id: draft.id || crypto.randomUUID() }), 80);
  const people_ = h('div', { 'data-parts': '' });
  const fill = () => people_.replaceChildren(...(everybody ? some : some.slice(0, MOST)).map(sender), ...(some.length > MOST && !everybody ? [link(I.down, t('look.set.all', { count: some.length }), () => folds.change(() => ((everybody = true), fill())))] : []));
  everybody = false;
  fill();
  return [
    title(t('look.set.senders')),
    lead(t(app.at.phone ? 'look.said.howPhone' : 'look.said.how')),
    row(t('look.news.title'), t('look.news.text'), press(t('look.news.open'), news)),
    part(t('vip.settingsTitle'), important()),
    some.length ? part(t('look.said.told'), people_) : null,
    part(t('settings.tab.rules'), h('p.hint.of-part', null, t('settings.rules.desc')), all, link(I.plus, t('settings.rules.new'), () => begins(blank()))),
  ];
}
/** Something was said about somebody in the card that is open here. */
export function heard() {
  for (const el of sheet.inner.querySelectorAll<HTMLElement>('.of-sender')) {
    const s = sentence(el.dataset.email!);
    const says = el.querySelector('small')!;
    if (says.textContent !== s) says.textContent = s;
  }
}
