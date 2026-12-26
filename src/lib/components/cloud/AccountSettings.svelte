<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { api } from '../../api';
  import type { CloudIdentity, CloudSession, OAuthProvider, Passkey, SignInMethods } from '../../api';
  import { dialogs } from '../../stores/dialogs.svelte';
  import { errorMessage, toasts } from '../../stores/toasts.svelte';
  import { deviceName } from '../../cloud/devices';
  import { t } from '../../i18n';
  import { dateFormat, relative } from '../../utils/format';
  import { ExternalLink, KeyRound, Lock, Plus, Spinner } from '../../icons';
  import ProviderMark from './ProviderMark.svelte';
  import RecoveryCode from './RecoveryCode.svelte';
  import './section.css';

  const cloud = api.cloud!;
  const uid = $props.id();

  let session = $state<CloudSession | null>(null);
  let methods = $state<SignInMethods | null>(null);
  let passkeys = $state<Passkey[]>([]);
  let signIns = $state<CloudIdentity[]>([]);
  let name = $state('');
  let code = $state<string | null>(null);
  let busy = $state<string | null>(null);
  let error = $state<string | null>(null);
  let removing = $state(false);
  let typed = $state('');

  /** What the server asks for, in every language: typed, not clicked. */
  const WORD = 'delete';

  /** It opens below its button, on a phone below the screen. */
  function opened(form: HTMLFormElement) {
    form.querySelector('input')!.focus({ preventScroll: true });
    form.scrollIntoView({ block: 'center' });
  }
  const nameOf = (p: OAuthProvider) => (p === 'google' ? 'Google' : 'Microsoft');
  const day = (ms: number) => dateFormat({ dateStyle: 'medium' }).format(ms);

  async function load() {
    error = null;
    const before = session?.user.name ?? '';
    try {
      [session, methods, passkeys, signIns] = await Promise.all([cloud.session(), cloud.methods(), cloud.passkeys(), cloud.signIns()]);
      // Not over what was typed meanwhile.
      if (name === before) name = session?.user.name ?? '';
    } catch (e) {
      error = errorMessage(e);
    }
  }
  onMount(load);

  /** One change at a time; giving up a provider's page or the browser's question is no error. */
  async function run(what: string, work: () => Promise<void>) {
    if (busy) return;
    busy = what;
    try {
      await work();
    } catch (e) {
      if ((e as { kind?: string })?.kind !== 'cancelled') toasts.error(errorMessage(e));
    } finally {
      busy = null;
    }
  }

  const saveName = () =>
    run('name', async () => {
      await cloud.rename(name.trim());
      session!.user.name = name.trim();
      toasts.show(t('common.saved'), { kind: 'success' });
    });

  const addPasskey = () =>
    run('passkey', async () => {
      passkeys = [...passkeys, await cloud.addPasskey('')];
      toasts.show(t('cloud.account.passkeyAdded'), { kind: 'success' });
    });

  async function renamePasskey(k: Passkey) {
    const next = (await dialogs.prompt({ title: t('cloud.account.renamePasskey'), value: deviceName(k.name), confirmLabel: t('common.save') }))?.trim();
    if (!next || next === deviceName(k.name)) return;
    await run('passkey', async () => {
      await cloud.renamePasskey(k.id, next);
      passkeys = passkeys.map((x) => (x.id === k.id ? { ...x, name: next } : x));
    });
  }

  async function removePasskey(k: Passkey) {
    const sure = await dialogs.confirm({ title: t('cloud.account.removePasskeyTitle', { name: deviceName(k.name) }), message: t('cloud.account.removePasskeyText'), confirmLabel: t('common.remove'), danger: true });
    if (!sure) return;
    await run('passkey', async () => {
      await cloud.removePasskey(k.id);
      passkeys = passkeys.filter((x) => x.id !== k.id);
    });
  }

  /** Ends the waiting for a provider's page. */
  let waiting: AbortController | null = null;
  onDestroy(() => waiting?.abort());
  const addSignIn = (p: OAuthProvider) =>
    run(p, async () => {
      waiting = new AbortController();
      await cloud.addSignIn(p, waiting.signal);
      signIns = await cloud.signIns();
    });

  async function removeSignIn(s: CloudIdentity) {
    const sure = await dialogs.confirm({ title: t('cloud.account.removeSignInTitle', { provider: nameOf(s.provider) }), message: t('cloud.account.removeSignInText'), confirmLabel: t('common.remove'), danger: true });
    if (!sure) return;
    await run(s.id, async () => {
      await cloud.removeSignIn(s.id);
      signIns = signIns.filter((x) => x.id !== s.id);
    });
  }

  async function newCode() {
    if (session?.recoverable) {
      const sure = await dialogs.confirm({ title: t('cloud.recovery.newTitle'), message: t('cloud.recovery.newText'), confirmLabel: t('cloud.recovery.make') });
      if (!sure) return;
    }
    await run('code', async () => {
      code = await cloud.newRecoveryCode();
      if (session) Object.assign(session, { recoverable: true, recoveryCodeAt: Date.now() });
    });
  }

  /** Changed in the browser: it shows here once the person is back. */
  const back = () => cloud.inBrowser && !busy && load();

  const signOut = () => run('out', () => cloud.signOut());
  const remove = () => run('remove', () => cloud.removeAccount(typed.trim().toLowerCase()));
</script>

<svelte:window onfocus={back} />

<div class="cloud-section">
  <h2>{t('cloud.account.title')}</h2>
  <p class="desc">{t('cloud.account.desc')}</p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}

  <div class="group">
    <form class="row" onsubmit={(e) => { e.preventDefault(); saveName(); }}>
      <label class="txt" for="{uid}-name"><b>{t('cloud.account.name')}</b>{#if session?.user.email}<span>{session.user.email}</span>{/if}</label>
      <input id="{uid}-name" class="input name" bind:value={name} maxlength="100" autocomplete="name" />
      <button class="btn" type="submit" disabled={!!busy || !name.trim() || name.trim() === session?.user.name}>{t('common.save')}</button>
    </form>
  </div>

  <h3>{t('cloud.account.signIn')}</h3>
  <div class="group">
    {#each passkeys as k (k.id)}
      <div class="row">
        <KeyRound size={17} />
        <div class="txt">
          <b>{deviceName(k.name)}</b>
          <span>{k.lastUsedAt ? t('cloud.account.passkeyUsed', { date: day(k.createdAt), used: relative(k.lastUsedAt) }) : t('cloud.account.passkeyMade', { date: day(k.createdAt) })}</span>
        </div>
        <div class="btns">
          <button class="btn sm" onclick={() => renamePasskey(k)}>{t('cloud.account.rename')}</button>
          {#if !cloud.inBrowser}<button class="btn sm" onclick={() => removePasskey(k)}>{t('common.remove')}</button>{/if}
        </div>
      </div>
    {/each}
    {#each signIns as s (s.id)}
      <div class="row">
        <ProviderMark provider={s.provider} size={17} />
        <div class="txt"><b>{nameOf(s.provider)}</b><span>{s.email ?? ''}</span></div>
        {#if !cloud.inBrowser}<button class="btn sm" onclick={() => removeSignIn(s)}>{t('common.remove')}</button>{/if}
      </div>
    {/each}
    {#if cloud.inBrowser}
      <div class="row">
        <div class="txt"><b>{t('desktop.account.more')}</b><span>{t('desktop.account.moreText')}</span></div>
        <button class="btn" onclick={() => run('browser', () => cloud.inBrowser!('account'))} disabled={!!busy}>{t('desktop.account.open')} <ExternalLink size={14} /></button>
      </div>
    {:else}
      <div class="row">
        <div class="btns">
          {#if cloud.canAddPasskey() && methods?.passkey}
            <button class="btn" onclick={addPasskey} disabled={!!busy}>{#if busy === 'passkey'}<span class="spin"><Spinner size={15} /></span>{:else}<Plus size={15} />{/if}{t('cloud.account.addPasskey')}</button>
          {/if}
          {#each (['google', 'microsoft'] as OAuthProvider[]).filter((p) => methods?.[p] && !signIns.some((s) => s.provider === p)) as p (p)}
            <button class="btn" onclick={() => addSignIn(p)} disabled={!!busy}>
              {#if busy === p}<span class="spin"><Spinner size={15} /></span>{t('cloud.connect.waiting', { provider: nameOf(p) })}{:else}<Plus size={15} />{t('cloud.account.addSignIn', { provider: nameOf(p) })}{/if}
            </button>
          {/each}
          {#if busy === 'google' || busy === 'microsoft'}<button class="btn" onclick={() => waiting?.abort()}>{t('common.cancel')}</button>{/if}
        </div>
      </div>
    {/if}
  </div>

  {#if !cloud.inBrowser}
    <h3>{t('cloud.recovery.code')}</h3>
    <div class="group">
      <div class="row">
        <Lock size={17} />
        <div class="txt"><b>{t('cloud.recovery.settings')}</b><span>{session?.recoverable === false ? t('cloud.recovery.none') : t('cloud.recovery.settingsText')}{#if session?.recoveryCodeAt}{' '}{t('cloud.recovery.madeAt', { date: day(session.recoveryCodeAt) })}{/if}</span></div>
        <button class="btn" onclick={newCode} disabled={!!busy}>{t('cloud.recovery.make')}</button>
      </div>
      {#if code}
        <div class="row code"><RecoveryCode {code} /><p class="desc">{t('cloud.recovery.once')}</p></div>
      {/if}
    </div>
  {/if}

  <h3>{t('cloud.account.thisDevice')}</h3>
  <div class="group">
    <div class="row">
      <div class="txt"><b>{t('cloud.account.signOut')}</b><span>{t('cloud.account.signOutText')}</span></div>
      <button class="btn" onclick={signOut} disabled={!!busy}>{#if busy === 'out'}<span class="spin"><Spinner size={15} /></span>{/if}{t('cloud.account.signOut')}</button>
    </div>
  </div>

  {#if !cloud.inBrowser}
    <h3>{t('cloud.account.delete')}</h3>
    <div class="group">
      <div class="row">
        <div class="txt"><b>{t('cloud.account.delete')}</b><span>{t('cloud.account.deleteText')}</span></div>
        {#if !removing}<button class="btn danger" onclick={() => (removing = true)}>{t('cloud.account.deleteOpen')}</button>{/if}
      </div>
      {#if removing}
        <form class="row" use:opened onsubmit={(e) => { e.preventDefault(); if (typed.trim().toLowerCase() === WORD) remove(); }}>
          <label class="txt" for="{uid}-word"><span>{t('cloud.account.deleteType', { word: WORD })}</span></label>
          <input id="{uid}-word" class="input name" bind:value={typed} autocomplete="off" autocapitalize="off" spellcheck="false" />
          <div class="btns">
            <button class="btn" type="button" onclick={() => { removing = false; typed = ''; }}>{t('common.cancel')}</button>
            <button class="btn danger" type="submit" disabled={!!busy || typed.trim().toLowerCase() !== WORD}>{#if busy === 'remove'}<span class="spin"><Spinner size={15} /></span>{/if}{t('cloud.account.deleteNow')}</button>
          </div>
        </form>
      {/if}
    </div>
  {/if}
</div>

<style>
  .name {
    width: 220px;
  }
  .code {
    display: grid;
  }
  .code .desc {
    margin: 0;
    font-size: var(--text-sm);
  }
  .spin {
    display: grid;
    animation: spin 0.9s linear infinite;
  }
</style>
