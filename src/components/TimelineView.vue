<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import type { Entry } from '../types/entry';
import { useReminders } from '../composables/useReminders';
import { useStructureClock } from '../composables/useStructureClock';
import { parseLocalDate, timelineGroups, timelineProgress } from '../utils/entries';

const props = defineProps<{ entries: Entry[]; now: number }>();
const { t, locale } = useI18n();
const { timingFor, schedules } = useReminders();
const now = computed(() => props.now);
const { structureNow } = useStructureClock(now);

const layout = computed(() => timelineGroups(props.entries, structureNow.value, timingFor));
const sections = computed(() => {
  const { days, elapsed } = layout.value;
  const groups = elapsed.length ? [...days, { date: null, today: false, items: elapsed }] : days;
  return groups.map((group) => ({
    ...group,
    items: group.items.map((entry) => ({
      entry,
      range: timelineProgress(
        entry,
        props.now,
        timingFor(entry),
        schedules.value.get(entry.id)?.next,
      ),
    })),
  }));
});
const dateFormat = computed(() => new Intl.DateTimeFormat(locale.value, { dateStyle: 'medium' }));
const momentFormat = computed(
  () => new Intl.DateTimeFormat(locale.value, { dateStyle: 'medium', timeStyle: 'short' }),
);
function endpoint(date: Date, timed: boolean) {
  return (timed ? momentFormat : dateFormat).value.format(date);
}
</script>

<template>
  <div v-if="sections.length" class="timeline">
    <section
      v-for="section in sections"
      :key="section.date ?? 'elapsed'"
      class="timeline__section"
      :class="{
        'timeline__section--today': section.today,
        'timeline__section--elapsed': !section.date,
      }"
    >
      <h2>
        <template v-if="section.date">
          <span v-if="section.today">{{ t('panel.compact.today') }} · </span>
          <time :datetime="section.date">{{
            dateFormat.format(parseLocalDate(section.date))
          }}</time>
        </template>
        <template v-else>{{ t('config.groups.elapsed') }}</template>
      </h2>
      <ul class="timeline__nodes">
        <li v-for="{ entry, range } in section.items" :key="entry.id" class="timeline__node">
          <ul class="timeline__row">
            <slot :entry="entry" />
          </ul>
          <div
            v-if="range"
            class="timeline__progress"
            :class="{ 'timeline__progress--elapsed': entry.entryType === 'elapsed' }"
          >
            <span :id="`timeline-start-${entry.id}`">
              {{ t('config.timeline.start', { date: endpoint(range.start, !!entry.time) }) }}
            </span>
            <span :id="`timeline-end-${entry.id}`">
              {{
                t(
                  entry.entryType === 'elapsed'
                    ? 'config.timeline.milestone'
                    : 'config.timeline.end',
                  {
                    date: endpoint(range.end, !!entry.time),
                  },
                )
              }}
            </span>
            <progress
              :value="range.progress"
              :max="1"
              :aria-label="t('config.timeline.progress', { name: entry.name })"
              :aria-describedby="`timeline-start-${entry.id} timeline-end-${entry.id}`"
            />
            <span v-if="range.stage" class="timeline__stage">
              {{ t('config.timeline.stage', { date: momentFormat.format(range.stage) }) }}
            </span>
          </div>
        </li>
      </ul>
    </section>
  </div>
</template>

<style scoped>
.timeline {
  max-width: 54rem;
}
.timeline__section {
  position: relative;
  border-inline-start: 1px solid var(--ts-line);
  padding: 4px 0 12px 16px;
  margin-inline-start: 6px;
}
.timeline__section::before {
  content: '';
  position: absolute;
  inset: 9px auto auto -5px;
  width: 9px;
  height: 7px;
  border: 1px solid var(--ts-blue);
  border-radius: 58% 42% 54% 46%;
  background: var(--ts-surface);
}
.timeline__section--today::before {
  background: var(--ts-blue);
}
.timeline__section--elapsed {
  border-inline-start-color: transparent;
}
.timeline__section--elapsed::before {
  border-color: var(--ts-teal);
}
.timeline__section h2 {
  margin: 0;
  color: var(--ts-text-2);
  font-size: 12px;
  font-weight: 500;
}
.timeline__section--today h2 {
  color: var(--ts-blue);
}
.timeline__nodes,
.timeline__row {
  margin: 0;
  padding: 0;
  list-style: none;
}
.timeline__node + .timeline__node {
  margin-top: 4px;
  border-top: 1px solid var(--ts-line);
}
.timeline__progress {
  --progress-color: var(--ts-blue);
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  gap: 4px 12px;
  margin: 0 7px 10px;
  color: var(--ts-text-2);
  font-size: 11px;
  overflow-wrap: anywhere;
}
.timeline__progress--elapsed {
  --progress-color: var(--ts-teal);
}
.timeline__progress progress {
  flex: 0 0 100%;
  width: 100%;
  height: 4px;
  accent-color: var(--progress-color);
  appearance: none;
  border: 0;
  border-radius: 4px;
  background: var(--ts-line);
}
.timeline__progress progress::-webkit-progress-bar {
  background: var(--ts-line);
  border-radius: 4px;
}
.timeline__progress progress::-webkit-progress-value {
  background: var(--progress-color);
  border-radius: 4px;
}
.timeline__progress progress::-moz-progress-bar {
  background: var(--progress-color);
  border-radius: 4px;
}
.timeline__stage {
  flex-basis: 100%;
}
</style>
