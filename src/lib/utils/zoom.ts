// Zooming the interface in and out (Ctrl +, Ctrl −, Ctrl 0), as web browsers do.
import { intlLocale } from '../i18n';

/** The levels offered in Settings, and the steps Ctrl + and Ctrl − go through. */
export const zoomLevels = [0.67, 0.75, 0.8, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2];

/** The level a step up (+1) or down (−1) from `current`; at either end, `current`. */
export function zoomStep(current: number, step: 1 | -1): number {
  const next = step > 0 ? zoomLevels.find((z) => z > current + 0.001) : zoomLevels.findLast((z) => z < current - 0.001);
  return next ?? current;
}

/** A level as the interface language writes a percentage ("125%", "%125", "125 %"). */
export function zoomPercent(level: number): string {
  return new Intl.NumberFormat(intlLocale(), { style: 'percent', maximumFractionDigits: 0 }).format(level);
}

/**
 * Which way a key press zooms: +1 for Ctrl + (or Ctrl =, as + needs Shift on many keyboards), −1 for
 * Ctrl −, 0 for Ctrl 0 (back to 100%); null for any other key.
 */
export function zoomKey(e: KeyboardEvent): 1 | -1 | 0 | null {
  if (!(e.ctrlKey || e.metaKey) || e.altKey) return null;
  if (e.key === '+' || e.key === '=' || e.code === 'NumpadAdd') return 1;
  if (e.key === '-' || e.key === '_' || e.code === 'NumpadSubtract') return -1;
  if (e.key === '0' || e.code === 'Numpad0') return 0;
  return null;
}
