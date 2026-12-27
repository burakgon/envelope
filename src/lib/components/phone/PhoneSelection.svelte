<script lang="ts">
  // In place of the tabs while conversations are selected on a phone: what can be done with them.
  import { mail } from '../../stores/mail.svelte';
  import { Archive, Clock, Mail, MailOpen, More, Trash } from '../../icons';
  import SnoozeMenu from '../SnoozeMenu.svelte';
  import { t } from '../../i18n';

  /** `onmore` opens the menu a long press opens elsewhere, with everything else. */
  let { onmore }: { onmore: () => void } = $props();

  let snoozing = $state(false);
  const ids = $derived([...mail.checked]);
  const unread = $derived(mail.items.some((th) => mail.checked.has(th.id) && th.unreadCount > 0));

  /** Done with them: the selection is over. */
  function run(act: () => unknown) {
    act();
    mail.checked.clear();
  }
</script>

<div class="acts" role="toolbar" aria-label={t('threadList.selectedCount', { count: ids.length })}>
  <button onclick={() => run(() => mail.archive(ids))}><Archive size={21} /><span>{t('threadList.archive')}</span></button>
  <button onclick={() => run(() => mail.trash(ids))}><Trash size={21} /><span>{t('common.delete')}</span></button>
  <button onclick={() => run(() => mail.setRead(ids, unread))}>
    {#if unread}<MailOpen size={21} />{:else}<Mail size={21} />{/if}<span>{t(unread ? 'phone.read' : 'phone.unread')}</span>
  </button>
  <button onclick={() => (snoozing = true)}><Clock size={21} /><span>{t('threadList.snooze')}</span></button>
  <button onclick={onmore}><More size={21} /><span>{t('common.more')}</span></button>
</div>

{#if snoozing}
  <SnoozeMenu x={0} y={0} onclose={() => (snoozing = false)} onpick={(ts) => { snoozing = false; run(() => mail.snooze(ts, ids)); }} />
{/if}

<style>
  .acts {
    display: flex;
    flex-shrink: 0;
    padding: 0 max(4px, env(safe-area-inset-right)) env(safe-area-inset-bottom) max(4px, env(safe-area-inset-left));
    background: var(--bg);
    border-top: 1px solid var(--border);
  }
  button {
    flex: 1;
    min-width: 0;
    height: 54px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 3px;
    color: var(--text-2);
  }
  button:active {
    background: var(--bg-active);
  }
  span {
    max-width: 100%;
    padding: 0 2px;
    font-size: 11px;
    font-weight: 500;
    line-height: 1.2;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
