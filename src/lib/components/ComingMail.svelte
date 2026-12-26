<script lang="ts">
  // How much of the mail is here, while the rest is being fetched: a line above the list, or in the
  // middle of one that has nothing to show yet.
  import { mail } from '../stores/mail.svelte';
  import { formatCount, t } from '../i18n';

  let { empty = false }: { empty?: boolean } = $props();

  const coming = $derived(mail.coming);
  const amount = $derived(coming ? { done: formatCount(coming.fetched), total: formatCount(coming.total) } : null);
</script>

<div class="coming" class:alone={empty} title={empty ? undefined : t('coming.goesOn')}>
  {#if !empty && amount}<span class="text truncate">{t('coming.older', amount)}</span>{/if}
  <span
    class="track"
    role="progressbar"
    aria-label={t('coming.title')}
    aria-valuemin={0}
    aria-valuemax={coming?.total ?? 100}
    aria-valuenow={coming?.fetched}
  >
    <!-- Before the server has said how much there is, only that something happens. -->
    <span class="done" class:unknown={!coming} style:width={coming ? `${(coming.fetched / coming.total) * 100}%` : undefined}></span>
  </span>
  {#if empty && amount}<span class="text">{t('coming.amount', amount)}</span>{/if}
</div>

<style>
  .coming {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0 16px 10px;
    color: var(--text-3);
    font-size: var(--text-sm);
    font-variant-numeric: tabular-nums;
    animation: fade-in var(--dur-slow) var(--ease);
  }
  .coming.alone {
    align-items: center;
    width: min(220px, 100%);
    margin: 14px 0 12px;
  }
  .track {
    width: 100%;
    height: 3px;
    overflow: hidden;
    border-radius: 2px;
    background: var(--bg-active);
  }
  .done {
    display: block;
    height: 100%;
    border-radius: inherit;
    background: var(--accent);
    transition: width 0.5s linear;
  }
  .done.unknown {
    width: 30%;
    animation: to-and-fro 1.6s var(--ease) infinite alternate;
  }
  @keyframes to-and-fro {
    from {
      transform: translateX(-20%);
    }
    to {
      transform: translateX(255%);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .done.unknown {
      width: 100%;
      opacity: 0.4;
      animation: none;
    }
  }
</style>
