<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { compose } from '../stores/compose.svelte';
  import { mail } from '../stores/mail.svelte';
  import { ui } from '../stores/ui.svelte';
  import MessageCard from './MessageCard.svelte';
  import Composer from './Composer.svelte';
  import WindowControls from './WindowControls.svelte';
  import SnoozeMenu from './SnoozeMenu.svelte';
  import MoveMenu from './MoveMenu.svelte';
  import AiSummary from './AiSummary.svelte';
  import LinkStatus from './LinkStatus.svelte';
  import OverflowBar, { type BarAction } from './OverflowBar.svelte';
  import { pgp } from '../stores/pgp.svelte';
  import { tasks } from '../stores/tasks.svelte';
  import { painted } from '../utils/painted';
  import {
    Archive, BellOff, Clock, Folder, Forward, ListChecks, ListPlus, Mail, MailOpen, Reply, ReplyAll, ShieldAlert, Star, Tag, Trash, Inbox,
    Check, AlarmClock,
    ShieldCheck, ArrowLeft, PopOut,
  } from '../icons';
  import { t } from '../i18n';

  let expanded = $state<Record<number, boolean>>({});
  let showAll = $state(false);
  let snoozeAt = $state<{ x: number; y: number } | null>(null);
  /** "Remind me again" of a follow-up reminder. */
  let remindAt = $state<{ x: number; y: number } | null>(null);
  let moveAt = $state<{ x: number; y: number; labels: boolean } | null>(null);
  let scroller: HTMLDivElement | undefined = $state();
  let lastThread = -1;
  /** On a phone the screen slides in at once, with the subject on it: the messages take longer to draw, and come while it does. */
  let drawn = $state(!ui.phone);
  const uid = $props.id();
  /** The message that last had the focus in this conversation (n and p go on from it). */
  let lastFocused: number | null = null;

  const d = $derived(mail.detail);
  const thread = $derived(d?.thread);
  /** The conversation shown, or the one of the message shown (a list of messages one by one). */
  const conversation = $derived(thread ? mail.conversationOf(thread) : null);
  /** A draft being edited under the conversation is shown in its composer only. */
  const editing = $derived(new Set(compose.list.filter((c) => c.inline && c.threadId === conversation).map((c) => c.sourceMessageId)));
  const messages = $derived((d?.messages ?? []).filter((m) => !editing.has(m.id)));
  const account = $derived(thread ? mail.accountById.get(thread.accountId) : undefined);
  const inlineComposer = $derived(thread ? compose.list.find((c) => c.inline && c.threadId === conversation) : undefined);
  const labels = $derived(
    (thread?.folderIds ?? []).map((id) => mail.folderById.get(id)).filter((f) => f && f.kind === 'label'),
  );
  const inInbox = $derived(!!thread && thread.folderIds.some((id) => mail.folderById.get(id)?.role === 'inbox'));
  const inSpam = $derived(!!thread && mail.isSpam([thread.id]));
  /** An open task made from this conversation. */
  const linkedTask = $derived(conversation != null ? tasks.linked.get(conversation) : undefined);

  /** The toolbar's buttons, in order; those the window has no room for go into its More menu. */
  const actions = $derived.by((): BarAction[] => {
    if (!thread) return [];
    const ids = [thread.id];
    const list: BarAction[] = [];
    if (mail.inFollowUp) list.push({ id: 'remind', title: t('reader.followUpLater'), icon: AlarmClock, run: (at) => (remindAt = at) });
    list.push(
      inInbox || !mail.isInboxView
        ? { id: 'archive', title: t('reader.toolbarArchive', { key: 'E' }), label: t('threadList.archive'), key: 'E', icon: Archive, run: () => mail.archive(ids), group: true }
        : { id: 'inbox', title: t('reader.toolbarMoveToInbox'), icon: Inbox, run: () => mail.moveTo({ kind: 'inbox' }, ids), group: true },
      { id: 'delete', title: t('reader.toolbarDelete', { key: '#' }), label: t('common.delete'), key: '#', icon: Trash, run: () => mail.trash(ids) },
    );
    if (!inSpam) list.push({ id: 'spam', title: t('reader.toolbarSpam', { key: '!' }), label: t('threadList.reportSpam'), key: '!', icon: ShieldAlert, run: () => mail.moveTo({ kind: 'junk' }, ids) });
    list.push(
      { id: 'snooze', title: t('reader.toolbarSnooze', { key: 'H' }), label: t('threadList.snoozeMenu'), key: 'H', icon: Clock, run: (at) => (snoozeAt = at), group: true },
      linkedTask
        ? { id: 'task', title: t('tasks.calendar.open'), icon: ListChecks, active: true, run: () => tasks.reveal(linkedTask.id) }
        : { id: 'task', title: t('tasks.reader.addToTasks', { key: 'T' }), label: t('tasks.palette.addToTasks'), key: 'T', icon: ListPlus, run: () => tasks.addFromMail(ids) },
      {
        id: 'mute',
        title: thread.muted ? t('reader.toolbarUnmute', { key: 'M' }) : t('reader.toolbarMute', { key: 'M' }),
        label: thread.muted ? t('reader.unmute') : t('reader.mute'),
        key: 'M',
        icon: BellOff,
        active: thread.muted,
        run: () => mail.toggleMute(ids),
      },
      {
        id: 'read',
        title: thread.unreadCount ? t('reader.toolbarMarkRead', { key: 'U' }) : t('reader.toolbarMarkUnread', { key: 'U' }),
        label: thread.unreadCount ? t('threadList.markAsRead') : t('threadList.markAsUnread'),
        key: 'U',
        icon: thread.unreadCount ? MailOpen : Mail,
        run: () => mail.toggleRead(ids),
      },
      { id: 'move', title: t('reader.toolbarMove', { key: 'V' }), label: t('threadList.moveTo'), key: 'V', icon: Folder, run: (at) => (moveAt = { ...at, labels: false }) },
    );
    if (account && mail.hasLabels(account)) {
      const gmail = account.kind === 'gmail';
      list.push({
        id: 'label',
        title: gmail ? t('reader.toolbarLabel', { key: 'L' }) : t('reader.toolbarCategorize', { key: 'L' }),
        label: gmail ? t('threadList.labelMenu') : t('threadList.categorizeMenu'),
        key: 'L',
        icon: Tag,
        run: (at) => (moveAt = { ...at, labels: true }),
      });
    }
    // In a window of its own (unless this is one).
    if (ui.window === 'main') {
      list.push({
        id: 'window',
        title: t('reader.toolbarOpenInWindow', { key: `${t('keys.shift')}+${t('keys.enter')}` }),
        label: t('view.openInWindow'),
        icon: PopOut,
        run: () => mail.openWindow(thread),
        group: true,
      });
    }
    return list;
  });

  /** On a phone the toolbar is below, by the thumb: what is done most, a reply, and the rest in More. */
  const thumbs = $derived.by((): BarAction[] => {
    if (!ui.phone || !thread) return [];
    const by = (id: string) => actions.find((a) => a.id === id);
    const first = [by('remind'), by('archive') ?? by('inbox'), by('delete'), by('snooze'), by('read')].filter((a): a is BarAction => !!a).slice(0, 4);
    const to = last?.id;
    const write: BarAction[] =
      to == null
        ? []
        : [
            { id: 'reply', title: t('reader.reply'), icon: Reply, run: () => compose.reply(to, 'reply') },
            { id: 'replyAll', title: t('reader.replyAll'), icon: ReplyAll, run: () => compose.reply(to, 'replyAll') },
            { id: 'forward', title: t('reader.forward'), icon: Forward, run: () => compose.reply(to, 'forward') },
          ];
    return [...first, ...write, ...actions.filter((a) => !first.includes(a) && a.id !== 'window')];
  });

  $effect(() => {
    // Expand unread messages and the latest one when a conversation opens.
    if (!d || d.thread.id === lastThread) return;
    lastThread = d.thread.id;
    showAll = d.messages.length <= 4;
    const next: Record<number, boolean> = {};
    d.messages.forEach((m, i) => {
      if (!m.flags.seen || i === d.messages.length - 1) next[m.id] = true;
    });
    expanded = next;
    lastFocused = null;
    scroller?.scrollTo({ top: 0 });
  });

  onMount(() => {
    if (!drawn) return painted(() => (drawn = true));
  });

  const hiddenCount = $derived(showAll ? 0 : Math.max(0, messages.length - 3));
  const shown = $derived(
    showAll ? messages : [messages[0], ...messages.slice(messages.length - 2)].filter((m, i, arr) => m && arr.indexOf(m) === i),
  );

  /** The newest message that is not a draft: replies go to it. */
  const last = $derived([...messages].reverse().find((m) => !m.flags.draft) ?? messages[messages.length - 1]);

  const smooth = () => (matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth');

  /** Scrolls the conversation a page down or up (Space, Page Down…); false when it is at that end already. */
  export function page(dir: 1 | -1): boolean {
    const el = scroller;
    if (!el) return false;
    if (dir > 0 ? el.scrollTop >= el.scrollHeight - el.clientHeight - 2 : el.scrollTop <= 0) return false;
    el.scrollBy({ top: dir * Math.max(40, el.clientHeight - 60), behavior: smooth() });
    return true;
  }

  /** To the top or the bottom of the conversation (Home, End). */
  export function edge(dir: 1 | -1) {
    scroller?.scrollTo({ top: dir > 0 ? scroller.scrollHeight : 0, behavior: smooth() });
  }

  /**
   * The next or previous message (n, p): from the one with the focus (or that had it, while the
   * focus is outside the conversation), else the one at the top of the view. It is unfolded,
   * scrolled to and given the focus, so that a screen reader reads it.
   */
  export async function step(dir: 1 | -1) {
    if (!scroller || !messages.length) return;
    const inside = scroller.contains(document.activeElement);
    const focused = inside ? Number(document.activeElement?.closest<HTMLElement>('[data-message]')?.dataset.message) : lastFocused;
    let at = messages.findIndex((m) => m.id === focused);
    if (at < 0) {
      at = 0;
      const top = scroller.getBoundingClientRect().top + 48;
      for (const el of scroller.querySelectorAll<HTMLElement>('[data-message]')) {
        if (el.getBoundingClientRect().top <= top) at = messages.findIndex((m) => m.id === Number(el.dataset.message));
      }
    }
    const next = messages[at + dir];
    if (!next) return;
    if (!shown.includes(next)) showAll = true;
    expanded[next.id] = true;
    await tick();
    const el = scroller.querySelector<HTMLElement>(`[data-message="${next.id}"]`);
    el?.scrollIntoView({ block: 'start', behavior: smooth() });
    el?.querySelector<HTMLElement>('article, button')?.focus({ preventScroll: true });
  }

  /** Unfolds every message of the conversation (;). */
  export function expandAll() {
    showAll = true;
    expanded = Object.fromEntries(messages.map((m) => [m.id, true]));
  }

  /** Closes the reply being written under the conversation, keeping its draft; false without one. */
  export function closeReply(): boolean {
    if (!inlineComposer) return false;
    compose.close(inlineComposer.key);
    return true;
  }
</script>

<section class="reader" class:below={ui.paneBelow}>
  <header data-tauri-drag-region>
    {#if ui.single && ui.window === 'main'}
      <button class="icon-btn back" title={t('reader.backToList')} aria-label={t('reader.backToList')} onclick={() => mail.closeThread()}><ArrowLeft size={17} /></button>
    {/if}
    {#if thread}
      {#if mail.inFollowUp}
        <button class="btn sm pill" title={t('reader.followUpDoneTitle')} onclick={() => mail.followUpDone([thread.id])}><Check size={14} />{t('reader.followUpDone')}</button>
      {/if}
      {#if inSpam}
        <button class="btn sm pill" title={t('reader.toolbarNotSpam', { key: '!' })} onclick={() => mail.notSpam([thread.id])}><ShieldCheck size={14} />{t('reader.notSpam')}</button>
      {/if}
      {#if mail.inFollowUp || inSpam}<span class="sep"></span>{/if}
      {#if ui.phone}<span class="grow"></span>{:else}<OverflowBar {actions} />{/if}
      <button class="icon-btn" class:star={thread.flagged} title={t('reader.toolbarStar', { key: 'S' })} onclick={() => mail.toggleStar([thread.id])}>
        <Star size={17} fill={thread.flagged ? 'currentColor' : 'none'} />
      </button>
    {:else}
      <span class="grow" data-tauri-drag-region></span>
    {/if}
    <!-- Below the list, the window's buttons are in the list's header. -->
    {#if !ui.paneBelow}<WindowControls />{/if}
  </header>

  {#if thread}
    <!-- The conversation: where Escape from a reply puts the focus, and what Space and the arrows scroll. -->
    <div
      class="scroll"
      bind:this={scroller}
      tabindex="-1"
      role="region"
      aria-labelledby="{uid}-subject"
      onfocusin={(e) => {
        const id = (e.target as HTMLElement).closest<HTMLElement>('[data-message]')?.dataset.message;
        if (id) lastFocused = Number(id);
      }}
    >
      <div class="inner">
        <div class="subject-block">
          <h2 class="selectable" id="{uid}-subject">{pgp.subjectOf(messages.map((m) => m.id)) ?? (thread.subject || t('common.noSubject'))}</h2>
          <div class="chips">
            {#if mail.multiAccount && account}
              <span class="chip"><span class="dot" style:background={account.color}></span>{account.label ?? account.email}</span>
            {/if}
            {#each labels as l (l!.id)}
              <span class="chip tag" style:--c={l!.color ?? 'var(--text-3)'}>{l!.name}</span>
            {/each}
            {#if messages.length > 1}<span class="chip">{t('reader.messageCount', { count: messages.length })}</span>{/if}
          </div>
          {#if d?.conversation && d.conversation.messageCount > 1}
            <!-- One message of a conversation (a list of messages one by one). -->
            <p class="of-conversation">
              {t('reader.oneOfConversation', { count: d.conversation.messageCount })}
              <button class="link" onclick={() => mail.openWindow(thread)}><PopOut size={13} />{t('reader.openConversation')}</button>
            </p>
          {/if}
        </div>

        {#if ui.settings.aiEnabled && messages.length > 0 && conversation != null}
          <AiSummary threadId={conversation} {messages} />
        {/if}

        <div class="messages">
          {#each drawn ? shown : [] as m, i (m.id)}
            {#if !showAll && i === 1 && hiddenCount > 0}
              <button class="more" onclick={() => (showAll = true)}>
                <span class="line"></span><span class="pill">{t('reader.moreMessages', { count: hiddenCount })}</span><span class="line"></span>
              </button>
            {/if}
            <div class="msg" data-message={m.id}>
              <MessageCard message={m} expanded={!!expanded[m.id]} ontoggle={() => (expanded[m.id] = !expanded[m.id])} />
            </div>
          {/each}
        </div>

        {#if inlineComposer}
          <div class="reply-box">
            <Composer state={inlineComposer} />
          </div>
        {:else if last && drawn}
          <div class="quick" class:long={(t('reader.reply') + t('reader.replyAll') + t('reader.forward')).length > 28}>
            <button class="qr" onclick={() => compose.reply(last.id, 'reply')}><Reply size={16} />{t('reader.reply')}</button>
            <button class="qr" onclick={() => compose.reply(last.id, 'replyAll')}><ReplyAll size={16} />{t('reader.replyAll')}</button>
            <button class="qr" onclick={() => compose.reply(last.id, 'forward', false)}><Forward size={16} />{t('reader.forward')}</button>
          </div>
        {/if}
      </div>
    </div>
    <LinkStatus />
    {#if ui.phone}<div class="thumbs"><OverflowBar actions={thumbs} most={Math.min(5, thumbs.length)} /></div>{/if}
  {:else if mail.detailLoading}
    <div class="scroll"><div class="inner"><div class="skeleton" style="width:60%;height:24px;margin:20px 0"></div><div class="skeleton" style="height:180px"></div></div></div>
  {:else}
    <div class="placeholder" data-tauri-drag-region>
      <p class="hint">{t('reader.emptyHint')}</p>
      <div class="keys">
        <span><kbd class="kbd">J</kbd><kbd class="kbd">K</kbd> {t('reader.keyHintNavigate')}</span>
        <span><kbd class="kbd">E</kbd> {t('reader.keyHintArchive')}</span>
        <span><kbd class="kbd">C</kbd> {t('reader.keyHintCompose')}</span>
        <span><kbd class="kbd">{t('keys.ctrl')}</kbd><kbd class="kbd">K</kbd> {t('reader.keyHintCommands')}</span>
      </div>
    </div>
  {/if}
</section>

{#if snoozeAt && thread}
  {@const id = thread.id}
  <SnoozeMenu x={snoozeAt.x} y={snoozeAt.y} onclose={() => (snoozeAt = null)} onpick={(ts) => { snoozeAt = null; mail.snooze(ts, [id]); }} />
{/if}
{#if remindAt && thread}
  {@const id = thread.id}
  <SnoozeMenu x={remindAt.x} y={remindAt.y} title={t('reader.followUpRemindTitle')} onclose={() => (remindAt = null)} onpick={(ts) => { remindAt = null; mail.followUpLater(ts, [id]); }} />
{/if}
{#if moveAt && thread}
  <MoveMenu x={moveAt.x} y={moveAt.y} ids={[thread.id]} labels={moveAt.labels} onclose={() => (moveAt = null)} />
{/if}

<style>
  .reader {
    position: relative;
    flex: 1;
    min-width: 0;
    min-height: 0;
    /* Messages lay themselves out by the width they get (MessageCard). */
    container-type: inline-size;
    display: flex;
    flex-direction: column;
    height: 100%;
    background: var(--bg);
  }
  /* Below the list: the rest of the window's height. */
  .reader.below {
    height: auto;
  }
  header {
    display: flex;
    align-items: center;
    gap: 2px;
    height: var(--header-h);
    padding: 0 12px;
    flex-shrink: 0;
  }
  .of-conversation {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    column-gap: 10px;
    margin: 10px 0 0;
    color: var(--text-3);
    font-size: var(--text-sm);
  }
  .of-conversation .link {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--accent-text);
    font-weight: 500;
  }
  .of-conversation .link:hover {
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .back {
    margin-right: 4px;
  }
  /* A labeled action: the one that matters most in this list (Not spam, Done). */
  .pill {
    flex-shrink: 0;
    height: 28px;
    margin-right: 2px;
  }
  .sep {
    flex-shrink: 0;
    width: 1px;
    height: 18px;
    margin: 0 6px;
    background: var(--border-strong);
  }
  .grow {
    flex: 1;
    align-self: stretch;
  }
  .star {
    color: var(--star);
  }
  .scroll {
    flex: 1;
    overflow-y: auto;
    /* The scrollbar's room is kept: messages are as wide with it as without it. */
    scrollbar-gutter: stable;
  }
  /* WebKit keeps none for scrollbars of our own (app.css). Without anything to scroll they don't show. */
  @supports selector(::-webkit-scrollbar) {
    .scroll {
      overflow-y: scroll;
    }
  }
  .scroll:focus-visible {
    outline: none;
  }
  .msg {
    scroll-margin-top: 8px;
  }
  .more {
    border-bottom: 1px solid var(--border);
  }
  .inner {
    max-width: 920px;
    margin: 0 auto;
    padding: 6px 28px 48px;
  }
  .subject-block {
    padding: 8px 2px 18px;
  }
  h2 {
    margin: 0;
    font-size: var(--text-xl);
    font-weight: 600;
    letter-spacing: -0.01em;
    line-height: 1.3;
  }
  /* The account, labels and number of messages: one quiet line under the subject. */
  .chips {
    display: flex;
    flex-wrap: wrap;
    column-gap: 14px;
    row-gap: 4px;
    margin-top: 6px;
  }
  .chips:empty {
    display: none;
  }
  .chips .chip {
    height: auto;
    padding: 0;
    gap: 6px;
    background: none;
    font-size: var(--text-sm);
    font-weight: 400;
    color: var(--text-3);
  }
  .chip .dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
  }
  /* Not .label: that is the global class of a form field's caption, with a margin below. */
  .chip.tag::before {
    content: '';
    width: 7px;
    height: 7px;
    border-radius: 2px;
    background: var(--c);
  }
  /* The messages, one under another, parted by hairlines. */
  .messages {
    display: flex;
    flex-direction: column;
    border-top: 1px solid var(--border);
  }
  .msg {
    border-bottom: 1px solid var(--border);
  }
  .more {
    display: flex;
    align-items: center;
    gap: 12px;
    height: 36px;
  }
  .more .line {
    flex: 1;
    height: 1px;
    background: var(--border);
  }
  .more .pill {
    font-size: var(--text-sm);
    font-weight: 500;
    color: var(--text-2);
    padding: 3px 10px;
    border-radius: var(--r);
    box-shadow: inset 0 0 0 1px var(--border-strong);
    background: var(--bg);
  }
  .more:hover .pill {
    color: var(--text);
    background: var(--bg-hover);
  }
  .reply-box {
    margin-top: 14px;
  }
  .quick {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 18px;
  }
  .qr {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 30px;
    padding: 0 12px;
    border-radius: var(--r);
    font-weight: 500;
    color: var(--text-2);
    background: var(--bg);
    box-shadow: inset 0 0 0 1px var(--border-strong);
    transition: background var(--dur-fast), color var(--dur-fast);
  }
  .qr:hover {
    color: var(--text);
    background: var(--bg-hover);
  }
  .placeholder {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    color: var(--text-3);
    padding-bottom: 60px;
  }
  .hint {
    margin: 0;
    font-size: var(--text-md);
  }
  .keys {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: 16px;
    margin-top: 6px;
    font-size: var(--text-sm);
  }
  .keys span {
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
</style>
