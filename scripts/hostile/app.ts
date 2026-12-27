// The whole app, on the mailbox of api.ts.
import '../../src/app.css';
import { mount } from 'svelte';
import App from '../../src/App.svelte';
import { apiPromise } from '../../src/lib/api';

(window as unknown as { opened: string[] }).opened = [];
await apiPromise;
mount(App, { target: document.getElementById('app')! });
document.documentElement.dataset.ready = '1';
