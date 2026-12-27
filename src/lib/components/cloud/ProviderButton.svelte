<script lang="ts">
  import type { OAuthProvider } from '../../api/types';
  import { t } from '../../i18n';
  import { Spinner } from '../../icons';
  import ProviderMark from './ProviderMark.svelte';

  // The button of a provider, with the colours, the spacing and the words that both companies ask for.
  let { provider, busy = false, disabled = false, onclick }: { provider: OAuthProvider; busy?: boolean; disabled?: boolean; onclick: () => void } = $props();
  const name = $derived(provider === 'google' ? 'Google' : 'Microsoft');
</script>

<button class="btn lg {provider}" {onclick} {disabled}>
  {#if busy}<span class="spin"><Spinner size={18} /></span>{:else}<ProviderMark {provider} size={provider === 'google' ? 20 : 21} />{/if}
  {t('cloud.signIn.with', { provider: name })}
</button>

<style>
  .btn {
    --over: rgb(48 48 48 / 0.08);
    --press: rgb(48 48 48 / 0.12);
    height: 40px;
    padding: 0 12px;
    gap: 10px;
    background: var(--fill) linear-gradient(var(--state, transparent) 0 0);
    box-shadow: inset 0 0 0 1px var(--stroke);
    color: var(--font);
  }
  .btn:hover {
    --state: var(--over);
  }
  .btn:active {
    --state: var(--press);
  }
  .google {
    --fill: #ffffff;
    --stroke: #747775;
    --font: #1f1f1f;
    font: 500 14px/20px 'Google Sans', var(--font-sans);
  }
  .microsoft {
    --fill: #ffffff;
    --stroke: #8c8c8c;
    --font: #5e5e5e;
    height: 41px;
    /* Their file has a pixel of air around the squares. */
    padding: 0 12px 0 11px;
    gap: 11px;
    font: 600 15px/20px 'Segoe UI', var(--font-sans);
  }
  :global([data-theme='dark']) .btn {
    --over: rgb(255 255 255 / 0.08);
    --press: rgb(255 255 255 / 0.12);
  }
  :global([data-theme='dark']) .google {
    --fill: #131314;
    --stroke: #8e918f;
    --font: #e3e3e3;
  }
  :global([data-theme='dark']) .microsoft {
    --fill: #2f2f2f;
    --stroke: transparent;
    --font: #ffffff;
  }
  .spin {
    display: grid;
    animation: spin 0.9s linear infinite;
  }
</style>
