import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import ts from 'typescript';

const source = readFileSync(new URL('./backup.ts', import.meta.url), 'utf8');
const { outputText } = ts.transpileModule(source, {
  compilerOptions: { module: ts.ModuleKind.ESNext, target: ts.ScriptTarget.ES2020 },
});
const { importCounts, readBackup, MAX_BACKUP_BYTES } = await import(
  `data:text/javascript,${encodeURIComponent(outputText)}`
);

test('the merge preview keeps conflicts and reflects that local items remain', () => {
  const counts = { added: 2, conflicts: 1, overwritten: 1, removed: 3 };
  const preview = { entries: counts, groups: counts, replaceGroupAdditions: 3 };
  const expected = { added: 2, conflicts: 1, overwritten: 0, removed: 0 };
  assert.deepEqual(importCounts(preview, 'merge'), { entries: expected, groups: expected });
  assert.deepEqual(preview.entries, counts);
});

test('the replace preview counts a renamed group ID as new and shows removals', () => {
  const counts = { added: 2, conflicts: 1, overwritten: 1, removed: 3 };
  const preview = { entries: counts, groups: counts, replaceGroupAdditions: 3 };
  assert.deepEqual(importCounts(preview, 'replace'), {
    entries: counts,
    groups: { ...counts, added: 3 },
  });
});

test('the file reader passes UTF-8 through and rejects damaged encoding', async () => {
  const contents = '{"name":"时屿"}';
  assert.equal(await readBackup(new Blob([contents])), contents);
  await assert.rejects(readBackup(new Blob([Uint8Array.of(0xff)])));
});

test('the file size limit is checked before reading', async () => {
  await assert.rejects(
    readBackup({
      size: MAX_BACKUP_BYTES + 1,
      arrayBuffer: () => assert.fail('oversized backup should not be read'),
    }),
    /32 MiB/,
  );
});
