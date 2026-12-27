<script lang="ts">
  import { onDestroy, onMount, tick, untrack } from 'svelte';
  import { api } from '../api';
  import type { Account, AccountConfig, AppInfo, Discovery, FoundAccount, OAuthProvider, ReturnedMailbox, Security, ServerConfig } from '../api';
  import { opensShared, OUTLOOK } from '../stores/accountHealth.svelte';
  import { mail } from '../stores/mail.svelte';
  import { ui } from '../stores/ui.svelte';
  import { errorMessage } from '../stores/toasts.svelte';
  import { t, type MessageKey } from '../i18n';
  import { WELCOMED } from '../../desktop/marks';
  import CalendarFields from './CalendarFields.svelte';
  import Logo from './Logo.svelte';
  import WindowControls from './WindowControls.svelte';
  import { modal } from '../actions/modal';
  import { ArrowLeft, ArrowRight, Check, ChevronDown, ExternalLink, Lock, Moon, Spinner, Sun, X, ShieldCheck, Sparkles, Zap } from '../icons';

  let {
    first = false,
    returned = null,
  }: {
    first?: boolean;
    /** This tab was at a provider's page meanwhile, and that is how it went. */
    returned?: ReturnedMailbox | null;
  } = $props();
  const uid = $props.id();

  type Step = 'welcome' | 'providers' | 'oauth' | 'password' | 'exchange' | 'shared' | 'done';
  /** The page to sign in has said welcome a moment ago (src/desktop/SignIn.svelte). */
  const welcomed = __TARGET__ === 'desktop' && sessionStorage.getItem(WELCOMED) === '1';
  let step = $state<Step>(untrack(firstStep));
  let info = $state<AppInfo | null>(null);
  let email = $state(untrack(() => returned?.shared?.mailbox.email ?? ''));
  let name = $state('');
  let password = $state('');
  let busy = $state(false);
  let error = $state<string | null>(untrack(() => (returned?.error ? whyNot(returned.error, returned.shared?.mailbox.email, returned.shared?.through) : null)));
  let discovery = $state<Discovery | null>(null);
  let provider = $state('generic');
  let oauthProvider = $state<OAuthProvider>(untrack(() => returned?.provider ?? 'google'));
  let advanced = $state(false);
  let imap = $state<ServerConfig>({ host: '', port: 993, security: 'tls', username: '' });
  let smtp = $state<ServerConfig>({ host: '', port: 465, security: 'tls', username: '' });
  let caldav = $state('');
  /** Of calendars and contacts that have a sign-in of their own (`discovery.davSignIn`). */
  let davUser = $state('');
  let davPassword = $state('');
  let insecure = $state(false);
  let ewsUrl = $state('');
  let ewsUser = $state('');
  let added = $state<string | null>(untrack(() => returned?.account?.email ?? null));
  /** Ends the waiting for the provider's page. */
  let waiting: AbortController | null = null;
  onDestroy(() => waiting?.abort());
  /** Accounts set up in other mail programs on this computer, offered on the provider list. */
  let elsewhere = $state<FoundAccount[]>([]);
  /** The program the form's settings were taken from. */
  let importedFrom = $state<string | null>(null);
  /** The password step was reached through "Use an app password" for Google (its hint is ours, not discovery's). */
  let googleAppPassword = $state(false);
  /**
   * The domain whose detected settings fill the server fields. A password only goes to servers detected
   * for its own address: when the address moves to another domain they are detected again. Null when the
   * fields are empty or were chosen by hand (typed in, or "Use an app password").
   */
  let serversFor = $state<string | null>(null);

  /** Accounts at Microsoft 365 that can open a mailbox which is shared with their owner. */
  const openers = $derived(mail.accounts.filter(opensShared));
  let through = $state<number | null>(untrack(() => ui.sharedThrough ?? mail.accounts.find((a) => a.email === returned?.shared?.through)?.id ?? null));
  const opener = $derived(openers.find((a) => a.id === through) ?? openers[0]);
  /** What recipients see beside the address of the shared mailbox. */
  let sharedName = $state(untrack(() => returned?.shared?.mailbox.name ?? ''));
  /** Microsoft has to ask the person before the shared mailbox opens. */
  let asks = $state(false);

  function firstStep(): Step {
    if (returned) return returned.account ? 'done' : returned.shared ? 'shared' : 'oauth';
    if (ui.sharedThrough) return 'shared';
    return first && !welcomed ? 'welcome' : 'providers';
  }

  /** Why an account could not be added. Of a shared mailbox, what somebody else has to do is said in their language. */
  function whyNot(e: unknown, shared?: string, by?: string): string {
    const kind = (e as { kind?: string } | null)?.kind;
    if (shared && by && kind === 'notShared') return t('sharedMailbox.closed', { email: shared, opener: by });
    if (shared && by && kind === 'notFound') return t('sharedMailbox.none', { email: shared, opener: by });
    return errorMessage(e);
  }

  const blankServer = (port: number): ServerConfig => ({ host: '', port, security: 'tls', username: '' });
  const domainOf = (address: string) => address.trim().split('@')[1]?.toLowerCase() ?? '';

  /** Addresses Google or Microsoft sign-in may be offered for without asking: their own mail domains. */
  const signInDomains: Record<OAuthProvider, RegExp> = {
    google: /^(gmail|googlemail)\.com$/,
    microsoft: OUTLOOK,
  };

  /** Forgets everything that belonged to the provider chosen before: password, servers, hints and errors. */
  function reset() {
    password = '';
    error = null;
    discovery = null;
    provider = 'generic';
    advanced = false;
    imap = blankServer(993);
    smtp = blankServer(465);
    caldav = '';
    davUser = '';
    davPassword = '';
    insecure = false;
    ewsUrl = '';
    ewsUser = '';
    googleAppPassword = false;
    serversFor = null;
    importedFrom = null;
    asks = false;
  }

  function back() {
    waiting?.abort();
    reset();
    step = 'providers';
  }

  onMount(async () => {
    info = await api.info().catch(() => null);
    // They have told Envelope their name already.
    const known = (await api.cloud?.session().catch(() => null))?.user.name;
    if (known) name ||= known;
  });

  // Looked for again each time the list shows: an account just added drops out.
  $effect(() => {
    if (step !== 'providers') return;
    api
      .accountsElsewhere()
      .then((found) => (elsewhere = found))
      .catch(() => (elsewhere = []));
  });

  /** Offered by Envelope, and not by this server: there is no other way in at Microsoft. */
  const closed = (id: string) => id === 'outlook' && info?.microsoftConfigured === false;
  const providers = $derived([
    { id: 'gmail', name: 'Google', sub: 'Gmail & Workspace' },
    { id: 'outlook', name: 'Microsoft', sub: closed('outlook') ? t('cloud.connect.notOffered', { provider: 'Microsoft' }) : 'Outlook & Microsoft 365' },
    ...(openers.length ? [{ id: 'shared', name: t('sharedMailbox.name'), sub: t('sharedMailbox.tile') }] : []),
    { id: 'exchange', name: 'Exchange', sub: t('onboarding.providerExchangeSub') },
    { id: 'icloud', name: 'iCloud', sub: 'iCloud Mail' },
    { id: 'yahoo', name: 'Yahoo', sub: 'Yahoo & AOL' },
    { id: 'fastmail', name: 'Fastmail', sub: 'Fastmail' },
    { id: 'generic', name: t('onboarding.providerOther'), sub: 'IMAP / SMTP' },
  ]);

  // Also without any mail account: signing out is behind it, for one.
  const close = () => ui.close();

  /**
   * Opens a provider's form with nothing left from the one before. `detected` is what discovery found
   * for the address typed: the sign-in of the provider it belongs to may suggest it.
   */
  function pick(id: string, detected: Discovery | null = null) {
    const typed = email.trim();
    reset();
    provider = id;
    if (id === 'gmail' || id === 'outlook') {
      oauthProvider = id === 'gmail' ? 'google' : 'microsoft';
      // Never suggest an address of another provider to Google or Microsoft.
      const kind = id === 'gmail' ? 'gmail' : 'microsoft';
      if (detected?.kind !== kind && !signInDomains[oauthProvider].test(domainOf(typed))) email = '';
      // The server has no sign-in for Google: the way that works, at once.
      if (id === 'gmail' && info?.googleConfigured === false) return useAppPassword();
      step = 'oauth';
    } else if (id === 'exchange' || id === 'shared') {
      step = id;
    } else {
      step = 'password';
    }
  }

  /** Opens the form for an account set up in another mail program, filled in with what that program knows. */
  function useFound(f: FoundAccount) {
    pick(f.kind === 'google' ? 'gmail' : f.kind === 'microsoft' ? 'outlook' : f.kind === 'exchange' ? 'exchange' : 'generic');
    // The address is the provider's own: its other program signs in there.
    email = f.email;
    name = f.name;
    importedFrom = f.source;
    if (f.kind === 'exchange') ewsUrl = f.ewsUrl ?? '';
    if (f.kind === 'imap' && f.imap) {
      imap = { ...f.imap };
      smtp = f.smtp ? { ...f.smtp } : blankServer(465);
      // The servers that program uses for this address; another address finds its own again.
      serversFor = domainOf(f.email);
    }
  }

  /** Fills the server fields with what is found for the address; on the provider list it also picks the provider. */
  async function detect() {
    if (!email.includes('@')) return;
    const typed = email.trim();
    busy = true;
    error = null;
    try {
      const d = await api.discover(typed);
      // The address changed while discovery ran: its answer is for another one.
      if (email.trim() !== typed) return;
      // Google's own page, unless another way was chosen: an app password is for whoever asks for one.
      if (d.kind === 'gmail' && (step === 'providers' || provider !== 'generic')) return pick('gmail', d);
      if (d.kind === 'microsoft') return pick('outlook', d);
      if (d.kind === 'exchange') return pick('exchange', d);
      applyDiscovery(d);
      step = 'password';
    } catch (e) {
      error = errorMessage(e);
    } finally {
      busy = false;
    }
  }

  /** Takes servers, provider and hints from discovery, replacing whatever was there. */
  function applyDiscovery(d: Discovery) {
    // Neither do these go to another provider.
    if (d.davSignIn !== discovery?.davSignIn) davUser = davPassword = '';
    discovery = d;
    googleAppPassword = false;
    provider = d.provider;
    imap = d.imap ? { ...d.imap } : blankServer(993);
    smtp = d.smtp ? { ...d.smtp } : blankServer(465);
    caldav = d.caldavUrl ?? '';
    serversFor = domainOf(d.email);
  }

  /** The server fields don't belong to the address (empty, or detected for another domain). */
  const serversStale = () => !imap.host || (serversFor !== null && serversFor !== domainOf(email));

  /** Typed into a server field: the user's choice, kept when the address changes. */
  function serversEdited() {
    serversFor = null;
  }

  async function startOAuth() {
    busy = true;
    error = null;
    waiting = new AbortController();
    try {
      const account = await api.addOAuthAccount(oauthProvider, email.trim() || null, waiting.signal);
      added = account.email;
      await mail.loadAccounts();
      step = 'done';
    } catch (e) {
      // Given up by the person: no error.
      if ((e as { kind?: string })?.kind !== 'cancelled') error = errorMessage(e);
    } finally {
      busy = false;
      waiting = null;
    }
  }

  /** Adds a mailbox that opens with an account that is here; the first time, Microsoft asks the person about it. */
  async function submitShared() {
    const by = opener;
    const mailbox = { email: email.trim(), name: sharedName.trim() };
    if (!by || busy || !mailbox.email.includes('@')) return;
    if (mail.accounts.some((a) => a.email.toLowerCase() === mailbox.email.toLowerCase())) {
      error = t('sharedMailbox.there', { email: mailbox.email });
      return;
    }
    busy = true;
    error = null;
    try {
      let account: Account | null;
      if (asks) {
        waiting = new AbortController();
        account = await api.addOAuthAccount('microsoft', by.email, waiting.signal, mailbox);
      } else {
        account = await api.addSharedMailbox(by.id, mailbox);
      }
      if (!account) {
        asks = true;
        return;
      }
      added = account.email;
      await mail.loadAccounts();
      step = 'done';
    } catch (e) {
      const kind = (e as { kind?: string })?.kind;
      if (kind === 'cancelled') return;
      // Microsoft has asked, and that counts: only the mailbox is not there for them.
      if (kind === 'notShared' || kind === 'notFound') asks = false;
      error = whyNot(e, mailbox.email, by.email);
    } finally {
      busy = false;
      waiting = null;
    }
  }

  function useAppPassword() {
    provider = provider === 'outlook' ? 'outlook' : 'gmail';
    imap = provider === 'gmail' ? { host: 'imap.gmail.com', port: 993, security: 'tls', username: '' } : { host: 'outlook.office365.com', port: 993, security: 'tls', username: '' };
    smtp = provider === 'gmail' ? { host: 'smtp.gmail.com', port: 465, security: 'tls', username: '' } : { host: 'smtp.office365.com', port: 587, security: 'startTls', username: '' };
    discovery = { email, provider, providerName: provider === 'gmail' ? 'Gmail' : 'Outlook', kind: 'imap', auth: 'password', imap, smtp, caldavUrl: null, carddavUrl: null, passwordHint: null, passwordHelpUrl: provider === 'gmail' ? 'https://myaccount.google.com/apppasswords' : null };
    googleAppPassword = provider === 'gmail';
    // Chosen for the provider, not the domain (Workspace and Microsoft 365 addresses have their own).
    serversFor = null;
    step = 'password';
  }

  /** From the form for an app password to Google's own page, with the address typed. */
  function useGoogle() {
    const typed = email;
    pick('gmail');
    email = typed;
  }

  async function submitPassword() {
    if (!email.includes('@') || !password) {
      error = t('onboarding.errorMissingCredentials');
      return;
    }
    busy = true;
    error = null;
    try {
      // Servers detected for another address never get this one's password.
      if (serversStale()) applyDiscovery(await api.discover(email.trim()));
      const davUsername = davUser.trim();
      if (!!davUsername !== !!davPassword) {
        error = t('calendarSignIn.incomplete');
        return;
      }
      const own = davUsername ? (discovery?.davSignIn ?? null) : null;
      const config: AccountConfig = {
        auth: 'password',
        imap: { ...imap },
        smtp: smtp.host ? { ...smtp } : null,
        caldavUrl: caldav.trim() || own,
        carddavUrl: discovery?.carddavUrl ?? own,
        ...(own && { davUsername }),
        acceptInvalidCerts: insecure,
        saveSentCopy: null,
        bodySyncDays: null,
      };
      const account = await api.addPasswordAccount({ email: email.trim(), name: name.trim(), provider: discovery?.provider ?? provider, password, ...(own && { davPassword }), config });
      added = account.email;
      await mail.loadAccounts();
      step = 'done';
    } catch (e) {
      const { kind, message = '' } = (e ?? {}) as { kind?: string; message?: string };
      const refused = kind === 'auth';
      error = refused ? t('onboarding.errorRefused') : errorMessage(e);
      advanced = advanced || (!refused && /connect|host|server|timed out|network|tls/i.test(message));
    } finally {
      busy = false;
    }
  }

  async function submitExchange() {
    if (!email.includes('@') || !password) {
      error = t('onboarding.errorMissingCredentials');
      return;
    }
    busy = true;
    error = null;
    try {
      const account = await api.addExchangeAccount({
        email: email.trim(),
        name: name.trim(),
        password,
        ewsUrl: ewsUrl.trim() || null,
        username: ewsUser.trim() || null,
        acceptInvalidCerts: insecure,
      });
      added = account.email;
      await mail.loadAccounts();
      step = 'done';
    } catch (e) {
      error = errorMessage(e);
      // Server addresses, user names and certificates are set under Advanced.
      const kind = e && typeof e === 'object' && 'kind' in e ? (e as { kind: unknown }).kind : null;
      advanced = advanced || kind === 'notFound' || /advanced|server|address|certificate|connect|reach|found/i.test(error);
    } finally {
      busy = false;
    }
  }

  // Switching security moves a standard port to its counterpart; a custom port stays.
  function securityPort(kind: 'imap' | 'smtp', sec: Security) {
    if (kind === 'imap') {
      if ([993, 143].includes(imap.port)) imap.port = sec === 'tls' ? 993 : 143;
    } else if ([465, 587, 25].includes(smtp.port)) {
      smtp.port = sec === 'tls' ? 465 : 587;
    }
  }

  /** The server settings open above it, and on a phone it would stand below the screen. */
  const seen = (node: HTMLElement) => void tick().then(() => node.scrollIntoView({ block: 'nearest' }));

  // Which password a provider wants. Of any other the engine may say something, in English.
  const providerHints: Record<string, MessageKey> = {
    icloud: 'onboarding.hintIcloud',
    yahoo: 'onboarding.hintYahoo',
    fastmail: 'onboarding.hintFastmail',
    infomaniak: 'onboarding.hintInfomaniak',
    aol: 'onboarding.hintAppPassword',
    yandex: 'onboarding.hintAppPassword',
    mailru: 'onboarding.hintAppPassword',
    zoho: 'onboarding.hintTwoFactor',
    gmx: 'onboarding.hintImapFirst',
    webde: 'onboarding.hintImapFirst',
    qq: 'onboarding.hintAuthCode',
    netease: 'onboarding.hintAuthCode',
  };
  const providerName = $derived(providers.find((p) => p.id === provider)?.name ?? discovery?.providerName ?? 'IMAP');
  const hint = $derived.by(() => {
    // Without Google's page it is the only way; what the engine says of it speaks of another one.
    if (googleAppPassword || (discovery?.provider === 'gmail' && !info?.googleConfigured)) return t('onboarding.hintGoogleAppPassword');
    const key: MessageKey | undefined = providerHints[discovery?.provider ?? provider];
    return key ? t(key, { provider: providerName }) : (discovery?.passwordHint ?? null);
  });
  const oauthConfigured = $derived(oauthProvider === 'google' ? info?.googleConfigured : info?.microsoftConfigured);
</script>

<div class="screen" class:first role="dialog" aria-labelledby="{uid}-title" tabindex="-1" use:modal>
  <div class="drag" data-tauri-drag-region>
    <span class="grow" data-tauri-drag-region></span>
    <button class="icon-btn" aria-label={t('common.close')} onclick={close}><X size={18} /></button>
    <WindowControls />
  </div>

  <div class="card">
    {#if step === 'welcome'}
      <div class="welcome">
        <div class="logo-wrap"><Logo size={56} /></div>
        <h1 id="{uid}-title">{t('onboarding.welcomeTitle')}</h1>
        <p class="lead">{t('onboarding.welcomeLead')}</p>
        <div class="features">
          <div><Zap size={18} /><span><b>{t('onboarding.featureInstant')}</b>{t('onboarding.featureInstantDesc')}</span></div>
          <div><ShieldCheck size={18} /><span><b>{t('onboarding.featurePrivate')}</b>{t('onboarding.featurePrivateDesc')}</span></div>
          <div><Sparkles size={18} /><span><b>{t('onboarding.featureSmart')}</b>{t('onboarding.featureSmartDesc')}</span></div>
        </div>
        <button class="btn primary lg" onclick={() => (step = 'providers')}>{t('onboarding.getStarted')} <ArrowRight size={16} /></button>
      </div>
    {:else if step === 'providers'}
      <h2 id="{uid}-title">{t('onboarding.addAccountTitle')}</h2>
      <p class="sub">{t('onboarding.addAccountSub')}</p>
      <form class="detect" onsubmit={(e) => { e.preventDefault(); detect(); }}>
        <input class="input lg" type="email" placeholder={t('onboarding.emailPlaceholder')} aria-label={t('onboarding.emailLabel')} bind:value={email} autocomplete="email" spellcheck="false" />
        <button class="btn primary" type="submit" disabled={busy || !email.includes('@')}>
          {#if busy}<span class="spin"><Spinner size={15} /></span>{:else}{t('common.continue')}{/if}
        </button>
      </form>
      {#if elsewhere.length}
        <div class="found">
          <span class="found-title">{t('onboarding.foundTitle')}</span>
          {#each elsewhere as f (`${f.source} ${f.email}`)}
            <button class="found-row" onclick={() => useFound(f)}>
              <span class="found-who"><b>{f.email}</b><small>{t('onboarding.foundIn', { source: f.source })}</small></span>
              <span class="found-add">{t('onboarding.foundAdd')} <ArrowRight size={14} /></span>
            </button>
          {/each}
        </div>
      {/if}
      <div class="grid">
        {#each providers as p (p.id)}
          <button class="prov" onclick={() => pick(p.id)} disabled={closed(p.id)}>
            <span class="pname">{p.name}</span>
            <span class="psub">{p.sub}</span>
          </button>
        {/each}
      </div>
      {#if error}<p class="error" role="alert" use:seen>{error}</p>{/if}
    {:else if step === 'oauth'}
      <button class="back" onclick={back}><ArrowLeft size={15} /> {t('common.back')}</button>
      <h2 id="{uid}-title">{t('onboarding.oauthTitle', { provider: oauthProvider === 'google' ? 'Google' : 'Microsoft' })}</h2>
      <p class="sub">{importedFrom ? t('onboarding.importedSignIn', { source: importedFrom }) : t('cloud.connect.intro', { provider: oauthProvider === 'google' ? 'Google' : 'Microsoft' })}</p>
      <label class="label" for="ob-email">{t('onboarding.oauthEmailLabel')}</label>
      <input id="ob-email" class="input" type="email" placeholder={oauthProvider === 'google' ? t('onboarding.oauthEmailPlaceholderGoogle') : t('onboarding.oauthEmailPlaceholderMicrosoft')} bind:value={email} />
      {#if oauthConfigured === false}
        <div class="note"><Lock size={15} /><span>{t('cloud.connect.notOffered', { provider: oauthProvider === 'google' ? 'Google' : 'Microsoft' })}</span></div>
      {/if}
      <div class="actions">
        <button class="btn primary lg" disabled={busy || oauthConfigured === false} onclick={startOAuth}>
          {#if busy}<span class="spin"><Spinner size={16} /></span> {t('cloud.connect.waiting', { provider: oauthProvider === 'google' ? 'Google' : 'Microsoft' })}{:else}{api.platform === 'web' ? t('common.continue') : t('onboarding.oauthContinue')} <ExternalLink size={15} />{/if}
        </button>
        {#if busy}
          <button class="btn" onclick={() => waiting?.abort()}>{t('common.cancel')}</button>
        {:else if oauthProvider === 'google'}
          <button class="btn ghost" onclick={useAppPassword}>{t('onboarding.useAppPassword')}</button>
        {:else if openers.length}
          <button class="btn ghost" onclick={() => pick('shared')}>{t('sharedMailbox.title')}</button>
        {/if}
      </div>
      {#if error}<p class="error" role="alert" use:seen>{error}</p>{/if}
      {#if oauthProvider === 'microsoft' && !openers.length && oauthConfigured}<p class="sub after">{t('sharedMailbox.first')}</p>{/if}
    {:else if step === 'shared'}
      <button class="back" onclick={back}><ArrowLeft size={15} /> {t('common.back')}</button>
      <h2 id="{uid}-title">{t('sharedMailbox.title')}</h2>
      <p class="sub">{t('sharedMailbox.text')}</p>
      <form class="form" onsubmit={(e) => { e.preventDefault(); submitShared(); }}>
        <div>
          <label class="label" for="sh-email">{t('sharedMailbox.email')}</label>
          <input id="sh-email" class="input" type="email" bind:value={email} placeholder="info@company.com" autocomplete="off" autocapitalize="off" spellcheck="false" />
        </div>
        <div>
          <label class="label" for="sh-name">{t('sharedMailbox.senderName')}</label>
          <input id="sh-name" class="input" bind:value={sharedName} autocomplete="off" />
        </div>
        {#if openers.length > 1}
          <div>
            <label class="label" for="sh-with">{t('sharedMailbox.with')}</label>
            <select id="sh-with" class="input" value={opener?.id} onchange={(e) => { through = Number(e.currentTarget.value); asks = false; }}>
              {#each openers as a (a.id)}<option value={a.id}>{a.email}</option>{/each}
            </select>
          </div>
        {/if}
        {#if asks}<div class="note" role="status"><Lock size={15} /><span>{t('sharedMailbox.asks')}</span></div>{/if}
        {#if error}<p class="error" role="alert" use:seen>{error}</p>{/if}
        <div class="actions">
          <button class="btn primary lg" type="submit" disabled={busy || !opener || !email.includes('@')}>
            {#if busy}<span class="spin"><Spinner size={16} /></span> {asks ? t('cloud.connect.waiting', { provider: 'Microsoft' }) : t('sharedMailbox.looking')}
            {:else if asks}{t('sharedMailbox.continue')} <ExternalLink size={15} />{:else}{t('onboarding.addAccount')}{/if}
          </button>
          {#if busy && asks}<button class="btn" type="button" onclick={() => waiting?.abort()}>{t('common.cancel')}</button>{/if}
        </div>
      </form>
    {:else if step === 'password'}
      <button class="back" onclick={back}><ArrowLeft size={15} /> {t('common.back')}</button>
      <h2 id="{uid}-title">{provider === 'generic' ? t('onboarding.passwordTitleGeneric') : t('onboarding.passwordTitle', { provider: providerName })}</h2>
      {#if importedFrom}<p class="sub">{t('onboarding.importedPassword', { source: importedFrom })}</p>{/if}
      {#if hint}
        <div class="note">
          <Lock size={15} />
          <span>{hint}
            {#if discovery?.passwordHelpUrl}<button class="inline-link" onclick={() => api.openUrl(discovery!.passwordHelpUrl!)}>{t('common.open')}</button>{/if}
          </span>
        </div>
      {/if}
      {#if provider === 'gmail' && info?.googleConfigured}
        <button class="btn google" onclick={useGoogle}>{t('onboarding.oauthTitle', { provider: 'Google' })} <ArrowRight size={14} /></button>
      {/if}
      <form class="form" onsubmit={(e) => { e.preventDefault(); submitPassword(); }}>
        <div>
          <label class="label" for="pw-name">{t('onboarding.yourName')}</label>
          <input id="pw-name" class="input" bind:value={name} placeholder={t('onboarding.namePlaceholder')} autocomplete="name" />
        </div>
        <div>
          <label class="label" for="pw-email">{t('onboarding.emailLabel')}</label>
          <input id="pw-email" class="input" type="email" bind:value={email} placeholder={t('onboarding.emailPlaceholder')} onblur={() => email.includes('@') && serversStale() && detect()} spellcheck="false" />
        </div>
        <div>
          <label class="label" for="pw-pass">{provider === 'generic' ? t('onboarding.passwordLabel') : t('onboarding.appPasswordLabel')}</label>
          <input id="pw-pass" class="input" type="password" bind:value={password} autocomplete="current-password" />
        </div>

        {#if discovery?.davSignIn}
          <div class="adv" role="group" aria-labelledby="{uid}-dav">
            <span class="srv-title" id="{uid}-dav">{t('calendarSignIn.optional')}</span>
            <CalendarFields server={discovery.davSignIn} bind:username={davUser} bind:password={davPassword} />
          </div>
        {/if}

        <button type="button" class="adv-toggle" onclick={() => (advanced = !advanced)}>
          <span class="chev" class:open={advanced}><ChevronDown size={14} /></span> {t('onboarding.serverSettings')}
        </button>
        {#if advanced}
          <div class="adv">
            <div class="srv">
              <span class="srv-title">{t('onboarding.incomingServer')}</span>
              <input class="input" placeholder="imap.example.com" aria-label={t('onboarding.incomingServer')} bind:value={imap.host} oninput={serversEdited} />
              <input class="input port" type="number" aria-label={t('accountSettings.port')} bind:value={imap.port} oninput={serversEdited} />
              <select class="input sec" aria-label={t('accountSettings.security')} bind:value={imap.security} onchange={() => { serversEdited(); securityPort('imap', imap.security); }}>
                <option value="tls">SSL/TLS</option><option value="startTls">STARTTLS</option><option value="none">{t('onboarding.securityNone')}</option>
              </select>
              <input class="input" placeholder={t('onboarding.usernamePlaceholder')} aria-label={t('onboarding.usernamePlaceholder')} bind:value={imap.username} oninput={serversEdited} />
            </div>
            <div class="srv">
              <span class="srv-title">{t('onboarding.outgoingServer')}</span>
              <input class="input" placeholder="smtp.example.com" aria-label={t('onboarding.outgoingServer')} bind:value={smtp.host} oninput={serversEdited} />
              <input class="input port" type="number" aria-label={t('accountSettings.port')} bind:value={smtp.port} oninput={serversEdited} />
              <select class="input sec" aria-label={t('accountSettings.security')} bind:value={smtp.security} onchange={() => { serversEdited(); securityPort('smtp', smtp.security); }}>
                <option value="tls">SSL/TLS</option><option value="startTls">STARTTLS</option><option value="none">{t('onboarding.securityNone')}</option>
              </select>
              <input class="input" placeholder={t('onboarding.usernamePlaceholder')} aria-label={t('onboarding.usernamePlaceholder')} bind:value={smtp.username} oninput={serversEdited} />
            </div>
            <div>
              <label class="label" for="pw-caldav">{t('onboarding.caldavLabel')}</label>
              <input id="pw-caldav" class="input" bind:value={caldav} placeholder="https://caldav.example.com" />
            </div>
            <label class="check"><input type="checkbox" bind:checked={insecure} /> {t('onboarding.acceptSelfSigned')}</label>
          </div>
        {/if}

        {#if error}<p class="error" role="alert" use:seen>{error}</p>{/if}
        <div class="actions">
          <button class="btn primary lg" type="submit" disabled={busy}>
            {#if busy}<span class="spin"><Spinner size={16} /></span> {t('onboarding.connecting')}{:else}{t('onboarding.addAccount')}{/if}
          </button>
        </div>
      </form>
    {:else if step === 'exchange'}
      <button class="back" onclick={back}><ArrowLeft size={15} /> {t('common.back')}</button>
      <h2 id="{uid}-title">{t('onboarding.exchangeTitle')}</h2>
      {#if importedFrom}<p class="sub">{t('onboarding.importedPassword', { source: importedFrom })}</p>{/if}
      <div class="note">
        <Lock size={15} />
        <span>{t('onboarding.exchangeNote')}</span>
      </div>
      <form class="form" onsubmit={(e) => { e.preventDefault(); submitExchange(); }}>
        <div>
          <label class="label" for="ex-name">{t('onboarding.yourName')}</label>
          <input id="ex-name" class="input" bind:value={name} placeholder={t('onboarding.namePlaceholder')} autocomplete="name" />
        </div>
        <div>
          <label class="label" for="ex-email">{t('onboarding.workEmailLabel')}</label>
          <input id="ex-email" class="input" type="email" bind:value={email} placeholder={t('onboarding.workEmailPlaceholder')} autocomplete="email" spellcheck="false" />
        </div>
        <div>
          <label class="label" for="ex-pass">{t('onboarding.passwordLabel')}</label>
          <input id="ex-pass" class="input" type="password" bind:value={password} autocomplete="current-password" />
        </div>

        <button type="button" class="adv-toggle" onclick={() => (advanced = !advanced)}>
          <span class="chev" class:open={advanced}><ChevronDown size={14} /></span> {t('onboarding.advanced')}
        </button>
        {#if advanced}
          <div class="adv">
            <div>
              <label class="label" for="ex-url">{t('onboarding.serverLabel')}</label>
              <input id="ex-url" class="input" bind:value={ewsUrl} placeholder="mail.company.com" spellcheck="false" />
              <span class="field-hint">{t('onboarding.serverHint')}</span>
            </div>
            <div>
              <label class="label" for="ex-user">{t('onboarding.userNameLabel')}</label>
              <input id="ex-user" class="input" bind:value={ewsUser} placeholder={t('onboarding.userNamePlaceholder')} autocomplete="username" spellcheck="false" />
            </div>
            <label class="check"><input type="checkbox" bind:checked={insecure} /> {t('onboarding.acceptSelfSigned')}</label>
          </div>
        {/if}

        {#if error}<p class="error" role="alert" use:seen>{error}</p>{/if}
        <div class="actions">
          <button class="btn primary lg" type="submit" disabled={busy}>
            {#if busy}<span class="spin"><Spinner size={16} /></span> {ewsUrl.trim() ? t('onboarding.signingIn') : t('onboarding.findingServer')}{:else}{t('onboarding.addAccount')}{/if}
          </button>
        </div>
      </form>
    {:else}
      <div class="welcome">
        <div class="success"><Check size={26} strokeWidth={2.25} /></div>
        <h1 id="{uid}-title">{t('onboarding.doneTitle')}</h1>
        <p class="lead">{t('onboarding.doneLead', { email: added ?? '' })}</p>
        <div class="themes">
          <button class:on={ui.settings.theme === 'light'} onclick={() => ui.set('theme', 'light')}><Sun size={16} /> {t('onboarding.themeLight')}</button>
          <button class:on={ui.settings.theme === 'dark'} onclick={() => ui.set('theme', 'dark')}><Moon size={16} /> {t('onboarding.themeDark')}</button>
          <button class:on={ui.settings.theme === 'system'} onclick={() => ui.set('theme', 'system')}>{t('onboarding.themeAuto')}</button>
        </div>
        <div class="actions center">
          <button class="btn ghost" onclick={() => { back(); email = ''; name = ''; sharedName = ''; }}>{t('onboarding.addAnotherAccount')}</button>
          <button class="btn primary lg" onclick={() => ui.close()}>{t('onboarding.openEnvelope')} <ArrowRight size={16} /></button>
        </div>
      </div>
    {/if}
  </div>
</div>

<style>
  .screen {
    position: fixed;
    inset: 0;
    z-index: 1200;
    display: grid;
    place-items: center;
    background: color-mix(in oklab, var(--overlay) 100%, transparent);
    animation: fade-in var(--dur);
    overflow: auto;
  }
  .google {
    margin-bottom: 18px;
  }
  .screen.first {
    background: var(--bg-app);
  }
  .drag {
    position: fixed;
    top: 0;
    left: 0;
    right: 0;
    height: 52px;
    display: flex;
    align-items: center;
    padding: 0 12px;
    gap: 4px;
  }
  .grow {
    flex: 1;
    align-self: stretch;
  }
  .card {
    width: min(560px, 92vw);
    margin: 70px 0 40px;
    padding: 30px 32px;
    border-radius: var(--r-lg);
    background: var(--bg-elevated);
    box-shadow: var(--shadow-lg);
    animation: pop-in var(--dur-slow) var(--ease-out);
  }
  .welcome {
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
  }
  .logo-wrap {
    margin-bottom: 18px;
  }
  h1 {
    margin: 0 0 8px;
    font-size: var(--text-2xl);
    font-weight: 600;
    letter-spacing: -0.01em;
  }
  h2 {
    margin: 0 0 6px;
    font-size: var(--text-xl);
    font-weight: 600;
    letter-spacing: -0.01em;
  }
  .lead {
    margin: 0 0 22px;
    color: var(--text-2);
    font-size: var(--text-md);
    max-width: 400px;
    line-height: 1.55;
  }
  .sub {
    margin: 0 0 18px;
    color: var(--text-2);
    line-height: 1.55;
  }
  .sub.after {
    margin: 18px 0 0;
    font-size: var(--text-sm);
    color: var(--text-3);
  }
  .features {
    display: grid;
    gap: 14px;
    text-align: left;
    margin: 6px 0 28px;
    padding: 16px 0 0;
    border-top: 1px solid var(--border);
    width: 100%;
  }
  .features div {
    display: flex;
    gap: 12px;
    align-items: flex-start;
    color: var(--text-3);
  }
  .features span {
    color: var(--text-2);
    line-height: 1.45;
  }
  .features b {
    display: block;
    color: var(--text);
    font-weight: 600;
  }
  .detect {
    display: flex;
    gap: 8px;
    margin-bottom: 18px;
  }
  .detect .input {
    height: 40px;
    font-size: var(--text-md);
  }
  .detect .btn {
    height: 40px;
    padding: 0 18px;
  }
  .found {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-bottom: 16px;
  }
  .found-title {
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--text-2);
  }
  .found-row {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 14px;
    border-radius: var(--r-lg);
    background: var(--bg-sunken);
    box-shadow: inset 0 0 0 1px var(--border);
    text-align: left;
    transition: background var(--dur-fast), box-shadow var(--dur-fast);
  }
  .found-row:hover {
    background: var(--bg-hover);
    box-shadow: inset 0 0 0 1px var(--border-strong);
  }
  .found-who {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .found-who b {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .found-who small {
    font-size: var(--text-sm);
    color: var(--text-3);
  }
  .found-add {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-weight: 600;
    color: var(--accent-text);
  }
  /* The providers: a list of names, each with what it covers. */
  .grid {
    display: flex;
    flex-direction: column;
    border-top: 1px solid var(--border);
  }
  .prov {
    display: flex;
    align-items: baseline;
    gap: 12px;
    min-height: 42px;
    padding: 10px 8px;
    border-bottom: 1px solid var(--border);
    text-align: left;
    transition: background var(--dur-fast);
  }
  .prov:hover {
    background: var(--bg-hover);
  }
  .pname {
    flex-shrink: 0;
    font-weight: 500;
  }
  .psub {
    flex: 1;
    min-width: 0;
    text-align: right;
    font-size: var(--text-sm);
    color: var(--text-3);
    overflow-wrap: anywhere;
  }
  .back {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--text-3);
    font-weight: 500;
    margin-bottom: 14px;
  }
  .back:hover {
    color: var(--text);
  }
  .note {
    display: flex;
    gap: 10px;
    align-items: flex-start;
    padding: 12px 14px;
    margin: 12px 0 16px;
    border-radius: var(--r-lg);
    background: var(--bg-sunken);
    color: var(--text-2);
    line-height: 1.5;
  }
  .note :global(svg) {
    flex-shrink: 0;
    margin-top: 2px;
    color: var(--text-3);
  }
  .inline-link {
    color: var(--accent-text);
    font-weight: 600;
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .form {
    display: grid;
    gap: 14px;
  }
  .adv-toggle {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--text-2);
    font-weight: 500;
    justify-self: start;
  }
  .chev {
    display: grid;
    transform: rotate(-90deg);
    transition: transform var(--dur);
  }
  .chev.open {
    transform: none;
  }
  .adv {
    display: grid;
    gap: 14px;
    padding: 14px;
    border-radius: var(--r-lg);
    box-shadow: inset 0 0 0 1px var(--border-strong);
    animation: fade-in var(--dur);
  }
  .srv {
    display: grid;
    grid-template-columns: 1fr 80px 120px;
    gap: 8px;
  }
  .srv-title {
    grid-column: 1 / -1;
    font-weight: 600;
    font-size: var(--text-sm);
    color: var(--text-2);
  }
  .srv input:last-child {
    grid-column: 1 / -1;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--text-2);
  }
  .field-hint {
    display: block;
    margin-top: 6px;
    font-size: var(--text-sm);
    color: var(--text-3);
    line-height: 1.45;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    align-items: center;
    margin-top: 18px;
  }
  .actions.center {
    justify-content: center;
  }
  .error {
    margin: 12px 0 0;
    padding: 10px 12px;
    border-radius: var(--r-lg);
    background: var(--red-soft);
    color: var(--red);
    line-height: 1.45;
    user-select: text;
  }
  .spin {
    display: grid;
    animation: spin 0.9s linear infinite;
  }
  .success {
    width: 56px;
    height: 56px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    margin-bottom: 18px;
    color: var(--green);
    box-shadow: inset 0 0 0 1.75px var(--green);
  }
  .themes {
    display: flex;
    gap: 2px;
    padding: 2px;
    border-radius: var(--r);
    box-shadow: inset 0 0 0 1px var(--border-strong);
  }
  .themes button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 32px;
    padding: 0 14px;
    border-radius: var(--r-lg);
    font-weight: 500;
    color: var(--text-2);
  }
  .themes button.on {
    background: var(--bg-active);
    color: var(--text);
  }
</style>
