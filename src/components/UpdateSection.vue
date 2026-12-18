<script setup lang="ts">
import { computed, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { version as appVersion } from '../../package.json';
import { useSettings } from '../composables/useSettings';
import { useUpdater } from '../composables/useUpdater';
import {
  formatBytes,
  formatUpdateDate,
  isUpdateIgnored,
  releaseNotes,
  updateProgressPercent,
} from '../utils/updater';
const { t, locale } = useI18n();
const { settings, loaded, busy, error, persist } = useSettings();
const {
  currentVersion,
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
} = useUpdater();

const preferenceError = ref('');

const settingsLocked = computed(() => !loaded.value || busy.value || !!error.value);
const updateBusy = computed(() => checking.value || downloading.value || installing.value);
const checkDisabled = computed(() => settingsLocked.value || updateBusy.value);
const downloadDisabled = computed(() => updateBusy.value || !update.value);
const installDisabled = computed(() => updateBusy.value);

const installedVersion = computed(() => currentVersion.value ?? appVersion);
const ignored = computed(() => isUpdateIgnored(update.value, settings.value.ignoredUpdateVersion));
const staged = computed(
  () => !!update.value && !!stagedVersion.value && stagedVersion.value === update.value.version,
);
const percent = computed(() => updateProgressPercent(progress.value));
const notes = computed(() => releaseNotes(update.value?.notes, locale.value));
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
const status = computed(() => {
  if (checking.value) return t('settings.updates.checking');
  if (checkError.value) return t('settings.updates.checkError');
  if (installed.value) return t('settings.updates.installed');
  if (staged.value && !ignored.value) return t('settings.updates.installReady');
  if (update.value)
    return t(ignored.value ? 'settings.updates.ignored' : 'settings.updates.available');
  if (!hasChecked.value) return t('settings.updates.idle');
  return settings.value.updateChannel === 'stable' &&
    installedVersion.value.split('+')[0].includes('-')
    ? t('settings.updates.noStableUpdate')
    : t('settings.updates.upToDate');
});

async function toggleIgnored() {
  if (checkDisabled.value || !update.value) return;
  const version = update.value.version;
  const skip = !ignored.value;
  preferenceError.value = '';
  try {
    await persist({ ignoredUpdateVersion: skip ? version : null });
  } catch (cause) {
    preferenceError.value = String(cause);
  }
}
</script>

<template>
  <div class="updates">
    <div class="updates__header">
      <div>
        <h2 id="updates-heading">{{ t('about.updatesHeading') }}</h2>
        <p
          class="update-status"
          :class="{ 'update-status--error': checkError && !checking }"
          :role="checkError && !checking ? 'alert' : 'status'"
        >
          {{ status }}
        </p>
      </div>
      <button class="btn" type="button" :disabled="checkDisabled" @click="check()">
        {{ checkError && !checking ? t('common.retry') : t('settings.updates.check') }}
      </button>
    </div>

    <p v-if="preferenceError" class="error-notice update-message" role="alert">
      {{ t('settings.updates.settingsError') }} {{ preferenceError }}
    </p>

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

      <div v-if="notes.length" class="update-notes">
        <strong>{{ t('settings.updates.notes') }}</strong>
        <ul>
          <li v-for="(note, index) in notes" :key="index">{{ note }}</li>
        </ul>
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

      <div v-if="!installed" class="update-actions">
        <template v-if="ignored">
          <button class="btn" type="button" :disabled="checkDisabled" @click="toggleIgnored">
            {{ t('settings.updates.unignore') }}
          </button>
        </template>
        <template v-else-if="staged">
          <button
            class="btn btn--primary"
            type="button"
            :disabled="installDisabled"
            @click="install"
          >
            {{ installing ? t('settings.updates.installing') : t('settings.updates.install') }}
          </button>
        </template>
        <template v-else>
          <button
            class="btn btn--primary"
            type="button"
            :disabled="downloadDisabled"
            @click="download"
          >
            {{ downloading ? t('settings.updates.downloading') : t('settings.updates.download') }}
          </button>
          <button class="btn" type="button" :disabled="checkDisabled" @click="toggleIgnored">
            {{ t('settings.updates.ignore') }}
          </button>
        </template>
      </div>
      <small v-if="staged && !ignored && !installed" class="update-hint">
        {{ t('settings.updates.installHint') }}
      </small>
    </div>
  </div>
</template>

<style scoped>
.updates {
  min-width: 0;
}
.updates__header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}
.updates__header h2 {
  margin: 0 0 4px;
  font-size: 13px;
  font-weight: 600;
}
.updates__header .btn {
  flex: none;
}
.update-message {
  margin: 12px 0 0;
  font-size: 12px;
}
.update-detail {
  display: block;
  margin-top: 4px;
  font-size: 11px;
  opacity: 0.9;
  overflow-wrap: anywhere;
}
.update-status {
  margin: 0;
  color: var(--ts-text-2);
  font-size: 12px;
  line-height: 1.7;
}
.update-status--error {
  color: var(--ts-coral);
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
.update-card__date {
  color: var(--ts-text-2);
  font-size: 11px;
  margin-inline-start: auto;
}
.update-notes {
  font-size: 12px;
}
.update-notes strong {
  display: block;
  color: var(--ts-text-2);
  font-size: 11px;
  font-weight: 600;
  margin-bottom: 4px;
}
.update-notes ul {
  padding-inline-start: 1.4em;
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
.update-hint {
  color: var(--ts-text-2);
  font-size: 11px;
  line-height: 1.6;
}
@media (max-width: 480px) {
  .update-card {
    padding: 12px;
  }
  .update-card__date {
    margin-inline-start: 0;
  }
  .update-actions .btn {
    flex: 1 1 auto;
  }
}
</style>
