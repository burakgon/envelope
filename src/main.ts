import '@fontsource-variable/inter/opsz.css';
import { mount } from 'svelte';
import { apiPromise } from './lib/api';
import { setLanguage, storedLanguage } from './lib/i18n';
import { begins, native } from './lib/native';
import { limitNativeMenu } from './lib/utils/contextmenu';
import { dressTab } from './lib/utils/tab';

limitNativeMenu(window);
if (__TARGET__ === 'demo' && !native) dressTab();

// Load the catalog remembered from the last run before the first paint; the
// saved setting is applied again once the settings store has loaded. In an app
// somebody may have to sign in first, and a phone says what shape it has.
const shaped = begins();
const begun = __TARGET__ === 'desktop' || __TARGET__ === 'phone' ? shaped.then(() => import('./desktop/start')).then((m) => m.begin()) : null;
Promise.all([import('./look/Look.svelte'), apiPromise, setLanguage(storedLanguage()), shaped, begun]).then(([{ default: Look }]) => {
  mount(Look, { target: document.getElementById('app')! });
});
