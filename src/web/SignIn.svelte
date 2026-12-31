<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import About from './About.svelte';
  import '../enter/enter.css';
  import Icon from '../enter/Icon.svelte';
  import Provider from '../enter/Provider.svelte';
  import Scene from '../enter/Scene.svelte';
  import { stands } from '../enter/stands';
  import type { CloudSession, OAuthProvider, SignInMethods } from '../lib/api/types';
  import { json, ownPath, type Failure } from '../lib/cloud/http';
  import { makePasskey, passkeysWork, usePasskey } from '../lib/cloud/passkeys';
  import { sessionOf } from '../lib/cloud/account';
  import { isOwn, keepsHere, setOwn, UNWRITTEN } from '../lib/cloud/person';
  import { signInBehind, signInError } from '../lib/cloud/provider';
  import { t, type MessageKey } from '../lib/i18n';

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

  let copied = $state(false);
  async function copy() {
    try {
      await navigator.clipboard.writeText(recovery);
    } catch {
      // Not allowed here: the code can still be marked and written down.
      return;
    }
    copied = true;
    setTimeout(() => (copied = false), 2000);
  }

  /** Each step is a page of its own for whoever hears it: its title takes the focus. */
  function announce(node: HTMLElement) {
    node.focus({ preventScroll: true });
  }
</script>

{#snippet problem()}
  <p class="e-says e-bad" role="alert">{error}</p>
{/snippet}

{#snippet device()}
  <label class="e-onoff">
    <b>{t('cloud.signIn.own')}</b><small>{own ? t('cloud.signIn.ownOn') : t('cloud.signIn.ownOff')}</small>
    <input type="checkbox" role="switch" bind:checked={own} />
  </label>
{/snippet}

{#snippet passkey(label: string)}
  {#if busy === 'passkey' || busy === 'recovery'}<span class="e-busy"></span>{:else}<Icon name="key" size={17} />{/if}{label}
{/snippet}

{#snippet others()}
  {#if providers.length}
    <span class="e-or">{t('cloud.signIn.or')}</span>
    {#each providers as p (p)}
      <Provider provider={p} onclick={() => withProvider(p)} busy={busy === p} disabled={!!busy || (step === 'create' && needsInvite && !invite.trim())} />
    {/each}
    {#if waiting}
      <div class="e-waits">
        <span role="status">{t('cloud.connect.waiting', { provider: nameOf(busy as OAuthProvider) })}</span>
        <button class="e-key e-small" type="button" onclick={() => waiting?.abort()}>{t('common.cancel')}</button>
      </div>
    {/if}
  {/if}
{/snippet}

<main class="enter" class:e-again={again} class:sign-in-again={again} class:e-asks={step !== 'sign-in'} use:stands>
  {#if step === 'create' || step === 'recovery'}
    <button class="e-back" type="button" title={t('common.back')} aria-label={t('common.back')} onclick={() => go('sign-in')}><Icon name="back" /></button>
  {/if}
  <section class="e-first" class:e-peeks={about && !session}>
    <Scene />
    {#key step}
      <div class="e-step">
        {#if step === 'sign-in'}
          <h1 tabindex="-1" use:announce>{again ? t('cloud.signIn.againTitle') : t('cloud.signIn.title')}</h1>
          <p class="e-lead">{again ? t('cloud.signIn.againLead', { name: again.name || (again.email ?? '') }) : t('cloud.signIn.lead')}</p>
          <div class="e-does">
            {#if !canPasskey}
              <p class="e-says">{t('cloud.signIn.noPasskeys')}</p>
            {:else if methods?.passkey !== false}
              <button class="e-go" type="button" onclick={withPasskey} disabled={!!busy}>{@render passkey(t('cloud.signIn.passkey'))}</button>
            {/if}
            {@render others()}
            {#if error}{@render problem()}{/if}
            {#if !methods && error}<button class="e-key" type="button" onclick={() => { error = null; load(); }}>{t('cloud.tryAgain')}</button>{/if}
            {@render device()}
          </div>
          <div class="e-words">
            {#if !again && methods && methods.signUps !== 'closed'}<button class="e-word" type="button" onclick={() => go('create')}>{t('cloud.signIn.create')}</button>{/if}
            <button class="e-word" type="button" onclick={() => go('recovery')}>{t('cloud.signIn.useCode')}</button>
          </div>
        {:else if step === 'create'}
          <h1 tabindex="-1" use:announce>{t('cloud.create.title')}</h1>
          <p class="e-lead">{t('cloud.create.lead')}</p>
          <form class="e-does" onsubmit={(e) => { e.preventDefault(); create(); }}>
            {#if needsInvite || invite}
              <div class="e-field">
                <label for="{uid}-invite">{t('cloud.create.invite')}</label>
                <input id="{uid}-invite" bind:value={invite} autocomplete="off" autocapitalize="off" spellcheck="false" aria-describedby="{uid}-invite-hint" />
                <span class="e-hint" id="{uid}-invite-hint">{t('cloud.create.inviteHint')}</span>
              </div>
            {/if}
            <div class="e-field">
              <label for="{uid}-name">{t('cloud.create.name')}</label>
              <input id="{uid}-name" bind:value={name} autocomplete="name" maxlength="100" />
            </div>
            {@render device()}
            {#if canPasskey}
              <button class="e-go" type="submit" disabled={!!busy || !name.trim() || (needsInvite && !invite.trim())}>{@render passkey(t('cloud.create.passkey'))}</button>
              <p class="e-hint">{t('cloud.create.passkeyHint')}</p>
            {:else}
              <p class="e-says">{t('cloud.signIn.noPasskeys')}</p>
            {/if}
            {@render others()}
            {#if error}{@render problem()}{/if}
          </form>
        {:else if step === 'recovery'}
          <h1 tabindex="-1" use:announce>{t('cloud.recovery.signInTitle')}</h1>
          <p class="e-lead">{t('cloud.recovery.signInLead')}</p>
          <form class="e-does" onsubmit={(e) => { e.preventDefault(); withCode(); }}>
            <div class="e-field">
              <label for="{uid}-code">{t('cloud.recovery.code')}</label>
              <input id="{uid}-code" class="e-code" bind:value={code} placeholder="XXXXX-XXXXX-XXXXX-XXXXX-XXXXX" autocomplete="off" autocapitalize="characters" spellcheck="false" />
            </div>
            {@render device()}
            <button class="e-go" type="submit" disabled={!!busy || code.replace(/[\s-]/g, '').length < 10}>{#if busy}<span class="e-busy"></span>{/if}{t('cloud.signIn.submit')}</button>
            {#if error}{@render problem()}{/if}
          </form>
        {:else if step === 'write-down'}
          <h1 tabindex="-1" use:announce>{t('cloud.recovery.title')}</h1>
          <p class="e-lead">{t('cloud.recovery.lead')}</p>
          <div class="e-does">
            <!-- Read out sign by sign: it has to be written down exactly. -->
            <output aria-label={t('cloud.recovery.code')}>{recovery}</output>
            <button class="e-key" type="button" onclick={copy} disabled={!recovery}><Icon name={copied ? 'tick' : 'copy'} />{copied ? t('common.copied') : t('common.copy')}</button>
            <button class="e-go" type="button" onclick={written} disabled={!recovery}>{t('cloud.recovery.written')}</button>
            <p class="e-hint">{#if unwritten}{t('cloud.recovery.anew')}{' '}{/if}{t('cloud.recovery.once')}</p>
          </div>
        {:else}
          <h1 tabindex="-1" use:announce>{t('cloud.newPasskey.title')}</h1>
          <p class="e-lead">{t('cloud.newPasskey.lead')}</p>
          <div class="e-does">
            <button class="e-go" type="button" onclick={addPasskey} disabled={!!busy}>{@render passkey(t('cloud.newPasskey.add'))}</button>
            {#if error}{@render problem()}{/if}
          </div>
          <div class="e-words"><button class="e-word" type="button" onclick={() => onsigned(session!)}>{t('cloud.newPasskey.later')}</button></div>
        {/if}
      </div>
    {/key}
    {#if !about || session}{@render pages()}{/if}
  </section>
  {#if about && !session}
    <About />
    {@render pages()}
  {/if}
</main>

{#snippet pages()}
  <footer>
    <!-- Pages of the server, outside the app. -->
    <a href="/privacy" target="_blank" rel="noopener">{t('cloud.privacy')}</a>
    <a href="/terms" target="_blank" rel="noopener">{t('cloud.terms')}</a>
    <a href="/changelog" target="_blank" rel="noopener">{t('updates.news')}</a>
  </footer>
{/snippet}

<style>
  /* While one writes something down the picture steps back. */
  .enter :global(.e-scene) {
    transition: width .45s var(--out);
  }
  .e-asks :global(.e-scene) {
    width: min(100vw, calc(24vh * 16 / 9));
  }
  .e-or {
    margin: 2px 0;
    text-align: center;
    font-size: 13px;
    line-height: 18px;
    color: var(--t3);
  }
  .e-does > .e-onoff {
    margin-top: 10px;
  }
  .e-does > .e-waits {
    margin-top: 4px;
  }
  output {
    padding: 16px 20px;
    border-radius: 20px;
    background: rgb(255 255 255 / .06);
    font: 600 18px/26px ui-monospace, 'SF Mono', Menlo, Consolas, monospace;
    letter-spacing: .04em;
    color: var(--strong);
    overflow-wrap: anywhere;
    user-select: all;
  }
  footer {
    display: flex;
    justify-content: center;
    gap: 22px;
    padding: 40px 20px 28px;
    font-size: 13px;
    line-height: 18px;
  }
  .e-first > footer {
    padding: 34px 0 0;
  }
  footer a {
    color: var(--t3);
    text-decoration: none;
    transition: color .15s;
  }
  footer a:hover {
    color: var(--t1);
  }
  @media (pointer: coarse) {
    footer a {
      position: relative;
    }
    footer a::after {
      content: '';
      position: absolute;
      left: 50%;
      top: 50%;
      width: max(100% + 16px, 44px);
      height: 44px;
      translate: -50% -50%;
    }
  }
</style>
