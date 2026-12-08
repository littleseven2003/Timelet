<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import type { EntryGroup } from '../types/entry';
import { useEntries } from '../composables/useEntries';
import ConfirmDialog from './ConfirmDialog.vue';
import InterfaceSymbol from './InterfaceSymbol.vue';

const props = defineProps<{
  groups: EntryGroup[];
  selectedId: string | null;
  disabled?: boolean;
}>();
const emit = defineEmits<{ select: [id: string | null] }>();
const { t } = useI18n();
const { busy, createGroup, renameGroup, deleteGroup } = useEntries();
const locked = computed(() => !!props.disabled || busy.value);

const creating = ref(false);
const newName = ref('');
const creatingInput = ref<HTMLInputElement>();
const renaming = ref<EntryGroup | null>(null);
const renameName = ref('');
const managing = ref(false);
const pendingDelete = ref<EntryGroup | null>(null);
const error = ref('');
const status = ref('');

watch(
  () => props.groups,
  (groups) => {
    if (!groups.length) managing.value = false;
    if (renaming.value && !groups.some((group) => group.id === renaming.value?.id)) {
      renaming.value = null;
      renameName.value = '';
    }
  },
);

function clearFeedback() {
  error.value = '';
  status.value = '';
}

function isDuplicate(name: string, ignoredId?: string) {
  const normalized = name.toLowerCase();
  return props.groups.some(
    (group) => group.id !== ignoredId && group.name.toLowerCase() === normalized,
  );
}

function startCreate() {
  if (locked.value) return;
  clearFeedback();
  renaming.value = null;
  newName.value = '';
  creating.value = true;
  void nextTick(() => creatingInput.value?.focus());
}

function cancelCreate() {
  creating.value = false;
  newName.value = '';
  clearFeedback();
}

async function submitCreate() {
  if (locked.value) return;
  const name = newName.value.trim();
  if (!name) {
    error.value = t('config.groupManager.nameRequired');
    return;
  }
  if (isDuplicate(name)) {
    error.value = t('config.groupManager.duplicate');
    return;
  }
  clearFeedback();
  try {
    await createGroup(name);
    creating.value = false;
    newName.value = '';
    status.value = t('config.groupManager.created', { name });
  } catch (cause) {
    error.value = String(cause);
  }
}

function startRename(group: EntryGroup) {
  if (locked.value) return;
  clearFeedback();
  creating.value = false;
  renaming.value = { ...group };
  renameName.value = group.name;
  void nextTick(() => {
    document.getElementById(`group-rename-${group.id}`)?.focus();
  });
}

function cancelRename() {
  renaming.value = null;
  renameName.value = '';
  clearFeedback();
}

async function submitRename() {
  const group = renaming.value;
  if (!group || locked.value) return;
  const name = renameName.value.trim();
  if (!name) {
    error.value = t('config.groupManager.nameRequired');
    return;
  }
  if (name === group.name) {
    cancelRename();
    return;
  }
  if (isDuplicate(name, group.id)) {
    error.value = t('config.groupManager.duplicate');
    return;
  }
  clearFeedback();
  try {
    await renameGroup(group.id, name, group.name);
    renaming.value = null;
    renameName.value = '';
    status.value = t('config.groupManager.renamed', { name });
  } catch (cause) {
    error.value = String(cause);
  }
}

function askDelete(group: EntryGroup) {
  if (locked.value) return;
  clearFeedback();
  pendingDelete.value = group;
}

async function confirmDelete() {
  const group = pendingDelete.value;
  if (!group || locked.value) return;
  clearFeedback();
  try {
    await deleteGroup(group.id, group.name);
    pendingDelete.value = null;
    status.value = t('config.groupManager.deleted', { name: group.name });
    if (props.selectedId === group.id) emit('select', null);
  } catch (cause) {
    pendingDelete.value = null;
    error.value = String(cause);
  }
}

function choose(id: string | null) {
  clearFeedback();
  emit('select', props.selectedId === id ? null : id);
}
</script>

<template>
  <section class="group-manager" aria-labelledby="group-manager-heading">
    <div class="group-head">
      <h2 id="group-manager-heading">{{ t('config.groupsHeading') }}</h2>
      <button
        v-if="groups.length"
        class="group-head__button"
        type="button"
        :disabled="locked"
        :aria-label="t('config.groupManager.manage')"
        :aria-expanded="managing"
        aria-controls="group-manager-list"
        @click="managing = !managing"
      >
        <svg viewBox="0 0 24 24" aria-hidden="true" focusable="false">
          <path d="m4 20 4.2-1 10-10-3.2-3.2-10 10L4 20Z" />
          <path d="m13.6 6.2 3.2 3.2" />
        </svg>
      </button>
      <button
        class="group-head__button"
        type="button"
        :disabled="locked || creating"
        :aria-label="t('config.groupManager.create')"
        @click="startCreate"
      >
        <InterfaceSymbol name="plus" />
      </button>
    </div>

    <form v-if="creating" class="group-form" @submit.prevent="submitCreate">
      <label class="group-form__label" for="group-create-name">{{
        t('config.groupManager.nameLabel')
      }}</label>
      <input
        id="group-create-name"
        ref="creatingInput"
        v-model="newName"
        class="text-input group-form__input"
        type="text"
        :placeholder="t('config.groupManager.namePlaceholder')"
        :disabled="locked"
        @keydown.esc.prevent.stop="cancelCreate"
      />
      <div class="group-form__actions">
        <button class="btn" type="button" :disabled="locked" @click="cancelCreate">
          {{ t('config.cancel') }}
        </button>
        <button class="btn btn--primary" type="submit" :disabled="locked || !newName.trim()">
          {{ t('config.groupManager.createAction') }}
        </button>
      </div>
    </form>

    <ul v-if="groups.length" id="group-manager-list" class="group-list">
      <li class="group-item">
        <button
          class="group-select"
          type="button"
          :disabled="locked"
          :aria-pressed="selectedId === null"
          @click="emit('select', null)"
        >
          <span class="group-mark group-mark--all" aria-hidden="true"></span>
          <span class="group-name">{{ t('config.groupManager.all') }}</span>
        </button>
      </li>
      <li v-for="group in groups" :key="group.id" class="group-item">
        <form
          v-if="renaming?.id === group.id"
          class="group-form group-form--inline"
          @submit.prevent="submitRename"
        >
          <label class="group-form__label" :for="`group-rename-${group.id}`">{{
            t('config.groupManager.nameLabel')
          }}</label>
          <input
            :id="`group-rename-${group.id}`"
            v-model="renameName"
            class="text-input group-form__input"
            type="text"
            :disabled="locked"
            @keydown.esc.prevent.stop="cancelRename"
          />
          <div class="group-form__actions">
            <button class="btn" type="button" :disabled="locked" @click="cancelRename">
              {{ t('config.cancel') }}
            </button>
            <button class="btn btn--primary" type="submit" :disabled="locked || !renameName.trim()">
              {{ t('config.save') }}
            </button>
          </div>
        </form>
        <template v-else>
          <button
            class="group-select"
            type="button"
            :disabled="locked"
            :aria-pressed="selectedId === group.id"
            @click="choose(group.id)"
          >
            <span class="group-mark" aria-hidden="true"></span>
            <span class="group-name">{{ group.name }}</span>
          </button>
          <div v-if="managing" class="group-item__actions">
            <button
              class="group-action"
              type="button"
              :disabled="locked"
              :aria-label="t('config.groupManager.renameNamed', { name: group.name })"
              @click="startRename(group)"
            >
              {{ t('config.groupManager.rename') }}
            </button>
            <button
              class="group-action group-action--danger"
              type="button"
              :disabled="locked"
              :aria-label="t('config.groupManager.deleteNamed', { name: group.name })"
              @click="askDelete(group)"
            >
              {{ t('config.groupManager.delete') }}
            </button>
          </div>
        </template>
      </li>
    </ul>

    <p v-if="error" class="group-message group-message--error" role="alert">{{ error }}</p>
    <p v-else-if="status" class="group-message" role="status">{{ status }}</p>
  </section>

  <ConfirmDialog
    v-if="pendingDelete"
    :title="t('config.groupManager.deleteTitle')"
    :confirm="t('config.delete')"
    danger
    :busy="busy"
    @confirm="confirmDelete"
    @cancel="pendingDelete = null"
  >
    <p>{{ t('config.groupManager.deleteWarning', { name: pendingDelete.name }) }}</p>
  </ConfirmDialog>
</template>

<style scoped>
.group-manager {
  margin-top: 24px;
}
.group-head {
  display: flex;
  align-items: center;
  gap: 2px;
  margin: 0 3px 5px 9px;
  color: var(--ts-text-2);
}
.group-head h2 {
  flex: 1;
  margin: 0;
  font-size: 10px;
  font-weight: 500;
  letter-spacing: 0.08em;
}
.group-head__button {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  padding: 2px;
  border: 0;
  border-radius: 5px;
  background: none;
  color: var(--ts-text-2);
  cursor: pointer;
}
.group-head__button:hover:not(:disabled) {
  background: var(--ts-hover);
  color: var(--ts-blue);
}
.group-head__button svg {
  width: 13px;
  height: 13px;
  fill: none;
  stroke: currentColor;
  stroke-width: 1.7;
  stroke-linecap: round;
  stroke-linejoin: round;
}
.group-list {
  display: grid;
  gap: 2px;
  margin: 0;
  padding: 0;
  list-style: none;
}
.group-item {
  border-radius: 7px;
}
.group-select {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  padding: 8px 9px;
  border: 0;
  border-radius: 7px;
  background: none;
  color: var(--ts-text-2);
  font-size: 12px;
  text-align: left;
  cursor: pointer;
}
.group-select:hover {
  background: var(--ts-hover);
}
.group-select[aria-pressed='true'] {
  background: var(--ts-surface);
  color: var(--ts-blue);
}
.group-mark {
  width: 7px;
  height: 7px;
  flex: none;
  border-radius: 60% 60% 30% 30%;
  background: var(--ts-brand);
}
.group-item:nth-child(even) .group-mark {
  background: var(--ts-teal);
}
.group-mark--all {
  background: none;
  border: 1px solid currentColor;
}
.group-name {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.group-item__actions {
  display: flex;
  align-items: center;
  gap: 4px;
  padding: 0 9px 6px 24px;
}
.group-action {
  padding: 2px 0;
  border: 0;
  background: none;
  color: var(--ts-blue);
  font-size: 10px;
  cursor: pointer;
}
.group-action--danger {
  margin-left: auto;
  color: var(--ts-coral);
}
.group-form {
  display: grid;
  gap: 5px;
  padding: 4px 3px 8px;
}
.group-form--inline {
  padding: 5px 3px;
}
.group-form__label {
  padding-left: 6px;
  color: var(--ts-text-2);
  font-size: 10px;
}
.group-form__input {
  padding: 6px 8px;
  border-radius: 7px;
  font-size: 11px;
}
.group-form__actions {
  display: flex;
  flex-wrap: wrap;
  justify-content: flex-end;
  gap: 5px;
}
.group-form__actions .btn {
  min-height: 26px;
  padding: 3px 8px;
  font-size: 10px;
}
.group-message {
  margin: 6px 9px 0;
  color: var(--ts-teal);
  font-size: 10px;
  line-height: 1.5;
  overflow-wrap: anywhere;
}
.group-message--error {
  color: var(--ts-coral);
}
</style>
