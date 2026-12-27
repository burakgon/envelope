<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import Logo from '../lib/components/Logo.svelte';
  import type { CloudSession } from '../lib/api/types';
  import { t } from '../lib/i18n';
  import { Check, Copy, ExternalLink, Spinner } from '../lib/icons';
  import { errorMessage } from '../lib/stores/toasts.svelte';
  import { leaveBrowser, loadAnew, onTold, signIn, type AccountState } from './account';
  import { NOT_TOLD, WELCOMED } from './marks';

  let {
    state: found,
    error: why,
    again,
    onsigned,
  }: {
    /** Null: it could not be found out, for the reason in `error`. */
    state: AccountState | null;
    error: string | null;
    /** Whose session ended while the interface was open: it is still there behind this page. */
    again: CloudSession['user'] | null;
    onsigned: (session: CloudSession) => void;
  } = $props();
  const uid = $props.id();
  const win = getCurrentWindow();

  // Somebody was signed in here, and is not any more.
  const before = untrack(() => again ?? found?.session?.user ?? null);
  const notTold = untrack(() => !again && !!sessionStorage.getItem(NOT_TOLD));

  let step = $state<'start' | 'browser' | 'opening'>('start');
  let error = $state(untrack(() => why));
  let other = $state(untrack(() => !!found?.ownServer));
  let server = $state(untrack(() => (found?.ownServer ? found.server : '')));
  /** The page that was opened in the browser. */
  let page = $state<string | null>(null);
  let copied = $state(false);
  /** The window has buttons of its own. */
  let framed = $state(true);
  let maximized = $state(false);

  onMount(() => {
    sessionStorage.removeItem(NOT_TOLD);
    void win.isDecorated().then((yes) => (framed = yes));
    const look = async () => (maximized = await win.isMaximized());
    void look();
    let unlisten: (() => void) | null = null;
    void win.onResized(look).then((stop) => (unlisten = stop));
    const stop = onTold((told) => {
      if (told.type === 'browser') page = told.url;
    });
    return () => {
      unlisten?.();
      stop();
    };
  });

  async function begin() {
    const address = other ? server.trim() : '';
    step = 'browser';
    error = null;
    page = null;
    copied = false;
    try {
      const session = await signIn(address || null);
      step = 'opening';
      sessionStorage.setItem(WELCOMED, '1');
      onsigned(session);
    } catch (e) {
      step = 'start';
      // Whoever gave it up knows.
      if ((e as { kind?: string })?.kind !== 'cancelled') error = errorMessage(e);
    }
  }

  async function copy() {
    await navigator.clipboard.writeText(page!);
    copied = true;
  }

  /** Each step is a page of its own for whoever hears it: its title takes the focus. */
  function announce(node: HTMLElement) {
    node.focus({ preventScroll: true });
  }
</script>

{#snippet spinner()}<span class="spin"><Spinner size={16} /></span>{/snippet}

<main class="page" class:over={again}>
  <div class="bar" data-tauri-drag-region>
    {#if !framed}
      <button class="ctl" aria-label={t('window.minimize')} onclick={() => win.minimize()}><svg viewBox="0 0 12 12"><path d="M2.5 6h7" /></svg></button>
      <button class="ctl" aria-label={t('window.maximize')} onclick={() => win.toggleMaximize()}>
        {#if maximized}
          <svg viewBox="0 0 12 12"><path d="M4 2.5h5.5V8M2.5 4h5.5v5.5H2.5z" /></svg>
        {:else}
          <svg viewBox="0 0 12 12"><rect x="2.5" y="2.5" width="7" height="7" rx="1" /></svg>
        {/if}
      </button>
      <button class="ctl close" aria-label={t('common.close')} onclick={() => win.close()}><svg viewBox="0 0 12 12"><path d="M3 3l6 6M9 3l-6 6" /></svg></button>
    {/if}
  </div>

  <div class="card">
    <div class="logo"><Logo size={48} /></div>
    {#key step === 'browser'}
      {#if step === 'browser'}
        <h1 tabindex="-1" use:announce>{t('desktop.browser.title')}</h1>
        <p class="lead" role="status">{t('desktop.browser.lead')}</p>
        <div class="waiting">{@render spinner()}<button class="btn" onclick={() => leaveBrowser()}>{t('common.cancel')}</button></div>
        {#if page}
          <p class="hint">{t('desktop.browser.nothing')}</p>
          <button class="link copy" onclick={copy}>{#if copied}<Check size={14} />{t('common.copied')}{:else}<Copy size={14} />{t('desktop.browser.copy')}{/if}</button>
        {/if}
      {:else}
        {#if before}
          <h1 tabindex="-1" use:announce>{t('cloud.signIn.againTitle')}</h1>
          <p class="lead">{again ? t('cloud.signIn.againLead', { name: again.name || (again.email ?? '') }) : t('desktop.welcome.ended')}</p>
        {:else}
          <h1 tabindex="-1" use:announce>{t('onboarding.welcomeTitle')}</h1>
          <p class="lead">{t('desktop.welcome.lead')}</p>
        {/if}
        {#if notTold}<p class="note">{t('desktop.welcome.notTold')}</p>{/if}

        <form onsubmit={(e) => { e.preventDefault(); void begin(); }}>
          <button class="btn primary lg wide" type="submit" disabled={step === 'opening' || (other && !server.trim())}>
            {#if step === 'opening'}{@render spinner()}{/if}{t('cloud.signIn.title')} <ExternalLink size={15} />
          </button>
          {#if !before}<p class="hint">{t('desktop.welcome.accountHint')}</p>{/if}
          {#if other}
            <div>
              <label class="label" for="{uid}-server">{t('desktop.welcome.server')}</label>
              <input id="{uid}-server" class="input" type="text" inputmode="url" bind:value={server} placeholder="https://" autocomplete="off" autocapitalize="off" spellcheck="false" aria-describedby="{uid}-server-hint" />
              <span class="hint" id="{uid}-server-hint">{t('desktop.welcome.serverHint')}</span>
            </div>
          {/if}
        </form>
        {#if error}
          <p class="error" role="alert">{error}</p>
          {#if !found}<button class="btn" onclick={() => loadAnew()}>{t('cloud.tryAgain')}</button>{/if}
        {/if}

        {#if !other}
          <div class="links"><button class="link" onclick={() => (other = true)}>{t('desktop.welcome.otherServer')}</button></div>
        {/if}
      {/if}
    {/key}
  </div>
</main>

<style>
  .page {
    height: 100vh;
    display: flex;
    flex-direction: column;
    align-items: center;
    padding: 0 16px 24px;
    background: var(--bg-app);
    overflow: auto;
  }
  .over {
    position: fixed;
    inset: 0;
    z-index: 3000;
  }
  .bar {
    display: flex;
    flex: none;
    justify-content: flex-end;
    gap: 8px;
    align-self: stretch;
    height: 44px;
    padding: 10px 0;
  }
  .ctl {
    width: 24px;
    height: 24px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--bg-active);
    color: var(--text-2);
  }
  .ctl:hover {
    background: var(--border-strong);
    color: var(--text);
  }
  .ctl.close:hover {
    background: var(--red);
    color: #fff;
  }
  .ctl svg {
    width: 11px;
    height: 11px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.4;
    stroke-linecap: round;
  }
  .card {
    width: min(420px, 100%);
    margin: auto;
    padding: 32px 34px 26px;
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
    gap: 10px;
  }
  .wide {
    width: 100%;
    justify-content: center;
  }
  .hint {
    margin: 0;
    color: var(--text-3);
    font-size: var(--text-sm);
    line-height: 1.5;
    text-align: center;
  }
  .input + .hint {
    display: block;
    margin-top: 6px;
    text-align: start;
  }
  .note,
  .error {
    margin: 0 0 14px;
    padding: 10px 12px;
    border-radius: var(--r);
    line-height: 1.5;
  }
  .note {
    background: var(--amber-soft);
    color: var(--amber-text, var(--text));
  }
  .error {
    margin: 14px 0 0;
    background: var(--red-soft);
    color: var(--red);
  }
  .error + .btn {
    margin-top: 10px;
  }
  .waiting {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 14px;
    margin-bottom: 20px;
    color: var(--text-3);
  }
  .links {
    display: flex;
    justify-content: center;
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
  .copy {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 6px auto 0;
  }
  .spin {
    display: grid;
    animation: spin 0.9s linear infinite;
  }
</style>
