<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { api } from '../api';
  import type { DraftAttachment, Identity } from '../api';
  import { compose, type ComposerState } from '../stores/compose.svelte';
  import { mail } from '../stores/mail.svelte';
  import { ui } from '../stores/ui.svelte';
  import { errorMessage, toasts } from '../stores/toasts.svelte';
  import { composing, dateFormat, displayName, fileSize } from '../utils/format';
  import { isTyping } from '../utils/focus';
  import { painted } from '../utils/painted';
  import { t } from '../i18n';
  import RecipientInput from './RecipientInput.svelte';
  import Editor from './Editor.svelte';
  import MailFrame from './MailFrame.svelte';
  import Popover from './Popover.svelte';
  import AiComposeMenu from './AiComposeMenu.svelte';
  import TemplateMenu from './TemplateMenu.svelte';
  import LaterPicker from './LaterPicker.svelte';
  import ComposerCrypto from './ComposerCrypto.svelte';
  import WindowControls from './WindowControls.svelte';
  import { focusAboveSignature, replaceSignature } from './editor-signature';
  import type { Template } from '../stores/ui.svelte';
  import type { Editor as TipTap } from '@tiptap/core';
  import { ChevronDown, Clock, FileText, Maximize, Minimize, Minus, Paperclip, PopOut, Send, Sparkles, Trash, Type, X, File as FileIcon } from '../icons';

  /** `windowed`: the composer is a window of its own, which it fills. */
  let { state: c, windowed = false }: { state: ComposerState; windowed?: boolean } = $props();

  // Split quoted history (reply/forward) from the editable part.
  function splitQuote(html: string): [string, string] {
    const markers = ['<div class="envelope-quote">', '<div class="envelope-forward">'];
    for (const m of markers) {
      const i = html.indexOf(m);
      if (i >= 0) return [html.slice(0, i), html.slice(i)];
    }
    return [html, ''];
  }

  const initial = untrack(() => splitQuote(c.data.html));
  let body = $state(initial[0]);
  let quoted = $state(initial[1]);
  let showQuote = $state(false);
  let showFormat = $state(false);
  let sendMenu = $state<{ x: number; y: number } | null>(null);
  let aiMenu = $state<{ x: number; y: number } | null>(null);
  let dragging = $state(false);
  let editorRef = $state<TipTap | null>(null);
  /** On a phone a new message comes up at once: the editor under its fields takes longer to make, and comes while it does. */
  let drawn = $state(untrack(() => !ui.phone || c.data.mode !== 'new' || c.focus > 0));
  let tplMenu = $state<{ x: number; y: number } | null>(null);

  function insertTemplate(tpl: Template) {
    tplMenu = null;
    if (tpl.subject && !c.data.subject.trim()) c.data.subject = tpl.subject;
    if (editorRef) editorRef.chain().focus().insertContent(tpl.html).run();
    else {
      body = tpl.html + body;
      editorKey++;
    }
    changed();
  }

  const identities = $derived(mail.identities);
  /** An address of a draft written elsewhere that has no identity here. */
  const keptFrom = $derived(c.data.from?.email && !identities.some((i) => i.email.toLowerCase() === c.data.from!.email.toLowerCase()) ? c.data.from : null);
  const identity = $derived(
    identities.find((i) => i.id === c.data.identityId) ?? identities.find((i) => i.accountId === c.data.accountId && i.isDefault),
  );
  /** Microsoft puts the main address in the place of an alias, unless the organization lets the alias stay. */
  const aliasNote = $derived.by(() => {
    const account = identity && !keptFrom ? mail.accountById.get(identity.accountId) : undefined;
    if (account?.kind !== 'microsoft' || account.keepsAliases || identity!.email.toLowerCase() === account.email.toLowerCase()) return null;
    return t(account.keepsAliases === false ? 'composer.aliasReplaced' : 'composer.aliasUnsure', { email: account.email });
  });
  /** A file this large does not go out of a shared mailbox at Microsoft, but of the one that opens it: the copy is there. */
  const filedNote = $derived.by(() => {
    const opener = mail.accountById.get(mail.accountById.get(identity?.accountId ?? 0)?.config.sharedThrough ?? 0);
    if (!opener || !c.data.attachments.some((a) => a.size >= 3 * 1024 * 1024)) return null;
    return t('composer.filedElsewhere', { email: opener.email, sent: t('mailbox.sent') });
  });
  const title = $derived(
    c.data.mode === 'forward' ? t('composer.titleForward') : c.data.mode === 'reply' || c.data.mode === 'replyAll' ? t('composer.titleReply') : c.data.subject || t('composer.titleNewMessage'),
  );

  function changed() {
    c.data.html = body + quoted;
    compose.changed(c.key);
  }

  function onBody(html: string) {
    body = html;
    changed();
  }

  /** The keyboard is in the text: what was typed on the way here comes first. */
  function onFocused(editor: TipTap) {
    for (const [i, text] of compose.takeAhead().split('\n').entries()) {
      if (i) editor.commands.splitBlock();
      if (text) editor.commands.insertContent({ type: 'text', text });
    }
  }

  async function addPaths(paths: string[]) {
    if (!paths.length) return;
    try {
      const infos = await api.fileInfo(paths);
      c.data.attachments = [
        ...c.data.attachments,
        ...infos.map<DraftAttachment>((f) => ({ filename: f.filename, mimeType: f.mimeType, size: f.size, path: f.path })),
      ];
      changed();
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }

  async function addFiles(files: File[]) {
    for (const f of files) {
      if (f.size > 35 * 1024 * 1024) {
        toasts.error(t('composer.fileTooLarge', { name: f.name }));
        continue;
      }
      const bytes = new Uint8Array(await f.arrayBuffer());
      const info = await api.stashFile(f.name, bytes);
      c.data.attachments = [...c.data.attachments, { filename: f.name, mimeType: f.type || info.mimeType, size: f.size, path: info.path }];
    }
    changed();
  }

  async function attach() {
    addPaths(await api.pickFiles());
  }

  function removeAttachment(i: number) {
    c.data.attachments = c.data.attachments.filter((_, j) => j !== i);
    changed();
  }

  function onDrop(e: DragEvent) {
    dragging = false;
    const files = [...(e.dataTransfer?.files ?? [])];
    if (!files.length) return;
    e.preventDefault();
    addFiles(files);
  }

  let cryptoBar: ReturnType<typeof ComposerCrypto> | undefined = $state();

  let recipientFields: (RecipientInput | undefined)[] = $state([]);

  async function send(at: number | null = null) {
    // An address still being typed goes along.
    for (const field of recipientFields) field?.flush();
    c.data.html = body + quoted;
    sendMenu = null;
    // Asked first: addresses, subject, a mentioned attachment. Then encryption: every
    // recipient needs a key, a locked key its passphrase.
    const outcome = await compose.send(c.key, at, async () => !cryptoBar || (await cryptoBar.prepareSend()));
    if (outcome === 'attach') attach();
  }

  /** Sends from another address: its signature takes the old one's place, the text stays. */
  function setIdentity(i: Identity) {
    const signature = compose.signatureOf({ identityId: i.id, accountId: i.accountId });
    c.data.identityId = i.id;
    c.data.accountId = i.accountId;
    // An address kept from a draft written elsewhere gives way to the identity (and its reply-to).
    c.data.from = null;
    if (editorRef && !editorRef.isDestroyed) {
      replaceSignature(editorRef, signature);
      body = editorRef.getHTML();
    } else {
      const doc = new DOMParser().parseFromString(`<body>${body}</body>`, 'text/html');
      const old = doc.body.querySelector('.envelope-signature');
      if (old && signature) old.innerHTML = signature;
      else if (old) old.remove();
      else if (signature) doc.body.insertAdjacentHTML('beforeend', `<div class="envelope-signature">${signature}</div>`);
      body = doc.body.innerHTML;
      editorKey++;
    }
    changed();
  }

  /** A click in the empty part of the message writes at the end of the text, above the signature. */
  function onBodyDown(e: MouseEvent) {
    if (e.target !== e.currentTarget || e.button !== 0 || !editorRef) return;
    e.preventDefault();
    focusAboveSignature(editorRef);
  }

  function laterOptions() {
    const d = (days: number, h: number) => {
      const x = new Date();
      x.setDate(x.getDate() + days);
      x.setHours(h, 0, 0, 0);
      return x;
    };
    const nextMonday = d(((8 - new Date().getDay()) % 7) || 7, 8);
    return [
      { label: t('composer.tomorrowMorning'), when: d(1, 8) },
      { label: t('composer.tomorrowAfternoon'), when: d(1, 13) },
      { label: t('composer.mondayMorning'), when: nextMonday },
    ];
  }

  function onKey(e: KeyboardEvent) {
    // In the body the editor sends (and says so by preventing the default).
    if ((e.ctrlKey || e.metaKey) && e.key === 'Enter' && !e.defaultPrevented) {
      e.preventDefault();
      send();
    } else if (e.key === 'Escape' && !composing(e)) {
      e.stopPropagation();
      // A reply under the conversation: the first Escape leaves what is being written for the
      // conversation (Space, n and p read on); the next one closes the reply, keeping the draft.
      if (c.inline && isTyping(e.target as Element)) {
        (e.target as HTMLElement).blur();
        (e.currentTarget as HTMLElement).closest<HTMLElement>('.scroll')?.focus({ preventScroll: true });
      } else compose.close(c.key);
    }
  }

  function applyAi(text: string, replace: boolean) {
    const html = text
      .split(/\n{2,}/)
      .map((p) => `<p>${p.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/\n/g, '<br>')}</p>`)
      .join('');
    // Keep the signature below generated text.
    const sigIndex = body.indexOf('envelope-signature');
    if (replace || !body.replace(/<[^>]*>|\s/g, '')) body = html;
    else body = html + body;
    if (sigIndex >= 0 && replace) {
      const sig = mail.identities.find((i) => i.id === c.data.identityId)?.signature;
      if (sig) body += `<div class="envelope-signature">${sig}</div>`;
    }
    c.focus++;
    changed();
    editorKey++;
  }
  let editorKey = $state(0);

  // Written on by somebody else: the editor shows it, and stays where the person is.
  let shown = untrack(() => c.anew);
  $effect(() => {
    if (c.anew === shown) return;
    shown = c.anew;
    untrack(() => {
      [body, quoted] = splitQuote(c.data.html);
      if (editorRef && !editorRef.isDestroyed) editorRef.commands.setContent(body, { emitUpdate: false });
      else editorKey++;
    });
  });

  onMount(() => {
    // Nobody to write to yet: that field has the keyboard.
    if (!c.focus) recipientFields[0]?.type(compose.takeAhead().replaceAll('\n', ''));
    if (!drawn) return painted(() => (drawn = true));
  });

  // A window of its own is named after what is written in it.
  $effect(() => {
    if (windowed) api.window.setTitle(title).catch(() => {});
  });
</script>

<div
  class="composer"
  class:inline={c.inline}
  class:floating={!c.inline && !windowed && !ui.phone}
  class:full={ui.phone}
  class:windowed
  class:min={c.minimized && !windowed && !ui.phone}
  class:max={c.maximized && !windowed && !ui.phone}
  class:dragging
  role="dialog"
  aria-label={title}
  tabindex="-1"
  onkeydown={onKey}
  ondragover={(e) => { if (e.dataTransfer?.types.includes('Files')) { e.preventDefault(); dragging = true; } }}
  ondragleave={() => (dragging = false)}
  ondrop={onDrop}
>
  {#if windowed}
    <!-- The window's own title bar: it is moved by it, and closed (saving the draft) with its buttons. -->
    <header class="bar window-bar" data-tauri-drag-region>
      <span class="title truncate" data-tauri-drag-region>{title}</span>
      {#if c.saving}<span class="saved">{t('common.saving')}</span>{:else if c.savedAt}<span class="saved">{t('common.saved')}</span>{/if}
      <WindowControls />
    </header>
  {:else if ui.phone}
    <!-- It has the screen: what leaves it is above, what is needed while typing below, over the keyboard. -->
    <header class="bar full-bar">
      <button class="icon-btn" title={t('common.close')} aria-label={t('common.close')} onclick={() => compose.close(c.key)}><X size={21} /></button>
      <span class="title truncate">{title}</span>
      {#if c.saving}<span class="saved">{t('common.saving')}</span>{:else if c.savedAt}<span class="saved">{t('common.saved')}</span>{/if}
      <button class="icon-btn" title={t('composer.discardDraft')} aria-label={t('composer.discardDraft')} onclick={() => compose.discard(c.key)}><Trash size={20} /></button>
      <button class="icon-btn" title={t('composer.attachFiles')} aria-label={t('composer.attachFiles')} onclick={attach}><Paperclip size={20} /></button>
    </header>
  {:else if !c.inline}
    <header class="bar" role="presentation" ondblclick={() => (c.maximized = !c.maximized)}>
      <button class="title truncate" onclick={() => (c.minimized = !c.minimized)}>{title}</button>
      {#if c.saving}<span class="saved">{t('common.saving')}</span>{:else if c.savedAt}<span class="saved">{t('common.saved')}</span>{/if}
      <button class="icon-btn sm" title={t('composer.popOut')} aria-label={t('composer.popOut')} onclick={() => compose.popOut(c.key)}><PopOut size={14} /></button>
      <button class="icon-btn sm" title={t('composer.minimize')} onclick={() => (c.minimized = !c.minimized)}><Minus size={15} /></button>
      <button class="icon-btn sm" title={c.maximized ? t('composer.restore') : t('composer.maximize')} onclick={() => { c.maximized = !c.maximized; c.minimized = false; }}>
        {#if c.maximized}<Minimize size={14} />{:else}<Maximize size={14} />{/if}
      </button>
      <button class="icon-btn sm" title={t('composer.closeShortcut', { shortcut: t('keys.esc') })} onclick={() => compose.close(c.key)}><X size={15} /></button>
    </header>
  {/if}

  {#if !c.minimized || windowed || ui.phone}
    <!-- On a phone the addresses scroll away with the text; elsewhere this is not there (display: contents). -->
    <div class="paper">
    <div class="fields">
      {#if identities.length > 1}
        <div class="from">
          <span class="lbl">{t('composer.from')}</span>
          <select
            value={keptFrom ? -1 : identity?.id}
            aria-label={t('composer.from')}
            onchange={(e) => {
              const id = Number((e.currentTarget as HTMLSelectElement).value);
              const i = identities.find((x) => x.id === id);
              if (i) setIdentity(i);
            }}
          >
            {#if keptFrom}<option value={-1}>{keptFrom.name ? `${keptFrom.name} <${keptFrom.email}>` : keptFrom.email}</option>{/if}
            {#each identities as i (i.id)}
              <option value={i.id}>{i.name} &lt;{i.email}&gt;</option>
            {/each}
          </select>
        </div>
        {#if aliasNote}<p class="alias-note" role="status">{aliasNote}</p>{/if}
      {/if}
      <RecipientInput bind:this={recipientFields[0]} label={t('composer.to')} bind:value={c.data.to} onchange={changed} autofocus={c.data.to.length === 0 && c.data.mode !== 'reply'}>
        <span class="ccbcc">
          {#if !c.showCc}<button onclick={() => (c.showCc = true)}>{t('composer.cc')}</button>{/if}
          {#if !c.showBcc}<button onclick={() => (c.showBcc = true)}>{t('composer.bcc')}</button>{/if}
        </span>
      </RecipientInput>
      {#if c.showCc}<RecipientInput bind:this={recipientFields[1]} label={t('composer.cc')} bind:value={c.data.cc} onchange={changed} />{/if}
      {#if c.showBcc}<RecipientInput bind:this={recipientFields[2]} label={t('composer.bcc')} bind:value={c.data.bcc} onchange={changed} />{/if}
      {#if !c.inline || c.data.mode === 'forward'}
        <div class="subject">
          <input placeholder={t('composer.subject')} aria-label={t('composer.subject')} bind:value={c.data.subject} oninput={changed} spellcheck="true" />
        </div>
      {/if}
    </div>

    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="body" onmousedown={onBodyDown}>
      {#key editorKey}
        {#if drawn}
          <Editor
            html={body}
            own={ui.settings.loadRemoteImages === 'always' ? undefined : (compose.signatureOf(c.data) ?? '')}
            onupdate={onBody}
            focus={c.focus}
            onfocused={onFocused}
            showToolbar={showFormat}
            onkeysend={() => send()}
            onpastefiles={addFiles}
            bind:editorRef
            placeholder={c.data.mode === 'new' ? t('composer.messagePlaceholder') : t('composer.replyPlaceholder')}
          />
        {/if}
      {/key}
      {#if quoted}
        <button class="quote-toggle" title={t('composer.showQuotedText')} onclick={() => (showQuote = !showQuote)}>•••</button>
        {#if showQuote}
          <!-- What others wrote, in a frame of its own as in the reader: never in the app's own page. -->
          <div class="quoted">
            <MailFrame
              message={{ id: c.data.replyToMessageId ?? -1, subject: c.data.subject, snippet: '', body: { html: quoted, text: null } }}
              allowRemote={false}
              foldQuotes={false}
            />
          </div>
        {/if}
      {/if}
      {#if c.data.attachments.length}
        <div class="atts">
          {#each c.data.attachments as a, i (a.filename + i)}
            <span class="att">
              <FileIcon size={14} />
              <span class="truncate">{a.filename}</span>
              <span class="sz">{fileSize(a.size)}</span>
              <button aria-label={t('composer.removeAttachment')} onclick={() => removeAttachment(i)}><X size={12} /></button>
            </span>
          {/each}
        </div>
        {#if filedNote}<p class="filed-note" role="status">{filedNote}</p>{/if}
      {/if}
    </div>

    </div>

    <footer>
      <div class="send">
        <button class="btn primary send-main" onclick={() => send()} title={t('composer.sendShortcut', { shortcut: `${t('keys.ctrl')}+${t('keys.enter')}` })}>
          <Send size={15} /> {t('common.send')}
        </button>
        <button class="btn primary send-more" aria-label={t('composer.sendLater')} onclick={(e) => { const r = (e.currentTarget as HTMLElement).getBoundingClientRect(); sendMenu = { x: r.left, y: r.top }; }}>
          <ChevronDown size={14} />
        </button>
      </div>
      {#if !ui.phone}<button class="icon-btn" title={t('composer.attachFiles')} onclick={attach}><Paperclip size={17} /></button>{/if}
      <button class="icon-btn" class:active={showFormat} title={t('composer.formatting')} onclick={() => (showFormat = !showFormat)}><Type size={17} /></button>
      <button class="icon-btn" title={t('composer.templates')} onclick={(e) => { const r = (e.currentTarget as HTMLElement).getBoundingClientRect(); tplMenu = { x: r.left, y: r.top - 8 }; }}><FileText size={17} /></button>
      <button
        class="icon-btn importance"
        class:on={c.data.importance === 1}
        aria-pressed={c.data.importance === 1}
        title={t('importance.high')}
        aria-label={t('importance.high')}
        onclick={() => { c.data.importance = c.data.importance === 1 ? 0 : 1; changed(); }}>!</button>
      <button class="icon-btn ai" title={t('composer.writeWithAi')} onclick={(e) => { const r = (e.currentTarget as HTMLElement).getBoundingClientRect(); aiMenu = { x: r.left, y: r.top }; }}><Sparkles size={17} /></button>
      <ComposerCrypto state={c} onchange={changed} bind:this={cryptoBar} />

      <span class="grow"></span>
      {#if !ui.phone}
      {#if c.inline}
        {#if c.saving}<span class="saved">{t('common.saving')}</span>{:else if c.savedAt}<span class="saved">{t('compose.draftSaved')}</span>{/if}
        <button class="icon-btn" title={t('composer.popOut')} aria-label={t('composer.popOut')} onclick={() => compose.popOut(c.key)}><PopOut size={16} /></button>
      {/if}
      <button class="icon-btn" title={t('composer.discardDraft')} aria-label={t('composer.discardDraft')} onclick={() => compose.discard(c.key)}><Trash size={17} /></button>
      {/if}
    </footer>
  {/if}

  {#if dragging}
    <div class="drop"><Paperclip size={22} /> {t('composer.dropFiles')}</div>
  {/if}
</div>

{#if sendMenu}
  <Popover x={sendMenu.x} y={sendMenu.y - 8} onclose={() => (sendMenu = null)} width={320}>
    <div class="menu-label">{t('composer.scheduleSend')}</div>
    {#each laterOptions() as o (o.label)}
      <button class="menu-item" onclick={() => send(o.when.getTime())}>
        <Clock size={15} />{o.label}
        <span class="hint">{dateFormat({ weekday: 'short', hour: 'numeric', minute: '2-digit' }).format(o.when)}</span>
      </button>
    {/each}
    <div class="divider"></div>
    <LaterPicker label={t('composer.schedule')} onpick={(at) => send(at)} />
    <div class="divider"></div>
    <div class="menu-label">{t('composer.remindIfNoReply')}</div>
    <div class="followup">
      {#each [[null, t('common.off')], [1, t('composer.followUpDays', { count: 1 })], [3, t('composer.followUpDays', { count: 3 })], [7, t('composer.followUpWeeks', { count: 1 })]] as [days, label] (label)}
        <button
          class:on={(c.data.followUpDays ?? null) === days}
          onclick={() => { c.data.followUpDays = days as number | null; changed(); }}>{label}</button>
      {/each}
    </div>
    <div class="divider"></div>
    <div class="menu-label">{t('composer.importance')}</div>
    <div class="followup">
      {#each [[-1, t('importance.lowShort')], [0, t('importance.normal')], [1, t('importance.highShort')]] as [value, label] (value)}
        <button class:on={(c.data.importance ?? 0) === value} onclick={() => { c.data.importance = value as number; changed(); }}>{label}</button>
      {/each}
    </div>
    <div class="divider"></div>
    <label class="menu-item receipt">
      <input type="checkbox" checked={!!c.data.requestReadReceipt} onchange={(e) => { c.data.requestReadReceipt = (e.currentTarget as HTMLInputElement).checked; changed(); }} />
      {t('composer.requestReadReceipt')}
    </label>
  </Popover>
{/if}

{#if tplMenu}
  <TemplateMenu x={tplMenu.x} y={tplMenu.y} subject={c.data.subject} {body} onclose={() => (tplMenu = null)} oninsert={insertTemplate} />
{/if}

{#if aiMenu}
  <AiComposeMenu
    x={aiMenu.x}
    y={aiMenu.y}
    draft={c.data}
    currentText={body}
    onclose={() => (aiMenu = null)}
    onapply={(text, replace) => { aiMenu = null; applyAi(text, replace); }}
    onsubject={(s) => { if (!c.data.subject) { c.data.subject = s; changed(); } }}
  />
{/if}

<style>
  .composer {
    position: relative;
    display: flex;
    flex-direction: column;
    background: var(--bg-elevated);
  }
  .paper {
    display: contents;
  }
  /* A phone's screen, filled. */
  .composer.full {
    height: 100%;
    background: var(--bg);
  }
  .full .paper {
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
  }
  .composer.inline {
    border-radius: var(--r-lg);
    box-shadow: 0 0 0 1px var(--border-strong), var(--shadow-xs);
    padding: 6px 16px 10px;
    animation: slide-up var(--dur) var(--ease-out);
  }
  .composer.floating {
    width: 580px;
    height: min(600px, calc(100vh - 80px));
    border-radius: var(--r-lg) var(--r-lg) 0 0;
    box-shadow: var(--shadow-lg);
    overflow: hidden;
    pointer-events: auto;
    animation: slide-up var(--dur-slow) var(--ease-out);
  }
  .composer.floating.min {
    height: 42px;
    width: 300px;
  }
  /* A window of its own, filled. */
  .composer.windowed {
    height: 100vh;
    width: 100%;
  }
  .window-bar {
    padding: 0 12px 0 16px;
  }
  .window-bar .title {
    min-width: 0;
  }
  .composer.floating.max {
    position: fixed;
    inset: 6vh 8vw;
    width: auto;
    height: auto;
    border-radius: var(--r-xl);
    z-index: 800;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 2px;
    height: 42px;
    padding: 0 6px 0 14px;
    background: var(--bg-sunken);
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
  }
  .title {
    flex: 1;
    text-align: left;
    font-weight: 600;
  }
  .saved {
    font-size: var(--text-sm);
    color: var(--text-3);
    margin-right: 6px;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .fields {
    padding: 0 16px;
    flex-shrink: 0;
  }
  .inline .fields {
    padding: 0;
  }
  .from {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 38px;
    border-bottom: 1px solid var(--border);
  }
  .alias-note {
    margin: 0;
    padding: 6px 0;
    border-bottom: 1px solid var(--border);
    font-size: var(--text-sm);
    line-height: 1.4;
    color: var(--text-3);
  }
  .filed-note {
    margin: 6px 0 0;
    font-size: var(--text-sm);
    line-height: 1.4;
    color: var(--text-3);
  }
  .from .lbl {
    min-width: 54px;
    color: var(--text-3);
  }
  .from select {
    flex: 1;
    border: none;
    font-weight: 500;
    height: 30px;
    appearance: none;
    -webkit-appearance: none;
    padding-right: 24px;
    background: transparent url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' stroke='%238b8f9c' stroke-width='2.4' stroke-linecap='round' stroke-linejoin='round'%3E%3Cpath d='m6 9 6 6 6-6'/%3E%3C/svg%3E") no-repeat right 4px center / 13px;
  }
  .ccbcc {
    display: flex;
    gap: 2px;
  }
  .ccbcc button {
    font-size: var(--text-sm);
    color: var(--text-3);
    padding: 2px 6px;
    border-radius: var(--r);
  }
  .ccbcc button:hover {
    color: var(--text);
    background: var(--bg-hover);
  }
  .subject {
    border-bottom: 1px solid var(--border);
  }
  .subject input {
    width: 100%;
    height: 40px;
    border: none;
    background: none;
    font-weight: 600;
    font-size: var(--text-md);
  }
  .body {
    flex: 1;
    overflow-y: auto;
    padding: 10px 16px 6px;
  }
  .inline .body {
    padding: 10px 0 4px;
    overflow: visible;
  }
  .quote-toggle {
    padding: 0 9px;
    height: 18px;
    line-height: 16px;
    border-radius: var(--r-lg);
    font-size: var(--text-base);
    letter-spacing: 1px;
    color: var(--text-3);
    background: var(--bg-active);
  }
  .followup {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    padding: 2px 8px 6px;
  }
  .followup button {
    flex: 1;
    height: 28px;
    padding: 0 6px;
    white-space: nowrap;
    border-radius: var(--r);
    font-size: var(--text-sm);
    font-weight: 500;
    color: var(--text-2);
    box-shadow: inset 0 0 0 1px var(--border);
  }
  .followup button:hover {
    background: var(--bg-hover);
  }
  .followup button.on {
    color: var(--accent-fg);
    background: var(--accent-solid);
    box-shadow: none;
  }
  .receipt input {
    accent-color: var(--accent);
    width: 15px;
    height: 15px;
  }
  .quoted {
    margin-top: 8px;
    padding-left: 12px;
    border-left: 2px solid var(--border-strong);
    color: var(--text-2);
    max-height: 340px;
    overflow: auto;
    font-size: var(--text-base);
    user-select: text;
  }
  .atts {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 10px;
  }
  .att {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    max-width: 260px;
    height: 30px;
    padding: 0 6px 0 10px;
    border-radius: var(--r);
    font-size: var(--text-sm);
    font-weight: 500;
    background: var(--bg-sunken);
    box-shadow: inset 0 0 0 1px var(--border);
  }
  .att .sz {
    color: var(--text-3);
    flex-shrink: 0;
  }
  .att button {
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border-radius: var(--r-sm);
    color: var(--text-3);
  }
  .att button:hover {
    background: var(--bg-hover);
    color: var(--text);
  }
  footer {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 8px 12px 12px;
    flex-shrink: 0;
  }
  .inline footer {
    padding: 8px 0 2px;
  }
  .send {
    display: flex;
    margin-right: 6px;
  }
  .send-main {
    border-radius: var(--r-lg) 0 0 var(--r-lg);
    height: 32px;
    padding: 0 14px;
  }
  .send-more {
    border-radius: 0 var(--r-lg) var(--r-lg) 0;
    height: 32px;
    padding: 0 7px;
    margin-left: 1px;
  }
  /* High importance: a red "!" when on, as Outlook marks it. */
  .importance {
    font-size: var(--text-lg);
    font-weight: 600;
  }
  .importance.on {
    color: var(--red);
    background: var(--red-soft);
  }
  .grow {
    flex: 1;
  }
  .drop {
    position: absolute;
    inset: 8px;
    border-radius: var(--r-lg);
    border: 2px dashed var(--accent);
    background: color-mix(in oklab, var(--bg-elevated) 85%, var(--accent));
    display: grid;
    place-content: center;
    justify-items: center;
    gap: 8px;
    font-weight: 600;
    color: var(--accent-text);
    pointer-events: none;
    z-index: 5;
  }
</style>
