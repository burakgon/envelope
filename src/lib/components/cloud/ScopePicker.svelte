<script lang="ts">
  import type { Account, AgentScope } from '../../api/types';
  import { AREAS, READ_SCOPES, SCOPE_TEXT, withScope } from '../../cloud/scopes';
  import { t } from '../../i18n';
  import { AlertCircle } from '../../icons';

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

<div class="picker">
  <div class="top">
    <span>{t('cloud.scope.title')}</span>
    <button type="button" class="link" disabled={onlyReads} onclick={() => (scopes = scopes.filter((s) => READ_SCOPES.includes(s)))}>{t('cloud.scope.onlyRead')}</button>
  </div>
  {#each areas as area (area.title)}
    <fieldset>
      <legend>{t(area.title)}</legend>
      {#each area.scopes as scope (scope)}
        <label class="scope">
          <input type="checkbox" checked={scopes.includes(scope)} aria-describedby="{uid}-{scope}" onchange={(e) => (scopes = withScope(scopes, scope, e.currentTarget.checked))} />
          <span><b>{t(SCOPE_TEXT[scope].name)}</b><small id="{uid}-{scope}">{t(SCOPE_TEXT[scope].about)}</small></span>
        </label>
        {#if scope === 'mail.send' && scopes.includes(scope)}
          <p class="warning" role="alert"><AlertCircle size={16} /><span>{t('cloud.scope.sendWarning')}</span></p>
        {/if}
      {/each}
    </fieldset>
  {/each}

  {#if mailboxes.length > 1 || accounts !== null}
    <fieldset>
      <legend>{t('cloud.scope.accounts')}</legend>
      <label class="scope">
        <input type="radio" name="{uid}-accounts" checked={accounts === null} onchange={() => (accounts = null)} />
        <span><b>{t('cloud.scope.allAccounts')}</b><small>{t('cloud.scope.allAccountsAbout')}</small></span>
      </label>
      <label class="scope">
        <input type="radio" name="{uid}-accounts" checked={accounts !== null} onchange={() => (accounts = mailboxes.slice(0, 1).map((a) => a.id))} />
        <span><b>{t('cloud.scope.someAccounts')}</b></span>
      </label>
      {#if accounts !== null}
        <div class="boxes">
          {#each mailboxes as a (a.id)}
            <label class="scope">
              <input type="checkbox" checked={accounts.includes(a.id)} onchange={(e) => pick(a.id, e.currentTarget.checked)} />
              <span>{a.email}</span>
            </label>
          {/each}
        </div>
      {/if}
    </fieldset>
  {/if}
</div>

<style>
  .picker {
    display: grid;
    gap: 14px;
  }
  .top {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 12px;
    font-weight: 600;
  }
  .link {
    color: var(--accent-text);
    font-weight: 400;
  }
  .link:disabled {
    color: var(--text-3);
  }
  fieldset {
    margin: 0;
    padding: 10px 14px 12px;
    border: 1px solid var(--border);
    border-radius: var(--r);
    min-width: 0;
  }
  legend {
    padding: 0 6px;
    margin-left: -6px;
    color: var(--text-3);
    font-size: var(--text-sm);
  }
  .scope {
    display: flex;
    gap: 10px;
    align-items: flex-start;
    padding: 5px 0;
    cursor: pointer;
  }
  .scope input {
    margin: 2px 0 0;
    flex: none;
  }
  .scope b {
    display: block;
    font-weight: 500;
  }
  .scope small {
    display: block;
    color: var(--text-3);
    font-size: var(--text-sm);
    line-height: 1.45;
  }
  .boxes {
    padding-left: 24px;
  }
  .boxes span {
    overflow-wrap: anywhere;
  }
  .warning {
    display: flex;
    gap: 10px;
    margin: 4px 0 8px 24px;
    padding: 10px 12px;
    border-radius: var(--r);
    background: var(--amber-soft);
    line-height: 1.5;
  }
  .warning :global(svg) {
    flex: none;
    margin-top: 1px;
    color: var(--amber);
  }
</style>
