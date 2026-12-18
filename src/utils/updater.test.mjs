import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import ts from 'typescript';

const source = readFileSync(new URL('./updater.ts', import.meta.url), 'utf8');
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2020 },
});
const u = await import(`data:text/javascript,${encodeURIComponent(outputText)}`);

const update = { version: '0.2.0', prerelease: false };

test('release notes follow the UI language and preserve list order', () => {
  const notes =
    'v2\r\n## English\r\n- Better search\r\n- Faster startup\r\n## 中文\r\n* 改进搜索\r\n* 加快启动';
  assert.deepEqual(u.releaseNotes(notes, 'zh-CN'), ['改进搜索', '加快启动']);
  assert.deepEqual(u.releaseNotes(notes, 'en-US'), ['Better search', 'Faster startup']);
});

test('missing or empty translation falls back to available notes', () => {
  assert.deepEqual(u.releaseNotes('## 中文\n\n## English\n- Fix', 'zh-CN'), ['Fix']);
  assert.deepEqual(u.releaseNotes('## 中文\n改进', 'en-US'), ['改进']);
  assert.deepEqual(u.releaseNotes(null, 'en-US'), []);
  assert.deepEqual(u.releaseNotes('One\n\nTwo', 'en-US'), ['One', 'Two']);
});

test('generated PR notes drop metadata, contributor credits and comparison links', () => {
  const body =
    "## What's Changed\n* fix(ui): 修复布局 by @dev-1 in https://github.com/org/app/pull/3\n* More options by @dev in https://github.com/org/app/pull/4\n## New Contributors\n* @dev made their first contribution in https://github.com/org/app/pull/4\n**Full Changelog**: https://github.com/org/app/compare/a...b";
  assert.deepEqual(u.releaseNotes(body, 'zh-CN'), ['修复布局', 'More options']);
});

test('ignored versions stay quiet until a different version appears', () => {
  assert.equal(u.isUpdateIgnored(update, '0.2.0'), true);
  assert.equal(u.isUpdateIgnored(update, '0.3.0'), false);
  assert.equal(u.isUpdateIgnored(update, null), false);
  assert.equal(u.shouldAnnounceUpdate({ update }, '0.2.0'), false);
  assert.equal(u.shouldAnnounceUpdate({ update }, '0.3.0'), true);
  assert.equal(u.shouldAnnounceUpdate({ update }, null, '0.2.0'), false);
  assert.equal(u.shouldAnnounceUpdate({ update }, null, '0.1.9'), true);
  assert.equal(u.shouldAnnounceUpdate({ update, dismissedVersion: '0.2.0' }, null), false);
  assert.equal(u.shouldAnnounceUpdate({ update, dismissedVersion: '0.1.9' }, null), true);
  assert.equal(u.shouldAnnounceUpdate({ update: null }, null), false);
});

test('progress percentage is bounded and unknown sizes stay indeterminate', () => {
  assert.equal(u.updateProgressPercent({ downloadedBytes: 25, totalBytes: 100 }), 25);
  assert.equal(u.updateProgressPercent({ downloadedBytes: 150, totalBytes: 100 }), 100);
  assert.equal(u.updateProgressPercent({ downloadedBytes: 0, totalBytes: 0 }), null);
  assert.equal(u.updateProgressPercent(null), null);
});

test('byte sizes use compact readable units', () => {
  assert.equal(u.formatBytes(512), '512 B');
  assert.equal(u.formatBytes(1024), '1 KB');
  assert.equal(u.formatBytes(1536), '1.5 KB');
  assert.equal(u.formatBytes(20 * 1024 * 1024), '20 MB');
  assert.equal(u.formatBytes(Number.NaN), '—');
});

test('release dates fall back to the original value when invalid', () => {
  assert.equal(u.formatUpdateDate('not-a-date'), 'not-a-date');
  assert.equal(u.formatUpdateDate(null), '');
  assert.ok(u.formatUpdateDate('2026-12-01T12:00:00Z', 'en-US').length > 0);
});
