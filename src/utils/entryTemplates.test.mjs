import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import ts from 'typescript';

function compile(file, dependency) {
  let source = readFileSync(new URL(file, import.meta.url), 'utf8');
  if (dependency) source = source.replace("'./entries'", JSON.stringify(dependency));
  const { outputText } = ts.transpileModule(source, {
    compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2020 },
  });
  return `data:text/javascript,${encodeURIComponent(outputText)}`;
}

const { applyEntryTemplate, entryTemplates, templateSnapshot } = await import(
  compile('./entryTemplates.ts', compile('./entries.ts'))
);
const draft = Object.freeze({
  id: 'draft',
  name: 'Original',
  entryType: 'reminder',
  date: '2026-01-01',
  time: '08:00',
  repeat: 'weekly',
  notification: Object.freeze({ revision: 'original', enabledAt: '2026-01-01T00:00:00Z' }),
  groupId: 'work',
  note: 'Keep me',
  pinned: true,
  createdAt: '2026-01-01T00:00:00Z',
  updatedAt: '2026-01-01T00:00:00Z',
});

test('每个模板都只替换草稿字段并清除原通知规则', () => {
  for (const template of entryTemplates) {
    const next = applyEntryTemplate(draft, template, 'Localized title', Date.now());
    assert.notEqual(next, draft);
    assert.equal(next.name, 'Localized title');
    assert.equal(next.notification, undefined);
    for (const key of ['id', 'groupId', 'note', 'pinned', 'createdAt', 'updatedAt']) {
      assert.equal(next[key], draft[key]);
    }
  }
});

test('项目节点使用七个本地日历日，跨年时清除时刻和频率', () => {
  const next = applyEntryTemplate(draft, 'project', 'Project', +new Date(2026, 11, 28, 23));
  assert.equal(next.entryType, 'countdown');
  assert.equal(next.date, '2027-01-04');
  assert.equal(next.time, undefined);
  assert.equal(next.repeat, undefined);
});

test('纪念日从本地当天开始，清除时刻和频率', () => {
  const next = applyEntryTemplate(draft, 'anniversary', 'Anniversary', +new Date(2026, 11, 28, 23));
  assert.equal(next.entryType, 'elapsed');
  assert.equal(next.date, '2026-12-28');
  assert.equal(next.time, undefined);
  assert.equal(next.repeat, undefined);
});

test('发薪提醒从下一个每月 1 日 09:00 开始', () => {
  for (const [now, expected] of [
    [new Date(2026, 11, 1, 8, 59), '2026-12-01'],
    [new Date(2026, 11, 1, 9), '2027-01-01'],
    [new Date(2026, 11, 31, 23), '2027-01-01'],
  ]) {
    const next = applyEntryTemplate(draft, 'payday', 'Payday', +now);
    assert.equal(next.entryType, 'reminder');
    assert.equal(next.date, expected);
    assert.equal(next.time, '09:00');
    assert.equal(next.repeat, 'monthly');
  }
});

test('撤销跨类型模板恢复原计划与通知，保留套用后补充的备注', () => {
  const before = templateSnapshot(draft);
  const next = applyEntryTemplate(draft, 'project', 'Project', Date.now());
  next.note = 'New note';
  Object.assign(next, before);
  assert.deepEqual(next, { ...draft, note: 'New note' });
  assert.notEqual(next.notification, draft.notification);
});

test('只有提醒模板可使用新授权规则，不继承被覆盖的规则', () => {
  const fresh = { revision: 'new', enabledAt: new Date().toISOString() };
  for (const template of entryTemplates) {
    const next = applyEntryTemplate(draft, template, 'Test', Date.now(), fresh);
    assert.equal(next.notification, template === 'payday' ? fresh : undefined);
  }
});
