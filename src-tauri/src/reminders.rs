use std::{
    collections::{hash_map::DefaultHasher, HashMap, HashSet},
    hash::{Hash, Hasher},
};

use chrono::{
    DateTime, Datelike, Duration, LocalResult, Months, NaiveDate, NaiveDateTime, NaiveTime, Offset,
    SecondsFormat, TimeZone, Utc, Weekday,
};
use serde::{Deserialize, Serialize};

pub(crate) const SUMMARY_PREFIX: &str = "timelet-summary:";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NotificationRule {
    pub revision: String,
    pub enabled_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub countdown_stages: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub anniversary: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub hundred_days: bool,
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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReminderProjection {
    reminder_state: ReminderState,
    completed_entries: HashMap<String, String>,
    completed_count: usize,
    history_version: String,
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

    pub(crate) fn into_projection(mut self) -> ReminderProjection {
        let mut history_version = DefaultHasher::new();
        let mut completed_entries = HashMap::new();
        let mut completed_count = 0;
        let mut pending_indices = HashMap::new();
        let mut visible: Vec<Occurrence> = Vec::new();
        for occurrence in self.occurrences {
            if occurrence.status == OccurrenceStatus::Completed {
                completed_count += 1;
                occurrence.id.hash(&mut history_version);
                completed_entries.insert(occurrence.entry_id, occurrence.revision);
                continue;
            }
            match pending_indices.entry(occurrence.entry_id.clone()) {
                std::collections::hash_map::Entry::Vacant(index) => {
                    index.insert(visible.len());
                    visible.push(occurrence);
                }
                std::collections::hash_map::Entry::Occupied(index) => {
                    let current = &mut visible[*index.get()];
                    if pending_order(&occurrence) < pending_order(current) {
                        *current = occurrence;
                    }
                }
            }
        }
        self.occurrences = visible;
        ReminderProjection {
            reminder_state: self,
            completed_entries,
            completed_count,
            history_version: format!("{:016x}", history_version.finish()),
        }
    }
}

fn pending_order(occurrence: &Occurrence) -> (bool, i64) {
    let needs_attention = matches!(
        occurrence.delivery,
        DeliveryStatus::Failed | DeliveryStatus::NeedsConfirmation
    );
    (!needs_attention, occurrence.effective_at.timestamp_millis())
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
pub(crate) enum RepeatKind {
    Daily,
    Workday,
    Weekly,
    Monthly,
    Yearly,
    HundredDays,
}

impl RepeatKind {
    pub(crate) fn parse(rule: &str) -> Option<Self> {
        match rule {
            "daily" => Some(Self::Daily),
            "workday" => Some(Self::Workday),
            "weekly" => Some(Self::Weekly),
            "monthly" => Some(Self::Monthly),
            "yearly" => Some(Self::Yearly),
            _ => None,
        }
    }

    fn allows(self, anchor: NaiveDate, date: NaiveDate) -> bool {
        match self {
            Self::Daily => true,
            Self::Workday => !matches!(date.weekday(), Weekday::Sat | Weekday::Sun),
            Self::Weekly => date.weekday() == anchor.weekday(),
            Self::Monthly | Self::Yearly => {
                let months = (date.year() - anchor.year()) * 12 + date.month() as i32
                    - anchor.month() as i32;
                (self == Self::Monthly || months % 12 == 0)
                    && anchor.checked_add_months(Months::new(months as u32)) == Some(date)
            }
            Self::HundredDays => (date - anchor).num_days() % 100 == 0,
        }
    }
}

const DEFAULT_REMINDER_TIME: (u32, u32) = (9, 0);
// 即使是按年循环，正常相邻两次发生也最多相隔 366 个日历日。
const MAX_SEARCH_DAYS: u32 = 400;

struct ScheduleSeries {
    anchor: NaiveDate,
    time: NaiveTime,
    repeat: Option<RepeatKind>,
    lead_days: i64,
    skip_anchor: bool,
}

impl ScheduleSeries {
    fn find<Tz: TimeZone>(
        &self,
        threshold: DateTime<Utc>,
        enabled_at: DateTime<Utc>,
        tz: &Tz,
        forward: bool,
    ) -> Option<ScheduledTime> {
        let earliest = if self.skip_anchor {
            self.anchor.succ_opt()?
        } else {
            self.anchor
        };
        let lead = Duration::days(self.lead_days);
        let mut date = if self.repeat.is_none() {
            earliest
        } else {
            let local_date = threshold.with_timezone(tz).date_naive();
            // 前一天的缺失本地时刻可能因时区跳变顺延到今天。
            let start = if forward {
                local_date.pred_opt().unwrap_or(local_date)
            } else {
                local_date
            };
            let start = start.checked_add_signed(lead)?;
            if forward {
                start.max(earliest)
            } else {
                start
            }
        };
        for _ in 0..MAX_SEARCH_DAYS {
            if date < earliest {
                break;
            }
            if self
                .repeat
                .is_none_or(|repeat| repeat.allows(self.anchor, date))
            {
                let notification_date = date.checked_sub_signed(lead)?;
                if let Some(planned_at) = resolve_local(tz, notification_date, self.time) {
                    if planned_at >= enabled_at
                        && (if forward {
                            planned_at >= threshold
                        } else {
                            planned_at <= threshold
                        })
                    {
                        return Some(ScheduledTime {
                            local_date: planned_at.with_timezone(tz).date_naive(),
                            planned_at,
                        });
                    }
                    if !forward && planned_at < enabled_at {
                        break;
                    }
                }
            }
            if self.repeat.is_none() {
                break;
            }
            date = if forward {
                date.succ_opt()?
            } else {
                date.pred_opt()?
            };
        }
        None
    }
}

// 纯日期按本地日历查找，保留原始锚点，避免月末和闰日截断累积。
pub(crate) fn entry_target_date(
    entry: &crate::storage::Entry,
    today: NaiveDate,
) -> Option<NaiveDate> {
    let anchor = NaiveDate::parse_from_str(&entry.date, "%Y-%m-%d").ok()?;
    let Some(repeat) = entry.repeat.as_deref() else {
        return Some(anchor);
    };
    let repeat = RepeatKind::parse(repeat)?;
    today
        .max(anchor)
        .iter_days()
        .take(MAX_SEARCH_DAYS as usize)
        .find(|&day| repeat.allows(anchor, day))
}

// 条目本身的目标时刻独立于通知提前量、权限及投递状态。
pub(crate) fn entry_deadline<Tz: TimeZone>(
    entry: &crate::storage::Entry,
    now: DateTime<Utc>,
    tz: &Tz,
) -> Option<DateTime<Utc>> {
    let anchor = NaiveDate::parse_from_str(&entry.date, "%Y-%m-%d").ok()?;
    let time = parse_entry_time(entry.time.as_deref()?)?;
    if let Some(repeat) = entry.repeat.as_deref() {
        let series = ScheduleSeries {
            anchor,
            time,
            repeat: Some(RepeatKind::parse(repeat)?),
            lead_days: 0,
            skip_anchor: false,
        };
        series
            .find(now, DateTime::<Utc>::MIN_UTC, tz, true)
            .map(|next| next.planned_at)
    } else {
        resolve_local(tz, anchor, time)
    }
}

/// 预览与调度使用同一个计划。相同 UTC 时刻的不同来源合并为一个发生。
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
        Some(value) => Some(RepeatKind::parse(value)?),
        None => None,
    };
    let time = match (entry.entry_type.as_str(), entry.time.as_deref()) {
        ("countdown" | "reminder", Some(value)) => parse_entry_time(value)?,
        ("elapsed", Some(value)) if repeat.is_none() => parse_entry_time(value)?,
        ("countdown", None)
            if matches!(
                repeat,
                None | Some(RepeatKind::Weekly | RepeatKind::Monthly | RepeatKind::Yearly)
            ) =>
        {
            default_reminder_time()?
        }
        ("elapsed", None) if repeat.is_none() => default_reminder_time()?,
        _ => return None,
    };

    let mut next: Option<ScheduledTime> = None;
    let mut latest: Option<ScheduledTime> = None;
    let mut include = |repeat, lead_days, skip_anchor| {
        let series = ScheduleSeries {
            anchor,
            time,
            repeat,
            lead_days,
            skip_anchor,
        };
        if let Some(candidate) = series.find(now.max(rule.enabled_at), rule.enabled_at, tz, true) {
            if next
                .as_ref()
                .is_none_or(|old| candidate.planned_at < old.planned_at)
            {
                next = Some(candidate);
            }
        }
        if now >= rule.enabled_at {
            if let Some(candidate) = series.find(now, rule.enabled_at, tz, false) {
                if latest
                    .as_ref()
                    .is_none_or(|old| candidate.planned_at > old.planned_at)
                {
                    latest = Some(candidate);
                }
            }
        }
    };

    include(repeat, 0, false);
    if entry.entry_type == "countdown" && rule.countdown_stages {
        for lead_days in [7, 1] {
            include(repeat, lead_days, false);
        }
    }
    if entry.entry_type == "elapsed" {
        if rule.anniversary {
            include(Some(RepeatKind::Yearly), 0, true);
        }
        if rule.hundred_days {
            include(Some(RepeatKind::HundredDays), 0, true);
        }
    }

    (next.is_some() || latest.is_some()).then_some(ReminderSchedule { next, latest })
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
    fn snapshot_projects_only_actionable_pending_records_and_completed_revisions() {
        let due = instant("2026-10-19T09:00:00Z");
        let occurrence = |offset| {
            Occurrence::new(
                "entry".into(),
                "revision".into(),
                due + Duration::hours(offset),
            )
            .unwrap()
        };
        let mut failed = occurrence(1);
        failed.delivery = DeliveryStatus::Failed;
        let mut completed = occurrence(2);
        completed.status = OccurrenceStatus::Completed;
        let mut older = occurrence(-1);
        older.status = OccurrenceStatus::Completed;
        let snapshot = ReminderState {
            paused_until: None,
            occurrences: vec![occurrence(0), failed.clone(), completed, older],
        };
        let mut updated = snapshot.clone();
        updated.occurrences.pop();
        let projection = snapshot.into_projection();
        assert_eq!(projection.reminder_state.occurrences, vec![failed]);
        assert_eq!(projection.completed_entries["entry"], "revision");
        assert_eq!(projection.completed_count, 2);
        assert_ne!(
            projection.history_version,
            updated.into_projection().history_version
        );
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
            ..NotificationRule::default()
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
                ..NotificationRule::default()
            }),
            display_unit: None,
            note: None,
            group_id: None,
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

    #[test]
    fn calendar_repeats_keep_the_original_anchor() {
        for (repeat, anchor, now, next, latest) in [
            (
                "weekly",
                "2026-10-19",
                "2026-10-20",
                "2026-10-26",
                "2026-10-19",
            ),
            (
                "monthly",
                "2024-01-31",
                "2024-02-01",
                "2024-02-29",
                "2024-01-31",
            ),
            (
                "monthly",
                "2024-01-31",
                "2024-03-01",
                "2024-03-31",
                "2024-02-29",
            ),
            (
                "yearly",
                "2024-02-29",
                "2026-03-01",
                "2027-02-28",
                "2026-02-28",
            ),
            (
                "yearly",
                "2024-02-29",
                "2027-03-01",
                "2028-02-29",
                "2027-02-28",
            ),
        ] {
            let entry = reminder_entry("reminder", anchor, Some("09:00"), Some(repeat));
            let schedule =
                calculate_schedule(&entry, instant(&format!("{now}T08:00:00Z")), &Utc).unwrap();
            assert_eq!(
                planned_at(&schedule, true),
                instant(&format!("{next}T09:00:00Z"))
            );
            assert_eq!(
                planned_at(&schedule, false),
                instant(&format!("{latest}T09:00:00Z"))
            );
        }
    }

    #[test]
    fn weekly_repeats_resolve_the_gap_and_overlap_at_the_anchored_wall_time() {
        let spring = reminder_entry("reminder", "2026-03-22", Some("02:30"), Some("weekly"));
        let now = instant("2026-03-29T00:00:00Z");
        let schedule = calculate_schedule(&spring, now, &TestZone).unwrap();
        assert_eq!(planned_at(&schedule, true), instant("2026-03-29T01:30:00Z"));

        let autumn = reminder_entry("reminder", "2026-10-18", Some("02:30"), Some("weekly"));
        let now = instant("2026-10-25T00:30:00Z");
        let schedule = calculate_schedule(&autumn, now, &TestZone).unwrap();
        assert_eq!(planned_at(&schedule, true), now);
        assert_eq!(planned_at(&schedule, false), now);
        let schedule = calculate_schedule(&autumn, now + Duration::minutes(1), &TestZone).unwrap();
        assert_eq!(local_date_of(&schedule, true), date(2026, 11, 1));
    }

    #[test]
    fn countdown_stages_and_elapsed_milestones_use_calendar_dates() {
        let mut countdown = reminder_entry("countdown", "2024-03-10", None, None);
        let rule = countdown.notification.as_mut().unwrap();
        rule.countdown_stages = true;
        rule.enabled_at = instant("2024-03-03T10:00:00Z");
        let schedule =
            calculate_schedule(&countdown, instant("2024-03-04T10:00:00Z"), &Utc).unwrap();
        assert!(schedule.latest.is_none());
        assert_eq!(planned_at(&schedule, true), instant("2024-03-09T09:00:00Z"));
        let schedule =
            calculate_schedule(&countdown, instant("2024-03-09T10:00:00Z"), &Utc).unwrap();
        assert_eq!(planned_at(&schedule, true), instant("2024-03-10T09:00:00Z"));

        let mut elapsed = reminder_entry("elapsed", "2024-02-29", Some("19:00"), None);
        let rule = elapsed.notification.as_mut().unwrap();
        rule.anniversary = true;
        rule.hundred_days = true;
        let schedule = calculate_schedule(&elapsed, instant("2024-03-01T00:00:00Z"), &Utc).unwrap();
        assert_eq!(
            planned_at(&schedule, false),
            instant("2024-02-29T19:00:00Z")
        );
        assert_eq!(planned_at(&schedule, true), instant("2024-06-08T19:00:00Z"));
        let schedule = calculate_schedule(&elapsed, instant("2025-02-28T00:00:00Z"), &Utc).unwrap();
        assert_eq!(planned_at(&schedule, true), instant("2025-02-28T19:00:00Z"));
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

        let date_only_yearly = reminder_entry("countdown", "2026-07-01", None, Some("yearly"));
        let schedule =
            calculate_schedule(&date_only_yearly, instant("2026-07-01T08:00:00Z"), &zone).unwrap();
        assert_eq!(local_date_of(&schedule, false), date(2026, 7, 1));
        assert_eq!(local_date_of(&schedule, true), date(2027, 7, 1));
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
