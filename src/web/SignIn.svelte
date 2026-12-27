<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import About from './About.svelte';
  import Logo from '../lib/components/Logo.svelte';
  import RecoveryCode from '../lib/components/cloud/RecoveryCode.svelte';
  import type { CloudSession, OAuthProvider, SignInMethods } from '../lib/api/types';
  import { json, ownPath, type Failure } from '../lib/cloud/http';
  import ProviderButton from '../lib/components/cloud/ProviderButton.svelte';
  import { makePasskey, passkeysWork, usePasskey } from '../lib/cloud/passkeys';
  import { sessionOf } from '../lib/cloud/account';
  import { isOwn, keepsHere, setOwn, UNWRITTEN } from '../lib/cloud/person';
  import { signInBehind, signInError } from '../lib/cloud/provider';
  import { t, type MessageKey } from '../lib/i18n';
  import { ArrowLeft, KeyRound, Spinner } from '../lib/icons';

  let {
    again,
    error: why,
    provider,
    unwritten = null,
    onbegin,
    onsigned,
  }: {
    /** The person whose session ended while the app was open: it is still there behind this page. */
    again: CloudSession['user'] | null;
    /** What went wrong at a provider (`?signInError=`), and at which. */
    error: string | null;
    provider: string | null;
    /** The page was loaded again while a new account's recovery code was shown. */
    unwritten?: CloudSession | null;
    /** Somebody is about to be signed in. */
    onbegin: () => void;
    onsigned: (session: CloudSession) => void;
  } = $props();
  const uid = $props.id();

  const params = new URLSearchParams(location.search);
  const invited = params.get('invite') ?? '';

  type Step = 'sign-in' | 'create' | 'recovery' | 'write-down' | 'new-passkey';
  let step = $state<Step>(untrack(() => (unwritten ? 'write-down' : !again && (invited || why === 'invite') ? 'create' : 'sign-in')));
  let methods = $state<SignInMethods | null>(null);
  let busy = $state<string | null>(null);
  let error = $state<string | null>(untrack(() => (why ? signInError(why, provider) : null)));
  let name = $state('');
  let invite = $state(invited);
  let code = $state('');
  let own = $state(isOwn());
  let recovery = $state('');
  let session = $state<CloudSession | null>(untrack(() => unwritten));

  const canPasskey = passkeysWork();
  /** Said where people come by themselves; in the installed app they know. */
  const about = untrack(() => !again) && location.pathname === '/' && !matchMedia('(display-mode: standalone)').matches;
  const providers = $derived((['google', 'microsoft'] as OAuthProvider[]).filter((p) => methods?.[p]));
  const nameOf = (p: OAuthProvider) => (p === 'google' ? 'Google' : 'Microsoft');
  const needsInvite = $derived(methods?.signUps === 'invite');

  async function load() {
    try {
      methods = await json<SignInMethods>('/api/session/methods', { anybody: true });
    } catch (e) {
      error = (e as Failure).message;
    }
  }
  onMount(() => void (unwritten ? writeDown() : load()));

  /** What the server refuses here means one thing on each page. */
  const REFUSED: Partial<Record<Step, MessageKey>> = { 'sign-in': 'cloud.passkeyUnknown', create: 'cloud.signIn.wrongInvite', recovery: 'cloud.recovery.wrong' };
  function inWords(e: Failure): string {
    const refused = e.kind === 'forbidden' && !(step === 'create' && !needsInvite) && REFUSED[step];
    return refused ? t(refused) : (e.message ?? t('common.somethingWentWrong'));
  }

  /** Runs one way of signing in. */
  async function run(what: string, work: () => Promise<void>) {
    if (busy) return;
    busy = what;
    error = null;
    setOwn(own);
    onbegin();
    try {
      await work();
    } catch (e) {
      // Whoever gave up waiting knows.
      if (!waiting?.signal.aborted) error = inWords(e as Failure);
    } finally {
      busy = null;
      waiting = null;
    }
  }

  type Started = { id: string; options: { publicKey: Record<string, unknown> } };
  const post = <T,>(path: string, body: object) => json<T>(path, { body, anybody: true });

  const withPasskey = () =>
    run('passkey', async () => {
      const { id, options } = await post<Started>('/api/passkeys/sign-in/start', {});
      onsigned(await post<CloudSession>('/api/passkeys/sign-in/finish', { id, credential: await usePasskey(options), remember: own }));
    });

  const create = () =>
    run('passkey', async () => {
      const { id, options } = await post<Started>('/api/passkeys/sign-up/start', { name: name.trim(), invite: invite.trim() || null });
      session = await post<CloudSession>('/api/passkeys/sign-up/finish', { id, credential: await makePasskey(options), remember: own });
      await writeDown();
    });

  /** The account is there: a recovery code before anything else, as one lost device would lose it. */
  async function writeDown() {
    sessionStorage.setItem(UNWRITTEN, session!.user.id);
    try {
      recovery = (await post<{ code: string }>('/api/recovery', {})).code;
      step = 'write-down';
    } catch {
      // Settings has it too.
      written();
    }
  }

  function written() {
    sessionStorage.removeItem(UNWRITTEN);
    onsigned(session!);
  }

  /** Ends the waiting for a provider's page. */
  let waiting = $state.raw<AbortController | null>(null);
  const whoNow = () => sessionOf(<T,>(path: string) => json<T>(path, { anybody: true }));

  const withProvider = (p: OAuthProvider) =>
    run(p, async () => {
      if (again) {
        // The app stays open behind this page, with what is being written in it.
        waiting = new AbortController();
        await signInBehind(p, {
          signal: waiting.signal,
          stay: !keepsHere(),
          leaving: async () => (await import('../lib/stores/compose.svelte')).compose.closeAll(),
          look: async () => !!(await whoNow()),
        });
        const now = await whoNow();
        if (now) onsigned(now);
        return;
      }
      const query = new URLSearchParams({ next: ownPath(params.get('next')) ?? location.pathname + clean(location.search) });
      if (step === 'create' && invite.trim()) query.set('invite', invite.trim());
      if (!own) query.set('remember', '0');
      location.href = `/auth/${p}/start?${query}`;
      // The page goes: nothing is pressed twice until then.
      await new Promise(() => {});
    });

  /** What brought the person here is not lost on the way (`?open=`, an agent's question); how it went last time is. */
  function clean(search: string): string {
    const rest = new URLSearchParams(search);
    for (const key of ['signInError', 'provider', 'next', 'invite']) rest.delete(key);
    const text = rest.toString();
    return text ? `?${text}` : '';
  }

  const withCode = () =>
    run('recovery', async () => {
      session = await post<CloudSession>('/api/recovery/sign-in', { code, remember: own });
      if (canPasskey && methods?.passkey) step = 'new-passkey';
      else onsigned(session);
    });

  const addPasskey = () =>
    run('passkey', async () => {
      const { id, options } = await post<Started>('/api/passkeys/add/start', {});
      await post('/api/passkeys/add/finish', { id, credential: await makePasskey(options) });
      onsigned(session!);
    });

  function go(to: Step) {
    step = to;
    error = null;
  }

  /** Each step is a page of its own for whoever hears it: its title takes the focus. */
  function announce(node: HTMLElement) {
    node.focus({ preventScroll: true });
  }
</script>

{#snippet spinner()}<span class="spin"><Spinner size={16} /></span>{/snippet}

{#snippet problem()}
  <p class="error" role="alert">{error}</p>
{/snippet}

{#snippet device()}
  <label class="own">
    <input type="checkbox" bind:checked={own} />
    <span><b>{t('cloud.signIn.own')}</b><small>{own ? t('cloud.signIn.ownOn') : t('cloud.signIn.ownOff')}</small></span>
  </label>
{/snippet}

{#snippet others()}
  {#if providers.length}
    <div class="or"><span>{t('cloud.signIn.or')}</span></div>
    <div class="providers">
      {#each providers as p (p)}
        <ProviderButton provider={p} onclick={() => withProvider(p)} busy={busy === p} disabled={!!busy || (step === 'create' && needsInvite && !invite.trim())} />
      {/each}
    </div>
    {#if waiting}
      <div class="waiting">
        <span role="status">{t('cloud.connect.waiting', { provider: nameOf(busy as OAuthProvider) })}</span>
        <button class="btn sm" onclick={() => waiting?.abort()}>{t('common.cancel')}</button>
      </div>
    {/if}
  {/if}
{/snippet}

<main class="page" class:sign-in-again={again}>
  <div class="both">
    <div class="card">
      <div class="logo"><Logo size={44} /></div>
      {#key step}
        {#if step === 'sign-in'}
          <h1 tabindex="-1" use:announce>{again ? t('cloud.signIn.againTitle') : t('cloud.signIn.title')}</h1>
          <p class="lead">{again ? t('cloud.signIn.againLead', { name: again.name || (again.email ?? '') }) : t('cloud.signIn.lead')}</p>
          {#if !canPasskey}
            <p class="note">{t('cloud.signIn.noPasskeys')}</p>
          {:else if methods?.passkey !== false}
            <button class="btn primary lg wide" onclick={withPasskey} disabled={!!busy}>
              {#if busy === 'passkey'}{@render spinner()}{:else}<KeyRound size={16} />{/if}{t('cloud.signIn.passkey')}
            </button>
          {/if}
          {@render others()}
          {#if error}{@render problem()}{/if}
          {#if !methods && error}<button class="btn" onclick={() => { error = null; load(); }}>{t('cloud.tryAgain')}</button>{/if}
          {@render device()}
          <div class="links">
            {#if !again && methods && methods.signUps !== 'closed'}<button class="link" onclick={() => go('create')}>{t('cloud.signIn.create')}</button>{/if}
            <button class="link" onclick={() => go('recovery')}>{t('cloud.signIn.useCode')}</button>
          </div>
        {:else if step === 'create'}
          <button class="back" onclick={() => go('sign-in')}><ArrowLeft size={15} /> {t('common.back')}</button>
          <h1 tabindex="-1" use:announce>{t('cloud.create.title')}</h1>
          <p class="lead">{t('cloud.create.lead')}</p>
          <form onsubmit={(e) => { e.preventDefault(); create(); }}>
            {#if needsInvite || invite}
              <div>
                <label class="label" for="{uid}-invite">{t('cloud.create.invite')}</label>
                <input id="{uid}-invite" class="input" bind:value={invite} autocomplete="off" autocapitalize="off" spellcheck="false" aria-describedby="{uid}-invite-hint" />
                <span class="hint" id="{uid}-invite-hint">{t('cloud.create.inviteHint')}</span>
              </div>
            {/if}
            <div>
              <label class="label" for="{uid}-name">{t('cloud.create.name')}</label>
              <input id="{uid}-name" class="input" bind:value={name} autocomplete="name" maxlength="100" />
            </div>
            {@render device()}
            {#if canPasskey}
              <button class="btn primary lg wide" type="submit" disabled={!!busy || !name.trim() || (needsInvite && !invite.trim())}>
                {#if busy === 'passkey'}{@render spinner()}{:else}<KeyRound size={16} />{/if}{t('cloud.create.passkey')}
              </button>
              <p class="hint">{t('cloud.create.passkeyHint')}</p>
            {:else}
              <p class="note">{t('cloud.signIn.noPasskeys')}</p>
            {/if}
          </form>
          {@render others()}
          {#if error}{@render problem()}{/if}
        {:else if step === 'recovery'}
          <button class="back" onclick={() => go('sign-in')}><ArrowLeft size={15} /> {t('common.back')}</button>
          <h1 tabindex="-1" use:announce>{t('cloud.recovery.signInTitle')}</h1>
          <p class="lead">{t('cloud.recovery.signInLead')}</p>
          <form onsubmit={(e) => { e.preventDefault(); withCode(); }}>
            <div>
              <label class="label" for="{uid}-code">{t('cloud.recovery.code')}</label>
              <input id="{uid}-code" class="input mono" bind:value={code} placeholder="XXXXX-XXXXX-XXXXX-XXXXX-XXXXX" autocomplete="off" autocapitalize="characters" spellcheck="false" />
            </div>
            {@render device()}
            <button class="btn primary lg wide" type="submit" disabled={!!busy || code.replace(/[\s-]/g, '').length < 10}>
              {#if busy}{@render spinner()}{/if}{t('cloud.signIn.submit')}
            </button>
          </form>
          {#if error}{@render problem()}{/if}
        {:else if step === 'write-down'}
          <h1 tabindex="-1" use:announce>{t('cloud.recovery.title')}</h1>
          <p class="lead">{t('cloud.recovery.lead')}</p>
          <RecoveryCode code={recovery} />
          <p class="hint">{#if unwritten}{t('cloud.recovery.anew')}{' '}{/if}{t('cloud.recovery.once')}</p>
          <button class="btn primary lg wide" onclick={written} disabled={!recovery}>{t('cloud.recovery.written')}</button>
        {:else}
          <h1 tabindex="-1" use:announce>{t('cloud.newPasskey.title')}</h1>
          <p class="lead">{t('cloud.newPasskey.lead')}</p>
          <button class="btn primary lg wide" onclick={addPasskey} disabled={!!busy}>
            {#if busy}{@render spinner()}{:else}<KeyRound size={16} />{/if}{t('cloud.newPasskey.add')}
          </button>
          {#if error}{@render problem()}{/if}
          <div class="links"><button class="link" onclick={() => onsigned(session!)}>{t('cloud.newPasskey.later')}</button></div>
        {/if}
      {/key}
    </div>
    {#if about && !session}<About />{/if}
  </div>
  <footer>
    <!-- Pages of the server, outside the app. -->
    <a href="/privacy" target="_blank" rel="noopener">{t('cloud.privacy')}</a>
    <a href="/terms" target="_blank" rel="noopener">{t('cloud.terms')}</a>
    <a href="/changelog" target="_blank" rel="noopener">{t('updates.news')}</a>
  </footer>
</main>

<style>
  .page {
    min-height: 100dvh;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 18px;
    padding: 24px 16px;
    background: var(--bg-app);
  }
  .sign-in-again {
    position: fixed;
    inset: 0;
    z-index: 3000;
    overflow: auto;
  }
  .both {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 48px;
    width: 100%;
  }
  @media (min-width: 1040px) {
    .both {
      flex-direction: row;
      justify-content: center;
      gap: 72px;
    }
  }
  .card {
    position: relative;
    flex: none;
    width: min(400px, 100%);
    padding: 30px 32px 24px;
    border-radius: var(--r-lg);
    background: var(--bg-elevated);
    box-shadow: var(--shadow-lg);
  }
  .logo {
    display: flex;
    justify-content: center;
    margin-bottom: 16px;
  }
  h1 {
    margin: 0 0 6px;
    font-size: var(--text-xl);
    font-weight: 600;
    letter-spacing: -0.01em;
    text-align: center;
    outline: none;
  }
  .lead {
    margin: 0 0 20px;
    color: var(--text-2);
    line-height: 1.55;
    text-align: center;
  }
  form {
    display: grid;
    gap: 14px;
  }
  .wide {
    width: 100%;
    justify-content: center;
  }
  .providers {
    display: grid;
    gap: 8px;
  }
  .waiting {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 12px;
    margin-top: 12px;
    color: var(--text-2);
  }
  .or {
    display: flex;
    align-items: center;
    gap: 12px;
    margin: 16px 0;
    color: var(--text-3);
    font-size: var(--text-sm);
  }
  .or::before,
  .or::after {
    content: '';
    flex: 1;
    border-top: 1px solid var(--border);
  }
  .own {
    display: flex;
    gap: 10px;
    align-items: flex-start;
    margin-top: 18px;
    cursor: pointer;
  }
  form .own {
    margin-top: 0;
  }
  .own input {
    margin: 2px 0 0;
    flex: none;
  }
  .own b {
    display: block;
    font-weight: 500;
  }
  .own small,
  .hint {
    display: block;
    color: var(--text-3);
    font-size: var(--text-sm);
    line-height: 1.5;
  }
  .hint {
    margin: 6px 0 0;
  }
  form > .hint {
    margin: -6px 0 0;
    text-align: center;
  }
  .note {
    margin: 0 0 12px;
    padding: 10px 12px;
    border-radius: var(--r);
    background: var(--amber-soft);
    color: var(--amber-text, var(--text));
    line-height: 1.5;
  }
  .error {
    margin: 14px 0 0;
    padding: 10px 12px;
    border-radius: var(--r);
    background: var(--red-soft);
    color: var(--red);
    line-height: 1.5;
  }
  .links {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    margin-top: 18px;
    padding-top: 16px;
    border-top: 1px solid var(--border);
  }
  .link {
    color: var(--accent-text);
  }
  .link:hover {
    text-decoration: underline;
  }
  .back {
    position: absolute;
    top: 14px;
    left: 14px;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 4px 8px;
    border-radius: var(--r-sm);
    color: var(--text-2);
  }
  .back:hover {
    background: var(--bg-hover);
  }
  .mono {
    font-family: var(--font-mono);
  }
  .card :global(.code) {
    margin-bottom: 10px;
  }
  .card > .btn.wide + :global(*) {
    margin-top: 10px;
  }
  .card > .hint + .btn {
    margin-top: 16px;
  }
  footer {
    display: flex;
    gap: 16px;
    font-size: var(--text-sm);
  }
  footer a {
    color: var(--text-3);
    text-decoration: none;
  }
  footer a:hover {
    text-decoration: underline;
  }
  .spin {
    display: grid;
    animation: spin 0.9s linear infinite;
  }
</style>
