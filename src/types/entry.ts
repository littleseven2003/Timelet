export type EntryType = 'countdown' | 'elapsed' | 'reminder';

/** 条目天数展示单位 */
export type DisplayUnit = 'day' | 'week' | 'month' | 'year';

/** 循环规则（纯日期倒数日支持周、月、年） */
export type RepeatRule = 'daily' | 'workday' | 'weekly' | 'monthly' | 'yearly';

/** 提醒规则，与 Rust NotificationRule 的 camelCase 序列化一致 */
export interface NotificationRule {
  revision: string;
  /** UTC 时间（RFC 3339） */
  enabledAt: string;
  countdownStages?: boolean;
  anniversary?: boolean;
  hundredDays?: boolean;
}

export type OccurrenceStatus = 'pending' | 'completed';

export type DeliveryStatus =
  'pending' | 'submitting' | 'submitted' | 'failed' | 'needsConfirmation';

/** 单次提醒发生记录，与 Rust Occurrence 的 camelCase 序列化一致 */
export interface Occurrence {
  id: string;
  entryId: string;
  revision: string;
  /** UTC 时间（RFC 3339） */
  plannedAt: string;
  /** 稍后提醒后的有效时间，UTC（RFC 3339） */
  effectiveAt: string;
  status: OccurrenceStatus;
  delivery: DeliveryStatus;
  lastError: string | null;
  localDate?: string;
  submissionId?: string;
  deliverySuppressed?: boolean;
}

/** 提醒运行状态，与 Rust ReminderState 一致；可选时间缺失时序列化为 null */
export interface ReminderState {
  /** UTC 时间（RFC 3339），null 表示未暂停 */
  pausedUntil: string | null;
  occurrences: Occurrence[];
}

export interface ScheduledTime {
  localDate: string;
  plannedAt: string;
}

export interface ReminderSchedule {
  next: ScheduledTime | null;
  latest: ScheduledTime | null;
}

export interface ReminderSnapshot {
  reminderState: ReminderState;
  completedEntries: Record<string, string>;
  completedCount: number;
  historyVersion: string;
  schedules: { entryId: string; schedule: ReminderSchedule }[];
}

export interface ReminderPermission {
  /** 当前平台和运行方式是否已启用原生调度器 */
  supported: boolean;
  authorization:
    'notDetermined' | 'denied' | 'authorized' | 'provisional' | 'unknown' | 'unsupported';
  alertsEnabled: boolean;
  notificationCenterEnabled: boolean;
}

export interface EntryGroup {
  id: string;
  name: string;
}

export interface Entry {
  id: string;
  name: string;
  /** countdown：距目标日；elapsed：自起始日已过；reminder：指定时刻提醒 */
  entryType: EntryType;
  /** ISO 日期（YYYY-MM-DD） */
  date: string;
  /** 可选时刻（HH:mm），缺失表示纯日期条目 */
  time?: string;
  /** 循环规则，缺失表示单次 */
  repeat?: RepeatRule;
  /** 展示单位，缺失按天 */
  displayUnit?: DisplayUnit;
  /** 选填备注，面板悬停时展示 */
  note?: string;
  /** 缺失表示未分组 */
  groupId?: string;
  /** 手动排序值（拖拽后生成），缺失表示按自动规则排序 */
  sortIndex?: number;
  /** 归档后离开活动视图，可恢复；缺失表示活动条目 */
  archived?: boolean;
  /** 提醒规则；缺失或 null 表示未开启，与 Rust Option 序列化一致 */
  notification?: NotificationRule | null;
  pinned: boolean;
  createdAt: string;
  updatedAt: string;
}
