<script lang="ts">
  import { ui } from '../stores/ui.svelte';
  import { t } from '../i18n';
  import { ChevronDown, Spinner, X } from '../icons';
  import { modal } from '../actions/modal';
  import { versions, type VersionNotes } from '../utils/changelog';
  import { dateFormat } from '../utils/format';
  import Markdown from './Markdown.svelte';

  const uid = $props.id();

  const notes = import('../../../CHANGELOG.md?raw').then((file) => versions(file.default));
  /** The versions before the newest one that somebody looked into. */
  let open = $state<Record<string, boolean>>({});

  const day = (n: VersionNotes) => (n.date ? dateFormat({ year: 'numeric', month: 'long', day: 'numeric', timeZone: 'UTC' }).format(new Date(n.date)) : '');
</script>

<div class="backdrop" role="presentation" onclick={() => ui.close()}>
  <div class="dialog screen-dialog" role="dialog" aria-labelledby="{uid}-title" tabindex="-1" onclick={(e) => e.stopPropagation()} onkeydown={(e) => e.key === 'Escape' && ui.close()} use:modal>
    <header>
      <h2 id="{uid}-title">{t('updates.news')}</h2>
      <button class="icon-btn" aria-label={t('common.close')} onclick={() => ui.close()}><X size={17} /></button>
    </header>
    {#await notes}
      <div class="wait"><span class="spin"><Spinner size={18} /></span></div>
    {:then [newest, ...earlier]}
      <article lang="en">
        <h3>Envelope {newest.version}</h3>
        <time datetime={newest.date} lang={document.documentElement.lang}>{day(newest)}</time>
        <Markdown text={newest.text} />
      </article>
      <h3 class="earlier">{t('updates.earlier')}</h3>
      {#each earlier as n (n.version)}
        <details bind:open={open[n.version]}>
          <summary><span class="chev"><ChevronDown size={14} /></span><b>{n.version}</b><time datetime={n.date}>{day(n)}</time></summary>
          {#if open[n.version]}<div lang="en"><Markdown text={n.text} /></div>{/if}
        </details>
      {/each}
    {:catch}
      <p class="wait" role="alert">{t('updates.notesFailed')}</p>
    {/await}
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 1500;
    background: var(--overlay);
    display: grid;
    place-items: center;
    animation: fade-in var(--dur-fast);
  }
  .dialog {
    width: min(680px, 94vw);
    max-height: 86vh;
    overflow: auto;
    border-radius: var(--r-xl);
    background: var(--bg-elevated);
    box-shadow: var(--shadow-lg);
    padding: 22px 26px 26px;
    animation: pop-in var(--dur) var(--ease-out);
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 14px;
  }
  h2 {
    margin: 0;
    font-size: var(--text-xl);
    font-weight: 600;
  }
  h3 {
    margin: 0;
    font-size: var(--text-lg);
    font-weight: 600;
  }
  .earlier {
    margin: 26px 0 6px;
    font-size: var(--text-sm);
    color: var(--text-3);
  }
  time {
    font-size: var(--text-sm);
    color: var(--text-3);
  }
  article time {
    display: block;
    margin: 2px 0 12px;
  }
  .dialog :global(.md h3) {
    margin: 16px 0 6px;
    font-size: var(--text-md);
    font-weight: 600;
  }
  .dialog :global(.md li) {
    margin: 0.4em 0;
  }
  details {
    border-top: 1px solid var(--border);
  }
  details:last-of-type {
    margin-bottom: env(safe-area-inset-bottom);
  }
  details > div {
    padding: 2px 0 14px 22px;
  }
  summary {
    display: flex;
    align-items: baseline;
    gap: 8px;
    min-height: 40px;
    padding: 9px 0;
    cursor: pointer;
    list-style: none;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  summary b {
    font-weight: 600;
  }
  .chev {
    align-self: center;
    display: grid;
    color: var(--text-3);
    transform: rotate(-90deg);
    transition: transform var(--dur-fast);
  }
  details[open] .chev {
    transform: none;
  }
  .wait {
    display: grid;
    place-items: center;
    min-height: 160px;
    margin: 0;
    color: var(--text-2);
  }
</style>
