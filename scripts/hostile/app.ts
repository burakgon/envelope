// The whole app, on the mailbox of api.ts.
import { mount } from 'svelte';
import { apiPromise } from '../../src/lib/api';
import { setLanguage } from '../../src/lib/i18n';

(window as unknown as { opened: string[] }).opened = [];
const [{ default: Look }] = await Promise.all([import('../../src/look/Look.svelte'), apiPromise, setLanguage('en')]);
mount(Look, { target: document.getElementById('app')!, props: { onbooted: () => (document.documentElement.dataset.ready = '1') } });
