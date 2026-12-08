import type { TrayDisplay } from '../api/settings';
import type { Entry } from '../types/entry';

type TrayEntry = Pick<Entry, 'id' | 'name' | 'archived'>;

export function selectableTrayEntries<T extends TrayEntry>(entries: readonly T[]): T[] {
  return entries.filter((entry) => !entry.archived);
}

export function specificTrayDisplay(
  entries: readonly TrayEntry[],
  entryId: string,
): TrayDisplay | undefined {
  if (entryId && entries.some((entry) => entry.id === entryId && !entry.archived)) {
    return { mode: 'specific', entryId };
  }
}
