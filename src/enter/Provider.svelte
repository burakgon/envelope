<script lang="ts">
  import type { OAuthProvider } from '../lib/api/types';
  import ProviderMark from './ProviderMark.svelte';
  import { t } from '../lib/i18n';

  // The button of a provider, with the colours, the spacing and the words that both companies ask for.
  let { provider, busy = false, disabled = false, onclick }: { provider: OAuthProvider; busy?: boolean; disabled?: boolean; onclick: () => void } = $props();
</script>

<button class="e-provider e-{provider}" type="button" {onclick} {disabled}>
  {#if busy}<span class="e-busy"></span>{:else}<ProviderMark {provider} size={provider === 'google' ? 20 : 21} />{/if}
  {t('cloud.signIn.with', { provider: provider === 'google' ? 'Google' : 'Microsoft' })}
</button>
