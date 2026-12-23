import type { DisplayUnit, Entry, Occurrence, ScheduledTime } from '../types/entry';

export interface EntryTiming {
  plannedAt?: string;
  pending?: boolean;
  completed?: boolean;
}
export type TimingFor = (entry: Entry) => EntryTiming | undefined;

export function reminderStatusKey(entry: Entry, pending?: Occurrence) {
  if (entry.entryType === 'reminder' && !entry.notification) return 'reminder.recordOnlyTag';
  if (!pending) return '';
  if (pending.delivery === 'failed' || pending.delivery === 'needsConfirmation') {
    return `reminder.delivery.${pending.delivery}`;
  }
  return 'reminder.pending';
}

export function filterEntries(
  entries: Entry[],
  type?: Entry['entryType'],
  search = '',
  { groupId, groupNames }: { groupId?: string; groupNames?: ReadonlyMap<string, string> } = {},
): Entry[] {
  const query = search.trim().toLocaleLowerCase();
  return entries.filter((entry) => {
    if ((type && entry.entryType !== type) || (groupId && entry.groupId !== groupId)) return false;
    if (!query) return true;
    const groupName = entry.groupId ? groupNames?.get(entry.groupId) : undefined;
    return (
      `${entry.name}\n${entry.note ?? ''}`.toLocaleLowerCase().includes(query) ||
      (groupName?.toLocaleLowerCase().includes(query) ?? false)
    );
  });
}

const DAY = 86_400_000;
export function parseLocalDate(iso: string): Date {
  const [year, month, day] = iso.split('-').map(Number);
  const result = new Date(0);
  result.setFullYear(year!, month! - 1, day!);
  result.setHours(0, 0, 0, 0);
  return result;
}

export function isValidDate(iso: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(iso) || Number(iso.slice(0, 4)) < 1) return false;
  const date = parseLocalDate(iso);
  return Number.isFinite(date.getTime()) && dateIso(date) === iso;
}

export function dateIso(date: Date): string {
  return `${String(date.getFullYear()).padStart(4, '0')}-${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')}`;
}

export function startOfToday(nowMs = Date.now()): Date {
  const day = new Date(nowMs);
  day.setHours(0, 0, 0, 0);
  return day;
}

function addDays(date: Date, days: number): Date {
  const result = new Date(date);
  result.setDate(result.getDate() + days);
  return result;
}

// 以本地年月日构造日历序号，避免夏令时的 23/25 小时影响计日。
function ordinal(date: Date): number {
  const day = new Date(0);
  day.setUTCFullYear(date.getFullYear(), date.getMonth(), date.getDate());
  day.setUTCHours(0, 0, 0, 0);
  return day.getTime() / DAY;
}

export function daysBetween(from: Date, toIso: string): number {
  return ordinal(parseLocalDate(toIso)) - ordinal(from);
}

export function entryDeadline(entry: Entry): Date {
  const date = parseLocalDate(entry.date);
  if (entry.time) {
    const [hour, minute] = entry.time.split(':').map(Number);
    date.setHours(hour!, minute!, 0, 0);
  }
  return date;
}

// 日历日用 UTC 序号递增，再将候选日期与原始时刻组合为本地时间。
// 这样短月截断及夏令时顺延都不会改变下一次发生的锚点。
function repeatOccurrence(entry: Entry, threshold: number, direction: 1 | -1): Date | undefined {
  const [year, month, day] = entry.date.split('-').map(Number) as [number, number, number];
  const [hour, minute] = entry.time
    ? (entry.time.split(':').map(Number) as [number, number])
    : [0, 0];
  const anchor = new Date(0);
  anchor.setUTCFullYear(year, month - 1, day);
  const anchorDay = anchor.getTime() / DAY;
  const localDay = ordinal(new Date(threshold));
  let index = direction === 1 ? Math.max(localDay - 1, anchorDay) : localDay;
  for (let checked = 0; index >= anchorDay && checked < 400; checked++, index += direction) {
    const date = new Date(index * DAY);
    const candidateMonth = date.getUTCMonth();
    if (entry.repeat === 'workday' && [0, 6].includes(date.getUTCDay())) continue;
    if (entry.repeat === 'weekly' && (index - anchorDay) % 7 !== 0) continue;
    if (entry.repeat === 'yearly' && candidateMonth !== month - 1) continue;
    if (entry.repeat === 'monthly' || entry.repeat === 'yearly') {
      const end = new Date(date);
      end.setUTCMonth(candidateMonth + 1, 0);
      if (date.getUTCDate() !== Math.min(day, end.getUTCDate())) continue;
    }
    const candidate = new Date(0);
    candidate.setFullYear(date.getUTCFullYear(), candidateMonth, date.getUTCDate());
    candidate.setHours(hour, minute, 0, 0);
    if (direction === 1 ? candidate.getTime() >= threshold : candidate.getTime() < threshold) {
      return candidate;
    }
  }
}

// 纯日期通知的 09:00 和提前阶段均不是目标时刻。
export function notificationIsTarget(entry: Entry): boolean {
  return (
    entry.entryType === 'countdown' &&
    !!entry.time &&
    !!entry.repeat &&
    !entry.notification?.countdownStages
  );
}

export function effectiveDeadline(entry: Entry, nowMs: number, timing?: EntryTiming): Date {
  if (timing?.plannedAt && (entry.entryType === 'reminder' || notificationIsTarget(entry))) {
    const planned = new Date(timing.plannedAt);
    if (
      !entry.repeat ||
      (entry.entryType === 'reminder' && timing.pending) ||
      planned.getTime() >= nowMs
    ) {
      return planned;
    }
  }
  const anchor = entryDeadline(entry);
  if (entry.entryType === 'elapsed' || !entry.repeat) return anchor;
  // 纯日期重复条目当天内保持命中，次日零点后才滚存到下一周期。
  const threshold = entry.time ? nowMs : startOfToday(nowMs).getTime();
  return repeatOccurrence(entry, threshold, 1) ?? anchor;
}

export function effectiveDateIso(entry: Entry, nowMs = Date.now(), timing?: EntryTiming): string {
  return dateIso(effectiveDeadline(entry, nowMs, timing));
}

export function effectiveTime(entry: Entry, nowMs: number, timing?: EntryTiming): string {
  const date = effectiveDeadline(entry, nowMs, timing);
  return `${String(date.getHours()).padStart(2, '0')}:${String(date.getMinutes()).padStart(2, '0')}`;
}

export function entryDays(entry: Entry, today = startOfToday()): number {
  const targetDate =
    entry.repeat && entry.entryType !== 'elapsed'
      ? effectiveDateIso(entry, today.getTime())
      : entry.date;
  const days = daysBetween(today, targetDate);
  return entry.entryType === 'elapsed' ? -days : days;
}

function calendarMonthsBetween(from: Date, to: Date): number {
  if (from > to) return -calendarMonthsBetween(to, from);
  let months = (to.getFullYear() - from.getFullYear()) * 12 + to.getMonth() - from.getMonth();
  if (to.getDate() < from.getDate()) months--;
  return months;
}

export function entryUnitValue(entry: Entry, unit: DisplayUnit, nowMs = Date.now()): number | null {
  if (entry.time) return null;
  const today = startOfToday(nowMs);
  const days = entryDays(entry, today);
  if (unit === 'day') return days;
  if (unit === 'week') return Math.trunc(days / 7);
  const targetDate =
    entry.repeat && entry.entryType !== 'elapsed'
      ? effectiveDateIso(entry, today.getTime())
      : entry.date;
  const months =
    calendarMonthsBetween(today, parseLocalDate(targetDate)) *
    (entry.entryType === 'elapsed' ? -1 : 1);
  return (unit === 'month' ? months : Math.trunc(months / 12)) || 0;
}

export function entryDisplayValue(
  entry: Entry,
  nowMs = Date.now(),
): { value: number; unit: DisplayUnit } | null {
  const unit = entry.displayUnit ?? 'day';
  const value = entryUnitValue(entry, unit, nowMs);
  return value == null ? null : { value, unit };
}

export function isExpiredCountdown(
  entry: Entry,
  nowMs = Date.now(),
  timing?: EntryTiming,
): boolean {
  if (timing?.pending) return false;
  if ((entry.entryType !== 'countdown' && entry.entryType !== 'reminder') || entry.repeat) {
    return false;
  }
  return entry.time
    ? entryDeadline(entry).getTime() < nowMs
    : addDays(entryDeadline(entry), 1).getTime() <= nowMs;
}

type Translate = (key: string, params?: Record<string, string | number>, plural?: number) => string;

// 提醒以“今天 / 日期 + 时刻”表达待办瞬间，而不是剩余天数。
function reminderDayText(entry: Entry, nowMs: number, t: Translate, timing?: EntryTiming): string {
  const date = effectiveDeadline(entry, nowMs, timing);
  const now = new Date(nowMs);
  if (
    date.getFullYear() === now.getFullYear() &&
    date.getMonth() === now.getMonth() &&
    date.getDate() === now.getDate()
  ) {
    return t('panel.compact.today');
  }
  const key =
    date.getFullYear() === now.getFullYear()
      ? 'panel.compact.monthDay'
      : 'panel.compact.yearMonthDay';
  return t(key, {
    year: date.getFullYear(),
    month: date.getMonth() + 1,
    day: date.getDate(),
  });
}

export function formatEntryText(
  entry: Entry,
  nowMs: number,
  t: Translate,
  timing?: EntryTiming,
): string {
  if (!isValidDate(entry.date)) return '';
  if (entry.entryType === 'reminder') {
    return `${reminderDayText(entry, nowMs, t, timing)} ${effectiveTime(entry, nowMs, timing)}`;
  }
  if (entry.time) return timedText(entry, nowMs, t, timing);
  const days = entryDays(entry, startOfToday(nowMs));
  const unit = entry.displayUnit ?? 'day';
  const value = entryUnitValue(entry, unit, nowMs) ?? 0;
  if (entry.entryType === 'elapsed') {
    if (days < 0) return t('panel.notStarted', { days: -days }, -days);
    if (unit !== 'day' && value > 0) return t(`panel.elapsedUnits.${unit}`, { n: value }, value);
    return t('panel.elapsed', { days }, days);
  }
  if (days === 0) return t('panel.today');
  if (unit !== 'day' && Math.abs(value) > 0) {
    return t(
      `panel.${days > 0 ? 'units' : 'expiredUnits'}.${unit}`,
      { n: Math.abs(value) },
      Math.abs(value),
    );
  }
  return t(days > 0 ? 'panel.daysLeft' : 'panel.expired', { days: Math.abs(days) }, Math.abs(days));
}

function compactDuration(unit: DisplayUnit, value: number, t: Translate): string {
  return t(`panel.compact.duration.${unit}`, { n: value });
}

function compactTimedDuration(diff: number, t: Translate): string {
  const minutesTotal = Math.floor(Math.abs(diff) / 60_000);
  const days = Math.floor(minutesTotal / 1440);
  const hours = Math.floor((minutesTotal % 1440) / 60);
  const minutes = minutesTotal % 60;
  if (days > 0) return t('panel.compact.duration.daysHours', { d: days, h: hours });
  if (hours > 0 && minutes === 0) return t('panel.compact.duration.hours', { h: hours });
  if (hours > 0) return t('panel.compact.duration.hoursMinutes', { h: hours, m: minutes });
  if (minutes > 0) return t('panel.compact.duration.minutes', { m: minutes });
  return '';
}

// 快捷面板只保留辨认条目所需的最短时间语义，完整叙述留在主窗口。
export function formatCompactEntryText(
  entry: Entry,
  nowMs: number,
  t: Translate,
  timing?: EntryTiming,
): string {
  if (!isValidDate(entry.date)) return '';
  if (entry.entryType === 'reminder') return effectiveTime(entry, nowMs, timing);
  if (entry.time) {
    const diff = effectiveDeadline(entry, nowMs, timing).getTime() - nowMs;
    const duration = compactTimedDuration(diff, t);
    if (!duration) {
      if (entry.entryType === 'elapsed') {
        return t(diff > 0 ? 'panel.compact.soon' : 'panel.compact.justStarted');
      }
      return t(diff < 0 ? 'panel.compact.expiredOnly' : 'panel.compact.soon');
    }
    if (entry.entryType === 'elapsed') {
      return t(diff > 0 ? 'panel.compact.after' : 'panel.compact.since', { duration });
    }
    return diff < 0 ? t('panel.compact.overdue', { duration }) : duration;
  }

  const days = entryDays(entry, startOfToday(nowMs));
  if (entry.entryType === 'countdown' && days === 0) return t('panel.compact.today');
  if (entry.entryType === 'elapsed' && days === 0) return t('panel.compact.justStarted');
  const preferredUnit = entry.displayUnit ?? 'day';
  const preferredValue = entryUnitValue(entry, preferredUnit, nowMs) ?? 0;
  const unit = preferredUnit !== 'day' && Math.abs(preferredValue) > 0 ? preferredUnit : 'day';
  const value = unit === 'day' ? Math.abs(days) : Math.abs(preferredValue);
  const duration = compactDuration(unit, value, t);
  if (entry.entryType === 'elapsed') {
    return t(days < 0 ? 'panel.compact.after' : 'panel.compact.since', { duration });
  }
  return days < 0 ? t('panel.compact.overdue', { duration }) : duration;
}

export function formatCompactEntryMeta(
  entry: Entry,
  nowMs: number,
  t: Translate,
  timing?: EntryTiming,
): string {
  if (!isValidDate(entry.date)) return '';
  if (entry.entryType === 'reminder') return reminderDayText(entry, nowMs, t, timing);
  if (entry.repeat && entry.time && entry.entryType === 'countdown') {
    return `${t(`config.repeat.${entry.repeat}`)} · ${effectiveTime(entry, nowMs, timing)}`;
  }
  const date = effectiveDeadline(entry, nowMs, timing);
  const now = new Date(nowMs);
  const key =
    date.getFullYear() === now.getFullYear()
      ? 'panel.compact.monthDay'
      : 'panel.compact.yearMonthDay';
  const dateText = t(key, {
    year: date.getFullYear(),
    month: date.getMonth() + 1,
    day: date.getDate(),
  });
  return entry.time ? `${dateText} · ${effectiveTime(entry, nowMs, timing)}` : dateText;
}

export function formatEntryScheduleMeta(
  entry: Entry,
  nowMs: number,
  t: Translate,
  timing?: EntryTiming,
): string {
  const date = effectiveDateIso(entry, nowMs, timing);
  const occurrence =
    entry.repeat && entry.entryType !== 'elapsed'
      ? `${t(`config.repeat.${entry.repeat}`)} · ${timing?.pending && entry.entryType === 'reminder' ? date : `${t('config.nextOccurrence')} ${date}`}`
      : date;
  return entry.time ? `${occurrence} · ${effectiveTime(entry, nowMs, timing)}` : occurrence;
}

function timedText(entry: Entry, nowMs: number, t: Translate, timing?: EntryTiming): string {
  const diff = effectiveDeadline(entry, nowMs, timing).getTime() - nowMs;
  const abs = Math.floor(Math.abs(diff) / 60_000);
  const days = Math.floor(abs / 1440);
  const hours = Math.floor((abs % 1440) / 60);
  const minutes = abs % 60;
  const prefix =
    entry.entryType === 'elapsed'
      ? diff > 0
        ? 'notStartedTime'
        : 'elapsedTime'
      : diff < 0
        ? 'ago'
        : 'left';
  if (days > 0) return t(`panel.${prefix}.daysHours`, { d: days, h: hours });
  if (hours > 0) return t(`panel.${prefix}.hoursMinutes`, { h: hours, m: minutes });
  if (minutes > 0) return t(`panel.${prefix}.minutes`, { m: minutes });
  if (entry.entryType === 'elapsed')
    return t(diff > 0 ? 'panel.notStartedSoon' : 'panel.justStarted');
  return t(diff < 0 ? 'panel.expiredOnly' : 'panel.soon');
}

export type EntrySection = 'now' | 'soon' | 'elapsed' | 'later' | 'past';
const SECTION_ORDER: EntrySection[] = ['now', 'soon', 'elapsed', 'later', 'past'];
export function sectionOf(entry: Entry, nowMs = Date.now(), timing?: EntryTiming): EntrySection {
  if (timing?.pending) return 'now';
  if (entry.entryType === 'elapsed') return 'elapsed';
  if (isExpiredCountdown(entry, nowMs, timing)) return 'past';
  const days = daysBetween(new Date(nowMs), effectiveDateIso(entry, nowMs, timing));
  return days <= 0 ? 'now' : days <= 7 ? 'soon' : 'later';
}

/** 下一次可能改变分区/排序结构的时刻：次日零点或某个条目到达/过期边界。 */
export function nextStructureBoundary(
  entries: Entry[],
  nowMs = Date.now(),
  timingFor?: TimingFor,
): number {
  let next = addDays(startOfToday(nowMs), 1).getTime();
  for (const entry of entries) {
    if (entry.archived || entry.entryType === 'elapsed') continue;
    const deadline = effectiveDeadline(entry, nowMs, timingFor?.(entry)).getTime();
    if (!Number.isFinite(deadline)) continue;
    const boundary = entry.time ? deadline + 1 : addDays(entryDeadline(entry), 1).getTime();
    if (boundary > nowMs && boundary < next) next = boundary;
  }
  return next;
}

// 分组与排序键逐条预计算：同一轮渲染里 timing、分区和截止时间只求值一次。
interface DecoratedEntry {
  entry: Entry;
  pending: boolean;
  pinned: boolean;
  manualIndex: number;
  deadline: number;
  section: EntrySection;
  rank: number;
  past: boolean;
}

function decorate(entry: Entry, nowMs: number, timing?: EntryTiming): DecoratedEntry {
  const section = sectionOf(entry, nowMs, timing);
  return {
    entry,
    pending: !!timing?.pending,
    pinned: !!entry.pinned,
    manualIndex: entry.sortIndex ?? Number.MAX_SAFE_INTEGER,
    deadline: effectiveDeadline(entry, nowMs, timing).getTime(),
    section,
    rank: SECTION_ORDER.indexOf(section),
    past: section === 'past',
  };
}

function compareDecorated(a: DecoratedEntry, b: DecoratedEntry, manualOrder = false): number {
  if (!manualOrder) {
    const pending = Number(b.pending) - Number(a.pending);
    if (pending) return pending;
  }
  if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
  if (!manualOrder) {
    const section = a.rank - b.rank;
    if (section) return section;
  }
  const manual = a.manualIndex - b.manualIndex;
  if (manual) return manual;
  const diff = a.deadline - b.deadline;
  return (a.past ? -diff : diff) || a.entry.id.localeCompare(b.entry.id);
}

function groupsOf(decorated: DecoratedEntry[]): { key: EntrySection; items: Entry[] }[] {
  const groups: { key: EntrySection; items: Entry[] }[] = [];
  for (const item of decorated) {
    const last = groups[groups.length - 1];
    if (last?.key === item.section) last.items.push(item.entry);
    else groups.push({ key: item.section, items: [item.entry] });
  }
  return groups;
}

export function groupedEntries(
  entries: Entry[],
  nowMs = Date.now(),
  timingFor?: TimingFor,
): { key: EntrySection; items: Entry[] }[] {
  const buckets = new Map<EntrySection, DecoratedEntry[]>();
  for (const entry of entries) {
    const item = decorate(entry, nowMs, timingFor?.(entry));
    const bucket = buckets.get(item.section);
    if (bucket) bucket.push(item);
    else buckets.set(item.section, [item]);
  }
  const groups: { key: EntrySection; items: Entry[] }[] = [];
  for (const key of SECTION_ORDER) {
    const bucket = buckets.get(key);
    if (!bucket?.length) continue;
    bucket.sort((a, b) => compareDecorated(a, b));
    groups.push({ key, items: bucket.map((item) => item.entry) });
  }
  return groups;
}

export type ConfigGroup = 'now' | 'week' | 'elapsed' | 'later' | 'past';
export function groupForConfig(
  entries: Entry[],
  nowMs = Date.now(),
  timingFor?: TimingFor,
): { key: ConfigGroup; items: Entry[] }[] {
  return groupedEntries(entries, nowMs, timingFor).map((group) => ({
    ...group,
    key: group.key === 'soon' ? 'week' : group.key,
  }));
}

export function sortEntries(entries: Entry[], nowMs = Date.now(), timingFor?: TimingFor): Entry[] {
  const manual = entries.some((entry) => entry.sortIndex != null);
  return entries
    .map((entry) => decorate(entry, nowMs, timingFor?.(entry)))
    .sort((a, b) => compareDecorated(a, b, manual))
    .map((item) => item.entry);
}

function repeatCycleStart(entry: Entry, end: Date, created: Date): Date {
  const previous = repeatOccurrence(entry, end.getTime(), -1);
  return previous && previous > created ? previous : created;
}

// 有终点的倒数日使用真实区间；循环条目使用上一发生点到下一发生点的当前周期。
function countdownProgress(entry: Entry, nowMs: number, timing?: EntryTiming) {
  if (entry.archived || entry.entryType !== 'countdown' || isExpiredCountdown(entry, nowMs, timing))
    return null;
  const created = new Date(entry.createdAt);
  if (!Number.isFinite(created.getTime()) || !isValidDate(entry.date)) return null;
  const end = entry.repeat ? effectiveDeadline(entry, nowMs, timing) : entryDeadline(entry);
  const start = entry.repeat ? repeatCycleStart(entry, end, created) : created;
  const span = entry.time ? end.getTime() - start.getTime() : daysBetween(start, dateIso(end));
  const passed = entry.time ? nowMs - start.getTime() : ordinal(new Date(nowMs)) - ordinal(start);
  if (!Number.isFinite(span) || span <= 0) return null;
  return {
    progress: Math.max(0, Math.min(1, passed / span)),
    days: daysBetween(new Date(nowMs), dateIso(end)),
    start,
    end,
  };
}

export function entryProgress(entry: Entry, nowMs: number, timing?: EntryTiming) {
  const range = countdownProgress(entry, nowMs, timing);
  if (!range) return null;
  return { ...range, start: dateIso(range.start), end: dateIso(range.end) };
}

export function timelineGroups(entries: Entry[], nowMs: number, timingFor?: TimingFor) {
  const today = dateIso(new Date(nowMs));
  const groups = new Map<string, Entry[]>();
  const elapsed: Entry[] = [];
  const dated = entries
    .map((entry) => ({ entry, occurrence: effectiveDeadline(entry, nowMs, timingFor?.(entry)) }))
    .sort(
      (a, b) =>
        a.occurrence.getTime() - b.occurrence.getTime() || a.entry.id.localeCompare(b.entry.id),
    );
  for (const { entry, occurrence } of dated) {
    const date = dateIso(occurrence);
    if (entry.entryType === 'elapsed' && occurrence.getTime() <= nowMs) {
      elapsed.push(entry);
    } else {
      const items = groups.get(date);
      if (items) items.push(entry);
      else groups.set(date, [entry]);
    }
  }
  return {
    days: Array.from(groups, ([date, items]) => ({ date, today: date === today, items })),
    elapsed,
  };
}

function elapsedMilestone(entry: Entry, nowMs: number, start: Date, next: Date | undefined) {
  if (
    (!entry.notification?.anniversary && !entry.notification?.hundredDays) ||
    !next ||
    dateIso(next) <= entry.date ||
    nowMs < start.getTime()
  )
    return null;
  const span = entry.time ? next.getTime() - start.getTime() : daysBetween(start, dateIso(next));
  const passed = entry.time
    ? nowMs - start.getTime()
    : daysBetween(start, dateIso(new Date(nowMs)));
  return { start, end: next, progress: passed / span };
}

export function timelineProgress(
  entry: Entry,
  nowMs: number,
  timing?: EntryTiming,
  next?: ScheduledTime | null,
) {
  if (entry.archived || !isValidDate(entry.date)) return null;
  const planned = next ? new Date(next.plannedAt) : undefined;
  const upcoming = planned && planned.getTime() >= nowMs ? planned : undefined;
  const range =
    entry.entryType === 'elapsed'
      ? elapsedMilestone(entry, nowMs, entryDeadline(entry), upcoming)
      : countdownProgress(entry, nowMs, timing);
  if (!range) return null;
  const stage =
    entry.entryType === 'countdown' &&
    entry.notification?.countdownStages &&
    upcoming &&
    dateIso(upcoming) < dateIso(range.end)
      ? upcoming
      : undefined;
  return { start: range.start, end: range.end, progress: range.progress, stage };
}

export function featuredEntry(
  entries: Entry[],
  nearIsleEntryId?: string | null,
  timingFor?: TimingFor,
): Entry | null {
  if (!nearIsleEntryId) return null;
  for (const entry of entries) {
    if (entry.id === nearIsleEntryId && entry.archived !== true && !timingFor?.(entry)?.completed) {
      return entry;
    }
  }
  return null;
}

export function panelSelection(
  entries: Entry[],
  nearIsleEntryId: string | null,
  nowMs: number,
  showExpired: boolean,
  limit = 6,
  timingFor?: TimingFor,
) {
  const active: { entry: Entry; timing?: EntryTiming }[] = [];
  for (const entry of entries) {
    if (entry.archived) continue;
    const timing = timingFor?.(entry);
    if (timing?.completed) continue;
    active.push({ entry, timing });
  }
  const featured = active.find(({ entry }) => entry.id === nearIsleEntryId)?.entry ?? null;
  const featuredId = featured?.id;
  const cap = Math.max(5, Math.min(8, Number.isFinite(limit) ? Math.trunc(limit) : 6));
  const take = Math.max(0, cap - (featured ? 1 : 0));
  const selected: DecoratedEntry[] = [];
  for (const { entry, timing } of active) {
    if (entry.id === featuredId) continue;
    if (!showExpired && isExpiredCountdown(entry, nowMs, timing)) continue;
    const item = decorate(entry, nowMs, timing);
    // 分区始终是第一排序键；面板只保留前 K 个候选，避免整表排序。
    let low = 0;
    let high = selected.length;
    while (low < high) {
      const mid = (low + high) >> 1;
      const other = selected[mid]!;
      if (item.rank < other.rank || (item.rank === other.rank && compareDecorated(item, other) < 0))
        high = mid;
      else low = mid + 1;
    }
    if (low >= take) continue;
    selected.splice(low, 0, item);
    if (selected.length > take) selected.pop();
  }
  return { featured, groups: groupsOf(selected) };
}
