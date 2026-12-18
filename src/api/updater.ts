import { Channel, invoke } from '@tauri-apps/api/core';

/** 可用更新元数据，与 Rust updater_check 的 update 字段一致 */
export interface UpdateInfo {
  version: string;
  notes?: string | null;
  pubDate?: string | null;
  prerelease?: boolean;
}

/** updater_check 实际采用的更新源 */
export interface MirrorInfo {
  id: string;
  latencyMs: number;
}

export interface UpdateCheckResult {
  currentVersion: string;
  dismissedVersion?: string | null;
  mirror: MirrorInfo | null;
  update: UpdateInfo | null;
}

/** updater_download 通过 Tauri Channel 推送的下载进度 */
export interface UpdateProgress {
  downloadedBytes: number;
  /** 未知总大小时 Rust 返回 null */
  totalBytes: number | null;
}

export type UpdateCheckTrigger = 'manual' | 'window_open' | 'window_focus';

export const checkForUpdates = (trigger: UpdateCheckTrigger = 'manual') =>
  invoke<UpdateCheckResult>('updater_check', { trigger });

export function downloadUpdate(
  version: string,
  onProgress: (progress: UpdateProgress) => void,
): Promise<void> {
  const channel = new Channel<UpdateProgress>();
  channel.onmessage = onProgress;
  return invoke<void>('updater_download', { version, onProgress: channel });
}

export const installUpdate = (version: string) => invoke<void>('updater_install', { version });
