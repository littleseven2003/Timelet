import { invoke } from '@tauri-apps/api/core';
import type {
  Entry,
  EntryGroup,
  Occurrence,
  ReminderPermission,
  ReminderSchedule,
  ReminderSnapshot,
} from '../types/entry';

export interface EntrySnapshot {
  schemaVersion: number;
  entries: Entry[];
  groups: EntryGroup[];
  /** 缺失或 null 表示未选择近屿，与 Rust Option 序列化一致 */
  nearIsleEntryId?: string | null;
}

export const listEntries = () => invoke<EntrySnapshot>('entry_list');

export const saveEntry = (
  entry: Entry,
  expectedUpdatedAt?: string,
  nearIsle?: boolean,
  mutationId?: string,
) => invoke<void>('entry_save', { entry, expectedUpdatedAt, nearIsle, mutationId });

export type EntryAction = 'archive' | 'restore' | 'delete';
export const changeEntryState = (entry: Entry, action: EntryAction, mutationId: string) =>
  invoke<void>('entry_change_state', {
    id: entry.id,
    expectedUpdatedAt: entry.updatedAt,
    action,
    mutationId,
  });
export const undoEntryState = (token: string, mutationId: string) =>
  invoke<void>('entry_undo_state', { token, mutationId });

export const createEntryGroup = (name: string, mutationId?: string) =>
  invoke<void>('group_create', { name, mutationId });

export const renameEntryGroup = (
  id: string,
  name: string,
  expectedName: string,
  mutationId?: string,
) => invoke<void>('group_rename', { id, name, expectedName, mutationId });

export const deleteEntryGroup = (id: string, expectedName: string, mutationId?: string) =>
  invoke<void>('group_delete', { id, expectedName, mutationId });

export const setNearIsleEntry = (id?: string, mutationId?: string) =>
  invoke<void>('entry_set_near_isle', { id: id ?? null, mutationId });

/** 按给定顺序写入手动排序 */
export const reorderEntries = (ids: string[], reset = false, mutationId?: string) =>
  invoke<void>('entry_reorder', { ids, reset, mutationId });

export const getReminderSnapshot = () => invoke<ReminderSnapshot>('reminder_snapshot');
export const getReminderHistory = () => invoke<Occurrence[]>('reminder_history');
export const previewReminder = (entry: Entry) =>
  invoke<ReminderSchedule | null>('reminder_preview', { entry });
export const getReminderPermission = () => invoke<ReminderPermission>('reminder_permission');
export const requestReminderPermission = () => invoke<boolean>('reminder_request_permission');
export const openReminderSettings = () => invoke<void>('reminder_open_settings');

export type SnoozeMinutes = 5 | 10 | 30;

interface OccurrenceTarget {
  entryId: string;
  occurrenceId: string;
  expectedUpdatedAt: string;
}

export const completeReminder = (target: OccurrenceTarget, mutationId?: string) =>
  invoke<boolean>('reminder_complete', { ...target, mutationId });
export const revokeReminder = (target: OccurrenceTarget, mutationId?: string) =>
  invoke<boolean>('reminder_revoke', { ...target, mutationId });
export const retryReminder = (target: OccurrenceTarget, mutationId?: string) =>
  invoke<boolean>('reminder_retry', { ...target, mutationId });
export const snoozeReminder = (
  target: OccurrenceTarget,
  minutes: SnoozeMinutes,
  mutationId?: string,
) => invoke<boolean>('reminder_snooze', { ...target, minutes, mutationId });
