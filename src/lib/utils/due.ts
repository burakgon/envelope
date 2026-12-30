// Due dates of tasks: local days as `YYYY-MM-DD` keys, and how they read in the interface language.

/** The local day of a moment, `YYYY-MM-DD`. */
export function dayKey(at: number | Date): string {
  const d = new Date(at);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

/** Local midnight of a day key. */
export function dayDate(key: string): Date {
  return new Date(`${key}T00:00:00`);
}

export function addDays(key: string, n: number): string {
  const d = dayDate(key);
  return dayKey(new Date(d.getFullYear(), d.getMonth(), d.getDate() + n));
}

/** A time of day on a day key, in ms (minutes after midnight, as the clock reads that day). */
export function atTime(key: string, minutes: number): number {
  const d = dayDate(key);
  d.setHours(Math.floor(minutes / 60), minutes % 60, 0, 0);
  return d.getTime();
}
