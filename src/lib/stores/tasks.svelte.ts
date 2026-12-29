import { api } from '../api';
import type { Task, TaskInput, TaskList } from '../api';
import { t } from '../i18n';
import { dayKey } from '../utils/due';
import { errorMessage, outOfReach, toasts } from './toasts.svelte';
import { ui } from './ui.svelte';

/** The longest title and notes a list's service takes, where it refuses longer ones (as the engine knows them). */
export function maxLengths(l: TaskList | null | undefined): { title: number; notes: number } | null {
  return l?.kind === 'google' ? { title: 1024, notes: 8192 } : null;
}

/** A list's name in the interface: the local list is named in the interface language. */
export function listName(l: TaskList | null | undefined): string {
  if (!l) return '';
  return l.kind === 'local' && l.isDefault ? t('tasks.localList') : l.name;
}

class Tasks {
  lists = $state<TaskList[]>([]);
  /** Open top-level tasks of every list. */
  all = $state<Task[]>([]);
  /** Open subtasks with a due date: they have a row of their own among the days. */
  dated = $state<Task[]>([]);
  /** The day they were read on: they are read again when it is over. */
  private day = '';
  private seq = 0;
  private started = false;
  private timer: ReturnType<typeof setTimeout> | null = null;

  listById = $derived(new Map(this.lists.map((l) => [l.id, l])));
  writable = $derived(this.lists.filter((l) => !l.readOnly));
  /** Where a new task goes unless a list was chosen: the list chosen last, else an account's default list, else the local one. */
  defaultList = $derived(
    this.writable.find((l) => l.id === ui.settings.defaultTaskListId) ??
      this.writable.find((l) => l.isDefault && l.accountId != null) ??
      this.writable.find((l) => l.isDefault) ??
      this.writable[0] ??
      null,
  );
  /** Open tasks made from mail, by conversation. */
  linked = $derived(new Map(this.all.filter((x) => x.source?.threadId != null).map((x) => [x.source!.threadId!, x])));

  async init() {
    if (this.started) return;
    this.started = true;
    api.onEvent((e) => {
      if (e.type === 'tasksChanged' || e.type === 'accountsChanged') this.refreshSoon();
    });
    setInterval(() => dayKey(Date.now()) !== this.day && this.refresh(), 60_000);
    await this.refresh();
  }

  private refreshSoon() {
    if (this.timer) clearTimeout(this.timer);
    this.timer = setTimeout(() => this.refresh(), 60);
  }

  async refresh() {
    const seq = ++this.seq;
    this.day = dayKey(Date.now());
    try {
      const [lists, today, upcoming, all] = await Promise.all([
        api.tasks.lists(),
        api.tasks.query('today', false),
        api.tasks.query('upcoming', false),
        api.tasks.query('all', false),
      ]);
      if (seq !== this.seq) return;
      this.lists = lists;
      this.all = all;
      this.dated = [...today, ...upcoming].filter((x) => x.parentId != null);
    } catch (e) {
      if (seq === this.seq && !outOfReach(e)) toasts.error(errorMessage(e));
    }
  }

  /** Saves a change, and gives back what its service made of it (a moved task has a new id on most of them). */
  async save(task: Task, patch: Partial<TaskInput>): Promise<Task | null> {
    const list = this.listById.get(task.listId);
    if (list?.readOnly) {
      toasts.show(t('tasks.toast.readOnly', { list: listName(list) }));
      return null;
    }
    const { listId, parentId, title, notes, dueDate, dueAt, minutes, important } = task;
    try {
      return await api.tasks.update(task.id, { listId, parentId, title, notes, dueDate, dueAt, minutes, important, ...patch });
    } catch (e) {
      toasts.error(errorMessage(e));
      this.refreshSoon();
      return null;
    }
  }

  /** The list a task made from an account's mail goes to: that account's own, else the default one. */
  listFor(accountId: number | null): TaskList | null {
    return this.writable.find((l) => l.accountId === accountId && l.isDefault) ?? this.defaultList;
  }

  async clearCompleted(list: TaskList) {
    try {
      await api.tasks.clearCompleted(list.id);
      toasts.show(t('tasks.toast.cleared', { count: list.completedCount }));
    } catch (e) {
      toasts.error(errorMessage(e));
    }
    this.refreshSoon();
  }

  async renameList(list: TaskList, name: string) {
    const as = (name: string) => (this.lists = this.lists.map((l) => (l.id === list.id ? { ...l, name } : l)));
    as(name.trim());
    try {
      await api.tasks.renameList(list.id, name.trim());
    } catch (e) {
      as(list.name);
      toasts.error(errorMessage(e));
    }
  }

  async removeList(list: TaskList) {
    try {
      await api.tasks.removeList(list.id);
      toasts.show(t('tasks.toast.listDeleted', { list: listName(list) }));
      await this.refresh();
    } catch (e) {
      toasts.error(errorMessage(e));
    }
  }
}

export const tasks = new Tasks();
