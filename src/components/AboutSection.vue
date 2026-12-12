<script setup lang="ts">
import { computed, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { openUrl } from '@tauri-apps/plugin-opener';
import appIcon from '../assets/app-icon.png';
import { version } from '../../package.json';
import { useSettings } from '../composables/useSettings';
import { useUpdater } from '../composables/useUpdater';
import { isUpdateIgnored } from '../utils/updater';

const emit = defineEmits<{ openUpdates: [] }>();
const { t } = useI18n();
const { settings } = useSettings();
const { currentVersion, update } = useUpdater();
const updateVersion = computed(() =>
  isUpdateIgnored(update.value, settings.value.ignoredUpdateVersion)
    ? undefined
    : update.value?.version,
);
const sourceUrl = 'https://github.com/littleseven2003/Timelet';
const sourceError = ref(false);
const guide = ['entries', 'schedule', 'organize', 'display', 'backup', 'notifications'] as const;

async function openSource() {
  sourceError.value = false;
  try {
    await openUrl(sourceUrl);
  } catch {
    sourceError.value = true;
  }
}
</script>

<template>
  <section class="about">
    <div class="about__hero">
      <img class="about__icon" :src="appIcon" alt="" />
      <div>
        <div class="about__name">{{ t('about.name') }}</div>
        <div class="about__wordmark">v{{ currentVersion ?? version }} · GPL-3.0</div>
      </div>
    </div>

    <p>{{ t('about.intro') }}</p>

    <div class="about__block">
      <h2 class="about__heading">{{ t('about.guide') }}</h2>
      <ul class="about__guide">
        <li v-for="topic in guide" :key="topic">{{ t(`about.${topic}`) }}</li>
      </ul>
    </div>

    <div class="about__block">
      <h2 class="about__heading">{{ t('about.updatesHeading') }}</h2>
      <p>{{ t('about.updatesBody') }}</p>
      <button class="btn about__action" type="button" @click="emit('openUpdates')">
        {{
          updateVersion
            ? t('about.updateAvailable', { version: updateVersion })
            : t('about.openUpdates')
        }}
      </button>
    </div>

    <div class="about__block">
      <h2 class="about__heading">{{ t('about.privacyHeading') }}</h2>
      <p>{{ t('about.privacy') }}</p>
    </div>

    <a :href="sourceUrl" class="about__source" @click.prevent="openSource">
      {{ t('about.source') }}
    </a>
    <p v-if="sourceError" class="error-notice" role="alert">
      {{ t('about.sourceError', { url: sourceUrl }) }}
    </p>
  </section>
</template>

<style scoped>
.about {
  display: flex;
  flex-direction: column;
  gap: 16px;
  max-width: var(--ts-content-width);
}

.about__hero {
  display: flex;
  align-items: center;
  gap: 14px;
}

.about__icon {
  width: 56px;
  height: 56px;
}

.about__name {
  font-size: 21px;
  font-weight: 500;
  letter-spacing: 0.08em;
}

.about__wordmark {
  font-size: 11px;
  letter-spacing: 0.14em;
  color: var(--ts-text-2);
  margin-top: 3px;
}

.about__block {
  border-top: 1px solid var(--ts-line);
  padding-top: 12px;
}

.about__heading {
  font-size: 12px;
  font-weight: 600;
  color: var(--ts-text-2);
  margin: 0 0 6px;
}

.about p,
.about__guide {
  font-size: 13px;
  margin: 0;
  line-height: 1.6;
}

.about__guide {
  display: grid;
  gap: 8px;
  padding-inline-start: 1.25em;
}

.about__source {
  align-self: flex-start;
  color: var(--ts-blue);
  font-size: 13px;
}

.about__action {
  align-self: flex-start;
  margin-top: 10px;
}
</style>
