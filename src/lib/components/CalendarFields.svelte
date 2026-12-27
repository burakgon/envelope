<script lang="ts">
  // User name and password of calendars and contacts that have others than the mail, and where to
  // find them at a provider we know.
  import { api } from '../api';
  import { t, type MessageKey } from '../i18n';
  import { KeyRound } from '../icons';

  let {
    server,
    username = $bindable(),
    password = $bindable(),
    field = $bindable(),
  }: {
    /** The address of the calendars. */
    server: string;
    username: string;
    password: string;
    field?: HTMLInputElement;
  } = $props();
  const uid = $props.id();

  const PLACES: { server: string; hint: MessageKey; page: string; user: string }[] = [
    { server: 'https://sync.infomaniak.com', hint: 'calendarSignIn.infomaniak', page: 'https://config.infomaniak.com/', user: 'AB12345' },
  ];
  const place = $derived(PLACES.find((p) => server.startsWith(p.server)));
</script>

{#if place}
  <div class="note">
    <KeyRound size={15} />
    <span>{t(place.hint, { example: place.user })} <button type="button" class="link" onclick={() => api.openUrl(place.page)}>{t('common.open')}</button></span>
  </div>
{/if}
<div>
  <label class="label" for="{uid}-user">{t('onboarding.userNameLabel')}</label>
  <input id="{uid}-user" class="input" bind:this={field} bind:value={username} placeholder={place?.user} autocomplete="off" autocapitalize="off" spellcheck="false" />
</div>
<div>
  <label class="label" for="{uid}-pass">{t('onboarding.passwordLabel')}</label>
  <input id="{uid}-pass" class="input" type="password" bind:value={password} autocomplete="off" />
</div>

<style>
  .note {
    display: flex;
    gap: 10px;
    align-items: flex-start;
    color: var(--text-2);
    line-height: 1.5;
  }
  .note :global(svg) {
    flex-shrink: 0;
    margin-top: 3px;
    color: var(--text-3);
  }
  .link {
    color: var(--accent-text);
    font-weight: 600;
    text-decoration: underline;
    text-underline-offset: 2px;
  }
</style>
