// A link in a letter: where it goes, and what one can do with it.
import { api } from '../../lib/api';
import { cal } from '../../lib/stores/calendar.svelte';
import { compose } from '../../lib/stores/compose.svelte';
import { errorMessage, toasts } from '../../lib/stores/toasts.svelte';
import { linkTarget } from '../../lib/utils/links';
import { menu } from '../kit/card';
import { drops, spot } from '../kit/drop';
import { I } from '../kit/icons';
import { t } from '../world';

/** A new letter, a calendar to subscribe to, or out of the app. */
export function follow(href: string) {
  if (/^mailto:/i.test(href)) compose.fromMailto(href);
  else if (/^webcals?:/i.test(href)) cal.subscribing = href;
  else if (/^(https?:|tel:)/i.test(href)) api.openUrl(href).catch((e) => toasts.error(errorMessage(e)));
}
/** Pressed on with the other button. */
export function link(href: string, x: number, y: number, opens: (href: string) => void = follow) {
  const to = linkTarget(href, '');
  if (!to) return;
  const dot = spot(x, y);
  const mail = to.kind === 'mail';
  drops(dot, () => void menu(dot, [
    { label: mail ? t('mailFrame.linkWriteTo', { address: to.href }) : to.kind === 'phone' ? t('mailFrame.linkCall', { number: to.href }) : t('mailFrame.openLink'), icon: mail ? I.pen : to.kind === 'phone' ? I.phone : I.link, does: () => opens(href) },
    { label: t(mail ? 'mailFrame.copyAddress' : 'mailFrame.copyLink'), icon: I.copy, does: () => void navigator.clipboard.writeText(mail || to.kind === 'phone' ? to.href : href).then(
      () => toasts.show(t(mail ? 'message.addressCopied' : 'mailFrame.linkCopied')),
      (e) => toasts.error(errorMessage(e)),
    ) },
  ], { w: 240, align: 'start', bare: true }));
}
