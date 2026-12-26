<script lang="ts">
  import { t } from '../../i18n';
  import { Check, Copy } from '../../icons';

  /** A recovery code to write down: shown this once. */
  let { code }: { code: string } = $props();
  let copied = $state(false);

  async function copy() {
    try {
      await navigator.clipboard.writeText(code);
    } catch {
      // Not allowed here: the code can still be marked and written down.
      return;
    }
    copied = true;
    setTimeout(() => (copied = false), 2000);
  }
</script>

<div class="code">
  <!-- Read out sign by sign: it has to be written down exactly. -->
  <output aria-label={t('cloud.recovery.code')}>{code}</output>
  <button class="btn sm" onclick={copy}>
    {#if copied}<Check size={14} />{t('common.copied')}{:else}<Copy size={14} />{t('common.copy')}{/if}
  </button>
</div>

<style>
  .code {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 10px;
    padding: 14px 16px;
    border: 1px solid var(--border-strong);
    border-radius: var(--r);
    background: var(--bg-sunken);
  }
  output {
    font-family: var(--font-mono);
    font-size: var(--text-lg);
    font-weight: 600;
    letter-spacing: 0.04em;
    user-select: all;
    overflow-wrap: anywhere;
  }
</style>
