<script lang="ts">
  // The window. The stores of the app begin here, then the look draws itself on top of them.
  import { onMount, tick, untrack } from 'svelte';
  import { api } from '../lib/api';
  import type { Asked, Pending, Shared } from '../lib/api';
  import { rawMessages, t } from '../lib/i18n';
  import { ai } from '../lib/stores/ai.svelte';
  import { autoReplies } from '../lib/stores/autoReplies.svelte';
  import { cal } from '../lib/stores/calendar.svelte';
  import { compose } from '../lib/stores/compose.svelte';
  import { mail } from '../lib/stores/mail.svelte';
  import { answer, keepPlace, keptPlace } from '../lib/stores/release';
  import { tasks } from '../lib/stores/tasks.svelte';
  import { errorMessage, toasts } from '../lib/stores/toasts.svelte';
  import { ui } from '../lib/stores/ui.svelte';
  import { updates } from '../lib/stores/updates.svelte';
  import { vips } from '../lib/stores/vips.svelte';
  import { windows } from '../lib/stores/windows.svelte';
  import { launched, onLaunch } from '../lib/utils/launch';
  import { startPwa } from '../lib/utils/pwa.svelte';
  import { zoomKey } from '../lib/utils/zoom';

  /** `onbooted`: it shows from now on. */
  let { onbooted }: { onbooted?: () => void } = $props();
  let host: HTMLElement;
  let look = $state.raw<typeof import('./main') | null>(null);

  // What is a place of its own is asked for by a name from many places.
  $effect(() => {
    const { asked } = ui;
    if (!look || !asked) return;
    const { settings, adds, goes, news_ } = look;
    untrack(() => {
      ui.asked = null;
      const { what, tab } = asked;
      if (what === 'settings') settings(tab);
      else if (what === 'news') news_();
      else if (what === 'addAccount') adds({});
      else goes(what);
    });
  });
  // The address of a calendar was pressed on somewhere, here or in another program.
  $effect(() => {
    const url = cal.subscribing;
    if (!look || url === null) return;
    untrack(() => {
      cal.subscribing = null;
      look!.subscribe(url);
    });
  });
  // Who answers by itself is seen as soon as it is known.
  $effect(() => {
    void Object.keys(autoReplies.on).length;
    untrack(() => void look?.absent());
  });
  $effect(() => {
    document.documentElement.dataset.theme = ui.isDark ? 'dark' : 'light';
  });
  $effect(() => {
    api.window.setTheme(ui.settings.theme).catch(() => {});
  });
  $effect(() => {
    api.window.setZoom(ui.phone ? 1 : ui.settings.zoom).catch(() => {});
  });
  // The frame of the window is ours or the system's, and it has none when the window is as large as the screen.
  $effect(() => {
    void [ui.maximized, ui.settings.nativeTitlebar];
    untrack(() => look?.size());
  });
  // Notifications and the tray menu are drawn by the desktop shell, with these texts.
  $effect(() => {
    if (ui.window === 'main') api.setNativeStrings(rawMessages('native.')).catch(() => {});
  });

  function take(pending: Pending[]) {
    for (const { event, payload } of pending) {
      if (event === 'mailto') compose.fromMailto(payload as string);
      else if (event === 'webcal') cal.subscribing = payload as string;
      else if (event === 'open-file') void look?.given(payload as string);
      else if (event === 'share') void compose.fromShare(payload as Shared);
      else if (event === 'open-thread') look?.openThread(payload as number | null);
      else if (event === 'open-event') look?.openEvent(payload as { id: number; start: number });
      else if (event === 'open-task') look?.openTask(payload as number);
      else if (event === 'asked') asked(payload as Asked);
    }
  }
  /** Whoever asks for something wants to see that, and not the last place that may still be on its way. */
  const meant = <A,>(does: (asked: A) => void) => (asked: A) => (look?.meant(), does(asked));
  /** The menu at the top of a Mac's screen: what is about a window comes to the one in front, the rest to the main one. */
  function asked({ what, by }: Asked) {
    if (what === 'zoom') ui.zoom(by ?? 0);
    else if (what === 'print') look?.prints();
    else if (what === 'settings' || what === 'keys') look?.settings(what === 'keys' ? what : undefined);
    else if (what === 'news' || what === 'updates') {
      look?.settings('app');
      if (what === 'updates') void updates.check();
    } else look?.goes(what);
  }

  /**
   * A window of its own: a conversation (`?window=thread&id=…`), or a letter being written (`?window=compose`, with the
   * draft's id). Links, files and notifications stay with the main window.
   */
  function alone() {
    let end = () => {};
    const off = [
      api.windows.onSetting((key, value) => ui.changedElsewhere(key, value)),
      // However it is shut (its button, Alt+F4, the window manager), what is written in it is saved first.
      api.window.onCloseRequested(async () => {
        await compose.closeAll();
        while (windows.pending) await new Promise((r) => setTimeout(r, 50));
      }),
      api.cloud ? compose.watch() : () => {},
      api.onAsked(asked),
      api.window.onResized(async () => (ui.maximized = await api.window.isMaximized())),
    ];
    (async () => {
      ui.maximized = await api.window.isMaximized().catch(() => false);
      await ui.load();
      await Promise.all([mail.init(), vips.load()]);
      void ai.load();
      look = await import('./main');
      host.append(look.element);
      end = await look.beginAlone(ui.windowId);
      onbooted?.();
      tasks.init();
      await tick();
      void api.ready();
    })().catch((e) => {
      onbooted?.();
      toasts.error(String(e?.message ?? e));
      void api.ready();
    });
    return () => {
      end();
      for (const f of off) f();
    };
  }

  onMount(() => {
    if (ui.window !== 'main') return alone();
    let end = () => {};
    let offPlace = () => {};
    const off = [
      api.windows.onHandOver((toast) => windows.show(toast)),
      api.windows.onSetting((key, value) => ui.changedElsewhere(key, value)),
      api.main.onRelease(answer),
      __SHELL__ ? () => {} : onLaunch(take),
      __TARGET__ === 'web' ? startPwa() : () => {},
      api.cloud ? compose.watch() : () => {},
      api.onMailto(meant((url) => compose.fromMailto(url))),
      api.onOpenFile(meant((path) => void look?.given(path))),
      api.onShare(meant((shared) => void compose.fromShare(shared))),
      api.onWebcal(meant((url) => (cal.subscribing = url))),
      api.onOpenThread(meant((id) => look?.openThread(id))),
      api.onOpenTask(meant((id) => look?.openTask(id))),
      api.onOpenEvent(meant((event) => look?.openEvent(event))),
      api.onAsked(meant(asked)),
      api.window.onResized(async () => (ui.maximized = await api.window.isMaximized())),
    ];
    (async () => {
      // Where the window was that this one is in the place of.
      const was = (await api.main.restored().catch(() => null)) ?? keptPlace();
      ui.maximized = await api.window.isMaximized().catch(() => false);
      await ui.load();
      await Promise.all([mail.init(), vips.load()]);
      void mail.loadOutbox();
      updates.start();
      void ai.load();
      look = await import('./main');
      host.append(look.element);
      end = look.begin(!!was);
      onbooted?.();
      tasks.init();
      setTimeout(() => autoReplies.refresh(mail.accounts), 4000);
      const back = api.cloud?.returned() ?? null;
      if (back?.again) {
        if (back.error) toasts.error(errorMessage(back.error));
        else if (back.account) toasts.show(t('settings.accounts.signedInAgain'), { kind: 'success' });
      } else if (back?.account) look.came(back.account);
      else if (back || !mail.accounts.length) look.adds({ returned: back });
      await tick();
      const asked = [...(await api.ready()), ...launched()];
      // Whoever asks for something wants to see that.
      if (asked.length) take(asked);
      else if (!ui.asked) await look.returns(was as Parameters<typeof look.returns>[0]);
      offPlace = keepPlace();
    })().catch((e) => {
      onbooted?.();
      toasts.error(String(e?.message ?? e));
      api.ready().then(take, () => {});
    });
    return () => {
      offPlace();
      end();
      for (const f of off) f();
    };
  });

  function onKey(e: KeyboardEvent) {
    const zoom = zoomKey(e);
    if (zoom !== null && api.windowed) {
      e.preventDefault();
      ui.zoom(zoom);
    }
  }
</script>

<!-- Before anything else hears it: also while one writes. -->
<svelte:window onkeydowncapture={onKey} />

<div bind:this={host}></div>
