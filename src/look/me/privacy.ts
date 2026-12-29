// What others learn about one, and what they don't.
import { api } from '../../lib/api';
import { ui } from '../../lib/stores/ui.svelte';
import { h } from '../kit/dom';
import { I } from '../kit/icons';
import { t } from '../world';
import { hint, one, press, row, title } from './kit';

export function privacy(go: (id: string) => void) {
  const some = ui.settings.trustedSenders.length;
  return [
    title(t('settings.tab.privacy')),
    one<'ask' | 'always'>(t('settings.privacy.remoteImages'), t('settings.privacy.remoteImagesDesc'), [['ask', t('settings.privacy.askFirst')], ['always', t('settings.privacy.alwaysLoad')]], ui.settings.loadRemoteImages === 'always' ? 'always' : 'ask', (v) => ui.set('loadRemoteImages', v)),
    some ? row(t('settings.privacy.trustedSenders'), t('settings.privacy.trustedSendersDesc', { count: some }), press(t('look.set.show'), () => go('senders'))) : null,
    row(t('settings.privacy.trackingPixels'), t('settings.privacy.trackingPixelsDesc'), h('span.is-so', null, h('i', { html: I.tick }), t('settings.privacy.alwaysOn'))),
    row(t('settings.tab.encryption'), t('look.set.locksText'), press(t('look.set.show'), () => go('encryption'))),
    api.cloud ? row(t('cloud.devices.title'), t('look.set.devicesText'), press(t('look.set.show'), () => go('cloud'))) : null,
    hint(t('settings.privacy.noTelemetry')),
  ];
}
