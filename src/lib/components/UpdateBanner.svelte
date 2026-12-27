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
  <div class="banner" class:coming={updates.coming} style:--part={updates.part}>
    <button class="open" disabled={updates.coming} onclick={() => updates.act(release)}>
      {#if updates.coming}<span class="spin"><Spinner size={14} /></span>{:else if release.installed}<RotateCw size={14} />{:else}<Download size={14} />{/if}
      <span class="text">
        <b>{t(release.installed ? 'updates.ready' : 'updates.available', { version: release.version })}</b>
        <span>{release.installs ? updates.label(release) : t('updates.whatsNew')}</span>
      </span>
    </button>
    {#if !updates.coming}
      <button class="icon-btn sm" aria-label={t('updates.dismiss')} title={t('updates.dismiss')} onclick={() => dismiss(release.version)}><X size={13} /></button>
    {/if}
  </div>
{/if}

<style>
  .banner {
    position: relative;
    overflow: hidden;
    display: flex;
    align-items: center;
    gap: 4px;
    margin: 0 10px 8px;
    padding: 2px 4px 2px 0;
    border-radius: var(--r-lg);
    background: var(--bg-sunken);
    box-shadow: inset 0 0 0 1px var(--border-strong);
  }
  /* How much of it is here. */
  .coming::after {
    content: '';
    position: absolute;
    inset: auto 0 0;
    height: 2px;
    background: var(--accent);
    transform: scaleX(var(--part));
    transform-origin: left;
    transition: transform 0.3s;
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
    font-variant-numeric: tabular-nums;
  }
</style>
