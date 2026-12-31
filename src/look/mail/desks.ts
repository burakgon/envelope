// Where a letter lies that one writes: in the line below the one it answers, on the sheet, or behind the button until one
// goes on with it. The app keeps all of them in one list, and what lies where follows from that list alone.
import { api } from '../../lib/api';
import type { DraftInput, ToastStep } from '../../lib/api/types';
import { compose, type ComposerState } from '../../lib/stores/compose.svelte';
import { coming } from '../../lib/utils/ahead';
import * as app from '../app';
import { menu } from '../kit/card';
import { I } from '../kit/icons';
import { net } from '../net';
import { brief, listed, people, person, t, when, type Id, type Letter } from '../world';
import * as boxes from './boxes';
import { bare, tripOf } from './desk';
import { home, reply } from './reply';
import { writer } from './write';

const { page, list } = app;

// ---------- Which one lies where ----------

/** Those that were put away and wait until one goes on with them. */
const waiting = () => compose.list.filter((c) => !c.inline && c.minimized);
/** Something in the list is another one than before. */
export function arrange() {
  reply.looks();
  for (const c of compose.list) {
    if (c.key === reply.c?.key) continue;
    if (reply.wants(c)) reply.takes(c);
    // Its line isn't there any more.
    else if (c.inline) c.inline = false;
  }
  writer.takes(compose.list.filter((c) => !c.inline && !c.minimized).at(-1) ?? null);
  tells();
}
writer.goesHome = (c) => !!page.letter && home.get(c.key) === page.letter && app.open.to > 0 && !app.other && !reply.c && (reply.takes(c), true);
/** What is new comes from the account one looks through, or from that of the letter one is reading. */
compose.through = () => (app.lens ? +app.lens : app.open.to && !app.other && page.letter?.to ? +page.letter.to : null);

/** The button says whether something waits behind it. */
const word = app.write.lastElementChild!;
function tells() {
  const some = writer.on ? [] : waiting();
  app.write.classList.toggle('draft', some.length > 0);
  const says = t(some.length ? 'common.continue' : 'aiCompose.write');
  if (word.textContent !== says) (word.textContent = says), app.write.setAttribute('aria-label', says);
}
writer.onturn = tells;
const says = (c: ComposerState) => {
  const all = [...c.data.to, ...c.data.cc, ...c.data.bcc].map((a) => person(a));
  return { who: all[0] ?? null, name: all.length ? listed(all.slice(0, 2).map(brief)) : t('composer.titleNewMessage'), about: bare(c.data.subject) || t('common.noSubject') };
};
const goesOn = (c: ComposerState) => void ((c.minimized = false), c.focus++);
app.write.addEventListener('click', () => {
  if (writer.on) return writer.puts();
  const some = waiting();
  if (!some.length) return void compose.new();
  // One that waits is gone on with at once. If there are more, one says which.
  menu(app.write, [
    ...some.toReversed().map((c) => ({ label: says(c).name, hint: says(c).about.slice(0, 30), icon: I.pen, does: () => goesOn(c) })),
    { label: t('look.write.another'), hint: 'C', icon: I.plus, line: true, does: () => void compose.new() },
  ], { w: 300, align: 'end' });
});

// ---------- What was sent ----------

/** The last one that went out, and all that belongs to taking it back. */
let last: { id: string; d: DraftInput; name: string; words: string; backs: (() => void)[] } | null = null;
const same = (a: DraftInput, b: DraftInput) => a.html === b.html && a.subject === b.subject;
/** What is said once a letter goes out. `back`: the app takes it back. */
export function told(id: number, step: Extract<ToastStep, { kind: 'send' }>, back: () => void) {
  const d = step.data;
  const trip = tripOf(d);
  trip?.sent?.(step.outboxId);
  const all = [...d.to, ...d.cc, ...d.bcc].map((a) => brief(person(a)));
  const name = all.length > 2 ? t('look.write.toMany', { name: all[0], count: all.length - 1 }) : listed(all);
  const words = trip?.w ? t('look.done.goes', { when: when(trip.w.day, trip.w.min) }) : t(net.on ? 'look.write.going' : 'look.write.waits', { name });
  const it = (last = { id: `sent${id}`, d, name, words, backs: [] as (() => void)[] });
  app.did(it.id, () => it.words, () => (it.backs.forEach((f) => f()), back()));
}
/** Whoever has it so in the settings puts away what is answered along with sending. It is one deed. */
compose.putAway = (d) => {
  const m = d.replyToMessageId;
  if (m == null) return true;
  const l = tripOf(d)?.line ?? (page.letter?.messages?.some((x) => x.id === m) ? page.letter : null);
  const r = l && list.rows.find((x) => x.letter === l && !x.gone);
  if (!l || !r) return false;
  if (l.box === 'archive' || l.box === 'trash' || l.box === 'spam') return true;
  const back = app.within(() => app.archive(r, 'archive'));
  if (!last || !same(last.d, d)) return true;
  last.backs.push(back);
  if (!tripOf(d)?.w) app.toast.say(last.id, () => (last!.words = t('look.write.archived', { name: last!.name })));
  return true;
};

// ---------- What begins one ----------

/** The letter is open, and its line is there. */
async function reads(l: Letter): Promise<boolean> {
  if (page.letter !== l || !app.open.to || app.other) {
    const r = list.rows.find((x) => x.letter === l && !x.gone);
    if (!r) return false;
    app.show(r);
  }
  if (!l.messages) await boxes.read(l);
  return page.letter === l;
}
const lastOf = async (l: Letter) => {
  if (!l.messages) await boxes.read(l);
  return l.messages?.findLast((x) => !x.flags.draft) ?? null;
};
export const answers = {
  /** `all`: everybody who has it, or only whoever wrote it. `m`: a certain message of it. The letter may have to open
      first: what is typed until its line is there goes into it. */
  reply: (l: Letter, all: boolean | null = null, m: number | null = null) => coming(async () => {
    if (await reads(l)) return reply.begin(all, l.messages?.find((x) => x.id === m) ?? null);
    const it = await lastOf(l);
    const at = l.messages?.find((x) => x.id === m) ?? it;
    if (at) await compose.reply(at, all ? 'replyAll' : 'reply');
  }),
  /** It asks for a time, and one has a better one. */
  other: async (l: Letter) => void ((await reads(l)) && reply.other()),
  forward: (l: Letter, m: number | null = null) => coming(async () => {
    const it = l.messages?.find((x) => x.id === m) ?? (await lastOf(l));
    if (it) await compose.reply(it, 'forward');
  }),
  attach: async (l: Letter) => {
    const it = await lastOf(l);
    if (it) compose.forwardAsAttachment(it);
  },
  write: (to: Id) => answers.to([to]),
  to: (to: Id[], subject = '') => void compose.new({ to: to.filter((x) => people[x]?.mail).map((x) => ({ name: people[x].name === people[x].mail ? null : people[x].name, email: people[x].mail })), subject }),
};
/** Something one has begun, or that hasn't gone out yet: one goes on writing. */
async function goes(l: Letter) {
  if (l.outbox) {
    const id = await api.cancelSend(l.outbox.id).catch(() => null);
    if (id === null) return void app.toast.say('sent', () => t('outbox.alreadySent'), false, 2600);
    return compose.openDraft(id);
  }
  if (l.row.localDraftId != null) return compose.openDraft(l.row.localDraftId);
  if (!l.messages) await boxes.read(l);
  const draft = () => l.messages?.findLast((x) => x.flags.draft);
  const m = draft();
  if (m && (await compose.editMessage(m, true))) return;
  // With every save its copy at the mail server is another one, and this was the one before.
  await boxes.anew(l);
  const now = draft();
  if (now) await compose.editMessage(now);
}
app.drafted((l) => void coming(() => goes(l)));
reply.onforward = (l) => void answers.forward(l);
page.ondraft = (m) => void coming(() => compose.editMessage(m));
// What one has begun to answer is kept where one shuts the letter, too.
app.onfold.push(() => reply.leave());
export { reply, writer };
