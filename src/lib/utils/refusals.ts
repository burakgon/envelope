import { t } from '../i18n';

/** A refusal of Envelope's server, or of a calendar's, whose kind means one thing only, in the interface language. */
export function kindInWords(kind: unknown): string | null {
  if (kind === 'noRoom') return t('cloud.noRoom');
  if (kind === 'tooMany') return t('cloud.tooMany');
  if (kind === 'calendarAuth') return t('calendarSignIn.wrong');
  return null;
}
