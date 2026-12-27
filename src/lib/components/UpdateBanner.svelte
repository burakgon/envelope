<script lang="ts">
  // A newer Envelope is out: from here it is fetched and started, or its page opens where Envelope
  // cannot replace itself. Or the notice is put away until the next one.
  import { t } from '../i18n';
  import { Download, RotateCw, Spinner, X } from '../icons';
  import { ui } from '../stores/ui.svelte';
  import { updates } from '../stores/updates.svelte';
  import { restoreFocus } from '../utils/focus';

  /** Puts the notice away until the next version; the focus goes on to the list. */
  function dismiss(version: string) {
    ui.set('dismissedUpdate', version);
    restoreFocus(null);
  }
</script>

{#if updates.notice}
  {@const release = updates.notice}
  <div class="banner">
    <button class="open" disabled={!!updates.fetching} onclick={() => updates.act(release)}>
      {#if updates.fetching}<span class="spin"><Spinner size={14} /></span>{:else if release.installed}<RotateCw size={14} />{:else}<Download size={14} />{/if}
      <span class="text">
        <b>{t(release.installed ? 'updates.ready' : 'updates.available', { version: release.version })}</b>
        <span>{t(updates.fetching ? 'updates.fetching' : release.installed ? 'updates.restart' : release.installs ? 'updates.install' : 'updates.whatsNew')}</span>
      </span>
    </button>
    <button class="icon-btn sm" aria-label={t('updates.dismiss')} title={t('updates.dismiss')} onclick={() => dismiss(release.version)}><X size={13} /></button>
  </div>
{/if}

<style>
  .banner {
    display: flex;
    align-items: center;
    gap: 4px;
    margin: 0 10px 8px;
    padding: 2px 4px 2px 0;
    border-radius: var(--r-lg);
    background: var(--bg-sunken);
    box-shadow: inset 0 0 0 1px var(--border-strong);
  }
  .open {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 4px 8px 12px;
    border-radius: var(--r-lg);
    text-align: left;
    font-size: var(--text-sm);
    color: var(--text-2);
  }
  .open > :global(svg),
  .spin {
    flex-shrink: 0;
    color: var(--accent-text);
  }
  .spin {
    display: inline-grid;
    animation: spin 0.9s linear infinite;
  }
  .text {
    min-width: 0;
  }
  b {
    display: block;
    color: var(--text);
    font-weight: 500;
  }
  .text span {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
