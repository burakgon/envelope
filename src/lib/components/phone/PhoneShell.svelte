<script lang="ts">
  // Envelope on a phone: one screen at a time. The views and the bar of tabs are the first screen;
  // a conversation, and a message being written, slide over it and away again. What the views and
  // the dialogs look like at this size is in phone.css; what back closes is in stores/nav.svelte.ts.
  import { onMount } from 'svelte';
  import { cubicIn, cubicOut } from 'svelte/easing';
  import { cal } from '../../stores/calendar.svelte';
  import { compose } from '../../stores/compose.svelte';
  import { people } from '../../stores/contacts.svelte';
  import { mail } from '../../stores/mail.svelte';
  import { nav } from '../../stores/nav.svelte';
  import { tasks } from '../../stores/tasks.svelte';
  import { ui } from '../../stores/ui.svelte';
  import { install } from '../../utils/install.svelte';
  import { followViewport } from '../../utils/viewport';
  import CalendarView from '../calendar/CalendarView.svelte';
  import Composer from '../Composer.svelte';
  import ContactsView from '../contacts/ContactsView.svelte';
  import Reader from '../Reader.svelte';
  import Sidebar from '../Sidebar.svelte';
  import TasksView from '../tasks/TasksView.svelte';
  import ThreadList from '../ThreadList.svelte';
  import InstallSheet from './InstallSheet.svelte';
  import PhoneBar from './PhoneBar.svelte';
  import PhoneSelection from './PhoneSelection.svelte';
  import { portal } from '../../actions/portal';

  let { list = $bindable(), reader = $bindable() }: { list?: ReturnType<typeof ThreadList>; reader?: ReturnType<typeof Reader> } = $props();

  const inMail = $derived(ui.view === 'mail');
  const reading = $derived(inMail && (mail.detail != null || mail.detailLoading));
  const writing = $derived(compose.floating.length > 0);
  const atInbox = $derived(mail.isMailbox({ kind: 'unified', role: 'inbox' }) || !!mail.search);
  /** Rows are being chosen: their actions take the place of the tabs. */
  const choosing = $derived(inMail && !reading && mail.checked.size > 0);
  const searching = $derived(inMail && (ui.searchOpen || !!mail.search));

  /** A person or a task has the screen: the tabs leave it to them. */
  const inside = $derived((ui.view === 'contacts' && !!(people.editing || people.detail)) || (ui.view === 'tasks' && tasks.openId != null));

  onMount(() => {
    const stops = [followViewport(), nav.start()];
    return () => stops.forEach((stop) => stop());
  });

  // What back closes, the first opened first.
  $effect(() => {
    if (!inMail) return nav.layer(() => (ui.view = 'mail'));
  });
  $effect(() => {
    if (inMail && !atInbox) return nav.layer(() => mail.setMailbox({ kind: 'unified', role: 'inbox' }));
  });
  $effect(() => {
    if (ui.view === 'calendar' && cal.cameFrom) return nav.layer(() => cal.back());
  });
  $effect(() => {
    if (ui.view === 'tasks' && tasks.openId != null) return nav.layer(() => tasks.closeDetail());
  });
  $effect(() => {
    if (ui.view === 'contacts' && people.detail) return nav.layer(() => people.select(null));
  });
  $effect(() => {
    // Asks first when something was changed; if it is kept, back has nothing to close and finds it again.
    if (ui.view === 'contacts' && people.editing) return nav.layer(() => people.closeEditor());
  });
  $effect(() => {
    if (searching)
      return nav.layer(() => {
        ui.searchOpen = false;
        mail.setSearch('');
      });
  });
  $effect(() => {
    if (choosing) return nav.layer(() => mail.checked.clear());
  });
  $effect(() => {
    if (reading) return nav.layer(() => mail.closeThread());
  });

  /** A screen slides in from the side it goes back to, unless the browser draws the way back itself. */
  function slide(node: HTMLElement, { up = false }: { up?: boolean }, { direction }: { direction: 'in' | 'out' | 'both' }) {
    const calm = matchMedia('(prefers-reduced-motion: reduce)').matches || nav.drawn;
    return {
      duration: calm ? 0 : direction === 'in' ? 240 : 190,
      easing: direction === 'in' ? cubicOut : cubicIn,
      css: (_: number, u: number) => (up ? `transform: translate3d(0, ${u * 100}%, 0)` : `transform: translate3d(${u * 100}%, 0, 0)`),
    };
  }

  /** A message being written is a layer of its own. */
  function written(node: HTMLElement, key: number) {
    return { destroy: nav.layer(() => compose.close(key)) };
  }
</script>

<div class="phone">
  <div class="base" inert={reading || writing}>
    <main>
      <!-- The list stays while another tab is on screen, and under the conversation opened from it: where it was scrolled to. -->
      <div class="tab" class:away={!inMail} inert={!inMail}><ThreadList bind:this={list} /></div>
      {#if ui.view === 'calendar'}
        <CalendarView />
      {:else if ui.view === 'tasks'}
        <TasksView />
      {:else if ui.view === 'contacts'}
        <ContactsView />
      {/if}
    </main>
    {#if choosing}<PhoneSelection onmore={() => list?.openCheckedMenu()} />{:else if !searching && !inside}<PhoneBar />{/if}
  </div>
  <Sidebar drawer />
  {#if install.explaining}<InstallSheet />{/if}

  {#if reading}
    <div class="screen" in:slide={{}} out:slide={{}}><Reader bind:this={reader} /></div>
  {/if}
  {#each compose.floating as c (c.key)}
    <div class="screen writing" in:slide={{ up: true }} out:slide={{ up: true }} use:portal use:written={c.key}><Composer state={c} /></div>
  {/each}
</div>

<style>
  .phone {
    position: fixed;
    top: var(--view-top, 0);
    left: 0;
    right: 0;
    /* As tall as what the keyboard leaves (utils/viewport.ts). */
    height: var(--view-height, 100dvh);
    overflow: hidden;
    background: var(--bg);
  }
  .base,
  .screen {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    background: var(--bg);
  }
  .screen {
    z-index: 10;
    box-shadow: 0 0 24px rgb(0 0 0 / 0.16);
  }
  /* At the end of the page (use:portal), over a file or a dialog it was begun from. */
  .screen.writing {
    position: fixed;
    inset: var(--view-top, 0) 0 auto;
    height: var(--view-height, 100dvh);
    z-index: 1360;
  }
  main {
    position: relative;
    flex: 1;
    min-height: 0;
    display: flex;
  }
  .tab {
    flex: 1;
    min-width: 0;
    display: flex;
  }
  .tab.away {
    position: absolute;
    inset: 0;
    visibility: hidden;
    content-visibility: hidden;
  }
</style>
