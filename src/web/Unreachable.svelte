<script lang="ts">
  import { onMount } from 'svelte';
  import Logo from '../lib/components/Logo.svelte';
  import { t } from '../lib/i18n';
  import { Spinner } from '../lib/icons';

  /** Asks again; throws while there is no answer. */
  let { retry }: { retry: () => Promise<void> } = $props();
  let busy = $state(false);

  async function again() {
    if (busy) return;
    busy = true;
    await retry().catch(() => {});
    busy = false;
  }

  onMount(() => {
    // By itself, too: when a network comes back, and now and then.
    const timer = setInterval(again, 8000);
    window.addEventListener('online', again);
    return () => {
      clearInterval(timer);
      window.removeEventListener('online', again);
    };
  });
</script>

<main class="page">
  <Logo size={44} />
  <h1>{t('cloud.unreachableTitle')}</h1>
  <p role="status">{t('cloud.unreachableText')}</p>
  <button class="btn" onclick={again} disabled={busy}>
    {#if busy}<span class="spin"><Spinner size={15} /></span>{/if}{t('cloud.tryAgain')}
  </button>
</main>

<style>
  .page {
    min-height: 100dvh;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    padding: 24px;
    text-align: center;
    background: var(--bg-app);
  }
  h1 {
    margin: 10px 0 0;
    font-size: var(--text-xl);
    font-weight: 600;
  }
  p {
    margin: 0 0 10px;
    max-width: 360px;
    color: var(--text-2);
    line-height: 1.55;
  }
  .spin {
    display: grid;
    animation: spin 0.9s linear infinite;
  }
</style>
