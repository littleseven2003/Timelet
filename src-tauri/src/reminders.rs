use std::collections::HashSet;

use chrono::{
    DateTime, Datelike, Duration, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, Offset,
    SecondsFormat, TimeZone, Utc, Weekday,
};
use serde::{Deserialize, Serialize};

pub(crate) const SUMMARY_PREFIX: &str = "timelet-summary:";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NotificationRule {
    pub revision: String,
    pub enabled_at: DateTime<Utc>,
}

impl NotificationRule {
    pub fn validate(&self) -> Result<(), String> {
        validate_identifier(&self.revision)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum OccurrenceStatus {
    Pending,
    Completed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum DeliveryStatus {
    Pending,
    Submitting,
    Submitted,
    Failed,
    NeedsConfirmation,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Occurrence {
    pub id: String,
    pub entry_id: String,
    pub revision: String,
    pub planned_at: DateTime<Utc>,
    // 通知锚点日期（本地日历日）；由调度计算产生，旧记录缺失。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_date: Option<NaiveDate>,
    pub effective_at: DateTime<Utc>,
    pub status: OccurrenceStatus,
    pub delivery: DeliveryStatus,
    pub last_error: Option<String>,
    // 汇总与普通提交可共用的稳定系统标识；旧记录缺失。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submission_id: Option<String>,
    // UI 完成后撤销不自动发送；稍后或主动重试由事务解除。
    #[serde(default, skip_serializing_if = "is_false")]
    pub delivery_suppressed: bool,
}

impl Occurrence {
    pub fn new(
        entry_id: String,
        revision: String,
        planned_at: DateTime<Utc>,
    ) -> Result<Self, String> {
        validate_identifier(&entry_id)?;
        validate_identifier(&revision)?;
        Ok(Self {
            id: occurrence_id(&entry_id, &revision, planned_at),
            entry_id,
            revision,
            planned_at,
            local_date: None,
            effective_at: planned_at,
            status: OccurrenceStatus::Pending,
            delivery: DeliveryStatus::Pending,
            last_error: None,
            submission_id: None,
            delivery_suppressed: false,
        })
    }

    pub fn validate(&self) -> Result<(), String> {
        validate_identifier(&self.entry_id)?;
        validate_identifier(&self.revision)?;
        if self.id != occurrence_id(&self.entry_id, &self.revision, self.planned_at) {
            return Err("提醒发生标识与条目、规则修订或计划时间不一致".into());
        }
        if self.effective_at < self.planned_at {
            return Err("提醒有效时间不能早于计划时间".into());
        }
        if let Some(id) = &self.submission_id {
            validate_identifier(id)?;
            if *id != self.request_id()
                && !id
                    .strip_prefix(SUMMARY_PREFIX)
                    .is_some_and(|key| key.starts_with("timelet:"))
            {
                return Err("通知请求标识与发生记录不一致".into());
            }
        }
        Ok(())
    }

    pub(crate) fn request_id(&self) -> String {
        if self.effective_at == self.planned_at {
            return self.id.clone();
        }
        format!(
            "{}:snooze:{}",
            self.id,
            self.effective_at
                .to_rfc3339_opts(SecondsFormat::AutoSi, true)
        )
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReminderState {
    pub paused_until: Option<DateTime<Utc>>,
    pub occurrences: Vec<Occurrence>,
}

impl ReminderState {
    pub fn validate(&self) -> Result<(), String> {
        let mut ids = HashSet::new();
        for occurrence in &self.occurrences {
            occurrence.validate()?;
            if !ids.insert(&occurrence.id) {
                return Err("提醒发生记录重复".into());
            }
        }
        Ok(())
    }
}

fn occurrence_id(entry_id: &str, revision: &str, planned_at: DateTime<Utc>) -> String {
    // 长度前缀避免标识中的分隔符碰撞；统一 UTC 保证同一时刻不因时区写法而重复。
    format!(
        "timelet:{}:{}:{}:{}:{}",
        entry_id.len(),
        entry_id,
        revision.len(),
        revision,
        planned_at.to_rfc3339_opts(SecondsFormat::AutoSi, true)
    )
}

fn validate_identifier(value: &str) -> Result<(), String> {
    if value.trim().is_empty() || value.contains('\0') {
        return Err("提醒条目或规则修订标识为空或无法识别".into());
    }
    Ok(())
}

fn is_false(value: &bool) -> bool {
    !*value
}

// 一次调度计算的结果：next 是 now 及之后最近的一次，latest 是 now 及之前最近的一次。
// latest 允许明显早于 now，调度层据此区分“刚跨过正常 tick”和“重启后不应补发的旧记录”。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScheduledTime {
    pub(crate) local_date: NaiveDate,
    pub(crate) planned_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReminderSchedule {
    pub(crate) next: Option<ScheduledTime>,
    pub(crate) latest: Option<ScheduledTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RepeatKind {
    Daily,
    Workday,
}

impl RepeatKind {
    fn allows(self, date: NaiveDate) -> bool {
        match self {
            Self::Daily => true,
            Self::Workday => !matches!(date.weekday(), Weekday::Sat | Weekday::Sun),
        }
    }
}

const DEFAULT_REMINDER_TIME: (u32, u32) = (9, 0);
// 正常时区里下一次发生最多跨一个周末或一次夏令时切换；上限只防止异常数据无限循环。
const MAX_SEARCH_DAYS: u32 = 400;

/// 纯函数计算条目的提醒计划，所有“当前时间”和时区都由调用方注入。
///
/// 返回的 `next` 不早于 `now`，`latest` 不晚于 `now`；两种情况都只接受
/// `planned_at >= enabledAt` 的发生。归档、未启用通知、无效字段返回 `None`；
/// 单次条目若唯一发生早于启用时间，也返回 `None`。
pub(crate) fn calculate_schedule<Tz: TimeZone>(
    entry: &crate::storage::Entry,
    now: DateTime<Utc>,
    tz: &Tz,
) -> Option<ReminderSchedule> {
    if entry.archived == Some(true) {
        return None;
    }
    let rule = entry.notification.as_ref()?;
    let anchor = NaiveDate::parse_from_str(&entry.date, "%Y-%m-%d").ok()?;

    let repeat = match entry.repeat.as_deref() {
        None => None,
        Some("daily") => Some(RepeatKind::Daily),
        Some("workday") => Some(RepeatKind::Workday),
        Some(_) => return None,
    };

    // 三类条目：reminder 必须带时刻；带时刻倒数日可循环，纯日期倒数日固定 09:00；
    // 正数日为起始日单次通知，未填时刻时同样使用 09:00。
    let (time, repeat) = match entry.entry_type.as_str() {
        "reminder" => (parse_entry_time(entry.time.as_deref()?)?, repeat),
        "countdown" => match entry.time.as_deref() {
            Some(value) => (parse_entry_time(value)?, repeat),
            None if repeat.is_none() => (default_reminder_time()?, None),
            None => return None,
        },
        "elapsed" if repeat.is_none() => match entry.time.as_deref() {
            Some(value) => (parse_entry_time(value)?, None),
            None => (default_reminder_time()?, None),
        },
        _ => return None,
    };

    let enabled_at = rule.enabled_at;
    let now_local_date = now.with_timezone(tz).date_naive();

    let Some(repeat) = repeat else {
        let planned_at = resolve_local(tz, anchor, time)?;
        if planned_at < enabled_at {
            return None;
        }
        let scheduled = ScheduledTime {
            local_date: anchor,
            planned_at,
        };
        return Some(ReminderSchedule {
            next: (planned_at >= now).then(|| scheduled.clone()),
            latest: (planned_at <= now).then_some(scheduled),
        });
    };

    // 从 now、锚点以及启用时间前一日三者中较晚者开始，避免锚点很远时逐日空转；
    // 启用时间前一日是保守下界，确保“当天稍晚才启用”的发生不会被漏算。
    let enabled_local_date = enabled_at.with_timezone(tz).date_naive();
    let search_start = now_local_date
        .max(anchor)
        .max(enabled_local_date.pred_opt().unwrap_or(enabled_local_date));

    let next = find_next(tz, anchor, time, repeat, search_start, now, enabled_at);
    let latest = if now < enabled_at {
        None
    } else {
        find_latest(tz, anchor, time, repeat, now_local_date, now, enabled_at)
    };

    match (next, latest) {
        (None, None) => None,
        (next, latest) => Some(ReminderSchedule { next, latest }),
    }
}

fn find_next<Tz: TimeZone>(
    tz: &Tz,
    anchor: NaiveDate,
    time: NaiveTime,
    repeat: RepeatKind,
    start: NaiveDate,
    now: DateTime<Utc>,
    enabled_at: DateTime<Utc>,
) -> Option<ScheduledTime> {
    let mut date = first_repeating_date(anchor, start, repeat)?;
    for _ in 0..MAX_SEARCH_DAYS {
        if let Some(planned_at) = resolve_local(tz, date, time) {
            if planned_at >= enabled_at && planned_at >= now {
                return Some(ScheduledTime {
                    local_date: date,
                    planned_at,
                });
            }
        }
        date = first_repeating_date(anchor, date.succ_opt()?, repeat)?;
    }
    None
}

fn find_latest<Tz: TimeZone>(
    tz: &Tz,
    anchor: NaiveDate,
    time: NaiveTime,
    repeat: RepeatKind,
    start: NaiveDate,
    now: DateTime<Utc>,
    enabled_at: DateTime<Utc>,
) -> Option<ScheduledTime> {
    let mut date = start;
    let enabled_date = enabled_at.with_timezone(tz).date_naive();
    let lower = anchor.max(enabled_date.pred_opt().unwrap_or(enabled_date));
    for _ in 0..MAX_SEARCH_DAYS {
        if date < lower {
            return None;
        }
        if repeat.allows(date) {
            if let Some(planned_at) = resolve_local(tz, date, time) {
                if planned_at <= now && planned_at >= enabled_at {
                    return Some(ScheduledTime {
                        local_date: date,
                        planned_at,
                    });
                }
            }
        }
        date = date.pred_opt()?;
    }
    None
}

fn first_repeating_date(
    anchor: NaiveDate,
    start: NaiveDate,
    repeat: RepeatKind,
) -> Option<NaiveDate> {
    let mut date = anchor.max(start);
    // 工作日最多向后再跨两天；循环上限只是防御。
    for _ in 0..=7 {
        if repeat.allows(date) {
            return Some(date);
        }
        date = date.succ_opt()?;
    }
    None
}

fn default_reminder_time() -> Option<NaiveTime> {
    NaiveTime::from_hms_opt(DEFAULT_REMINDER_TIME.0, DEFAULT_REMINDER_TIME.1, 0)
}

fn parse_entry_time(value: &str) -> Option<NaiveTime> {
    let bytes = value.as_bytes();
    if bytes.len() != 5 || bytes[2] != b':' {
        return None;
    }
    if !bytes[..2].iter().all(u8::is_ascii_digit) || !bytes[3..].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let hour = value[..2].parse::<u32>().ok()?;
    let minute = value[3..].parse::<u32>().ok()?;
    NaiveTime::from_hms_opt(hour, minute, 0)
}

fn resolve_local<Tz: TimeZone>(tz: &Tz, date: NaiveDate, time: NaiveTime) -> Option<DateTime<Utc>> {
    let local = date.and_time(time);
    resolve_existing(tz, local).or_else(|| resolve_gap(tz, local))
}

fn resolve_existing<Tz: TimeZone>(tz: &Tz, local: NaiveDateTime) -> Option<DateTime<Utc>> {
    match tz.from_local_datetime(&local) {
        LocalResult::Single(dt) => Some(dt.with_timezone(&Utc)),
        // 回拨歧义取较早的 UTC 一次，保证同一本地日期只发生一次。
        LocalResult::Ambiguous(earlier, _) => Some(earlier.with_timezone(&Utc)),
        LocalResult::None => None,
    }
}

fn resolve_gap<Tz: TimeZone>(tz: &Tz, local: NaiveDateTime) -> Option<DateTime<Utc>> {
    // 缺失时刻（春季跳变）按跳变长度向前平移，而不是落到跳变终点。
    // 以本地时间当作 UTC 采样前后两天，找出正向偏移跳变。
    let mut previous = utc_offset_seconds(tz, local.checked_add_signed(Duration::hours(-48))?);
    let mut gap_seconds = 0;
    for hours in -47_i64..=48 {
        let current = utc_offset_seconds(tz, local.checked_add_signed(Duration::hours(hours))?);
        if current > previous {
            gap_seconds = current - previous;
            break;
        }
        previous = current;
    }
    if gap_seconds > 0 {
        let shifted = local.checked_add_signed(Duration::seconds(i64::from(gap_seconds)))?;
        if let Some(resolved) = resolve_existing(tz, shifted) {
            return Some(resolved);
        }
    }
    // 防御性回退：逐分钟找第一个有效本地时刻，限制在两天内。
    for minutes in 1_i64..=(48 * 60) {
        if let Some(resolved) =
            resolve_existing(tz, local.checked_add_signed(Duration::minutes(minutes))?)
        {
            return Some(resolved);
        }
    }
    None
}

fn utc_offset_seconds<Tz: TimeZone>(tz: &Tz, utc: NaiveDateTime) -> i32 {
    tz.offset_from_utc_datetime(&utc).fix().local_minus_utc()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn instant(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value).unwrap().into()
    }

    #[test]
    fn occurrence_identity_survives_snooze_and_timezone_representation() {
        let utc = instant("2026-10-19T09:00:00Z");
        let local = instant("2026-10-19T17:00:00+08:00");
        let mut occurrence = Occurrence::new("entry:a".into(), "rev:1".into(), utc).unwrap();
        let equivalent = Occurrence::new("entry:a".into(), "rev:1".into(), local).unwrap();
        assert_eq!(occurrence.id, equivalent.id);
        occurrence.effective_at = utc + chrono::Duration::minutes(10);
        occurrence.status = OccurrenceStatus::Completed;
        occurrence.delivery = DeliveryStatus::Submitted;
        let persisted = serde_json::to_vec(&occurrence).unwrap();
        let restored: Occurrence = serde_json::from_slice(&persisted).unwrap();
        assert_eq!(restored, occurrence);
        assert_eq!(restored.id, equivalent.id);
        assert!(restored.validate().is_ok());
        assert_ne!(
            occurrence.id,
            Occurrence::new("entry:a".into(), "rev:2".into(), utc)
                .unwrap()
                .id
        );
        assert_ne!(
            occurrence_id("a:b", "c", utc),
            occurrence_id("a", "b:c", utc)
        );
    }

    #[test]
    fn damaged_or_duplicate_occurrences_are_rejected() {
        let mut occurrence =
            Occurrence::new("a".into(), "r1".into(), instant("2026-10-19T09:00:00Z")).unwrap();
        let mut state = ReminderState {
            occurrences: vec![occurrence.clone(), occurrence.clone()],
            ..Default::default()
        };
        assert!(state.validate().is_err());
        state.occurrences.pop();
        assert!(state.validate().is_ok());
        occurrence.revision = "r2".into();
        assert!(occurrence.validate().is_err());
        occurrence.revision = "r1".into();
        occurrence.effective_at = occurrence.planned_at - chrono::Duration::seconds(1);
        assert!(occurrence.validate().is_err());
        assert!(Occurrence::new(" ".into(), "r".into(), occurrence.planned_at).is_err());
        assert!(Occurrence::new("a".into(), "r\0".into(), occurrence.planned_at).is_err());
    }

    #[test]
    fn unknown_or_invalid_reminder_fields_are_not_silently_defaulted() {
        let rule: NotificationRule =
            serde_json::from_str(r#"{"revision":"r1","enabledAt":"2026-10-19T17:00:00+08:00"}"#)
                .unwrap();
        assert!(rule.validate().is_ok());
        assert_eq!(rule.enabled_at, instant("2026-10-19T09:00:00Z"));
        for json in [
            r#"{"revision":"r1","enabledAt":"broken"}"#,
            r#"{"revision":"r1"}"#,
            r#"{"revision":"r1","enabledAt":"2026-10-19T09:00:00Z","future":true}"#,
        ] {
            assert!(serde_json::from_str::<NotificationRule>(json).is_err());
        }
        assert!(NotificationRule {
            revision: "".into(),
            enabled_at: rule.enabled_at,
        }
        .validate()
        .is_err());
        assert!(serde_json::from_str::<DeliveryStatus>(r#""delivered""#).is_err());
        assert!(serde_json::from_str::<ReminderState>(r#"{"pausedUntil":null}"#).is_err());
        let state: ReminderState =
            serde_json::from_str(r#"{"pausedUntil":null,"occurrences":[]}"#).unwrap();
        assert_eq!(state, ReminderState::default());
    }

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    fn reminder_entry(
        entry_type: &str,
        date_value: &str,
        time: Option<&str>,
        repeat: Option<&str>,
    ) -> crate::storage::Entry {
        crate::storage::Entry {
            id: "entry-r".into(),
            name: "测试条目".into(),
            entry_type: entry_type.into(),
            date: date_value.into(),
            time: time.map(str::to_string),
            repeat: repeat.map(str::to_string),
            notification: Some(NotificationRule {
                revision: "rev-1".into(),
                enabled_at: instant("2020-01-01T00:00:00Z"),
            }),
            display_unit: None,
            note: None,
            pinned: false,
            sort_index: None,
            archived: None,
            created_at: "old".into(),
            updated_at: "u1".into(),
        }
    }

    fn planned_at(schedule: &ReminderSchedule, next: bool) -> DateTime<Utc> {
        let value = if next {
            &schedule.next
        } else {
            &schedule.latest
        };
        value.as_ref().unwrap().planned_at
    }

    fn local_date_of(schedule: &ReminderSchedule, next: bool) -> NaiveDate {
        let value = if next {
            &schedule.next
        } else {
            &schedule.latest
        };
        value.as_ref().unwrap().local_date
    }

    // 2026 年使用 +01:00 标准时；03-29 01:00Z 跳到 +02:00，10-25 01:00Z 回拨到 +01:00。
    // 用真实 TimeZone 实现隔离验证 DST，不依赖也不修改进程全局时区。
    #[derive(Clone, Copy, Debug)]
    struct TestZone;

    impl TestZone {
        const STANDARD: i32 = 3_600;
        const DAYLIGHT: i32 = 7_200;

        fn dst_start() -> NaiveDateTime {
            date(2026, 3, 29).and_hms_opt(1, 0, 0).unwrap()
        }

        fn dst_end() -> NaiveDateTime {
            date(2026, 10, 25).and_hms_opt(1, 0, 0).unwrap()
        }

        fn offset_at(utc: &NaiveDateTime) -> i32 {
            if *utc >= Self::dst_start() && *utc < Self::dst_end() {
                Self::DAYLIGHT
            } else {
                Self::STANDARD
            }
        }

        fn fixed(seconds: i32) -> FixedOffset {
            FixedOffset::east_opt(seconds).unwrap()
        }
    }

    impl TimeZone for TestZone {
        type Offset = FixedOffset;

        fn from_offset(_offset: &FixedOffset) -> Self {
            TestZone
        }

        fn offset_from_local_date(&self, local: &NaiveDate) -> LocalResult<FixedOffset> {
            self.offset_from_local_datetime(&local.and_hms_opt(0, 0, 0).unwrap())
        }

        fn offset_from_local_datetime(&self, local: &NaiveDateTime) -> LocalResult<FixedOffset> {
            let standard_utc = *local - Duration::seconds(i64::from(Self::STANDARD));
            let daylight_utc = *local - Duration::seconds(i64::from(Self::DAYLIGHT));
            let mut matches = Vec::new();
            if Self::offset_at(&standard_utc) == Self::STANDARD {
                matches.push((standard_utc, Self::STANDARD));
            }
            if Self::offset_at(&daylight_utc) == Self::DAYLIGHT {
                matches.push((daylight_utc, Self::DAYLIGHT));
            }
            matches.sort_by_key(|(utc, _)| *utc);
            match matches.as_slice() {
                [] => LocalResult::None,
                [(_, offset)] => LocalResult::Single(Self::fixed(*offset)),
                [(_, first), (_, second), ..] => {
                    LocalResult::Ambiguous(Self::fixed(*first), Self::fixed(*second))
                }
            }
        }

        fn offset_from_utc_date(&self, utc: &NaiveDate) -> FixedOffset {
            Self::fixed(Self::offset_at(&utc.and_hms_opt(0, 0, 0).unwrap()))
        }

        fn offset_from_utc_datetime(&self, utc: &NaiveDateTime) -> FixedOffset {
            Self::fixed(Self::offset_at(utc))
        }
    }

    #[test]
    fn schedule_covers_three_entry_types_and_default_times() {
        let zone = TestZone;
        let now = instant("2026-07-01T06:30:00Z"); // 08:30 +02:00

        let reminder = reminder_entry("reminder", "2026-07-01", Some("09:00"), None);
        let schedule = calculate_schedule(&reminder, now, &zone).unwrap();
        assert_eq!(local_date_of(&schedule, true), date(2026, 7, 1));
        assert_eq!(planned_at(&schedule, true), instant("2026-07-01T07:00:00Z"));
        assert!(schedule.latest.is_none());

        let countdown = reminder_entry("countdown", "2026-07-02", None, None);
        let schedule = calculate_schedule(&countdown, now, &zone).unwrap();
        assert_eq!(local_date_of(&schedule, true), date(2026, 7, 2));
        assert_eq!(planned_at(&schedule, true), instant("2026-07-02T07:00:00Z"));

        let timed = reminder_entry("elapsed", "2026-07-01", Some("18:00"), None);
        let schedule = calculate_schedule(&timed, now, &zone).unwrap();
        assert_eq!(planned_at(&schedule, true), instant("2026-07-01T16:00:00Z"));

        let past = reminder_entry("elapsed", "2026-06-30", None, None);
        let schedule = calculate_schedule(&past, now, &zone).unwrap();
        assert!(schedule.next.is_none());
        assert_eq!(
            planned_at(&schedule, false),
            instant("2026-06-30T07:00:00Z")
        );
    }

    #[test]
    fn repeating_schedules_advance_over_weekends_and_support_timed_countdowns() {
        let zone = TestZone;

        let daily = reminder_entry("reminder", "2026-07-01", Some("09:00"), Some("daily"));
        let schedule = calculate_schedule(&daily, instant("2026-07-01T08:00:00Z"), &zone).unwrap();
        assert_eq!(
            planned_at(&schedule, false),
            instant("2026-07-01T07:00:00Z")
        );
        assert_eq!(planned_at(&schedule, true), instant("2026-07-02T07:00:00Z"));

        let workday = reminder_entry("reminder", "2026-07-01", Some("09:00"), Some("workday"));
        let friday = calculate_schedule(&workday, instant("2026-07-03T08:00:00Z"), &zone).unwrap();
        assert_eq!(local_date_of(&friday, false), date(2026, 7, 3));
        assert_eq!(planned_at(&friday, true), instant("2026-07-06T07:00:00Z"));

        let saturday =
            calculate_schedule(&workday, instant("2026-07-04T08:00:00Z"), &zone).unwrap();
        assert_eq!(local_date_of(&saturday, false), date(2026, 7, 3));
        assert_eq!(local_date_of(&saturday, true), date(2026, 7, 6));

        let weekend_anchor =
            reminder_entry("reminder", "2026-07-04", Some("09:00"), Some("workday"));
        let schedule =
            calculate_schedule(&weekend_anchor, instant("2026-07-04T00:00:00Z"), &zone).unwrap();
        assert!(schedule.latest.is_none());
        assert_eq!(local_date_of(&schedule, true), date(2026, 7, 6));

        let countdown = reminder_entry("countdown", "2026-07-01", Some("18:00"), Some("daily"));
        let schedule =
            calculate_schedule(&countdown, instant("2026-07-01T17:00:00Z"), &zone).unwrap();
        assert_eq!(
            planned_at(&schedule, false),
            instant("2026-07-01T16:00:00Z")
        );
        assert_eq!(planned_at(&schedule, true), instant("2026-07-02T16:00:00Z"));
    }

    #[test]
    fn schedule_filters_archived_disabled_and_enabled_at_bounds() {
        let zone = TestZone;
        let now = instant("2026-07-01T06:30:00Z");

        let mut archived = reminder_entry("reminder", "2026-07-01", Some("09:00"), None);
        archived.archived = Some(true);
        assert!(calculate_schedule(&archived, now, &zone).is_none());

        let mut disabled = reminder_entry("reminder", "2026-07-01", Some("09:00"), None);
        disabled.notification = None;
        assert!(calculate_schedule(&disabled, now, &zone).is_none());

        let mut early = reminder_entry("reminder", "2026-07-01", Some("09:00"), None);
        early.notification.as_mut().unwrap().enabled_at = instant("2026-07-01T08:00:00Z");
        assert!(calculate_schedule(&early, now, &zone).is_none());

        let mut repeating = reminder_entry("reminder", "2026-07-01", Some("09:00"), Some("daily"));
        repeating.notification.as_mut().unwrap().enabled_at = instant("2026-07-02T08:00:00Z");
        let schedule =
            calculate_schedule(&repeating, instant("2026-07-02T08:30:00Z"), &zone).unwrap();
        assert!(schedule.latest.is_none());
        assert_eq!(planned_at(&schedule, true), instant("2026-07-03T07:00:00Z"));
        let schedule =
            calculate_schedule(&repeating, instant("2026-07-04T08:00:00Z"), &zone).unwrap();
        assert_eq!(
            planned_at(&schedule, false),
            instant("2026-07-04T07:00:00Z")
        );
        assert_eq!(planned_at(&schedule, true), instant("2026-07-05T07:00:00Z"));

        let mut future = reminder_entry("reminder", "2026-07-01", Some("09:00"), Some("daily"));
        future.notification.as_mut().unwrap().enabled_at = instant("2026-08-01T00:00:00Z");
        let schedule = calculate_schedule(&future, now, &zone).unwrap();
        assert!(schedule.latest.is_none());
        assert_eq!(planned_at(&schedule, true), instant("2026-08-01T07:00:00Z"));
    }

    #[test]
    fn dst_gap_shifts_forward_and_overlap_uses_earlier_utc_once() {
        let zone = TestZone;

        let gap = reminder_entry("reminder", "2026-03-29", Some("02:30"), None);
        let schedule = calculate_schedule(&gap, instant("2026-03-29T00:00:00Z"), &zone).unwrap();
        let next = schedule.next.as_ref().unwrap();
        assert_eq!(next.local_date, date(2026, 3, 29));
        assert_eq!(next.planned_at, instant("2026-03-29T01:30:00Z"));
        assert_eq!(
            next.planned_at
                .with_timezone(&zone)
                .format("%H:%M")
                .to_string(),
            "03:30"
        );

        let overlap = reminder_entry("reminder", "2026-10-25", Some("02:30"), None);
        let schedule =
            calculate_schedule(&overlap, instant("2026-10-24T00:00:00Z"), &zone).unwrap();
        assert_eq!(planned_at(&schedule, true), instant("2026-10-25T00:30:00Z"));

        let daily = reminder_entry("reminder", "2026-10-24", Some("02:30"), Some("daily"));
        let before = calculate_schedule(&daily, instant("2026-10-25T00:00:00Z"), &zone).unwrap();
        assert_eq!(planned_at(&before, true), instant("2026-10-25T00:30:00Z"));
        let after = calculate_schedule(&daily, instant("2026-10-25T00:31:00Z"), &zone).unwrap();
        assert_eq!(planned_at(&after, false), instant("2026-10-25T00:30:00Z"));
        assert_eq!(planned_at(&after, true), instant("2026-10-26T01:30:00Z"));
    }

    #[test]
    fn same_instant_across_zones_uses_each_local_calendar() {
        let entry = reminder_entry("reminder", "2026-07-01", Some("09:00"), Some("daily"));
        let now = instant("2026-07-01T07:30:00Z");

        let plus_one = FixedOffset::east_opt(3_600).unwrap();
        let schedule = calculate_schedule(&entry, now, &plus_one).unwrap();
        assert_eq!(planned_at(&schedule, true), instant("2026-07-01T08:00:00Z"));

        let plus_two = TestZone;
        let schedule = calculate_schedule(&entry, now, &plus_two).unwrap();
        assert_eq!(local_date_of(&schedule, true), date(2026, 7, 2));
        assert_eq!(planned_at(&schedule, true), instant("2026-07-02T07:00:00Z"));
    }

    #[test]
    fn far_anchors_and_calendar_edges_stay_safe() {
        let zone = TestZone;

        let workday = reminder_entry("reminder", "2000-01-01", Some("09:00"), Some("workday"));
        let schedule =
            calculate_schedule(&workday, instant("2026-07-04T08:00:00Z"), &zone).unwrap();
        assert_eq!(
            planned_at(&schedule, false),
            instant("2026-07-03T07:00:00Z")
        );
        assert_eq!(planned_at(&schedule, true), instant("2026-07-06T07:00:00Z"));

        let leap = reminder_entry("countdown", "2024-02-29", Some("09:00"), Some("daily"));
        let schedule = calculate_schedule(&leap, instant("2024-02-28T22:00:00Z"), &zone).unwrap();
        assert_eq!(local_date_of(&schedule, true), date(2024, 2, 29));
        assert_eq!(planned_at(&schedule, true), instant("2024-02-29T08:00:00Z"));
        let schedule = calculate_schedule(&leap, instant("2024-03-01T00:00:00Z"), &zone).unwrap();
        assert_eq!(local_date_of(&schedule, false), date(2024, 2, 29));
        assert_eq!(
            planned_at(&schedule, false),
            instant("2024-02-29T08:00:00Z")
        );
        assert_eq!(local_date_of(&schedule, true), date(2024, 3, 1));
    }

    #[test]
    fn schedule_serializes_camel_case_dates() {
        let zone = TestZone;
        let entry = reminder_entry("reminder", "2026-07-01", Some("09:00"), None);
        let schedule = calculate_schedule(&entry, instant("2026-07-01T00:00:00Z"), &zone).unwrap();
        let value = serde_json::to_value(&schedule).unwrap();
        assert_eq!(value["next"]["localDate"], "2026-07-01");
        assert_eq!(value["next"]["plannedAt"], "2026-07-01T07:00:00Z");
        assert!(value["latest"].is_null());
    }

    #[test]
    fn occurrence_optional_fields_backfill_and_defaults_stay_omitted() {
        let occurrence = Occurrence::new(
            "entry:e".into(),
            "rev:1".into(),
            instant("2026-10-20T09:00:00Z"),
        )
        .unwrap();
        assert_eq!(occurrence.local_date, None);
        assert_eq!(occurrence.submission_id, None);
        assert!(!occurrence.delivery_suppressed);

        let legacy = serde_json::json!({
            "id": occurrence.id.clone(),
            "entryId": occurrence.entry_id.clone(),
            "revision": occurrence.revision.clone(),
            "plannedAt": occurrence.planned_at.to_rfc3339(),
            "effectiveAt": occurrence.effective_at.to_rfc3339(),
            "status": "pending",
            "delivery": "pending",
            "lastError": null,
        });
        let restored: Occurrence = serde_json::from_value(legacy).unwrap();
        assert_eq!(restored, occurrence);
        let serialized = serde_json::to_value(&restored).unwrap();
        assert!(serialized.get("localDate").is_none());
        assert!(serialized.get("submissionId").is_none());
        assert!(serialized.get("deliverySuppressed").is_none());

        let mut extended = restored.clone();
        extended.local_date = Some(date(2026, 10, 20));
        extended.submission_id = Some("timelet-summary:timelet:stable".into());
        extended.delivery_suppressed = true;
        let value = serde_json::to_value(&extended).unwrap();
        assert_eq!(value["localDate"], "2026-10-20");
        assert_eq!(value["submissionId"], "timelet-summary:timelet:stable");
        assert_eq!(value["deliverySuppressed"], true);
        let round_trip: Occurrence = serde_json::from_value(value).unwrap();
        assert_eq!(round_trip, extended);
        assert!(round_trip.validate().is_ok());
    }
}
