import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import {
  completeReminder,
  getReminderPermission,
  getReminderSnapshot,
  openReminderSettings,
  pauseReminders,
  requestReminderPermission,
  resumeReminders,
  retryReminder,
  revokeReminder,
  snoozeReminder,
  type PauseDuration,
  type SnoozeMinutes,
} from '../api/entries';
import type { Entry, Occurrence, ReminderPermission, ReminderSnapshot } from '../types/entry';
import type { EntryTiming } from '../utils/entries';

const snapshot = ref<ReminderSnapshot | null>(null);
const permission = ref<ReminderPermission | null>(null);
const busy = ref(false);
const permissionBusy = ref(false);
const loadError = ref('');
const syncError = ref('');
const actionError = ref('');
const error = computed(() => actionError.value || loadError.value || syncError.value);
const permissionError = ref('');
let snapshotRequest = 0;
let permissionRequest = 0;
let users = 0;
let timer: ReturnType<typeof setInterval> | undefined;
let subscribing: Promise<void> | undefined;
const listeners = new Map<string, UnlistenFn>();

const schedules = computed(
  () => new Map(snapshot.value?.schedules.map(({ entryId, schedule }) => [entryId, schedule])),
);
type OccurrenceSummary = { revision: string; completed: boolean; pending?: Occurrence };
const occurrences = computed(() => {
  const byEntry = new Map<string, OccurrenceSummary>();
  for (const occurrence of snapshot.value?.reminderState.occurrences ?? []) {
    const summary = byEntry.get(occurrence.entryId) ?? {
      revision: occurrence.revision,
      completed: false,
    };
    if (occurrence.status === 'completed') summary.completed = true;
    else if (!summary.pending || comparePending(occurrence, summary.pending) < 0) {
      summary.pending = occurrence;
    }
    byEntry.set(occurrence.entryId, summary);
  }
  return byEntry;
});

function forEntry(entry: Entry) {
  if (entry.archived || !entry.notification) return;
  const summary = occurrences.value.get(entry.id);
  return summary?.revision === entry.notification.revision ? summary : undefined;
}

function needsAttention(occurrence: Occurrence) {
  return occurrence.delivery === 'failed' || occurrence.delivery === 'needsConfirmation';
}

function comparePending(a: Occurrence, b: Occurrence) {
  return (
    Number(needsAttention(b)) - Number(needsAttention(a)) ||
    Date.parse(a.effectiveAt) - Date.parse(b.effectiveAt)
  );
}

function pendingFor(entry: Entry) {
  return forEntry(entry)?.pending;
}

function isCompleted(entry: Entry) {
  return entry.entryType === 'reminder' && !entry.repeat && !!forEntry(entry)?.completed;
}

function timingFor(entry: Entry): EntryTiming | undefined {
  if (entry.archived || !entry.notification) return;
  const pending = pendingFor(entry);
  const schedule = schedules.value.get(entry.id);
  return {
    plannedAt:
      entry.entryType === 'reminder'
        ? (pending?.effectiveAt ?? schedule?.next?.plannedAt ?? schedule?.latest?.plannedAt)
        : entry.repeat && !entry.notification.countdownStages
          ? schedule?.next?.plannedAt
          : undefined,
    pending: !!pending,
    completed: isCompleted(entry),
  };
}

async function refreshSnapshot() {
  const request = ++snapshotRequest;
  try {
    const result = await getReminderSnapshot();
    if (request !== snapshotRequest) return;
    snapshot.value = result;
    loadError.value = '';
  } catch (cause) {
    if (request === snapshotRequest) loadError.value = String(cause);
  }
}

function subscribe() {
  subscribing ??= Promise.allSettled(
    ['entries-changed', 'reminders-changed']
      .filter((event) => !listeners.has(event))
      .map(async (event) => {
        const stop = await listen(event, () => void refreshSnapshot());
        if (users) listeners.set(event, stop);
        else stop();
      }),
  )
    .then((results) => {
      const failed = results.find((result) => result.status === 'rejected');
      syncError.value = failed ? String(failed.reason) : '';
    })
    .finally(() => {
      subscribing = undefined;
    });
  return subscribing;
}

async function reload() {
  actionError.value = '';
  await subscribe();
  await refreshSnapshot();
}

async function refreshPermission() {
  const request = ++permissionRequest;
  try {
    const status = await getReminderPermission();
    if (request !== permissionRequest) return;
    permission.value = status;
    permissionError.value = '';
  } catch (cause) {
    if (request === permissionRequest) permissionError.value = String(cause);
  }
}

function refreshOnFocus() {
  void subscribe().then(refreshSnapshot);
  if (!permissionBusy.value) void refreshPermission();
}

async function changePermission(action: () => Promise<unknown>) {
  if (permissionBusy.value) return;
  permissionBusy.value = true;
  ++permissionRequest;
  permissionError.value = '';
  try {
    await action();
    await refreshPermission();
  } catch (cause) {
    permissionError.value = String(cause);
  } finally {
    permissionBusy.value = false;
  }
}

async function mutate(action: () => Promise<boolean>) {
  if (busy.value) return false;
  busy.value = true;
  actionError.value = '';
  try {
    return await action();
  } catch (cause) {
    actionError.value = String(cause);
    return false;
  } finally {
    await refreshSnapshot();
    busy.value = false;
  }
}

function target(entry: Entry, occurrence: Occurrence) {
  return { entryId: entry.id, occurrenceId: occurrence.id, expectedUpdatedAt: entry.updatedAt };
}

function pause(duration: PauseDuration) {
  const until = new Date();
  if (duration === 'tomorrow') {
    until.setDate(until.getDate() + 1);
    until.setHours(9, 0, 0, 0);
  } else {
    until.setTime(until.getTime() + duration * 60_000);
  }
  return mutate(() => pauseReminders(until.toISOString()));
}

export function useReminders() {
  onMounted(() => {
    if (users++ !== 0) return;
    refreshOnFocus();
    window.addEventListener('focus', refreshOnFocus);
    // The next occurrence can advance while delivery is paused or unavailable.
    timer = setInterval(() => void refreshSnapshot(), 30_000);
  });
  onBeforeUnmount(() => {
    if (--users !== 0) return;
    for (const stop of listeners.values()) stop();
    listeners.clear();
    window.removeEventListener('focus', refreshOnFocus);
    clearInterval(timer);
  });
  return {
    snapshot,
    permission,
    error,
    permissionError,
    busy,
    permissionBusy,
    schedules,
    pendingFor,
    isCompleted,
    timingFor,
    reload,
    refreshPermission,
    requestPermission: () => changePermission(requestReminderPermission),
    openNotificationSettings: () => changePermission(openReminderSettings),
    complete: (entry: Entry, occurrence: Occurrence) =>
      mutate(() => completeReminder(target(entry, occurrence))),
    revoke: (entry: Entry, occurrence: Occurrence) =>
      mutate(() => revokeReminder(target(entry, occurrence))),
    snooze: (entry: Entry, occurrence: Occurrence, minutes: SnoozeMinutes) =>
      mutate(() => snoozeReminder(target(entry, occurrence), minutes)),
    retry: (entry: Entry, occurrence: Occurrence) =>
      mutate(() => retryReminder(target(entry, occurrence))),
    pause,
    resume: () => mutate(resumeReminders),
  };
}
