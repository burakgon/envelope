// The stores of the app go on by themselves. What they hear is told to the window here.
import { untrack } from 'svelte';
import { api } from '../../lib/api';
import type { EngineEvent } from '../../lib/api/types';
import { t } from '../../lib/i18n';
import { health } from '../../lib/stores/accountHealth.svelte';
import { compose } from '../../lib/stores/compose.svelte';
import { dialogs } from '../../lib/stores/dialogs.svelte';
import { pgp } from '../../lib/stores/pgp.svelte';
import { linkStatus } from '../../lib/stores/linkStatus.svelte';
import { mail } from '../../lib/stores/mail.svelte';
import { toasts } from '../../lib/stores/toasts.svelte';
import { ui } from '../../lib/stores/ui.svelte';
import { updates } from '../../lib/stores/updates.svelte';
import { vips } from '../../lib/stores/vips.svelte';
import { install } from '../../lib/utils/install.svelte';
import { shorten } from '../../lib/utils/links';
import * as app from '../app';
import { anew } from '../alone';
import { explains } from '../install';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { asks } from '../kit/question';
import * as boxes from '../mail/boxes';
import { flying } from '../mail/desk';
import { says as calendars } from '../time/which';
import { heard as heard_, signs } from '../me';
import * as again from '../mail/again';
import { arrange, told } from '../mail/desks';
import { unlocks } from '../mail/lock';
import { List } from '../mail/list';
import { net, noNet, onnet } from '../net';
import { opened } from '../phone/mouth';
import { set } from '../set';
import { there } from '../start';
import type { Note } from '../time/book';
import { clock, dayOf, minOf, pass, people } from '../world';
import { syncAccounts } from './accounts';

const { book } = app.time;

/** Letters that come back, and those that go out by themselves, lie in the calendar at their hour. */
function rests() {
  book.rests(
    boxes.of('later').flatMap((l): Note[] => {
      const w = boxes.back.get(l);
      // It is on its way there, and one sees it.
      return w && !(l.goes && flying(w)) && !book.onway.has(`r${l.id}`) ? [{ id: `r${l.id}`, day: w.day, from: w.min, to: w.min + 25, title: people[l.who].name, who: [l.who], rest: l }] : [];
    }),
  );
}

/** In a window of its own only the one conversation in it can change. */
let asks_ = 0;
const soon = () => (window.clearTimeout(asks_), (asks_ = window.setTimeout(anew, 120)));
/** When one has looked for new mail last. */
let looked = Date.now();
/** Looks for new mail now, in every account. It is done when that is, or when it takes longer than anybody waits. */
export async function check() {
  if (!net.on) return void app.toast.say('new', () => t('look.lens.noNet'), false, 1900);
  await api.syncNow().catch(() => {});
  looked = Date.now();
  const busy = () => mail.accounts.some(({ sync: { state } }) => state === 'syncing' || state === 'connecting');
  for (let i = 0; i < 40 && (i < 2 || busy()); i++) await new Promise((r) => setTimeout(r, 120));
}

function heard(e: EngineEvent) {
  if (app.at.alone) return void (/^(?:mail|draft)Changed$|^newMail$|^followUpDue$/.test(e.type) ? soon() : e.type === 'calendarChanged' && book.calendars());
  if (e.type === 'mailChanged' || e.type === 'draftChanged' || e.type === 'followUpDue') boxes.renew();
  else if (e.type === 'newMail') {
    looked = Date.now();
    boxes.renew();
    const first = e.threads.find((x) => x.category === 'people') ?? e.threads[0];
    if (first) app.comes(boxes.letterOf(first));
  } else if (e.type === 'calendarChanged') void book.calendars().then(calendars);
  else if (e.type === 'tasksChanged') book.stale();
  else if (e.type === 'contactsChanged') void book.calendars().then(calendars);
}

/** In the demo: that it is one, and where the real one is. */
const HIDDEN = 'envelope.demo.banner';
function demo(): Parameters<typeof app.side.tells>[0] {
  if (__TARGET__ !== 'demo' || sessionStorage.getItem(HIDDEN) === 'hidden') return null;
  return {
    name: t('demo.title'), says: t('demo.body'), does: t('demo.download'), icon: I.fetch, part: null,
    go: () => void window.open('https://github.com/burakgon/envelope/releases/latest', '_blank', 'noopener'),
    away: () => (sessionStorage.setItem(HIDDEN, 'hidden'), app.side.tells(null)),
  };
}
/** What the rest of the app has to say, where this one says what was just done. */
function tells() {
  let last = 0;
  let said = '';
  $effect(() => {
    const x = toasts.items.at(-1);
    untrack(() => {
      if (!x) return void (last && (app.toast.shut(), (last = 0)));
      if (x.id === last && x.message === said) return;
      [last, said] = [x.id, x.message];
      const { action, message, duration, step, kind } = x;
      // Whoever takes back a letter sees it come back.
      if (message === t('compose.sendingCancelled')) return toasts.dismiss(x.id);
      if (step?.kind === 'send' && action) return told(x.id, step, action.run);
      if (action?.undo) app.did(`told${x.id}`, () => message, action.run);
      else app.toast.say(`told${x.id}`, () => message, false, duration || 864e5, action && [action.label, () => (toasts.dismiss(x.id), action.run())], duration || kind === 'progress' ? undefined : () => toasts.dismiss(x.id));
    });
  });
}

/** Where a link in a letter goes, before one follows it. */
function pill() {
  const el = h('div.follows', { role: 'status', 'aria-live': 'polite' });
  app.app.append(el);
  $effect(() => {
    const link = linkStatus.current;
    el.classList.toggle('on', !!link);
    if (!link) return;
    el.classList.toggle('lies', !!link.claimed);
    if (link.claimed) return void el.replaceChildren(h('i', { html: I.info }), h('span', null, h('b', null, t('mailFrame.linkElsewhere', { host: link.host ?? '', claimed: link.claimed })), h('small', null, shorten(link.href, 90))));
    const m = link.kind === 'web' ? /^(https?:\/\/)(?:[^@/]*@)?([^/:?#]+)(.*)$/i.exec(link.href) : null;
    const says = link.kind === 'mail' ? t('mailFrame.linkWriteTo', { address: link.href }) : link.kind === 'phone' ? t('mailFrame.linkCall', { number: link.href }) : link.kind === 'calendar' ? t('mailFrame.linkCalendar', { url: shorten(link.href, 70) }) : '';
    el.replaceChildren(h('i', { html: link.kind === 'mail' ? I.mail : link.kind === 'phone' ? I.phone : link.kind === 'calendar' ? I.days : I.link }), m ? h('span', null, h('em', null, m[1]), h('b', null, m[2]), h('em', null, shorten(m[3], 64))) : h('span', null, says || shorten(link.href)));
  });
}

/** From now on it goes by itself. Gives back how it ends. */
export function connect() {
  const off = [
    api.onEvent(heard),
    $effect.root(() => {
      tells();
      pill();
      $effect(() => {
        for (const c of compose.list) void [c.key, c.minimized, c.inline, c.focus, c.anew];
        untrack(arrange);
      });
      $effect(() => {
        const q = dialogs.current;
        untrack(() => asks(q));
      });
      $effect(() => {
        void pgp.ask;
        untrack(unlocks);
      });
      $effect(() => {
        // Whatever says how an account looks or what it is called.
        JSON.stringify([mail.accounts.map((a) => [a.id, a.email, a.label, a.name, a.sync, a.enabled, a.config, health.lacks(a)]), mail.identities, ui.settings.accountLooks]);
        untrack(() => {
          syncAccounts();
          app.side.lens.renew();
          app.side.renamed();
          app.count();
          app.wake();
          heard_('accounts');
          health.look();
          calendars();
          there();
        });
      });
      // A newer one is here: that stands at the bottom until one has it, or puts it away.
      $effect(() => {
        const r = updates.notice;
        const it = r && {
          name: `Envelope ${r.version}`, says: t(r.installed ? 'updates.ready' : 'updates.available', { version: r.version }), does: r.installs ? updates.label(r) : t('updates.whatsNew'), icon: r.installed ? I.again : I.fetch,
          part: updates.coming ? updates.part : null, go: () => void updates.act(r), away: () => void ui.set('dismissedUpdate', r.version),
        };
        untrack(() => app.side.tells(it ?? demo()));
      });
      $effect(() => {
        if (install.explaining) untrack(explains);
      });
      $effect(() => {
        const a = health.calendarsOf;
        untrack(() => signs(a));
      });
      $effect(() => {
        void [ui.settings.rules, ui.settings.trustedSenders];
        untrack(() => heard_('senders'));
      });
      let folders = mail.folders;
      $effect(() => {
        void [mail.outbox, vips.list];
        const other = mail.folders !== folders;
        folders = mail.folders;
        untrack(() => {
          if (app.at.alone) return;
          if (other || app.at.W) boxes.renew();
          // The folder one looks at was deleted.
          if (other && boxes.shelf.folder && !mail.folderById.has(boxes.shelf.folder.id)) app.box() === 'folder' ? app.go('inbox') : (boxes.shelf.folder = undefined);
        });
      });
      $effect(() => {
        List.dense(set.dense);
        List.bundles = set.bundles;
        app.toast.ms = set.undo * 1000 + 200;
        document.documentElement.toggleAttribute('data-plain', !set.lining);
        untrack(() => (app.at.alone || app.again(), app.wake()));
      });
      $effect(() => {
        void [ui.isDark, set.lining];
        untrack(() => (app.liquid.theme(), app.wake()));
      });
      $effect(() => {
        void [set.weeks, set.starts, set.zone, ui.settings.showDeclined];
        untrack(() => (app.time.zoned(), book.renew(), app.wake()));
      });
    }),
  ];
  app.oncount.push(rests);
  // Whoever hears the window instead of seeing it is told as well.
  const spoken = app.app.appendChild(h('div.unseen-says', { role: 'status' }));
  onnet(() => {
    spoken.textContent = net.away ? noNet() : '';
    if (net.away) app.count();
    if (!net.on) return;
    // What wasn't here can come now.
    boxes.renew();
    if (app.page.letter?.lacks) app.page.renew();
  });
  app.side.lens.oncheck = () => void check();
  opened(check);
  again.looks(check);
  app.side.lens.looked = () => (dayOf(looked) ? '' : clock(minOf(looked)));
  void book.calendars().then(calendars);
  // The time goes on, and at midnight every day gets another number.
  let timer = 0;
  const minute = () => {
    const days = pass();
    if (days) {
      boxes.turnDay();
      book.shift(days);
      app.time.turnDay(days);
      app.side.turnDay();
      app.again();
    }
    app.wake();
    window.clearTimeout(timer);
    timer = window.setTimeout(minute, 60_040 - (Date.now() % 60_000));
  };
  minute();
  const back = () => document.hidden || minute();
  document.addEventListener('visibilitychange', back);
  return () => {
    for (const f of off) f();
    window.clearTimeout(timer);
    document.removeEventListener('visibilitychange', back);
  };
}
