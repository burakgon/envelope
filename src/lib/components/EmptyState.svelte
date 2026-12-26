<script lang="ts">
  import { accountName, health } from '../stores/accountHealth.svelte';
  import { mail } from '../stores/mail.svelte';
  import { ui } from '../stores/ui.svelte';
  import { t, type MessageKey, type Params } from '../i18n';
  import ComingMail from './ComingMail.svelte';

  type Kind = 'away' | 'none' | 'coming' | 'waiting' | 'hidden' | 'zero' | 'search' | 'snoozed' | 'starred' | 'vip' | 'empty';

  /** An account whose mail has never come, because something is in the way (the banner above says what). */
  const waiting = $derived(mail.isMailView ? mail.shownAccounts.find((a) => health.problem(a) && !mail.hasMail(a.id)) : undefined);
  /** An account whose archived mail Gmail does not show us. */
  const hiding = $derived(mail.isArchiveView ? mail.shownAccounts.find((a) => health.hidesArchive(a)) : undefined);

  const kind = $derived.by((): Kind => {
    if (mail.away) return 'away';
    if (mail.ready && !mail.accounts.length) return 'none';
    if (mail.search) return 'search';
    if (mail.fetching || !mail.certain) return 'coming';
    if (waiting) return 'waiting';
    if (hiding) return 'hidden';
    if (mail.isInboxView) return 'zero';
    if (mail.mailbox.kind === 'snoozed') return 'snoozed';
    if (mail.mailbox.kind === 'starred') return 'starred';
    if (mail.mailbox.kind === 'vip') return 'vip';
    return 'empty';
  });

  // Search operators and shortcut keys stay as they are in every language.
  const copy: Record<Kind, { title: MessageKey; body: MessageKey; params?: Params }> = $derived({
    away: { title: 'cloud.notHere.title', body: 'cloud.notHere.text' },
    none: { title: 'onboarding.addAccountTitle', body: 'onboarding.addAccountSub' },
    coming: { title: 'coming.title', body: 'coming.goesOn' },
    waiting: { title: 'coming.waitingTitle', body: 'coming.waitingBody', params: { name: waiting ? accountName(waiting) : '' } },
    hidden: { title: 'emptyState.folderEmptyTitle', body: 'coming.hidden', params: { name: hiding ? accountName(hiding) : '' } },
    zero: { title: 'emptyState.inboxZeroTitle', body: 'emptyState.inboxZeroBody' },
    search: { title: 'emptyState.searchTitle', body: 'emptyState.searchBody', params: { operators: 'from:, has:attachment, after:2026-01-01' } },
    snoozed: { title: 'emptyState.snoozedTitle', body: 'emptyState.snoozedBody', params: { key: 'H' } },
    starred: { title: 'emptyState.starredTitle', body: 'emptyState.starredBody', params: { key: 'S' } },
    vip: { title: 'vip.emptyTitle', body: 'vip.emptyBody' },
    empty: { title: 'emptyState.folderEmptyTitle', body: 'emptyState.folderEmptyBody' },
  });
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
  {#if kind === 'coming'}<ComingMail empty />{/if}
  <p>{t(copy[kind].body, copy[kind].params)}</p>
  {#if kind === 'none'}<button class="btn primary" onclick={() => ui.open('addAccount')}>{t('sidebar.addAccount')}</button>{/if}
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
  .btn {
    margin-top: 16px;
  }
  p {
    margin: 0;
    max-width: 280px;
    color: var(--text-3);
    line-height: 1.5;
  }
</style>
