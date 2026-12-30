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
/** What the service knows of a task, what was changed here on top of that and isn't written yet, and the writing that is going on. */
interface Held { base: Real; open: Partial<TaskInput>[]; line: Promise<unknown>; till: number }
const held = new WeakMap<Task, Held>();
const on = (real: Real, patch: Partial<TaskInput>): Real => ({ ...real, ...patch, ...(patch.dueAt != null ? { dueDate: ymd(new Date(patch.dueAt)) } : {}) }) as Real;
/** One of its fields is different now. It is shown at once and written behind it; whether that went well comes back. */
export function change(t: Task, patch: Partial<TaskInput>): Promise<boolean> {
  // A day alone means: at any time on that day.
  if (patch.dueDate !== undefined && patch.dueAt == null) patch = { ...patch, dueAt: null, minutes: null };
  const h = held.get(t)!;
  h.open.push(patch);
  taskOf(h.base);
  // One after the other: with each of them all of the task is written, so it has to know what the last one has made of it.
  const going = h.line.then(async () => {
    const was = h.base;
    const saved = await store.save(was, patch);
    h.open.splice(h.open.indexOf(patch), 1);
    // In another list it may have become another one. For whoever looks at it, it is still the same.
    if (saved && saved.id !== was.id) known.delete(was.id), known.set(saved.id, t), (t.id = taskId(saved));
    taskOf(saved ?? was, true);
    // What was asked for before that may still come, and is older.
    if (saved) h.till = Date.now() + 1500;
    return !!saved;
  });
  h.line = going.catch(() => {});
  return going;
}
/** `sure`: it comes from its service right now. */
export function taskOf(real: Real, sure = false): Task {
  const t = known.get(real.id) ?? ({ id: taskId(real) } as Task);
  known.set(real.id, t);
  let h = held.get(t);
  if (!h) held.set(t, (h = { base: real, open: [], line: Promise.resolve(), till: 0 }));
  if (sure || Date.now() > h.till || real.updatedAt >= h.base.updatedAt) h.base = real;
  // What isn't written yet counts, whatever comes from there meanwhile.
  real = h.open.reduce(on, h.base);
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
