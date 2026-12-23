import type { Entry } from '../types/entry';
import { dateIso, startOfToday } from './entries';

export const entryTemplates = ['project', 'anniversary', 'payday'] as const;
export type EntryTemplate = (typeof entryTemplates)[number];

// 仅回滚模板会替换的字段，保留套用后补充的备注、分组与置顶选择。
export function templateSnapshot(draft: Entry) {
  const { name, entryType, date, time, repeat, notification } = draft;
  return { name, entryType, date, time, repeat, notification: notification && { ...notification } };
}

export function applyEntryTemplate(
  draft: Entry,
  template: EntryTemplate,
  name: string,
  now: number,
  reminderRule?: Entry['notification'],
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
      next.notification = reminderRule;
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
