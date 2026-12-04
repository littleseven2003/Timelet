<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import type { DisplayUnit, Entry, ReminderSchedule, ScheduledTime } from '../types/entry';
import { previewReminder } from '../api/entries';
import {
  formatEntryScheduleMeta,
  formatEntryText,
  isValidDate,
  parseLocalDate,
} from '../utils/entries';
import DateTimePicker from './DateTimePicker.vue';
import EntryTypeSymbol from './EntryTypeSymbol.vue';
import SegmentedControl from './SegmentedControl.vue';
import ToggleSwitch from './ToggleSwitch.vue';

const draft = defineModel<Entry>({ required: true });
const nearIsle = defineModel<boolean>('nearIsle', { required: true });
const props = defineProps<{
  isNew: boolean;
  now: number;
  busy: boolean;
  blocked?: boolean;
  error?: string;
  nearIsleReplacement?: string;
}>();
const emit = defineEmits<{ save: [entry: Entry]; cancel: [] }>();
const { t, locale } = useI18n();
// 只保留判断“计划是否变化”所需的快照，避免与父组件的对象共享引用。
const hadNotification = !!draft.value.notification;
const original = {
  entryType: draft.value.entryType,
  date: draft.value.date,
  time: draft.value.time ?? null,
  repeat: draft.value.repeat ?? null,
  notificationRevision: draft.value.notification?.revision ?? null,
};
const nameInput = ref<HTMLInputElement>();
const dateButton = ref<HTMLButtonElement>();
const form = ref<HTMLFormElement>();
const calendarOpen = ref(!draft.value.date);
const validation = ref('');
const validTime = computed(() => /^([01]\d|2[0-3]):[0-5]\d$/.test(draft.value.time ?? ''));
const validSchedule = computed(
  () =>
    isValidDate(draft.value.date) &&
    (draft.value.time != null || draft.value.entryType === 'reminder' ? validTime.value : true),
);
const schedule = ref<ReminderSchedule | null>(null);
const previewError = ref('');
const previewLoading = ref(false);
const previewAttempt = ref(0);
const notificationOn = computed(() => !!draft.value.notification);
const renewRule = computed(() => {
  const entry = draft.value;
  return (
    props.isNew ||
    (entry.notification?.revision ?? null) !== original.notificationRevision ||
    entry.entryType !== original.entryType ||
    entry.date !== original.date ||
    (entry.time ?? null) !== original.time ||
    (entry.repeat ?? null) !== original.repeat
  );
});
const previewInputs = computed(() => {
  const { id, entryType, date, time, repeat, notification, archived, createdAt, updatedAt } =
    draft.value;
  return {
    id,
    entryType,
    date,
    time,
    repeat,
    notification,
    archived,
    createdAt,
    updatedAt,
    name: '',
    pinned: false,
  };
});
const previewMinute = computed(() => Math.floor(props.now / 60_000));
watch(
  [previewInputs, previewMinute, previewAttempt],
  async ([entry], _, onCleanup) => {
    let current = true;
    onCleanup(() => {
      current = false;
    });
    schedule.value = null;
    previewError.value = '';
    previewLoading.value = validSchedule.value && !!entry.notification;
    if (!previewLoading.value) return;
    try {
      // 预览与后台调度共用同一份 Rust 日历计算；计划变化时以新的启用时间
      // 试算，避免旧的 enabledAt 把已改到未来的发生过滤掉。
      const result = await previewReminder({
        ...draft.value,
        notification: renewRule.value
          ? { revision: 'preview', enabledAt: new Date().toISOString() }
          : draft.value.notification,
      });
      if (current) schedule.value = result;
    } catch (cause) {
      if (current) previewError.value = String(cause);
    } finally {
      if (current) previewLoading.value = false;
    }
  },
  { immediate: true },
);
const scheduledNext = computed(() => schedule.value?.next ?? null);
const scheduledLatest = computed(() => schedule.value?.latest ?? null);
const nextTiming = computed(() =>
  notificationOn.value && scheduledNext.value
    ? { plannedAt: scheduledNext.value.plannedAt }
    : undefined,
);

// localDate 负责后端算出的本地日历日，plannedAt 负责精确时刻。
// parseLocalDate 使用 setFullYear，避免 new Date(year, ...) 把 1–99 年加 1900。
function scheduledDate(value: ScheduledTime): Date {
  const planned = new Date(value.plannedAt);
  const date = parseLocalDate(value.localDate);
  date.setHours(planned.getHours(), planned.getMinutes(), 0, 0);
  return date;
}
function scheduledDateText(value: ScheduledTime): string {
  return scheduledDate(value).toLocaleDateString(locale.value, { dateStyle: 'medium' });
}
function scheduledTimeText(value: ScheduledTime): string {
  return new Date(value.plannedAt).toLocaleTimeString(locale.value, { timeStyle: 'short' });
}
function scheduledMomentText(value: ScheduledTime): string {
  return `${scheduledDateText(value)} ${scheduledTimeText(value)}`;
}

const preview = computed(() => formatEntryText(draft.value, props.now, t, nextTiming.value));
const previewMeta = computed(() => {
  if (!validSchedule.value) return '';
  if (draft.value.entryType === 'reminder') {
    return draft.value.repeat ? t(`config.repeat.${draft.value.repeat}`) : '';
  }
  const next = scheduledNext.value;
  if (notificationOn.value && next) {
    const repeat = draft.value.repeat ? `${t(`config.repeat.${draft.value.repeat}`)} · ` : '';
    const prefix = draft.value.repeat ? `${t('config.nextOccurrence')} ` : '';
    const time = draft.value.time ? ` · ${scheduledTimeText(next)}` : '';
    return `${repeat}${prefix}${scheduledDateText(next)}${time}`;
  }
  return formatEntryScheduleMeta(draft.value, props.now, t, nextTiming.value);
});
const scheduleIssue = computed(() => {
  if (draft.value.entryType === 'reminder' && !validSchedule.value) {
    return t('reminder.requireDateTime');
  }
  if (draft.value.time != null && !validTime.value) return t('config.invalidTime');
  return '';
});
const notificationHint = computed(() => {
  if (!notificationOn.value) return '';
  if (draft.value.entryType === 'elapsed') {
    return t('reminder.elapsedHint', { time: draft.value.time ?? '09:00' });
  }
  if (!draft.value.time) return t('reminder.dateOnlyHint');
  if (!draft.value.repeat) return t('reminder.singleHint', { time: draft.value.time });
  return '';
});
const types = computed(() => [
  { value: 'countdown', label: t('config.typeCountdown') },
  { value: 'elapsed', label: t('config.typeElapsed') },
  { value: 'reminder', label: t('config.typeReminder') },
]);
const units = computed(() =>
  ['day', 'week', 'month', 'year'].map((value) => ({ value, label: t(`config.unit.${value}`) })),
);
const repeats = computed(() =>
  ['none', 'daily', 'workday'].map((value) => ({ value, label: t(`config.repeat.${value}`) })),
);
const dateLabel = computed(() => {
  if (draft.value.entryType === 'elapsed') return t('config.startDate');
  if (draft.value.entryType === 'reminder') return t('reminder.dateAndTime');
  return t(draft.value.time && draft.value.repeat ? 'config.firstDate' : 'config.targetDate');
});
const canSave = computed(() => !!draft.value.name.trim() && validSchedule.value);

function newNotificationRule() {
  return { revision: crypto.randomUUID(), enabledAt: new Date().toISOString() };
}

function toggleNotification(enabled: boolean) {
  if (enabled) {
    draft.value.notification = newNotificationRule();
    return;
  }
  // 关闭一个原本已启用的规则时写 null；原本就没有规则时恢复为空，
  // 这样“打开又关闭”不会留下多余字段，也不会把已保存的规则误删。
  draft.value.notification = hadNotification ? null : undefined;
}

function changeType(type: string) {
  if (type === draft.value.entryType) return;
  draft.value.entryType = type as Entry['entryType'];
  if (type === 'elapsed') draft.value.repeat = undefined;
  if (type === 'reminder') {
    if (!validTime.value) draft.value.time = '09:00';
    // 新建或从其他类型切换为提醒时默认开启；编辑既有提醒时尊重其已保存的开关。
    if (!draft.value.notification && (props.isNew || original.entryType !== 'reminder')) {
      draft.value.notification = newNotificationRule();
    }
    calendarOpen.value = true;
  }
}
function toggleTime(enabled: boolean) {
  draft.value.time = enabled ? '09:00' : undefined;
  if (!enabled) draft.value.repeat = undefined;
  if (enabled) calendarOpen.value = true;
}
function chooseDate(date: string) {
  draft.value.date = date;
  if (!draft.value.time) {
    calendarOpen.value = false;
    void nextTick(() => dateButton.value?.focus());
  }
}
function submit() {
  if (props.busy || props.blocked) return;
  if (!canSave.value) {
    validation.value = scheduleIssue.value || t('config.saveHint');
    return;
  }
  validation.value = '';
  emit('save', {
    ...draft.value,
    name: draft.value.name.trim(),
    repeat:
      draft.value.entryType !== 'elapsed' && draft.value.time ? draft.value.repeat : undefined,
    notification:
      draft.value.notification && renewRule.value
        ? newNotificationRule()
        : draft.value.notification,
    updatedAt: new Date().toISOString(),
  });
}
onMounted(() => nameInput.value?.focus());
defineExpose({ submit: () => form.value?.requestSubmit() });
</script>

<template>
  <form ref="form" class="editor" @submit.prevent="submit">
    <header>
      <span class="eyebrow">TIMELET</span>
      <h1>{{ t(isNew ? 'config.addEntry' : 'config.editEntry') }}</h1>
    </header>
    <fieldset :disabled="busy">
      <div class="field">
        <span id="type-label">{{ t('config.fieldType') }}</span
        ><SegmentedControl
          :model-value="draft.entryType"
          :options="types"
          aria-labelledby="type-label"
          @update:model-value="changeType"
          ><template #option="{ option }"
            ><EntryTypeSymbol :type="option.value as Entry['entryType']" />{{
              option.label
            }}</template
          ></SegmentedControl
        >
      </div>
      <div class="field">
        <label for="entry-name">{{ t('config.fieldName') }}</label
        ><input
          id="entry-name"
          ref="nameInput"
          v-model="draft.name"
          class="text-input title-input"
          type="text"
          required
          maxlength="30"
          :placeholder="t('config.namePlaceholder')"
        />
      </div>
      <div class="field">
        <span id="date-label">{{ dateLabel }}</span>
        <button
          ref="dateButton"
          type="button"
          class="date-button"
          aria-labelledby="date-label chosen-date"
          :aria-expanded="calendarOpen"
          aria-controls="entry-calendar"
          @click="calendarOpen = !calendarOpen"
        >
          <span id="chosen-date"
            >{{ draft.date || t('config.chooseDate')
            }}<template v-if="draft.time"> · {{ draft.time }}</template></span
          ><span aria-hidden="true">{{ calendarOpen ? '−' : '+' }}</span>
        </button>
        <div v-if="calendarOpen" id="entry-calendar">
          <DateTimePicker
            :date="draft.date"
            :time="draft.time ?? null"
            :with-time="!!draft.time"
            :past="draft.entryType === 'elapsed'"
            @update:date="chooseDate"
            @update:time="draft.time = $event"
          />
        </div>
        <label v-if="draft.entryType !== 'reminder'" class="inline-field"
          ><span>{{ t('config.includeTime') }}</span
          ><ToggleSwitch :model-value="!!draft.time" @update:model-value="toggleTime"
        /></label>
        <small v-if="scheduleIssue" class="field-hint">{{ scheduleIssue }}</small>
      </div>
      <div v-if="draft.time && draft.entryType !== 'elapsed'" class="field frequency-field">
        <span id="repeat-label">{{ t('config.fieldRepeat') }}</span
        ><SegmentedControl
          :model-value="draft.repeat ?? 'none'"
          :options="repeats"
          aria-labelledby="repeat-label"
          @update:model-value="
            draft.repeat = $event === 'none' ? undefined : ($event as Entry['repeat'])
          "
        /><small v-if="notificationOn && draft.repeat === 'workday'">{{
          t('reminder.repeatHint')
        }}</small
        ><small v-else-if="!notificationOn">{{ t('config.repeatHint') }}</small>
      </div>
      <div class="field">
        <label class="inline-field">
          <span>{{ t('reminder.notification') }}</span>
          <ToggleSwitch :model-value="notificationOn" @update:model-value="toggleNotification" />
        </label>
        <small v-if="notificationOn && notificationHint">{{ notificationHint }}</small>
      </div>
      <div class="semantic-preview" aria-live="polite">
        <EntryTypeSymbol :type="draft.entryType" />
        <div>
          <strong>{{ draft.name || t('config.previewName') }}</strong
          ><span
            >{{ preview || t(previewLoading ? 'common.loading' : 'config.previewDays')
            }}<template v-if="previewMeta"> · {{ previewMeta }}</template></span
          >
          <span v-if="notificationOn && previewLoading">{{ t('common.loading') }}</span>
          <span v-else-if="notificationOn && scheduledNext">
            {{ t('reminder.nextNotification', { time: scheduledMomentText(scheduledNext) }) }}
          </span>
          <span v-else-if="notificationOn && scheduledLatest">
            {{ t('reminder.lastNotification', { time: scheduledMomentText(scheduledLatest) }) }}
          </span>
          <span v-else-if="notificationOn && validSchedule && !previewError">
            {{ t('reminder.noUpcoming') }}
          </span>
          <span v-if="previewError">
            {{ t('reminder.previewError') }}
            <button type="button" class="btn" :title="previewError" @click="previewAttempt++">
              {{ t('common.retry') }}
            </button>
          </span>
        </div>
      </div>
      <details class="more">
        <summary>{{ t('config.showMore') }}</summary>
        <div v-if="!draft.time" class="field">
          <span id="unit-label">{{ t('config.fieldUnit') }}</span
          ><SegmentedControl
            :model-value="draft.displayUnit ?? 'day'"
            :options="units"
            aria-labelledby="unit-label"
            @update:model-value="draft.displayUnit = $event as DisplayUnit"
          />
        </div>
        <label class="inline-field"
          ><span>{{ t('config.fieldPinned') }}</span
          ><ToggleSwitch v-model="draft.pinned"
        /></label>
        <label class="inline-field"
          ><span>{{ t('config.fieldNearIsle') }}</span
          ><ToggleSwitch v-model="nearIsle"
        /></label>
        <small class="option-hint">
          {{
            nearIsle && nearIsleReplacement
              ? t('config.nearIsleReplaceHint', { name: nearIsleReplacement })
              : t('config.nearIsleHint')
          }}
        </small>
        <div class="field">
          <label for="entry-note">{{ t('config.fieldNote') }}</label
          ><textarea
            id="entry-note"
            v-model="draft.note"
            class="text-input"
            rows="3"
            maxlength="500"
            :placeholder="t('config.notePlaceholder')"
          />
        </div>
      </details>
    </fieldset>
    <p v-if="error || validation" class="error-notice" role="alert">{{ error || validation }}</p>
    <footer class="editor-actions">
      <small>{{ scheduleIssue || t('config.saveHint') }}</small
      ><button class="btn" type="button" :disabled="busy" @click="emit('cancel')">
        {{ t('config.cancel') }}</button
      ><button class="btn btn--primary" type="submit" :disabled="busy || blocked || !canSave">
        {{ busy ? t('common.saving') : t(isNew ? 'config.createEntry' : 'config.saveChanges') }}
      </button>
    </footer>
  </form>
</template>

<style scoped>
.editor {
  max-width: 540px;
  margin: 0 auto;
}
header {
  margin-bottom: 24px;
}
h1 {
  font-size: 24px;
  font-weight: 500;
  margin: 8px 0 0;
}
.eyebrow {
  font-size: 10px;
  letter-spacing: 0.18em;
  color: var(--ts-text-2);
}
fieldset {
  border: 0;
  padding: 0;
  margin: 0;
  min-width: 0;
}
.field {
  display: grid;
  gap: 9px;
  margin-bottom: 20px;
  font-size: 12px;
}
.field > span,
.field > label {
  color: var(--ts-text-2);
}
.title-input {
  font-size: 18px;
  padding: 12px;
}
.inline-field {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 12px;
  gap: 12px;
  padding: 7px 0;
  color: var(--ts-text-2);
}
.date-button {
  display: flex;
  align-items: center;
  justify-content: space-between;
  width: 100%;
  text-align: left;
  padding: 12px;
  border: 1px solid var(--ts-line);
  background: var(--ts-surface);
  border-radius: 8px;
  color: var(--ts-text);
  cursor: pointer;
}
.semantic-preview {
  display: flex;
  gap: 14px;
  align-items: center;
  padding: 16px;
  background: var(--ts-focus);
  border-radius: 10px 10px 20px 10px;
  color: var(--ts-blue);
}
.semantic-preview :deep(.type-symbol) {
  width: 26px;
  height: 26px;
}
.semantic-preview > div {
  display: grid;
  gap: 7px;
  min-width: 0;
}
.semantic-preview strong {
  font-size: 13px;
  color: var(--ts-text);
  overflow-wrap: anywhere;
  font-weight: 500;
}
.semantic-preview span {
  font-size: 11px;
  line-height: 1.7;
}
.more {
  margin-top: 18px;
  border-bottom: 1px solid var(--ts-line);
}
summary {
  padding: 10px 0 18px;
  cursor: pointer;
  font-size: 12px;
  color: var(--ts-text-2);
}
.more .field {
  margin-top: 16px;
}
.frequency-field small,
.more small,
.option-hint,
.field-hint {
  color: var(--ts-text-2);
  line-height: 1.6;
}
.option-hint {
  display: block;
  margin: -2px 0 8px;
}
.editor-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 9px;
  padding: 20px 0 6px;
}
.editor-actions small {
  flex: 1;
  font-size: 10px;
  min-width: 110px;
  color: var(--ts-text-2);
}
</style>
