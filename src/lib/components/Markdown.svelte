<script lang="ts">
  import { marked } from 'marked';
  import DOMPurify from 'dompurify';
  import { api } from '../api';
  import { linkAddress } from '../utils/html';
  import { quiet } from '../utils/trusted';

  let { text, streaming = false, oncite }: { text: string; streaming?: boolean; oncite?: (n: number) => void } = $props();

  // What an assistant writes can be what a stranger's mail told it to. So it is text with some
  // structure and nothing else: no pictures and no styles, whose addresses could carry off what the
  // assistant has read, and which could draw over the app.
  const TAGS = [
    'p', 'br', 'hr', 'strong', 'em', 'b', 'i', 'u', 's', 'del', 'mark', 'sub', 'sup', 'code', 'kbd', 'pre', 'blockquote',
    'ul', 'ol', 'li', 'h1', 'h2', 'h3', 'h4', 'h5', 'h6', 'a', 'table', 'thead', 'tbody', 'tr', 'th', 'td',
  ];

  function write(at: HTMLElement) {
    const html = marked.parse(text, { async: false, gfm: true, breaks: true }) as string;
    const answer = DOMPurify.sanitize(quiet(html), {
      ALLOWED_TAGS: TAGS,
      ALLOWED_ATTR: ['href', 'align', 'start'],
      ALLOW_DATA_ATTR: false,
      ALLOW_ARIA_ATTR: false,
      RETURN_DOM_FRAGMENT: true,
    }) as DocumentFragment;
    for (const a of answer.querySelectorAll('a')) {
      const to = /^(https?:|mailto:)/i.test(a.getAttribute('href') ?? '') ? linkAddress(a.getAttribute('href')!) : null;
      if (!to) {
        a.replaceWith(...a.childNodes);
        continue;
      }
      a.href = to;
      // Where it goes, whatever its text says.
      a.title = to;
      a.target = '_blank';
      a.rel = 'noopener noreferrer';
    }
    cite(answer);
    at.replaceChildren(answer);
  }

  /** "[2]" becomes a button that shows the second source. */
  function cite(answer: DocumentFragment) {
    const walk = document.createTreeWalker(answer, NodeFilter.SHOW_TEXT);
    const texts: Text[] = [];
    while (walk.nextNode()) texts.push(walk.currentNode as Text);
    for (const node of texts) {
      const parts = node.data.split(/\[(\d{1,2})\]/);
      if (parts.length === 1 || node.parentElement?.closest('code, a')) continue;
      node.replaceWith(
        ...parts.map((part, i) => {
          if (i % 2 === 0) return part;
          const button = document.createElement('button');
          button.className = 'cite';
          button.dataset.cite = part;
          button.textContent = part;
          return button;
        }),
      );
    }
  }

  function click(e: MouseEvent) {
    const el = (e.target as HTMLElement).closest('[data-cite]');
    if (el) return oncite?.(Number(el.getAttribute('data-cite')));
    const a = (e.target as HTMLElement).closest('a[href]');
    if (a) {
      e.preventDefault();
      const href = a.getAttribute('href') ?? '';
      if (/^(https?:|mailto:)/i.test(href)) api.openUrl(href);
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="md selectable" class:streaming onclick={click} {@attach write}></div>

<style>
  .md {
    line-height: 1.6;
    font-size: var(--text-md);
  }
  .md :global(p) {
    margin: 0 0 0.6em;
  }
  .md :global(p:last-child) {
    margin-bottom: 0;
  }
  .md :global(ul),
  .md :global(ol) {
    margin: 0.3em 0 0.6em;
    padding-left: 20px;
  }
  .md :global(li) {
    margin: 0.15em 0;
  }
  .md :global(strong) {
    font-weight: 600;
  }
  .md :global(a) {
    color: var(--accent-text);
  }
  .md :global(code) {
    font-family: var(--font-mono);
    font-size: 12.5px;
    padding: 1px 5px;
    border-radius: var(--r-sm);
    background: var(--bg-active);
  }
  .md :global(.cite) {
    display: inline-grid;
    place-items: center;
    min-width: 17px;
    height: 17px;
    padding: 0 4px;
    margin: 0 1px;
    border-radius: var(--r);
    font-size: var(--text-xs);
    font-weight: 500;
    font-variant-numeric: tabular-nums;
    vertical-align: 1px;
    color: var(--text-2);
    background: var(--bg-active);
    cursor: pointer;
    transition: color var(--dur-fast), box-shadow var(--dur-fast);
  }
  .md :global(.cite:hover) {
    color: var(--text);
    box-shadow: inset 0 0 0 1px var(--border-strong);
  }
  .streaming :global(> :last-child)::after {
    content: '';
    display: inline-block;
    width: 7px;
    height: 14px;
    margin-left: 2px;
    vertical-align: -2px;
    border-radius: var(--r-xs);
    background: var(--accent);
    animation: blink 1s steps(2) infinite;
  }
  @keyframes blink {
    50% {
      opacity: 0;
    }
  }
</style>
