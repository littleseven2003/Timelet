<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { useClock } from '../composables/useClock';
import { normalizeTime, reminderShortcut } from '../utils/entryDraft';
import { dateIso } from '../utils/entries';

// 自研日期（可选时刻）选择器，替代原生控件；不引入第三方依赖
const props = defineProps<{
  /** ISO 日期（YYYY-MM-DD） */
  date: string;
  /** 时刻（HH:mm），withTime 为 false 时忽略 */
  time: string | null;
  /** 是否启用时刻选择 */
  withTime: boolean;
  singleReminder?: boolean;
  /** 快捷选项面向过去（正计时起始日）还是未来（倒计时目标日） */
  past?: boolean;
}>();

const emit = defineEmits<{
  (e: 'close'): void;
  (e: 'update:date', value: string): void;
  (e: 'update:time', value: string): void;
}>();

const { t, locale } = useI18n();
const weekdayLabels = computed(() => {
  const format = new Intl.DateTimeFormat(locale.value, { weekday: 'short', timeZone: 'UTC' });
  // 2024-01-01 是周一，与网格起始列一致。
  return Array.from({ length: 7 }, (_, index) => format.format(Date.UTC(2024, 0, 1 + index)));
});

const viewYear = ref(new Date().getFullYear());
const viewMonth = ref(new Date().getMonth()); // 0 基

const jump = ref<'year' | 'month'>();
const jumpPanel = ref<HTMLElement>();
const yearButton = ref<HTMLButtonElement>();
const monthButton = ref<HTMLButtonElement>();
const focusedOption = ref(0);

// 外部日期变化（如编辑回填）时同步日历视图
watch(
  () => props.date,
  (value) => {
    if (!value) return;
    const [year, month] = value.split('-').map(Number);
    if (!Number.isFinite(year) || !Number.isFinite(month)) return;
    jump.value = undefined;
    viewYear.value = year!;
    viewMonth.value = month! - 1;
  },
  { immediate: true },
);

interface DayCell {
  iso: string;
  day: number;
  inMonth: boolean;
  isToday: boolean;
}

function calendarDate(year: number, month: number, day: number): Date {
  const date = new Date(0);
  date.setFullYear(year, month, day);
  date.setHours(0, 0, 0, 0);
  return date;
}

const now = useClock();
const todayIso = computed(() => dateIso(new Date(now.value)));

const cells = computed<DayCell[]>(() => {
  const first = calendarDate(viewYear.value, viewMonth.value, 1);
  // 周一为每行首列
  const offset = (first.getDay() + 6) % 7;
  return Array.from({ length: 42 }, (_, i) => {
    const date = calendarDate(viewYear.value, viewMonth.value, 1 - offset + i);
    const iso = dateIso(date);
    return {
      iso,
      day: date.getDate(),
      inMonth: date.getMonth() === viewMonth.value,
      isToday: iso === todayIso.value,
    };
  });
});

const yearOptions = computed(() => {
  const years = Array.from({ length: 181 }, (_, i) => 1920 + i);
  if (viewYear.value < 1920) years.unshift(viewYear.value);
  if (viewYear.value > 2100) years.push(viewYear.value);
  return years;
});

const monthOptions = computed(() => {
  const format = new Intl.DateTimeFormat(locale.value, { month: 'short' });
  return Array.from({ length: 12 }, (_, month) => ({
    value: month,
    label: format.format(new Date(2024, month, 1)),
  }));
});

const jumpOptions = computed(() =>
  jump.value === 'year'
    ? yearOptions.value.map((year) => ({ value: year, label: year }))
    : monthOptions.value,
);

function toggleJump(part: 'year' | 'month') {
  if (jump.value === part) {
    closeJump();
    return;
  }
  jump.value = part;
  focusedOption.value =
    part === 'year' ? yearOptions.value.indexOf(viewYear.value) : viewMonth.value;
  void nextTick(() => {
    focusJumpOption();
    jumpPanel.value?.scrollIntoView({ block: 'nearest' });
  });
}

function focusJumpOption() {
  jumpPanel.value?.querySelectorAll('button')[focusedOption.value]?.focus();
}

function closeJump(event?: KeyboardEvent) {
  if (!jump.value) return;
  event?.stopPropagation();
  event?.preventDefault();
  const trigger = jump.value === 'year' ? yearButton.value : monthButton.value;
  jump.value = undefined;
  trigger?.focus();
}

function selectJumpOption(value: number) {
  if (jump.value === 'year') viewYear.value = value;
  else viewMonth.value = value;
  closeJump();
}

function navigateJump(event: KeyboardEvent) {
  const last = jumpOptions.value.length - 1;
  const columns = 4;
  const destinations: Record<string, number> = {
    ArrowLeft: focusedOption.value - 1,
    ArrowRight: focusedOption.value + 1,
    ArrowUp: focusedOption.value - columns,
    ArrowDown: focusedOption.value + columns,
    Home: 0,
    End: last,
  };
  const destination = destinations[event.key];
  if (destination === undefined) return;
  event.preventDefault();
  focusedOption.value = Math.max(0, Math.min(last, destination));
  focusJumpOption();
}

function shiftMonth(delta: number) {
  jump.value = undefined;
  const next = calendarDate(viewYear.value, viewMonth.value + delta, 1);
  viewYear.value = next.getFullYear();
  viewMonth.value = next.getMonth();
}

// 快捷日期：按未来/过去两套语义提供常用项
const quickOptions = computed(() => {
  if (props.past) {
    return [
      { label: t('config.quickToday'), offset: 0 },
      { label: t('config.quickYesterday'), offset: -1 },
      { label: t('config.quick7Ago'), offset: -7 },
    ];
  }
  return [
    { label: t('config.quickToday'), offset: 0 },
    { label: t('config.quickTomorrow'), offset: 1 },
    { label: t('config.quickNextMonday'), offset: nextMondayOffset() },
  ];
});

function nextMondayOffset(): number {
  const weekday = new Date(now.value).getDay();
  return (8 - weekday) % 7 || 7;
}

function applyQuick(offset: number) {
  const date = new Date();
  date.setDate(date.getDate() + offset);
  emit('update:date', dateIso(date));
}

// 键入时保留单个数字供继续输入，同时把规范值或非法原文同步到草稿。
// 快捷键和离开确认可能早于 blur，不能依赖 change 才更新父组件。
const hour = ref('09');
const minute = ref('00');
function draftTime() {
  return normalizeTime(hour.value, minute.value) ?? hour.value + ':' + minute.value;
}
watch(
  () => props.time,
  (value) => {
    if (value === draftTime()) return;
    const parts = (value ?? '09:00').split(':');
    hour.value = parts[0]!;
    minute.value = parts.slice(1).join(':');
  },
  { immediate: true },
);

function updateTime(part: 'hour' | 'minute', value: string) {
  const field = part === 'hour' ? hour : minute;
  field.value = value;
  emit('update:time', draftTime());
}
function formatField(field: 'hour' | 'minute') {
  const raw = field === 'hour' ? hour : minute;
  if (/^\d$/.test(raw.value)) raw.value = raw.value.padStart(2, '0');
}

// 步进调节：时 0-23、分 0-59 循环，支持逐分钟
function step(part: 'hour' | 'minute', delta: number) {
  const max = part === 'hour' ? 24 : 60;
  const raw = Number(part === 'hour' ? hour.value : minute.value);
  const current = Number.isInteger(raw) && raw >= 0 && raw < max ? raw : 0;
  const next = String((current + delta + max) % max).padStart(2, '0');
  updateTime(part, next);
}

// 滚轮调节：向上增、向下减
function onWheel(part: 'hour' | 'minute', event: WheelEvent) {
  step(part, event.deltaY < 0 ? 1 : -1);
}

// 按住 ▲▼ 连发：400ms 延迟后以 110ms 间隔重复
let holdDelay: ReturnType<typeof setTimeout> | undefined;
let holdTimer: ReturnType<typeof setInterval> | undefined;

function startHold(stepFn: () => void) {
  stopHold();
  stepFn();
  holdDelay = setTimeout(() => {
    holdTimer = setInterval(stepFn, 110);
  }, 400);
  window.addEventListener('pointerup', stopHold, { once: true });
  window.addEventListener('pointercancel', stopHold, { once: true });
}

function stopHold() {
  clearTimeout(holdDelay);
  clearInterval(holdTimer);
}

onBeforeUnmount(() => {
  stopHold();
  window.removeEventListener('pointerup', stopHold);
  window.removeEventListener('pointercancel', stopHold);
});

function setNow() {
  if (props.singleReminder) {
    const next = reminderShortcut(Date.now());
    emit('update:date', next.date);
    emit('update:time', next.time);
    return;
  }
  const now = new Date();
  const value = `${String(now.getHours()).padStart(2, '0')}:${String(now.getMinutes()).padStart(2, '0')}`;
  emit('update:time', value);
}
</script>

<template>
  <div class="picker" @keydown.esc="closeJump">
    <div class="picker__quick">
      <button
        v-for="option in quickOptions"
        :key="option.label"
        type="button"
        class="picker__chip"
        @click="applyQuick(option.offset)"
      >
        {{ option.label }}
      </button>
    </div>

    <div class="picker__header">
      <button
        class="picker__nav"
        type="button"
        :aria-label="t('config.previousMonth')"
        @click="shiftMonth(-1)"
      >
        ‹
      </button>
      <div class="picker__ym">
        <button
          ref="yearButton"
          class="picker__ym-button"
          type="button"
          :aria-label="t('config.unit.year') + ': ' + viewYear"
          :aria-expanded="jump === 'year'"
          @click="toggleJump('year')"
        >
          {{ viewYear }}
          <svg viewBox="0 0 12 12" fill="none" aria-hidden="true">
            <path
              d="M2.5 4.5 6 8l3.5-3.5"
              stroke="currentColor"
              stroke-width="1.4"
              stroke-linecap="round"
              stroke-linejoin="round"
            />
          </svg>
        </button>
        <button
          ref="monthButton"
          class="picker__ym-button"
          type="button"
          :aria-label="t('config.unit.month') + ': ' + monthOptions[viewMonth]?.label"
          :aria-expanded="jump === 'month'"
          @click="toggleJump('month')"
        >
          {{ monthOptions[viewMonth]?.label }}
          <svg viewBox="0 0 12 12" fill="none" aria-hidden="true">
            <path
              d="M2.5 4.5 6 8l3.5-3.5"
              stroke="currentColor"
              stroke-width="1.4"
              stroke-linecap="round"
              stroke-linejoin="round"
            />
          </svg>
        </button>
      </div>
      <button
        class="picker__nav"
        type="button"
        :aria-label="t('config.nextMonth')"
        @click="shiftMonth(1)"
      >
        ›
      </button>
    </div>

    <div
      v-if="jump"
      :key="jump"
      ref="jumpPanel"
      class="picker__jump"
      role="group"
      :aria-label="t(`config.unit.${jump}`)"
      @keydown="navigateJump"
    >
      <button
        v-for="(option, index) in jumpOptions"
        :key="option.value"
        type="button"
        class="picker__day"
        :class="{
          'picker__day--selected': option.value === (jump === 'year' ? viewYear : viewMonth),
        }"
        :aria-pressed="option.value === (jump === 'year' ? viewYear : viewMonth)"
        :tabindex="index === focusedOption ? 0 : -1"
        @focus="focusedOption = index"
        @click="selectJumpOption(option.value)"
      >
        {{ option.label }}
      </button>
    </div>

    <div v-else class="picker__grid">
      <span v-for="label in weekdayLabels" :key="label" class="picker__weekday">
        {{ label }}
      </span>
      <button
        v-for="cell in cells"
        :key="cell.iso"
        type="button"
        class="picker__day"
        :class="{
          'picker__day--dim': !cell.inMonth,
          'picker__day--today': cell.isToday,
          'picker__day--selected': cell.iso === date,
        }"
        :aria-label="cell.iso"
        :aria-pressed="cell.iso === date"
        @click="emit('update:date', cell.iso)"
      >
        {{ cell.day }}
      </button>
    </div>

    <div v-if="withTime" class="picker__time">
      <!-- 步进器：键入 / 滚轮 / 按住 ▲▼ 连发，三种路径都能逐分钟调节 -->
      <div class="tstep">
        <input
          class="tstep__value"
          type="text"
          inputmode="numeric"
          :value="hour"
          :aria-label="t('config.hourLabel')"
          @input="updateTime('hour', ($event.target as HTMLInputElement).value)"
          @blur="formatField('hour')"
          @wheel.prevent="onWheel('hour', $event)"
        />
        <div class="tstep__btns">
          <button
            class="tstep__btn"
            type="button"
            :aria-label="t('config.hourLabel') + ' +1'"
            @pointerdown="startHold(() => step('hour', 1))"
            @click="$event.detail === 0 && step('hour', 1)"
          >
            ▲
          </button>
          <button
            class="tstep__btn"
            type="button"
            :aria-label="t('config.hourLabel') + ' -1'"
            @pointerdown="startHold(() => step('hour', -1))"
            @click="$event.detail === 0 && step('hour', -1)"
          >
            ▼
          </button>
        </div>
      </div>

      <span class="picker__colon">:</span>

      <div class="tstep">
        <input
          class="tstep__value"
          type="text"
          inputmode="numeric"
          :value="minute"
          :aria-label="t('config.minuteLabel')"
          @input="updateTime('minute', ($event.target as HTMLInputElement).value)"
          @blur="formatField('minute')"
          @wheel.prevent="onWheel('minute', $event)"
        />
        <div class="tstep__btns">
          <button
            class="tstep__btn"
            type="button"
            :aria-label="t('config.minuteLabel') + ' +1'"
            @pointerdown="startHold(() => step('minute', 1))"
            @click="$event.detail === 0 && step('minute', 1)"
          >
            ▲
          </button>
          <button
            class="tstep__btn"
            type="button"
            :aria-label="t('config.minuteLabel') + ' -1'"
            @pointerdown="startHold(() => step('minute', -1))"
            @click="$event.detail === 0 && step('minute', -1)"
          >
            ▼
          </button>
        </div>
      </div>

      <button class="picker__now" type="button" @click="setNow">
        {{ t(singleReminder ? 'reminder.inFiveMinutes' : 'config.timeNow') }}
      </button>
      <button type="button" class="btn picker__done" @click="emit('close')">
        {{ t('config.closeCalendar') }}
      </button>
    </div>
  </div>
</template>

<style scoped>
.picker {
  border: 1px solid var(--ts-line);
  border-radius: 10px;
  background-color: var(--ts-surface);
  padding: 12px;
  width: 100%;
}

.picker__quick {
  display: flex;
  gap: 6px;
  margin-bottom: 10px;
}

.picker__chip {
  flex: 1;
  border: 1px solid var(--ts-line);
  background: none;
  border-radius: 6px;
  padding: 5px 0;
  font-size: 12px;
  cursor: pointer;
  color: inherit;
  transition:
    background-color 0.15s ease-out,
    border-color 0.15s ease-out;
}

.picker__chip:hover {
  background-color: var(--ts-hover);
  border-color: var(--ts-blue);
}

.picker__now {
  border: none;
  background: none;
  font-size: 12px;
  color: var(--ts-blue);
  cursor: pointer;
  padding: 4px 6px;
  border-radius: 6px;
  white-space: nowrap;
}

.picker__now:hover {
  background-color: var(--ts-hover);
}

.picker__header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 8px;
}

.picker__ym {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.picker__ym-button {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  border: 1px solid transparent;
  background: transparent;
  color: var(--ts-text);
  font-size: 13px;
  font-weight: 600;
  line-height: 1.3;
  padding: 4px 6px 4px 8px;
  border-radius: 6px;
  cursor: pointer;
}

.picker__ym-button:hover,
.picker__ym-button[aria-expanded='true'] {
  background-color: var(--ts-hover);
  border-color: var(--ts-line);
}

.picker__ym-button svg {
  width: 10px;
  height: 10px;
  color: var(--ts-text-2);
}

.picker__jump {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 4px;
  max-height: 192px;
  padding: 4px;
  overflow-y: auto;
  overscroll-behavior: contain;
  border: 1px solid var(--ts-line);
  border-radius: 8px;
}

.picker__jump .picker__day {
  min-height: 34px;
  overflow-wrap: anywhere;
}

.picker__nav {
  border: none;
  background: none;
  font-size: 18px;
  line-height: 1;
  cursor: pointer;
  color: inherit;
  padding: 2px 8px;
  border-radius: 6px;
}

.picker__nav:hover {
  background-color: var(--ts-hover);
}

.picker__grid {
  display: grid;
  grid-template-columns: repeat(7, 1fr);
  gap: 2px;
}

.picker__weekday {
  font-size: 11px;
  text-align: center;
  color: var(--ts-text-2);
  padding: 2px 0;
}

.picker__day {
  border: none;
  background: none;
  font-size: 12px;
  padding: 6px 0;
  border-radius: 6px;
  cursor: pointer;
  color: inherit;
  font-variant-numeric: tabular-nums;
}

.picker__day:not(.picker__day--selected):hover {
  background-color: var(--ts-hover);
}

.picker__day--dim {
  color: var(--ts-text-2);
}

.picker__day--today {
  font-weight: 600;
  box-shadow: inset 0 0 0 1px var(--ts-blue);
}

.picker__day--selected {
  background-color: var(--ts-button);
  color: var(--ts-on-button);
}

.picker__day--selected:hover {
  filter: brightness(0.95);
}

.picker__time {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  margin-top: 10px;
  padding-top: 10px;
  border-top: 1px solid var(--ts-line);
}

.tstep {
  display: flex;
  align-items: stretch;
  border: 1px solid var(--ts-line);
  border-radius: 6px;
  background-color: var(--ts-surface);
}

.tstep__value {
  width: 34px;
  border: none;
  background: none;
  text-align: center;
  font-size: 13px;
  color: inherit;
  font-variant-numeric: tabular-nums;
  padding: 4px 0;
}

.tstep__btns {
  display: flex;
  flex-direction: column;
  border-left: 1px solid var(--ts-line);
}

.tstep__btn {
  border: none;
  background: none;
  font-size: 7px;
  line-height: 1;
  min-width: 24px;
  min-height: 20px;
  padding: 0 4px;
  cursor: pointer;
  color: var(--ts-text-2);
  flex: 1;
}

.tstep__btn:first-child {
  border-start-end-radius: 5px;
}
.tstep__btn:last-child {
  border-end-end-radius: 5px;
}
.tstep__btn:hover {
  background-color: var(--ts-hover);
}
.tstep__btn:focus-visible,
.tstep__value:focus-visible {
  background-color: var(--ts-focus);
  outline-offset: -2px;
}

.picker__done {
  margin-left: auto;
  color: var(--ts-blue);
}
@media (max-width: 420px) {
  .picker {
    padding: 7px;
  }
  .picker__weekday {
    font-size: 10px;
  }
  .picker__chip {
    font-size: 11px;
  }
  .picker__ym-button {
    padding-inline: 3px;
  }
}

.picker__colon {
  opacity: 0.5;
}
</style>
