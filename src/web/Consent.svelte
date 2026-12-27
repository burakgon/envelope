<script lang="ts">
  import { onMount } from 'svelte';
  import Logo from '../lib/components/Logo.svelte';
  import ScopePicker from '../lib/components/cloud/ScopePicker.svelte';
  import type { Account, AgentScope, CloudSession } from '../lib/api/types';
  import { confirmed } from '../lib/cloud/confirm';
  import { json, type Failure } from '../lib/cloud/http';
  import { t } from '../lib/i18n';
  import { ArrowRight, Check, Globe, Spinner } from '../lib/icons';

  /** Shows the page to sign in, in the place of this one, until somebody has. */
  let { signIn }: { signIn: () => Promise<unknown> } = $props();

  interface Request {
    client: { name: string; uri: string | null; host: string | null; firstParty: boolean };
    redirect: { kind: 'web' | 'computer' | 'app'; host: string };
    scopes: (AgentScope | 'app')[];
    offered: AgentScope[];
    user: CloudSession['user'] | null;
    /** What the person let it do the last time, if that is still good. */
    before?: { scopes: AgentScope[]; accounts: number[] | null } | null;
  }

  /** In a frame of another site it could be laid under something that wants to be clicked. */
  const framed = window.top !== window.self;

  let request = $state<Request | null>(null);
  let error = $state<string | null>(null);
  let scopes = $state<AgentScope[]>([]);
  let accounts = $state<number[] | null>(null);
  let mailboxes = $state<Account[]>([]);
  let busy = $state<'allow' | 'deny' | null>(null);
  let gone = $state(false);
  let signingIn = $state(false);
  /** Read for a moment before it can be allowed: a click meant for something else does not count. */
  let settled = $state(false);

  const query = location.search.slice(1);

  async function load() {
    if (framed) return;
    error = null;
    try {
      let asked = await json<Request>(`/api/oauth/request?${query}`, { anybody: true });
      if (!asked.user) {
        signingIn = true;
        await signIn();
        signingIn = false;
        asked = await json<Request>(`/api/oauth/request?${query}`, { anybody: true });
      }
      if (!asked.client.firstParty) {
        const answer = await json<{ ok?: Account[] }>('/api/call/accounts', { body: {}, anybody: true });
        mailboxes = answer.ok ?? [];
        // Asked for or not, sending is only ever turned on by the person.
        scopes = asked.offered.filter((s) => asked.scopes.includes(s) && s !== 'mail.send');
        // One more permission is no reason for more mailboxes than they chose then, even if none of those is left.
        accounts = asked.before?.accounts?.filter((id) => mailboxes.some((m) => m.id === id)) ?? null;
      }
      request = asked;
      wait();
    } catch (e) {
      error = (e as Failure).message;
    }
  }

  let timer: ReturnType<typeof setTimeout> | undefined;
  /** Counts from when the question shows, and anew each time somebody comes back to it. */
  function wait() {
    clearTimeout(timer);
    settled = false;
    if (request && document.visibilityState === 'visible' && document.hasFocus()) timer = setTimeout(() => (settled = true), 900);
  }

  onMount(() => {
    void load();
    window.addEventListener('focus', wait);
    window.addEventListener('blur', wait);
    document.addEventListener('visibilitychange', wait);
    return () => {
      clearTimeout(timer);
      window.removeEventListener('focus', wait);
      window.removeEventListener('blur', wait);
      document.removeEventListener('visibilitychange', wait);
    };
  });

  async function decide(allow: boolean) {
    if (busy) return;
    busy = allow ? 'allow' : 'deny';
    error = null;
    try {
      const { redirect } = await confirmed(() => json<{ redirect: string }>('/api/oauth/decision', { body: { request: query, allow, scopes, accounts }, anybody: true }));
      location.href = redirect;
      // An app or a program on this computer takes it from here; this page stays.
      setTimeout(() => (gone = true), 1500);
    } catch (e) {
      // Whoever did not confirm knows.
      error = (e as Failure).kind === 'cancelled' ? null : (e as Failure).message;
      busy = null;
    }
  }

  const where = $derived(
    !request ? '' : request.redirect.kind === 'computer' ? t('cloud.consent.toComputer') : request.redirect.kind === 'app' ? t('cloud.consent.toApp', { app: request.redirect.host }) : request.redirect.host,
  );

  /** What it may use so far. */
  const uses = $derived(
    !request?.before ? null : request.before.accounts === null ? t('cloud.scope.allAccounts') : mailboxes.filter((m) => request!.before!.accounts!.includes(m.id)).map((m) => m.email).join(', ') || t('cloud.agents.noAccounts'),
  );

  /** The title is where reading starts, and Enter does nothing there. */
  const begin = (node: HTMLElement) => node.focus({ preventScroll: true });
</script>

{#if !signingIn}
  <main class="page">
    <div class="card">
      <div class="logo"><Logo size={36} /></div>
      {#if framed}
        <h1>{t('cloud.consent.framedTitle')}</h1>
        <p class="lead">{t('cloud.consent.framed')}</p>
      {:else if gone}
        <h1 tabindex="-1" use:begin>{t('cloud.consent.done')}</h1>
        <p class="lead">{t('cloud.consent.close')}</p>
      {:else if !request}
        {#if error}
          <h1 tabindex="-1" use:begin>{t('cloud.consent.failed')}</h1>
          <p class="lead" role="alert">{error}</p>
          <button class="btn" onclick={load}>{t('cloud.tryAgain')}</button>
        {:else}
          <div class="wait" role="status" aria-label={t('cloud.loading')}><span class="spin"><Spinner size={20} /></span></div>
        {/if}
      {:else}
        {#if request.client.firstParty}
          <h1 tabindex="-1" use:begin>{t('cloud.consent.desktopTitle')}</h1>
          <p class="lead">{t('cloud.consent.desktopLead')}</p>
        {:else}
          <h1 tabindex="-1" use:begin>{t('cloud.consent.title', { name: request.client.name })}</h1>
          <div class="who">
            <div>
              <span>{t('cloud.consent.name')}</span>
              <b>{request.client.name}</b>
              <small>{request.client.host ? t('cloud.consent.nameKnown', { host: request.client.host }) : t('cloud.consent.nameUnknown')}</small>
            </div>
            <div class="to">
              <span>{t('cloud.consent.answerGoes')}</span>
              <b><Globe size={15} /> {where}</b>
              <small>{t('cloud.consent.answerGoesAbout')}</small>
            </div>
          </div>
          {#if uses}
            <p class="note before">{t('cloud.consent.before', { mailboxes: uses })}{#if request.before?.scopes.includes('mail.send') && !scopes.includes('mail.send')}{' '}{t('cloud.consent.beforeSends')}{/if}</p>
          {/if}
          <ScopePicker bind:scopes bind:accounts offered={request.offered} {mailboxes} />
          <p class="note">{t('cloud.consent.later')}</p>
        {/if}
        {#if request.user}<p class="as">{t('cloud.consent.signedInAs', { name: request.user.email ?? request.user.name })}</p>{/if}
        {#if error}<p class="error" role="alert">{error}</p>{/if}
        <div class="actions">
          <button class="btn lg" onclick={() => decide(false)} disabled={!!busy}>{t('cloud.consent.deny')}</button>
          <button class="btn primary lg" onclick={() => decide(true)} disabled={!!busy || !settled || (!request.client.firstParty && (!scopes.length || accounts?.length === 0))}>
            {#if busy === 'allow'}<span class="spin"><Spinner size={16} /></span>{:else if request.client.firstParty}<ArrowRight size={16} />{:else}<Check size={16} />{/if}
            {request.client.firstParty ? t('cloud.consent.signIn') : t('cloud.consent.allow')}
          </button>
        </div>
      {/if}
    </div>
  </main>
{/if}

<style>
  .page {
    min-height: 100dvh;
    display: grid;
    place-items: center;
    padding: 24px 16px;
    background: var(--bg-app);
  }
  .card {
    width: min(480px, 100%);
    padding: 28px 30px;
    border-radius: var(--r-lg);
    background: var(--bg-elevated);
    box-shadow: var(--shadow-lg);
  }
  .logo {
    margin-bottom: 14px;
  }
  h1 {
    margin: 0 0 8px;
    font-size: var(--text-xl);
    font-weight: 600;
    letter-spacing: -0.01em;
    overflow-wrap: anywhere;
    outline: none;
  }
  .lead,
  .note,
  .as {
    margin: 0 0 16px;
    color: var(--text-2);
    line-height: 1.55;
  }
  .note,
  .as {
    margin: 14px 0 0;
    color: var(--text-3);
    font-size: var(--text-sm);
  }
  .as {
    overflow-wrap: anywhere;
  }
  .before {
    margin: 0 0 16px;
    overflow-wrap: anywhere;
  }
  .who {
    display: grid;
    gap: 1px;
    margin: 14px 0 20px;
    border: 1px solid var(--border-strong);
    border-radius: var(--r);
    background: var(--border);
    overflow: hidden;
  }
  .who div {
    display: grid;
    gap: 2px;
    padding: 12px 14px;
    background: var(--bg-elevated);
  }
  .who span,
  .who small {
    color: var(--text-3);
    font-size: var(--text-sm);
    line-height: 1.45;
  }
  .who b {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: var(--text-lg);
    font-weight: 600;
    overflow-wrap: anywhere;
    min-width: 0;
  }
  .who b :global(svg) {
    flex: none;
  }
  .error {
    margin: 14px 0 0;
    padding: 10px 12px;
    border-radius: var(--r);
    background: var(--red-soft);
    color: var(--red);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 10px;
    margin-top: 22px;
  }
  .wait {
    display: grid;
    place-items: center;
    min-height: 160px;
    color: var(--text-3);
  }
  .spin {
    display: grid;
    animation: spin 0.9s linear infinite;
  }
</style>
