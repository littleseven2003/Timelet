<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import type {
  DisplayUnit,
  Entry,
  EntryGroup,
  ReminderSchedule,
  ScheduledTime,
} from '../types/entry';
import { useReminders } from '../composables/useReminders';
import { canNotify, nextMorning, tomorrow, isPastSingleReminder } from '../utils/entryDraft';
import { previewReminder } from '../api/entries';
import {
  formatEntryScheduleMeta,
  formatEntryText,
  isValidDate,
  parseLocalDate,
  notificationIsTarget,
} from '../utils/entries';
import {
  applyEntryTemplate,
  entryTemplates,
  templateSnapshot,
  type EntryTemplate,
} from '../utils/entryTemplates';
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
  groups: EntryGroup[];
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
  notificationOptions: {
    countdownStages: !!draft.value.notification?.countdownStages,
    anniversary: !!draft.value.notification?.anniversary,
    hundredDays: !!draft.value.notification?.hundredDays,
  },
};
const nameInput = ref<HTMLInputElement>();
const dateButton = ref<HTMLButtonElement>();
const calendarOpen = ref(false);
const templatesOpen = ref(false);
const nameTouched = ref(false);
const templateHistory = ref<ReturnType<typeof templateSnapshot>[]>([]);
const {
  permission,
  permissionBusy,
  permissionError,
  requestPermission,
  openNotificationSettings,
  refreshPermission,
} = useReminders();
const authorized = computed(() => canNotify(permission.value) && !permissionError.value);
const isMac = /Mac/i.test(navigator.platform);
const permissionText = computed(() => {
  if (permissionError.value) return t('reminder.permissionReadFailed');
  if (!permission.value) return t('common.loading');
  if (!permission.value.supported)
    return t(isMac ? 'reminder.permission.unbundled' : 'reminder.permission.unsupported');
  return t('reminder.permission.' + permission.value.authorization);
});
const missingGroup = computed(
  () => !!draft.value.groupId && !props.groups.some((group) => group.id === draft.value.groupId),
);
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
const notificationOn = computed(() => authorized.value && !!draft.value.notification);
const renewRule = computed(() => {
  const entry = draft.value;
  return (
    props.isNew ||
    (entry.notification?.revision ?? null) !== original.notificationRevision ||
    entry.entryType !== original.entryType ||
    entry.date !== original.date ||
    (entry.time ?? null) !== original.time ||
    (entry.repeat ?? null) !== original.repeat ||
    !!entry.notification?.countdownStages !== original.notificationOptions.countdownStages ||
    !!entry.notification?.anniversary !== original.notificationOptions.anniversary ||
    !!entry.notification?.hundredDays !== original.notificationOptions.hundredDays
  );
});
// 仅在新建或修改计划时拦截，允许给已处理的旧提醒编辑名称和备注。
const pastReminder = computed(
  () => validSchedule.value && renewRule.value && isPastSingleReminder(draft.value, props.now),
);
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
  [previewInputs, previewMinute, previewAttempt, notificationOn, pastReminder],
  async (_, __, onCleanup) => {
    let current = true;
    onCleanup(() => {
      current = false;
    });
    schedule.value = null;
    previewError.value = '';
    previewLoading.value = validSchedule.value && notificationOn.value && !pastReminder.value;
    if (!previewLoading.value) return;
    try {
      // 预览与后台调度共用同一份 Rust 日历计算；计划变化时以新的启用时间
      // 试算，避免旧的 enabledAt 把已改到未来的发生过滤掉。规则修订只替换
      // 修订标识和启用时间，已经选择的阶段/周年/百天选项必须原样保留。
      const result = await previewReminder({
        ...draft.value,
        notification: renewRule.value
          ? {
              ...(draft.value.notification ?? {}),
              revision: 'preview',
              enabledAt: new Date().toISOString(),
            }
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
const nextTiming = computed(() => {
  if (!notificationOn.value || !scheduledNext.value) return undefined;
  const entry = draft.value;
  if (entry.entryType === 'reminder' || notificationIsTarget(entry)) {
    return { plannedAt: scheduledNext.value.plannedAt };
  }
  return undefined;
});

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

const preview = computed(() =>
  validSchedule.value ? formatEntryText(draft.value, props.now, t, nextTiming.value) : '',
);
const previewMeta = computed(() => {
  if (!validSchedule.value) return '';
  if (draft.value.entryType === 'reminder') {
    return draft.value.repeat ? t(`config.repeat.${draft.value.repeat}`) : '';
  }
  // 倒数日展示目标日（循环时展示下一次发生）、正数日展示原始锚点；
  // 下一次通知（含提前阶段或里程碑）只在下方通知行展示，不覆盖展示目标。
  return formatEntryScheduleMeta(draft.value, props.now, t, nextTiming.value);
});
const scheduleIssue = computed(() => {
  if (draft.value.time != null && !validTime.value) return t('config.invalidTime');
  if (pastReminder.value) return t('reminder.pastSingle');
  if (!isValidDate(draft.value.date)) return t('config.missingDate');
  if (draft.value.entryType === 'reminder' && !validTime.value) return t('config.invalidTime');
  return '';
});
const notificationHint = computed(() => {
  if (!notificationOn.value || !validSchedule.value || pastReminder.value) return '';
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
const repeats = computed(() => {
  // 纯日期倒数日仅开放周/月/年，避免“每天/工作日”无时刻时永远显示今天
  const values =
    draft.value.entryType === 'countdown' && !draft.value.time
      ? ['none', 'weekly', 'monthly', 'yearly']
      : ['none', 'daily', 'workday', 'weekly', 'monthly', 'yearly'];
  return values.map((value) => ({
    value,
    label: t(`config.repeat.${value}`),
  }));
});
const dateLabel = computed(() => {
  if (draft.value.entryType === 'elapsed') return t('config.startDate');
  if (draft.value.entryType === 'reminder') return t('reminder.dateAndTime');
  return t(draft.value.repeat ? 'config.firstDate' : 'config.targetDate');
});
const saveIssue = computed(() => {
  if (props.blocked) return t('common.loadError');
  if (!draft.value.name.trim()) return t('config.missingName');
  if (scheduleIssue.value) return scheduleIssue.value;
  return missingGroup.value ? t('config.groupRemovedHint') : '';
});
const canSave = computed(
  () => !props.busy && !props.blocked && !permissionBusy.value && !saveIssue.value,
);

function newNotificationRule(now = Date.now()) {
  return { revision: crypto.randomUUID(), enabledAt: new Date(now).toISOString() };
}

type NotificationOption = 'countdownStages' | 'anniversary' | 'hundredDays';

// 每次替换整个规则对象，确保预览监听能感知选项变化；关闭的选项直接移除，
// 与后端“缺失即为 false”的序列化保持一致。
function setNotificationOption(option: NotificationOption, enabled: boolean) {
  const rule = draft.value.notification;
  if (!rule) return;
  const next = { ...rule };
  if (enabled) next[option] = true;
  else delete next[option];
  draft.value.notification = next;
}

// 切换类型时只保留当前类型支持的附加通知选项。
function clearNotificationOptions(type: Entry['entryType']) {
  const rule = draft.value.notification;
  if (!rule) return;
  const next = { ...rule };
  if (type !== 'countdown') delete next.countdownStages;
  if (type !== 'elapsed') {
    delete next.anniversary;
    delete next.hundredDays;
  }
  draft.value.notification = next;
}

function applyTemplate(template: EntryTemplate) {
  templateHistory.value.push(templateSnapshot(draft.value));
  draft.value = applyEntryTemplate(
    draft.value,
    template,
    t(`entryTemplates.${template}`),
    props.now,
  );
  calendarOpen.value = false;
}

function undoTemplate() {
  const before = templateHistory.value.pop();
  if (!before) return;
  Object.assign(draft.value, before);
  calendarOpen.value = false;
}

function toggleNotification(enabled: boolean) {
  if (enabled) {
    if (authorized.value && !draft.value.notification)
      draft.value.notification = newNotificationRule();
    return;
  }
  // 关闭一个原本已启用的规则时写 null；原本就没有规则时恢复为空，
  // 这样“打开又关闭”不会留下多余字段，也不会把已保存的规则误删。
  draft.value.notification = hadNotification ? null : undefined;
}

function changeRepeat(value: string) {
  draft.value.repeat = value === 'none' ? undefined : (value as Entry['repeat']);
}

function changeGroup(event: Event) {
  const value = (event.target as HTMLSelectElement).value;
  draft.value.groupId = value || undefined;
}

function changeType(type: string) {
  if (type === draft.value.entryType) return;
  draft.value.entryType = type as Entry['entryType'];
  if (type === 'elapsed') draft.value.repeat = undefined;
  clearNotificationOptions(type as Entry['entryType']);
  if (type === 'reminder') {
    if (props.isNew && !draft.value.date && !draft.value.time)
      Object.assign(draft.value, nextMorning(Date.now()));
    if (!draft.value.time) draft.value.time = '09:00';
    // 新建或从其他类型切换为提醒时默认开启；编辑既有提醒时尊重其已保存的开关。
    if (
      authorized.value &&
      !templateHistory.value.length &&
      !draft.value.notification &&
      (props.isNew || original.entryType !== 'reminder')
    ) {
      draft.value.notification = newNotificationRule();
    }
  }
}
function toggleTime(enabled: boolean) {
  draft.value.time = enabled ? '09:00' : undefined;
  if (!enabled && (draft.value.repeat === 'daily' || draft.value.repeat === 'workday')) {
    draft.value.repeat = undefined;
  }
  if (enabled) calendarOpen.value = true;
}
function chooseDate(date: string) {
  draft.value.date = date;
  if (!draft.value.time) closeCalendar();
}
function onCalendarEscape(event: KeyboardEvent) {
  if (!calendarOpen.value) return;
  event.preventDefault();
  closeCalendar();
}
function closeCalendar() {
  calendarOpen.value = false;
  void nextTick(() => dateButton.value?.focus());
}
function entryForSave(): Entry | undefined {
  const now = Date.now();
  if (!canSave.value || (renewRule.value && isPastSingleReminder(draft.value, now))) return;
  return {
    ...draft.value,
    name: draft.value.name.trim(),
    repeat:
      draft.value.entryType !== 'elapsed' &&
      (draft.value.time || (draft.value.repeat !== 'daily' && draft.value.repeat !== 'workday'))
        ? draft.value.repeat
        : undefined,
    notification:
      draft.value.notification && renewRule.value
        ? { ...draft.value.notification, ...newNotificationRule(now) }
        : draft.value.notification,
    updatedAt: new Date().toISOString(),
  };
}
function submit() {
  const entry = entryForSave();
  if (entry) emit('save', entry);
}
onMounted(() => nameInput.value?.focus());
defineExpose({ canSave, entryForSave });
</script>

<template>
  <form class="editor" @submit.prevent="submit" @keydown.esc="onCalendarEscape">
    <fieldset :disabled="busy || permissionBusy">
      <header>
        <h1>{{ t(isNew ? 'config.addEntry' : 'config.editEntry') }}</h1>
        <button
          v-if="isNew"
          id="entry-templates-label"
          class="btn btn--quiet"
          type="button"
          :aria-expanded="templatesOpen"
          @click="templatesOpen = !templatesOpen"
        >
          {{ t('entryTemplates.label') }} {{ templatesOpen ? '−' : '+' }}
        </button>
      </header>
      <div v-if="templatesOpen" class="field">
        <div class="template-actions" role="group" aria-labelledby="entry-templates-label">
          <button
            v-for="template in entryTemplates"
            :key="template"
            type="button"
            class="btn"
            @click="applyTemplate(template)"
          >
            {{ t(`entryTemplates.${template}`) }}
          </button>
          <button
            v-if="templateHistory.length"
            type="button"
            class="btn btn--quiet"
            @click="undoTemplate"
          >
            {{ t('entryTemplates.undo') }}
          </button>
        </div>
      </div>
      <div class="field type-field">
        <span class="sr-only" id="type-label">{{ t('config.fieldType') }}</span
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
          :aria-invalid="nameTouched && !draft.name.trim()"
          @blur="nameTouched = true"
          maxlength="30"
          :placeholder="t('config.namePlaceholder')"
        />
        <small v-if="nameTouched && !draft.name.trim()" class="field-hint">{{
          t('config.missingName')
        }}</small>
      </div>
      <div class="field">
        <div class="date-heading">
          <span id="date-label">{{ dateLabel }}</span>
          <label v-if="draft.entryType !== 'reminder'" class="inline-field"
            ><span>{{ t('config.includeTime') }}</span
            ><ToggleSwitch :model-value="!!draft.time" @update:model-value="toggleTime"
          /></label>
        </div>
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
            :single-reminder="draft.entryType === 'reminder' && !draft.repeat"
            :past="draft.entryType === 'elapsed'"
            @close="closeCalendar"
            @update:date="chooseDate"
            @update:time="draft.time = $event"
          />
        </div>
        <small
          v-if="scheduleIssue && (draft.date || draft.name.trim())"
          class="field-hint"
          role="alert"
          >{{ scheduleIssue }}</small
        >
        <div v-if="pastReminder" class="template-actions past-actions">
          <button type="button" class="btn" @click="chooseDate(tomorrow(Date.now()))">
            {{ t('reminder.moveTomorrow') }}
          </button>
          <button type="button" class="btn" @click="toggleNotification(false)">
            {{ t('reminder.recordOnly') }}
          </button>
        </div>
      </div>
      <div v-if="draft.entryType !== 'elapsed'" class="field frequency-field">
        <span id="entry-repeat-label">{{ t('config.fieldRepeat') }}</span>
        <SegmentedControl
          id="entry-repeat"
          :options="repeats"
          :model-value="draft.repeat ?? 'none'"
          aria-labelledby="entry-repeat-label"
          @update:model-value="changeRepeat"
        />
        <small v-if="notificationOn && draft.repeat === 'workday'">{{
          t('reminder.repeatHint')
        }}</small
        ><small v-else-if="draft.repeat === 'monthly' || draft.repeat === 'yearly'">{{
          t('config.repeatHint')
        }}</small>
      </div>
      <div class="field notification-field">
        <label class="inline-field">
          <span>{{ t('reminder.notification') }}</span>
          <ToggleSwitch
            :model-value="!!draft.notification"
            :disabled="!permission?.supported || (!authorized && !draft.notification)"
            aria-describedby="entry-permission"
            @update:model-value="toggleNotification"
          />
        </label>
        <small id="entry-permission" role="status">{{ permissionText }}</small>
        <div
          v-if="!authorized && (permissionError || permission?.supported)"
          class="template-actions"
        >
          <button v-if="permissionError" class="btn" type="button" @click="refreshPermission">
            {{ t('common.retry') }}
          </button>
          <button
            v-else-if="permission?.authorization === 'notDetermined'"
            type="button"
            class="btn"
            @click="requestPermission"
          >
            {{ t('reminder.requestPermission') }}
          </button>
          <button v-else type="button" class="btn" @click="openNotificationSettings">
            {{ t('reminder.openSystemSettings') }}
          </button>
        </div>
        <small v-if="notificationHint">{{ notificationHint }}</small>
        <small v-else-if="authorized && draft.entryType === 'reminder' && !draft.notification">{{
          t('reminder.recordOnlyHint')
        }}</small>
        <template v-if="notificationOn && draft.entryType === 'countdown'">
          <label class="inline-field"
            ><span>{{ t('reminder.countdownStages') }}</span
            ><ToggleSwitch
              :model-value="!!draft.notification?.countdownStages"
              @update:model-value="setNotificationOption('countdownStages', $event)"
          /></label>
          <small class="option-hint">{{ t('reminder.countdownStagesHint') }}</small>
        </template>
        <template v-else-if="notificationOn && draft.entryType === 'elapsed'">
          <label class="inline-field"
            ><span>{{ t('reminder.anniversary') }}</span
            ><ToggleSwitch
              :model-value="!!draft.notification?.anniversary"
              @update:model-value="setNotificationOption('anniversary', $event)"
          /></label>
          <small class="option-hint">{{ t('reminder.anniversaryHint') }}</small>
          <label class="inline-field"
            ><span>{{ t('reminder.hundredDays') }}</span
            ><ToggleSwitch
              :model-value="!!draft.notification?.hundredDays"
              @update:model-value="setNotificationOption('hundredDays', $event)"
          /></label>
          <small class="option-hint">{{ t('reminder.hundredDaysHint') }}</small>
        </template>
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
          <span v-else-if="notificationOn && validSchedule && !previewError && !pastReminder">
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
          ><ToggleSwitch v-model="nearIsle" aria-describedby="entry-near-isle-hint"
        /></label>
        <small id="entry-near-isle-hint" class="option-hint">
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
        <div v-if="groups.length || missingGroup" class="field">
          <label for="entry-group">{{ t('config.fieldGroup') }}</label>
          <div class="select-wrap">
            <select
              id="entry-group"
              class="text-input"
              :value="draft.groupId ?? ''"
              :title="groups.find((group) => group.id === draft.groupId)?.name"
              @change="changeGroup"
            >
              <option value="">{{ t('config.noGroup') }}</option>
              <option v-if="missingGroup" :value="draft.groupId" disabled>
                {{ t('config.groupRemoved') }}
              </option>
              <option v-for="group in groups" :key="group.id" :value="group.id">
                {{ group.name }}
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
          <small v-if="missingGroup" class="field-hint">{{ t('config.groupRemovedHint') }}</small>
        </div>
      </details>
    </fieldset>
    <footer class="editor-actions">
      <small v-if="error" role="alert" class="field-hint">{{ error }}</small>
      <small v-else-if="saveIssue" role="status">{{ saveIssue }}</small
      ><button class="btn" type="button" :disabled="busy" @click="emit('cancel')">
        {{ t('config.cancel') }}</button
      ><button class="btn btn--primary" type="submit" :disabled="!canSave">
        {{ busy ? t('common.saving') : t(isNew ? 'config.createEntry' : 'config.saveChanges') }}
      </button>
    </footer>
  </form>
</template>

<style scoped>
.editor {
  max-width: var(--ts-content-width);
  height: 100%;
  display: flex;
  flex-direction: column;
}
header,
.date-heading {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}
header {
  margin-bottom: 10px;
}
h1 {
  font-size: 19px;
  font-weight: 500;
  line-height: 26px;
  margin: 0;
}
fieldset {
  flex: 1;
  min-height: 0;
  min-width: 0;
  overflow: auto;
  border: 0;
  padding: 4px 10px 12px;
  margin: 0 -10px;
}
.field {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  gap: 5px;
  margin-bottom: 12px;
  font-size: 13px;
}
.date-heading .inline-field {
  font-size: 12px;
  padding: 0;
  gap: 6px;
}
.field > span,
.field > label {
  font-size: 13px;
  font-weight: 500;
  color: var(--ts-text);
}
.title-input {
  font-size: 15px;
  padding: 9px 11px;
}
.frequency-field :deep(.seg) {
  flex-wrap: wrap;
}
.frequency-field :deep(.seg__item) {
  flex: 1 0 auto;
}
.template-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}
.inline-field {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-size: 13px;
  font-weight: 500;
  gap: 12px;
  padding: 6px 0;
  color: var(--ts-text);
}
.date-button {
  font-size: 15px;
  font-weight: 500;
  font-variant-numeric: tabular-nums;
  display: flex;
  align-items: center;
  justify-content: space-between;
  width: 100%;
  text-align: left;
  padding: 10px 12px;
  border: 1px solid var(--ts-line);
  background: var(--ts-surface);
  border-radius: 8px;
  color: var(--ts-text);
  cursor: pointer;
}
.date-button:hover:not(:disabled) {
  background: var(--ts-hover);
}
.semantic-preview {
  display: flex;
  gap: 14px;
  align-items: center;
  padding: 10px 12px;
  background: var(--ts-focus);
  border: 1px solid var(--ts-line);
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
  margin-top: 8px;
  border-bottom: 1px solid var(--ts-line);
}
summary {
  padding: 10px 0;
  cursor: pointer;
  font-size: 12px;
  color: var(--ts-text-2);
}
.more .field {
  margin-top: 16px;
}
.field small,
.option-hint,
.field-hint {
  font-size: 11.5px;
  font-weight: 400;
  color: var(--ts-text-2);
  line-height: 1.5;
}
.option-hint {
  display: block;
  margin: 0 0 4px;
}
.editor-actions {
  flex: none;
  display: flex;
  justify-content: flex-end;
  align-items: center;
  gap: 8px;
  padding-top: 10px;
  border-top: 1px solid var(--ts-line);
  background: var(--ts-surface);
}
.editor-actions small {
  flex: 1;
  min-width: 0;
  font-size: 12px;
  line-height: 1.4;
  color: var(--ts-text-2);
  overflow-wrap: anywhere;
  overflow: auto;
  max-height: 4.2em;
}
.editor .field-hint {
  color: var(--ts-coral);
}
@media (max-width: 650px) {
  .editor-actions {
    flex-wrap: wrap;
  }
  .editor-actions small {
    flex-basis: 100%;
  }
  .editor-actions .btn,
  header .btn {
    padding-inline: 7px;
  }
  .field :deep(.seg__item) {
    font-size: 12px;
    padding-inline: 3px;
    white-space: normal;
  }
  .frequency-field :deep(.seg__item) {
    overflow-wrap: anywhere;
  }
  .type-field :deep(.seg__item) {
    flex-direction: column;
    font-size: 11px;
    gap: 3px;
  }
  .type-field :deep(.seg),
  .frequency-field :deep(.seg) {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }
  .frequency-field :deep(.seg:has(:nth-child(4):last-child)) {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}
@media (max-width: 355px) {
  h1 {
    font-size: 16px;
  }
  header .btn {
    font-size: 11px;
  }
  .type-field :deep(.seg__item) {
    font-size: 10px;
    padding-inline: 1px;
  }
}
</style>
