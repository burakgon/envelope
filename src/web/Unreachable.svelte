<script lang="ts">
  import { onMount } from 'svelte';
  import '../enter/enter.css';
  import Scene from '../enter/Scene.svelte';
  import { stands } from '../enter/stands';
  import { t } from '../lib/i18n';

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

<main class="enter" use:stands>
  <section class="e-first">
    <Scene />
    <div class="e-step">
      <h1>{t('cloud.unreachableTitle')}</h1>
      <p class="e-lead" role="status">{t('cloud.unreachableText')}</p>
      <div class="e-does"><button class="e-key" type="button" onclick={again} disabled={busy}>{#if busy}<span class="e-busy"></span>{/if}{t('cloud.tryAgain')}</button></div>
    </div>
  </section>
</main>
