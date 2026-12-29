<script lang="ts">
  import type { OAuthProvider } from '../lib/api/types';
  // Taken unchanged from what the two companies publish for sign-in buttons
  // (developers.google.com/identity/branding-guidelines, learn.microsoft.com/entra/identity-platform/howto-add-branding-in-apps).
  import google from './marks/google.svg?inline';
  import microsoft from './marks/microsoft.svg?inline';

  let { provider, size = 20 }: { provider: OAuthProvider; size?: number } = $props();
</script>

<img src={provider === 'google' ? google : microsoft} width={size} height={size} alt="" draggable="false" />

<style>
  img {
    flex: none;
  }
</style>
