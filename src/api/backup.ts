import { invoke } from '@tauri-apps/api/core';
import type { ImportPreview, ImportStrategy } from '../utils/backup';

interface SavedBackup {
  path: string;
  warnings: string[];
}

export const exportBackup = () => invoke<SavedBackup>('backup_export');
export const openBackupFolder = () => invoke<void>('backup_open_folder');
export const previewBackup = (json: string) => invoke<ImportPreview>('backup_preview', { json });
export const cancelBackupPreview = (token: string) =>
  invoke<void>('backup_cancel_preview', { token });
export const importBackup = (token: string, strategy: ImportStrategy) =>
  invoke<SavedBackup>('backup_import', { token, strategy });
