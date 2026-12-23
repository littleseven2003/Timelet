<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { disable, enable, isEnabled } from '@tauri-apps/plugin-autostart';
import { useSettings } from '../composables/useSettings';
import { useEntries } from '../composables/useEntries';
import { selectableTrayEntries, specificTrayDisplay } from '../utils/trayDisplay';
import { useReminders } from '../composables/useReminders';
import type { AppSettings, Language, ThemeMode, UpdateChannel } from '../api/settings';
import {
  cancelBackupPreview,
  exportBackup,
  importBackup,
  openBackupFolder,
  previewBackup,
} from '../api/backup';
import { importCounts, readBackup, type ImportPreview, type ImportStrategy } from '../utils/backup';
import FeedbackToast from './FeedbackToast.vue';
import SegmentedControl from './SegmentedControl.vue';
import ToggleSwitch from './ToggleSwitch.vue';
import { useUpdater } from '../composables/useUpdater';

const { checking, downloading, installing, reset } = useUpdater();
const { t } = useI18n();
const iconPlatform = /Mac/i.test(navigator.platform) ? 'mac' : 'windows';
const { settings, loaded, busy, error, persist, retry } = useSettings();
const {
  permission,
  permissionBusy,
  permissionError,
  requestPermission,
  openNotificationSettings,
  refreshPermission,
} = useReminders();
const { entries, loaded: entriesLoaded, error: entriesError, reload: reloadEntries } = useEntries();
const choosingEntry = ref(false);
const trayEntries = computed(() => selectableTrayEntries(entries.value));
const canChooseEntry = computed(
  () => entriesLoaded.value && !entriesError.value && trayEntries.value.length > 0,
);
const trayPlatform = /Mac/i.test(navigator.platform)
  ? 'mac'
  : /Win/i.test(navigator.platform)
    ? 'windows'
    : 'icon';
const trayMode = computed(() =>
  choosingEntry.value ? 'specific' : settings.value.trayDisplay.mode,
);
const trayEntryId = computed(() => {
  const display = settings.value.trayDisplay;
  return display.mode === 'specific' ? display.entryId : '';
});

const trayModes = computed(() =>
  ['icon', 'recent', 'specific'].map((value) => ({
    value,
    label: t(`settings.tray.${value}`),
    disabled: value === 'specific' && !canChooseEntry.value,
  })),
);

function changeTrayMode(mode: string) {
  choosingEntry.value = mode === 'specific';
  if (mode === 'icon' || mode === 'recent') void save({ trayDisplay: { mode } });
}

async function changeTrayEntry(event: Event) {
  const select = event.target as HTMLSelectElement;
  const display = specificTrayDisplay(trayEntries.value, select.value);
  select.value = trayEntryId.value;
  if (!display) return;
  await save({ trayDisplay: display });
  choosingEntry.value = false;
}

const actionError = ref('');
const message = ref('');
const launchEnabled = ref(false);
const launchKnown = ref(false);
const launchBusy = ref(false);
const backupBusy = ref(false);
const disabled = computed(
  () => !loaded.value || busy.value || !!error.value || launchBusy.value || backupBusy.value,
);
const channelOptions = computed(() =>
  (['stable', 'beta'] as const).map((value) => ({
    value,
    label: t(`settings.updates.channels.${value}`),
  })),
);
const languages = computed(() => [
  { value: 'system', label: t('settings.themes.system') },
  { value: 'zh-CN', label: '简体中文' },
  { value: 'en-US', label: 'English' },
]);
const themes = computed(() =>
  ['system', 'light', 'dark'].map((value) => ({ value, label: t(`settings.themes.${value}`) })),
);
const limits = computed(() =>
  [5, 6, 7, 8].map((value) => ({ value: String(value), label: String(value) })),
);
async function readLaunch() {
  try {
    launchEnabled.value = await isEnabled();
    launchKnown.value = true;
  } catch (cause) {
    actionError.value = `${t('settings.launchError')} ${String(cause)}`;
  }
}
onMounted(readLaunch);
function retryLaunch() {
  actionError.value = '';
  void readLaunch();
}
async function save(patch: Partial<AppSettings>) {
  actionError.value = '';
  message.value = '';
  try {
    await persist(patch);
    if ('updateChannel' in patch) reset();
    message.value = t('common.saved');
  } catch (cause) {
    actionError.value = String(cause);
  }
}
async function toggleLaunch(enabled: boolean) {
  if (disabled.value || !launchKnown.value) return;
  launchBusy.value = true;
  actionError.value = '';
  message.value = '';
  const previous = launchEnabled.value;
  try {
    await (enabled ? enable() : disable());
    try {
      await persist({ launchAtLogin: enabled });
    } catch (cause) {
      try {
        await (previous ? enable() : disable());
      } catch {
        actionError.value = t('settings.launchRollbackError');
      }
      throw cause;
    }
    message.value = t('common.saved');
  } catch (cause) {
    actionError.value = `${actionError.value} ${t('settings.launchError')} ${String(cause)}`;
  } finally {
    await readLaunch();
    launchBusy.value = false;
  }
}

const picker = ref<HTMLInputElement>();
const preview = ref<ImportPreview>();
const fileName = ref('');
const strategy = ref<ImportStrategy>('merge');
const backupMessage = ref('');
const backupError = ref('');
const backupWarnings = ref<string[]>([]);
const counts = computed(() => preview.value && importCounts(preview.value, strategy.value));
let disposed = false;

async function discardPreview() {
  const token = preview.value?.token;
  preview.value = undefined;
  if (token) await cancelBackupPreview(token);
}

onBeforeUnmount(() => {
  disposed = true;
  void discardPreview().catch(console.error);
});

async function backupAction(action: () => Promise<void>) {
  if (backupBusy.value) return;
  backupBusy.value = true;
  backupMessage.value = '';
  backupError.value = '';
  backupWarnings.value = [];
  try {
    await action();
  } catch (cause) {
    backupError.value = t('settings.backup.error', { detail: String(cause) });
  } finally {
    backupBusy.value = false;
  }
}

function chooseBackup(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  input.value = '';
  if (!file) return;
  void backupAction(async () => {
    await discardPreview();
    strategy.value = 'merge';
    const json = await readBackup(file).catch(() => {
      throw new Error(t('settings.backup.fileError'));
    });
    if (disposed) return;
    const pending = await previewBackup(json);
    if (disposed) {
      await cancelBackupPreview(pending.token);
      return;
    }
    preview.value = pending;
    fileName.value = file.name;
  });
}

function exportData() {
  void backupAction(async () => {
    const result = await exportBackup();
    backupMessage.value = t('settings.backup.exported', { path: result.path });
    backupWarnings.value = result.warnings;
  });
}

function confirmImport() {
  const pending = preview.value;
  if (!pending) return;
  void backupAction(async () => {
    preview.value = undefined;
    const replacing = strategy.value === 'replace';
    const result = await importBackup(pending.token, strategy.value);
    choosingEntry.value = false;
    backupMessage.value = t('settings.backup.imported', { path: result.path });
    backupWarnings.value = result.warnings;
    if (replacing) await readLaunch();
  });
}
</script>

<template>
  <section class="settings">
    <Teleport to="#workspace-toasts">
      <FeedbackToast v-if="error" :message="error" error>
        <button class="btn" type="button" @click="retry">{{ t('common.retry') }}</button>
      </FeedbackToast>
      <FeedbackToast v-if="actionError" :message="actionError" error @dismiss="actionError = ''">
        <button v-if="!launchKnown" class="btn" type="button" @click="retryLaunch">
          {{ t('common.retry') }}
        </button>
      </FeedbackToast>
      <FeedbackToast
        v-if="message"
        class="saved-toast"
        :message="message"
        @dismiss="message = ''"
      />
    </Teleport>
    <fieldset :disabled="disabled">
      <legend>{{ t('settings.groupGeneral') }}</legend>
      <label class="settings-row"
        ><span
          ><strong>{{ t('settings.launchAtLogin') }}</strong
          ><small>{{ t('settings.launchAtLoginDesc') }}</small></span
        ><ToggleSwitch
          :model-value="launchEnabled"
          :disabled="!launchKnown"
          @update:model-value="toggleLaunch"
      /></label>
      <label class="settings-row"
        ><span
          ><strong>{{ t(`settings.hideAppIcon.${iconPlatform}`) }}</strong
          ><small>{{ t(`settings.hideAppIconDesc.${iconPlatform}`) }}</small></span
        ><ToggleSwitch
          :model-value="settings.hideAppIcon"
          @update:model-value="save({ hideAppIcon: $event })"
      /></label>
      <label class="settings-row"
        ><span
          ><strong>{{ t('settings.showExpired') }}</strong
          ><small>{{ t('settings.showExpiredDesc') }}</small></span
        ><ToggleSwitch
          :model-value="settings.showExpired"
          @update:model-value="save({ showExpired: $event })"
      /></label>
      <div class="settings-row">
        <span
          ><strong id="panel-limit-label">{{ t('settings.panelLimit') }}</strong
          ><small>{{ t('settings.panelLimitDesc') }}</small></span
        ><SegmentedControl
          :model-value="String(settings.panelLimit ?? 6)"
          :options="limits"
          aria-labelledby="panel-limit-label"
          @update:model-value="save({ panelLimit: Number($event) })"
        />
      </div>
    </fieldset>
    <fieldset :disabled="disabled">
      <legend>{{ t('settings.tray.group') }}</legend>
      <div class="settings-row">
        <span>
          <strong id="tray-mode-label">{{ t('settings.tray.mode') }}</strong>
          <small id="tray-platform">{{ t(`settings.tray.platform.${trayPlatform}`) }}</small>
          <small v-if="settings.trayFallback" role="status">
            {{ t(`settings.tray.fallback.${settings.trayFallback}`) }}
          </small>
        </span>
        <SegmentedControl
          :model-value="trayMode"
          :options="trayModes"
          aria-labelledby="tray-mode-label"
          aria-describedby="tray-platform"
          @update:model-value="changeTrayMode"
        />
      </div>
      <div v-if="trayMode === 'specific'" class="settings-row">
        <span>
          <label for="tray-entry"
            ><strong>{{ t('settings.tray.entry') }}</strong></label
          >
        </span>
        <div class="select-wrap tray-entry-select">
          <select
            id="tray-entry"
            class="text-input"
            :value="trayEntryId"
            :disabled="!canChooseEntry"
            @change="changeTrayEntry"
          >
            <option value="" disabled>{{ t('settings.tray.choose') }}</option>
            <option v-for="entry in trayEntries" :key="entry.id" :value="entry.id">
              {{ entry.name }}
            </option>
          </select>
          <svg class="select-wrap__chevron" viewBox="0 0 12 12" fill="none" aria-hidden="true">
            <path
              d="M2.5 4.5 6 8l3.5-3.5"
              stroke="currentColor"
              stroke-width="1.4"
              stroke-linecap="round"
              stroke-linejoin="round"
            />
          </svg>
        </div>
      </div>
      <div v-if="entriesError" class="error-notice" role="alert">
        {{ t('settings.tray.entriesError') }}
        <button class="btn" type="button" @click="reloadEntries">{{ t('common.retry') }}</button>
      </div>
    </fieldset>
    <fieldset :disabled="disabled">
      <legend>{{ t('settings.groupAppearance') }}</legend>
      <div class="settings-row">
        <span
          ><strong id="language-label">{{ t('settings.language') }}</strong></span
        >
        <SegmentedControl
          :model-value="settings.language ?? 'system'"
          :options="languages"
          aria-labelledby="language-label"
          @update:model-value="save({ language: $event as Language })"
        />
      </div>
      <div class="settings-row">
        <span
          ><strong id="theme-label">{{ t('settings.theme') }}</strong
          ><small>{{ t('settings.themeDesc') }}</small></span
        ><SegmentedControl
          :model-value="settings.theme ?? 'system'"
          :options="themes"
          aria-labelledby="theme-label"
          @update:model-value="save({ theme: $event as ThemeMode })"
        />
      </div>
    </fieldset>
    <fieldset :disabled="disabled || checking || downloading || installing">
      <legend>{{ t('settings.updates.group') }}</legend>
      <label class="settings-row">
        <span>
          <strong>{{ t('settings.updates.autoCheck') }}</strong>
          <small>{{ t('settings.updates.autoCheckDesc') }}</small>
        </span>
        <ToggleSwitch
          :model-value="settings.autoCheckUpdates"
          @update:model-value="save({ autoCheckUpdates: $event })"
        />
      </label>

      <div class="settings-row">
        <span>
          <strong id="update-channel-label">{{ t('settings.updates.channel') }}</strong>
          <small>{{ t('settings.updates.channelDesc') }}</small>
        </span>
        <SegmentedControl
          :model-value="settings.updateChannel"
          :options="channelOptions"
          aria-labelledby="update-channel-label"
          @update:model-value="save({ updateChannel: $event as UpdateChannel })"
        />
      </div>
    </fieldset>
    <fieldset :disabled="backupBusy || busy || launchBusy">
      <legend>{{ t('settings.backup.group') }}</legend>
      <div class="settings-row">
        <span>
          <strong>{{ t('settings.backup.title') }}</strong>
          <small>{{ t('settings.backup.description') }}</small>
        </span>
        <div class="backup-actions">
          <button class="btn" type="button" @click="exportData">
            {{ t('settings.backup.export') }}
          </button>
          <button class="btn" type="button" @click="picker?.click()">
            {{ t('settings.backup.import') }}
          </button>
          <button class="btn" type="button" @click="backupAction(openBackupFolder)">
            {{ t('settings.backup.openFolder') }}
          </button>
          <input
            ref="picker"
            type="file"
            accept=".json,application/json"
            hidden
            @change="chooseBackup"
          />
        </div>
      </div>
      <form v-if="preview && counts" class="backup-preview" @submit.prevent="confirmImport">
        <strong>{{ t('settings.backup.preview', { file: fileName }) }}</strong>
        <label>
          <input v-model="strategy" type="radio" value="merge" />
          {{ t('settings.backup.merge') }}
        </label>
        <label>
          <input v-model="strategy" type="radio" value="replace" />
          {{ t('settings.backup.replace') }}
        </label>
        <small>{{ t(`settings.backup.${strategy}Description`) }}</small>
        <div role="status">
          <p>{{ t('settings.backup.entries', { ...counts.entries }) }}</p>
          <p>{{ t('settings.backup.groups', { ...counts.groups }) }}</p>
          <template v-if="strategy === 'replace'">
            <p>{{ t('settings.backup.occurrences', { count: preview.changedOccurrences }) }}</p>
            <p>{{ t('settings.backup.localRecords', { ...preview.localOccurrences }) }}</p>
            <p>{{ t('settings.backup.backupRecords', { ...preview.incomingOccurrences }) }}</p>
          </template>
        </div>
        <div class="backup-actions">
          <button
            class="btn"
            :class="strategy === 'replace' ? 'btn--danger' : 'btn--primary'"
            type="submit"
          >
            {{ t('settings.backup.confirm') }}
          </button>
          <button class="btn" type="button" @click="backupAction(discardPreview)">
            {{ t('common.cancel') }}
          </button>
        </div>
      </form>
      <p v-if="backupBusy" role="status">{{ t('common.loading') }}</p>
      <p v-if="backupMessage" class="backup-result" role="status">{{ backupMessage }}</p>
      <p
        v-for="warning in backupWarnings"
        :key="warning"
        class="backup-result backup-warning"
        role="alert"
      >
        {{ t('settings.backup.warning', { detail: warning }) }}
      </p>
      <p v-if="backupError" class="error-notice backup-result" role="alert">{{ backupError }}</p>
    </fieldset>
    <fieldset :disabled="permissionBusy">
      <legend>{{ t('reminder.notificationSettings') }}</legend>
      <div class="settings-row">
        <span>
          <strong>{{ t('reminder.permissionLabel') }}</strong>
          <small role="status">
            {{
              permission
                ? t(
                    permission.authorization === 'unsupported' && iconPlatform === 'mac'
                      ? 'reminder.permission.unbundled'
                      : `reminder.permission.${permission.authorization}`,
                  )
                : t(permissionError ? 'reminder.permissionReadFailed' : 'common.loading')
            }}
          </small>
          <small
            v-if="
              permission &&
              (permission.authorization === 'authorized' ||
                permission.authorization === 'provisional')
            "
          >
            {{ t(permission.alertsEnabled ? 'reminder.alertsOn' : 'reminder.alertsOff') }}
            ·
            {{
              t(permission.notificationCenterEnabled ? 'reminder.centerOn' : 'reminder.centerOff')
            }}
          </small>
        </span>
        <button
          v-if="permission?.authorization === 'notDetermined'"
          class="btn"
          type="button"
          @click="requestPermission"
        >
          {{ t('reminder.requestPermission') }}
        </button>
        <button
          v-else-if="permission && permission.authorization !== 'unsupported'"
          class="btn"
          type="button"
          @click="openNotificationSettings"
        >
          {{ t('reminder.openSystemSettings') }}
        </button>
      </div>
      <div v-if="permissionError" class="error-notice" role="alert">
        <p>{{ permissionError }}</p>
        <button type="button" class="btn" @click="refreshPermission">
          {{ t('common.retry') }}
        </button>
      </div>
    </fieldset>
  </section>
</template>

<style scoped>
@media (max-width: 600px) {
  .saved-toast {
    justify-self: end;
  }
}
.settings {
  max-width: var(--ts-content-width);
  display: grid;
  gap: 22px;
}
fieldset {
  border: 0;
  padding: 0;
  min-width: 0;
  margin: 0;
}
legend {
  color: var(--ts-text-2);
  font-size: 11px;
  margin-bottom: 4px;
  padding: 0;
}
.settings-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
  padding: 18px 0;
  border-bottom: 1px solid var(--ts-line);
}
.settings-row > span {
  display: grid;
  gap: 6px;
  flex: 1;
  min-width: min(170px, 100%);
}
.settings-row strong {
  font-size: 13px;
  font-weight: 500;
}
.settings-row small {
  color: var(--ts-text-2);
  font-size: 11px;
  line-height: 1.7;
}
.tray-entry-select {
  width: min(190px, 100%);
}
.backup-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}
.backup-preview {
  display: grid;
  gap: 8px;
  margin-top: 14px;
  padding: 12px;
  border: 1px solid var(--ts-line);
  border-radius: 8px;
  background: var(--ts-bg);
  font-size: 13px;
}
.backup-preview p {
  margin: 0;
}
.backup-warning {
  color: var(--ts-amber);
}
.backup-preview small {
  color: var(--ts-text-2);
}
.backup-preview strong,
.backup-result {
  overflow-wrap: anywhere;
}
</style>
