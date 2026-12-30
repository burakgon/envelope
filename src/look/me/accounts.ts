// The accounts. Each opens where it stands, and in there is everything there is to one: what it is called and how it looks,
// the addresses one writes from, how much of it is kept, and how one signs in.
import { tick } from 'svelte';
import { api } from '../../lib/api';
import type { Account as Real, AccountConfig, AccountPatch, ExchangeAuth, Identity, Security, ServerConfig } from '../../lib/api/types';
import { accountName, health, opensShared } from '../../lib/stores/accountHealth.svelte';
import { dialogs } from '../../lib/stores/dialogs.svelte';
import { mail } from '../../lib/stores/mail.svelte';
import { errorMessage, toasts } from '../../lib/stores/toasts.svelte';
import * as app from '../app';
import { menu } from '../kit/card';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { badge } from '../kit/lens';
import { LININGS } from '../kit/lining';
import { sight } from '../kit/sight';
import { relook, unnamed } from '../real/accounts';
import { anew, fromTile, strip } from '../signs';
import { came } from '../start';
import { accounts, t, type Account } from '../world';
import { davFields, join, type Asked, type Join } from './join';
import { bool, folds, given, hint, link, one, own, picks, press, row, sheet, small, title, waits, words } from './kit';

/** The one that is open, and whether one sees what one rarely needs. */
let spread: number | null = null;
let deep = false;
const swatch = (kind: number) => h('i.swatch', { style: { '--l': `var(--lining-${kind})` } });
const tileOf = () => sheet.el.querySelector<HTMLElement>('.acc.on .acc-head .badge');
const fails = (e: unknown) => void toasts.error(errorMessage(e));
/** What is changed about it, and then everybody knows. */
const change = (a: Real, patch: AccountPatch) => api.updateAccount(a.id, patch).then(() => mail.loadAccounts(), fails);

// ---------- What is wrong with it ----------

/** What keeps an account from being all there, and the one thing one can do about it. It stands there whether it is open or not. */
function ails(a: Real): HTMLElement[] {
  const says = (text: string, ...does: (HTMLElement | null)[]) => h('div.acc-ails', null, h('p', null, text), does.some(Boolean) ? h('div', null, does) : null);
  const out: HTMLElement[] = [];
  const problem = health.problem(a);
  if (problem === 'signIn') out.push(says(health.text(a), press(t('accountAlert.signInButton'), (el) => void waits(el, () => health.signIn(a)), '.push')));
  else if (problem === 'full' || problem === 'waits') out.push(says(health.text(a)));
  else if (problem) out.push(says(health.text(a), press(t('accountAlert.details'), () => void health.details(a)), press(t('accountAlert.retry'), () => health.retry(a), '.push')));
  if (health.lacks(a) && problem !== 'signIn') out.push(health.calendarsOf?.id === a.id ? toCalendars(a) : says(health.lackText(a), press(health.lackButton(a), () => health.fill(a))));
  if (health.hidesArchive(a)) out.push(says(t('coming.hidden', { name: accountName(a) })));
  return out;
}

/** Calendars and contacts that have a sign-in of their own. */
function toCalendars(a: Real) {
  const { config, davSignIn } = a;
  const urls = [config.caldavUrl, config.carddavUrl];
  const line = (type: string, says: string) => h<HTMLInputElement>('input', { type, 'aria-label': says, spellcheck: false, autocomplete: 'off', autocapitalize: 'off', 'data-esc': '' });
  const user = line('text', t('onboarding.userNameLabel'));
  const password = line('password', t('onboarding.passwordLabel'));
  // Tried with those of the mail until now: mostly it is the password that is wrong. One we know to be different has another user name, too.
  user.value = config.davUsername ?? (davSignIn && !urls.includes(davSignIn) ? '' : config.imap?.username || a.email);
  const no = h('p.says-no', { role: 'alert' });
  const go = h('button.soft.push', { type: 'submit' }, t(health.lacks(a) === 'again' ? 'accountAlert.signInButton' : 'calendarSignIn.connect'));
  const el = h('form.adding.of-dav', { noValidate: true, 'data-parts': '', onsubmit: async (e: Event) => {
    e.preventDefault();
    if (!user.value.trim() || !password.value) return (user.value.trim() ? password : user).focus();
    if (go.classList.contains('busy')) return;
    go.classList.add('busy');
    no.textContent = '';
    try {
      await api.signInToCalendars(a.id, user.value.trim(), password.value);
      await mail.loadAccounts();
      health.calendarsOf = null;
      app.toast.say('account', () => t('calendarSignIn.done', { name: accountName(a) }), false, 4200);
    } catch (e) {
      folds.change(() => void (no.textContent = errorMessage(e)));
    } finally {
      go.classList.remove('busy');
    }
  } }, h('p.adding-says', null, health.lackText(a)), davFields(davSignIn ?? urls.find((x) => !!x) ?? '', user, password), no, h('div.adding-ends', null, go, press(t('common.cancel'), () => (health.calendarsOf = null))));
  el.addEventListener('keydown', (e) => e.key.length === 1 && !e.ctrlKey && !e.metaKey && e.stopPropagation());
  return el;
}

// ---------- The addresses one writes from ----------

function addresses(a: Real) {
  const save = (i: Identity) => api.saveIdentity(i).then(() => mail.loadAccounts(), fails);
  const mine = mail.identities.filter((i) => i.accountId === a.id).sort((p, q) => +q.isDefault - +p.isDefault);
  const line = (i: Identity) => {
    const now = () => mail.identities.find((x) => x.id === i.id) ?? i;
    const name = words(t('onboarding.yourName'), i.name, t('onboarding.yourName'), (s) => {
      void save({ ...now(), name: s });
      // The first one is oneself.
      if (i.isDefault) void change(a, { name: s });
    });
    const back = i.replyTo ? words(t('settings.signatures.replyTo'), i.replyTo, t('settings.signatures.replyTo'), (s) => void save({ ...now(), replyTo: s || null }), { mode: 'email', empty: true }) : null;
    const more: HTMLElement = small(I.more, t('common.more'), () => menu(more, [
      ...(i.isDefault ? [] : [{ label: t('look.set.first'), icon: I.up, does: () => void save({ ...now(), isDefault: true }) }]),
      ...(i.replyTo ? [] : [{ label: t('look.set.answersTo'), icon: I.reply, does: () => void dialogs.prompt({ title: t('look.set.answersTo'), confirmLabel: t('common.save') }).then((s) => void (s?.trim() && save({ ...now(), replyTo: s.trim() }))) }]),
      ...(mine.length < 2 || i.isDefault ? [] : [{ label: t('common.remove'), icon: I.trash, line: true, does: () => void api.deleteIdentity(i.id).then(() => {
        void mail.loadAccounts();
        app.did('address', () => t('look.set.gone', { name: i.email }), () => void save({ ...i, id: 0 }));
      }, fails) }]),
    ], { w: 230, align: 'end' }));
    return h('div.writes-from', null, h('div', null, name, h('small.selectable', null, i.email), back && h('label', null, h('i', { html: I.reply }), back)), more);
  };
  const add = words(t('settings.signatures.addAlias'), '', t('look.set.another'), (s) => {
    if (!/^[^@\s]+@[^@\s]+\.[^@\s.]{2,}$/.test(s) || mine.some((i) => i.email.toLowerCase() === s.toLowerCase())) return void (add.value = '');
    add.value = '';
    void save({ id: 0, accountId: a.id, name: mine[0]?.name ?? a.name, email: s, replyTo: null, signature: null, isDefault: false });
  }, { mode: 'email' });
  return h('div.write-as', null, mine.map(line), h('label.writes-from.new', null, h('i', { html: I.plus }), add));
}

// ---------- How one signs in ----------

const blank = (port: number): ServerConfig => ({ host: '', port, security: 'tls', username: '' });
/** Calendars and contacts count when they have a sign-in of their own: only that one is tried. */
const servers = (c: AccountConfig) => JSON.stringify([c.imap, c.smtp, c.exchange, c.acceptInvalidCerts, c.davUsername && [c.davUsername, c.caldavUrl, c.carddavUrl]]);
/** The servers of an account that has no sign-in page of its own. What is written here is tried before it takes the place of what works. */
function connection(a: Real) {
  const c = own(a.config);
  if (a.kind === 'imap') (c.imap ??= blank(993)), (c.smtp ??= blank(465));
  const first = servers(c);
  let [password, dav] = ['', ''];
  const failed = h('p.says-no', { role: 'alert' });
  const changed = () => servers(c) !== first || !!password || !!dav;
  const does = given(changed, failed, h('div.two', null,
    press(t('common.cancel'), () => renew(a.id)),
    press(t('look.set.tryIt'), (el) => void waits(el, () => save(false)), '.push')));
  const anyway = press(t('accountSettings.saveAnyway'), (el) => void waits(el, () => save(true)));
  const tell = () => folds.change(() => (does.tell(), failed.replaceChildren(), anyway.remove()));
  async function save(sure: boolean) {
    const now = { ...c, smtp: c.smtp?.host.trim() ? c.smtp : null };
    if (!sure) {
      try {
        await api.verifyAccount(a.id, now, password || null, dav || null);
      } catch (e) {
        const says = a.kind === 'imap' && (e as { kind?: string } | null)?.kind === 'auth' ? t('onboarding.errorRefused') : errorMessage(e);
        return folds.change(() => (failed.replaceChildren(says), does.querySelector('.two')!.prepend(anyway)));
      }
    }
    await api.updateAccount(a.id, { config: now, ...(password ? { password } : {}), ...(dav && c.davUsername ? { davPassword: dav } : {}) });
    await mail.loadAccounts();
    app.toast.say('account', () => t(sure ? 'accountSettings.saved' : 'accountSettings.connected'), false, 2600);
    renew(a.id);
  }
  const text = (says: string, value: string, holder: string, put: (s: string) => void, kind: Parameters<typeof words>[4] = {}) => {
    const el = words(says, value, holder, (s) => (put(s), tell()), { empty: true, ...kind });
    // What it says is known before one leaves it: whoever presses the button right away means this. And there it is, as soon as there is something to try.
    el.addEventListener('input', () => {
      put(el.value.trim());
      if (changed() === does.inert) tell();
    });
    return el;
  };
  const server = (s: ServerConfig, says: string, holder: string, ports: [number[], number, number]) => {
    const port = text(t('accountSettings.port'), String(s.port), '', (v) => (s.port = +v || s.port), { mode: 'numeric' });
    port.className = 'port';
    return row(says, '', h('div.of-server', null,
      text(says, s.host, holder, (v) => (s.host = v)),
      port,
      picks<Security>(t('accountSettings.security'), [['tls', 'SSL/TLS'], ['startTls', 'STARTTLS'], ['none', t('onboarding.securityNone')]], s.security, (v) => {
        s.security = v;
        // A usual port goes with it, one of one's own stays.
        if (ports[0].includes(s.port)) port.value = String((s.port = v === 'tls' ? ports[1] : ports[2]));
        tell();
      }),
      text(t('onboarding.usernamePlaceholder'), s.username, t('onboarding.usernamePlaceholder'), (v) => (s.username = v))));
  };
  const apart = given(() => !!c.davUsername, row(t('accountSettings.davPassword'), a.config.davUsername ? t('accountSettings.newPasswordHint') : '', text(t('accountSettings.davPassword'), '', '', (v) => (dav = v), { type: 'password', fill: 'new-password' })));
  return h('div.of-servers', null,
    a.kind === 'imap' ? [
      server(c.imap!, t('onboarding.incomingServer'), 'imap.example.com', [[993, 143], 993, 143]),
      server(c.smtp!, t('onboarding.outgoingServer'), 'smtp.example.com', [[465, 587, 25], 465, 587]),
      row(t('onboarding.caldavLabel'), '', text(t('onboarding.caldavLabel'), c.caldavUrl ?? '', 'https://caldav.example.com', (v) => (c.caldavUrl = v || null))),
      row(t('accountSettings.carddav'), '', text(t('accountSettings.carddav'), c.carddavUrl ?? '', 'https://carddav.example.com', (v) => (c.carddavUrl = v || null))),
      row(t('accountSettings.davUser'), '', text(t('accountSettings.davUser'), c.davUsername ?? '', t('accountSettings.davUserSame'), (v) => ((c.davUsername = v || null), apart.tell()))),
      apart,
    ] : c.exchange ? [
      row(t('onboarding.serverLabel'), '', text(t('onboarding.serverLabel'), c.exchange.ewsUrl, 'https://mail.company.com/EWS/Exchange.asmx', (v) => (c.exchange!.ewsUrl = v))),
      row(t('onboarding.userNameLabel'), '', text(t('onboarding.userNameLabel'), c.exchange.username, t('onboarding.userNamePlaceholder'), (v) => (c.exchange!.username = v))),
      one<ExchangeAuth>(t('accountSettings.signInMethod'), '', [['auto', t('accountSettings.authAuto')], ['ntlm', 'NTLM'], ['basic', 'Basic']], c.exchange.auth, (v) => ((c.exchange!.auth = v), tell())),
    ] : null,
    row(t('accountSettings.newPassword'), t('accountSettings.newPasswordHint'), text(t('accountSettings.newPassword'), '', '', (v) => (password = v), { type: 'password', fill: 'new-password' })),
    bool(t('onboarding.acceptSelfSigned'), '', c.acceptInvalidCerts, (v) => ((c.acceptInvalidCerts = v), tell())),
    does);
}

// ---------- One of them ----------

function rare(a: Real) {
  const set = (to: Partial<AccountConfig>) => void change(a, { config: { ...a.config, ...to } });
  return [
    bool(t('look.set.fetches'), t('look.set.fetchesText'), a.enabled, (enabled) => void change(a, { enabled })),
    // No more than a year is fetched ahead, whatever is set.
    one(t('accountSettings.fetch'), t('accountSettings.fetchDesc'), [[30, t('accountSettings.downloadMonth')], [90, t('accountSettings.downloadThreeMonths')], [365, t('accountSettings.downloadYear')]], Math.min(a.config.bodySyncDays || 365, 365), (v) => set({ bodySyncDays: v })),
    a.kind === 'imap' ? one<boolean | null>(t('accountSettings.sentCopy'), t('accountSettings.sentCopyDesc'), [[null, t('accountSettings.sentCopyAuto')], [true, t('accountSettings.sentCopyOn')], [false, t('accountSettings.sentCopyOff')]], a.config.saveSentCopy, (v) => set({ saveSentCopy: v })) : null,
    (a.kind === 'imap' && a.config.auth === 'password') || a.kind === 'exchange' ? connection(a) : null,
  ];
}
/** What needs all of the line lies below its name. */
const below = (el: HTMLElement) => (el.classList.add('below'), el);
function inside(a: Account) {
  const { real } = a;
  const shared = health.openerOf(real);
  return h('div.acc-more', { 'data-parts': '' },
    row(t('look.set.called'), '', words(t('settings.accounts.name'), real.label ?? '', unnamed(real), (label) => void change(real, { label }), { empty: true })),
    row(t('look.set.icon'), '', strip(a, tileOf)),
    row(t('look.set.lining'), t('look.set.liningOf'), h('div.choices', null, LININGS.map((n, i) => h(`button.pick${a.lining === i ? '.on' : ''}`, { type: 'button', title: t(n), 'aria-label': t(n), 'aria-pressed': String(a.lining === i), onclick: (e: Event) => {
      const el = e.currentTarget as HTMLElement;
      relook(a, { lining: i });
      app.wave(el, i, app.liningOf(app.lens));
      for (const x of el.parentElement!.children) x.classList.toggle('on', x === el), x.setAttribute('aria-pressed', String(x === el));
    } }, swatch(i))))),
    below(row(t('look.set.addresses'), t('look.set.addressesText'), addresses(real))),
    deep ? rare(real) : null,
    h('div.acc-ends', null,
      link(deep ? I.up : I.down, t(deep ? 'look.set.less' : 'look.set.more'), () => folds.change(() => ((deep = !deep), fill()))),
      opensShared(real) ? link(I.humans, t('sharedMailbox.title'), () => adds({ shared: real.id })) : null,
      link(I.trash, t('settings.accounts.remove'), (el) => void remove(real, el))),
    shared ? hint(t('sharedMailbox.opensWith', { email: shared.email })) : null);
}
async function remove(a: Real, el: HTMLElement) {
  // One sign-in opens them all.
  const shared = mail.accounts.filter((x) => x.config.sharedThrough === a.id).map((x) => x.email);
  const sure = await dialogs.confirm({
    title: t('settings.accounts.removeTitle', { email: a.email }),
    message: [t('settings.accounts.removeConfirm'), shared.length ? t('sharedMailbox.removedToo', { names: shared.join(', ') }) : ''].filter(Boolean).join(' '),
    confirmLabel: t('settings.accounts.remove'), danger: true,
  });
  if (!sure) return;
  await waits(el, async () => {
    if (app.lens === String(a.id)) app.through(null);
    await api.removeAccount(a.id);
    await mail.loadAccounts();
    await mail.loadFolders();
    app.toast.say('account', () => t('settings.accounts.removed', { email: a.email }), false, 2600);
  });
}

// ---------- All of them ----------

/** What it is right now: which account it is, and what it does. */
const states = new Map<number, () => void>();
function section(a: Account) {
  const on = spread === a.real.id;
  const tile = badge(a);
  const [name, doing, ill] = [h('b'), h('small'), h('div')];
  let was = '';
  const tell = () => {
    const now = accounts.find((x) => x.id === a.id) ?? a;
    name.textContent = now.name;
    const s = now.real.sync.state;
    doing.textContent = [now.name === now.mail ? now.by : now.mail, !now.real.enabled ? t('common.off') : s === 'syncing' || s === 'connecting' ? health.doing(now.real) : ''].filter(Boolean).join(', ');
    const all = ails(now.real);
    const sig = all.map((x) => x.textContent).join('|');
    if (sig === was) return;
    was = sig;
    folds.change(() => ill.replaceChildren(...all));
  };
  tell();
  states.set(a.real.id, tell);
  return h(`section.acc${on ? '.on' : ''}`, { 'data-parts': '', 'data-acc': a.real.id },
    h('button.acc-head', { type: 'button', 'aria-expanded': String(on), onclick: (e: Event) => {
      if (on && tile.contains(e.target as Node)) return fromTile(tile, a, tileOf);
      anew();
      deep = false;
      folds.change(() => ((spread = on ? null : a.real.id), fill()));
    } }, tile, h('span', null, name, doing), h('i.turn', { html: I.down })),
    ill,
    on ? inside(a) : null);
}
let shows = '';
/** What would have to be drawn again if it were another one. */
const what = () => JSON.stringify([spread, deep, !!joins, mail.accounts.map((a) => [a.id, a.label, a.enabled, a.config]), mail.identities.map((i) => [i.id, i.email, i.isDefault, i.replyTo])]);
function fill() {
  shows = what();
  states.clear();
  const y = sheet.body.scrollTop;
  sheet.inner.replaceChildren(...pieces());
  sheet.body.scrollTop = y;
}
const pieces = (): Node[] => [
  title(t('settings.tab.accounts')),
  ...accounts.map(section),
  h(`section.acc${joins ? '.on' : ''}`, { 'data-parts': '', 'data-acc': 'new' },
    h('button.acc-head.one-more', { type: 'button', 'aria-expanded': String(!!joins), onclick: () => adds(joins ? null : {}) }, h('i.plus', { html: I.plus }), h('span', null, h('b', null, t('sidebar.addAccount')), h('small', null, t('look.set.addText'))), joins && h('i.turn', { html: I.down })),
    joins && h('div.acc-more.joins', { 'data-parts': '' }, joins.el)),
];

// ---------- One more ----------

let joins: Join | null = null;
/** At the end of them, as every other one opens. */
export function adds(asked: Asked | null) {
  joins?.end();
  joins = asked && join({ ...asked, change: (f) => folds.change(f), done: (a) => void tick().then(() => {
    joins = null;
    spread = a.id;
    deep = false;
    folds.change(fill);
    sight(sheet.el.querySelector(`[data-acc="${a.id}"]`));
    came(a);
  }) });
  if (joins) spread = null;
  if (!sheet.el.querySelector('.acc')) return;
  folds.change(fill);
  if (!joins) return;
  joins.begin();
  sight(sheet.el.querySelector('[data-acc="new"]'), 'near', false);
}
/** One of them wants its calendars signed in to, or doesn't any more. */
export function signs(id: number | null) {
  for (const f of states.values()) f();
  if (id !== null) sheet.el.querySelector<HTMLElement>(`[data-acc="${id}"] .of-dav input`)?.focus({ preventScroll: true });
}
/** Nobody looks at this page any more. */
export function leaves() {
  joins?.end();
  joins = null;
  health.calendarsOf = null;
}
/** This account anew, as the servers have it. */
function renew(id: number) {
  if (spread === id) folds.change(fill);
}
export function all() {
  shows = what();
  states.clear();
  health.look();
  return pieces();
}
/** Something about them is another one, whoever has changed it. What one is writing in stays. */
export function heard() {
  for (const f of states.values()) f();
  if (what() === shows) return;
  const writes = sheet.inner.contains(document.activeElement) && document.activeElement instanceof HTMLInputElement;
  if (writes) return void document.activeElement!.addEventListener('blur', () => setTimeout(heard), { once: true });
  folds.change(fill);
}
/** One of them, open. */
export function open(id: number | null) {
  spread = id;
  deep = false;
}
