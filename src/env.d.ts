/// <reference types="svelte" />
/// <reference types="vite/client" />

/** What the interface is built for (vite.config.ts). */
declare const __TARGET__: 'desktop' | 'phone' | 'web' | 'demo';

/** It runs in Envelope's own app (src-tauri), on a computer or a phone. */
declare const __SHELL__: boolean;

/** Envelope's version, as package.json has it. */
declare const __VERSION__: string;
