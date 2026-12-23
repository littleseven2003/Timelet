<script setup lang="ts">
import {
  computed,
  defineAsyncComponent,
  nextTick,
  onMounted,
  onBeforeUnmount,
  ref,
  shallowRef,
  watch,
  type Component,
} from 'vue';
import { useI18n } from 'vue-i18n';
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { getReminderHistory } from './api/entries';
import type { Entry, EntryType, Occurrence } from './types/entry';
import { newNotificationRule, nextMorning } from './utils/entryDraft';
import { createDraft, useEntries } from './composables/useEntries';
import { useClock } from './composables/useClock';
import { useStructureClock } from './composables/useStructureClock';
import { useSettings } from './composables/useSettings';
import { useReminders } from './composables/useReminders';
import { useUpdater } from './composables/useUpdater';
import {
  featuredEntry,
  filterEntries,
  groupForConfig,
  nextStructureBoundary,
  sortEntries,
} from './utils/entries';
import { subscribeNativeEvent } from './utils/appActivity';
import { shouldAnnounceUpdate } from './utils/updater';
import IslandAtmosphere from './components/IslandAtmosphere.vue';
import EntryRow from './components/EntryRow.vue';
import ConfirmDialog from './components/ConfirmDialog.vue';
import FeedbackToast from './components/FeedbackToast.vue';
import EntryTypeSymbol from './components/EntryTypeSymbol.vue';
import InterfaceSymbol from './components/InterfaceSymbol.vue';
import GroupManager from './components/GroupManager.vue';
import appIcon from './assets/app-icon.png';

// 低频模块按需下载：首次进入列表不加载编辑器、设置、备份与时线代码。
const TimelineView = defineAsyncComponent(() => import('./components/TimelineView.vue'));
const SettingsSection = defineAsyncComponent(() => import('./components/SettingsSection.vue'));
const AboutSection = defineAsyncComponent(() => import('./components/AboutSection.vue'));

const { t, locale } = useI18n();
const overlayTitlebar = new URLSearchParams(window.location.search).get('titlebar') === 'overlay';
const {
  entries,
  entryGroups,
  nearIsleEntryId,
  loaded,
  loading,
  error,
  busy,
  reload,
  upsert,
  changeState,
  duplicate,
  reorder,
  setNearIsle,
} = useEntries();
const {
  settings,
  loaded: settingsLoaded,
  busy: settingsBusy,
  error: settingsError,
  retry: retrySettings,
} = useSettings();
const updater = useUpdater();
const {
  snapshot: reminders,
  authorized,
  error: reminderError,
  busy: reminderBusy,
  isCompleted,
  timingFor,
  reload: reloadReminders,
  revoke,
} = useReminders();
const now = useClock();
type Nav = 'now' | EntryType | 'completed' | 'archive' | 'settings' | 'about';
const nav = ref<Nav>('now');
const updatesFocus = ref(0);
const dismissedVersion = ref<string>();
let stopUpdates: UnlistenFn | undefined;
const search = ref('');
const view = ref<'list' | 'timeline'>('list');
const selectedGroupId = ref<string | null>(null);
const expanded = ref<string | null>(null);
const actionError = ref('');
const message = ref('');
const messageId = ref(0);
const showPanelHint = ref(false);
const panelHintKey = /Mac/i.test(navigator.platform) ? 'config.menuBarHint' : 'config.trayHint';
const examples = [
  { type: 'countdown', label: 'config.typeCountdown' },
  { type: 'elapsed', label: 'config.typeElapsed' },
  { type: 'reminder', label: 'config.typeReminder' },
] as const;
const undo = ref<(() => Promise<void>) | null>(null);
const editing = ref<Entry | null>(null);
const editingNearIsle = ref(false);
const snapshot = ref('');
const nearIsleSnapshot = ref(false);
const isNew = ref(false);
const EntryEditor = shallowRef<Component>();
const editor = ref<{ canSave: boolean; entryForSave: () => Entry | undefined }>();
let editorLoad: Promise<void> | undefined;
function loadEditor() {
  if (!editorLoad) {
    editorLoad = import('./components/EntryEditor.vue')
      .then((module) => {
        EntryEditor.value = module.default;
      })
      .catch((cause) => {
        editing.value = null;
        actionError.value = String(cause);
      })
      .finally(() => {
        editorLoad = undefined;
      });
  }
  return editorLoad;
}
const mainContent = ref<HTMLElement>();
const completedHeading = ref<HTMLElement>();
const dirty = computed(
  () =>
    editing.value !== null &&
    (JSON.stringify(editing.value) !== snapshot.value ||
      editingNearIsle.value !== nearIsleSnapshot.value),
);
const orderDraft = ref<Entry[] | null>(null);
const dragId = ref<string | null>(null);
const dialogBusy = ref(false);
const pendingDialog = ref<{
  title: string;
  text: string;
  confirm: string;
  danger?: boolean;
  cancel?: string;
  discard?: string;
  run: (discard: boolean) => Promise<void> | void;
} | null>(null);
const unarchived = computed(() => entries.value.filter((entry) => !entry.archived));
const active = computed(() => unarchived.value.filter((entry) => !isCompleted(entry)));
const { structureNow, refresh: refreshStructure } = useStructureClock(now, () =>
  nextStructureBoundary(active.value, now.value, timingFor),
);
watch(active, refreshStructure, { flush: 'post' });
const completedHistory = ref<Occurrence[] | null>(null);
const historyError = ref('');
const historyRetry = ref(0);
watch(
  [() => (nav.value === 'completed' ? reminders.value?.historyVersion : undefined), historyRetry],
  async ([version], _, onCleanup) => {
    completedHistory.value = null;
    historyError.value = '';
    if (!version) return;
    let current = true;
    onCleanup(() => {
      current = false;
    });
    try {
      const history = await getReminderHistory();
      if (current) completedHistory.value = history;
    } catch (cause) {
      if (current) historyError.value = String(cause);
    }
  },
);
const completed = computed(() => {
  const byId = new Map(unarchived.value.map((entry) => [entry.id, entry]));
  return (completedHistory.value ?? [])
    .flatMap((occurrence) => {
      const entry = byId.get(occurrence.entryId);
      return occurrence.status === 'completed' &&
        entry?.notification?.revision === occurrence.revision
        ? [{ entry, occurrence }]
        : [];
    })
    .sort((a, b) => Date.parse(b.occurrence.plannedAt) - Date.parse(a.occurrence.plannedAt));
});
const nearIsleEntry = computed(
  () => unarchived.value.find((entry) => entry.id === nearIsleEntryId.value) ?? null,
);
const nearIsleReplacement = computed(() =>
  nearIsleEntry.value && nearIsleEntry.value.id !== editing.value?.id
    ? nearIsleEntry.value.name
    : undefined,
);
const counts = computed(() => {
  let countdown = 0;
  let elapsed = 0;
  let reminder = 0;
  for (const entry of active.value) {
    if (entry.entryType === 'countdown') countdown++;
    else if (entry.entryType === 'elapsed') elapsed++;
    else reminder++;
  }
  return {
    now: active.value.length,
    countdown,
    elapsed,
    reminder,
    completed: reminders.value?.completedCount ?? 0,
    archive: entries.value.length - unarchived.value.length,
  };
});
const today = computed(() =>
  new Date(structureNow.value).toLocaleDateString(locale.value, {
    month: 'long',
    day: 'numeric',
    weekday: 'long',
  }),
);
const isList = computed(() => !['completed', 'settings', 'about'].includes(nav.value));
const groupNames = computed(
  () => new Map(entryGroups.value.map((group) => [group.id, group.name])),
);
const filtered = computed(() => {
  const list =
    nav.value === 'archive' ? entries.value.filter((entry) => entry.archived) : active.value;
  const type =
    nav.value === 'countdown' || nav.value === 'elapsed' || nav.value === 'reminder'
      ? nav.value
      : undefined;
  return filterEntries(list, type, search.value, {
    groupId: selectedGroupId.value ?? undefined,
    groupNames: groupNames.value,
  });
});
const emptyText = computed(() => {
  if (search.value.trim()) return t('config.searchEmpty');
  if (selectedGroupId.value) return t('config.groupEmpty');
  return nav.value === 'archive' ? t('config.archiveEmpty') : t('config.emptyList');
});
const manual = computed(() => active.value.some((e) => e.sortIndex != null));
const canOrder = computed(
  () =>
    view.value === 'list' &&
    nav.value === 'now' &&
    !search.value.trim() &&
    !selectedGroupId.value &&
    active.value.length > 1,
);
const featured = computed(() =>
  view.value === 'list' &&
  nav.value === 'now' &&
  !search.value.trim() &&
  !selectedGroupId.value &&
  !orderDraft.value
    ? featuredEntry(active.value, nearIsleEntryId.value, timingFor)
    : null,
);
const groups = computed(() => {
  const list = filtered.value.filter((e) => e.id !== featured.value?.id);
  if (search.value.trim() || nav.value === 'archive' || manual.value)
    return [{ key: 'all', items: sortEntries(list, structureNow.value, timingFor) }];
  return groupForConfig(list, structureNow.value, timingFor);
});

function focusEntry(id?: string, preventScroll = false) {
  void nextTick(() => {
    const target = id
      ? Array.from(document.querySelectorAll<HTMLElement>('[data-entry-id]')).find(
          (el) => el.dataset.entryId === id,
        )
      : null;
    (target ?? document.querySelector<HTMLElement>('[data-create]'))?.focus({ preventScroll });
  });
}
function groupNameFor(entry: Entry) {
  return entry.groupId ? groupNames.value.get(entry.groupId) : undefined;
}
function resetContentScroll() {
  void nextTick(() => {
    if (mainContent.value) mainContent.value.scrollTop = 0;
  });
}
function switchView(next: typeof view.value) {
  if (view.value === next) return;
  view.value = next;
  expanded.value = null;
  resetContentScroll();
}
function entryActions(entry: Entry) {
  return {
    expand: () => toggleExpanded(entry.id),
    completing: (operation: Promise<boolean>) => focusAfterCompletion(entry.id, operation),
    edit: () => beginEdit(entry),
    pin: () => togglePin(entry),
    nearIsle: () => toggleNearIsle(entry),
    archive: () => setArchived(entry, true),
    restore: () => setArchived(entry, false),
    duplicate: () => run(() => duplicate(entry.id, t('config.copySuffix')), t('config.copied')),
    remove: () => askRemove(entry),
  };
}
function toggleExpanded(id: string) {
  showPanelHint.value = false;
  expanded.value = expanded.value === id ? null : id;
}
async function focusAfterCompletion(id: string, operation: Promise<boolean>) {
  if (await operation) closeReminder(id);
}
function closeReminder(id: string) {
  expanded.value = null;
  focusEntry(id);
}
async function revokeOccurrence(entry: Entry, occurrence: Occurrence) {
  if (await revoke(entry, occurrence)) {
    showMessage(t('reminder.revoked'));
    await nextTick();
    completedHeading.value?.focus();
  }
}
function occurrenceDate(occurrence: Occurrence) {
  return new Date(occurrence.plannedAt).toLocaleString(locale.value, {
    dateStyle: 'medium',
    timeStyle: 'short',
  });
}
function showMessage(text: string) {
  messageId.value++;
  message.value = text;
  undo.value = null;
}
async function run(action: () => Promise<void>, success?: string) {
  actionError.value = '';
  try {
    await action();
    if (success) {
      showMessage(success);
    }
    return true;
  } catch (cause) {
    actionError.value = String(cause);
    return false;
  }
}
function leave(action: () => void | Promise<void>) {
  if (busy.value || pendingDialog.value || dialogBusy.value) return;
  if (dirty.value || orderDraft.value) {
    const editingDraft = dirty.value;
    const canSave = editingDraft && editor.value?.canSave;
    actionError.value = '';
    pendingDialog.value = {
      title: t('config.unsavedTitle'),
      text: t(
        canSave
          ? 'config.unsavedSaveText'
          : editingDraft
            ? 'config.unsavedInvalidText'
            : 'config.unsavedText',
      ),
      confirm: t(canSave ? 'config.saveAndLeave' : 'config.discard'),
      cancel: editingDraft ? t('config.keepEditing') : undefined,
      discard: canSave ? t('config.discard') : undefined,
      danger: !canSave,
      run: async (discard) => {
        if (canSave && !discard) {
          const entry = editor.value?.entryForSave();
          if (!entry) throw new Error(t('config.unsavedInvalidText'));
          await persistEntry(entry);
        }
        editing.value = null;
        orderDraft.value = null;
        pendingDialog.value = null;
        await action();
        if (canSave && !discard) {
          showMessage(t('common.saved'));
        }
      },
    };
  } else {
    void action();
  }
}
function navigate(key: Nav, keepGroup = true, focusUpdates = false) {
  leave(() => {
    nav.value = key;
    editing.value = null;
    orderDraft.value = null;
    search.value = '';
    if (!keepGroup || !isList.value) selectedGroupId.value = null;
    expanded.value = null;
    actionError.value = '';
    message.value = '';
    undo.value = null;
    if (focusUpdates) {
      dismissUpdate();
      updatesFocus.value++;
    } else resetContentScroll();
  });
}

const startupUpdate = computed(() => {
  if (!settings.value.autoCheckUpdates || nav.value === 'about') return null;
  return shouldAnnounceUpdate(
    updater.result.value,
    settings.value.ignoredUpdateVersion,
    dismissedVersion.value,
  )
    ? updater.update.value
    : null;
});

function dismissUpdate() {
  const version = updater.update.value?.version;
  if (!version) return;
  dismissedVersion.value = version;
  void invoke('updater_dismiss', { version }).catch(() => {
    // IPC 不可用时，当前窗口仍保留关闭状态。
  });
}

function openUpdates() {
  navigate('about', true, true);
}

let pendingCheck = false;
let firstWindowCheck = true;
function checkAutomatically() {
  if (document.hidden) return;
  pendingCheck = settingsBusy.value;
  if (pendingCheck || !settingsLoaded.value || !settings.value.autoCheckUpdates) return;
  const trigger = firstWindowCheck ? 'window_open' : 'window_focus';
  firstWindowCheck = false;
  void updater.check(trigger);
}

watch(settingsBusy, (busy) => {
  if (!busy && pendingCheck) checkAutomatically();
});

watch([settingsLoaded, () => settings.value.autoCheckUpdates], checkAutomatically, {
  immediate: true,
});

function selectGroup(id: string | null) {
  if (selectedGroupId.value === id) return;
  leave(() => {
    if (id && !isList.value) nav.value = 'now';
    selectedGroupId.value = id;
    expanded.value = null;
    actionError.value = '';
    message.value = '';
    undo.value = null;
    resetContentScroll();
  });
}
function beginEdit(entry?: Entry, initialType?: EntryType) {
  if (entry && editing.value?.id === entry.id) return;
  void loadEditor();
  leave(() => {
    if (!isList.value || nav.value === 'archive') nav.value = 'now';
    isNew.value = !entry;
    editing.value = entry ? { ...entry } : createDraft();
    if (!entry && selectedGroupId.value) editing.value.groupId = selectedGroupId.value;
    const type = initialType ?? nav.value;
    if (!entry && (type === 'elapsed' || type === 'reminder')) {
      editing.value.entryType = type;
      if (type === 'reminder') {
        Object.assign(editing.value, nextMorning(Date.now()));
        if (authorized.value) editing.value.notification = newNotificationRule();
      }
    }
    snapshot.value = JSON.stringify(editing.value);
    editingNearIsle.value = !!entry && nearIsleEntryId.value === entry.id;
    nearIsleSnapshot.value = editingNearIsle.value;
    actionError.value = '';
    message.value = '';
    undo.value = null;
    resetContentScroll();
  });
}
function cancelEdit() {
  const id = editing.value?.id;
  leave(() => {
    editing.value = null;
    actionError.value = '';
    if (showPanelHint.value) resetContentScroll();
    focusEntry(id, showPanelHint.value);
  });
}
async function persistEntry(entry: Entry) {
  const first = isNew.value && !entries.value.length;
  const original = JSON.parse(snapshot.value) as Entry;
  await upsert(entry, isNew.value ? undefined : original.updatedAt, editingNearIsle.value);
  showPanelHint.value = first;
  if (nav.value !== 'now' && nav.value !== entry.entryType) {
    nav.value = entry.entryType;
    expanded.value = null;
  }
  search.value = '';
  if (selectedGroupId.value && entry.groupId !== selectedGroupId.value)
    selectedGroupId.value = null;
}
async function save(entry: Entry) {
  if (busy.value || pendingDialog.value || dialogBusy.value) return;
  if (await run(() => persistEntry(entry))) {
    editing.value = null;
    undo.value = null;
    if (showPanelHint.value) resetContentScroll();
    else showMessage(t('common.saved'));
    focusEntry(entry.id, showPanelHint.value);
  }
}
async function togglePin(entry: Entry) {
  await run(
    () => upsert({ ...entry, pinned: !entry.pinned, updatedAt: new Date().toISOString() }),
    t('common.saved'),
  );
  focusEntry(entry.id);
}
async function toggleNearIsle(entry: Entry) {
  const removing = nearIsleEntryId.value === entry.id;
  if (
    await run(
      () => setNearIsle(removing ? undefined : entry.id),
      t(removing ? 'config.nearIsleRemoved' : 'config.nearIsleSet', { name: entry.name }),
    )
  ) {
    expanded.value = null;
  }
  focusEntry(entry.id);
}
async function setArchived(entry: Entry, archived: boolean) {
  await run(async () => {
    const revert = await changeState(entry, archived ? 'archive' : 'restore');
    showMessage(t(archived ? 'config.archived' : 'config.restored'));
    undo.value = revert;
    expanded.value = null;
    focusEntry();
  });
}
function askRemove(entry: Entry) {
  pendingDialog.value = {
    title: t('config.deleteConfirmTitle'),
    text: t('config.deleteConfirmText', { name: entry.name }),
    confirm: t('config.delete'),
    danger: true,
    run: async () => {
      const revert = await changeState(entry, 'delete');
      showMessage(t('config.deleted'));
      undo.value = revert;
      expanded.value = null;
      focusEntry();
    },
  };
}
async function confirmDialog(discard = false) {
  const dialog = pendingDialog.value;
  if (!dialog || dialogBusy.value || busy.value) return;
  dialogBusy.value = true;
  try {
    if (await run(() => Promise.resolve(dialog.run(discard)))) pendingDialog.value = null;
  } finally {
    dialogBusy.value = false;
  }
}
async function performUndo() {
  if (undo.value && (await run(undo.value, t('config.undone')))) undo.value = null;
}
function startOrder() {
  orderDraft.value = sortEntries(active.value, now.value);
  expanded.value = null;
  message.value = '';
  undo.value = null;
  resetContentScroll();
}
function moveOrder(id: string, delta: number) {
  const list = orderDraft.value;
  if (!list || busy.value) return;
  const from = list.findIndex((e) => e.id === id);
  const to = from + delta;
  if (from < 0 || to < 0 || to >= list.length || list[from]!.pinned !== list[to]!.pinned) return;
  const next = [...list];
  [next[from], next[to]] = [next[to]!, next[from]!];
  orderDraft.value = next;
}
function dropOn(id: string) {
  const list = orderDraft.value;
  if (!list || !dragId.value) return;
  const from = list.findIndex((e) => e.id === dragId.value),
    to = list.findIndex((e) => e.id === id);
  if (from >= 0 && to >= 0 && list[from]!.pinned === list[to]!.pinned) {
    const next = [...list];
    const [moved] = next.splice(from, 1);
    next.splice(to, 0, moved!);
    orderDraft.value = next;
  }
  dragId.value = null;
}
async function finishOrder() {
  const draft = orderDraft.value;
  if (!draft) return;
  const visibleIds = new Set(draft.map((entry) => entry.id));
  const hidden = unarchived.value.filter((entry) => !visibleIds.has(entry.id));
  if (await run(() => reorder([...draft, ...hidden].map((entry) => entry.id)), t('common.saved'))) {
    orderDraft.value = null;
  }
}
async function resetOrder() {
  await run(
    () =>
      reorder(
        unarchived.value.map((e) => e.id),
        true,
      ),
    t('common.saved'),
  );
}
watch(groupNames, (names) => {
  if (selectedGroupId.value && !names.has(selectedGroupId.value)) selectedGroupId.value = null;
});
watch(active, () => {
  if (orderDraft.value) {
    const current = active.value
      .map((e) => `${e.id}:${e.pinned}`)
      .sort()
      .join();
    const previous = orderDraft.value
      .map((e) => `${e.id}:${e.pinned}`)
      .sort()
      .join();
    if (current !== previous) {
      orderDraft.value = null;
      showMessage(t('config.orderChanged'));
    }
  }
});
function keydown(event: KeyboardEvent) {
  if (
    event.key === 'Escape' &&
    !event.defaultPrevented &&
    !pendingDialog.value &&
    !document.querySelector('dialog[open]')
  ) {
    if (editing.value) cancelEdit();
    else if (expanded.value) closeReminder(expanded.value);
  }
  if (
    (event.metaKey || event.ctrlKey) &&
    event.key === 'Enter' &&
    editing.value &&
    !pendingDialog.value
  ) {
    event.preventDefault();
    // 编辑器为按需加载组件，直接提交当前表单，避免依赖异步组件 ref。
    document.querySelector<HTMLFormElement>('form.editor')?.requestSubmit();
  }
}

type PendingAction =
  { kind: 'create' } | { kind: 'edit'; id: string } | { kind: 'list' } | { kind: 'reminders' };
let stopAction: UnlistenFn | undefined, stopClose: UnlistenFn | undefined;
let disposed = false;
async function consumePending() {
  await run(async () => {
    const action = await invoke<PendingAction | null>('take_pending_action');
    if (!action) return;
    if (action.kind === 'list' || action.kind === 'reminders') {
      if (dirty.value || orderDraft.value) {
        showMessage(t('config.draftKept'));
        return;
      }
      navigate('now', false);
    } else if (action.kind === 'create') beginEdit();
    else {
      await reload();
      const entry = entries.value.find((e) => e.id === action.id && !e.archived);
      if (entry) beginEdit(entry);
    }
  });
}
onMounted(async () => {
  void updater.loadCurrentVersion();
  window.addEventListener('focus', checkAutomatically);
  document.addEventListener('visibilitychange', checkAutomatically);
  const subscription = subscribeNativeEvent('timelet://updates-checked', checkAutomatically);
  stopUpdates = subscription.stop;
  // 监听不可用时仍在窗口获焦时读取后台缓存。
  void subscription.ready.catch(() => undefined);
  window.addEventListener('keydown', keydown);
  try {
    const stop = await listen('open-entry-action', () => {
      void consumePending();
    });
    if (disposed) {
      stop();
      return;
    }
    stopAction = stop;
    const close = await getCurrentWindow().onCloseRequested((event) => {
      if (busy.value || pendingDialog.value || dialogBusy.value) {
        event.preventDefault();
        return;
      }
      if (dirty.value || orderDraft.value) {
        event.preventDefault();
        leave(() => getCurrentWindow().destroy());
      }
    });
    if (disposed) {
      close();
      return;
    }
    stopClose = close;
    await consumePending();
  } catch (cause) {
    actionError.value = String(cause);
  }
});
onBeforeUnmount(() => {
  disposed = true;
  stopUpdates?.();
  window.removeEventListener('focus', checkAutomatically);
  document.removeEventListener('visibilitychange', checkAutomatically);
  stopAction?.();
  stopClose?.();
  window.removeEventListener('keydown', keydown);
});
</script>

<template>
  <div class="workspace" :class="{ 'workspace--overlay': overlayTitlebar }">
    <IslandAtmosphere :strength="editing ? 0.65 : 1" />
    <template v-if="overlayTitlebar">
      <div class="titlebar-drag titlebar-drag--sidebar" aria-hidden="true" data-tauri-drag-region />
      <div class="titlebar-drag" aria-hidden="true" data-tauri-drag-region />
    </template>
    <aside class="sidebar" :data-tauri-drag-region="overlayTitlebar ? true : null">
      <div class="brand" :data-tauri-drag-region="overlayTitlebar ? true : null">
        <img :src="appIcon" alt="" />
        <div>
          <strong>{{ t('app.name') }}</strong
          ><small v-if="locale === 'zh-CN'">TIMELET</small>
        </div>
      </div>
      <nav
        :data-tauri-drag-region="overlayTitlebar ? true : null"
        :aria-label="t('config.navigation')"
      >
        <button
          v-for="key in ['now', 'countdown', 'elapsed', 'reminder'] as const"
          :key="key"
          class="nav-item"
          :class="{ active: nav === key }"
          :aria-current="nav === key ? 'page' : undefined"
          type="button"
          @click="navigate(key)"
        >
          <InterfaceSymbol v-if="key === 'now'" name="now" /><EntryTypeSymbol
            v-else
            :type="key"
          /><span>{{ t(`config.nav.${key}`) }}</span
          ><small v-if="counts[key]">{{ counts[key] }}</small>
        </button>
      </nav>
      <nav
        class="nav-low"
        :data-tauri-drag-region="overlayTitlebar ? true : null"
        :aria-label="t('config.otherNavigation')"
      >
        <button
          v-for="key in ['completed', 'archive', 'settings', 'about'] as const"
          :key="key"
          class="nav-item"
          :class="{ active: nav === key }"
          :aria-current="nav === key ? 'page' : undefined"
          type="button"
          @click="navigate(key)"
        >
          <InterfaceSymbol :name="key" /><span>{{ t(`config.nav.${key}`) }}</span
          ><small v-if="(key === 'completed' || key === 'archive') && counts[key]">
            {{ counts[key] }}
          </small>
        </button>
      </nav>
    </aside>
    <main class="main-content">
      <div class="notice-area">
        <FeedbackToast
          v-if="startupUpdate"
          class="update-notice"
          :message="t('settings.updates.startupMessage', { version: startupUpdate.version })"
          @dismiss="dismissUpdate"
        >
          <button type="button" class="btn" @click="openUpdates">
            {{ t('settings.updates.viewUpdate') }}
          </button>
        </FeedbackToast>
        <div id="workspace-toasts" class="toast-stack">
          <FeedbackToast v-if="error" :message="error" :title="t('common.loadError')" error>
            <button class="btn" type="button" :disabled="loading" @click="reload">
              {{ t('common.retry') }}
            </button>
          </FeedbackToast>
          <FeedbackToast v-if="settingsError && nav !== 'settings'" :message="settingsError" error>
            <button class="btn" type="button" @click="retrySettings">
              {{ t('common.retry') }}
            </button>
          </FeedbackToast>
          <FeedbackToast
            v-if="reminderError && !editing"
            :message="reminderError"
            :title="t('reminder.actionError')"
            error
          >
            <button class="btn" type="button" :disabled="reminderBusy" @click="reloadReminders">
              {{ t('common.retry') }}
            </button>
          </FeedbackToast>
          <FeedbackToast
            v-if="actionError && !editing && !pendingDialog"
            :message="actionError"
            error
            @dismiss="actionError = ''"
          />
          <FeedbackToast
            v-if="nav === 'completed' && !editing && historyError"
            :message="historyError"
            error
          >
            <button class="btn" type="button" @click="historyRetry++">
              {{ t('common.retry') }}
            </button>
          </FeedbackToast>
          <FeedbackToast
            v-if="message"
            :key="messageId"
            :message="message"
            @dismiss="
              message = '';
              undo = null;
            "
          >
            <template v-if="undo" #default>
              <button class="btn" type="button" :disabled="busy || !!error" @click="performUndo">
                {{ t('config.undo') }}
              </button>
            </template>
          </FeedbackToast>
        </div>
      </div>
      <header
        v-if="!editing"
        class="page-header"
        :data-tauri-drag-region="overlayTitlebar ? true : null"
      >
        <div :data-tauri-drag-region="overlayTitlebar ? true : null">
          <span class="eyebrow" :data-tauri-drag-region="overlayTitlebar ? true : null">{{
            today
          }}</span>
          <h1
            ref="completedHeading"
            :tabindex="nav === 'completed' ? -1 : undefined"
            :data-tauri-drag-region="overlayTitlebar ? true : null"
          >
            {{ t(`config.nav.${nav}`) }}
          </h1>
        </div>
        <button
          v-if="isList"
          class="btn btn--primary"
          data-create
          :aria-label="t('config.addEntry')"
          :title="t('config.addEntry')"
          type="button"
          :disabled="busy || !loaded || !!error"
          @click="beginEdit()"
        >
          <InterfaceSymbol name="plus" /><span>{{ t('config.addEntry') }}</span>
        </button>
      </header>
      <div v-if="!editing && isList && !orderDraft" class="list-toolbar">
        <label v-if="entries.length || search" class="search"
          ><InterfaceSymbol name="search" /><input
            v-model="search"
            :aria-label="t('config.searchPlaceholder')"
            :placeholder="t('config.searchPlaceholder')"
            type="search"
          />
        </label>
        <GroupManager
          :key="nav"
          :groups="entryGroups"
          :selected-id="selectedGroupId"
          :disabled="busy || !loaded || !!error || !!pendingDialog"
          @select="selectGroup"
        />
        <div
          v-if="entries.length"
          class="view-switch"
          role="group"
          :aria-label="t('config.timeline.view')"
        >
          <button
            v-for="option in ['list', 'timeline'] as const"
            :key="option"
            class="view-switch__option"
            type="button"
            :aria-pressed="view === option"
            @click="switchView(option)"
          >
            {{ t(`config.timeline.${option}`) }}
          </button>
        </div>
      </div>
      <div ref="mainContent" class="content-scroll">
        <component
          :is="EntryEditor"
          v-if="editing && EntryEditor"
          ref="editor"
          :key="editing.id"
          v-model="editing"
          v-model:near-isle="editingNearIsle"
          :is-new="isNew"
          :now="now"
          :groups="entryGroups"
          :busy="busy"
          :blocked="!!error || !loaded"
          :error="actionError"
          :near-isle-replacement="nearIsleReplacement"
          @save="save"
          @cancel="cancelEdit"
        />
        <p v-else-if="editing" class="empty" role="status">{{ t('common.loading') }}</p>
        <template v-else-if="isList">
          <FeedbackToast
            v-if="showPanelHint && entries.length"
            class="panel-hint"
            :message="t(panelHintKey)"
            persistent
            @dismiss="showPanelHint = false"
          />
          <template v-if="orderDraft">
            <p class="order-hint">{{ t('config.orderHint') }}</p>
            <ol class="order-list">
              <li
                v-for="(entry, index) in orderDraft"
                :key="entry.id"
                :draggable="!busy"
                @dragstart="dragId = entry.id"
                @dragover.prevent
                @drop.prevent="dropOn(entry.id)"
                @dragend="dragId = null"
              >
                <span
                  >{{ entry.name }}<small v-if="entry.pinned"> · {{ t('config.pinnedTag') }}</small
                  ><small v-if="nearIsleEntryId === entry.id">
                    · {{ t('config.nearIsleTag') }}</small
                  ></span
                ><button
                  class="btn"
                  type="button"
                  :aria-label="t('config.moveUp', { name: entry.name })"
                  :disabled="busy || index === 0 || orderDraft[index - 1]?.pinned !== entry.pinned"
                  @click="moveOrder(entry.id, -1)"
                >
                  ↑</button
                ><button
                  class="btn"
                  type="button"
                  :aria-label="t('config.moveDown', { name: entry.name })"
                  :disabled="
                    busy ||
                    index === orderDraft.length - 1 ||
                    orderDraft[index + 1]?.pinned !== entry.pinned
                  "
                  @click="moveOrder(entry.id, 1)"
                >
                  ↓
                </button>
              </li>
            </ol>
            <div class="order-actions">
              <button class="btn" type="button" :disabled="busy" @click="orderDraft = null">
                {{ t('config.cancel') }}</button
              ><button
                class="btn btn--primary"
                type="button"
                :disabled="busy || !!error"
                @click="finishOrder"
              >
                {{ t('config.saveOrder') }}
              </button>
            </div>
          </template>
          <template v-else>
            <EntryRow
              v-if="featured"
              featured
              near-isle
              :group-name="groupNameFor(featured)"
              :entry="featured"
              :now="now"
              :expanded="expanded === featured.id"
              :disabled="busy || !!error"
              v-on="entryActions(featured)"
            />
            <p v-if="!loaded && !error" class="empty" role="status">{{ t('common.loading') }}</p>
            <div v-else-if="loaded && !filtered.length && !error" class="empty">
              <p>{{ emptyText }}</p>
              <button v-if="search.trim()" class="btn" type="button" @click="search = ''">
                {{ t('config.clearSearch') }}</button
              ><button
                v-else-if="selectedGroupId"
                class="btn"
                type="button"
                @click="selectGroup(null)"
              >
                {{ t('config.clearGroupFilter') }}
              </button>
              <div v-else-if="nav !== 'archive'" class="examples">
                <button
                  v-for="{ type, label } in examples"
                  :key="type"
                  class="btn"
                  type="button"
                  :disabled="busy"
                  @click="beginEdit(undefined, type)"
                >
                  <EntryTypeSymbol :type="type" />
                  <span
                    >{{ t(`config.examples.${type}`) }}<small>{{ t(label) }}</small></span
                  >
                  <InterfaceSymbol name="arrow" />
                </button>
              </div>
            </div>
            <TimelineView v-if="view === 'timeline'" :entries="filtered" :now="now">
              <template #default="{ entry }">
                <EntryRow
                  :key="entry.id"
                  :entry="entry"
                  :now="now"
                  :expanded="expanded === entry.id"
                  :near-isle="nearIsleEntryId === entry.id"
                  :group-name="groupNameFor(entry)"
                  :disabled="busy || !!error"
                  v-on="entryActions(entry)"
                />
              </template>
            </TimelineView>
            <template v-else>
              <section v-for="group in groups" :key="group.key" class="entry-group">
                <h2 v-if="group.key !== 'all'">{{ t(`config.groups.${group.key}`) }}</h2>
                <ul>
                  <EntryRow
                    v-for="entry in group.items"
                    :key="entry.id"
                    :entry="entry"
                    :now="now"
                    :expanded="expanded === entry.id"
                    :near-isle="nearIsleEntryId === entry.id"
                    :group-name="groupNameFor(entry)"
                    :disabled="busy || !!error"
                    v-on="entryActions(entry)"
                  />
                </ul>
              </section>
            </template>
          </template>
          <footer v-if="loaded && filtered.length" class="list-count">
            <span>{{ t('config.entriesUnit', filtered.length) }}</span>
            <span v-if="!orderDraft && canOrder" class="list-count__actions">
              <button
                class="btn btn--quiet list-count__btn"
                type="button"
                :disabled="busy || !!error"
                @click="startOrder"
              >
                {{ t('config.reorder') }}
              </button>
              <button
                v-if="manual"
                class="btn btn--quiet list-count__btn"
                type="button"
                :disabled="busy || !!error"
                @click="resetOrder"
              >
                {{ t('config.autoOrder') }}
              </button>
            </span>
          </footer>
        </template>
        <template v-else-if="nav === 'completed'">
          <p
            v-if="!historyError && !completedHistory && !reminderError"
            class="empty"
            role="status"
          >
            {{ t('common.loading') }}
          </p>
          <p v-else-if="completedHistory && !completed.length" class="empty">
            {{ t('reminder.completedEmpty') }}
          </p>
          <ul v-else class="order-list completed-list">
            <li v-for="{ entry, occurrence } in completed" :key="occurrence.id">
              <EntryTypeSymbol :type="entry.entryType" />
              <span>
                {{ entry.name }}
                <small
                  ><time :datetime="occurrence.plannedAt">{{
                    occurrenceDate(occurrence)
                  }}</time></small
                >
              </span>
              <button
                class="btn"
                type="button"
                :disabled="reminderBusy || busy || !!error"
                :aria-label="t('reminder.revokeNamed', { name: entry.name })"
                @click="revokeOccurrence(entry, occurrence)"
              >
                {{ t('config.undo') }}
              </button>
            </li>
          </ul>
        </template>
        <template v-else>
          <SettingsSection v-if="nav === 'settings'" />
          <AboutSection v-else :focus-updates="updatesFocus" @focused-updates="updatesFocus = 0" />
        </template>
      </div>
    </main>
    <ConfirmDialog
      v-if="pendingDialog"
      :title="pendingDialog.title"
      :confirm="pendingDialog.confirm"
      :danger="pendingDialog.danger"
      :busy="busy || dialogBusy"
      :cancel-label="pendingDialog.cancel"
      :discard="pendingDialog.discard"
      @confirm="confirmDialog()"
      @discard="confirmDialog(true)"
      @cancel="pendingDialog = null"
      ><p>{{ pendingDialog.text }}</p>
      <p v-if="actionError" class="error-notice" role="alert">{{ actionError }}</p></ConfirmDialog
    >
  </div>
</template>

<style scoped>
.workspace {
  position: relative;
  display: grid;
  grid-template-columns: 146px minmax(0, 1fr);
  grid-template-rows: minmax(0, 1fr);
  height: 100dvh;
  min-height: 320px;
  background: var(--ts-surface);
  isolation: isolate;
  overflow: hidden;
}
.notice-area {
  position: relative;
  flex: none;
  --toast-top: 100%;
}
.update-notice {
  margin: 0 auto 8px;
}
.notice-area > .toast-stack {
  inset-inline: 0;
}
.sidebar {
  position: relative;
  display: flex;
  flex-direction: column;
  background: var(--ts-rail);
  border-right: 1px solid var(--ts-line);
  padding: 25px 11px 16px;
  overflow-y: auto;
}
.brand {
  display: flex;
  gap: 8px;
  align-items: center;
  margin: 0 6px 24px;
}
.workspace--overlay .brand > * {
  pointer-events: none;
}
.brand img {
  width: 29px;
  height: 29px;
}
.brand strong {
  font-size: 16px;
  letter-spacing: 0.15em;
  font-weight: 600;
}
.brand small {
  display: block;
  font-size: 10px;
  letter-spacing: 0.17em;
  color: var(--ts-text-2);
  margin-top: 4px;
}
.brand strong:lang(en) {
  letter-spacing: 0.04em;
}
.nav-item:lang(en) {
  gap: 5px;
  padding-inline: 5px;
}
nav {
  grid-template-columns: minmax(0, 1fr);
  display: grid;
  gap: 5px;
}
.nav-low {
  margin-top: auto;
  padding-top: 20px;
}
.nav-item {
  display: flex;
  align-items: center;
  gap: 8px;
  color: var(--ts-text-2);
  border: 0;
  background: none;
  border-radius: 7px;
  padding: 10px 9px;
  font-size: 12px;
  cursor: pointer;
  width: 100%;
  text-align: left;
}
.nav-item svg {
  width: 16px;
  height: 16px;
  flex-shrink: 0;
}
.nav-item small {
  margin-left: auto;
  font-size: 10px;
  font-variant-numeric: tabular-nums;
}
.nav-item.active {
  background: var(--ts-surface);
  color: var(--ts-blue);
}
.nav-item:not(.active):hover {
  background: var(--ts-hover);
}
.main-content {
  position: relative;
  padding: 30px 34px 18px;
  padding-inline: max(34px, (100% - var(--ts-content-width)) / 2);
  min-height: 0;
  display: flex;
  flex-direction: column;
}
.page-header,
.list-toolbar {
  flex: none;
}
.content-scroll {
  flex: 1;
  min-height: 0;
  overflow: auto;
  margin-inline: -10px;
  padding-inline: 10px;
  min-width: 0;
}
.page-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin-bottom: 22px;
}
.page-header h1 {
  font-size: 24px;
  line-height: 30px;
  font-weight: 500;
  letter-spacing: 0.04em;
  margin: 8px 0 0;
}
.eyebrow {
  display: block;
  font-size: 11px;
  line-height: 16px;
  color: var(--ts-text-2);
}
.page-header .btn {
  margin-inline-start: auto;
  font-size: 12px;
}
.list-toolbar {
  display: flex;
  align-items: center;
  gap: 7px;
  margin-bottom: 20px;
  flex-wrap: wrap;
}
.view-switch {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 3px;
  margin-left: auto;
  background: var(--ts-hover);
  border-radius: 9px;
  flex-shrink: 0;
}
.view-switch__option {
  border: 0;
  background: transparent;
  color: var(--ts-text-2);
  border-radius: 6px;
  padding: 5px 11px;
  font-size: 12px;
  font-weight: 500;
  line-height: 1.25;
  cursor: pointer;
  transition:
    background-color 0.15s ease,
    color 0.15s ease,
    box-shadow 0.15s ease;
}
.view-switch__option:hover:not([aria-pressed='true']) {
  color: var(--ts-text);
}
.view-switch__option[aria-pressed='true'] {
  color: var(--ts-text);
  background: var(--ts-surface);
  box-shadow: 0 1px 2px var(--ts-shadow);
}
.search {
  display: flex;
  gap: 9px;
  align-items: center;
  flex: 1;
  min-width: 120px;
  padding-inline: 9px;
  border: 1px solid var(--ts-line);
  border-radius: 999px;
  background: var(--ts-bg);
  color: var(--ts-text-2);
}
.search:focus-within {
  outline: 2px solid var(--ts-blue);
  outline-offset: 2px;
}
.search input {
  outline: none;
  border: 0;
  background: transparent;
  padding: 7px 0;
  width: 100%;
  min-width: 0;
  color: var(--ts-text);
  font-size: 12px;
}
.search input::placeholder {
  color: var(--ts-text-2);
}
.entry-group {
  margin-top: 25px;
}
.entry-group h2 {
  font-size: 10px;
  font-weight: 500;
  letter-spacing: 0.08em;
  color: var(--ts-text-2);
  margin: 0 0 5px 7px;
}
.entry-group ul {
  padding: 0;
  margin: 0;
}
.list-count {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  color: var(--ts-text-2);
  font-size: 11px;
  padding: 18px 7px 4px;
}
.list-count__actions {
  display: inline-flex;
  flex-wrap: wrap;
  margin-inline-start: auto;
  align-items: center;
  gap: 4px;
}
.list-count__btn {
  min-height: 26px;
  padding: 2px 8px;
  font-size: 11px;
  color: var(--ts-text-2);
}
.empty {
  text-align: center;
  padding: clamp(0px, 15dvh - 70px, 60px) 4px 8px;
  color: var(--ts-text-2);
  font-size: 13px;
}
.examples {
  display: grid;
  gap: 8px;
  max-width: 360px;
  margin: auto;
}
.examples .btn {
  gap: 12px;
  padding: 10px 12px;
  text-align: left;
  color: var(--ts-blue);
}
.examples span {
  display: grid;
  gap: 3px;
  flex: 1;
  color: var(--ts-text);
  font-size: 13px;
}
.examples small {
  color: var(--ts-text-2);
}
.panel-hint {
  margin: 4px auto 12px;
  box-shadow: none;
}
.order-list {
  list-style: none;
  padding: 0;
}
.order-list li {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 12px 4px;
  border-bottom: 1px solid var(--ts-line);
  font-size: 13px;
}
.order-list li > span {
  flex: 1;
  overflow-wrap: anywhere;
}
.order-list small {
  color: var(--ts-text-2);
}
.completed-list small {
  display: block;
  margin-top: 4px;
}
.order-hint {
  font-size: 12px;
  color: var(--ts-text-2);
  line-height: 1.8;
}
.order-actions {
  display: flex;
  justify-content: flex-end;
  gap: 9px;
}
@media (max-width: 600px) {
  .workspace {
    grid-template-columns: 112px minmax(0, 1fr);
  }
  .main-content {
    padding: 22px 18px;
  }
  .sidebar {
    padding-inline: 5px;
  }
  .nav-item {
    gap: 5px;
    font-size: 11px;
  }
  .nav-item small {
    display: none;
  }
  .brand {
    margin-inline: 3px;
  }
  .brand img {
    width: 24px;
    height: 24px;
  }
  .brand strong {
    font-size: 14px;
  }
  .page-header,
  .list-toolbar {
    margin-bottom: 12px;
  }
  .page-header {
    flex-wrap: wrap;
  }
}
@media (max-width: 480px) {
  .page-header .btn span {
    display: none;
  }
  .page-header .btn {
    padding: 7px;
  }
  .page-header h1 {
    font-size: 20px;
    margin-top: 2px;
  }
  .nav-item:lang(en) svg {
    display: none;
  }
  .brand strong:lang(en) {
    font-size: 13px;
    letter-spacing: normal;
  }
  .workspace {
    grid-template-columns: 94px minmax(0, 1fr);
  }
  .nav-item {
    padding-inline: 4px;
    overflow-wrap: anywhere;
  }
  .nav-item svg {
    width: 14px;
    height: 14px;
  }
  .brand {
    gap: 4px;
  }
  .brand img {
    width: 20px;
    height: 20px;
  }
  .main-content {
    padding-inline: 12px;
  }
}
@media (max-width: 360px) {
  .examples .btn {
    padding: 6px;
    gap: 6px;
  }
  .examples span {
    font-size: 12px;
  }
  .view-switch__option {
    font-size: 11px;
    padding-inline: 5px;
  }
  .entry-group {
    margin-top: 12px;
  }
}
.workspace--overlay {
  grid-template-rows: 36px minmax(0, 1fr);
}
.titlebar-drag {
  position: relative;
  user-select: none;
}
.titlebar-drag--sidebar {
  background: var(--ts-rail);
  border-right: 1px solid var(--ts-line);
}
.workspace--overlay .sidebar,
.workspace--overlay .main-content {
  padding-top: 6px;
}
@media (min-width: 900px) {
  .workspace {
    grid-template-columns: clamp(146px, 15vw, 212px) minmax(0, 1fr);
  }
  .sidebar {
    padding-inline: clamp(11px, 1.5vw, 24px);
  }
  .workspace .main-content {
    padding-top: clamp(30px, 8dvh - 20px, 100px);
    padding-bottom: 5dvh;
  }
  .workspace--overlay .main-content {
    padding-top: clamp(6px, 8dvh - 56px, 64px);
  }
  .page-header {
    margin-bottom: clamp(22px, 3.5dvh, 40px);
  }
}
</style>
