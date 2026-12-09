import type { Entry, ReminderPermission } from '../types/entry';
import { dateIso, startOfToday } from './entries';

export const entryTemplates = ['project', 'anniversary', 'payday'] as const;
export type EntryTemplate = (typeof entryTemplates)[number];

export function applyEntryTemplate(
  draft: Entry,
  template: EntryTemplate,
  name: string,
  now: number,
): Entry {
  const date = startOfToday(now);
  const next: Entry = {
    ...draft,
    name,
    entryType: 'countdown',
    date: '',
    time: undefined,
    repeat: undefined,
    notification: undefined,
  };
  switch (template) {
    case 'project':
      date.setDate(date.getDate() + 7);
      break;
    case 'anniversary':
      next.entryType = 'elapsed';
      break;
    case 'payday':
      next.entryType = 'reminder';
      next.time = '09:00';
      next.repeat = 'monthly';
      date.setDate(1);
      date.setHours(9);
      if (date.getTime() <= now) date.setMonth(date.getMonth() + 1);
      break;
  }
  next.date = dateIso(date);
  return next;
}

export async function canEnableTemplateNotification(
  readPermission: () => Promise<ReminderPermission>,
): Promise<boolean> {
  try {
    const { authorization } = await readPermission();
    return authorization === 'authorized' || authorization === 'provisional';
  } catch {
    return false;
  }
}
