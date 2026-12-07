<script lang="ts">
  import type { Address } from '../api';
  import { avatarHue, initials } from '../utils/format';

  let { person, size = 32, ring = null }: { person: Address | null | undefined; size?: number; ring?: string | null } = $props();

  const key = $derived((person?.email ?? '?').toLowerCase());
  const hue = $derived(avatarHue(key));
  const letters = $derived(initials(person));
</script>

<span
  class="avatar"
  style:width="{size}px"
  style:height="{size}px"
  style:font-size="{Math.round(size * 0.4)}px"
  style:--h={hue}
  style:box-shadow={ring ? `0 0 0 2px var(--bg), 0 0 0 3.5px ${ring}` : null}
  aria-hidden="true"
>
  {letters}
</span>

<style>
  .avatar {
    display: inline-grid;
    place-items: center;
    flex-shrink: 0;
    border-radius: 50%;
    font-weight: 600;
    color: oklch(0.42 0.05 var(--h));
    background: oklch(0.92 0.025 var(--h));
    user-select: none;
  }
  /* A hue for each person, kept quiet: told apart, not decorated. */
  :global([data-theme='dark']) .avatar {
    color: oklch(0.86 0.04 var(--h));
    background: oklch(0.33 0.025 var(--h));
  }
</style>
