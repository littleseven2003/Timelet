<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import type { Entry } from '../types/entry';
import { entryProgress, type EntryTiming } from '../utils/entries';
const props = defineProps<{
  entry: Entry;
  now: number;
  timing?: EntryTiming;
  compact?: boolean;
  expanded?: boolean;
  expired: boolean;
  status: string;
  text: string;
  compactText: string;
  meta: string;
}>();
defineEmits<{ expand: [] }>();
const { t } = useI18n();
const action = computed(() => t(props.expanded ? 'config.collapse' : 'config.moreActions'));
const progress = computed(() => entryProgress(props.entry, props.now, props.timing));
const dot = computed(() => {
  const angle = ((135 + (progress.value?.progress ?? 0) * 270) * Math.PI) / 180;
  return { x: 70 + 55 * Math.cos(angle), y: 65 + 55 * Math.sin(angle) };
});
const arcValueParts = computed(() => {
  const value = props.compactText.trim();
  const spaced = value.match(/^(\S+)\s+(.+)$/);
  if (spaced) return { primary: spaced[1], secondary: spaced[2] };
  const compact = value.match(/^(.+?\D)(\d.+)$/u);
  return compact
    ? { primary: compact[1], secondary: compact[2] }
    : { primary: value, secondary: '' };
});
</script>

<template>
  <button
    class="feature"
    :class="{
      compact,
      'feature--standalone': !progress,
      elapsed: entry.entryType === 'elapsed',
      expired,
    }"
    type="button"
    :data-entry-id="entry.id"
    :aria-label="
      [t('config.featuredLabel'), entry.name, text, status, action].filter(Boolean).join(' · ')
    "
    :aria-expanded="!!expanded"
    :aria-controls="`detail-${entry.id}`"
    :title="compact ? `${entry.name} · ${meta} · ${text}` : undefined"
    @click="$emit('expand')"
    @contextmenu.prevent="$emit('expand')"
  >
    <div class="feature__copy">
      <span class="feature__eyebrow">{{ t('config.featuredLabel') }} · {{ action }}</span>
      <strong class="feature__name">{{ entry.name }}</strong>
      <span class="feature__date">
        <strong v-if="status">{{ status }} · </strong>{{ meta }}
      </span>
    </div>
    <template v-if="compact">
      <strong class="feature__value">{{ compactText }}</strong>
      <span class="tide" :class="{ 'tide--static': !progress }" aria-hidden="true">
        <template v-if="progress">
          <span :style="{ width: `${progress.progress * 100}%` }" />
          <i :style="{ left: `${progress.progress * 100}%` }" />
        </template>
      </span>
    </template>
    <div v-else-if="progress" class="arc" aria-hidden="true">
      <svg viewBox="0 0 144 134" fill="none">
        <path class="arc__track" d="M31.1 103.9 A55 55 0 1 1 108.9 103.9" />
        <path
          class="arc__fill"
          d="M31.1 103.9 A55 55 0 1 1 108.9 103.9"
          pathLength="100"
          :stroke-dasharray="`${progress.progress * 100} 100`"
        />
        <circle :cx="dot.x" :cy="dot.y" r="3.2" fill="var(--ts-blue)" />
      </svg>
      <div class="arc__number" :class="{ 'arc__number--timed': entry.time }">
        <template v-if="entry.time"
          ><span>{{ arcValueParts.primary }}</span
          ><small v-if="arcValueParts.secondary">{{ arcValueParts.secondary }}</small></template
        ><template v-else
          >{{ progress.days }}<small>{{ t('panel.dayLabel', progress.days) }}</small></template
        >
      </div>
      <span class="arc__start">{{ progress.start.slice(5).replace('-', '.') }}</span>
      <span class="arc__end">{{ progress.end.slice(5).replace('-', '.') }}</span>
    </div>
    <strong v-else class="feature__standalone-value">{{ compactText }}</strong>
    <span v-if="progress" class="sr-only">{{
      t('config.progressRange', { start: progress.start, end: progress.end })
    }}</span>
  </button>
</template>

<style scoped>
.feature {
  position: relative;
  width: 100%;
  display: grid;
  grid-template-columns: minmax(0, 1fr) 122px;
  align-items: center;
  gap: 18px;
  min-height: clamp(126px, 18dvh, 194px);
  padding: 14px clamp(20px, 2.5vw, 36px);
  border: 1px solid var(--ts-line);
  border-radius: 14px 14px 26px 14px;
  background: var(--ts-focus);
  color: var(--ts-text);
  text-align: left;
  overflow: hidden;
  cursor: pointer;
}
.feature:hover {
  background: var(--ts-hover);
  border-color: var(--ts-current);
}
.feature::before {
  content: '';
  position: absolute;
  width: 64%;
  height: 65%;
  bottom: -30%;
  right: -6%;
  border-radius: 60% 40% 0 0;
  transform: rotate(-6deg);
  background: var(--ts-island);
  opacity: 0.7;
}
.feature__copy {
  position: relative;
  z-index: 1;
  min-width: 0;
  display: grid;
  gap: 4px;
}
.feature__eyebrow {
  color: var(--ts-text-2);
  font-size: 10px;
  letter-spacing: 0.04em;
}
.feature__name {
  font-size: 18px;
  font-weight: 600;
  line-height: 1.4;
  overflow-wrap: anywhere;
}
.feature__date {
  color: var(--ts-text-2);
  font-size: 12px;
  line-height: 1.55;
  overflow-wrap: anywhere;
}
.feature.elapsed .feature__standalone-value,
.feature.elapsed .feature__value {
  color: var(--ts-teal);
}
.feature.expired .feature__standalone-value,
.feature.expired .feature__value {
  color: var(--ts-coral);
}
.arc {
  position: relative;
  z-index: 1;
  width: 122px;
  height: 112px;
  justify-self: end;
  font-variant-numeric: tabular-nums;
}
.arc svg {
  display: block;
  width: 100%;
  height: 100%;
}
.arc__track,
.arc__fill {
  stroke: var(--ts-line);
  stroke-width: 2.4;
  stroke-linecap: round;
}
.arc__fill {
  stroke: var(--ts-blue);
}
.arc__number {
  position: absolute;
  /* SVG viewBox 144×134，圆心 (70, 65)，等比居中适配 122×112 的容器。 */
  top: calc(65 / 134 * 100%);
  left: calc(50% - 2 * 112px / 134);
  width: 64px;
  transform: translate(-50%, -50%);
  text-align: center;
  font-size: 34px;
  line-height: 1;
  font-weight: 400;
  letter-spacing: -0.04em;
  color: var(--ts-blue);
}
.arc__number small {
  display: block;
  font-size: 11px;
  margin-top: 5px;
  letter-spacing: 0;
  color: var(--ts-text-2);
}
.arc__number--timed {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 5px;
  font-size: 20px;
  line-height: 1;
  letter-spacing: -0.02em;
  white-space: nowrap;
}
.arc__number--timed > span {
  line-height: 1;
}
.arc__number--timed small {
  font-size: 12px;
  line-height: 1;
  margin-top: 0;
}
.arc__start,
.arc__end {
  position: absolute;
  bottom: 0;
  font-size: 10px;
  color: var(--ts-text-2);
}
.arc__start {
  left: 9px;
}
.arc__end {
  right: 7px;
}
.feature.compact {
  display: flex;
  min-height: 0;
  align-items: center;
  padding: 12px 14px 18px;
  gap: 10px;
  border-radius: 10px 10px 20px 10px;
}
.compact .feature__copy {
  display: grid;
  gap: 3px;
  flex: 1;
  overflow: hidden;
}
.compact .feature__name {
  font-size: 14px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.compact .feature__date {
  font-size: 10px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.feature__value {
  position: relative;
  flex: none;
  white-space: nowrap;
  color: var(--ts-blue);
  font-size: 17px;
  font-weight: 500;
  font-variant-numeric: tabular-nums;
}
.feature__standalone-value {
  position: relative;
  justify-self: end;
  white-space: nowrap;
  color: var(--ts-blue);
  font-size: 28px;
  font-weight: 400;
  line-height: 1.3;
  text-align: right;
  font-variant-numeric: tabular-nums;
}
.feature.feature--standalone:not(.compact) {
  grid-template-columns: minmax(0, 1fr) auto;
  min-height: 0;
}
.tide {
  position: absolute;
  left: 16px;
  right: 16px;
  bottom: 10px;
  height: 2px;
  background: var(--ts-line);
}
.tide span {
  display: block;
  height: 100%;
  background: var(--ts-blue);
}
.tide i {
  position: absolute;
  top: -2px;
  width: 6px;
  height: 6px;
  margin-left: -3px;
  background: var(--ts-blue);
  border-radius: 50%;
}
.tide--static {
  background: linear-gradient(90deg, var(--ts-line), var(--ts-blue), var(--ts-line));
  opacity: 0.5;
}
@media (prefers-contrast: more), (forced-colors: active) {
  .feature::before {
    display: none;
  }
}
@media (max-width: 740px) {
  .feature:not(.compact) {
    gap: 14px;
    padding-inline: 20px 14px;
  }
}
@media (max-width: 520px) {
  .feature:not(.compact),
  .feature.feature--standalone:not(.compact) {
    grid-template-columns: minmax(0, 1fr);
    gap: 10px;
    min-height: 0;
    padding: 14px;
  }
  .feature__copy {
    gap: 4px;
  }
  .arc,
  .feature__standalone-value {
    justify-self: start;
  }
  .feature__standalone-value {
    font-size: 23px;
  }
}
</style>
