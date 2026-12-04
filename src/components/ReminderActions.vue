<script setup lang="ts">
import { ref } from 'vue';
import { useI18n } from 'vue-i18n';
import type { Entry, Occurrence } from '../types/entry';
import type { SnoozeMinutes } from '../api/entries';
import { useReminders } from '../composables/useReminders';

const props = defineProps<{ entry: Entry; occurrence: Occurrence; disabled?: boolean }>();
const emit = defineEmits<{ completing: [operation: Promise<boolean>] }>();
const { t, locale } = useI18n();
const { busy, complete, snooze, retry } = useReminders();
const intervals = [5, 10, 30] as const;
const snoozeMenu = ref<HTMLDetailsElement>();
const snoozeSummary = ref<HTMLElement>();

function markComplete() {
  emit('completing', complete(props.entry, props.occurrence));
}

function postpone(minutes: SnoozeMinutes) {
  if (snoozeMenu.value) snoozeMenu.value.open = false;
  snoozeSummary.value?.focus();
  void snooze(props.entry, props.occurrence, minutes);
}
</script>

<template>
  <div class="reminder-actions">
    <p
      v-if="occurrence.delivery === 'failed' || occurrence.delivery === 'needsConfirmation'"
      role="status"
    >
      {{ t(`reminder.delivery.${occurrence.delivery}`) }}
      <span v-if="occurrence.lastError">{{ occurrence.lastError }}</span>
    </p>
    <p v-else-if="occurrence.effectiveAt !== occurrence.plannedAt">
      {{
        t('reminder.snoozedUntil', {
          time: new Date(occurrence.effectiveAt).toLocaleString(locale, {
            dateStyle: 'medium',
            timeStyle: 'short',
          }),
        })
      }}
    </p>
    <div class="reminder-controls">
      <button class="btn" type="button" :disabled="disabled || busy" @click="markComplete">
        {{ t('reminder.complete') }}
      </button>
      <details ref="snoozeMenu" class="snooze-menu">
        <summary
          ref="snoozeSummary"
          class="btn"
          :aria-disabled="disabled || busy"
          @click="(disabled || busy) && $event.preventDefault()"
        >
          {{ t('reminder.snooze') }}
        </summary>
        <div class="snooze-options">
          <button
            v-for="minutes in intervals"
            :key="minutes"
            class="btn"
            type="button"
            :disabled="disabled || busy"
            @click="postpone(minutes)"
          >
            {{ t('reminder.minutes', { minutes }) }}
          </button>
        </div>
      </details>
      <button
        v-if="occurrence.delivery === 'failed' || occurrence.delivery === 'needsConfirmation'"
        class="btn"
        type="button"
        :disabled="disabled || busy"
        @click="retry(entry, occurrence)"
      >
        {{ t(occurrence.delivery === 'failed' ? 'common.retry' : 'reminder.recheck') }}
      </button>
    </div>
  </div>
</template>

<style scoped>
.reminder-actions {
  margin: 5px 0 8px;
}
.reminder-actions p {
  color: var(--ts-text-2);
  font-size: 11px;
  margin: 6px 0;
  overflow-wrap: anywhere;
}
.reminder-controls {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
}
.reminder-controls .btn {
  font-size: 11px;
  padding: 5px 8px;
}
.snooze-menu {
  position: relative;
}
.snooze-menu summary {
  display: list-item;
  list-style-position: inside;
  line-height: 20px;
}
.snooze-options {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  padding-top: 4px;
}
</style>
