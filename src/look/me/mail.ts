// How one reads and how one writes: what waits where, what happens after it, and the words one needs again and again.
import { api } from '../../lib/api';
import type { Identity } from '../../lib/api/types';
import { mail } from '../../lib/stores/mail.svelte';
import { errorMessage, toasts } from '../../lib/stores/toasts.svelte';
import { ui, type Template } from '../../lib/stores/ui.svelte';
import * as app from '../app';
import { after } from '../kit/clock';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { sign } from '../kit/lens';
import { sight } from '../kit/sight';
import * as boxes from '../mail/boxes';
import { Pen } from '../mail/pen';
import { set } from '../set';
import { t } from '../world';
import { bool, folds, gone, link, one, part, press, row, small, title, words } from './kit';

export function reading() {
  const s = ui.settings;
  return [
    title(t('look.set.reading')),
    bool(t('look.set.bundles'), t('look.set.bundlesText'), s.splitInbox, (v) => (set.bundles = v)),
    bool(t('view.groupConversations'), t('settings.appearance.groupConversationsDesc'), s.conversationView, (v) => (ui.set('conversationView', v), boxes.renew())),
    one(t('settings.general.markRead'), t('settings.general.markReadDesc'), [
      [0, t('settings.general.markReadImmediately')],
      [600, t('settings.general.markReadAfterMoment')],
      [3000, t('settings.general.markReadAfterSeconds', { count: 3 })],
      [-1, t('settings.general.markReadNever')],
    ], s.markReadDelayMs, (v) => ui.set('markReadDelayMs', v)),
    one<'next' | 'list'>(t('look.set.after'), t('look.set.afterText'), [['next', t('look.set.afterNext')], ['list', t('look.set.afterList')]], s.afterMove, (v) => ui.set('afterMove', v)),
    one<'archive' | 'trash'>(t('look.set.left'), t('look.set.leftText'), [['archive', t('mailbox.archive')], ['trash', t('common.delete')]], set.left, (v) => (set.left = v)),
    bool(t('settings.appearance.darkEmails'), t('settings.appearance.darkEmailsDesc'), s.darkEmails, (v) => ui.set('darkEmails', v)),
  ];
}

// ---------- Writing ----------

/** A small sheet of its own that is kept as soon as one leaves it. */
function sheetOf(hint: string, html: string, keeps: (html: string) => void) {
  let was = html;
  const pen: Pen = new Pen({
    hint: () => hint, change: () => {}, send: () => {}, files: (f) => pen.pictures(f),
    leave: () => (document.activeElement as HTMLElement | null)?.blur(),
    focus: (on) => {
      if (on) return;
      const now = pen.some ? pen.editor.getHTML() : '';
      if (now !== was) (was = now), keeps(now);
    },
  });
  pen.el.classList.add('signs-with');
  pen.begin(html);
  // Reading it into the page may have written it a little differently. That is no change.
  was = pen.some ? pen.editor.getHTML() : '';
  return pen;
}
function signature(i: Identity) {
  const pen = sheetOf(t('look.set.noSignature'), i.signature ?? '', (html) => {
    const now = mail.identities.find((x) => x.id === i.id) ?? i;
    api.saveIdentity({ ...now, signature: html || null }).then(() => mail.loadAccounts(), (e) => toasts.error(errorMessage(e)));
  });
  return h('div.sig', null, sign(String(i.accountId), 16), h('div', null, h('small', null, i.email), pen.el));
}
/** Words one needs again and again. They are written where they stand. */
function template(x: Template): HTMLElement {
  const put = (to: Partial<Template>) => {
    Object.assign(x, to);
    const all = ui.settings.templates;
    ui.set('templates', all.some((y) => y.id === x.id) ? all.map((y) => (y.id === x.id ? { ...x } : y)) : [...all, { ...x }]);
  };
  const name = words(t('settings.templates.name'), x.name, t('settings.templates.namePlaceholder'), (s) => put({ name: s }));
  const subject = words(t('settings.templates.subject'), x.subject, t('settings.templates.subject'), (s) => put({ subject: s }), { empty: true });
  subject.className = 'about-it';
  const pen = sheetOf(t('settings.templates.messagePlaceholder'), x.html, (html) => put({ html, ...(x.name ? {} : { name: pen.editor.getText().trim().slice(0, 40) }) }));
  const el: HTMLElement = h('div.sig.text-one', null, h('i', { html: I.rows }), h('div', null, name, subject, pen.el), small(I.close, t('common.delete'), () => {
    const all = ui.settings.templates;
    const i = all.findIndex((y) => y.id === x.id);
    ui.set('templates', all.filter((y) => y.id !== x.id));
    gone(el, () => t('look.set.gone', { name: x.name || t('settings.tab.templates') }), () => ui.set('templates', ui.settings.templates.toSpliced(Math.max(0, i), 0, { ...x })));
  }));
  return el;
}
/** On a Mac nobody but the apps themselves can say which one links to addresses open in. */
function links() {
  const holder = h('div', { 'data-parts': '' });
  const fill = (change = (f: () => void) => f()) => api.mailLinks!.get().then(({ ours, app: other }) => change(() => holder.replaceChildren(
    row(t('settings.mailLinks.title'), t(ours ? 'settings.mailLinks.ours' : other ? 'settings.mailLinks.other' : 'settings.mailLinks.none', { app: other ?? '' }), ours ? null : press(t('settings.mailLinks.take'), () => void api.mailLinks!.take().catch(() => {}).then(() => fill()))),
  )), () => {});
  void fill((f) => folds.change(f));
  return holder;
}
export function writing() {
  const s = ui.settings;
  const own = [...mail.identities].sort((a, b) => a.accountId - b.accountId || +b.isDefault - +a.isDefault);
  const add: HTMLElement = link(I.plus, t('settings.templates.new'), () => {
    const el = template({ id: crypto.randomUUID(), name: '', subject: '', html: '' });
    folds.change(() => add.before(el));
    el.querySelector('input')!.focus({ preventScroll: true });
  });
  return [
    title(t('look.set.writing')),
    one(t('settings.general.undoSend'), t('settings.general.undoSendDesc'), [[0, t('common.off')], ...[5, 10, 20, 30].map((n) => [n, t('settings.general.undoSendSeconds', { count: n })] as const)], s.undoSendSeconds, (v) => (set.undo = v)),
    one<'reply' | 'replyAll'>(t('settings.general.defaultReply'), app.at.phone ? '' : t('settings.general.defaultReplyDesc', { key: 'R' }), [['reply', t('settings.general.reply')], ['replyAll', t('settings.general.replyAll')]], s.defaultReply, (v) => ui.set('defaultReply', v)),
    bool(t('settings.general.sendAndArchive'), t('settings.general.sendAndArchiveDesc'), s.sendAndArchive, (v) => (set.auto = v)),
    __TARGET__ === 'web' && 'registerProtocolHandler' in navigator && !app.at.phone
      ? row(t('cloud.mailto.title'), t('cloud.mailto.desc'), press(t('cloud.mailto.set'), () => {
          try {
            navigator.registerProtocolHandler('mailto', `${location.origin}/?mailto=%s`);
          } catch {
            toasts.error(t('look.set.notHere'));
          }
        }))
      : null,
    api.mailLinks ? links() : null,
    part(t('settings.tab.signatures'), own.map(signature)),
    part(t('settings.tab.templates'), s.templates.map((x) => template({ ...x })), add),
  ];
}
/** One of the templates, or the first line for a new one, stands where one sees it. */
export const at = (id: 'templates' | 'signatures') => after(60, () => sight(document.querySelector(id === 'templates' ? '.sets .text-one, .sets .part:last-of-type' : '.sets .sig'), 'middle'));
