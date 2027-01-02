<script lang="ts">
  // A newer Envelope for somebody who is not signed in. Where signing in is what does not work, this is their only way to it.
  import { onMount } from 'svelte';
  import type { Release } from '../lib/api/types';
  import { t } from '../lib/i18n';
  import { errorMessage } from '../lib/stores/toasts.svelte';
  import { zoomPercent } from '../lib/utils/zoom';
  import { newer } from './account';

  let release = $state<Release | null>(null);
  /** How much of it is here, in percent, while it comes. */
  let here = $state<number | null>(null);
  let error = $state<string | null>(null);

  onMount(() => {
    const stops = [newer.onFound((found) => (release = found)), newer.onProgress((percent) => here !== null && (here = percent))];
    // Found before this page was there. An iPhone gets its versions from the App Store, and knows of none.
    void newer.known().then((found) => (release ??= found), () => {});
    return () => stops.forEach((stop) => stop());
  });

  async function take() {
    here = 0;
    error = null;
    try {
      if (!release!.installed) release = await newer.fetch();
      // This one ends here, unless the person thought better of it.
      await newer.take();
    } catch (e) {
      error = t('updates.installFailed', { error: errorMessage(e) });
    }
    here = null;
  }
</script>

<div class="e-below">
  {#if release?.installs}
    <div class="e-newer">
      <p>{t(release.installed ? 'updates.ready' : 'updates.available', { version: release.version })}</p>
      <button class="e-key e-small" type="button" disabled={here !== null} onclick={take}>
        {#if here === null}{t('updates.install')}{:else if release.installed}{t('updates.taking')}{:else}{t('updates.fetching', { percent: zoomPercent(here / 100) })}{/if}
      </button>
      {#if error}<p class="e-says e-bad" role="alert">{error}</p>{/if}
    </div>
  {/if}
</div>

<style>
  /* It comes when somebody may be about to press something: nothing makes room for it. */
  .e-below {
    position: relative;
    width: 100%;
    height: 0;
  }
  .e-newer {
    position: absolute;
    inset: 34px 0 auto;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: center;
    gap: 10px 14px;
    font-size: 14px;
    color: var(--t2);
    animation: enter-comes .42s var(--out) backwards;
  }
  .e-newer .e-key {
    color: var(--strong);
    font-variant-numeric: tabular-nums;
  }
  /* It says how far it is. */
  .e-newer .e-key:disabled {
    color: var(--t2);
    opacity: 1;
  }
</style>
