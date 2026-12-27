<script lang="ts">
  import { onMount } from 'svelte';
  import { api } from '../../api';
  import type { Agent, AgentEntry, AgentScope } from '../../api';
  import { ALL_SCOPES, READ_SCOPES, SCOPE_TEXT } from '../../cloud/scopes';
  import { dialogs } from '../../stores/dialogs.svelte';
  import { mail } from '../../stores/mail.svelte';
  import { errorMessage, toasts } from '../../stores/toasts.svelte';
  import { t } from '../../i18n';
  import { dateFormat, relative } from '../../utils/format';
  import { Bot, Check, Copy, ExternalLink, Plus, Spinner } from '../../icons';
  import ScopePicker from './ScopePicker.svelte';
  import './section.css';

  const cloud = api.cloud!;
  const uid = $props.id();
  const address = cloud.agentsUrl();

  let agents = $state<Agent[] | null>(null);
  let error = $state<string | null>(null);
  let copied = $state<string | null>(null);
  let log = $state<{ of: string; entries: AgentEntry[] } | null>(null);

  let making = $state(false);
  let busy = $state(false);
  let name = $state('');
  let scopes = $state<AgentScope[]>([...READ_SCOPES]);
  let accounts = $state<number[] | null>(null);
  let days = $state('90');
  let token = $state<string | null>(null);

  const guides = $derived([
    { name: 'Claude', text: t('cloud.agents.claude') },
    { name: 'ChatGPT', text: t('cloud.agents.chatgpt') },
    { name: 'Claude Code', text: t('cloud.agents.claudeCode'), code: `claude mcp add --transport http envelope ${address}` },
    { name: 'Cursor', text: t('cloud.agents.cursor'), code: JSON.stringify({ mcpServers: { envelope: { url: address } } }, null, 2) },
    { name: 'Hermes', text: t('cloud.agents.hermes'), code: `hermes mcp add envelope --url ${address} --auth oauth` },
    { name: t('cloud.agents.other'), text: t('cloud.agents.otherText'), code: 'Authorization: Bearer env_…' },
  ]);

  const load = async () => {
    try {
      agents = await cloud.agents();
    } catch (e) {
      error = errorMessage(e);
    }
  };
  onMount(load);

  /** The person signs in once more for a token, which the app itself cannot ask for. */
  const inBrowser = () => cloud.inBrowser!('agents').catch((e) => toasts.error(errorMessage(e)));

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      // Not allowed here: it can still be marked.
      return;
    }
    copied = text;
    setTimeout(() => copied === text && (copied = null), 2000);
  }

  const boxes = (a: Agent) =>
    a.accounts === null ? t('cloud.scope.allAccounts') : a.accounts.map((id) => mail.accounts.find((x) => x.id === id)?.email).filter(Boolean).join(', ') || t('cloud.agents.noAccounts');

  async function remove(a: Agent) {
    const sure = await dialogs.confirm({ title: t('cloud.agents.removeTitle', { name: a.name }), message: t('cloud.agents.removeText'), confirmLabel: t('common.remove'), danger: true });
    if (!sure) return;
    try {
      await cloud.removeAgent(a.id);
      agents = agents!.filter((x) => x.id !== a.id);
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  async function showLog(a: Agent) {
    if (log?.of === a.id) {
      log = null;
      return;
    }
    try {
      log = { of: a.id, entries: await cloud.agentLog(a.id, 100) };
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  /** The form opens below what shows. */
  function begin(form: HTMLFormElement) {
    form.scrollIntoView({ block: 'start' });
    form.querySelector('input')?.focus({ preventScroll: true });
  }

  async function make() {
    busy = true;
    try {
      const made = await cloud.createToken({ name: name.trim(), scopes: $state.snapshot(scopes), accounts: $state.snapshot(accounts), expiresInDays: Number(days) || null });
      token = made.token;
      agents = [made.agent, ...(agents ?? [])];
      making = false;
      name = '';
      scopes = [...READ_SCOPES];
      accounts = null;
    } catch (e) {
      toasts.error(errorMessage(e));
    } finally {
      busy = false;
    }
  }
</script>

{#snippet copyButton(text: string)}
  <button class="btn sm" onclick={() => copy(text)}>{#if copied === text}<Check size={14} />{t('common.copied')}{:else}<Copy size={14} />{t('common.copy')}{/if}</button>
{/snippet}

<svelte:window onfocus={() => cloud.inBrowser && load()} />

<div class="cloud-section">
  <h2>{t('cloud.agents.title')}</h2>
  <p class="desc">{t('cloud.agents.desc')}</p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  <div class="group">
    <div class="row">
      <div class="txt"><b>{t('cloud.agents.address')}</b><code>{address}</code></div>
      {@render copyButton(address)}
    </div>
    <div class="guides">
      {#each guides as g (g.name)}
        <details>
          <summary>{g.name}</summary>
          <p>{g.text}</p>
          {#if g.code}<div class="code"><pre>{g.code}</pre>{@render copyButton(g.code)}</div>{/if}
        </details>
      {/each}
    </div>
  </div>

  <h3>{t('cloud.agents.connected')}</h3>
  {#if agents}
    <div class="group">
      {#each agents as a (a.id)}
        <div class="row">
          <Bot size={17} />
          <div class="txt">
            <b>{a.name}</b>
            <span>
              {a.lastUsedAt ? t('cloud.agents.used', { when: relative(a.lastUsedAt) }) : t('cloud.agents.unused')}{#if a.expiresAt}{' · '}{t('cloud.agents.expires', { date: dateFormat({ dateStyle: 'medium' }).format(a.expiresAt) })}{/if}
            </span>
            <span class="may">{#each ALL_SCOPES.filter((s) => a.scopes.includes(s)) as s (s)}<i class:send={s === 'mail.send'}>{t(SCOPE_TEXT[s].name)}</i>{/each}</span>
            <span>{boxes(a)}</span>
          </div>
          <div class="btns">
            <button class="btn sm" aria-expanded={log?.of === a.id} onclick={() => showLog(a)}>{t('cloud.agents.log')}</button>
            <button class="btn sm" onclick={() => remove(a)}>{t('common.remove')}</button>
          </div>
          {#if log?.of === a.id}
            <ul class="log">
              {#each log.entries as entry, i (i)}
                <li class:failed={!entry.ok}><time datetime={new Date(entry.at).toISOString()}>{dateFormat({ dateStyle: 'short', timeStyle: 'short' }).format(entry.at)}</time><span>{entry.summary || entry.tool}</span></li>
              {:else}
                <li>{t('cloud.agents.logEmpty')}</li>
              {/each}
            </ul>
          {/if}
        </div>
      {:else}
        <div class="empty">{t('cloud.agents.none')}</div>
      {/each}
    </div>
  {/if}

  <h3>{t('cloud.agents.token')}</h3>
  <p class="desc">{t('cloud.agents.tokenDesc')}</p>
  {#if token}
    <div class="group">
      <div class="row">
        <div class="txt"><b>{t('cloud.agents.tokenOnce')}</b><code class="token">{token}</code></div>
        <div class="btns">{@render copyButton(token)}<button class="btn sm" onclick={() => (token = null)}>{t('cloud.done')}</button></div>
      </div>
    </div>
  {/if}
  {#if cloud.inBrowser}
    <p class="desc">{t('desktop.account.moreText')}</p>
    <button class="btn" onclick={inBrowser}>{t('desktop.account.open')} <ExternalLink size={14} /></button>
  {:else if making}
    <form class="make" use:begin onsubmit={(e) => { e.preventDefault(); make(); }}>
      <div>
        <label class="label" for="{uid}-name">{t('cloud.agents.tokenName')}</label>
        <input id="{uid}-name" class="input" bind:value={name} maxlength="100" placeholder={t('cloud.agents.tokenNameHint')} autocomplete="off" />
      </div>
      <ScopePicker bind:scopes bind:accounts offered={ALL_SCOPES} mailboxes={mail.accounts} />
      <div>
        <label class="label" for="{uid}-days">{t('cloud.agents.tokenEnds')}</label>
        <select id="{uid}-days" class="input" bind:value={days}>
          {#each [7, 30, 90, 365] as count (count)}<option value={String(count)}>{t('cloud.agents.tokenDays', { count })}</option>{/each}
          <option value="">{t('cloud.agents.tokenForever')}</option>
        </select>
      </div>
      <div class="btns">
        <button class="btn primary" type="submit" disabled={busy || !name.trim() || !scopes.length || accounts?.length === 0}>{#if busy}<span class="spin"><Spinner size={15} /></span>{/if}{t('cloud.agents.tokenMake')}</button>
        <button class="btn" type="button" onclick={() => (making = false)}>{t('common.cancel')}</button>
      </div>
    </form>
  {:else}
    <button class="btn" onclick={() => (making = true)}><Plus size={15} />{t('cloud.agents.tokenMake')}</button>
  {/if}
</div>

<style>
  code,
  pre {
    font-family: var(--font-mono);
    font-size: var(--text-sm);
  }
  .guides {
    border-top: 1px solid var(--border);
    padding: 6px 16px;
  }
  details + details {
    border-top: 1px solid var(--border);
  }
  summary {
    padding: 9px 0;
    cursor: pointer;
    font-weight: 500;
  }
  details p {
    margin: 0 0 10px;
    color: var(--text-2);
    line-height: 1.55;
  }
  .code {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    margin-bottom: 12px;
  }
  pre {
    flex: 1;
    min-width: 0;
    margin: 0;
    padding: 8px 10px;
    border-radius: var(--r);
    background: var(--bg-sunken);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .may {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin: 3px 0;
  }
  .may i {
    padding: 1px 7px;
    border-radius: var(--r-sm);
    background: var(--bg-active);
    color: var(--text-2);
    font-style: normal;
  }
  .may .send {
    background: var(--amber-soft);
    color: var(--amber-text, var(--text));
  }
  .log {
    flex-basis: 100%;
    max-height: 240px;
    overflow: auto;
    margin: 4px 0 0;
    padding: 8px 12px;
    border-radius: var(--r);
    background: var(--bg-sunken);
    list-style: none;
    font-size: var(--text-sm);
  }
  .log li {
    display: flex;
    gap: 12px;
    padding: 3px 0;
  }
  .log time {
    flex: none;
    color: var(--text-3);
  }
  .log .failed span {
    color: var(--red);
  }
  .token {
    user-select: all;
    overflow-wrap: anywhere;
  }
  .make {
    display: grid;
    gap: 16px;
    padding: 16px;
    border-radius: var(--r-lg);
    box-shadow: inset 0 0 0 1px var(--border-strong);
  }
  .spin {
    display: grid;
    animation: spin 0.9s linear infinite;
  }
</style>
