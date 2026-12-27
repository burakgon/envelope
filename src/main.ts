import '@fontsource-variable/inter';
import './app.css';
import { mount } from 'svelte';
import { apiPromise } from './lib/api';
import { setLanguage, storedLanguage } from './lib/i18n';
import App from './App.svelte';
import { limitNativeMenu } from './lib/utils/contextmenu';

limitNativeMenu(window);

// Load the catalog remembered from the last run before the first paint; the
// saved setting is applied again once the settings store has loaded. On the
// desktop somebody may have to sign in first.
const begun = __TARGET__ === 'desktop' ? import('./desktop/start').then((m) => m.begin()) : import('./phone.css');
Promise.all([apiPromise, setLanguage(storedLanguage()), begun]).then(() => {
  mount(App, { target: document.getElementById('app')! });
});
