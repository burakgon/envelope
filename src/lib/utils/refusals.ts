import { t } from '../i18n';

/** A refusal of Envelope's server whose kind means one thing only, in the interface language. */
export function kindInWords(kind: unknown): string | null {
  if (kind === 'noRoom') return t('cloud.noRoom');
  if (kind === 'tooMany') return t('cloud.tooMany');
  return null;
}
