<script lang="ts">
  let {
    checked,
    onchange,
    label,
    disabled = false,
  }: {
    checked: boolean;
    onchange: (v: boolean) => void;
    /** The switch's name for screen readers; without it, the switch is inside a <label> that names it. */
    label?: string;
    /** Nothing it changes is in use. */
    disabled?: boolean;
  } = $props();
</script>

<button class="toggle" class:on={checked} role="switch" aria-checked={checked} aria-label={label || undefined} {disabled} onclick={() => onchange(!checked)}>
  <span class="knob"></span>
</button>

<style>
  .toggle:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .toggle {
    position: relative;
    width: 38px;
    height: 22px;
    border-radius: var(--r-lg);
    flex-shrink: 0;
    background: var(--border-strong);
    transition: background var(--dur) var(--ease);
  }
  .toggle.on {
    background: var(--accent);
  }
  .knob {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 18px;
    height: 18px;
    border-radius: 50%;
    background: #fff;
    box-shadow: 0 1px 3px rgb(0 0 0 / 0.25);
    transition: transform var(--dur) var(--ease-out);
  }
  .on .knob {
    transform: translateX(16px);
  }
</style>
