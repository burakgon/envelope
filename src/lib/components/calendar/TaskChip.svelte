<script lang="ts">
  import type { Task } from '../../api';
  import { cal } from '../../stores/calendar.svelte';
  import { listName, tasks } from '../../stores/tasks.svelte';
  import { ui } from '../../stores/ui.svelte';
  import { t } from '../../i18n';
  import { dueSpan, dueState } from '../../utils/due';
  import { timeOf } from '../../utils/format';
  import TaskCheck from '../tasks/TaskCheck.svelte';

  let {
    task,
    variant,
    compact = false,
    ondown,
    ondrag,
  }: {
    task: Task;
    variant: 'month' | 'lane' | 'agenda' | 'grid';
    /** Among the hours, without room for a second line. */
    compact?: boolean;
    /** Pressed with a mouse: the calendar moves it, or opens it when it stays where it is. */
    ondown?: (e: PointerEvent) => void;
    /** Picked up with a mouse, to be dropped on another day. */
    ondrag?: () => void;
  } = $props();

  const list = $derived(tasks.listById.get(task.listId));
  const color = $derived(list?.color ?? 'var(--text-3)');
  const done = $derived(tasks.completing.has(task.id));
  const late = $derived(dueState(task, tasks.now) === 'overdue');
  const time = $derived(task.dueAt != null ? timeOf(task.dueAt) : null);
  const label = $derived(`${task.title}${list ? ` · ${listName(list)}` : ''} — ${t('tasks.calendar.open')}`);

  /** The press was handed to the calendar, and so is the click that ends it. */
  let taken = false;
  function press(e: PointerEvent) {
    taken = !!ondown && e.pointerType === 'mouse' && e.button === 0;
    if (taken) ondown!(e);
  }
</script>

<!-- The circle completes the task; the rest opens it in Tasks. -->
<div class="tchip {variant}" class:compact class:done style:--c={color}>
  <TaskCheck checked={done} {color} size={variant === 'agenda' ? 18 : 13} label={t('tasks.row.complete', { title: task.title })} onclick={() => cal.completeTask(task)} />
  <button
    class="open"
    title={label}
    aria-label={label}
    draggable={!!ondrag && !ui.touch}
    ondragstart={ondrag}
    onpointerdown={press}
    onclick={(e) => {
      if (!taken || e.detail === 0) tasks.reveal(task.id);
    }}
  >
    {#if variant === 'agenda'}
      <span class="when" class:late>{dueSpan(task) || t('tasks.calendar.due')}</span>
      <span class="title">{task.title}</span>
      {#if list}<span class="list"><span class="dot"></span>{listName(list)}</span>{/if}
    {:else if variant === 'grid'}
      <span class="title">{task.title}{#if compact}<span class="t" class:late>{time}</span>{/if}</span>
      {#if !compact}<span class="t" class:late>{dueSpan(task)}</span>{/if}
    {:else}
      {#if time}<span class="t" class:late>{time}</span>{/if}
      <span class="title">{task.title}</span>
    {/if}
  </button>
</div>

<style>
  .tchip {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    color: var(--text);
    transition: background var(--dur-fast), opacity var(--dur-slow);
  }
  .open {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: inherit;
    align-self: stretch;
    text-align: left;
  }
  .tchip :global(.check) {
    margin-top: 0;
  }
  .title {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    background: linear-gradient(currentColor, currentColor) no-repeat 0 55% / 0 1px;
    transition: background-size 260ms var(--ease-out) 90ms, color var(--dur-slow);
  }
  .done .title {
    color: var(--text-3);
    background-size: 100% 1px;
  }
  .t,
  .when {
    flex-shrink: 0;
    color: var(--text-3);
    font-variant-numeric: tabular-nums;
  }
  .late {
    color: var(--red);
  }
  .month {
    height: 21px;
    padding: 0 6px 0 5px;
    border-radius: var(--r);
    font-size: var(--text-xs);
  }
  .month:hover,
  .agenda:hover {
    background: var(--bg-hover);
  }
  .lane {
    height: 23px;
    padding: 0 8px 0 6px;
    border-radius: var(--r);
    font-size: var(--text-sm);
    font-weight: 500;
    background: var(--bg-elevated);
    box-shadow: inset 0 0 0 1px color-mix(in oklab, var(--c) 40%, var(--border));
  }
  .lane:hover {
    background: color-mix(in oklab, var(--c) 10%, var(--bg-elevated));
  }
  /* Among the hours: as tall as it takes, with the look of the tasks above them. */
  .grid {
    height: 100%;
    align-items: flex-start;
    padding: 0 7px 0 5px;
    border-radius: var(--r-sm);
    font-size: var(--text-sm);
    line-height: 1.3;
    overflow: hidden;
    user-select: none;
    background: var(--bg-elevated);
    box-shadow: inset 0 0 0 1px color-mix(in oklab, var(--c) 45%, var(--border));
  }
  .grid:hover {
    background: color-mix(in oklab, var(--c) 10%, var(--bg-elevated));
  }
  .grid :global(.check) {
    margin-top: 5px;
  }
  .grid .open {
    flex-direction: column;
    align-items: stretch;
    gap: 0;
    padding-top: 3px;
    cursor: grab;
  }
  .grid .title {
    font-weight: 500;
  }
  .grid .t {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-xs);
  }
  .grid.compact {
    align-items: center;
    font-size: var(--text-xs);
  }
  .grid.compact :global(.check) {
    margin-top: 0;
  }
  .grid.compact .open {
    justify-content: center;
    padding-top: 0;
  }
  .grid.compact .t {
    margin-left: 5px;
  }
  /* The circle sits where an event's color bar is, so the times line up. */
  .agenda {
    gap: 12px;
    min-height: 38px;
    padding: 0 10px 0 3px;
    border-radius: var(--r-lg);
  }
  .agenda :global(.check) {
    margin-right: -7px;
  }
  .agenda .when {
    width: 140px;
    font-size: var(--text-sm);
  }
  .agenda .title {
    flex: 1;
    font-weight: 600;
  }
  .list {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    flex-shrink: 0;
    font-size: var(--text-sm);
    color: var(--text-3);
  }
  .dot {
    width: 7px;
    height: 7px;
    border-radius: var(--r-xs);
    background: var(--c);
  }
</style>
