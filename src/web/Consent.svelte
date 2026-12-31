<script lang="ts">
  import { onMount } from 'svelte';
  import '../enter/enter.css';
  import Icon from '../enter/Icon.svelte';
  import Scopes from '../enter/Scopes.svelte';
  import { stands } from '../enter/stands';
  import type { Account, AgentScope, CloudSession } from '../lib/api/types';
  import { confirmed } from '../lib/cloud/confirm';
  import { json, type Failure } from '../lib/cloud/http';
  import { t } from '../lib/i18n';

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
  <main class="enter" use:stands>
    <div class="e-asks">
      <!-- The envelope, shut: this is about what is in it. -->
      <svg class="e-shut" width="46" height="34" viewBox="0 0 46 34" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round" stroke-linecap="round" aria-hidden="true"><rect x="1" y="1" width="44" height="32" rx="6" /><path d="m3.500 5 17 13.400a4 4 0 0 0 5 0L42.500 5" /></svg>
      {#if framed}
        <h1>{t('cloud.consent.framedTitle')}</h1>
        <p class="e-lead">{t('cloud.consent.framed')}</p>
      {:else if gone}
        <h1 tabindex="-1" use:begin>{t('cloud.consent.done')}</h1>
        <p class="e-lead">{t('cloud.consent.close')}</p>
      {:else if !request}
        {#if error}
          <h1 tabindex="-1" use:begin>{t('cloud.consent.failed')}</h1>
          <p class="e-lead" role="alert">{error}</p>
          <div class="e-acts"><button class="e-key" type="button" onclick={load}>{t('cloud.tryAgain')}</button></div>
        {:else}
          <div class="e-wait" role="status" aria-label={t('cloud.loading')}><span class="e-busy"></span></div>
        {/if}
      {:else}
        {#if request.client.firstParty}
          <h1 tabindex="-1" use:begin>{t('cloud.consent.desktopTitle')}</h1>
          <p class="e-lead">{t('cloud.consent.desktopLead')}</p>
        {:else}
          <h1 tabindex="-1" use:begin>{t('cloud.consent.title', { name: request.client.name })}</h1>
          <div class="e-who">
            <div>
              <span>{t('cloud.consent.name')}</span>
              <b>{request.client.name}</b>
              <small>{request.client.host ? t('cloud.consent.nameKnown', { host: request.client.host }) : t('cloud.consent.nameUnknown')}</small>
            </div>
            <div class="e-to">
              <span>{t('cloud.consent.answerGoes')}</span>
              <b><Icon name="globe" size={15} />{where}</b>
              <small>{t('cloud.consent.answerGoesAbout')}</small>
            </div>
          </div>
          {#if uses}
            <p class="e-hint e-before">{t('cloud.consent.before', { mailboxes: uses })}{#if request.before?.scopes.includes('mail.send') && !scopes.includes('mail.send')}{' '}{t('cloud.consent.beforeSends')}{/if}</p>
          {/if}
          <Scopes bind:scopes bind:accounts offered={request.offered} {mailboxes} />
          <p class="e-hint e-after">{t('cloud.consent.later')}</p>
        {/if}
        {#if request.user}<p class="e-hint e-after">{t('cloud.consent.signedInAs', { name: request.user.email ?? request.user.name })}</p>{/if}
        {#if error}<p class="e-says e-bad" role="alert">{error}</p>{/if}
        <div class="e-acts">
          <button class="e-key" type="button" onclick={() => decide(false)} disabled={!!busy}>{t('cloud.consent.deny')}</button>
          <button class="e-go" type="button" onclick={() => decide(true)} disabled={!!busy || !settled || (!request.client.firstParty && (!scopes.length || accounts?.length === 0))}>
            {#if busy === 'allow'}<span class="e-busy"></span>{/if}{request.client.firstParty ? t('cloud.consent.signIn') : t('cloud.consent.allow')}
          </button>
        </div>
      {/if}
    </div>
  </main>
{/if}

<style>
  .enter {
    display: grid;
    padding: 40px 20px 48px;
  }
  .e-asks {
    width: min(480px, 100%);
    margin: auto;
  }
  .e-shut {
    margin-bottom: 26px;
    color: var(--t2);
  }
  h1 {
    font-size: 25px;
    line-height: 32px;
  }
  .e-who {
    display: grid;
    margin: 22px 0 26px;
    border-radius: 20px;
    background: rgb(255 255 255 / .055);
  }
  .e-who div {
    display: grid;
    gap: 2px;
    padding: 14px 20px 15px;
  }
  .e-who div + div {
    border-top: 1px solid rgb(255 255 255 / .07);
  }
  .e-who :is(span, small) {
    font-size: 13px;
    line-height: 19px;
    color: var(--t3);
  }
  .e-who b {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 17px;
    line-height: 24px;
    font-weight: 600;
    color: var(--strong);
    overflow-wrap: anywhere;
  }
  .e-before {
    margin: 0 0 22px;
    overflow-wrap: anywhere;
  }
  .e-after {
    margin-top: 16px;
    overflow-wrap: anywhere;
  }
  .e-says {
    margin-top: 18px;
  }
  .e-acts {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 10px;
    margin-top: 30px;
  }
  .e-acts .e-go {
    min-width: 120px;
  }
  .e-wait {
    display: grid;
    place-items: center start;
    min-height: 120px;
    color: var(--t2);
  }
  @media (max-width: 480px) {
    .e-acts > button {
      flex: 1;
    }
  }
</style>
