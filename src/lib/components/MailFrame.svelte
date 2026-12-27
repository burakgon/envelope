<script lang="ts" module>
  /** Heights messages were measured at, so that one opened again starts at its size. */
  const heights = new Map<string, number>();

  /**
   * A first guess at a message's height before its frame has laid it out, from its text: on
   * the low side, as growing once is less of a jump than shrinking. Quoted history is left
   * out, as it starts folded away.
   */
  function estimate(html: string | null, text: string | null, width: number): number {
    const perLine = Math.max(30, Math.floor(width / 7.6));
    let lines = 0;
    if (html) {
      const own = html.split(/<blockquote|class="(?:gmail_quote|env-quote|envelope-quote)"|id="divRplyFwdMsg"/i)[0];
      const breaks = (own.match(/<(?:p|div|br|li|tr|h[1-6])\b/gi) ?? []).length;
      const chars = own.replace(/<style[\s\S]*?<\/style>/gi, '').replace(/<[^>]+>/g, ' ').replace(/\s+/g, ' ').length;
      lines = Math.ceil(chars / perLine) + Math.ceil(breaks * 0.6);
    } else if (text) {
      for (const line of text.split('\n')) {
        if (/^\s*>/.test(line)) continue;
        lines += Math.max(1, Math.ceil(line.length / perLine));
      }
    }
    return Math.round(Math.min(900, Math.max(40, lines * 22.4 * 0.85 + 8)));
  }
</script>

<script lang="ts">
  import { onDestroy, onMount, untrack } from 'svelte';
  import { api } from '../api';
  import type { MessageView } from '../api';
  import { compose } from '../stores/compose.svelte';
  import { cal } from '../stores/calendar.svelte';
  import { ui } from '../stores/ui.svelte';
  import { linkStatus } from '../stores/linkStatus.svelte';
  import { prepareHtml, textToHtml } from '../utils/html';
  import { mailSandbox, releaseDocument } from '../utils/frames';
  import { linkTarget } from '../utils/links';
  import { nativeMenu } from '../utils/contextmenu';
  import { errorMessage, toasts } from '../stores/toasts.svelte';
  import { t } from '../i18n';
  import Popover from './Popover.svelte';
  import { Copy, ExternalLink } from '../icons';

  let {
    message,
    allowRemote,
    foldQuotes = true,
    onstats,
    onimage,
    onactivate,
  }: {
    message: Pick<MessageView, 'id' | 'subject' | 'snippet' | 'body'>;
    allowRemote: boolean;
    /** Quoted history starts folded away behind a button. */
    foldQuotes?: boolean;
    onstats?: (s: { blocked: number; trackers: number; designed: boolean }) => void;
    /** A picture in the message was clicked: all pictures, and the clicked one's index. */
    onimage?: (images: { src: string; filename: string }[], index: number) => void;
    /** The message was clicked outside its links and pictures (a draft opens to be edited). */
    onactivate?: () => void;
  } = $props();

  let frame: HTMLIFrameElement | undefined = $state();
  /** The message's document once it has loaded, to let go of when it is gone. */
  let loaded: Document | null = null;
  let observer: ResizeObserver | null = null;
  /** Watches the frame's own width (the window, the panes beside it, the zoom). */
  let frameObserver: ResizeObserver | null = null;
  let frameWidth = 0;
  /** How far the message is shrunk to fit the frame's width (1: it fits as it is). */
  let scale = 1;
  /** This frame, as the owner of the link pill it puts up. */
  const me = {};

  const prepared = $derived.by(() => {
    const body = message.body;
    const raw = body?.html?.trim() ? body.html : textToHtml(body?.text ?? message.snippet ?? '');
    return prepareHtml(raw, {
      allowRemote,
      inlineUrl: (cid) => api.inlineUrl(message.id, cid),
      dark: ui.isDark,
      darkenDesigned: ui.settings.darkEmails && ui.isDark,
      collapseQuotes: foldQuotes,
    });
  });
  const key = $derived(`${message.id}:${prepared.key}`);
  let height = $state(untrack(() => heights.get(key) ?? estimate(message.body?.html ?? null, message.body?.text ?? message.snippet, 640)));
  let measured = false;

  $effect(() => {
    onstats?.({ blocked: prepared.blockedRemote, trackers: prepared.trackers, designed: prepared.designed });
  });

  /**
   * Mail laid out for a fixed width (newsletters are often 600 to 700 pixels wide) is shrunk to
   * fit a narrower frame, as mail apps on phones do, instead of being cut off at the right: down
   * to half its size, past which what is left scrolls sideways. A phone shrinks it further, and
   * two taps show it larger (`near`), to be moved about inside its frame.
   */
  let near = false;

  function fit(doc: Document) {
    const root = doc.documentElement;
    const body = doc.body;
    for (const name of ['transform', 'transform-origin', 'width', 'box-sizing']) body.style.removeProperty(name);
    root.style.removeProperty('overflow');
    root.classList.remove('env-fit');
    // The frame's width, not its document's: that is less by a scrollbar while the frame is still short.
    const room = frame?.clientWidth || root.clientWidth;
    // What is written from right to left sticks out on the left, where nothing counts it.
    const text = body.querySelector<HTMLElement>(':scope > .env-page');
    const reach = () => {
      text?.style.setProperty('direction', 'ltr');
      const wide = root.scrollWidth;
      text?.style.removeProperty('direction');
      return wide;
    };
    let wide = reach();
    // Too wide for the page it is on, which can have a width of its own: that doesn't count then.
    if (room > 0 && wide > room + 1 && doc.defaultView?.getComputedStyle(body).maxWidth !== 'none') {
      root.classList.add('env-fit');
      wide = reach();
    }
    scale = room > 0 && wide > room + 1 ? Math.max(near ? Math.min(1, (2 * room) / wide) : ui.phone ? 0.38 : 0.5, room / wide) : 1;
    if (scale === 1) return;
    const style = doc.defaultView?.getComputedStyle(body);
    const margins = (parseFloat(style?.marginLeft ?? '') || 0) + (parseFloat(style?.marginRight ?? '') || 0);
    body.style.setProperty('box-sizing', 'border-box');
    body.style.setProperty('width', `${wide - margins}px`);
    body.style.setProperty('transform-origin', '0 0');
    body.style.setProperty('transform', `scale(${scale})`);
    // The layout keeps its full height below the shrunk message: the frame is as tall as what shows.
    root.style.setProperty('overflow', wide * scale > room + 1 ? 'auto hidden' : 'hidden');
  }

  /** How often in a row the message got taller with nothing new in it. */
  let grown = 0;
  /** The height before this one, when it changed, and how often in a row it has gone back to it. */
  let before = 0;
  let changed = 0;
  let turns = 0;

  /** `why`: something is new in the message, or only its size or the frame's width changed. */
  function measure(why: 'new' | 'size' | 'width' = 'new') {
    const doc = frame?.contentDocument;
    if (!doc?.documentElement || !doc.body) return;
    fit(doc);
    // The content's own height, which can be less than the frame's (a quote folded away
    // again): the document's scroll height never is. Shrunk, the message is as tall as it shows.
    const h =
      scale === 1
        ? Math.ceil(Math.max(doc.documentElement.getBoundingClientRect().height, doc.body.scrollHeight))
        : Math.ceil(doc.body.getBoundingClientRect().bottom + (parseFloat(doc.defaultView?.getComputedStyle(doc.body).marginBottom ?? '') || 0));
    if (h <= 0) return;
    // As tall as its frame and a little more (100vh and a margin), it would grow for ever.
    grown = why === 'size' && h > height ? grown + 1 : 0;
    if (grown > 30) return;
    measured = true;
    if (Math.abs(h - height) > 1) {
      // As tall as the pane, a message can bring the pane's scrollbar, be narrower for it and so
      // shorter, and the scrollbar goes: on and on. Of the two heights it stays at the taller.
      const now = performance.now();
      turns = why !== 'new' && Math.abs(h - before) <= 1 && now - changed < 1000 ? turns + 1 : 0;
      if (turns > 3 && h < height) return;
      before = height;
      changed = now;
      height = h;
    }
    heights.set(key, h);
  }

  onMount(() => {
    // The real width makes a better guess, before the frame is drawn.
    if (!heights.has(key) && frame?.clientWidth) height = estimate(message.body?.html ?? null, message.body?.text ?? message.snippet, frame.clientWidth);
    // A wider or narrower frame fits the message again.
    frameWidth = frame?.clientWidth ?? 0;
    frameObserver = new ResizeObserver(() => {
      const width = frame?.clientWidth ?? 0;
      if (width === frameWidth) return;
      frameWidth = width;
      if (measured) measure('width');
    });
    if (frame) frameObserver.observe(frame);
  });

  function onLoad() {
    const doc = frame?.contentDocument;
    // Only into the empty page of ours, whose policy holds before the message is there.
    if (doc?.URL !== 'about:srcdoc') return;
    // A new document in the same frame (other remote content or colors): the one before is gone.
    if (loaded !== doc) releaseDocument(loaded);
    loaded = doc;
    prepared.fill(doc);
    measure();
    observer?.disconnect();
    observer = new ResizeObserver(() => measure('size'));
    if (doc.body) observer.observe(doc.body);
    const zoomable = (img: HTMLImageElement) => {
      if (onimage && img.naturalWidth >= 120 && img.naturalHeight >= 80 && !img.closest('a')) img.style.cursor = 'zoom-in';
    };
    doc.querySelectorAll('img').forEach((img) => {
      if (img.complete) zoomable(img);
      img.addEventListener('load', () => (measure(), zoomable(img)), { once: true });
    });
    if (onactivate) doc.documentElement.style.cursor = 'pointer';
    if (ui.phone) {
      // Two fingers enlarge the page as anywhere; two taps are ours, and come without the wait for them.
      doc.documentElement.style.touchAction = 'manipulation';
      doc.addEventListener('dblclick', (e) => {
        if (!near && scale > 0.9) return;
        // What was under the finger stays in reach of it.
        const part = (doc.documentElement.scrollLeft + e.clientX) / Math.max(1, doc.documentElement.scrollWidth);
        near = !near;
        doc.getSelection()?.removeAllRanges();
        measure();
        doc.documentElement.scrollLeft = part * doc.documentElement.scrollWidth - e.clientX;
      });
    }

    doc.addEventListener('click', (e) => {
      const target = e.target as Element | null;
      const toggle = target?.closest('.env-quote-toggle');
      if (toggle) {
        e.preventDefault();
        const quote = toggle.nextElementSibling as HTMLElement | null;
        if (quote) quote.hidden = !quote.hidden;
        requestAnimationFrame(() => measure());
        return;
      }
      const a = target?.closest('a, area');
      if (!a) {
        // Pictures (not icons, not links) open in the viewer.
        // The frame is another realm, so `instanceof HTMLImageElement` would be false here.
        const img = target?.tagName === 'IMG' ? (target as HTMLImageElement) : null;
        if (img && onimage && img.naturalWidth >= 120 && img.naturalHeight >= 80) {
          const pics = [...doc.images].filter((i) => i.naturalWidth >= 120 && i.naturalHeight >= 80 && !i.closest('a'));
          onimage(
            pics.map((i, n) => ({ src: i.currentSrc || i.src, filename: i.alt?.trim() || t('mailFrame.picture', { number: n + 1 }) })),
            Math.max(0, pics.indexOf(img)),
          );
          return;
        }
        // Not when text is being selected.
        if (onactivate && !doc.getSelection()?.toString()) onactivate();
        return;
      }
      const href = a.getAttribute('href') ?? '';
      e.preventDefault();
      linkStatus.hide(me);
      if (href.startsWith('#')) {
        doc.getElementById(href.slice(1))?.scrollIntoView();
        return;
      }
      follow(href);
    });

    // Links get a menu of their own (the web view's would open them in the frame); elsewhere the
    // web view's shows only on selected text.
    doc.addEventListener('contextmenu', (e) => {
      const href = (e.target as Element | null)?.closest?.('[href]')?.getAttribute('href')?.trim() ?? '';
      if (frame && followable(href)) {
        e.preventDefault();
        linkStatus.hide(me);
        const r = frame.getBoundingClientRect();
        linkMenu = { x: r.left + e.clientX, y: r.top + e.clientY, href };
      } else if (!nativeMenu(e)) {
        e.preventDefault();
      }
    });

    // Where a link goes, while it is pointed at or has the focus (the web view has no status bar).
    const point = (e: Event) => {
      const a = (e.target as Element | null)?.closest?.('[href]');
      if (a) linkStatus.show(me, linkTarget(a.getAttribute('href') ?? '', a.textContent ?? ''));
      else linkStatus.hide(me);
    };
    doc.addEventListener('mouseover', point);
    doc.addEventListener('focusin', point);
    doc.addEventListener('focusout', () => linkStatus.hide(me));
    doc.documentElement.addEventListener('mouseleave', () => linkStatus.hide(me));

    // Keep keyboard shortcuts working while the message has focus.
    doc.addEventListener('keydown', (e) => {
      const copy = new KeyboardEvent('keydown', {
        key: e.key,
        code: e.code,
        ctrlKey: e.ctrlKey,
        metaKey: e.metaKey,
        shiftKey: e.shiftKey,
        altKey: e.altKey,
        bubbles: true,
        cancelable: true,
      });
      if (!window.dispatchEvent(copy)) e.preventDefault();
    });
  }

  /** Links that go somewhere: the web, an address to write to, a phone number, a calendar. */
  const followable = (href: string) => /^(https?:|mailto:|tel:|webcals?:)/i.test(href);

  /** Where a link in the message goes: a new message, a calendar subscription, or out of the app. */
  function follow(href: string) {
    if (/^mailto:/i.test(href)) compose.fromMailto(href);
    else if (/^webcals?:/i.test(href)) cal.subscribing = href;
    else if (/^(https?:|tel:)/i.test(href)) api.openUrl(href).catch((e) => toasts.error(errorMessage(e)));
  }

  /** The menu of a link right-clicked in the message. */
  let linkMenu = $state<{ x: number; y: number; href: string } | null>(null);
  const linkMenuTarget = $derived(linkMenu ? linkTarget(linkMenu.href, '') : null);

  /** Closes the link menu, then does what was picked with its link. */
  function onLink(run: (href: string) => void) {
    const menu = linkMenu;
    linkMenu = null;
    if (menu) run(menu.href);
  }

  /** Copies where a link goes: the address alone of one to write to. */
  function copyLink(href: string) {
    const target = linkTarget(href, '');
    const mail = target?.kind === 'mail';
    navigator.clipboard.writeText(mail ? target.href : href).then(
      () => toasts.show(t(mail ? 'message.addressCopied' : 'mailFrame.linkCopied')),
      (e) => toasts.error(errorMessage(e)),
    );
  }

  onDestroy(() => {
    observer?.disconnect();
    frameObserver?.disconnect();
    linkStatus.hide(me);
    // The frame has left the page by now; its document is still there to empty.
    releaseDocument(loaded);
    loaded = null;
  });
</script>

<!-- What a stranger's message is shown in, and what keeps its scripts from running: html.ts. -->
<iframe
  bind:this={frame}
  class="frame"
  class:designed={prepared.designed}
  title={message.subject}
  sandbox={mailSandbox()}
  referrerpolicy="no-referrer"
  srcdoc={prepared.shell}
  style:height="{height}px"
  onload={onLoad}
></iframe>

{#if linkMenu && linkMenuTarget}
  {@const target = linkMenuTarget}
  <Popover x={linkMenu.x} y={linkMenu.y} width={240} onclose={() => (linkMenu = null)}>
    <button class="menu-item" onclick={() => onLink(follow)}>
      <ExternalLink size={15} />
      {#if target.kind === 'mail'}{t('mailFrame.linkWriteTo', { address: target.href })}{:else if target.kind === 'phone'}{t('mailFrame.linkCall', { number: target.href })}{:else}{t('mailFrame.openLink')}{/if}
    </button>
    <button class="menu-item" onclick={() => onLink(copyLink)}>
      <Copy size={15} />{t(target.kind === 'mail' ? 'mailFrame.copyAddress' : 'mailFrame.copyLink')}
    </button>
  </Popover>
{/if}

<style>
  .frame {
    display: block;
    width: 100%;
    border: none;
    background: transparent;
  }
  .frame.designed {
    color-scheme: light;
    border-radius: var(--r-lg);
    background: #fff;
    box-shadow: 0 0 0 1px var(--border);
  }
</style>
