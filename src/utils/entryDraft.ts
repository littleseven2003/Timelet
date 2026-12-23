import type { Entry, ReminderPermission } from '../types/entry';
import { dateIso, entryDeadline } from './entries';

export function canNotify(permission: ReminderPermission | null): boolean {
  return (
    !!permission?.supported &&
    (permission.authorization === 'authorized' || permission.authorization === 'provisional')
  );
}

export function newNotificationRule(now = Date.now()) {
  return { revision: crypto.randomUUID(), enabledAt: new Date(now).toISOString() };
}

export function nextMorning(now: number) {
  const date = new Date(now);
  date.setHours(9, 0, 0, 0);
  if (date.getTime() <= now) date.setDate(date.getDate() + 1);
  return { date: dateIso(date), time: '09:00' };
}

export function tomorrow(now: number) {
  const date = new Date(now);
  date.setDate(date.getDate() + 1);
  return dateIso(date);
}

export function isPastSingleReminder(entry: Entry, now: number) {
  return (
    entry.entryType === 'reminder' &&
    !!entry.notification &&
    !entry.repeat &&
    !!entry.time &&
    entryDeadline(entry).getTime() <= now
  );
}

export function normalizeTime(hour: string, minute: string): string | undefined {
  if (!/^\d{1,2}$/.test(hour) || !/^\d{1,2}$/.test(minute) || +hour > 23 || +minute > 59) return;
  return hour.padStart(2, '0') + ':' + minute.padStart(2, '0');
}

export function reminderShortcut(now: number) {
  const date = new Date(now + 5 * 60_000);
  return {
    date: dateIso(date),
    time: normalizeTime(String(date.getHours()), String(date.getMinutes()))!,
  };
}
