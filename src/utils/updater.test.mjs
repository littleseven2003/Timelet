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

test('update source falls back to automatic for missing or unknown values', () => {
  const modes = ['auto', 'github', 'ghfast', 'gh-proxy', 'gh-proxy-org', 'gh-proxy-hk'];
  assert.deepEqual(u.updateMirrorModes, modes);
  for (const mode of modes) assert.equal(u.normalizeMirrorMode(mode), mode);
  assert.equal(u.normalizeMirrorMode(' GH-PROXY-HK '), 'gh-proxy-hk');
  assert.equal(u.normalizeMirrorMode('https://gh-proxy.org/'), 'auto');
  assert.equal(u.normalizeMirrorMode('mirror.ghproxy.com'), 'auto');
  assert.equal(u.normalizeMirrorMode('mirror-ghproxy'), 'auto');
  assert.equal(u.normalizeMirrorMode(undefined), 'auto');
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
