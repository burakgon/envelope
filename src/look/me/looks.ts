// How everything looks: dark or light, how close the rows are, which language it speaks.
import { flushSync } from 'svelte';
import { api } from '../../lib/api';
import { languages, resolveLanguage, type LanguageSetting } from '../../lib/i18n';
import { ui, type Theme } from '../../lib/stores/ui.svelte';
import { mac } from '../../lib/utils/keys';
import { zoomLevels, zoomPercent } from '../../lib/utils/zoom';
import * as app from '../app';
import { calm } from '../kit/clock';
import { lid } from '../kit/flap';
import { Seg } from '../kit/seg';
import { set } from '../set';
import { t } from '../world';
import { bool, hint, one, row, stays, title } from './kit';

let turning = false;
/** The other one comes down over the window like the flap of an envelope, or goes up like one. */
export function theme(to: Theme) {
  const was = ui.isDark;
  const next = to === 'system' ? !matchMedia('(prefers-color-scheme: light)').matches : to === 'dark';
  const turn = () => {
    flushSync(() => ui.set('theme', to));
    app.film();
  };
  const doc = document as Document & { startViewTransition?: (f: () => void) => { ready: Promise<void>; finished: Promise<void> } };
  // Whoever presses again while it is still coming down gets it at once.
  if (was === next || calm() || turning || !doc.startViewTransition) return turn();
  turning = true;
  const steps = Array.from({ length: 25 }, (_, i) => lid(i / 24));
  document.documentElement.dataset.turns = next ? 'shut' : 'open';
  const all = doc.startViewTransition(turn);
  all.finished.catch(() => {}).then(() => (turning = false));
  all.ready.then(() => {
    const a = document.documentElement.animate({ clipPath: next ? steps : [...steps].reverse() }, { duration: 540, easing: 'cubic-bezier(.4,.05,.15,1)', fill: 'both', pseudoElement: next ? '::view-transition-new(root)' : '::view-transition-old(root)' });
    a.finished.then(() => delete document.documentElement.dataset.turns).catch(() => {});
  }).catch(() => delete document.documentElement.dataset.turns);
}
const THEMES: Theme[] = ['dark', 'light', 'system'];
/** Dark, light, or as everything else on this device. */
export const themes = () => new Seg([t('settings.appearance.themeDark'), t('settings.appearance.themeLight'), t('look.set.auto')], (i) => theme(THEMES[i]), THEMES.indexOf(ui.settings.theme));

/** Everything that has been written is written in it from now on, so it begins anew. */
async function speak(l: LanguageSetting) {
  await api.setSetting('language', l).catch(() => {});
  ui.set('language', l);
  stays('looks');
  location.reload();
}
export function looks() {
  const s = ui.settings;
  const mine = languages.find((l) => l.code === resolveLanguage('system').lang)?.name ?? 'English';
  return [
    title(t('settings.tab.appearance')),
    row(t('settings.appearance.theme'), '', themes().el),
    one(t('look.set.rows'), t('look.set.rowsText'), [[false, t('settings.appearance.densityComfortable')], [true, t('settings.appearance.densityCompact')]], set.dense, (v) => (set.dense = v)),
    bool(t('look.set.lining'), t('look.set.liningText'), set.lining, (v) => (set.lining = v)),
    one<LanguageSetting>(t('settings.language'), t('settings.languageDesc'), [['system', t('settings.languageSystem', { language: mine })], ...languages.map((l) => [l.code, l.name] as const)], s.language, (v) => void speak(v)),
    api.platform !== 'web' ? one(t('settings.appearance.zoom'), t('look.set.zoomText'), zoomLevels.map((z) => [z, zoomPercent(z)] as const), s.zoom, (z) => ui.set('zoom', z)) : null,
    api.platform === 'desktop' && !mac ? bool(t('settings.appearance.systemTitlebar'), t('settings.appearance.systemTitlebarDesc'), s.nativeTitlebar, (v) => ui.set('nativeTitlebar', v)) : null,
    hint(t(app.at.phone ? 'look.set.calmPhone' : 'look.set.calm')),
  ];
}
