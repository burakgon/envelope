<script lang="ts">
  import { onMount } from 'svelte';

  // The living picture of the first page. Nobody waits for it: it comes when everything one can press is there.
  let el: HTMLElement;
  onMount(() => {
    let end = () => {};
    let over = false;
    void import('../look/kit/alive').then(({ Alive, scenes }) => {
      if (over) return;
      const art = new Alive(scenes.pushing);
      const calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
      el.append(art.el);
      art.dawn.jump(calm ? 1 : 0.05).go(1, [2.6, 1]);
      end = () => art.end();
    });
    return () => {
      over = true;
      end();
    };
  });
</script>

<div class="e-scene" bind:this={el}></div>
