<script lang="ts">
  import { mail } from '../stores/mail.svelte';
  import { t, type MessageKey, type Params } from '../i18n';

  type Kind = 'zero' | 'search' | 'snoozed' | 'starred' | 'vip' | 'empty';

  const kind = $derived.by((): Kind => {
    if (mail.search) return 'search';
    if (mail.isInboxView) return 'zero';
    if (mail.mailbox.kind === 'snoozed') return 'snoozed';
    if (mail.mailbox.kind === 'starred') return 'starred';
    if (mail.mailbox.kind === 'vip') return 'vip';
    return 'empty';
  });

  // Search operators and shortcut keys stay as they are in every language.
  const copy: Record<Kind, { title: MessageKey; body: MessageKey; params?: Params }> = {
    zero: { title: 'emptyState.inboxZeroTitle', body: 'emptyState.inboxZeroBody' },
    search: { title: 'emptyState.searchTitle', body: 'emptyState.searchBody', params: { operators: 'from:, has:attachment, after:2026-01-01' } },
    snoozed: { title: 'emptyState.snoozedTitle', body: 'emptyState.snoozedBody', params: { key: 'H' } },
    starred: { title: 'emptyState.starredTitle', body: 'emptyState.starredBody', params: { key: 'S' } },
    vip: { title: 'vip.emptyTitle', body: 'vip.emptyBody' },
    empty: { title: 'emptyState.folderEmptyTitle', body: 'emptyState.folderEmptyBody' },
  };
</script>

<div class="empty">
  <!-- A mark drawn in lines of the text's grey: a tick when everything is dealt with, else an envelope. -->
  {#if kind === 'zero'}
    <svg class="art" viewBox="0 0 48 48" aria-hidden="true">
      <circle cx="24" cy="24" r="21" fill="none" stroke="currentColor" stroke-width="1.75" />
      <path d="M15.5 24.5 L21.5 30.5 L33 18.5" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" />
    </svg>
  {:else}
    <svg class="art" viewBox="0 0 48 48" aria-hidden="true">
      <rect x="5" y="11" width="38" height="27" rx="3" fill="none" stroke="currentColor" stroke-width="1.75" />
      <path d="M7 14 L24 27 L41 14" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" />
    </svg>
  {/if}
  <h2>{t(copy[kind].title)}</h2>
  <p>{t(copy[kind].body, copy[kind].params)}</p>
</div>

<style>
  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    text-align: center;
    height: 100%;
    padding: 40px 32px 80px;
    animation: fade-in var(--dur-slow) var(--ease);
  }
  .art {
    width: 44px;
    margin-bottom: 14px;
    color: var(--text-4);
  }
  h2 {
    margin: 0 0 4px;
    font-size: var(--text-md);
    font-weight: 600;
  }
  p {
    margin: 0;
    max-width: 280px;
    color: var(--text-3);
    line-height: 1.5;
  }
</style>
