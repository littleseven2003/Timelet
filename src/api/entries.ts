import { invoke } from '@tauri-apps/api/core';
import type {
  Entry,
  EntryGroup,
  ReminderPermission,
  ReminderSchedule,
  ReminderSnapshot,
  ReminderState,
} from '../types/entry';

export interface EntrySnapshot {
  entries: Entry[];
  groups: EntryGroup[];
  /** 缺失或 null 表示未选择近屿，与 Rust Option 序列化一致 */
  nearIsleEntryId?: string | null;
  /** 后端随快照返回的提醒运行状态 */
  reminderState: ReminderState;
}

export const listEntries = () => invoke<EntrySnapshot>('entry_list');

export const saveEntry = (entry: Entry, expectedUpdatedAt?: string, nearIsle?: boolean) =>
  invoke<void>('entry_save', { entry, expectedUpdatedAt, nearIsle });

export const deleteEntry = (id: string) => invoke<void>('entry_delete', { id });

export const createEntryGroup = (name: string) => invoke<void>('group_create', { name });

export const renameEntryGroup = (id: string, name: string, expectedName: string) =>
  invoke<void>('group_rename', { id, name, expectedName });

export const deleteEntryGroup = (id: string, expectedName: string) =>
  invoke<void>('group_delete', { id, expectedName });

export const setNearIsleEntry = (id?: string) =>
  invoke<void>('entry_set_near_isle', { id: id ?? null });

/** 按给定顺序写入手动排序 */
export const reorderEntries = (ids: string[], reset = false) =>
  invoke<void>('entry_reorder', { ids, reset });

export const getReminderSnapshot = () => invoke<ReminderSnapshot>('reminder_snapshot');
export const previewReminder = (entry: Entry) =>
  invoke<ReminderSchedule | null>('reminder_preview', { entry });
export const getReminderPermission = () => invoke<ReminderPermission>('reminder_permission');
export const requestReminderPermission = () => invoke<boolean>('reminder_request_permission');
export const openReminderSettings = () => invoke<void>('reminder_open_settings');

export type SnoozeMinutes = 5 | 10 | 30;
export type PauseDuration = 15 | 60 | 'tomorrow';

interface OccurrenceTarget {
  entryId: string;
  occurrenceId: string;
  expectedUpdatedAt: string;
}

export const completeReminder = (target: OccurrenceTarget) =>
  invoke<boolean>('reminder_complete', { ...target });
export const revokeReminder = (target: OccurrenceTarget) =>
  invoke<boolean>('reminder_revoke', { ...target });
export const retryReminder = (target: OccurrenceTarget) =>
  invoke<boolean>('reminder_retry', { ...target });
export const snoozeReminder = (target: OccurrenceTarget, minutes: SnoozeMinutes) =>
  invoke<boolean>('reminder_snooze', { ...target, minutes });
export const pauseReminders = (until: string) => invoke<boolean>('reminder_pause', { until });
export const resumeReminders = () => invoke<boolean>('reminder_resume');
