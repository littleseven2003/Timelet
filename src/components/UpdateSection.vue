<script setup lang="ts">
import { computed, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { version as appVersion } from '../../package.json';
import type { AppSettings, UpdateChannel, UpdateMirrorMode } from '../api/settings';
import { useSettings } from '../composables/useSettings';
import { useUpdater } from '../composables/useUpdater';
import {
  formatBytes,
  formatUpdateDate,
  isUpdateIgnored,
  normalizeMirrorMode,
  updateMirrorModes,
  updateProgressPercent,
} from '../utils/updater';
import SegmentedControl from './SegmentedControl.vue';
import ToggleSwitch from './ToggleSwitch.vue';

const { t, locale } = useI18n();
const { settings, loaded, busy, error, persist } = useSettings();
const {
  currentVersion,
  mirror,
  update,
  hasChecked,
  checking,
  checkError,
  progress,
  stagedVersion,
  downloading,
  downloadError,
  installing,
  installed,
  installError,
  check,
  download,
  install,
  reset,
} = useUpdater();

const preferenceError = ref('');
const preferenceNotice = ref('');

const settingsLocked = computed(() => !loaded.value || busy.value || !!error.value);
const updateBusy = computed(() => checking.value || downloading.value || installing.value);
const preferencesDisabled = computed(() => settingsLocked.value || updateBusy.value);
const checkDisabled = computed(() => settingsLocked.value || updateBusy.value);
const downloadDisabled = computed(() => updateBusy.value || !update.value);
const installDisabled = computed(() => downloading.value || installing.value);

const channelOptions = computed(() =>
  (['stable', 'beta'] as const).map((value) => ({
    value,
    label: t(`settings.updates.channels.${value}`),
  })),
);
const mirrorOptions = computed(() =>
  updateMirrorModes.map((value) => ({
    value,
    label: t(`settings.updates.mirrors.${value}`),
  })),
);

const installedVersion = computed(() => currentVersion.value ?? appVersion);
const ignored = computed(() => isUpdateIgnored(update.value, settings.value.ignoredUpdateVersion));
const staged = computed(
  () => !!update.value && !!stagedVersion.value && stagedVersion.value === update.value.version,
);
const percent = computed(() => updateProgressPercent(progress.value));
const notes = computed(() => update.value?.notes?.trim() || '');
const publishedAt = computed(() => formatUpdateDate(update.value?.pubDate, locale.value));
const progressLabel = computed(() => {
  const current = progress.value;
  if (!current) return '';
  const downloaded = formatBytes(current.downloadedBytes, locale.value);
  return current.totalBytes > 0
    ? t('settings.updates.downloadSize', {
        downloaded,
        total: formatBytes(current.totalBytes, locale.value),
      })
    : t('settings.updates.downloadedOnly', { downloaded });
});
const sourceName = computed(() => {
  const id = mirror.value?.id;
  if (!id) return t('settings.updates.mirrors.github');
  const known = updateMirrorModes.find((mode) => mode === id);
  return known ? t(`settings.updates.mirrors.${known}`) : id;
});
const sourceLatency = computed(() => {
  const latency = mirror.value?.latencyMs;
  return typeof latency === 'number' && Number.isFinite(latency) && latency >= 0
    ? t('settings.updates.latency', { ms: Math.round(latency) })
    : '';
});

async function savePreference(patch: Partial<AppSettings>, notice = '') {
  if (preferencesDisabled.value) return;
  preferenceError.value = '';
  preferenceNotice.value = '';
  const resetsResult = 'updateChannel' in patch || 'updateMirrorMode' in patch;
  try {
    await persist(patch);
    if (resetsResult) {
      reset();
      preferenceNotice.value = t('settings.updates.recheckNeeded');
    } else if (notice) {
      preferenceNotice.value = notice;
    }
  } catch (cause) {
    preferenceError.value = `${t('settings.updates.settingsError')} ${String(cause)}`;
  }
}

function changeChannel(channel: string) {
  void savePreference({ updateChannel: channel as UpdateChannel });
}

function changeMirror(event: Event) {
  const select = event.target as HTMLSelectElement;
  const mode = normalizeMirrorMode(select.value);
  select.value = normalizeMirrorMode(settings.value.updateMirrorMode);
  if (mode === normalizeMirrorMode(settings.value.updateMirrorMode)) return;
  void savePreference({ updateMirrorMode: mode as UpdateMirrorMode });
}

function ignoreVersion() {
  const next = update.value;
  if (!next) return;
  void savePreference(
    { ignoredUpdateVersion: next.version },
    t('settings.updates.ignoredSaved', { version: next.version }),
  );
}

function unignoreVersion() {
  const next = update.value;
  if (!next) return;
  void savePreference(
    { ignoredUpdateVersion: null },
    t('settings.updates.unignored', { version: next.version }),
  );
}

async function checkNow() {
  if (checkDisabled.value) return;
  preferenceNotice.value = '';
  await check();
}
</script>

<template>
  <fieldset class="updates">
    <legend>{{ t('settings.updates.group') }}</legend>

    <div class="settings-row">
      <span>
        <strong>{{ t('settings.updates.currentVersion') }}</strong>
      </span>
      <span class="updates__version">
        <code>v{{ installedVersion }}</code>
        <button class="btn" type="button" :disabled="checkDisabled" @click="checkNow">
          {{ checking ? t('settings.updates.checking') : t('settings.updates.check') }}
        </button>
      </span>
    </div>

    <div class="settings-row">
      <span>
        <strong id="update-channel-label">{{ t('settings.updates.channel') }}</strong>
        <small>{{ t('settings.updates.channelDesc') }}</small>
      </span>
      <SegmentedControl
        :model-value="settings.updateChannel"
        :options="channelOptions"
        :disabled="preferencesDisabled"
        aria-labelledby="update-channel-label"
        @update:model-value="changeChannel"
      />
    </div>

    <div class="settings-row">
      <span>
        <strong>{{ t('settings.updates.autoCheck') }}</strong>
        <small>{{ t('settings.updates.autoCheckDesc') }}</small>
      </span>
      <ToggleSwitch
        :model-value="settings.autoCheckUpdates"
        :disabled="preferencesDisabled"
        @update:model-value="savePreference({ autoCheckUpdates: $event })"
      />
    </div>

    <div class="settings-row">
      <span>
        <label for="update-mirror"
          ><strong>{{ t('settings.updates.mirror') }}</strong></label
        >
        <small>{{ t('settings.updates.mirrorDesc') }}</small>
      </span>
      <div class="select-wrap updates__mirror">
        <select
          id="update-mirror"
          class="text-input"
          :value="normalizeMirrorMode(settings.updateMirrorMode)"
          :disabled="preferencesDisabled"
          @change="changeMirror"
        >
          <option v-for="option in mirrorOptions" :key="option.value" :value="option.value">
            {{ option.label }}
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

    <p v-if="mirror" class="update-card__source">
      {{ t('settings.updates.source', { name: sourceName })
      }}<template v-if="sourceLatency"> · {{ sourceLatency }}</template>
    </p>

    <p v-if="preferenceError" class="error-notice update-message" role="alert">
      {{ preferenceError }}
    </p>
    <p v-else-if="preferenceNotice" class="update-message" role="status">
      {{ preferenceNotice }}
    </p>

    <p v-if="checking" class="update-status" role="status">
      {{ t('settings.updates.checking') }}
    </p>

    <div v-if="checkError" class="error-notice update-message" role="alert">
      <p>{{ t('settings.updates.checkError') }}</p>
      <button class="btn" type="button" @click="checkNow">
        {{ t('settings.updates.retry') }}
      </button>
    </div>

    <div v-if="update" class="update-card">
      <div class="update-card__heading">
        <strong>v{{ update.version }}</strong>
        <span v-if="update.prerelease" class="update-badge">
          {{ t('settings.updates.prerelease') }}
        </span>
        <span v-if="publishedAt" class="update-card__date">
          {{ t('settings.updates.published', { date: publishedAt }) }}
        </span>
      </div>
      <p v-if="ignored" class="update-ignored" role="status">
        {{ t('settings.updates.ignored', { version: update.version }) }}
      </p>

      <div v-if="notes" class="update-notes">
        <strong>{{ t('settings.updates.notes') }}</strong>
        <p>{{ notes }}</p>
      </div>

      <div v-if="progress && !ignored" class="update-progress">
        <div
          class="update-progress__track"
          :class="{ 'update-progress__track--indeterminate': percent === null }"
          role="progressbar"
          aria-valuemin="0"
          :aria-valuemax="percent === null ? undefined : 100"
          :aria-valuenow="percent === null ? undefined : Math.round(percent)"
          :aria-label="t('settings.updates.downloading')"
        >
          <span :style="percent === null ? undefined : { width: `${percent}%` }" />
        </div>
        <small>{{ progressLabel }}</small>
      </div>

      <p v-if="downloadError" class="error-notice update-message" role="alert">
        <span>{{ t('settings.updates.downloadError') }}</span>
        <span class="update-detail">{{ downloadError }}</span>
        <button class="btn" type="button" :disabled="downloadDisabled" @click="download">
          {{ t('settings.updates.retryDownload') }}
        </button>
      </p>
      <p v-if="installError" class="error-notice update-message" role="alert">
        <span>{{ t('settings.updates.installError') }}</span>
        <span class="update-detail">{{ installError }}</span>
        <button class="btn" type="button" :disabled="installDisabled" @click="install">
          {{ t('settings.updates.retryInstall') }}
        </button>
      </p>
      <p v-if="installed" class="update-status" role="status">
        {{ t('settings.updates.installed') }}
      </p>

      <p v-if="staged && !installed" class="update-ready" role="status">
        {{ t('settings.updates.installReady') }}
      </p>

      <div class="update-actions">
        <template v-if="ignored">
          <button
            class="btn"
            type="button"
            :disabled="preferencesDisabled"
            @click="unignoreVersion"
          >
            {{ t('settings.updates.unignore') }}
          </button>
        </template>
        <template v-else-if="staged && !installed">
          <button
            class="btn btn--primary"
            type="button"
            :disabled="installDisabled"
            @click="install"
          >
            {{ installing ? t('settings.updates.installing') : t('settings.updates.install') }}
          </button>
        </template>
        <template v-else-if="!installed">
          <button
            class="btn btn--primary"
            type="button"
            :disabled="downloadDisabled"
            @click="download"
          >
            {{ downloading ? t('settings.updates.downloading') : t('settings.updates.download') }}
          </button>
          <button class="btn" type="button" :disabled="preferencesDisabled" @click="ignoreVersion">
            {{ t('settings.updates.ignore') }}
          </button>
        </template>
        <button class="btn btn--quiet" type="button" :disabled="checkDisabled" @click="checkNow">
          {{ t('settings.updates.checkAgain') }}
        </button>
      </div>
      <small v-if="staged && !ignored && !installed" class="update-hint">
        {{ t('settings.updates.installHint') }}
      </small>
    </div>

    <p v-else-if="hasChecked && !checking && !checkError" class="update-status" role="status">
      {{
        settings.updateChannel === 'stable' && installedVersion.split('+')[0].includes('-')
          ? t('settings.updates.noStableUpdate')
          : t('settings.updates.upToDate', { version: installedVersion })
      }}
    </p>
    <p v-else-if="!checking && !checkError" class="update-status">
      {{ t('settings.updates.idle') }}
    </p>
  </fieldset>
</template>

<style scoped>
.updates {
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
.updates__version {
  display: flex !important;
  flex-wrap: wrap;
  align-items: center;
  gap: 9px;
  justify-content: flex-end;
}
.updates__version code {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-size: 12px;
  color: var(--ts-text-2);
}
.updates__mirror {
  width: min(235px, 100%);
}
.update-message {
  margin: 12px 0 0;
  font-size: 12px;
}
.update-message p {
  margin: 0 0 6px;
}
.update-detail {
  display: block;
  margin-top: 4px;
  font-size: 11px;
  opacity: 0.9;
  overflow-wrap: anywhere;
}
.update-status {
  margin: 14px 0 0;
  color: var(--ts-text-2);
  font-size: 12px;
  line-height: 1.7;
}
.update-card {
  display: grid;
  gap: 9px;
  margin-top: 14px;
  padding: 14px;
  border: 1px solid var(--ts-line);
  border-radius: 9px;
  background: var(--ts-bg);
}
.update-card__heading {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 8px;
}
.update-card__heading strong {
  font-size: 16px;
  font-weight: 600;
}
.update-badge {
  padding: 1px 7px;
  border-radius: 999px;
  background: var(--ts-air);
  color: var(--ts-blue);
  font-size: 10px;
  font-weight: 600;
  letter-spacing: 0.03em;
}
.update-card__date,
.update-card__source {
  color: var(--ts-text-2);
  font-size: 11px;
  margin: 0;
}
.update-card__date {
  margin-inline-start: auto;
}
.update-card__source {
  overflow-wrap: anywhere;
}
.update-ignored,
.update-ready {
  margin: 0;
  font-size: 12px;
  line-height: 1.65;
}
.update-ignored {
  color: var(--ts-amber);
}
.update-ready {
  color: var(--ts-teal);
}
.update-notes {
  border-top: 1px solid var(--ts-line);
  padding-top: 9px;
  font-size: 12px;
}
.update-notes strong {
  display: block;
  color: var(--ts-text-2);
  font-size: 11px;
  font-weight: 600;
  margin-bottom: 4px;
}
.update-notes p {
  margin: 0;
  max-height: 170px;
  overflow: auto;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  line-height: 1.65;
}
.update-progress {
  display: grid;
  gap: 5px;
  font-size: 11px;
  color: var(--ts-text-2);
  font-variant-numeric: tabular-nums;
}
.update-progress__track {
  position: relative;
  height: 6px;
  overflow: hidden;
  border-radius: 999px;
  background: var(--ts-hover);
}
.update-progress__track > span {
  display: block;
  height: 100%;
  border-radius: inherit;
  background: var(--ts-brand);
  transition: width 0.2s ease-out;
}
.update-progress__track--indeterminate > span {
  width: 38%;
  animation: update-progress-slide 1.2s ease-in-out infinite;
}
@keyframes update-progress-slide {
  from {
    transform: translateX(-100%);
  }
  to {
    transform: translateX(320%);
  }
}
.update-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}
.update-actions .btn--quiet {
  margin-inline-start: auto;
}
.update-hint {
  color: var(--ts-text-2);
  font-size: 11px;
  line-height: 1.6;
}
@media (max-width: 480px) {
  .settings-row {
    gap: 10px;
    padding: 15px 0;
  }
  .updates__version,
  .updates__mirror {
    justify-content: flex-start;
    width: 100%;
  }
  .update-card {
    padding: 12px;
  }
  .update-card__date {
    margin-inline-start: 0;
  }
  .update-actions .btn {
    flex: 1 1 auto;
  }
  .update-actions .btn--quiet {
    margin-inline-start: 0;
  }
}
</style>
