import * as vue from 'vue';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { test } from 'node:test';
import ts from 'typescript';

function load(path, mocks = {}) {
  const source = readFileSync(new URL(path, import.meta.url), 'utf8');
  const { outputText } = ts.transpileModule(source, {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 },
  });
  const exports = {};
  const require = createRequire(import.meta.url);
  new Function('exports', 'require', outputText)(exports, (id) => mocks[id] ?? require(id));
  return exports;
}

const zh = load('../locales/zh-CN.ts');
const en = load('../locales/en-US.ts');

function signature(value) {
  if (typeof value === 'string') return (value.match(/\{[^{}]+\}/g) ?? []).sort();
  return Object.fromEntries(Object.entries(value).map(([key, child]) => [key, signature(child)]));
}

test('locale keys and interpolation parameters match', () => {
  assert.deepEqual(signature(en.default), signature(zh.default));
});

test('update status labels leave version numbers to the about header and release card', () => {
  for (const locale of [zh, en]) {
    const updates = locale.default.settings.updates;
    for (const key of ['upToDate', 'available', 'ignored']) {
      assert.doesNotMatch(updates[key], /\{version\}/);
    }
  }
});

test('startup, local saves and remote settings sync update messages and document language', async () => {
  globalThis.document = { documentElement: { dataset: {} } };
  const translations = load('../i18n.ts', { './locales/zh-CN': zh, './locales/en-US': en });
  let resolvedLanguage = 'zh-CN';
  let broadcast, sync;
  const { useSettings } = load('../composables/useSettings.ts', {
    '../i18n': translations,
    vue: { ...vue, onMounted: (fn) => fn(), onBeforeUnmount: () => {} },
    '../api/settings': {
      getSettings: async () => ({ resolvedLanguage }),
      saveSettings: async (settings) => {
        assert.ok(!('resolvedLanguage' in settings));
        resolvedLanguage = settings.language;
      },
    },
    '../utils/appActivity': {
      isAppActive: () => true,
      createMutationId: () => 'test',
      isLocalMutation: () => false,
      registerSyncTask: (_, task) => {
        sync = task;
      },
      requestSync: () => sync(),
      subscribeNativeEvent: (_, handler) => {
        broadcast = handler;
        return { ready: Promise.resolve() };
      },
    },
  });
  const state = useSettings();
  await sync();
  const check = (lang, label) => {
    assert.equal(globalThis.document.documentElement.lang, lang);
    assert.equal(translations.i18n.global.t('settings.language'), label);
  };
  check('zh-CN', '界面语言');
  await state.persist({ language: 'en-US' });
  check('en', 'Language');
  assert.equal(translations.i18n.global.t('config.entriesUnit', 1), '1 entry');
  assert.equal(translations.i18n.global.t('config.entriesUnit', 2), '2 entries');
  resolvedLanguage = 'zh-CN';
  broadcast();
  await new Promise((resolve) => setTimeout(resolve, 0));
  check('zh-CN', '界面语言');
  assert.equal(translations.i18n.global.t('config.entriesUnit', 2), '2 个条目');
  delete globalThis.document;
});
