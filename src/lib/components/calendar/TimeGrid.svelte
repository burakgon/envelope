<script lang="ts">
  import { onMount } from 'svelte';
  import type { Occurrence, Task } from '../../api';
  import { cal, DAY, addDays, sameDay, span, startOfDay } from '../../stores/calendar.svelte';
  import { tasks } from '../../stores/tasks.svelte';
  import { ui } from '../../stores/ui.svelte';
  import { t } from '../../i18n';
  import { dateFormat, timeOf } from '../../utils/format';
  import { atTime, dayDate, dayKey, dueDay, dueEnd } from '../../utils/due';
  import { isZone, localZone, offsetMinutes, zoneName } from '../../utils/timezone';
  import { Info, X } from '../../icons';
  import EventChip from './EventChip.svelte';
  import TaskChip from './TaskChip.svelte';

  let { days, onopen }: { days: Date[]; onopen: (o: Occurrence, rect: DOMRect) => void } = $props();

  const HOUR = 52;
  const SNAP = 15;
  const pxPerMin = HOUR / 60;

  let scroller: HTMLDivElement | undefined = $state();
  let cols: HTMLDivElement | undefined = $state();
  let now = $state(Date.now());

  const dayStarts = $derived(days.map((d) => startOfDay(d).getTime()));
  const rangeStart = $derived(dayStarts[0]);
  const rangeEnd = $derived(addDays(days[days.length - 1], 1).getTime());

  // All-day and multi-day events go into the lane above the grid, and tasks that are due on a day.
  type LaneItem = ({ o: Occurrence; task?: undefined } | { task: Task; o?: undefined }) & { first: number; last: number };
  const laneItems = $derived.by(() => {
    const items: LaneItem[] = cal.occurrences
      .filter((o) => {
        const s = span(o);
        return (o.allDay || s.end - s.start >= DAY) && s.end > rangeStart && s.start < rangeEnd;
      })
      .map((o) => {
        const s = span(o);
        const first = Math.max(0, dayStarts.findIndex((d) => d + DAY > s.start));
        let last = dayStarts.findIndex((d) => d >= s.end) - 1;
        if (last < 0) last = days.length - 1;
        return { o, first, last: Math.max(first, last) };
      })
      .sort((a, b) => a.first - b.first || b.last - b.first - (a.last - a.first));
    for (const task of cal.dueTasks) {
      const key = task.dueAt == null ? dueDay(task) : null;
      const day = key ? dayStarts.indexOf(dayDate(key).getTime()) : -1;
      if (day >= 0) items.push({ task, first: day, last: day });
    }
    const rows: number[][] = [];
    const placed: (LaneItem & { row: number })[] = [];
    for (const it of items) {
      let row = rows.findIndex((r) => r.every((c) => c < it.first || c > it.last));
      if (row < 0) {
        rows.push([]);
        row = rows.length - 1;
      }
      for (let c = it.first; c <= it.last; c++) rows[row].push(c);
      placed.push({ ...it, row });
    }
    return { placed, rows: rows.length };
  });
  /** Tasks of Google are here without a time, which may well have one there. */
  const noTime = $derived(laneItems.placed.some((p) => p.task && tasks.listById.get(p.task.listId)?.kind === 'google'));
  // A day column has room for more of them than a week's.
  const laneMax = $derived(days.length === 1 ? (ui.phone ? 50 : 8) : 4);
  /** How tall a row of the lane is: as a finger needs it on a phone's day, where the lane scrolls. */
  const LANE = $derived(ui.phone && days.length === 1 ? 47 : 26);
  /** Rows shown; when some do not fit, the last row says how many more each day has. */
  const laneShown = $derived(laneItems.rows > laneMax ? laneMax - 1 : laneMax);
  const laneMore = $derived(days.map((_, i) => laneItems.placed.filter((p) => p.row >= laneShown && p.first <= i && i <= p.last).length));

  /** What has a time of day: an event, or a task. */
  type Timed = { key: string; start: number; end: number; locked: boolean } & ({ o: Occurrence; task?: undefined } | { task: Task; o?: undefined });

  const isLocked = (task: Task) => !!tasks.listById.get(task.listId)?.readOnly;
  const timed = $derived.by((): Timed[] => {
    const items: Timed[] = [];
    for (const o of cal.occurrences) {
      if (!o.allDay && o.end - o.start < DAY) items.push({ key: o.key, start: o.start, end: o.end, locked: o.readOnly, o });
    }
    for (const task of cal.dueTasks) {
      const start = task.dueAt;
      if (start != null) items.push({ key: `task-${task.id}`, start, end: dueEnd({ ...task, dueAt: start }), locked: isLocked(task), task });
    }
    return items;
  });

  interface Placed {
    it: Timed;
    top: number;
    height: number;
    col: number;
    cols: number;
  }

  function layoutDay(dayStart: number): Placed[] {
    const dayEnd = dayStart + DAY;
    const evs = timed
      .filter((it) => it.end > dayStart && it.start < dayEnd)
      .map((it) => ({ it, s: Math.max(it.start, dayStart), e: Math.min(Math.max(it.end, it.start + 15 * 60_000), dayEnd) }))
      .sort((a, b) => a.s - b.s || b.e - a.e);
    const out: Placed[] = [];
    let cluster: { item: (typeof evs)[number]; col: number }[] = [];
    let columns: number[] = [];
    let clusterEnd = 0;
    const flush = () => {
      for (const c of cluster) {
        out.push({
          it: c.item.it,
          top: ((c.item.s - dayStart) / 60_000) * pxPerMin,
          height: Math.max(20, ((c.item.e - c.item.s) / 60_000) * pxPerMin - 2),
          col: c.col,
          cols: columns.length,
        });
      }
      cluster = [];
      columns = [];
    };
    for (const it of evs) {
      if (cluster.length && it.s >= clusterEnd) flush();
      let col = columns.findIndex((end) => end <= it.s);
      if (col < 0) {
        columns.push(it.e);
        col = columns.length - 1;
      } else columns[col] = it.e;
      cluster.push({ item: it, col });
      clusterEnd = Math.max(clusterEnd, it.e);
    }
    flush();
    return out;
  }

  const laidOut = $derived(dayStarts.map((d) => layoutDay(d)));

  onMount(() => {
    const first = timed.map((it) => new Date(it.start).getHours());
    const todayVisible = dayStarts.some((d) => sameDay(d, Date.now()));
    const h = todayVisible ? Math.max(0, new Date().getHours() - 2) : Math.min(8, ...first, 8);
    if (scroller) scroller.scrollTop = h * HOUR;
    const timer = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(timer);
  });

  $effect(() => {
    const at = cal.showAt;
    if (at == null) return;
    // Once its day is laid out, with the hour before it above.
    const frame = requestAnimationFrame(() => {
      if (scroller) scroller.scrollTop = Math.max(0, new Date(at).getHours() - 1) * HOUR;
      cal.showAt = null;
    });
    return () => cancelAnimationFrame(frame);
  });

  // ----- pointer interactions -----------------------------------------------------

  type Drag =
    | { kind: 'create'; day: number; a: number; b: number }
    | { kind: 'move'; it: Timed; from: number; day: number; fromY: number; minutes: number; moved: boolean; toLane: boolean; rect: DOMRect }
    | { kind: 'resize'; it: Timed; fromY: number; minutes: number }
    /** A task of the lane, on its way to another day or, with `at` (minutes after midnight), to an hour. */
    | { kind: 'place'; task: Task; from: number; day: number; at: number | null; moved: boolean };
  let drag = $state<Drag | null>(null);
  /** The day whose lane the task being moved would go to. */
  const laneTarget = $derived(
    drag?.kind === 'move' && drag.moved && drag.toLane ? drag.day : drag?.kind === 'place' && drag.moved && drag.at == null ? drag.day : null,
  );
  const laneRows = $derived(Math.max(laneTarget != null ? 1 : 0, Math.min(laneItems.rows, laneMax)));

  /** Above the hours, where the tasks of a whole day are. */
  const overLane = (clientY: number) => !!scroller && clientY < scroller.getBoundingClientRect().top;

  /** How far down in the day the pointer is, in pixels, however far that is scrolled. */
  const inHours = (clientY: number) => clientY - cols!.getBoundingClientRect().top;

  function minutesAt(clientY: number): number {
    return Math.max(0, Math.min(24 * 60, Math.round(inHours(clientY) / pxPerMin / SNAP) * SNAP));
  }

  function dayAt(clientX: number): number {
    const r = cols!.getBoundingClientRect();
    const w = r.width / days.length;
    return Math.max(0, Math.min(days.length - 1, Math.floor((clientX - r.left) / w)));
  }

  /**
   * With a finger the grid scrolls: a tap on a free half hour marks it, a second one there writes the
   * event; a tap on an event opens it. Moving and stretching are for the mouse.
   */
  let touched = false;
  let slot = $state<{ day: number; at: number } | null>(null);
  $effect(() => {
    void rangeStart;
    slot = null;
  });
  function onGridTap(e: MouseEvent, day: number) {
    if (!touched) return;
    const at = Math.min(23.5 * 60, Math.floor(minutesAt(e.clientY) / 30) * 30);
    slot = slot ? null : { day, at };
  }
  function takeSlot() {
    if (!slot) return;
    const from = dayStarts[slot.day] + slot.at * 60_000;
    slot = null;
    cal.newEvent(from, from + 60 * 60_000);
  }

  type At = Pick<PointerEvent, 'clientX' | 'clientY'>;
  /** Where the mouse was pressed, and where it is once it went far enough to move something rather than to open it. */
  let pressed: At | null = null;
  let held: At | null = null;
  function take(e: PointerEvent, what: Drag) {
    pressed = { clientX: e.clientX, clientY: e.clientY };
    held = null;
    drag = what;
    cols?.setPointerCapture(e.pointerId);
  }

  function onGridDown(e: PointerEvent, day: number) {
    touched = e.pointerType !== 'mouse';
    if (touched || e.button !== 0 || (e.target as HTMLElement).closest('.ev')) return;
    const m = minutesAt(e.clientY);
    take(e, { kind: 'create', day, a: m, b: m + 30 });
  }

  function onItemDown(e: PointerEvent, it: Timed, resize = false) {
    touched = e.pointerType !== 'mouse';
    if (touched || e.button !== 0 || (resize && it.locked)) return;
    e.stopPropagation();
    const fromY = inHours(e.clientY);
    const day = dayAt(e.clientX);
    const rect = (e.currentTarget as HTMLElement).closest('.ev')!.getBoundingClientRect();
    take(e, resize ? { kind: 'resize', it, fromY, minutes: 0 } : { kind: 'move', it, from: day, day, fromY, minutes: 0, moved: false, toLane: false, rect });
  }

  function onLaneTaskDown(e: PointerEvent, task: Task, day: number) {
    touched = false;
    take(e, { kind: 'place', task, from: day, day, at: null, moved: false });
  }

  const dragging = $derived(drag !== null);
  // Held close to the edge of what is shown, it makes the day scroll on. What only passes there does not, and it
  // takes longer where it was taken or came in from the tasks above: whoever aims there wants what is shown.
  $effect(() => {
    if (!dragging) return;
    const EDGE = 36;
    let side = 0;
    let since = 0;
    let last = 0;
    let inside = false;
    let frame = requestAnimationFrame(function scroll(time) {
      frame = requestAnimationFrame(scroll);
      const passed = Math.min(50, time - last);
      last = time;
      if (!held || !drag || !scroller || ('moved' in drag && !drag.moved)) return; // not what is locked
      const y = held.clientY;
      const { top, bottom } = scroller.getBoundingClientRect();
      const forLane = drag.kind === 'place' || (drag.kind === 'move' && !!drag.it.task);
      const past = Math.max(0, y - (bottom - EDGE)) || (forLane && y < top ? 0 : Math.min(0, y - (top + EDGE)));
      if (Math.sign(past) !== side) {
        side = Math.sign(past);
        since = time;
      }
      if (!past) return void (inside ||= y >= top);
      if (time - since < (inside ? 250 : 800)) return;
      const before = scroller.scrollTop;
      scroller.scrollTop += side * Math.max(1, (Math.min(420, Math.abs(past) * 14) * passed) / 1000);
      if (scroller.scrollTop !== before) follow(held);
    });
    return () => cancelAnimationFrame(frame);
  });

  function onMove(e: PointerEvent) {
    if (!drag || !pressed) return;
    if (!held && Math.hypot(e.clientX - pressed.clientX, e.clientY - pressed.clientY) < 5) return;
    held = { clientX: e.clientX, clientY: e.clientY };
    follow(held);
  }

  function follow(e: At) {
    if (!drag) return;
    if (drag.kind === 'create') {
      const m = minutesAt(e.clientY);
      drag.b = m === drag.a ? drag.a + SNAP : m;
    } else if (drag.kind === 'move') {
      if (drag.it.locked) return;
      drag.moved = true;
      drag.minutes = Math.round((inHours(e.clientY) - drag.fromY) / pxPerMin / SNAP) * SNAP;
      drag.day = dayAt(e.clientX);
      drag.toLane = !!drag.it.task && overLane(e.clientY);
    } else if (drag.kind === 'place') {
      if (isLocked(drag.task)) return;
      drag.moved = true;
      drag.day = dayAt(e.clientX);
      drag.at = overLane(e.clientY) ? null : Math.min(24 * 60 - SNAP, minutesAt(e.clientY));
    } else {
      drag.minutes = Math.round((inHours(e.clientY) - drag.fromY) / pxPerMin / SNAP) * SNAP;
    }
  }

  function onUp() {
    const d = drag;
    drag = null;
    if (!d) return;
    if (d.kind === 'create') {
      const [a, b] = d.a <= d.b ? [d.a, d.b] : [d.b, d.a];
      const base = dayStarts[d.day];
      cal.newEvent(base + a * 60_000, base + Math.max(b, a + SNAP) * 60_000);
    } else if (d.kind === 'move') {
      const { o, task } = d.it;
      if (!d.moved) return void (task ? tasks.reveal(task.id) : onopen(o, d.rect));
      const { start, end } = moved(d);
      if (o) cal.move(o, start, end);
      else if (d.toLane) cal.moveTask(task, { dueDate: dayKey(dayStarts[d.day]), dueAt: null });
      else if (start !== task.dueAt) cal.moveTask(task, { dueAt: start });
    } else if (d.kind === 'place') {
      if (!d.moved) return void tasks.reveal(d.task.id);
      const day = dayKey(dayStarts[d.day]);
      if (d.at != null) cal.moveTask(d.task, { dueAt: atTime(day, d.at) });
      else if (d.day !== d.from) cal.moveTask(d.task, { dueDate: day, dueAt: null });
    } else {
      const { o, task, start } = d.it;
      const { end } = resized(d);
      if (end === d.it.end) return;
      if (o) cal.move(o, start, end);
      else cal.moveTask(task, { minutes: Math.round((end - start) / 60_000) });
    }
  }

  /** The time that what is being moved would get, and the one of what is being stretched. */
  function moved(d: Extract<Drag, { kind: 'move' }>): { start: number; end: number } {
    const start = addDays(d.it.start + d.minutes * 60_000, d.day - d.from).getTime();
    return { start, end: start + (d.it.end - d.it.start) };
  }
  function resized(d: Extract<Drag, { kind: 'resize' }>): { start: number; end: number } {
    return { start: d.it.start, end: Math.max(d.it.start + SNAP * 60_000, d.it.end + d.minutes * 60_000) };
  }

  /** Where something is drawn, and what is drawn there: while it is dragged, as it would be. */
  function preview(p: Placed, dayIndex: number): { top: number; height: number; day: number; o?: Occurrence; task?: Task } {
    const d = drag;
    const { o, task } = p.it;
    const as = (at: { start: number; end: number }) =>
      o ? { o: { ...o, ...at } } : { task: { ...task, dueAt: at.start, minutes: task.minutes == null && at.end === dueEnd({ ...task, dueAt: at.start }) ? null : Math.round((at.end - at.start) / 60_000) } };
    if (d && d.kind === 'move' && d.moved && d.it.key === p.it.key) {
      return { top: p.top + d.minutes * pxPerMin, height: p.height, day: dayIndex + d.day - d.from, ...as(moved(d)) };
    }
    if (d && d.kind === 'resize' && d.it.key === p.it.key) {
      return { top: p.top, height: Math.max(SNAP * pxPerMin, p.height + d.minutes * pxPerMin), day: dayIndex, ...as(resized(d)) };
    }
    return { top: p.top, height: p.height, day: dayIndex, o, task };
  }

  const hours = Array.from({ length: 24 }, (_, i) => i);
  const fmtHour = (h: number) => dateFormat({ hour: 'numeric' }).format(new Date(2000, 0, 1, h));
  const fmtTime = (m: number) => timeOf(new Date(2000, 0, 1, Math.floor(m / 60), m % 60));

  // A second column of hours for another zone (Settings → Calendar), read on the first day shown.
  const here = localZone();
  const second = $derived(ui.settings.showSecondTimeZone && isZone(ui.settings.secondTimeZone) ? ui.settings.secondTimeZone : null);
  const secondHours = $derived.by(() => {
    if (!second) return [];
    const first = days[0];
    const at = (h: number) => new Date(first.getFullYear(), first.getMonth(), first.getDate(), h).getTime();
    // Zones half an hour or so apart say the minutes too.
    const minutes = (offsetMinutes(at(12), second) - offsetMinutes(at(12), here)) % 60 !== 0;
    const format = dateFormat({ hour: 'numeric', ...(minutes ? { minute: '2-digit' } : {}), timeZone: second });
    return hours.map((h) => format.format(at(h)));
  });
</script>

<svelte:window onkeydown={(e) => {
  // Escape leaves everything where it was.
  if (e.key === 'Escape') drag = null;
}} />

<div class="grid-wrap" class:zones={!!second} class:many={days.length > 1} style:--n={days.length}>
  <div class="head">
    <div class="gutter">
      {#if second}
        <div class="zone-labels">
          <span class="zone-label" title={second}>{zoneName(second, 'short', days[0].getTime())}</span>
          <span class="zone-label" title={here}>{zoneName(here, 'short', days[0].getTime())}</span>
        </div>
      {/if}
    </div>
    {#each days as d, i (i)}
      {@const today = sameDay(d, now)}
      <button class="dayhead" class:today onclick={() => cal.openDay(d.getTime())}>
        <span class="dow">{dateFormat({ weekday: 'short' }).format(d)}</span>
        <span class="num">{d.getDate()}</span>
      </button>
    {/each}
  </div>

  {#if laneRows > 0}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div
      class="lane"
      style:height="{laneRows * LANE + 6}px"
      onclick={(e) => {
        // On a phone the days of a week are too narrow for what is in them: a tap opens the day.
        if (ui.phone && days.length > 1) cal.openDay(dayStarts[dayAt(e.clientX)]);
      }}>
      <div class="gutter lane-label" title={t('calendar.timeGrid.allDay')}>{t('calendar.timeGrid.allDay')}</div>
      <div class="lane-body">
        {#each laneItems.placed.filter((p) => p.row < laneShown) as p (p.o ? p.o.key : `task-${p.task.id}`)}
          {#if p.task}
            {@const task = p.task}
            <div
              class="lane-task"
              class:leaving={drag?.kind === 'place' && drag.moved && drag.task.id === task.id}
              style:left="calc({p.first} * 100% / var(--n) + 2px)"
              style:width="calc(100% / var(--n) - 4px)"
              style:top="{p.row * LANE + 3}px"
            >
              <TaskChip {task} variant="lane" ondown={(e) => onLaneTaskDown(e, task, p.first)} />
            </div>
          {:else}
            {@const o = p.o}
            <button
              class="lane-ev"
              style:left="calc({p.first} * 100% / var(--n) + 2px)"
              style:width="calc({p.last - p.first + 1} * 100% / var(--n) - 4px)"
              style:top="{p.row * LANE + 3}px"
              style:--c={o.color}
              onclick={(e) => onopen(o, (e.currentTarget as HTMLElement).getBoundingClientRect())}
            >
              {o.title}
            </button>
          {/if}
        {/each}
        {#each laneMore as more, i (i)}
          {#if more > 0}
            {@const label = t('calendar.monthGrid.more', { count: more })}
            <button
              class="lane-more"
              style:left="calc({i} * 100% / var(--n) + 2px)"
              style:width="calc(100% / var(--n) - 4px)"
              style:top="{laneShown * LANE + 3}px"
              title={label}
              onclick={() => cal.openDay(days[i].getTime())}>{label}</button>
          {/if}
        {/each}
        {#if laneTarget != null}
          <div class="lane-target" style:left="calc({laneTarget} * 100% / var(--n) + 2px)" style:width="calc(100% / var(--n) - 4px)"></div>
        {/if}
      </div>
    </div>
  {/if}

  {#if noTime && ui.settings.taskTimeTip}
    <div class="tip" role="note">
      <Info size={14} />
      <span>{t(ui.touch ? 'calendar.timeGrid.googleTasksTouch' : 'calendar.timeGrid.googleTasks')}</span>
      <button class="icon-btn sm" title={t('toasts.dismiss')} aria-label={t('toasts.dismiss')} onclick={() => ui.set('taskTimeTip', false)}><X size={13} /></button>
    </div>
  {/if}

  <div class="scroll" bind:this={scroller}>
    <div class="body" style:height="{24 * HOUR}px">
      <div class="gutter hours">
        {#each hours as h (h)}
          {#if second}<div class="hour-label second" style:top="{h * HOUR}px">{h === 0 ? '' : secondHours[h]}</div>{/if}
          <div class="hour-label" style:top="{h * HOUR}px">{h === 0 ? '' : fmtHour(h)}</div>
        {/each}
      </div>
      <div class="cols" bind:this={cols} onpointermove={onMove} onpointerup={onUp} onpointercancel={() => (drag = null)} role="grid" tabindex="-1">
        {#each hours as h (h)}
          <div class="hline" style:top="{h * HOUR}px"></div>
          <div class="hline half" style:top="{h * HOUR + HOUR / 2}px"></div>
        {/each}
        {#each days as d, i (i)}
          {@const today = sameDay(d, now)}
          <div
            class="col"
            class:today
            class:weekend={d.getDay() === 0 || d.getDay() === 6}
            style:left="calc({i} * 100% / var(--n))"
            onpointerdown={(e) => onGridDown(e, i)}
            onclick={(e) => onGridTap(e, i)}
            onkeydown={() => {}}
            role="gridcell"
            tabindex="-1"
          ></div>
          {#if today}
            {@const mins = (now - startOfDay(now).getTime()) / 60_000}
            <div class="now" style:left="calc({i} * 100% / var(--n))" style:top="{mins * pxPerMin}px"><span></span></div>
          {/if}
        {/each}
        {#if slot}
          <button
            class="slot"
            style:left="calc({slot.day} * 100% / var(--n) + 2px)"
            style:width="calc(100% / var(--n) - 6px)"
            style:top="{slot.at * pxPerMin}px"
            style:height="{HOUR - 2}px"
            aria-label={t('sidebar.newEvent')}
            onclick={takeSlot}>+{#if days.length === 1} {fmtTime(slot.at)}{/if}</button>
        {/if}
        {#each laidOut as dayItems, i (i)}
          {#each dayItems as p (p.it.key)}
            {@const pv = preview(p, i)}
            {@const held = (drag?.kind === 'move' || drag?.kind === 'resize') && drag.it.key === p.it.key}
            <div
              class="ev"
              class:dragging={held}
              class:leaving={held && drag?.kind === 'move' && drag.toLane}
              style:left="calc({pv.day} * 100% / var(--n) + {p.col} * (100% / var(--n) - 8px) / {p.cols} + 2px)"
              style:width="calc((100% / var(--n) - 8px) / {p.cols} - 2px + {p.col === p.cols - 1 ? 4 : 0}px)"
              style:top="{pv.top}px"
              style:height="{pv.height}px"
              role="presentation"
              onclick={(e) => touched && p.it.o && onopen(p.it.o, e.currentTarget.getBoundingClientRect())}
            >
              {#if pv.o}
                <EventChip occurrence={pv.o} compact={pv.height < 34} onpointerdown={(e) => onItemDown(e, p.it)} />
              {:else if pv.task}
                <TaskChip task={pv.task} variant="grid" compact={pv.height < 34} ondown={(e) => onItemDown(e, p.it)} />
              {/if}
              {#if !p.it.locked}
                <div class="resize" role="separator" aria-orientation="horizontal" onpointerdown={(e) => onItemDown(e, p.it, true)}></div>
              {/if}
            </div>
          {/each}
        {/each}
        {#if drag?.kind === 'place' && drag.moved && drag.at != null}
          {@const dueAt = atTime(dayKey(dayStarts[drag.day]), drag.at)}
          {@const height = ((dueEnd({ ...drag.task, dueAt }) - dueAt) / 60_000) * pxPerMin - 2}
          <div
            class="ev dragging"
            style:left="calc({drag.day} * 100% / var(--n) + 2px)"
            style:width="calc(100% / var(--n) - 6px)"
            style:top="{drag.at * pxPerMin}px"
            style:height="{height}px"
          >
            <TaskChip task={{ ...drag.task, dueAt }} variant="grid" compact={height < 34} />
          </div>
        {/if}
        {#if drag?.kind === 'create'}
          {@const a = Math.min(drag.a, drag.b)}
          {@const b = Math.max(drag.a, drag.b)}
          <div class="selection" style:left="calc({drag.day} * 100% / var(--n) + 2px)" style:top="{a * pxPerMin}px" style:height="{Math.max(SNAP, b - a) * pxPerMin}px">
            <span>{t('calendar.event.timeRange', { start: fmtTime(a), end: fmtTime(Math.max(b, a + SNAP)) })}</span>
          </div>
        {/if}
      </div>
    </div>
  </div>
</div>

<style>
  .grid-wrap {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    --gutter: 58px;
  }
  /* The second zone's hours left of this computer's. */
  .grid-wrap.zones {
    --gutter: 108px;
  }
  .zone-labels {
    display: flex;
    height: 100%;
    align-items: flex-end;
    padding-bottom: 8px;
  }
  .zone-label {
    min-width: 0;
    font-size: var(--text-xs);
    font-weight: 600;
    color: var(--text-3);
    text-align: right;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .zone-label:first-child {
    width: 50px;
    padding-right: 8px;
  }
  .zone-label:last-child {
    width: 58px;
    padding-right: 10px;
  }
  .head {
    display: flex;
    border-bottom: 1px solid var(--border);
    padding-right: 10px;
  }
  .gutter {
    width: var(--gutter);
    flex-shrink: 0;
  }
  .dayhead {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 2px;
    padding: 6px 0 8px;
    color: var(--text-2);
  }
  .dow {
    max-width: 100%;
    font-size: var(--text-xs);
    font-weight: 600;
    color: var(--text-3);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .num {
    width: 32px;
    height: 32px;
    display: grid;
    place-items: center;
    border-radius: 50%;
    font-size: 18px;
    font-weight: 600;
    color: var(--text);
    transition: background var(--dur-fast);
  }
  .dayhead:hover .num {
    background: var(--bg-hover);
  }
  .dayhead.today .num {
    background: var(--accent-solid);
    color: var(--accent-fg);
  }
  .dayhead.today .dow {
    color: var(--accent-text);
  }
  .lane {
    display: flex;
    border-bottom: 1px solid var(--border);
    padding-right: 10px;
    flex-shrink: 0;
  }
  .lane-label {
    font-size: var(--text-xs);
    line-height: 1.2;
    color: var(--text-3);
    text-align: right;
    padding: 6px 8px 0 0;
    overflow: hidden;
    overflow-wrap: break-word;
    hyphens: auto;
  }
  .lane-body {
    position: relative;
    flex: 1;
  }
  .lane-ev {
    position: absolute;
    height: 23px;
    padding: 0 8px;
    border-radius: var(--r);
    text-align: left;
    font-size: var(--text-sm);
    font-weight: 600;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    color: color-mix(in oklab, var(--c) 55%, var(--text));
    background: color-mix(in oklab, var(--c) 18%, var(--bg));
    border-left: 3px solid var(--c);
  }
  .lane-ev:hover {
    background: color-mix(in oklab, var(--c) 26%, var(--bg));
  }
  .lane-task {
    position: absolute;
  }
  .lane-task.leaving,
  .ev.leaving {
    opacity: 0.4;
  }
  /* The day a task being dragged goes to, without a time. */
  .lane-target {
    position: absolute;
    top: 3px;
    bottom: 3px;
    border-radius: var(--r);
    background: var(--accent-soft);
    box-shadow: inset 0 0 0 1.5px var(--accent);
    pointer-events: none;
  }
  .lane-more {
    position: absolute;
    height: 23px;
    padding: 0 8px;
    border-radius: var(--r);
    text-align: left;
    font-size: var(--text-xs);
    font-weight: 600;
    color: var(--text-3);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .lane-more:hover {
    color: var(--text);
    background: var(--bg-hover);
  }
  .tip {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
    padding: 5px 10px 5px 14px;
    border-bottom: 1px solid var(--border);
    font-size: var(--text-sm);
    color: var(--text-2);
    background: var(--bg-sunken);
  }
  .tip > :global(svg) {
    flex-shrink: 0;
    color: var(--text-3);
  }
  .tip span {
    flex: 1;
    min-width: 0;
  }
  .scroll {
    flex: 1;
    overflow-y: auto;
    overflow-x: hidden;
  }
  .body {
    position: relative;
    display: flex;
  }
  .hours {
    position: relative;
  }
  .hour-label {
    position: absolute;
    right: 10px;
    transform: translateY(-7px);
    font-size: var(--text-xs);
    color: var(--text-3);
    font-variant-numeric: tabular-nums;
  }
  .hour-label.second {
    right: 66px;
  }
  .cols {
    position: relative;
    flex: 1;
    margin-right: 10px;
    touch-action: none;
  }
  .hline {
    position: absolute;
    left: 0;
    right: 0;
    border-top: 1px solid var(--border);
    pointer-events: none;
  }
  .hline.half {
    border-top-style: dashed;
    opacity: 0.45;
  }
  .col {
    position: absolute;
    top: 0;
    bottom: 0;
    width: calc(100% / var(--n));
    border-left: 1px solid var(--border);
  }
  .col.weekend {
    background: color-mix(in oklab, var(--bg-sunken) 60%, transparent);
  }
  .col.today {
    background: color-mix(in oklab, var(--accent) 3%, transparent);
  }
  .slot {
    position: absolute;
    z-index: 3;
    border-radius: var(--r-sm);
    font-weight: 600;
    color: var(--accent-text);
    background: var(--accent-soft);
    box-shadow: inset 0 0 0 1.5px var(--accent);
  }
  .now {
    position: absolute;
    width: calc(100% / var(--n));
    height: 2px;
    background: var(--red);
    z-index: 4;
    pointer-events: none;
  }
  .now span {
    position: absolute;
    left: -5px;
    top: -4px;
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--red);
  }
  .ev {
    position: absolute;
    z-index: 2;
    transition: top 120ms var(--ease), height 120ms var(--ease);
  }
  .ev.dragging {
    z-index: 5;
    opacity: 0.9;
    transition: none;
    filter: drop-shadow(0 8px 16px rgb(0 0 0 / 0.2));
  }
  .resize {
    position: absolute;
    left: 0;
    right: 0;
    bottom: -2px;
    height: 7px;
    cursor: ns-resize;
  }
  .selection {
    position: absolute;
    width: calc(100% / var(--n) - 6px);
    border-radius: var(--r);
    background: var(--accent-soft);
    box-shadow: inset 0 0 0 1.5px var(--accent);
    z-index: 3;
    pointer-events: none;
    padding: 4px 8px;
    font-size: var(--text-xs);
    font-weight: 600;
    color: var(--accent-text);
  }
</style>
