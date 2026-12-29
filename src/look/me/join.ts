// One more mailbox. One writes its address, and what else it takes is found out and asked for right below: a page of the
// provider's, a password, or where its server is. A password only ever goes to servers found for its own address.
import { api } from '../../lib/api';
import type { Account, AccountConfig, AppInfo, Discovery, FoundAccount, OAuthProvider, ReturnedMailbox, Security, ServerConfig } from '../../lib/api/types';
import { t, type MessageKey } from '../../lib/i18n';
import { OUTLOOK, opensShared } from '../../lib/stores/accountHealth.svelte';
import { mail } from '../../lib/stores/mail.svelte';
import { errorMessage } from '../../lib/stores/toasts.svelte';
import { composing } from '../../lib/utils/format';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { bool, hint, link, picks, press, row, type Piece } from './kit';

/** How one gets in: on a page of the provider's, with a password, at a server of one's own, or through an account that is here. */
type Way = 'google' | 'microsoft' | 'password' | 'exchange' | 'shared';
/** Where it begins, if it isn't with nothing at all. */
export interface Asked {
  /** The account that opens the shared mailbox one wants. */ shared?: number | null;
  /** This tab was at a provider's page meanwhile, and that is how it went. */ returned?: ReturnedMailbox | null;
}
export interface Join { el: HTMLElement; begin: () => void; end: () => void; /** Nobody has begun with anything. */ idle: () => boolean }

const NAMES: Record<string, string> = { gmail: 'Google', outlook: 'Microsoft', icloud: 'iCloud', yahoo: 'Yahoo', fastmail: 'Fastmail', exchange: 'Exchange' };
/** Whose an address is, where its domain says so by itself. */
const KNOWN: [RegExp, string][] = [[/^(gmail|googlemail)\.com$/, 'gmail'], [OUTLOOK, 'outlook'], [/^(icloud|me|mac)\.com$/, 'icloud'], [/^(yahoo|ymail|rocketmail)\.[a-z.]{2,}$/, 'yahoo'], [/^fastmail\.(com|fm)$/, 'fastmail']];
/** Which password a provider wants. Of any other the engine may say something, in English. */
const WANTS: Record<string, MessageKey> = {
  icloud: 'onboarding.hintIcloud', yahoo: 'onboarding.hintYahoo', fastmail: 'onboarding.hintFastmail', infomaniak: 'onboarding.hintInfomaniak', aol: 'onboarding.hintAppPassword', yandex: 'onboarding.hintAppPassword',
  mailru: 'onboarding.hintAppPassword', zoho: 'onboarding.hintTwoFactor', gmx: 'onboarding.hintImapFirst', webde: 'onboarding.hintImapFirst', qq: 'onboarding.hintAuthCode', netease: 'onboarding.hintAuthCode',
};
/** Where the calendars and contacts of a provider have a user name of their own. */
const DAV: { at: string; hint: MessageKey; page: string; user: string }[] = [{ at: 'https://sync.infomaniak.com', hint: 'calendarSignIn.infomaniak', page: 'https://config.infomaniak.com/', user: 'AB12345' }];
const domainOf = (address: string) => address.split('@')[1]?.toLowerCase() ?? '';
const whole = (address: string) => /^[^@\s]+@[^@\s]+\.[^@\s.]{2,}$/.test(address);
const blank = (port: number): ServerConfig => ({ host: '', port, security: 'tls', username: '' });
const kindOf = (e: unknown) => (e as { kind?: string } | null)?.kind;

const field = (says: string, holder = '', kind: { type?: string; mode?: string; fill?: string } = {}) => {
  const el = h<HTMLInputElement>('input', { type: kind.type ?? 'text', placeholder: holder, 'aria-label': says, spellcheck: false, autocomplete: kind.fill ?? 'off', autocapitalize: 'off', inputMode: kind.mode });
  return el;
};
/** User name and password of calendars and contacts that have others than the mail, and where to find them. */
export function davFields(server: string, user: HTMLInputElement, password: HTMLInputElement): HTMLElement[] {
  const at = DAV.find((x) => server.startsWith(x.at));
  if (at) user.placeholder = at.user;
  return [
    ...(at ? [says(t(at.hint, { example: at.user }), at.page)] : []),
    row(t('onboarding.userNameLabel'), '', user),
    row(t('onboarding.passwordLabel'), '', password),
  ];
}
/** What one has to know first, and the page where one does it. */
const says = (text: string, page?: string | null) => h('p.adding-says', null, text, page ? [' ', h('button.to-page', { type: 'button', onclick: () => void api.openUrl(page) }, t('common.open'))] : null);

export function join(o: { change: (f: () => void) => void; done: (a: Account) => void } & Asked): Join {
  const back = o.returned ?? null;
  let info: AppInfo | null = null;
  let way: Way | null = null;
  /** Taken by hand: another address doesn't change it. */
  let taken = false;
  let provider = 'generic';
  let found: Discovery | null = null;
  /** The program the settings come from, and those that know an account that isn't here yet. */
  let from: string | null = null;
  let elsewhere: FoundAccount[] = [];
  /** An app password, where the provider has a page. */
  let byHand = false;
  /**
   * The domain the servers were found for. A password only goes to those of its own address: when that moves to another
   * domain, they are found anew. Null when there are none, or when somebody has chosen them.
   */
  let foundFor: string | null = null;
  let deep = false;
  let insecure = false;
  let failed = '';
  let busy = false;
  /** Microsoft has to ask the person before the shared mailbox opens. */
  let asks = false;
  let waiting: AbortController | null = null;
  let through = o.shared ?? null;
  const security: Record<'imap' | 'smtp', Security> = { imap: 'tls', smtp: 'tls' };

  const f = {
    name: field(t('onboarding.yourName'), t('onboarding.namePlaceholder'), { fill: 'name' }),
    password: field(t('onboarding.passwordLabel'), '', { type: 'password', fill: 'current-password' }),
    imap: field(t('onboarding.incomingServer'), 'imap.example.com'), imapPort: field(t('accountSettings.port'), '', { mode: 'numeric' }), imapUser: field(t('onboarding.usernamePlaceholder'), t('onboarding.usernamePlaceholder')),
    smtp: field(t('onboarding.outgoingServer'), 'smtp.example.com'), smtpPort: field(t('accountSettings.port'), '', { mode: 'numeric' }), smtpUser: field(t('onboarding.usernamePlaceholder'), t('onboarding.usernamePlaceholder')),
    caldav: field(t('onboarding.caldavLabel'), 'https://caldav.example.com'),
    davUser: field(t('onboarding.userNameLabel')), davPassword: field(t('onboarding.passwordLabel'), '', { type: 'password' }),
    ewsUrl: field(t('onboarding.serverLabel'), 'mail.company.com'), ewsUser: field(t('onboarding.userNameLabel'), t('onboarding.userNamePlaceholder'), { fill: 'username' }),
    called: field(t('sharedMailbox.senderName')),
  };
  f.imapPort.className = f.smtpPort.className = 'port';
  // Typed in by somebody, they stay whatever the address is.
  for (const x of [f.imap, f.imapPort, f.imapUser, f.smtp, f.smtpPort, f.smtpUser]) x.addEventListener('input', () => (foundFor = null));
  f.called.value = back?.shared?.mailbox.name ?? '';

  const input = field(t('onboarding.emailLabel'), t('onboarding.emailPlaceholder'), { type: 'email', fill: 'email' });
  const go = h('button.soft.push', { type: 'submit' }, t('common.continue'));
  const over = h('button.icon', { type: 'button', title: t('common.clear'), 'aria-label': t('common.clear'), html: I.close, onclick: () => (input.value = '', leave(), input.focus({ preventScroll: true })) });
  const below = h('div.adding-more', { 'data-parts': '' });
  const el = h('form.adding', { 'data-parts': '', noValidate: true, onsubmit: (e: Event) => (e.preventDefault(), void act()) }, h('label.address', null, input, go, over), below);
  const address = () => input.value.trim();
  const openers = () => mail.accounts.filter(opensShared);
  const opener = () => openers().find((a) => a.id === through) ?? openers()[0];
  const put = (kind: 'imap' | 'smtp', s: ServerConfig) => ((f[kind].value = s.host), (f[`${kind}Port`].value = String(s.port)), (f[`${kind}User`].value = s.username), (security[kind] = s.security));
  const server = (kind: 'imap' | 'smtp'): ServerConfig => ({ host: f[kind].value.trim(), port: +f[`${kind}Port`].value || (kind === 'imap' ? 993 : 465), security: security[kind], username: f[`${kind}User`].value.trim() });

  // ---------- What one sees ----------

  /** All of it as it is now. Whoever was writing in one of the lines goes on writing. */
  function draw() {
    const at = document.activeElement;
    const mark = at instanceof HTMLInputElement && below.contains(at) && !at.matches('[type="email"]') ? [at.selectionStart, at.selectionEnd] : null;
    o.change(() => {
      go.hidden = way !== null;
      over.hidden = !way || busy;
      below.replaceChildren(...pieces().flat(2).filter((x): x is Node => x instanceof Node));
    });
    if (!mark || !(at instanceof HTMLInputElement) || !at.isConnected) return;
    at.focus({ preventScroll: true });
    at.setSelectionRange(mark[0], mark[1]);
  }
  const main = (words: string) => h(`button.soft.push${busy ? '.busy' : ''}`, { type: 'submit' }, words);
  const no = () => failed && h('p.says-no', { role: 'alert' }, failed);
  const ends = (...x: Piece[]) => h('div.adding-ends', null, x);
  const name = () => NAMES[provider] ?? found?.providerName ?? 'IMAP';
  function pieces(): (Piece | Piece[])[] {
    input.placeholder = provider === 'gmail' ? t('onboarding.oauthEmailPlaceholderGoogle') : provider === 'outlook' ? t('onboarding.oauthEmailPlaceholderMicrosoft') : way === 'shared' ? 'info@company.com' : way === 'exchange' ? t('onboarding.workEmailPlaceholder') : t('onboarding.emailPlaceholder');
    if (way === 'google' || way === 'microsoft') return page(way);
    if (way === 'password') return password();
    if (way === 'exchange') return exchange();
    if (way === 'shared') return shared();
    return [no(), others(), choices()];
  }
  const others = () => elsewhere.length > 0 && h('div.knows-of', { 'data-parts': '' }, h('small', null, t('onboarding.foundTitle')), elsewhere.map((x) => h('button.is-there', { type: 'button', onclick: () => use(x) }, h('span', null, h('b', null, x.email), h('small', null, t('onboarding.foundIn', { source: x.source }))), h('span.soft', null, t('onboarding.foundAdd')))));
  function choices() {
    const closed = info?.microsoftConfigured === false;
    const all: [string, string][] = [['gmail', 'Google'], ['outlook', 'Microsoft'], ['icloud', 'iCloud'], ['yahoo', 'Yahoo'], ['fastmail', 'Fastmail'], ['exchange', 'Exchange'], ['generic', t('onboarding.providerOther')], ...(openers().length ? [['shared', t('sharedMailbox.name')] as [string, string]] : [])];
    return h('div.from-whom', null, h('small', null, t('look.join.or')), h('div', null, all.map(([id, says]) => h('button.extra', { type: 'button', disabled: id === 'outlook' && closed, title: id === 'outlook' && closed ? t('cloud.connect.notOffered', { provider: 'Microsoft' }) : undefined, onclick: () => (pick(id, null, true), begin()) }, h('span', null, says)))));
  }
  function page(at: OAuthProvider): (Piece | Piece[])[] {
    const it = { provider: at === 'google' ? 'Google' : 'Microsoft' };
    const closed = at === 'google' ? info?.googleConfigured === false : info?.microsoftConfigured === false;
    if (closed) return [says(t('cloud.connect.notOffered', it))];
    return [
      says(from ? t('onboarding.importedSignIn', { source: from }) : t('cloud.connect.intro', it)),
      no(),
      ends(main(busy ? t('cloud.connect.waiting', it) : t('onboarding.oauthTitle', it)),
        busy ? press(t('common.cancel'), () => waiting?.abort())
          : at === 'google' ? link(I.key, t('onboarding.useAppPassword'), () => (appPassword(), begin()))
            : openers().length ? link(I.humans, t('sharedMailbox.title'), () => (pick('shared', null, true), begin())) : null),
      at === 'microsoft' && !openers().length ? hint(t('sharedMailbox.first')) : null,
    ];
  }
  const what = () => {
    // Without a page of Google's it is the only way in. What the engine says of it speaks of another one.
    if (byHand && provider === 'gmail') return t('onboarding.hintGoogleAppPassword');
    const key = WANTS[found?.provider ?? provider];
    return key ? t(key, { provider: name() }) : (found?.passwordHint ?? '');
  };
  const at = (kind: 'imap' | 'smtp', words: string, ports: [number[], number, number]) => row(words, '', h('div.of-server', null, f[kind], f[`${kind}Port`],
    picks<Security>(t('accountSettings.security'), [['tls', 'SSL/TLS'], ['startTls', 'STARTTLS'], ['none', t('onboarding.securityNone')]], security[kind], (v) => {
      security[kind] = v;
      foundFor = null;
      // A usual port goes with it, one of one's own stays.
      const port = f[`${kind}Port`];
      if (ports[0].includes(+port.value)) port.value = String(v === 'tls' ? ports[1] : ports[2]);
    }), f[`${kind}User`]));
  const more = (words: string) => link(deep ? I.up : I.down, words, () => ((deep = !deep), draw()));
  function password(): (Piece | Piece[])[] {
    const wants = what();
    return [
      from ? says(t('onboarding.importedPassword', { source: from })) : null,
      wants ? says(wants, found?.passwordHelpUrl ?? (byHand && provider === 'gmail' ? 'https://myaccount.google.com/apppasswords' : null)) : null,
      row(t('onboarding.yourName'), '', f.name),
      row(t(provider === 'generic' ? 'onboarding.passwordLabel' : 'onboarding.appPasswordLabel'), '', f.password),
      found?.davSignIn ? [h('small.adding-part', null, t('calendarSignIn.optional')), ...davFields(found.davSignIn, f.davUser, f.davPassword)] : null,
      deep ? [
        at('imap', t('onboarding.incomingServer'), [[993, 143], 993, 143]),
        at('smtp', t('onboarding.outgoingServer'), [[465, 587, 25], 465, 587]),
        row(t('onboarding.caldavLabel'), '', f.caldav),
        bool(t('onboarding.acceptSelfSigned'), '', insecure, (v) => (insecure = v)),
      ] : null,
      no(),
      ends(main(t(busy ? 'onboarding.connecting' : 'onboarding.addAccount')), more(t('onboarding.serverSettings')), provider === 'gmail' && info?.googleConfigured ? link(I.globe, t('onboarding.oauthTitle', { provider: 'Google' }), () => (pick('gmail', null, true), begin())) : null),
    ];
  }
  const exchange = (): (Piece | Piece[])[] => [
    says(from ? t('onboarding.importedPassword', { source: from }) : t('onboarding.exchangeNote')),
    row(t('onboarding.yourName'), '', f.name),
    row(t('onboarding.passwordLabel'), '', f.password),
    deep ? [row(t('onboarding.serverLabel'), t('onboarding.serverHint'), f.ewsUrl), row(t('onboarding.userNameLabel'), '', f.ewsUser), bool(t('onboarding.acceptSelfSigned'), '', insecure, (v) => (insecure = v))] : null,
    no(),
    ends(main(busy ? t(f.ewsUrl.value.trim() ? 'onboarding.signingIn' : 'onboarding.findingServer') : t('onboarding.addAccount')), more(t('onboarding.advanced'))),
  ];
  const shared = (): (Piece | Piece[])[] => [
    says(t('sharedMailbox.text')),
    row(t('sharedMailbox.senderName'), '', f.called),
    openers().length > 1 ? row(t('sharedMailbox.with'), '', picks(t('sharedMailbox.with'), openers().map((a) => [a.id, a.email] as const), opener()!.id, (id) => ((through = id), asks && ((asks = false), draw())))) : null,
    asks ? says(t('sharedMailbox.asks')) : null,
    no(),
    ends(main(busy ? t(asks ? 'cloud.connect.waiting' : 'sharedMailbox.looking', { provider: 'Microsoft' }) : t(asks ? 'sharedMailbox.continue' : 'onboarding.addAccount')), busy && asks ? press(t('common.cancel'), () => waiting?.abort()) : null),
  ];

  // ---------- Whose it is ----------

  /** Nothing is left of what was asked for before. */
  function forget() {
    waiting?.abort();
    for (const x of [f.password, f.caldav, f.davUser, f.davPassword, f.ewsUrl, f.ewsUser]) x.value = '';
    put('imap', blank(993));
    put('smtp', blank(465));
    [way, provider, found, from, foundFor, failed] = [null, 'generic', null, null, null, ''];
    byHand = deep = insecure = asks = taken = false;
  }
  function leave() {
    forget();
    draw();
  }
  /** `detected`: what was found out about the address, so that the provider's page may suggest it. */
  function pick(id: string, detected: Discovery | null = null, hand = false) {
    const typed = address();
    forget();
    provider = id;
    taken = hand;
    if (id === 'gmail' || id === 'outlook') {
      // Never suggest an address of somebody else's to Google or Microsoft.
      if (detected?.kind !== (id === 'gmail' ? 'gmail' : 'microsoft') && KNOWN.find((x) => x[0].test(domainOf(typed)))?.[1] !== id) input.value = '';
      // The server has no page for it: the way that works, at once.
      if (id === 'gmail' && info?.googleConfigured === false) return appPassword();
      way = id === 'gmail' ? 'google' : 'microsoft';
    } else way = id === 'exchange' || id === 'shared' ? id : 'password';
    draw();
  }
  function appPassword() {
    from = null;
    failed = '';
    [way, provider, byHand, taken] = ['password', 'gmail', true, true];
    put('imap', { host: 'imap.gmail.com', port: 993, security: 'tls', username: '' });
    put('smtp', { host: 'smtp.gmail.com', port: 465, security: 'tls', username: '' });
    // Chosen for the provider and not for the domain: an organization has its own.
    foundFor = null;
    found = null;
    draw();
  }
  /** One that is set up in another program here, with what that one knows. */
  function use(x: FoundAccount) {
    pick(x.kind === 'google' ? 'gmail' : x.kind === 'microsoft' ? 'outlook' : x.kind === 'exchange' ? 'exchange' : 'generic', null, true);
    input.value = x.email;
    f.name.value = x.name;
    from = x.source;
    if (x.kind === 'exchange') f.ewsUrl.value = x.ewsUrl ?? '';
    if (x.kind === 'imap' && x.imap) {
      put('imap', x.imap);
      put('smtp', x.smtp ?? blank(465));
      // Another address finds its own again.
      foundFor = domainOf(x.email);
    }
    draw();
    begin();
  }
  /** Takes servers and hints from what was found, in place of whatever was there. */
  function apply(d: Discovery) {
    // Neither do these go to another provider.
    if (d.davSignIn !== found?.davSignIn) f.davUser.value = f.davPassword.value = '';
    found = d;
    byHand = false;
    provider = d.provider;
    put('imap', d.imap ?? blank(993));
    put('smtp', d.smtp ?? blank(465));
    f.caldav.value = d.caldavUrl ?? '';
    foundFor = domainOf(d.email);
  }
  const stale = () => !f.imap.value.trim() || (foundFor !== null && foundFor !== domainOf(address()));
  /** Finds out whose an address is, and what that takes. */
  async function detect() {
    const typed = address();
    const d = await api.discover(typed);
    // Meanwhile it has become another one.
    if (address() !== typed) return;
    // Its own page, unless somebody has chosen another way: an app password is for whoever asks for one.
    const own = d.kind === 'gmail' && (way === null || provider !== 'generic') ? 'gmail' : d.kind === 'microsoft' ? 'outlook' : d.kind === 'exchange' ? 'exchange' : null;
    // It is that one's as long as the domain is the same.
    if (own) return pick(own, d), (foundFor = domainOf(typed)), begin();
    const first = way === null;
    apply(d);
    way = 'password';
    draw();
    if (first) begin();
  }
  input.addEventListener('input', () => {
    const typed = address();
    if (failed) (failed = ''), draw();
    if (taken) return;
    const id = whole(typed) ? KNOWN.find((x) => x[0].test(domainOf(typed)))?.[1] : undefined;
    if (id ? id === provider : !way || foundFor === domainOf(typed)) return;
    if (!id) return leave();
    pick(id);
    // Where its servers are, and where one gets the password, while one goes on.
    if (way === 'password') void detect().catch(() => {});
  });
  // The address has moved to other servers after all.
  input.addEventListener('blur', () => void (way === 'password' && whole(address()) && stale() && detect().catch(() => {})));

  // ---------- Getting in ----------

  /** Why it didn't work. Of a shared mailbox, what somebody else has to do is said in one's own language. */
  function whyNot(e: unknown, shared?: string, by?: string) {
    if (shared && by && kindOf(e) === 'notShared') return t('sharedMailbox.closed', { email: shared, opener: by });
    if (shared && by && kindOf(e) === 'notFound') return t('sharedMailbox.none', { email: shared, opener: by });
    return errorMessage(e);
  }
  async function works(g: () => Promise<void>, no = whyNot as (e: unknown) => string) {
    if (busy) return;
    busy = true;
    failed = '';
    if (way) draw();
    else go.classList.add('busy');
    try {
      await g();
    } catch (e) {
      // Whoever gave it up knows.
      if (kindOf(e) !== 'cancelled') failed = no(e);
    } finally {
      busy = false;
      waiting = null;
      go.classList.remove('busy');
      if (el.isConnected) draw();
    }
  }
  async function got(a: Account | null) {
    if (!a) return;
    await mail.loadAccounts();
    o.done(a);
  }
  const act = () => {
    if (way === null) return whole(address()) ? works(detect) : input.focus();
    if (way === 'google' || way === 'microsoft') {
      const at = way;
      return works(async () => {
        waiting = new AbortController();
        await got(await api.addOAuthAccount(at, address() || null, waiting.signal));
      });
    }
    if (!whole(address())) return input.focus();
    if (way === 'shared') return open();
    if (!f.password.value) return f.password.focus();
    if (way === 'exchange') return works(async () => {
      await got(await api.addExchangeAccount({ email: address(), name: f.name.value.trim(), password: f.password.value, ewsUrl: f.ewsUrl.value.trim() || null, username: f.ewsUser.value.trim() || null, acceptInvalidCerts: insecure }));
    }, (e) => {
      const text = errorMessage(e);
      // Where its server is and who one is there stands further down.
      deep ||= kindOf(e) === 'notFound' || /advanced|server|address|certificate|connect|reach|found/i.test(text);
      return text;
    });
    return works(async () => {
      // Servers found for another address never get this one's password.
      if (stale()) apply(await api.discover(address()));
      const user = f.davUser.value.trim();
      if (!!user !== !!f.davPassword.value) throw { message: t('calendarSignIn.incomplete') };
      const own = user ? (found?.davSignIn ?? null) : null;
      const smtp = server('smtp');
      const config: AccountConfig = {
        auth: 'password', imap: server('imap'), smtp: smtp.host ? smtp : null, caldavUrl: f.caldav.value.trim() || own, carddavUrl: found?.carddavUrl ?? own,
        ...(own && { davUsername: user }), acceptInvalidCerts: insecure, saveSentCopy: null, bodySyncDays: null,
      };
      await got(await api.addPasswordAccount({ email: address(), name: f.name.value.trim(), provider: found?.provider ?? provider, password: f.password.value, ...(own && { davPassword: f.davPassword.value }), config }));
    }, (e) => {
      if (kindOf(e) === 'auth') return t('onboarding.errorRefused');
      deep ||= /connect|host|server|timed out|network|tls/i.test((e as { message?: string } | null)?.message ?? '');
      return errorMessage(e);
    });
  };
  /** A mailbox that opens with an account that is here. The first time, Microsoft asks the person about it. */
  function open() {
    const by = opener();
    const mailbox = { email: address(), name: f.called.value.trim() };
    if (!by) return;
    if (mail.accounts.some((a) => a.email.toLowerCase() === mailbox.email.toLowerCase())) return (failed = t('sharedMailbox.there', { email: mailbox.email })), draw();
    return works(async () => {
      if (asks) waiting = new AbortController();
      const a = asks ? await api.addOAuthAccount('microsoft', by.email, waiting!.signal, mailbox) : await api.addSharedMailbox(by.id, mailbox);
      if (a) await got(a);
      else asks = true;
    }, (e) => {
      // It has asked, and that counts: only the mailbox isn't there for them.
      if (kindOf(e) === 'notShared' || kindOf(e) === 'notFound') asks = false;
      return whyNot(e, mailbox.email, by.email);
    });
  }

  // ---------- The beginning ----------

  /** What comes next is what one writes in next. */
  function begin() {
    const next = way === 'google' || way === 'microsoft' ? el.querySelector<HTMLElement>('.adding-ends .push') : !address() ? input : way === 'password' || way === 'exchange' ? (f.name.value ? f.password : f.name) : way === 'shared' ? f.called : input;
    next?.focus({ preventScroll: true });
  }
  el.addEventListener('keydown', (e) => {
    if (composing(e) || e.key === 'Tab' || e.key === 'Enter' || ((e.ctrlKey || e.metaKey) && e.key !== 'Enter')) return;
    if (e.key === 'Escape' && (document.activeElement as HTMLElement | null)?.matches('input')) (document.activeElement as HTMLElement).blur(), e.preventDefault();
    if (e.key !== 'Escape' || e.defaultPrevented) e.stopPropagation();
  });
  void api.info().then((x) => ((info = x), way && draw()), () => {});
  // They have told Envelope their name already.
  void api.cloud?.session().then((x) => void (f.name.value ||= x?.user.name ?? ''), () => {});
  void api.accountsElsewhere().then((x) => ((elsewhere = x), x.length && !way && draw()), () => {});
  if (back?.shared) {
    pick('shared', null, true);
    input.value = back.shared.mailbox.email;
    through ??= mail.accounts.find((a) => a.email === back.shared!.through)?.id ?? null;
  } else if (back) pick(back.provider === 'google' ? 'gmail' : 'outlook', null, true);
  else if (o.shared) pick('shared', null, true);
  if (back?.error) failed = whyNot(back.error, back.shared?.mailbox.email, back.shared?.through);
  draw();
  return { el, begin, end: () => waiting?.abort(), idle: () => !busy && ![...el.querySelectorAll('input')].some((x) => x.value) };
}
