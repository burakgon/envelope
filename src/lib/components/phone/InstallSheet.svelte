<script lang="ts">
  // How Envelope gets onto the Home Screen of an iPhone, where no app may do that itself.
  import { install } from '../../utils/install.svelte';
  import { ShareUp, SquarePlus } from '../../icons';
  import { t } from '../../i18n';
  import Popover from '../Popover.svelte';
</script>

<Popover x={0} y={0} label={t('phone.install')} onclose={() => (install.explaining = false)}>
  <div class="how">
    <h2>{t('phone.install')}</h2>
    <p>{t('phone.installWhy')}</p>
    <ol>
      <li><ShareUp size={22} /><span>{t('phone.installShare')}</span></li>
      <li><SquarePlus size={22} /><span>{t('phone.installAdd')}</span></li>
    </ol>
  </div>
</Popover>

<style>
  .how {
    padding: 4px 14px 22px;
  }
  h2 {
    margin: 0 0 6px;
    font-size: var(--text-lg);
    font-weight: 700;
  }
  p {
    margin: 0 0 14px;
    color: var(--text-2);
    line-height: 1.5;
  }
  ol {
    display: grid;
    gap: 4px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    gap: 14px;
    min-height: 48px;
    font-size: var(--text-md);
  }
  li :global(svg) {
    flex-shrink: 0;
    color: var(--accent-text);
  }
</style>
