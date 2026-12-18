import type { UpdateCheckResult, UpdateInfo, UpdateProgress } from '../api/updater';

export const sourceNames: Record<string, string> = {
  github: 'GitHub',
  'gh-proxy': 'gh-proxy.com',
  'gh-proxy-org': 'gh-proxy.org',
  'gh-proxy-hk': 'hk.gh-proxy.org',
  'gh-proxy-v6': 'v6.gh-proxy.org',
  'gh-proxy-cdn': 'cdn.gh-proxy.org',
  'gh-proxy-edgeone': 'edgeone.gh-proxy.org',
};

/** 双语标题之前的文字只在两种语言均缺失时使用。旧版 GitHub 列表按行清理。 */
export function releaseNotes(body: string | null | undefined, locale: string): string[] {
  const sections = { zh: [] as string[], en: [] as string[], common: [] as string[] };
  let lines = sections.common;
  for (const raw of (body ?? '').split(/\r?\n/)) {
    const line = raw.trim();
    const heading = /^##\s+(中文|English)$/i.exec(line);
    if (heading) {
      lines = heading[1] === '中文' ? sections.zh : sections.en;
      continue;
    }
    if (/^##\s+(?:What['’]s Changed|New Contributors)$/i.test(line)) {
      lines = sections.common;
      continue;
    }
    if (
      /^(?:\*\*)?Full Changelog(?:\*\*)?:/i.test(line) ||
      /^[-*] @\S+ made their first contribution in /i.test(line)
    )
      continue;
    const note = line
      .replace(/^(?:[-*+]|\d+\.|#{1,6})\s+/, '')
      .replace(/\s+by @[\w-]+ in https:\/\/github\.com\/[^/]+\/[^/]+\/pull\/\d+$/i, '')
      .replace(
        /^(?:feat|fix|docs|refactor|chore|build|ci|test|style|perf)(?:\([^)]+\))?!?:\s+/i,
        '',
      )
      .trim();
    if (note) lines.push(note);
  }
  const preferred = locale.startsWith('zh') ? sections.zh : sections.en;
  if (preferred.length) return preferred;
  if (sections.zh.length) return sections.zh;
  return sections.en.length ? sections.en : sections.common;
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
