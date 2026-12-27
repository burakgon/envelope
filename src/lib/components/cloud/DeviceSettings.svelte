<script lang="ts">
  import { onMount } from 'svelte';
  import { api } from '../../api';
  import type { CloudDevice } from '../../api';
  import { dialogs } from '../../stores/dialogs.svelte';
  import { errorMessage, toasts } from '../../stores/toasts.svelte';
  import { deviceName } from '../../cloud/devices';
  import { t } from '../../i18n';
  import { relative } from '../../utils/format';
  import { Globe, Laptop } from '../../icons';
  import './section.css';

  const cloud = api.cloud!;
  let devices = $state<CloudDevice[] | null>(null);
  let error = $state<string | null>(null);
  let busy = $state(false);
  const others = $derived(devices?.filter((d) => !d.current) ?? []);

  onMount(async () => {
    try {
      devices = await cloud.devices();
    } catch (e) {
      error = errorMessage(e);
    }
  });

  async function signOut(which: CloudDevice[]) {
    const sure = await dialogs.confirm({
      title: which.length === 1 ? t('cloud.devices.signOutTitle', { name: deviceName(which[0].name) }) : t('cloud.devices.signOutOthers'),
      message: t('cloud.devices.signOutText'),
      confirmLabel: t('cloud.account.signOut'),
      danger: true,
    });
    if (!sure) return;
    busy = true;
    try {
      for (const d of which) {
        await cloud.signOutDevice(d.id);
        devices = devices!.filter((x) => x.id !== d.id);
      }
    } catch (e) {
      toasts.error(errorMessage(e));
    } finally {
      busy = false;
    }
  }
</script>

<div class="cloud-section">
  <h2>{t('cloud.devices.title')}</h2>
  <p class="desc">{t('cloud.devices.desc')}</p>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#if devices}
    <div class="group">
      {#each devices as d (d.id)}
        <div class="row">
          {#if d.kind === 'app'}<Laptop size={17} />{:else}<Globe size={17} />{/if}
          <div class="txt">
            <b>{deviceName(d.name)}</b>
            {#if d.current}<span class="here">{t('cloud.devices.current')}</span>{:else}<span>{t('cloud.devices.lastSeen', { when: relative(d.lastSeenAt) })}</span>{/if}
          </div>
          {#if !d.current}<button class="btn sm" onclick={() => signOut([d])} disabled={busy}>{t('cloud.account.signOut')}</button>{/if}
        </div>
      {/each}
    </div>
    {#if others.length > 1}<button class="btn" onclick={() => signOut(others)} disabled={busy}>{t('cloud.devices.signOutOthers')}</button>{/if}
  {/if}
</div>
