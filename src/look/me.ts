// What is about oneself: the accounts, how everything looks, what may interrupt. Settings are a place like the others,
// with rows and a sheet. Everything one changes in here is changed at once.
import { api } from '../lib/api';
import type { Account as Real } from '../lib/api/types';
import type { MessageKey } from '../lib/i18n';
import { health } from '../lib/stores/accountHealth.svelte';
import { mail } from '../lib/stores/mail.svelte';
import * as app from './app';
import { menu } from './kit/card';
import { after, calm } from './kit/clock';
import { h, type Own } from './kit/dom';
import { I } from './kit/icons';
import { sight } from './kit/sight';
import { List, Row } from './mail/list';
import { glyph, others } from './mail/leads';
import { around } from './phone/around';
import { about, keys, leaves as nobody, reads } from './me/about';
import * as mine from './me/accounts';
import { assistant } from './me/assistant';
import { carry } from './me/carry';
import * as gone from './me/away';
import { cloud } from './me/cloud';
import { invite } from './me/invite';
import { sheet, stayed, type Piece } from './me/kit';
import { locks } from './me/locks';
import { looks, themes } from './me/looks';
import { at, reading, writing } from './me/mail';
import { begins as begins_, offered } from './install';
import { news } from './me/news';
import { privacy } from './me/privacy';
import * as said from './me/senders';
import { calendar, notices } from './me/time';
import { onsubscribe } from './time/which';
import type { Asked } from './me/join';
import { first } from './start';
import { does } from './time/note';
import { accounts, t } from './world';

const { list, side } = app;

// ---------- The pages ----------

interface Page {
  id: string; name: string; icon: Own; sub: string; fill: () => (Piece | Piece[])[];
  /** What one finds it by: the names of what is in there, and words of English for every language. */ finds: MessageKey[]; words: string;
  /** Which part of the settings begins with it. */ begins?: string;
}
/** Whether one may invite others, as the server has said it last. It is asked when the settings open: it may say something else by now. */
let invites: boolean | undefined;
const may = () => invites ?? !!api.cloud?.known().user.mayInvite;
const pages = (): Page[] => [
  { id: 'accounts', name: t('settings.tab.accounts'), icon: I.letter, sub: t('look.set.accountsText'), fill: mine.all, begins: t('look.set.you'), finds: ['look.set.addresses', 'look.set.icon', 'look.set.lining', 'accountSettings.newPassword', 'onboarding.incomingServer', 'settings.accounts.remove'], words: 'accounts mailbox address alias icon pattern password server imap smtp' },
  ...(api.cloud ? [{ id: 'cloud', name: t('cloud.account.title'), icon: I.globe, sub: t('look.set.cloudText'), fill: cloud, finds: ['cloud.account.signIn', 'cloud.recovery.settings', 'cloud.devices.title', 'cloud.account.delete'], words: 'envelope account sign in passkey recovery code devices sessions sign out delete' } satisfies Page] : []),
  ...(may() ? [{ id: 'invite', name: t('look.invite.title'), icon: I.invite, sub: t('look.invite.text'), fill: invite, finds: [] as MessageKey[], words: 'invite invitation link friend somebody new account code' }] : []),
  { id: 'away', name: t('look.away.title'), icon: I.sun, sub: t('look.away.text'), fill: gone.away, finds: ['autoReply.title'], words: 'away vacation holiday out of office automatic reply autoresponder' },
  { id: 'senders', name: t('look.set.senders'), icon: I.about, sub: t('look.set.sendersText'), fill: () => said.senders(() => open('news')), begins: t('look.set.mailAndCalendar'), finds: ['settings.tab.rules', 'blocking.settingsTitle', 'settings.privacy.trustedSenders', 'vip.settingsTitle'], words: 'senders rules filters block vip trusted' },
  { id: 'news', name: t('look.news.title'), icon: I.paper, sub: t('look.news.text'), fill: news, finds: ['subscriptions.title', 'message.unsubscribe'], words: 'newsletters subscriptions unsubscribe mailing lists' },
  { id: 'reading', name: t('look.set.reading'), icon: I.eye, sub: t('look.set.readingText'), fill: reading, finds: ['look.set.bundles', 'look.set.after', 'view.groupConversations', 'settings.general.markRead'], words: 'reading bundles conversations mark as read archive next' },
  { id: 'writing', name: t('look.set.writing'), icon: I.pen, sub: t('look.set.writingText'), fill: writing, finds: ['settings.tab.signatures', 'settings.tab.templates', 'settings.general.undoSend', 'settings.general.defaultReply'], words: 'writing signatures templates undo send reply all' },
  { id: 'calendar', name: t('settings.tab.calendar'), icon: I.days, sub: t('look.set.calendarText'), fill: () => calendar(address()), finds: ['settings.calendar.weekStart', 'settings.calendar.weekNumbers', 'settings.calendar.secondTimeZone', 'calendar.sidebar.calendars'], words: 'calendar week start weekend numbers time zone reminder default length' },
  { id: 'notices', name: t('settings.tab.notifications'), icon: I.bell, sub: t('look.set.noticesText'), fill: notices, finds: ['settings.notifications.sound', 'settings.notifications.newMail', 'settings.calendar.eventReminders'], words: 'notifications sound badge push reminders tray' },
  { id: 'looks', name: t('settings.tab.appearance'), icon: I.look, sub: t('look.set.looksText'), fill: looks, begins: 'Envelope', finds: ['settings.appearance.theme', 'look.set.rows', 'settings.language', 'look.set.lining'], words: 'appearance theme dark light density compact language zoom size' },
  { id: 'privacy', name: t('settings.tab.privacy'), icon: I.lock, sub: t('look.set.privacyText'), fill: () => privacy(open), finds: ['settings.privacy.remoteImages', 'settings.privacy.trackingPixels'], words: 'privacy trackers images pictures telemetry' },
  { id: 'encryption', name: t('settings.tab.encryption'), icon: I.key, sub: t('look.set.locksText'), fill: locks, finds: ['settings.encryption.yourKeys', 'settings.encryption.yourCertificates'], words: 'encryption openpgp pgp smime keys certificates sign' },
  { id: 'assistant', name: t('look.set.assistant'), icon: I.spark, sub: t('look.set.assistantSub'), fill: assistant, finds: ['settings.tab.ai', 'settings.ai.provider', 'cloud.agents.title'], words: 'assistant ai provider model key agents mcp claude chatgpt token' },
  { id: 'carry', name: t('look.carry.title'), icon: I.sheet, sub: t('look.carry.text'), fill: carry, finds: ['contacts.import', 'contacts.export', 'folders.importMessages', 'folders.exportMessages'], words: 'import export backup mbox eml ics vcf csv move thunderbird files' },
  app.at.phone
    ? { id: 'keys', name: t('look.ways'), icon: I.hand, sub: t('look.ways.sub'), fill: around, finds: ['look.ways.right', 'look.ways.hold'], words: 'gestures fingers swipe touch help' }
    : { id: 'keys', name: t('settings.tab.shortcuts'), icon: I.keys, sub: t('look.set.keysText'), fill: keys, finds: ['settings.shortcuts.title'], words: 'keyboard shortcuts keys help' },
  { id: 'app', name: t('settings.tab.about'), icon: I.flag, sub: t('look.set.appText'), fill: about, finds: ['updates.news'], words: 'about version updates changelog license source report problem' },
];
const rows = () => pages().flatMap((p) => [
  ...(p.begins ? [List.same(`s ${p.begins}`, () => new Row('label', `s ${p.begins}`, undefined, p.begins))] : []),
  List.same(`set ${p.id}`, () => new Row('set', `set ${p.id}`, undefined, '', [], undefined, 48, { face: h('span.face.what', { style: { '--s': '32px' }, html: p.icon }), who: p.name, sub: p.sub, item: p.id })),
]);
const content = (p: Page) => p.fill().flat().filter((x): x is Node => x instanceof Node);
/** The one that lies open. */
let page = '';
/** One sheet for all of them: whoever goes from one to the next doesn't shut it. */
const laid = { el: sheet.el, of: () => null, place: sheet.place, shut: () => (app.fold(), after(calm() ? 0 : 420, () => !app.open.to && leaves())) };
app.wheres.set('settings', {
  name: t('settings.title'), rows, n: () => 0, bare: () => false,
  open: (r, way) => {
    const p = pages().find((x) => x.id === r.item);
    if (!p) return;
    leaves();
    page = p.id;
    sheet.fill(content(p), [], app.open.to ? way : 0);
    app.lay(laid, r);
  },
  shut: () => leaves(),
});
/** Nobody looks at the pictures of a page that isn't there any more, and what was said there is told to the accounts. */
function leaves() {
  if (page === 'away') gone.leaves();
  else if (page === 'app') nobody();
  else if (page === 'accounts') mine.leaves();
  page = '';
}
app.onplaces.push((_, was) => was === 'settings' && page && leaves());
app.onplaces.push((p) => p === 'settings' && void api.cloud?.session().then((s) => {
  if (!s || !!s.user.mayInvite === may()) return;
  invites = !!s.user.mayInvite;
  if (app.box() === 'settings') app.again();
}, () => {}));

/** One of the pages, wherever one is right now. */
export function open(id: string) {
  if (app.at.place === 'calendar' || app.box() !== 'settings') app.go('settings');
  const r = list.rows.find((x) => x.item === id && !x.gone);
  if (!r) return;
  list.reveal(r);
  if (app.open.to && page === id) return void sheet.fill(content(pages().find((x) => x.id === id)!));
  app.show(r);
}
/** A calendar that is published at an address. The page for calendars opens with a line for it. */
let wanted: string | null = null;
const address = () => {
  const url = wanted;
  wanted = null;
  return url;
};
export function subscribe(url: string) {
  wanted = url;
  open('calendar');
  after(calm() ? 0 : 360, () => sight(sheet.el.querySelector('.subscribes'), 'middle'));
}
onsubscribe(subscribe);
/** What the newest version has brought. */
export const news_ = () => (reads(), open('app'));
/** What the rest of the app calls them. */
const OLD: Record<string, string> = { general: 'reading', appearance: 'looks', devices: 'cloud', agents: 'assistant', ai: 'assistant', signatures: 'writing', templates: 'writing', rules: 'senders', notifications: 'notices', shortcuts: 'keys', about: 'app' };
export function settings(tab = 'general') {
  open(OLD[tab] ?? tab);
  if (tab === 'signatures' || tab === 'templates') after(calm() ? 0 : 320, () => at(tab));
}
others.push(() => pages().map((p) => ({ id: `set ${p.id}`, name: p.name, sub: t('settings.title'), look: glyph(p.icon), words: `settings ${p.words} ${p.finds.map((k) => t(k)).join(' ')}`, go: () => open(p.id) })), () => [{ id: 'whats-new', name: t('updates.news'), sub: t('settings.tab.about'), look: glyph(I.spark), words: 'news updates version changes', go: news_ }]);

// ---------- The menu at the bottom ----------

/** What is one's own: how it looks, settings, being away. */
export function onme(from: HTMLElement) {
  menu(from, [
    { label: t('settings.title'), hint: ',', icon: I.gear, does: () => app.go('settings') },
    { label: t('look.away.title'), icon: I.sun, does: () => open('away') },
    { label: t('settings.tab.accounts'), hint: String(accounts.length), icon: I.letter, does: () => open('accounts') },
    ...(offered() ? [{ label: t('phone.install'), icon: I.mobile, does: begins_ }] : []),
    ...(app.at.phone ? [] : [{ label: t('settings.tab.shortcuts'), hint: '?', icon: I.keys, does: () => open('keys') }]),
  ], { w: app.at.phone ? 280 : 248, way: ['up'], align: 'start', above: h('div.above', null, themes().el) });
}
side.onme = () => onme(side.me);
side.lens.onmanage = () => (mine.open(null), open('accounts'));
/** One more mailbox. Without any it is asked for as at the very beginning. */
export function adds(asked: Asked = {}) {
  if (!accounts.length) return first(asked);
  if (page !== 'accounts') mine.open(null), open('accounts');
  after(calm() ? 0 : 60, () => mine.adds(asked));
}
side.lens.onadd = () => adds();
/** The calendars of an account want to be signed in to: it opens, and asks. */
export function signs(a: Real | null) {
  if (a && page !== 'accounts') mine.open(a.id), open('accounts');
  mine.signs(a?.id ?? null);
}
/** One of them needs something: what that is stands there at once, and what one can do about it. */
side.lens.onsignin = (a) => {
  const real = mail.accounts.find((x) => String(x.id) === a.id);
  if (real && health.problem(real) === 'signIn') void health.signIn(real);
  else (mine.open(real?.id ?? null), open('accounts'));
};
does.away = () => open('away');

/** Something in here is another one now, whoever has changed it. */
export function heard(what: 'accounts' | 'senders') {
  if (page === what) (what === 'accounts' ? mine : said).heard();
}
export const { begins: absent } = gone;
/** The window has begun anew because of something one has set. */
export function begins() {
  const id = stayed();
  if (id) open(id);
}
/** What is open of it, for whoever wants to know. */
export const shown = () => page;
