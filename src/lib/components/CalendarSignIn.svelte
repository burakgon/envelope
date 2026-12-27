<script lang="ts">
  // Signs in to the calendars and contacts of an account that is here with its mail.
  import { onMount } from 'svelte';
  import { api } from '../api';
  import { modal } from '../actions/modal';
  import { accountName, health } from '../stores/accountHealth.svelte';
  import { mail } from '../stores/mail.svelte';
  import { errorMessage, toasts } from '../stores/toasts.svelte';
  import { t } from '../i18n';
  import { composing } from '../utils/format';
  import { CalendarPlus, Spinner } from '../icons';
  import CalendarFields from './CalendarFields.svelte';

  // The one that was chosen; what comes of it meanwhile changes nothing here.
  const account = health.calendarsOf!;
  const { config, davSignIn } = account;
  const urls = [config.caldavUrl, config.carddavUrl];
  const uid = $props.id();
  const server = davSignIn ?? urls.find(Boolean) ?? '';
  const close = () => (health.calendarsOf = null);

  // Tried with those of the mail until now: it is the password that is wrong, mostly. A provider
  // that is known for it has another user name, too.
  let username = $state(config.davUsername ?? (davSignIn && !urls.includes(davSignIn) ? '' : config.imap?.username || account.email));
  let password = $state('');
  let busy = $state(false);
  let failure = $state<string | null>(null);
  let field: HTMLInputElement | undefined = $state();
  onMount(() => field?.focus());

  async function submit(e: Event) {
    e.preventDefault();
    if (busy) return;
    busy = true;
    failure = null;
    try {
      await api.signInToCalendars(account.id, username.trim(), password);
      await mail.loadAccounts();
      toasts.show(t('calendarSignIn.done', { name: accountName(account) }), { kind: 'success' });
      close();
    } catch (e) {
      failure = errorMessage(e);
    } finally {
      busy = false;
    }
  }

  function key(e: KeyboardEvent) {
    // The app's shortcuts wait until it is closed.
    e.stopPropagation();
    if (e.key === 'Escape' && !composing(e)) {
      e.preventDefault();
      close();
    }
  }
</script>

<div class="backdrop" role="presentation" onpointerdown={(e) => e.target === e.currentTarget && close()}>
  <div class="dialog" role="dialog" aria-labelledby="{uid}-title" tabindex="-1" onkeydown={key} use:modal>
    <div class="head">
      <span class="icon"><CalendarPlus size={18} /></span>
      <div>
        <h3 id="{uid}-title">{t('calendarSignIn.title')}</h3>
        <span class="sub">{account.email}</span>
      </div>
    </div>
    <form onsubmit={submit}>
      <CalendarFields {server} bind:username bind:password bind:field />
      {#if failure}<p class="failure" role="alert">{failure}</p>{/if}
      <footer>
        <button type="button" class="btn" onclick={close}>{t('common.cancel')}</button>
        <button type="submit" class="btn primary" disabled={busy || !username.trim() || !password}>
          {#if busy}<span class="spin"><Spinner size={14} /></span>{/if}{t('accountAlert.signInButton')}
        </button>
      </footer>
    </form>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 1500;
    background: var(--overlay);
    display: grid;
    place-items: center;
    animation: fade-in var(--dur-fast);
  }
  .dialog {
    width: min(420px, calc(100vw - 32px));
    max-height: calc(100vh - 32px);
    overflow: auto;
    padding: 20px;
    border-radius: var(--r-xl);
    background: var(--bg-elevated);
    box-shadow: var(--shadow-lg);
    animation: pop-in var(--dur) var(--ease-out);
  }
  .dialog:focus-visible {
    outline: none;
  }
  .head {
    display: flex;
    gap: 12px;
    align-items: center;
    margin-bottom: 14px;
  }
  .head > div {
    min-width: 0;
  }
  .icon {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: 36px;
    height: 36px;
    border-radius: var(--r-lg);
    color: var(--accent);
    background: color-mix(in oklab, var(--accent) 14%, transparent);
  }
  h3 {
    margin: 0;
    font-size: var(--text-lg);
    font-weight: 600;
  }
  .sub {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    color: var(--text-3);
    font-size: var(--text-sm);
  }
  form {
    display: grid;
    gap: 14px;
  }
  .failure {
    margin: 0;
    padding: 10px 12px;
    border-radius: var(--r-lg);
    color: var(--red);
    background: var(--red-soft);
    line-height: 1.45;
    user-select: text;
  }
  footer {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 4px;
  }
  .spin {
    display: inline-grid;
    animation: spin 1s linear infinite;
  }
</style>
