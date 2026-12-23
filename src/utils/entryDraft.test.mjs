import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { test } from 'node:test';
import { compileScript, parse } from 'vue/compiler-sfc';
import { createRenderer, ref, nextTick } from 'vue';
import ts from 'typescript';

function load(file, mocks = {}) {
  let source = readFileSync(new URL(file, import.meta.url), 'utf8');
  if (file.endsWith('.vue')) {
    source = compileScript(parse(source).descriptor, {
      id: 'picker',
      inlineTemplate: true,
    }).content;
  }
  const { outputText } = ts.transpileModule(source, {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 },
  });
  const exports = {};
  const require = createRequire(import.meta.url);
  new Function('exports', 'require', outputText)(exports, (id) => mocks[id] ?? require(id));
  return exports;
}
const entries = load('./entries.ts');
const draft = load('./entryDraft.ts', { './entries': entries });

test('普通与模板提醒均须平台支持且已获授权才可开启系统通知', () => {
  for (const authorization of [
    'authorized',
    'provisional',
    'denied',
    'notDetermined',
    'unsupported',
    'unknown',
  ]) {
    assert.equal(
      draft.canNotify({ supported: true, authorization }),
      ['authorized', 'provisional'].includes(authorization),
    );
    assert.equal(draft.canNotify({ supported: false, authorization }), false);
  }
  assert.equal(draft.canNotify(null), false);
});

test('单次提醒默认未来的九点，快捷时间跨午夜时同时更新日期', () => {
  assert.deepEqual(draft.nextMorning(+new Date(2026, 11, 31, 8, 59)), {
    date: '2026-12-31',
    time: '09:00',
  });
  for (const hour of [9, 15, 23]) {
    assert.deepEqual(draft.nextMorning(+new Date(2026, 11, 31, hour)), {
      date: '2027-01-01',
      time: '09:00',
    });
  }
  assert.deepEqual(draft.reminderShortcut(+new Date(2026, 11, 31, 23, 58, 30)), {
    date: '2027-01-01',
    time: '00:03',
  });
  assert.equal(draft.tomorrow(+new Date(2024, 1, 28)), '2024-02-29');
});

test('仅阻止已到点且开启通知的单次提醒，不影响历史条目、循环或仅记录', () => {
  const entry = { entryType: 'reminder', date: '2026-02-28', time: '09:00', notification: {} };
  const due = +new Date(2026, 1, 28, 9);
  assert.equal(draft.isPastSingleReminder(entry, due - 1), false);
  assert.equal(draft.isPastSingleReminder(entry, due), true);
  assert.equal(draft.isPastSingleReminder(entry, due + 1), true);
  for (const extra of [
    { entryType: 'elapsed' },
    { entryType: 'countdown' },
    { repeat: 'daily' },
    { notification: null },
  ]) {
    assert.equal(draft.isPastSingleReminder({ ...entry, ...extra }, due + 1), false);
  }
});

test('日期选择器在 input 时同步草稿，未失焦也能保存，非法输入不截断', async () => {
  const picker = load('../components/DateTimePicker.vue', {
    '../utils/entries': entries,
    '../utils/entryDraft': draft,
    '../composables/useClock': { useClock: () => ref(Date.now()) },
    'vue-i18n': { useI18n: () => ({ locale: ref('zh-CN'), t: (key) => key }) },
  });
  const inputs = [];
  const noop = () => {};
  const renderer = createRenderer({
    createElement(tag) {
      const el = {};
      if (tag === 'input') inputs.push(el);
      return el;
    },
    createText: () => ({}),
    createComment: () => ({}),
    insert: noop,
    remove: noop,
    setElementText: noop,
    setText: noop,
    parentNode: noop,
    nextSibling: noop,
    patchProp(el, key, _, value) {
      el[key] = value;
    },
  });
  let time = '09:00';
  const app = renderer.createApp(picker.default, {
    date: '2026-03-01',
    time,
    withTime: true,
    'onUpdate:time': (value) => {
      time = value;
    },
  });
  app.mount({});
  const [hour, minute] = inputs.filter((el) => el.class === 'tstep__value');
  const input = (field, value) => field.onInput({ target: { value } });
  input(hour, '15');
  assert.equal(time, '15:00');
  input(minute, '7');
  assert.equal(time, '15:07');
  minute.onBlur();
  await nextTick();
  assert.equal(minute.value, '07');
  for (const raw of ['', '60', '-1', 'abc', '003']) {
    input(minute, raw);
    assert.equal(time, '15:' + raw);
    assert.equal(draft.normalizeTime('15', raw), undefined);
  }
  input(hour, '24');
  input(minute, '59');
  assert.equal(time, '24:59');
  assert.equal(draft.normalizeTime('24', '59'), undefined);
});
