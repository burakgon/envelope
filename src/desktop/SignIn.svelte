<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { edges } from '../enter/edges';
  import '../enter/enter.css';
  import Icon from '../enter/Icon.svelte';
  import Scene from '../enter/Scene.svelte';
  import type { CloudSession } from '../lib/api/types';
  import { t } from '../lib/i18n';
  import { errorMessage } from '../lib/stores/toasts.svelte';
  import { cameBack, leaveBrowser, loadAnew, onCameBack, onTold, signIn, type AccountState } from './account';
  import { NOT_TOLD, WELCOMED } from './marks';
  import Newer from './Newer.svelte';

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

  let step = $state<'start' | 'browser' | 'opening'>(untrack(() => (found?.cameBack ? 'opening' : 'start')));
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
    let unlisten: (() => void) | null = null;
    // A phone has no frame around it, and shows the page of the browser over this one.
    if (__TARGET__ === 'phone') return onCameBack(late);
    void win.isDecorated().then((yes) => (framed = yes));
    const look = async () => (maximized = await win.isMaximized());
    void look();
    void win.onResized(look).then((stop) => (unlisten = stop));
    const stop = onTold((told) => {
      if (told.type === 'browser') page = told.url;
    });
    return () => {
      unlisten?.();
      stop();
    };
  });

  // Without a frame of the system the window's corners are this page's own, and nothing lies behind them.
  $effect(() => {
    const page = document.documentElement.classList;
    page.toggle('e-clear', !framed);
    return () => page.remove('e-clear');
  });

  function begin() {
    const address = other ? server.trim() : '';
    step = 'browser';
    page = null;
    copied = false;
    return goes(signIn(address || null));
  }

  let finishing = false;
  /** The browser came back when nobody waited for it any more. */
  async function late() {
    if (finishing) return;
    finishing = true;
    step = 'opening';
    await goes(cameBack());
    finishing = false;
  }

  /** Goes on with `who` signs in, if anybody does. */
  async function goes(who: Promise<CloudSession | null>) {
    error = null;
    try {
      const session = await who;
      if (!session) return void (step = 'start');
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

<main class="enter" class:e-again={again} class:e-ours={!framed} class:e-full={maximized} class:e-asks={other && step !== 'browser'} use:edges>
  <!-- The same strip as in the app (src/look/roof.ts). -->
  <div class="e-roof" data-tauri-drag-region>
    {#if !framed}
      <button type="button" tabindex="-1" title={t('window.minimize')} aria-label={t('window.minimize')} onclick={() => win.minimize()}><Icon name="lower" size={15} /></button>
      <button type="button" tabindex="-1" title={t('window.maximize')} aria-label={t('window.maximize')} onclick={() => win.toggleMaximize()}><Icon name={maximized ? 'smaller' : 'larger'} size={15} /></button>
      <button type="button" tabindex="-1" title={t('common.close')} aria-label={t('common.close')} onclick={() => win.close()}><Icon name="close" size={15} /></button>
    {/if}
  </div>

  <section class="e-first">
    <Scene />
    {#key step === 'browser'}
      <div class="e-step">
        {#if step === 'browser'}
          <h1 tabindex="-1" use:announce>{t('desktop.browser.title')}</h1>
          <p class="e-lead" role="status">{t('desktop.browser.lead')}</p>
          <div class="e-waits"><span class="e-busy"></span><button class="e-key e-small" type="button" onclick={() => leaveBrowser()}>{t('common.cancel')}</button></div>
          {#if page}
            <p class="e-hint e-nothing">{t('desktop.browser.nothing')}</p>
            <button class="e-word e-copy" type="button" onclick={copy}><Icon name={copied ? 'tick' : 'copy'} size={15} />{copied ? t('common.copied') : t('desktop.browser.copy')}</button>
          {/if}
        {:else}
          <h1 tabindex="-1" use:announce>{before ? t('cloud.signIn.againTitle') : t('onboarding.welcomeTitle')}</h1>
          <p class="e-lead">
            {#if again}{t('cloud.signIn.againLead', { name: again.name || (again.email ?? '') })}{:else if before}{t('desktop.welcome.ended')}{:else}{t('desktop.welcome.lead')}{/if}
          </p>
          <form class="e-does" onsubmit={(e) => { e.preventDefault(); void begin(); }}>
            {#if notTold}<p class="e-says e-warn">{t('desktop.welcome.notTold')}</p>{/if}
            {#if other}
              <div class="e-field">
                <label for="{uid}-server">{t('desktop.welcome.server')}</label>
                <input id="{uid}-server" type="text" inputmode="url" bind:value={server} placeholder="https://" autocomplete="off" autocapitalize="off" spellcheck="false" aria-describedby="{uid}-server-hint" />
                <span class="e-hint" id="{uid}-server-hint">{t('desktop.welcome.serverHint')}</span>
              </div>
            {/if}
            <button class="e-go" type="submit" disabled={step === 'opening' || (other && !server.trim())}>
              {t('cloud.signIn.title')}{#if step === 'opening'}<span class="e-busy"></span>{:else}<Icon name="out" />{/if}
            </button>
            {#if error}
              <p class="e-says e-bad" role="alert">{error}</p>
              {#if !found}<button class="e-key" type="button" onclick={() => loadAnew()}>{t('cloud.tryAgain')}</button>{/if}
            {/if}
            {#if !before}<p class="e-hint">{t('desktop.welcome.accountHint')}</p>{/if}
          </form>
          {#if !other}<div class="e-words"><button class="e-word" type="button" onclick={() => (other = true)}>{t('desktop.welcome.otherServer')}</button></div>{/if}
          {#if __TARGET__ === 'phone'}<Newer />{/if}
        {/if}
      </div>
    {/key}
  </section>
</main>

<style>
  :global(html.e-clear, html.e-clear body) {
    background: transparent;
  }
  .enter {
    position: fixed;
    inset: 0;
    overflow: hidden auto;
    scrollbar-width: none;
  }
  .e-ours:not(.e-full) {
    border-radius: 16px;
    box-shadow: inset 0 0 0 1px rgb(255 255 255 / .11);
  }
  .e-roof {
    position: fixed;
    z-index: 3;
    inset: 0 0 auto;
    display: flex;
    justify-content: flex-end;
    gap: 3px;
    height: 34px;
    padding: 4px 8px 0;
    color: var(--t2);
  }
  .e-roof button {
    display: grid;
    place-items: center;
    width: 27px;
    height: 27px;
    border-radius: 14px;
    transition: color .12s, background-color .12s;
  }
  .e-roof button:hover {
    color: var(--t1);
    background: rgb(255 255 255 / .1);
  }
  .enter :global(.e-scene) {
    transition: width .45s var(--out);
  }
  .e-first {
    transition: padding-bottom .45s var(--out);
  }
  @media (prefers-reduced-motion: reduce) {
    .enter :global(.e-scene),
    .e-first {
      transition: none;
    }
  }
  .e-asks :global(.e-scene) {
    width: min(100% + 40px, (100vh - var(--e-keys, 0px)) * .26 * 16 / 9);
  }
  .e-nothing {
    max-width: 320px;
    margin-top: 34px;
  }
  .e-copy {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    margin-top: 8px;
  }
</style>
