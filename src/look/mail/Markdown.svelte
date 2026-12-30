<script lang="ts">
  import { marked } from 'marked';
  import DOMPurify from 'dompurify';
  import { linkAddress } from '../../lib/utils/html';
  import { quiet } from '../../lib/utils/trusted';
  import { opens } from './plain';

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
      // An address is written to here, as from a letter.
      if (/^(https?:|mailto:)/i.test(href)) opens(href);
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="md selectable" class:streaming onclick={click} {@attach write}></div>

<style>
  .md {
    font-size: 14px;
    line-height: 22px;
  }
  .md :global(p) {
    margin: 0 0 9px;
  }
  .md :global(p:last-child) {
    margin-bottom: 0;
  }
  .md :global(:is(ul, ol)) {
    margin: 4px 0 9px;
    padding-left: 20px;
  }
  .md :global(li) {
    margin: 2px 0;
  }
  .md :global(a) {
    color: var(--strong);
    text-decoration: underline 1px rgb(var(--ink) / .4);
    text-underline-offset: 3px;
  }
  .md :global(code) {
    padding: 1px 5px;
    border-radius: 5px;
    font: 12.5px/18px ui-monospace, 'SF Mono', Menlo, Consolas, monospace;
    background: var(--on);
  }
  .md :global(.cite) {
    display: inline-grid;
    place-items: center;
    min-width: 18px;
    height: 18px;
    padding: 0 5px;
    margin: 0 1px;
    border-radius: 9px;
    font-size: 11.5px;
    line-height: 18px;
    font-weight: 560;
    font-variant-numeric: tabular-nums;
    vertical-align: 1px;
    color: var(--t2);
    background: var(--on);
    transition: background-color .15s, color .15s;
  }
  .md :global(.cite:hover) {
    color: var(--strong);
    background: rgb(var(--ink) / .16);
  }
  .streaming :global(> :last-child)::after {
    content: '';
    display: inline-block;
    width: 7px;
    height: 14px;
    margin-left: 3px;
    vertical-align: -2px;
    border-radius: 2px;
    background: var(--t2);
    animation: blink 1s steps(2) infinite;
  }
  @keyframes blink {
    50% {
      opacity: 0;
    }
  }
</style>
