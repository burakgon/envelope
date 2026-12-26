<script lang="ts">
  import { onMount } from 'svelte';
  import { api } from '../../api';
  import { errorMessage, toasts } from '../../stores/toasts.svelte';
  import { t } from '../../i18n';
  import Toggle from '../settings/Toggle.svelte';
  import './section.css';

  const { push } = api.cloud!;
  let now = $state<Awaited<ReturnType<typeof push.state>> | null>(null);
  let busy = $state(false);

  const look = () => push.state().then((s) => (now = s), () => (now = 'unsupported'));
  onMount(look);

  async function set(on: boolean) {
    busy = true;
    try {
      await (on ? push.enable() : push.disable());
    } catch (e) {
      // The browser's own words are English, and meant for whoever writes pages.
      toasts.error(e instanceof DOMException ? t('cloud.push.failed') : errorMessage(e));
    } finally {
      await look();
      busy = false;
    }
  }

  const text = $derived(
    now === 'denied'
      ? t('cloud.push.denied')
      : now === 'unsupported'
        ? t('cloud.push.unsupported')
        : now === 'shared'
          ? t('cloud.push.shared')
          : t('cloud.push.desc'),
  );
</script>

<div class="cloud-section">
  <div class="group">
    <div class="row">
      <div class="txt"><b>{t('cloud.push.title')}</b><span>{text}</span></div>
      <Toggle label={t('cloud.push.title')} checked={now === 'on'} disabled={busy || (now !== 'on' && now !== 'off')} onchange={set} />
    </div>
  </div>
</div>
