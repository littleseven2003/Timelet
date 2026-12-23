<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import type { Entry } from '../types/entry';
import { useReminders } from '../composables/useReminders';
import {
  formatCompactEntryMeta,
  formatCompactEntryText,
  formatEntryScheduleMeta,
  formatEntryText,
  isExpiredCountdown,
  reminderStatusKey,
} from '../utils/entries';
import EntryTypeSymbol from './EntryTypeSymbol.vue';
import InterfaceSymbol from './InterfaceSymbol.vue';
import FeaturedEntry from './FeaturedEntry.vue';
import ReminderActions from './ReminderActions.vue';
const props = defineProps<{
  entry: Entry;
  now: number;
  expanded?: boolean;
  compact?: boolean;
  disabled?: boolean;
  nearIsle?: boolean;
  featured?: boolean;
  groupName?: string;
}>();
defineEmits<{
  expand: [];
  edit: [];
  pin: [];
  nearIsle: [];
  archive: [];
  restore: [];
  duplicate: [];
  remove: [];
  completing: [operation: Promise<boolean>];
}>();
const { t } = useI18n();
const { pendingFor, timingFor } = useReminders();
const pending = computed(() => pendingFor(props.entry));
const timing = computed(() => timingFor(props.entry));
const text = computed(() => formatEntryText(props.entry, props.now, t, timing.value));
const compactText = computed(() => formatCompactEntryText(props.entry, props.now, t, timing.value));
const compactMeta = computed(() => formatCompactEntryMeta(props.entry, props.now, t, timing.value));
const typeLabels = {
  countdown: 'config.typeCountdown',
  elapsed: 'config.typeElapsed',
  reminder: 'config.typeReminder',
};
const fullMeta = computed(
  () =>
    `${t(typeLabels[props.entry.entryType])}${
      !props.compact && props.groupName ? ` · ${props.groupName}` : ''
    } · ${formatEntryScheduleMeta(props.entry, props.now, t, timing.value)}`,
);
const expired = computed(() => isExpiredCountdown(props.entry, props.now, timing.value));
const status = computed(() => {
  const key = reminderStatusKey(props.entry, pending.value);
  return key ? t(key) : '';
});
</script>

<template>
  <component
    :is="featured ? 'article' : 'li'"
    class="entry-row"
    :class="{ compact, expanded, featured }"
  >
    <FeaturedEntry
      v-if="featured"
      :entry="entry"
      :now="now"
      :timing="timing"
      :expired="expired"
      :status="status"
      :text="text"
      :compact-text="compactText"
      :meta="compact ? compactMeta : fullMeta"
      :compact="compact"
      :expanded="expanded"
      @expand="$emit('expand')"
    />
    <button
      v-else
      class="entry-row__summary"
      type="button"
      :data-entry-id="entry.id"
      :aria-expanded="!!expanded"
      :aria-controls="`detail-${entry.id}`"
      :aria-label="compact ? [entry.name, text, status].filter(Boolean).join(' · ') : undefined"
      :title="compact ? `${entry.name} · ${compactMeta} · ${text}` : undefined"
      @click="$emit('expand')"
      @contextmenu.prevent="$emit('expand')"
    >
      <EntryTypeSymbol :type="entry.entryType" :class="['entry-row__symbol', entry.entryType]" />
      <span class="entry-row__body">
        <span class="entry-row__title"
          ><span class="entry-row__name">{{ entry.name }}</span
          ><span v-if="entry.pinned" class="pin" :aria-label="t('config.pinnedTag')"
            ><InterfaceSymbol name="pin" /></span
          ><span v-if="nearIsle" class="near-isle-tag">{{ t('config.nearIsleTag') }}</span></span
        >
        <span class="entry-row__meta">
          <strong v-if="status">{{ status }} · </strong>{{ compact ? compactMeta : fullMeta }}
        </span>
      </span>
      <span class="entry-row__value" :class="{ expired, elapsed: entry.entryType === 'elapsed' }">
        {{ compact ? compactText : text }}
      </span>
    </button>
    <div v-if="expanded" :id="`detail-${entry.id}`" class="entry-row__detail">
      <p v-if="entry.note" class="entry-row__note">{{ entry.note }}</p>
      <ReminderActions
        v-if="pending"
        :entry="entry"
        :occurrence="pending"
        :disabled="disabled"
        @completing="$emit('completing', $event)"
      />
      <div class="entry-actions">
        <template v-if="!entry.archived">
          <button type="button" :disabled="disabled" @click="$emit('edit')">
            {{ t('config.edit') }}
          </button>
          <button type="button" :disabled="disabled" @click="$emit('pin')">
            {{ t(entry.pinned ? 'config.unpin' : 'config.pinIt') }}
          </button>
          <button type="button" :disabled="disabled" @click="$emit('nearIsle')">
            {{ t(nearIsle ? 'config.removeNearIsle' : 'config.setNearIsle') }}
          </button>
        </template>
        <button v-else type="button" :disabled="disabled" @click="$emit('restore')">
          {{ t('config.restore') }}
        </button>
        <template v-if="!compact">
          <button type="button" :disabled="disabled" @click="$emit('duplicate')">
            {{ t('config.duplicate') }}
          </button>
          <button
            v-if="!entry.archived"
            type="button"
            :disabled="disabled"
            @click="$emit('archive')"
          >
            {{ t('config.archiveAction') }}
          </button>
          <button type="button" class="danger-text" :disabled="disabled" @click="$emit('remove')">
            {{ t('config.delete') }}
          </button>
        </template>
      </div>
      <p v-if="!entry.archived && !compact" class="entry-row__hint">
        {{ t('config.nearIsleHint') }} {{ t('config.pinHint') }}
      </p>
    </div>
  </component>
</template>

<style scoped>
.entry-row {
  list-style: none;
  border-bottom: 1px solid var(--ts-line);
}
.entry-row.featured:not(.expanded),
.entry-row:last-child {
  border-bottom: 0;
}
.entry-row.expanded {
  background: var(--ts-focus);
  border: 1px solid var(--ts-line);
  border-radius: 12px;
  margin-block: 6px;
}
.entry-row__summary {
  width: 100%;
  display: flex;
  align-items: center;
  gap: 13px;
  border: 0;
  background: transparent;
  color: var(--ts-text);
  text-align: left;
  padding: 15px 10px;
  cursor: pointer;
  border-radius: 10px;
}
.entry-row:not(.expanded) .entry-row__summary:hover {
  background: var(--ts-hover);
}
.entry-row.expanded.compact {
  border-radius: 10px;
  margin-block: 3px;
}
.entry-row__symbol {
  color: var(--ts-blue);
  flex-shrink: 0;
}
.entry-row__body {
  flex: 1;
  min-width: 0;
  display: grid;
  gap: 5px;
}
.entry-row__title {
  font-size: 14px;
  overflow-wrap: anywhere;
  line-height: 1.5;
}
.pin {
  display: inline-flex;
  align-items: center;
  color: var(--ts-blue);
  margin-left: 6px;
  vertical-align: -1px;
}
.pin svg {
  width: 11px;
  height: 11px;
}
.near-isle-tag {
  margin-left: 7px;
  color: var(--ts-blue);
  font-size: 10px;
  font-weight: 500;
}
.entry-row__meta {
  font-size: 10px;
  line-height: 1.6;
  color: var(--ts-text-2);
}
.entry-row__value {
  font-size: 19px;
  color: var(--ts-blue);
  font-weight: 400;
  text-align: right;
  font-variant-numeric: tabular-nums;
  max-width: 44%;
  line-height: 1.4;
}
.elapsed {
  color: var(--ts-teal);
}
.expired {
  color: var(--ts-coral);
}
.entry-row__detail {
  margin: 0 12px 10px 41px;
  padding-top: 8px;
  border-top: 1px solid var(--ts-line);
}
.entry-row__hint {
  color: var(--ts-text-2);
  margin: 6px 0;
  font-size: 11px;
  line-height: 1.5;
}
.entry-row__note {
  white-space: pre-wrap;
  overflow-wrap: anywhere;
  font-size: 12px;
  line-height: 1.7;
  margin: 4px 0 8px;
  color: var(--ts-text-2);
}
.entry-actions .danger-text {
  color: var(--ts-coral);
  margin-left: auto;
}
.compact .entry-row__detail {
  margin: 0 8px 8px 30px;
  padding-top: 6px;
}
.featured .entry-row__detail {
  margin: 0 10px 9px;
  border-top: 0;
}
.compact .entry-row__summary {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr) auto;
  align-items: center;
  padding: 9px 3px;
  gap: 9px;
}
.compact .entry-row__symbol {
  grid-column: 1;
  grid-row: 1;
}
.compact .entry-row__body {
  grid-template-columns: minmax(0, 1fr);
  grid-column: 2;
  grid-row: 1;
  display: grid;
  gap: 1px;
}
.compact .entry-row__title {
  display: flex;
  align-items: center;
  font-size: 13px;
}
.compact .pin {
  flex-shrink: 0;
}
.compact .entry-row__name {
  min-width: 0;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.compact .entry-row__value {
  grid-column: 3;
  grid-row: 1;
  align-self: center;
  font-size: 16px;
  flex: none;
  max-width: none;
  white-space: nowrap;
}
.compact .entry-row__meta {
  font-size: 10px;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
@media (max-width: 420px) {
  .entry-row__value {
    font-size: 16px;
  }
  .entry-row:not(.compact) .entry-row__summary {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    gap: 4px 7px;
    padding: 10px 4px;
  }
  .entry-row:not(.compact) .entry-row__body {
    display: contents;
  }
  .entry-row:not(.compact) .entry-row__meta {
    grid-column: 2 / -1;
    overflow-wrap: anywhere;
  }
  .entry-row:not(.compact) .entry-row__value {
    grid-area: 1 / 3;
    max-width: 105px;
    overflow-wrap: anywhere;
  }
}
</style>
