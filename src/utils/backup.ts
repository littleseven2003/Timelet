export const MAX_BACKUP_BYTES = 32 * 1024 * 1024;

export type ImportStrategy = 'merge' | 'replace';

export interface ImportCounts {
  added: number;
  conflicts: number;
  overwritten: number;
  removed: number;
}

interface OccurrenceCounts {
  completed: number;
  snoozed: number;
  pending: number;
}

export interface ImportPreview {
  localOccurrences: OccurrenceCounts;
  incomingOccurrences: OccurrenceCounts;
  changedOccurrences: number;
  token: string;
  entries: ImportCounts;
  groups: ImportCounts;
  replaceGroupAdditions: number;
}

export function importCounts(preview: ImportPreview, strategy: ImportStrategy) {
  if (strategy === 'replace') {
    return {
      entries: preview.entries,
      groups: { ...preview.groups, added: preview.replaceGroupAdditions },
    };
  }
  return {
    entries: { ...preview.entries, overwritten: 0, removed: 0 },
    groups: { ...preview.groups, overwritten: 0, removed: 0 },
  };
}

export async function readBackup(file: Pick<File, 'size' | 'arrayBuffer'>): Promise<string> {
  if (file.size > MAX_BACKUP_BYTES) throw new Error('Backup exceeds 32 MiB');
  return new TextDecoder('utf-8', { fatal: true }).decode(await file.arrayBuffer());
}
