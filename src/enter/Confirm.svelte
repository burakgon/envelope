<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { modal } from '../lib/actions/modal';
  import type { CloudIdentity, CloudSession, OAuthProvider, Passkey } from '../lib/api/types';
  import type { Confirmation } from '../lib/cloud/confirm';
  import { json, type Failure } from '../lib/cloud/http';
  import { passkeysWork, usePasskey } from '../lib/cloud/passkeys';
  import { signInBehind } from '../lib/cloud/provider';
  import { t } from '../lib/i18n';
  import './enter.css';
  import Icon from './Icon.svelte';
  import Provider from './Provider.svelte';

  /** Asks the person to sign in once more, in one of their ways; null when they do not. `leaving`: before this tab goes to a provider. */
  let { leaving, onend }: { leaving: () => Promise<void>; onend: (answer: Confirmation | null) => void } = $props();
  const uid = $props.id();

  let before = $state.raw<CloudSession | null>(null);
  let passkeys = $state(false);
  let providers = $state<OAuthProvider[]>([]);
  let withCode = $state(false);
  let code = $state('');
  let busy = $state<string | null>(null);
  let error = $state<string | null>(null);
  let waiting: AbortController | null = null;

  const get = <T,>(path: string) => json<T>(path, { anybody: true });
  const post = <T,>(path: string, body: object) => json<T>(path, { body, anybody: true });
  const nameOf = (p: OAuthProvider) => (p === 'google' ? 'Google' : 'Microsoft');

  async function load() {
    error = null;
    try {
      const [session, keys, identities] = await Promise.all([get<CloudSession>('/api/session'), get<Passkey[]>('/api/passkeys'), get<CloudIdentity[]>('/api/identities')]);
      before = session;
      passkeys = passkeysWork() && keys.length > 0;
      providers = [...new Set(identities.map((i) => i.provider))];
      withCode = !passkeys && !providers.length;
    } catch (e) {
      error = (e as Failure).message;
    }
  }
  onMount(load);
  onDestroy(() => waiting?.abort());

  async function run(what: string, work: () => Promise<CloudSession>) {
    if (busy || !before) return;
    busy = what;
    error = null;
    try {
      onend({ before, now: await work() });
    } catch (e) {
      const { kind, message } = e as Failure;
      if (!waiting?.signal.aborted) error = kind === 'forbidden' ? t(what === 'code' ? 'cloud.recovery.wrong' : 'cloud.passkeyUnknown') : (message ?? t('common.somethingWentWrong'));
    } finally {
      busy = null;
      waiting = null;
    }
  }

  // Without `remember` the session lasts as long as the one before.
  const withPasskey = () =>
    run('passkey', async () => {
      const { id, options } = await post<{ id: string; options: { publicKey: Record<string, unknown> } }>('/api/passkeys/sign-in/start', {});
      return post<CloudSession>('/api/passkeys/sign-in/finish', { id, credential: await usePasskey(options) });
    });

  const withProvider = (p: OAuthProvider) =>
    run(p, async () => {
      waiting = new AbortController();
      await signInBehind(p, {
        signal: waiting.signal,
        // Back at the question that an agent asks, or at the account in Settings.
        next: location.pathname === '/' ? '/?open=account' : location.pathname + location.search,
        leaving,
        look: () => get('/api/session/fresh').then(() => true, () => false),
      });
      return get<CloudSession>('/api/session');
    });

  const withRecovery = () => run('code', () => post<CloudSession>('/api/recovery/sign-in', { code }));

  function key(e: KeyboardEvent) {
    // The app's shortcuts wait until this is answered.
    e.stopPropagation();
    if (e.key === 'Escape') {
      e.preventDefault();
      onend(null);
    }
  }
</script>

<div class="enter e-confirms" role="presentation">
  <div class="e-dialog" role="dialog" aria-labelledby="{uid}-title" aria-describedby="{uid}-text" tabindex="-1" onkeydown={key} use:modal>
    <h1 id="{uid}-title">{t('cloud.confirm.title')}</h1>
    <p class="e-lead" id="{uid}-text">{t('cloud.confirm.text')}</p>
    <div class="e-does">
      {#if error}<p class="e-says e-bad" role="alert">{error}</p>{/if}
      {#if before}
        {#if passkeys}
          <button class="e-go" type="button" onclick={withPasskey} disabled={!!busy}>{#if busy === 'passkey'}<span class="e-busy"></span>{:else}<Icon name="key" size={17} />{/if}{t('cloud.signIn.passkey')}</button>
        {/if}
        {#each providers as p (p)}
          <Provider provider={p} busy={busy === p} disabled={!!busy} onclick={() => withProvider(p)} />
        {/each}
        {#if busy === 'google' || busy === 'microsoft'}
          <div class="e-waits"><span role="status">{t('cloud.connect.waiting', { provider: nameOf(busy) })}</span><button class="e-key e-small" type="button" onclick={() => waiting?.abort()}>{t('common.cancel')}</button></div>
        {/if}
        {#if withCode}
          <form onsubmit={(e) => { e.preventDefault(); if (code.trim()) withRecovery(); }}>
            <div class="e-field">
              <label for="{uid}-code">{t('cloud.recovery.code')}</label>
              <input id="{uid}-code" class="e-code" bind:value={code} placeholder="XXXXX-XXXXX-XXXXX-XXXXX-XXXXX" autocomplete="off" autocapitalize="characters" spellcheck="false" />
            </div>
            <button class="e-go" type="submit" disabled={!!busy || !code.trim()}>{#if busy === 'code'}<span class="e-busy"></span>{/if}{t('common.continue')}</button>
          </form>
        {/if}
      {:else if error}
        <button class="e-key" type="button" onclick={load}>{t('cloud.tryAgain')}</button>
      {:else}
        <div class="e-waits" role="status" aria-label={t('cloud.loading')}><span class="e-busy"></span></div>
      {/if}
    </div>
    <div class="e-words">
      {#if before && !withCode}<button class="e-word" type="button" onclick={() => (withCode = true)}>{t('cloud.signIn.useCode')}</button>{/if}
      <button class="e-word" type="button" onclick={() => onend(null)}>{t('common.cancel')}</button>
    </div>
  </div>
</div>

<style>
  .e-confirms {
    position: fixed;
    inset: 0;
    z-index: 3200;
    display: grid;
    place-items: center;
    padding: 20px;
    min-height: 0;
    overflow: auto;
    background: rgb(0 0 0 / .5);
    animation: comes .18s ease-out;
  }
  .e-dialog {
    display: grid;
    justify-items: center;
    width: min(420px, 100%);
    padding: 34px 32px 28px;
    border-radius: 28px;
    text-align: center;
    background: rgb(38 38 38 / .82);
    -webkit-backdrop-filter: blur(30px) saturate(1.7);
    backdrop-filter: blur(30px) saturate(1.7);
    box-shadow: var(--rim), 0 30px 90px rgb(0 0 0 / .5);
    animation: grows .34s var(--out);
  }
  .e-dialog:focus-visible {
    outline: none;
  }
  h1 {
    font-size: 22px;
    line-height: 29px;
  }
  form {
    display: grid;
    gap: 10px;
  }
  .e-words {
    margin-top: 22px;
  }
  @keyframes comes {
    from {
      opacity: 0;
    }
  }
  @keyframes grows {
    from {
      opacity: 0;
      transform: translateY(16px) scale(.97);
    }
  }
</style>
