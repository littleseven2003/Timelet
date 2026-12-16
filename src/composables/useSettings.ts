import { applyLanguage, i18n } from '../i18n';
import { computed, onMounted, onBeforeUnmount, ref, watch } from 'vue';
import { getSettings, saveSettings, type AppSettings } from '../api/settings';
import {
  createMutationId,
  isAppActive,
  isLocalMutation,
  registerSyncTask,
  requestSync,
  subscribeNativeEvent,
} from '../utils/appActivity';

const settings = ref<AppSettings>({
  launchAtLogin: false,
  hideAppIcon: false,
  showExpired: true,
  theme: 'system',
  panelLimit: 6,
  trayDisplay: { mode: 'icon' },
  updateChannel: 'stable',
  autoCheckUpdates: true,
  updateMirrorMode: 'auto',
  ignoredUpdateVersion: null,
});
const loaded = ref(false);
const loadError = ref('');
const syncError = ref('');
const error = computed(() => loadError.value || syncError.value);
const busy = ref(false);
let users = 0;
let generation = 0;
let listening: Promise<void> | undefined;
let stopChange: (() => void) | undefined;
let stopTask: (() => void) | undefined;

watch(
  () => settings.value.theme,
  (mode) => {
    if (!mode || mode === 'system') delete document.documentElement.dataset.theme;
    else document.documentElement.dataset.theme = mode;
  },
  { immediate: true },
);

async function refresh() {
  const current = ++generation;
  try {
    const { resolvedLanguage, ...next } = await getSettings();
    if (current === generation) {
      applyLanguage(resolvedLanguage);
      settings.value = next;
      loaded.value = true;
      loadError.value = '';
    }
  } catch (cause) {
    if (current === generation) loadError.value = String(cause);
  }
}

function ensureChangeListener() {
  if (listening) return listening;
  if (stopChange) return Promise.resolve();
  const subscription = subscribeNativeEvent('settings-changed', (id) => {
    if (!isLocalMutation(id)) requestSync('settings');
  });
  stopChange = subscription.stop;
  listening = subscription.ready
    .then(() => {
      syncError.value = '';
    })
    .catch((cause) => {
      stopChange?.();
      stopChange = undefined;
      syncError.value = String(cause);
    })
    .finally(() => {
      listening = undefined;
    });
  return listening;
}

async function retry() {
  await ensureChangeListener();
  if (isAppActive()) await refresh();
}

async function persist(patch: Partial<AppSettings>) {
  if (busy.value || !loaded.value || error.value)
    throw new Error(i18n.global.t('common.settingsUnavailable'));
  busy.value = true;
  const next = { ...settings.value, ...patch };
  try {
    await saveSettings(next, patch.trayDisplay, createMutationId());
    if (isAppActive()) await refresh();
    else requestSync('settings');
  } finally {
    busy.value = false;
  }
}

export function useSettings() {
  onMounted(() => {
    if (users++ !== 0) return;
    stopTask = registerSyncTask('settings', retry);
  });
  onBeforeUnmount(() => {
    if (--users !== 0) return;
    stopChange?.();
    stopChange = undefined;
    stopTask?.();
    stopTask = undefined;
  });
  return { settings, loaded, error, busy, persist, retry };
}
