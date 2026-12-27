// What an agent may do, in the words of the person and in the order they are asked.

import type { AgentScope } from '../api/types';
import type { MessageKey } from '../i18n';

export interface Area {
  title: MessageKey;
  read: AgentScope;
  /** Each needs the reading of its area. */
  more: AgentScope[];
}

export const AREAS: Area[] = [
  { title: 'cloud.scope.mail', read: 'mail.read', more: ['mail.modify', 'mail.draft', 'mail.send'] },
  { title: 'cloud.scope.calendar', read: 'calendar.read', more: ['calendar.write'] },
  { title: 'cloud.scope.contacts', read: 'contacts.read', more: ['contacts.write'] },
  { title: 'cloud.scope.tasks', read: 'tasks.read', more: ['tasks.write'] },
];

export const SCOPE_TEXT: Record<AgentScope, { name: MessageKey; about: MessageKey }> = {
  'mail.read': { name: 'cloud.scope.mailRead', about: 'cloud.scope.mailReadAbout' },
  'mail.modify': { name: 'cloud.scope.mailModify', about: 'cloud.scope.mailModifyAbout' },
  'mail.draft': { name: 'cloud.scope.mailDraft', about: 'cloud.scope.mailDraftAbout' },
  'mail.send': { name: 'cloud.scope.mailSend', about: 'cloud.scope.mailSendAbout' },
  'calendar.read': { name: 'cloud.scope.calendarRead', about: 'cloud.scope.calendarReadAbout' },
  'calendar.write': { name: 'cloud.scope.calendarWrite', about: 'cloud.scope.calendarWriteAbout' },
  'contacts.read': { name: 'cloud.scope.contactsRead', about: 'cloud.scope.contactsReadAbout' },
  'contacts.write': { name: 'cloud.scope.contactsWrite', about: 'cloud.scope.contactsWriteAbout' },
  'tasks.read': { name: 'cloud.scope.tasksRead', about: 'cloud.scope.tasksReadAbout' },
  'tasks.write': { name: 'cloud.scope.tasksWrite', about: 'cloud.scope.tasksWriteAbout' },
};

export const ALL_SCOPES: AgentScope[] = AREAS.flatMap((a) => [a.read, ...a.more]);
export const READ_SCOPES: AgentScope[] = AREAS.map((a) => a.read);

/** `scopes` with one given or taken: what builds on reading goes with it. */
export function withScope(scopes: AgentScope[], scope: AgentScope, on: boolean): AgentScope[] {
  const area = AREAS.find((a) => a.read === scope || a.more.includes(scope))!;
  const next = new Set(scopes);
  if (on) {
    next.add(scope);
    next.add(area.read);
  } else {
    next.delete(scope);
    if (scope === area.read) for (const more of area.more) next.delete(more);
  }
  return ALL_SCOPES.filter((s) => next.has(s));
}
