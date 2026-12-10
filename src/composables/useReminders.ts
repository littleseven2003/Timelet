import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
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
import {
  createMutationId,
  isAppActive,
  isLocalMutation,
  onAppActiveChange,
  registerSyncTask,
  requestSync,
  subscribeNativeEvent,
} from '../utils/appActivity';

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
let stopTask: (() => void) | undefined;
let stopPermission: (() => void) | undefined;
let stopActive: (() => void) | undefined;
const listeners = new Map<string, () => void>();

const schedules = computed(
  () => new Map(snapshot.value?.schedules.map(({ entryId, schedule }) => [entryId, schedule])),
);
const occurrences = computed(
  () =>
    new Map(
      snapshot.value?.reminderState.occurrences.map((occurrence) => [
        occurrence.entryId,
        occurrence,
      ]),
    ),
);
const completedRevisions = computed(
  () => new Map(Object.entries(snapshot.value?.completedEntries ?? {})),
);

function pendingFor(entry: Entry) {
  const occurrence = occurrences.value.get(entry.id);
  if (entry.archived || occurrence?.revision !== entry.notification?.revision) return;
  return occurrence;
}

function isCompleted(entry: Entry) {
  return (
    !entry.archived &&
    !!entry.notification &&
    entry.entryType === 'reminder' &&
    !entry.repeat &&
    completedRevisions.value.get(entry.id) === entry.notification.revision
  );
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
  if (subscribing) return subscribing;
  if (listeners.size) return Promise.resolve();
  subscribing = (async () => {
    const events = [
      ['entries-changed', () => requestSync('reminders')],
      [
        'reminders-changed',
        (id: unknown) => {
          if (!isLocalMutation(id)) requestSync('reminders');
        },
      ],
    ] as const;
    const subscriptions = events.map(([name, handler]) => ({
      name,
      ...subscribeNativeEvent(name, handler),
    }));
    subscriptions.forEach((subscription) => {
      if (users) listeners.set(subscription.name, subscription.stop);
      else subscription.stop();
    });
    await Promise.all(subscriptions.map((subscription) => subscription.ready));
  })()
    .then(() => {
      syncError.value = '';
    })
    .catch((cause) => {
      for (const stop of listeners.values()) stop();
      listeners.clear();
      syncError.value = String(cause);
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

async function syncSnapshot() {
  await subscribe();
  if (isAppActive()) await refreshSnapshot();
}

function startTimer() {
  if (timer) return;
  // 下一个发生时刻可能在暂停或投递不可用期间推进，低频兜底。
  timer = setInterval(() => {
    if (isAppActive()) void refreshSnapshot();
  }, 30_000);
}

function stopTimer() {
  if (!timer) return;
  clearInterval(timer);
  timer = undefined;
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

async function mutate(action: (mutationId: string) => Promise<boolean>) {
  if (busy.value) return false;
  busy.value = true;
  actionError.value = '';
  try {
    return await action(createMutationId());
  } catch (cause) {
    actionError.value = String(cause);
    return false;
  } finally {
    if (isAppActive()) await refreshSnapshot();
    else requestSync('reminders');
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
  return mutate((id) => pauseReminders(until.toISOString(), id));
}

export function useReminders() {
  onMounted(() => {
    if (users++ !== 0) return;
    if (isAppActive()) startTimer();
    stopActive = onAppActiveChange((active) => {
      if (active) startTimer();
      else stopTimer();
    });
    stopTask = registerSyncTask('reminders', syncSnapshot);
    stopPermission = registerSyncTask('permission', () => {
      if (!permissionBusy.value) return refreshPermission();
    });
  });
  onBeforeUnmount(() => {
    if (--users !== 0) return;
    for (const stop of listeners.values()) stop();
    listeners.clear();
    stopActive?.();
    stopActive = undefined;
    stopTimer();
    stopTask?.();
    stopTask = undefined;
    stopPermission?.();
    stopPermission = undefined;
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
      mutate((id) => completeReminder(target(entry, occurrence), id)),
    revoke: (entry: Entry, occurrence: Occurrence) =>
      mutate((id) => revokeReminder(target(entry, occurrence), id)),
    snooze: (entry: Entry, occurrence: Occurrence, minutes: SnoozeMinutes) =>
      mutate((id) => snoozeReminder(target(entry, occurrence), minutes, id)),
    retry: (entry: Entry, occurrence: Occurrence) =>
      mutate((id) => retryReminder(target(entry, occurrence), id)),
    pause,
    resume: () => mutate(resumeReminders),
  };
}
