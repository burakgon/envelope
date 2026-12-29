import { api } from '../api';
import type { Birthday, CalendarInfo, Occurrence } from '../api';
import { t } from '../i18n';
import { errorMessage, outOfReach, toasts } from './toasts.svelte';
import { ui } from './ui.svelte';

export const DAY = 86_400_000;

export function ymd(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
}

/** Local start/end of an occurrence (all-day dates are interpreted locally). */
export function span(o: Occurrence): { start: number; end: number } {
  if (o.allDay && o.startDate) {
    const s = new Date(`${o.startDate}T00:00:00`).getTime();
    const e = o.endDate ? new Date(`${o.endDate}T00:00:00`).getTime() : s + DAY;
    return { start: s, end: Math.max(e, s + DAY) };
  }
  return { start: o.start, end: Math.max(o.end, o.start + 15 * 60_000) };
}

/** A calendar's name; the one that Envelope made itself is named in the interface language. */
export const calendarName = (c: { kind: string; name: string }) => (c.kind === 'local' && c.name === 'Personal' ? t('calendar.own') : c.name);

class Cal {
  calendars = $state<CalendarInfo[]>([]);
  /** The birthdays of the address books, shown in the Birthdays calendar (unless turned off). */
  birthdays = $state<Birthday[]>([]);
  /** The address being subscribed to (from a `webcal:` link or the sidebar); null when no dialog is open. */
  subscribing = $state<string | null>(null);
  writable = $derived(this.calendars.filter((c) => !c.readOnly));

  async loadCalendars() {
    try {
      this.calendars = await api.calendar.list();
    } catch (e) {
      if (!outOfReach(e)) toasts.error(errorMessage(e));
    }
  }

  defaultCalendar(): CalendarInfo | undefined {
    const chosen = ui.settings.defaultCalendarId;
    return (
      this.writable.find((c) => c.id === chosen) ??
      this.writable.find((c) => c.isDefault && c.visible) ??
      this.writable.find((c) => c.visible) ??
      this.writable[0]
    );
  }
}

export const cal = new Cal();
