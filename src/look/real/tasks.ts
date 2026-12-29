// What is to be done, as the interface sees it. The same one is always the same object.
import type { Task as Real, TaskInput } from '../../lib/api/types';
import { tasks as store } from '../../lib/stores/tasks.svelte';
import { dayKey as ymd } from '../../lib/utils/due';
import { dayOf, minOf, people, person, type Id, type Task } from '../world';

const known = new Map<number, Task>();
/** Those that were ticked off here. They stay where they were, so that one sees what one has done. */
export const ticked = new Map<number, Task>();
/** Whom it is from: a task only knows a name, or an address. */
const whoWrote = (from: string) => (from.includes('@') ? person({ name: '', email: from }) : (Object.values(people).find((p) => p.name === from)?.id ?? person({ name: from, email: '' })));
export const taskId = (real: Real): Id => `t${real.id}`;
/** One of its fields is different now. It is shown at once and written behind it; whether that went well comes back. */
export async function change(t: Task, patch: Partial<TaskInput>): Promise<boolean> {
  const was = t.real;
  // A day alone means: at any time on that day.
  if (patch.dueDate !== undefined && patch.dueAt == null) patch = { ...patch, dueAt: null, minutes: null };
  const real = { ...was, ...patch } as Real;
  if (patch.dueAt != null) real.dueDate = ymd(new Date(patch.dueAt));
  taskOf(real);
  const saved = await store.save(was, patch);
  // In another list it may have become another one. For whoever looks at it, it is still the same.
  if (saved && saved.id !== was.id) known.delete(was.id), known.set(saved.id, t), (t.id = taskId(saved));
  // Something else was changed in the meantime: that counts.
  if (t.real === real || !saved) taskOf(saved ?? was);
  return !!saved;
}
export function taskOf(real: Real): Task {
  const t = known.get(real.id) ?? ({ id: taskId(real) } as Task);
  known.set(real.id, t);
  const day = real.dueDate ? dayOf(new Date(`${real.dueDate}T00:00:00`)) : null;
  const to = store.listById.get(real.listId)?.accountId;
  return Object.assign(t, {
    real,
    title: real.title,
    day,
    min: real.dueAt === null ? undefined : minOf(real.dueAt),
    to: to === null || to === undefined ? '' : String(to),
    who: real.source?.from ? whoWrote(real.source.from) : undefined,
    note: real.notes || undefined,
    done: real.completedAt !== null || ticked.has(real.id),
  });
}
