// Whoever writes to many at once, the busiest first. One leaves them, or puts away what they have left behind.
import { api } from '../../lib/api';
import type { Subscription, UndoToken } from '../../lib/api/types';
import { dialogs } from '../../lib/stores/dialogs.svelte';
import { blockSender } from '../../lib/stores/rules.svelte';
import { ui } from '../../lib/stores/ui.svelte';
import { listDate } from '../../lib/utils/format';
import * as app from '../app';
import { menu } from '../kit/card';
import { h } from '../kit/dom';
import { face } from '../kit/face';
import { I } from '../kit/icons';
import * as boxes from '../mail/boxes';
import { person as about } from '../mail/more';
import { people, person, t } from '../world';
import { comes, folds, lead, many, opt, small, title, waits } from './kit';

const left = (s: Subscription) => ui.settings.unsubscribed[s.email] != null;
const leave = (s: Subscription, yes: boolean) => {
  const { [s.email]: _, ...rest } = ui.settings.unsubscribed;
  ui.set('unsubscribed', yes ? { ...rest, [s.email]: Date.now() } : rest);
};

export function news() {
  let all: Subscription[] = [];
  const holder = h('div', { 'data-parts': '' });
  /** Everything of theirs, as blocking them would take it. */
  const theirs = async (s: Subscription) => (await api.rules.fromSender(s.email, 100_000)).threadIds;
  const again = async () => {
    const now = new Map((await api.subscriptions()).map((s) => [s.email, s]));
    // Everybody stays where they are while one is at it.
    all = all.map((s) => now.get(s.email) ?? { ...s, conversations: 0, unread: 0, inInbox: 0 });
    for (const f of tells.values()) f();
    boxes.renew();
  };
  /** Something becomes of all they have sent, and it can come back. */
  const change = (el: HTMLElement, s: Subscription, act: (ids: number[]) => Promise<UndoToken[]>, says: (n: number) => string) => void waits(el, async () => {
    const ids = await theirs(s);
    const tokens = await act(ids);
    await again();
    app.did('news', () => says(ids.length), () => void (async () => {
      for (const x of tokens) await api.undo(x);
      await again();
    })());
  });
  const tells = new Map<string, () => void>();
  function row(first: Subscription) {
    const now = () => all.find((x) => x.email === first.email) ?? first;
    const id = person({ email: first.email, name: first.name });
    const name = first.name ?? first.email;
    const says = h('small');
    const does = h('div.of-news');
    const who = h('button.with-face', { type: 'button', onclick: () => about(id, who.firstElementChild as HTMLElement, null) }, face(id, 32), h('div', null, h('b', null, people[id].name), says));
    const more: HTMLElement = small(I.more, t('subscriptions.moreFor', { name }), () => {
      const s = now();
      menu(more, [
        { label: t('subscriptions.show'), icon: I.search, does: () => app.seek(`from:${s.email}`) },
        ...(s.inInbox ? [{ label: t('subscriptions.archiveAll', { count: s.inInbox }), icon: I.box, does: () => change(el, s, (ids) => api.archiveFromInbox(ids), () => t('subscriptions.archived', { count: s.inInbox, name })) }] : []),
        { label: t(left(s) ? 'look.news.again' : 'subscriptions.markDone'), icon: left(s) ? I.undo : I.tick, does: () => (leave(s, !left(s)), folds.change(tell)) },
        ...(s.conversations ? [{ label: t('subscriptions.deleteAll'), icon: I.trash, line: true, does: () => void dialogs.confirm({ title: t('subscriptions.deleteTitle', { name }), message: t('subscriptions.deleteMessage', { count: s.conversations }), confirmLabel: t('common.delete'), danger: true }).then((yes) => {
          if (yes) change(el, s, async (ids) => [await api.moveThreads(ids, null, { kind: 'trash' })], (count) => t('subscriptions.deleted', { count }));
        }) }] : []),
        { label: t('message.blockSender'), icon: I.shieldline, does: () => void blockSender({ email: s.email, name: s.name }).then(again) },
      ], { w: 290, align: 'end' });
    });
    const tell = () => {
      const s = now();
      says.textContent = [s.conversations ? t('subscriptions.count', { count: s.conversations }) : t('look.news.none'), s.unread ? t('subscriptions.unread', { count: s.unread }) : '', s.conversations ? listDate(s.lastDate) : ''].filter(Boolean).join(', ');
      does.replaceChildren(...[
        left(s) ? h('span.is-so', null, h('i', { html: I.tick }), t('message.unsubscribed'))
          : s.unsubscribeMessageId != null ? h('button.soft', { type: 'button', 'aria-label': t('subscriptions.unsubscribeFrom', { name }), onclick: () => void waits(el, async () => {
              // Whoever is led to a page still has to say it there.
              const done = await api.unsubscribe(s.unsubscribeMessageId!);
              if (done) leave(s, true), folds.change(tell);
              app.toast.say('news', () => (done ? t('subscriptions.unsubscribed', { name }) : t('message.unsubscribePageOpened')), false, 2800);
            }) }, t('message.unsubscribe'))
          : null,
        more,
      ].filter((x): x is HTMLElement => !!x));
    };
    const el = opt('.of-sender', null, who, does);
    tells.set(first.email, tell);
    tell();
    return el;
  }
  setTimeout(() => void comes(holder, async () => {
    const some = await api.subscriptions();
    // Those one has left already go last.
    all = [...some.filter((s) => !left(s)), ...some.filter(left)];
    return [many(t('subscriptions.search'), (q) => {
      const s = q.toLowerCase();
      return all.filter((x) => !s || x.email.includes(s) || (x.name ?? '').toLowerCase().includes(s));
    }, row, (q) => t(q ? 'subscriptions.noMatch' : 'subscriptions.none'), 40)];
  }));
  return [title(t('look.news.title')), lead(t('subscriptions.sub')), holder];
}
