import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import ts from 'typescript';

const source = readFileSync(new URL('./trayDisplay.ts', import.meta.url), 'utf8');
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2020 },
});
const { selectableTrayEntries, specificTrayDisplay } = await import(
  `data:text/javascript,${encodeURIComponent(outputText)}`
);
const active = { id: 'active', name: 'Trip' };
const archived = { id: 'archived', name: 'Trip', archived: true };

test('tray settings only offer unarchived entries and save by ID', () => {
  const entries = [archived, active];
  assert.deepEqual(selectableTrayEntries(entries), [active]);
  assert.deepEqual(specificTrayDisplay(entries, 'active'), { mode: 'specific', entryId: 'active' });
});

test('the placeholder and targets removed or archived during selection cannot be saved', () => {
  assert.equal(specificTrayDisplay([active], ''), undefined);
  assert.equal(specificTrayDisplay([], active.id), undefined);
  assert.equal(specificTrayDisplay([archived], archived.id), undefined);
});
