<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { modal } from '../../actions/modal';
  import type { CloudIdentity, CloudSession, OAuthProvider, Passkey } from '../../api/types';
  import type { Confirmation } from '../../cloud/confirm';
  import { json, type Failure } from '../../cloud/http';
  import { passkeysWork, usePasskey } from '../../cloud/passkeys';
  import { signInBehind } from '../../cloud/provider';
  import { t } from '../../i18n';
  import { KeyRound, Lock, Spinner } from '../../icons';
  import ProviderButton from './ProviderButton.svelte';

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

<div class="backdrop" role="presentation">
  <div class="dialog" role="dialog" aria-labelledby="{uid}-title" aria-describedby="{uid}-text" tabindex="-1" onkeydown={key} use:modal>
    <div class="head">
      <Lock size={18} />
      <h3 id="{uid}-title">{t('cloud.confirm.title')}</h3>
    </div>
    <p id="{uid}-text">{t('cloud.confirm.text')}</p>
    {#if error}<p class="error" role="alert">{error}</p>{/if}

    {#if before}
      <div class="ways">
        {#if passkeys}
          <button class="btn primary lg" onclick={withPasskey} disabled={!!busy}>
            {#if busy === 'passkey'}<span class="spin"><Spinner size={16} /></span>{:else}<KeyRound size={16} />{/if}{t('cloud.signIn.passkey')}
          </button>
        {/if}
        {#each providers as p (p)}
          <ProviderButton provider={p} busy={busy === p} disabled={!!busy} onclick={() => withProvider(p)} />
        {/each}
        {#if busy === 'google' || busy === 'microsoft'}
          <p class="waiting" role="status">{t('cloud.connect.waiting', { provider: nameOf(busy) })} <button class="link" onclick={() => waiting?.abort()}>{t('common.cancel')}</button></p>
        {/if}
        {#if withCode}
          <form onsubmit={(e) => { e.preventDefault(); if (code.trim()) withRecovery(); }}>
            <label class="label" for="{uid}-code">{t('cloud.recovery.code')}</label>
            <div class="field">
              <input id="{uid}-code" class="input" bind:value={code} autocomplete="off" autocapitalize="characters" spellcheck="false" />
              <button class="btn" type="submit" disabled={!!busy || !code.trim()}>{#if busy === 'code'}<span class="spin"><Spinner size={15} /></span>{/if}{t('common.continue')}</button>
            </div>
          </form>
        {:else}
          <button class="link code" onclick={() => (withCode = true)}>{t('cloud.signIn.useCode')}</button>
        {/if}
      </div>
    {:else if error}
      <button class="btn" onclick={load}>{t('cloud.tryAgain')}</button>
    {:else}
      <div class="wait" role="status" aria-label={t('cloud.loading')}><span class="spin"><Spinner size={18} /></span></div>
    {/if}

    <footer><button class="btn" onclick={() => onend(null)}>{t('common.cancel')}</button></footer>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 1800;
    display: grid;
    place-items: center;
    background: var(--overlay);
    animation: fade-in var(--dur-fast);
  }
  .dialog {
    display: grid;
    gap: 12px;
    width: min(400px, calc(100vw - 32px));
    max-height: calc(100dvh - 32px);
    overflow-y: auto;
    padding: 20px;
    border-radius: var(--r-xl);
    background: var(--bg-elevated);
    box-shadow: var(--shadow-lg);
    animation: pop-in var(--dur) var(--ease-out);
  }
  .dialog:focus-visible {
    outline: none;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .head :global(svg) {
    flex: none;
    color: var(--text-2);
  }
  h3,
  p {
    margin: 0;
  }
  h3 {
    font-size: var(--text-lg);
    font-weight: 600;
    line-height: 1.3;
  }
  p {
    color: var(--text-2);
    line-height: 1.5;
  }
  p.error {
    color: var(--red);
  }
  .ways {
    display: grid;
    gap: 10px;
    margin-top: 4px;
  }
  .ways > .btn {
    justify-content: center;
  }
  .waiting {
    font-size: var(--text-sm);
  }
  .field {
    display: flex;
    gap: 8px;
  }
  .field .input {
    flex: 1;
    min-width: 0;
    font-family: var(--font-mono);
  }
  .link {
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent-text, var(--accent));
    font: inherit;
    font-size: var(--text-sm);
    cursor: pointer;
  }
  .link:hover {
    text-decoration: underline;
  }
  .link.code {
    justify-self: start;
    padding: 4px 0;
  }
  .wait {
    display: grid;
    place-items: center;
    min-height: 60px;
    color: var(--text-3);
  }
  footer {
    display: flex;
    justify-content: flex-end;
  }
  .spin {
    display: grid;
    animation: spin 0.9s linear infinite;
  }
</style>
