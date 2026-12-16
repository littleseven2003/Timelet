<script setup lang="ts">
import { computed, onBeforeUpdate, ref, useSlots, watch } from 'vue';
import { useI18n } from 'vue-i18n';

const props = defineProps<{
  message: string;
  error?: boolean;
  title?: string;
  interactive?: boolean;
  persistent?: boolean;
}>();
const emit = defineEmits<{ dismiss: []; activate: [] }>();
const { t } = useI18n();
const dismissed = ref(false);

const slots = useSlots();
const hasAction = ref(!!slots.default);
const autoDismiss = computed(
  () => !props.error && !props.interactive && !props.persistent && !hasAction.value,
);
// 撤销按钮可能在操作成功后的下一次渲染才出现。
onBeforeUpdate(() => {
  hasAction.value = !!slots.default;
});

const content = [
  () => props.message,
  () => props.title,
  () => props.error,
  () => props.interactive,
  () => props.persistent,
];
watch(content, () => (dismissed.value = false));
watch(
  [...content, autoDismiss, dismissed],
  (_, __, onCleanup) => {
    if (dismissed.value || !autoDismiss.value) return;
    const timer = setTimeout(dismiss, 1200);
    onCleanup(() => clearTimeout(timer));
  },
  { immediate: true },
);

function dismiss() {
  dismissed.value = true;
  emit('dismiss');
}
</script>

<template>
  <div
    v-if="!dismissed"
    class="toast"
    :class="{
      'toast--error': error,
      'toast--interactive': interactive,
      'toast--brief': autoDismiss,
    }"
  >
    <button
      v-if="interactive"
      type="button"
      class="toast__message toast__message--button"
      @click="emit('activate')"
    >
      <strong v-if="title">{{ title }}</strong>
      <span>{{ message }}</span>
    </button>
    <div v-else class="toast__message" :role="error ? 'alert' : 'status'">
      <strong v-if="title">{{ title }}</strong>
      <span>{{ message }}</span>
    </div>
    <slot />
    <button
      v-if="!autoDismiss"
      type="button"
      class="toast__close"
      :aria-label="t('common.dismiss')"
      @click="dismiss"
    >
      ×
    </button>
  </div>
</template>

<style scoped>
.toast {
  display: flex;
  align-items: center;
  gap: 8px;
  width: fit-content;
  max-width: 100%;
  padding: 6px 8px 6px 13px;
  border: 1px solid var(--ts-line);
  border-radius: 16px;
  background: var(--ts-surface);
  color: var(--ts-teal);
  box-shadow: 0 6px 20px var(--ts-shadow);
  font-size: 12px;
  line-height: 1.45;
  pointer-events: auto;
}
.toast--brief {
  padding: 6px 13px;
}
.toast--error {
  color: var(--ts-coral);
}
.toast__message {
  min-width: 0;
  max-height: 5em;
  overflow: auto;
  overflow-wrap: anywhere;
}
.toast__message--button {
  display: block;
  padding: 0;
  border: 0;
  background: none;
  color: inherit;
  font: inherit;
  line-height: inherit;
  text-align: start;
  cursor: pointer;
}
.toast--interactive .toast__message--button:hover {
  text-decoration: underline;
  text-underline-offset: 2px;
}
.toast__message strong {
  display: block;
}
.toast :slotted(.btn) {
  flex: none;
  padding: 4px 7px;
  font-size: 12px;
}
.toast__close {
  flex: none;
  width: 26px;
  height: 26px;
  border: 0;
  border-radius: 50%;
  background: transparent;
  color: var(--ts-text-2);
  font-size: 17px;
  cursor: pointer;
}
.toast__close:hover {
  background: var(--ts-hover);
}
</style>
