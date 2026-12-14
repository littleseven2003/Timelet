import type { UpdateMirrorMode } from '../api/settings';
import type { UpdateCheckResult, UpdateInfo, UpdateProgress } from '../api/updater';

export const updateMirrorModes: UpdateMirrorMode[] = [
  'auto',
  'github',
  'ghfast',
  'gh-proxy',
  'gh-proxy-org',
  'gh-proxy-hk',
];

export function normalizeMirrorMode(value: string | null | undefined): UpdateMirrorMode {
  const mode = value?.trim().toLowerCase();
  return updateMirrorModes.find((id) => id === mode) ?? 'auto';
}

export function isUpdateIgnored(
  update: UpdateInfo | null | undefined,
  ignoredVersion: string | null | undefined,
): boolean {
  return !!update && !!ignoredVersion && update.version === ignoredVersion;
}

/** 自动检查尊重永久忽略和当前会话内的手动关闭 */
export function shouldAnnounceUpdate(
  result: UpdateCheckResult | null | undefined,
  ignoredVersion: string | null | undefined,
  dismissedVersion?: string,
): boolean {
  return (
    !!result?.update &&
    !isUpdateIgnored(result.update, ignoredVersion) &&
    result.update.version !== result.dismissedVersion &&
    result.update.version !== dismissedVersion
  );
}

/** 总大小未知时返回 null，界面据此显示不确定进度条 */
export function updateProgressPercent(progress: UpdateProgress | null | undefined): number | null {
  if (!progress) return null;
  const total = Number(progress.totalBytes);
  const downloaded = Number(progress.downloadedBytes);
  if (!Number.isFinite(total) || total <= 0 || !Number.isFinite(downloaded)) return null;
  return Math.min(100, Math.max(0, (downloaded / total) * 100));
}

export function formatBytes(bytes: number, locale = 'en-US'): string {
  if (!Number.isFinite(bytes) || bytes < 0) return '—';
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  const units = ['KB', 'MB', 'GB', 'TB'];
  let value = bytes / 1024;
  let index = 0;
  while (value >= 1024 && index < units.length - 1) {
    value /= 1024;
    index++;
  }
  const maximumFractionDigits = value >= 100 ? 0 : value >= 10 ? 1 : 2;
  return `${value.toLocaleString(locale, { maximumFractionDigits })} ${units[index]}`;
}

export function formatUpdateDate(pubDate: string | null | undefined, locale = 'en-US'): string {
  if (!pubDate) return '';
  const date = new Date(pubDate);
  if (Number.isNaN(date.getTime())) return pubDate;
  return date.toLocaleDateString(locale, { dateStyle: 'medium' });
}
