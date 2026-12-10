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
  isAppActive,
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
let stopActive: (() => void) | undefined;
const listeners = new Map<string, () => void>();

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
  if (listeners.size) return Promise.resolve();
  subscribing ??= (async () => {
    const events = [
      [
        'entries-changed',
        () => {
          // 本地动作在 mutate 结束后已重读快照，忽略同一写入的广播。
          if (busy.value) return;
          requestSync('reminders');
        },
      ],
      [
        'reminders-changed',
        () => {
          if (busy.value) return;
          requestSync('reminders');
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

/** 启动、获焦与重新显示共用的一次性同步：订阅、快照与权限并发读取。 */
async function refreshAll() {
  await Promise.allSettled([
    subscribe(),
    refreshSnapshot(),
    permissionBusy.value ? Promise.resolve() : refreshPermission(),
  ]);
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
    if (isAppActive()) startTimer();
    stopActive = onAppActiveChange((active) => {
      if (active) startTimer();
      else stopTimer();
    });
    stopTask = registerSyncTask('reminders', refreshAll);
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
