// What the keys and the fingers can do, and what this is.
import { api } from '../../lib/api';
import type { MessageKey } from '../../lib/i18n';
import { toasts } from '../../lib/stores/toasts.svelte';
import { ui } from '../../lib/stores/ui.svelte';
import { updates } from '../../lib/stores/updates.svelte';
import { versions } from '../../lib/utils/changelog';
import { dateFormat } from '../../lib/utils/format';
import { at } from '../app';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { sight } from '../kit/sight';
import { Sky } from '../kit/sky';
import { prose, watch } from '../real/borrow.svelte';
import { accounts, t } from '../world';
import { bool, folds, hint, link, opens, part, press, row, title } from './kit';

const KEYS: Record<string, MessageKey> = { Ctrl: 'keys.ctrl', Shift: 'keys.shift', Enter: 'keys.enter', Esc: 'keys.esc', Delete: 'keys.delete', Space: 'tasks.keySpace', PageUp: 'keys.pageUp', PageDown: 'keys.pageDown', Home: 'keys.home', End: 'keys.end' };
/** Everything without the mouse. */
export function keys() {
  const all: [string, [string, string][]][] = [
    [t('shortcuts.groupActions'), [
      ['E', t('shortcuts.archive')], ['H', t('look.later')], ['S', t('shortcuts.star')], ['U', t('shortcuts.markReadUnread')], ['T', t('tasks.shortcuts.addToTasks')], ['V', t('shortcuts.moveToFolder')], ['L', t('shortcuts.labelGmail')],
      ['M', t('shortcuts.mute')], ['!', t('shortcuts.reportSpam')], ['#', t('common.delete')], ['X', t('shortcuts.selectConversation')], ['Ctrl A', t('shortcuts.selectAll')], ['Z', t('common.undo')], ['.', t('shortcuts.conversationMenu')],
    ]],
    [t('shortcuts.groupNavigation'), [
      ['J K', t('shortcuts.nextPreviousConversation')], ['Enter', t('shortcuts.openConversation')], ...(api.platform === 'web' ? [] : [['Shift Enter', t('view.openInWindow')] as [string, string]]), ['Esc', t('look.set.stepBack')], ['/', t('common.search')], ['F', t('threadList.filter')],
      ['G I', t('shortcuts.goToInbox')], ['G L', t('look.later')], ['G S', t('shortcuts.goToStarred')], ['G T', t('shortcuts.goToSent')], ['G D', t('shortcuts.goToDrafts')], ['G O', t('sidebar.folders')], ['G C', t('shortcuts.openCalendar')], ['G K', t('tasks.shortcuts.openTasks')], ['G P', t('shortcuts.openContacts')],
      ['Tab', t('look.set.mailAndCalendar')], [',', t('settings.title')],
    ]],
    [t('shortcuts.groupReading'), [
      ['Space', t('shortcuts.scrollDown')], ['Home End', t('shortcuts.topBottom')], ['N P', t('shortcuts.nextPreviousMessage')], [';', t('shortcuts.expandAll')], ['- +', t('look.set.squeeze')], ['Ctrl P', t('message.print')],
    ]],
    [t('shortcuts.groupWriting'), [
      ['C', t('shortcuts.newMessage')], ['R', t('shortcuts.reply')], ['A', t('shortcuts.replyAll')], ['F', t('shortcuts.forward')], ['Ctrl Enter', t('common.send')], ['Ctrl K', t('shortcuts.insertLink')], ['Ctrl B', t('composer.formatting')],
    ]],
    [t('shortcuts.groupCalendar'), [
      ['D', t('look.cal.three')], ['W', t('calendar.view.week')], ['M', t('calendar.view.month')], ['A', t('calendar.view.agenda')], ['T', t('shortcuts.jumpToToday')], ['J K', t('shortcuts.nextPreviousPeriod')], ['C', t('shortcuts.newEvent')],
    ]],
    [t('tasks.shortcuts.group'), [
      ['N', t('tasks.shortcuts.newTask')], ['Space', t('tasks.shortcuts.complete')], ['S', t('tasks.shortcuts.important')], ['Alt ↑ ↓', t('tasks.shortcuts.move')],
    ]],
    ...(accounts.length > 1 ? [[t('settings.tab.accounts'), [['1', t('settings.rules.allAccounts')], ...accounts.slice(0, 8).map((a, i) => [String(i + 2), a.name] as [string, string])]] as [string, [string, string][]]] : []),
  ];
  return [title(t('settings.tab.shortcuts')), ...all.map(([name, some]) => part(name, h('dl.keys', null, some.flatMap(([k, v]) => [h('dt', null, k.split(' ').map((x) => h('kbd', null, KEYS[x] ? t(KEYS[x]) : x))), h('dd', null, v)]))))];
}

let art: Sky | null = null;
let off = () => {};
/** Whoever asks what is new wants to read it, not to look for it on this page. */
let asked = false;
export const reads = () => void (asked = true);
export function about() {
  art?.end();
  off();
  art = new Sky(t('look.set.sky'));
  const version = h('small');
  const holder = h('div', { 'data-parts': '' });
  const news = h('div', { 'data-parts': '' });
  let self = false;
  void api.info().then((i) => ((version.textContent = i.version), (self = !!i.updatesItself), fill()));
  const day = (d: string | null) => (d ? dateFormat({ year: 'numeric', month: 'long', day: 'numeric', timeZone: 'UTC' }).format(new Date(d)) : '');
  const notes = (text: string) => {
    const el = h('div.of-version', { lang: 'en' });
    prose(el, () => {}).say(text, false);
    return el;
  };
  function fill() {
    if (api.platform === 'web' || at.phone) return holder.replaceChildren();
    const u = updates.available;
    const does = u && !u.refused ? press(updates.label(u), () => void updates.act(u), '.push') : press(t('updates.checkNow'), () => void updates.check());
    does.classList.toggle('busy', updates.checking || updates.coming);
    holder.replaceChildren(
      row(u ? t(u.installed ? 'updates.ready' : 'updates.available', { version: u.version }) : t('updates.upToDate'), u?.refused ? t('updates.refused', { version: u.version }) : '', does),
      bool(t(self ? 'updates.keep' : 'updates.check'), t(self ? 'updates.keepDesc' : 'updates.checkDesc'), ui.settings.checkUpdates, (v) => ui.set('checkUpdates', v)));
  }
  const stop = watch(() => {
    void [updates.available, updates.checking, updates.coming, updates.part];
    if (holder.isConnected || !holder.childElementCount) fill();
  });
  off = () => stop();
  // What has changed since, the newest one first.
  void import('../../../CHANGELOG.md?raw').then(({ default: file }) => {
    const [first, ...earlier] = versions(file);
    let n = 0;
    const more = h('div.adds', null, link(I.down, t('updates.earlier'), () => folds.change(() => {
      more.before(...earlier.slice(n, (n += 8)).map((v) => opens(null, v.version, day(v.date), () => [notes(v.text)])));
      if (n >= earlier.length) more.remove();
    })));
    const newest = opens(null, t('updates.news'), day(first.date), () => [notes(first.text)]);
    news.replaceChildren(newest, more);
    if (asked) newest.turn(true), sight(newest, 'top');
    asked = false;
  }, () => toasts.error(t('updates.notesFailed')));
  return [
    h('div.of-sky', null, art.el),
    h('div.of-app', null, h('h1', null, 'Envelope'), version, h('p', null, t('settings.about.desc'))),
    holder, news,
    h('div.acc-ends', null,
      link(I.codes, t('cloud.about.source'), () => void api.openUrl('https://github.com/burakgon/envelope')),
      link(I.flag, t('settings.about.reportProblem'), () => void api.openUrl('https://github.com/burakgon/envelope/issues/new'))),
    hint(t('look.set.license')),
  ];
}
/** Nobody looks at it any more. */
export const leaves = () => {
  art?.end();
  art = null;
  off();
  off = () => {};
};
