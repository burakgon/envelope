<script lang="ts">
  // The bar at the bottom of a phone: Mail, Calendar, Contacts and Tasks, and over it the button that
  // writes or adds, both where a thumb reaches.
  import { cal } from '../../stores/calendar.svelte';
  import { compose } from '../../stores/compose.svelte';
  import { people } from '../../stores/contacts.svelte';
  import { mail } from '../../stores/mail.svelte';
  import { tasks } from '../../stores/tasks.svelte';
  import { ui, type View } from '../../stores/ui.svelte';
  import { BookUser, Calendar, ListChecks, Mail, Pen, Plus, UserPlus } from '../../icons';
  import { t } from '../../i18n';

  const tabs = $derived<{ view: View; label: string; icon: typeof Mail }[]>([
    { view: 'mail', label: t('sidebar.modeMail'), icon: Mail },
    { view: 'calendar', label: t('sidebar.modeCalendar'), icon: Calendar },
    { view: 'contacts', label: t('sidebar.modeContacts'), icon: BookUser },
    { view: 'tasks', label: t('tasks.sidebar.mode'), icon: ListChecks },
  ]);
  const primary = $derived(
    {
      mail: { label: t('sidebar.newMessage'), icon: Pen, run: () => compose.new() },
      calendar: { label: t('sidebar.newEvent'), icon: Plus, run: () => cal.newEvent(cal.slot()) },
      contacts: { label: t('sidebar.newContact'), icon: UserPlus, run: () => people.newContact() },
      tasks: { label: t('tasks.sidebar.newTask'), icon: Plus, run: () => tasks.newTask() },
    }[ui.view],
  );

  /** A tab goes to its view; the one on screen goes back to where its view begins. */
  function go(view: View) {
    if (ui.view !== view) {
      ui.view = view;
      return;
    }
    if (view === 'mail') {
      if (mail.isMailbox({ kind: 'unified', role: 'inbox' })) document.querySelector('.phone .list .viewport')?.scrollTo({ top: 0, behavior: 'smooth' });
      else mail.setMailbox({ kind: 'unified', role: 'inbox' });
    } else if (view === 'calendar') cal.today();
    else if (view === 'tasks') tasks.setView('today');
  }
</script>

<button class="fab" aria-label={primary.label} title={primary.label} onclick={primary.run}><primary.icon size={22} strokeWidth={2.2} /></button>
<nav class="tabbar" aria-label="Envelope">
  {#each tabs as tab (tab.view)}
    <button class:on={ui.view === tab.view} aria-current={ui.view === tab.view ? 'page' : undefined} onclick={() => go(tab.view)}>
      <span class="ico">
        <tab.icon size={22} strokeWidth={ui.view === tab.view ? 2.2 : 1.9} />
        {#if tab.view === 'mail' && mail.inboxUnread > 0}<span class="n">{mail.inboxUnread > 99 ? '99+' : mail.inboxUnread}</span>{/if}
      </span>
      <span class="name">{tab.label}</span>
    </button>
  {/each}
</nav>

<style>
  .tabbar {
    display: flex;
    flex-shrink: 0;
    padding: 0 max(4px, env(safe-area-inset-right)) env(safe-area-inset-bottom) max(4px, env(safe-area-inset-left));
    background: var(--bg);
    border-top: 1px solid var(--border);
  }
  .tabbar button {
    flex: 1;
    min-width: 0;
    height: 54px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 3px;
    color: var(--text-3);
  }
  .tabbar button.on {
    color: var(--accent-text);
  }
  .tabbar button:active .ico {
    opacity: 0.6;
  }
  .ico {
    position: relative;
    display: grid;
  }
  .n {
    position: absolute;
    left: 13px;
    top: -5px;
    min-width: 17px;
    height: 17px;
    padding: 0 4px;
    border-radius: var(--r-full);
    font-size: 10.5px;
    font-weight: 600;
    line-height: 17px;
    text-align: center;
    font-variant-numeric: tabular-nums;
    color: var(--accent-fg);
    background: var(--accent-solid);
    box-shadow: 0 0 0 2px var(--bg);
  }
  .name {
    max-width: 100%;
    font-size: 11px;
    font-weight: 500;
    line-height: 1.2;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .fab {
    position: absolute;
    right: calc(16px + env(safe-area-inset-right));
    bottom: calc(71px + env(safe-area-inset-bottom));
    z-index: 5;
    display: grid;
    place-items: center;
    width: 56px;
    height: 56px;
    border-radius: 16px;
    color: var(--accent-fg);
    background: var(--accent-solid);
    box-shadow: 0 4px 14px rgb(0 0 0 / 0.22), 0 1px 3px rgb(0 0 0 / 0.16);
    transition: transform var(--dur) var(--ease);
  }
  .fab:active {
    transform: scale(0.94);
    background: var(--accent-solid-hover);
  }
</style>
