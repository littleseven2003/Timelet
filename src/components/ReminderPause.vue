<script setup lang="ts">
import { computed, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import type { PauseDuration } from '../api/entries';
import { useReminders } from '../composables/useReminders';

const props = defineProps<{ now: number; hasReminders: boolean }>();
const { t, locale } = useI18n();
const { snapshot, permission, busy, pause, resume } = useReminders();
const menu = ref<HTMLDetailsElement>();
const trigger = ref<HTMLElement>();
const durations = [15, 60, 'tomorrow'] as const;
const until = computed(() => snapshot.value?.reminderState.pausedUntil);
const paused = computed(() => !!until.value && Date.parse(until.value) > props.now);
const available = computed(
  () =>
    !!snapshot.value &&
    (paused.value ||
      (props.hasReminders &&
        (permission.value?.authorization === 'authorized' ||
          permission.value?.authorization === 'provisional'))),
);

function close() {
  if (menu.value) menu.value.open = false;
  trigger.value?.focus();
}
function outside(event: FocusEvent) {
  if (menu.value && !menu.value.contains(event.relatedTarget as Node | null)) {
    menu.value.open = false;
  }
}
function change(duration: PauseDuration | 'resume') {
  close();
  if (duration === 'resume') void resume();
  else void pause(duration);
}
</script>

<template>
  <details
    v-if="available"
    ref="menu"
    class="pause-menu"
    @focusout="outside"
    @keydown.esc.stop="close"
  >
    <summary
      ref="trigger"
      class="btn"
      :aria-disabled="busy"
      :title="
        paused && until
          ? t('reminder.pausedUntil', {
              time: new Date(until).toLocaleString(locale, {
                dateStyle: 'medium',
                timeStyle: 'short',
              }),
            })
          : undefined
      "
      @click="busy && $event.preventDefault()"
    >
      {{ t(paused ? 'reminder.paused' : 'reminder.pause') }}
    </summary>
    <div class="pause-options">
      <button v-if="paused" class="btn" type="button" :disabled="busy" @click="change('resume')">
        {{ t('reminder.resume') }}
      </button>
      <button
        v-for="duration in durations"
        :key="duration"
        class="btn"
        type="button"
        :disabled="busy"
        @click="change(duration)"
      >
        {{
          t(
            duration === 15
              ? 'reminder.minutes'
              : duration === 60
                ? 'reminder.hour'
                : 'reminder.tomorrow',
            { minutes: duration },
          )
        }}
      </button>
    </div>
  </details>
</template>

<style scoped>
.pause-menu {
  position: relative;
}
.pause-menu summary {
  display: list-item;
  list-style-position: inside;
  font-size: 11px;
  padding: 5px 8px;
  line-height: 20px;
}
.pause-options {
  position: absolute;
  z-index: 2;
  inset-inline-end: 0;
  top: calc(100% + 4px);
  display: grid;
  gap: 4px;
  padding: 5px;
  border: 1px solid var(--ts-line);
  border-radius: 8px;
  background: var(--ts-surface);
  white-space: nowrap;
}
</style>
