<script lang="ts">
  import { onMount } from 'svelte';
  import { api } from '../../api';
  import { t } from '../../i18n';
  import { WifiOff } from '../../icons';

  /** The server is out of reach: what shows is what is kept here. A short trouble is not worth a word. */
  const cloud = api.cloud!;
  let away = $state(false);
  /** The person has a network, and Envelope is what does not answer. */
  let ours = $state(false);
  let waiting = $state(cloud.waiting());

  onMount(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const look = (online: boolean) => {
      clearTimeout(timer);
      if (online) away = false;
      else
        timer = setTimeout(() => {
          away = true;
          ours = navigator.onLine;
        }, 2500);
    };
    look(cloud.online());
    const stop = [cloud.onOnline(look), cloud.onWaiting((count) => (waiting = count))];
    return () => {
      clearTimeout(timer);
      stop.forEach((end) => end());
    };
  });
</script>

<div class="notice-place" role="status">
  {#if away}
    <div class="offline-notice"><WifiOff size={14} /><span>{waiting ? t(ours ? 'cloud.awayWaiting' : 'cloud.offlineWaiting', { count: waiting }) : t(ours ? 'cloud.away' : 'cloud.offline')}</span></div>
  {/if}
</div>

<style>
  /* In the sidebar's corner, above Settings, which stays in reach. */
  .notice-place {
    position: fixed;
    left: 12px;
    bottom: 58px;
    z-index: 900;
    pointer-events: none;
  }
  .offline-notice {
    display: flex;
    align-items: center;
    gap: 8px;
    max-width: 212px;
    padding: 7px 12px;
    border-radius: var(--r);
    background: var(--bg-elevated);
    box-shadow: var(--shadow-md);
    color: var(--text-2);
    font-size: var(--text-sm);
    line-height: 1.4;
    animation: fade-in var(--dur);
  }
  .offline-notice :global(svg) {
    flex: none;
    color: var(--text-3);
  }
  /* Above the bar of tabs. */
  :global(:root[data-layout='phone']) .notice-place {
    bottom: calc(64px + env(safe-area-inset-bottom));
  }
  :global(:root[data-layout='phone']) .offline-notice {
    max-width: min(340px, calc(100vw - 24px));
  }
</style>
