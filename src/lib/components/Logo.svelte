<script lang="ts">
  let { size = 24 }: { size?: number } = $props();
</script>

<!-- The mark in one ink, the color of the text around it, its envelope cut out of the page. -->
<svg class="logo" width={size} height={size} viewBox="0 0 1024 1024" aria-hidden="true">
  <rect x="40" y="40" width="944" height="944" rx="200" fill="currentColor" />
  <rect x="226" y="300" width="572" height="424" rx="56" fill="var(--bg)" />
  <path d="M268 356 L512 552 L756 356" fill="none" stroke="currentColor" stroke-width="52" stroke-linecap="round" stroke-linejoin="round" />
</svg>

<style>
  .logo {
    flex-shrink: 0;
    color: var(--text);
  }
</style>
