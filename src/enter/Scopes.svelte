<script lang="ts">
  import type { Account, AgentScope } from '../lib/api/types';
  import { AREAS, READ_SCOPES, SCOPE_TEXT, withScope } from '../lib/cloud/scopes';
  import { t } from '../lib/i18n';

  // What an agent may do, and with which mailboxes: each thing can be taken back before one says yes.
  let {
    scopes = $bindable(),
    accounts = $bindable(),
    offered,
    mailboxes,
  }: {
    scopes: AgentScope[];
    /** The mail accounts it may use; null for all, those added later too. */
    accounts: number[] | null;
    offered: AgentScope[];
    mailboxes: Account[];
  } = $props();
  const uid = $props.id();

  const areas = $derived(AREAS.map((a) => ({ title: a.title, scopes: [a.read, ...a.more].filter((s) => offered.includes(s)) })).filter((a) => a.scopes.length));
  const onlyReads = $derived(scopes.length > 0 && scopes.every((s) => READ_SCOPES.includes(s)));

  function pick(id: number, on: boolean) {
    const now = accounts ?? [];
    accounts = on ? [...now, id] : now.filter((x) => x !== id);
  }
</script>

<div class="e-scopes">
  <div class="e-top">
    <b>{t('cloud.scope.title')}</b>
    <button type="button" class="e-word" disabled={onlyReads} onclick={() => (scopes = scopes.filter((s) => READ_SCOPES.includes(s)))}>{t('cloud.scope.onlyRead')}</button>
  </div>
  {#each areas as area (area.title)}
    <fieldset>
      <legend>{t(area.title)}</legend>
      <div class="e-all">
        {#each area.scopes as scope (scope)}
          <label class="e-onoff">
            <b>{t(SCOPE_TEXT[scope].name)}</b><small id="{uid}-{scope}">{t(SCOPE_TEXT[scope].about)}</small>
            <input type="checkbox" role="switch" checked={scopes.includes(scope)} aria-describedby="{uid}-{scope}" onchange={(e) => (scopes = withScope(scopes, scope, e.currentTarget.checked))} />
          </label>
          {#if scope === 'mail.send' && scopes.includes(scope)}<p class="e-says e-warn" role="alert">{t('cloud.scope.sendWarning')}</p>{/if}
        {/each}
      </div>
    </fieldset>
  {/each}

  {#if mailboxes.length > 1 || accounts !== null}
    <fieldset>
      <legend>{t('cloud.scope.accounts')}</legend>
      <div class="e-all">
        <label class="e-onoff">
          <b>{t('cloud.scope.allAccounts')}</b><small>{t('cloud.scope.allAccountsAbout')}</small>
          <input type="checkbox" role="switch" checked={accounts === null} onchange={(e) => (accounts = e.currentTarget.checked ? null : mailboxes.slice(0, 1).map((a) => a.id))} />
        </label>
        {#if accounts !== null}
          {#each mailboxes as a (a.id)}
            <label class="e-onoff">
              <b>{a.email}</b>
              <input type="checkbox" role="switch" checked={accounts.includes(a.id)} onchange={(e) => pick(a.id, e.currentTarget.checked)} />
            </label>
          {/each}
        {/if}
      </div>
    </fieldset>
  {/if}
</div>

<style>
  .e-scopes {
    display: grid;
    gap: 20px;
  }
  .e-top {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 12px;
  }
  .e-top b {
    font-weight: 600;
    font-size: 15px;
  }
  .e-top button:disabled {
    color: var(--t3);
  }
  legend {
    padding: 0 0 7px 20px;
    font-size: 13px;
    line-height: 18px;
    color: var(--t3);
  }
  .e-all {
    border-radius: 20px;
    background: rgb(255 255 255 / .045);
  }
  .e-all .e-onoff {
    border-radius: 0;
    background: none;
  }
  .e-all > * + .e-onoff {
    box-shadow: inset 0 1px 0 rgb(255 255 255 / .055);
  }
  .e-onoff b {
    overflow-wrap: anywhere;
  }
  .e-says {
    margin: 0 12px 12px;
    border-radius: 12px;
  }
</style>
