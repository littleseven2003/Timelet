use crate::persistence::{DataFile, Document};
#[cfg(test)]
use crate::reminders::Occurrence;
use crate::reminders::{NotificationRule, OccurrenceStatus, ReminderState, RepeatKind};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

// 数据文件结构版本，字段演进时递增并编写迁移逻辑
const SCHEMA_VERSION: u32 = 3;
const LEGACY_VERSION: u32 = 2;
const V2_BACKUP: &str = "entries.v2.backup.json";
const ENTRIES_FILE: &str = "entries.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub name: String,
    // countdown：距目标日；elapsed：自起始日已过；reminder：到点提醒
    pub entry_type: String,
    // ISO 日期（YYYY-MM-DD）
    pub date: String,
    // 可选时刻（HH:mm），缺失表示纯日期条目；提醒类型必需
    pub time: Option<String>,
    // 循环规则仅适用于带时刻的倒数日与提醒。
    #[serde(default, deserialize_with = "deserialize_repeat")]
    pub repeat: Option<String>,
    // 可选通知规则；缺失或 null 表示未启用
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notification: Option<NotificationRule>,
    // 展示单位（day/week/month/year），缺失按天
    pub display_unit: Option<String>,
    // 选填备注，面板悬停时展示
    pub note: Option<String>,
    pub pinned: bool,
    // 手动排序值（拖拽后生成），缺失表示按自动规则排序
    pub sort_index: Option<i64>,
    // 归档后离开活动视图，可恢复；缺失表示活动条目
    pub archived: Option<bool>,
    pub created_at: String,
    pub updated_at: String,
}

fn deserialize_repeat<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    let repeat = Option::<String>::deserialize(deserializer)?;
    Ok(match repeat.as_deref() {
        Some("none") => None,
        Some("weekdays") => Some("workday".into()),
        _ => repeat,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Store {
    schema_version: u32,
    #[serde(
        rename = "nearIsleEntryId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    near_isle_entry_id: Option<String>,
    entries: Vec<Entry>,
    // 提醒运行状态是版本 3 的必需字段；新文件总会写入，旧文件只经迁移生成
    #[serde(rename = "reminderState")]
    reminder_state: ReminderState,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            near_isle_entry_id: None,
            entries: Vec::new(),
            reminder_state: ReminderState::default(),
        }
    }
}

// 版本 2 的严格形状。deny_unknown_fields 让 notification、reminderState 等新字段
// 即使写成 null 也被拒绝；字段与默认值与版本 2 原模型保持一致，不扩大历史格式。
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct V2Entry {
    id: String,
    name: String,
    entry_type: String,
    date: String,
    time: Option<String>,
    repeat: Option<String>,
    display_unit: Option<String>,
    note: Option<String>,
    pinned: bool,
    sort_index: Option<i64>,
    archived: Option<bool>,
    created_at: String,
    updated_at: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct V2Store {
    schema_version: u32,
    #[serde(rename = "nearIsleEntryId", default)]
    near_isle_entry_id: Option<String>,
    entries: Vec<V2Entry>,
}

impl V2Entry {
    fn into_entry(self) -> Entry {
        Entry {
            id: self.id,
            name: self.name,
            entry_type: self.entry_type,
            date: self.date,
            time: self.time,
            repeat: self.repeat,
            notification: None,
            display_unit: self.display_unit,
            note: self.note,
            pinned: self.pinned,
            sort_index: self.sort_index,
            archived: self.archived,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

impl V2Store {
    fn validate(&self) -> Result<(), String> {
        if self.schema_version != LEGACY_VERSION {
            return Err(format!(
                "不支持的数据版本 {}，请使用兼容版本打开",
                self.schema_version
            ));
        }
        let mut ids = std::collections::HashSet::new();
        for entry in &self.entries {
            if entry.id.is_empty() || !ids.insert(&entry.id) {
                return Err("条目标识为空或重复".into());
            }
            if !valid_date(&entry.date)
                || !matches!(entry.entry_type.as_str(), "countdown" | "elapsed")
                || entry.time.as_deref().is_some_and(|time| !valid_time(time))
                || entry
                    .repeat
                    .as_deref()
                    .is_some_and(|repeat| !matches!(repeat, "daily" | "workday"))
                || (entry.repeat.is_some()
                    && (entry.entry_type != "countdown" || entry.time.is_none()))
            {
                return Err(format!(
                    "条目「{}」的日期、时刻、类型或发生频率无法识别",
                    entry.name
                ));
            }
        }
        if self.near_isle_entry_id.as_ref().is_some_and(|id| {
            !self
                .entries
                .iter()
                .any(|entry| entry.id == *id && entry.archived != Some(true))
        }) {
            return Err("近屿条目不存在或已归档".into());
        }
        Ok(())
    }
}

impl From<V2Store> for Store {
    fn from(legacy: V2Store) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            near_isle_entry_id: legacy.near_isle_entry_id,
            entries: legacy
                .entries
                .into_iter()
                .map(V2Entry::into_entry)
                .collect(),
            reminder_state: ReminderState::default(),
        }
    }
}

impl Document for Store {
    fn validate(&self) -> Result<(), String> {
        if self.schema_version != SCHEMA_VERSION {
            return Err(format!(
                "不支持的数据版本 {}，请使用兼容版本打开",
                self.schema_version
            ));
        }
        let mut ids = std::collections::HashSet::new();
        for entry in &self.entries {
            if entry.id.is_empty() || !ids.insert(&entry.id) {
                return Err("条目标识为空或重复".into());
            }
            let timing_valid = match entry.entry_type.as_str() {
                "countdown" => entry.repeat.as_ref().is_none_or(|_| entry.time.is_some()),
                "elapsed" => entry.repeat.is_none(),
                // 提醒必须有日期与时刻；repeat 缺失表示单次
                "reminder" => entry
                    .time
                    .as_deref()
                    .is_some_and(|time| time.bytes().filter(u8::is_ascii_digit).count() == 4),
                _ => false,
            };
            if !valid_date(&entry.date)
                || entry.time.as_deref().is_some_and(|time| !valid_time(time))
                || entry
                    .repeat
                    .as_deref()
                    .is_some_and(|repeat| RepeatKind::parse(repeat).is_none())
                || !timing_valid
            {
                return Err(format!(
                    "条目「{}」的日期、时刻、类型或发生频率无法识别",
                    entry.name
                ));
            }
            if let Some(rule) = &entry.notification {
                rule.validate()?;
                if (rule.countdown_stages && entry.entry_type != "countdown")
                    || ((rule.anniversary || rule.hundred_days) && entry.entry_type != "elapsed")
                {
                    return Err(format!("条目「{}」的提醒规则与类型不匹配", entry.name));
                }
            }
        }
        if self.near_isle_entry_id.as_ref().is_some_and(|id| {
            !self
                .entries
                .iter()
                .any(|entry| entry.id == *id && entry.archived != Some(true))
        }) {
            return Err("近屿条目不存在或已归档".into());
        }
        self.reminder_state.validate()?;
        for occurrence in &self.reminder_state.occurrences {
            let entry = self
                .entries
                .iter()
                .find(|entry| entry.id == occurrence.entry_id)
                .ok_or_else(|| {
                    format!("提醒发生记录「{}」引用的条目不存在", occurrence.entry_id)
                })?;
            if entry.archived == Some(true) {
                return Err(format!("提醒发生记录「{}」引用的条目已归档", occurrence.id));
            }
            let rule = entry
                .notification
                .as_ref()
                .ok_or_else(|| format!("提醒发生记录「{}」引用的条目未启用通知", occurrence.id))?;
            if rule.revision != occurrence.revision {
                return Err("提醒发生记录与当前通知规则修订不一致".into());
            }
            if occurrence.planned_at < rule.enabled_at {
                return Err("提醒发生时间早于通知启用时间".into());
            }
        }
        Ok(())
    }

    fn migrate(bytes: &[u8]) -> Result<Option<(Self, &'static str)>, String> {
        #[derive(Deserialize)]
        struct VersionProbe {
            schema_version: u32,
        }
        let probe: VersionProbe = serde_json::from_slice(bytes)
            .map_err(|error| format!("内容无法识别，已停止写入：{error}"))?;
        match probe.schema_version {
            SCHEMA_VERSION => Ok(None),
            LEGACY_VERSION => {
                let legacy: V2Store = serde_json::from_slice(bytes)
                    .map_err(|error| format!("版本 2 内容无法识别，已停止写入：{error}"))?;
                legacy.validate()?;
                Ok(Some((legacy.into(), V2_BACKUP)))
            }
            version => Err(format!("不支持的数据版本 {}，请使用兼容版本打开", version)),
        }
    }
}

fn valid_date(date: &str) -> bool {
    if date.len() != 10
        || !date.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
    {
        return false;
    }
    let parts: Vec<_> = date.split('-').map(str::parse::<u32>).collect();
    let [Ok(year), Ok(month), Ok(day)] = parts.as_slice() else {
        return false;
    };
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let limit = match month {
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return false,
    };
    *year > 0 && *day >= 1 && *day <= limit
}

fn valid_time(time: &str) -> bool {
    if time.len() != 5 || time.as_bytes()[2] != b':' {
        return false;
    }
    let parts: Vec<_> = time.split(':').map(str::parse::<u32>).collect();
    matches!(parts.as_slice(), [Ok(hour), Ok(minute)] if *hour < 24 && *minute < 60)
}

impl Store {
    fn upsert(
        &mut self,
        mut entry: Entry,
        expected: Option<&str>,
        near_isle: Option<bool>,
    ) -> Result<(), String> {
        if near_isle == Some(true) && entry.archived == Some(true) {
            return Err("归档条目不能设为近屿".into());
        }
        let id = entry.id.clone();
        match self.entries.iter().position(|e| e.id == entry.id) {
            Some(index) => {
                let existing = &self.entries[index];
                if expected != Some(existing.updated_at.as_str()) {
                    return Err("条目已在另一窗口变化，请保留草稿并重新打开最新条目".into());
                }
                let plan_changed = existing.date != entry.date
                    || existing.time != entry.time
                    || existing.repeat != entry.repeat
                    || existing.entry_type != entry.entry_type;
                // 计划变化但通知仍启用时，旧的规则修订不能再复用：
                // 已发生的记录会与新时间/频率错配，必须先得到新的修订标识。
                if let (Some(old), Some(new)) = (&existing.notification, &entry.notification) {
                    if old.revision == new.revision && (plan_changed || old != new) {
                        return Err("提醒计划已变化，请生成新的通知规则修订后再保存".into());
                    }
                }
                if existing.archived == Some(true) && entry.archived != Some(true) {
                    if let Some(rule) = &mut entry.notification {
                        // 归档时已清除旧发生记录，恢复后从新的启用时间开始计算。
                        let restored_at = Utc::now();
                        rule.enabled_at = rule.enabled_at.max(restored_at);
                        rule.revision = format!("restored@{}", restored_at.to_rfc3339());
                    }
                }
                // 前端时钟可能在同一毫秒内生成相同值，已接受的编辑仍须推进冲突令牌。
                if entry != *existing && entry.updated_at == existing.updated_at {
                    entry.updated_at = Utc::now().to_rfc3339();
                }
                self.entries[index] = entry;
            }
            None if expected.is_some() => return Err("条目已被删除，未重新创建旧记录".into()),
            None => self.entries.push(entry),
        }
        self.cleanup_occurrences();
        if self.near_isle_entry_id.as_deref() == Some(id.as_str())
            && self
                .entries
                .iter()
                .find(|entry| entry.id == id)
                .is_some_and(|entry| entry.archived == Some(true))
        {
            self.near_isle_entry_id = None;
        }
        match near_isle {
            Some(true) => self.near_isle_entry_id = Some(id),
            Some(false) if self.near_isle_entry_id.as_deref() == Some(id.as_str()) => {
                self.near_isle_entry_id = None;
            }
            _ => {}
        }
        Ok(())
    }

    fn set_near_isle(&mut self, id: Option<String>) -> Result<(), String> {
        if id.as_ref().is_some_and(|target| {
            !self
                .entries
                .iter()
                .any(|entry| entry.id == *target && entry.archived != Some(true))
        }) {
            return Err("只能将未归档的现有条目设为近屿".into());
        }
        self.near_isle_entry_id = id;
        Ok(())
    }

    fn delete_entry(&mut self, id: &str) {
        self.entries.retain(|entry| entry.id != id);
        self.reminder_state
            .occurrences
            .retain(|occurrence| occurrence.entry_id != id);
        if self.near_isle_entry_id.as_deref() == Some(id) {
            self.near_isle_entry_id = None;
        }
    }

    // 只有仍然有效、属于未归档条目且与当前规则修订及启用时间一致的发生记录可以保留。
    fn cleanup_occurrences(&mut self) {
        let entries = &self.entries;
        self.reminder_state.occurrences.retain(|occurrence| {
            match entries.iter().find(|entry| entry.id == occurrence.entry_id) {
                Some(entry) if entry.archived != Some(true) => {
                    entry.notification.as_ref().is_some_and(|rule| {
                        rule.revision == occurrence.revision
                            && occurrence.planned_at >= rule.enabled_at
                    })
                }
                _ => false,
            }
        });
    }

    fn matching_occurrence(
        &self,
        entry_id: &str,
        occurrence_id: &str,
        expected_updated_at: &str,
    ) -> Result<usize, String> {
        let entry = self
            .entries
            .iter()
            .find(|entry| entry.id == entry_id)
            .ok_or_else(|| "条目已被删除，提醒动作已取消".to_string())?;
        if entry.updated_at != expected_updated_at {
            return Err("条目已在另一窗口变化，请刷新后重试提醒操作".into());
        }
        let index = self
            .reminder_state
            .occurrences
            .iter()
            .position(|occurrence| occurrence.id == occurrence_id)
            .ok_or_else(|| "提醒发生记录不存在或已被清理".to_string())?;
        if self.reminder_state.occurrences[index].entry_id != entry_id {
            return Err("提醒发生记录与条目不一致".into());
        }
        Ok(index)
    }

    fn complete(
        &mut self,
        entry_id: &str,
        occurrence_id: &str,
        expected_updated_at: &str,
    ) -> Result<bool, String> {
        let index = self.matching_occurrence(entry_id, occurrence_id, expected_updated_at)?;
        let occurrence = &mut self.reminder_state.occurrences[index];
        if occurrence.status == OccurrenceStatus::Completed {
            return Ok(false);
        }
        occurrence.status = OccurrenceStatus::Completed;
        // 保留投递状态：完成是用户处理结果，不能制造“未提交”而触发重发。
        // 尚未提交的记录只标记禁用投递，不虚构 Submitted 结果；撤销后也不会自动补发。
        occurrence.delivery_suppressed = true;
        Ok(true)
    }

    fn revoke(
        &mut self,
        entry_id: &str,
        occurrence_id: &str,
        expected_updated_at: &str,
    ) -> Result<bool, String> {
        let index = self.matching_occurrence(entry_id, occurrence_id, expected_updated_at)?;
        let occurrence = &mut self.reminder_state.occurrences[index];
        if occurrence.status == OccurrenceStatus::Pending {
            return Ok(false);
        }
        occurrence.status = OccurrenceStatus::Pending;
        // 撤销只恢复待处理状态，保留投递状态，避免撤销动作让旧通知再次发送。
        Ok(true)
    }

    fn snooze(
        &mut self,
        entry_id: &str,
        occurrence_id: &str,
        until: DateTime<Utc>,
        expected_updated_at: &str,
    ) -> Result<bool, String> {
        let index = self.matching_occurrence(entry_id, occurrence_id, expected_updated_at)?;
        let occurrence = &mut self.reminder_state.occurrences[index];
        if occurrence.status == OccurrenceStatus::Completed {
            return Err("已完成的提醒不能稍后重开".into());
        }
        if until < occurrence.planned_at {
            return Err("稍后时间不能早于原计划时间".into());
        }
        if occurrence.effective_at == until {
            return Ok(false);
        }
        occurrence.effective_at = until;
        occurrence.delivery = crate::reminders::DeliveryStatus::Pending;
        occurrence.last_error = None;
        // 稍后是一次新的投递意图：解除完成留下的抑制，旧提交标识不再代表本次投递。
        occurrence.delivery_suppressed = false;
        occurrence.submission_id = None;
        Ok(true)
    }

    // 明确失败的待处理记录可重新投递；待确认记录只触发系统核对。
    fn retry(
        &mut self,
        entry_id: &str,
        occurrence_id: &str,
        expected_updated_at: &str,
    ) -> Result<bool, String> {
        let index = self.matching_occurrence(entry_id, occurrence_id, expected_updated_at)?;
        let occurrence = &mut self.reminder_state.occurrences[index];
        if occurrence.status != OccurrenceStatus::Pending {
            return Err("已完成的提醒不能重试".into());
        }
        if occurrence.delivery == crate::reminders::DeliveryStatus::NeedsConfirmation {
            // 保持原请求标识，交由调度器重新检查系统记录。
            return Ok(false);
        }
        if occurrence.delivery != crate::reminders::DeliveryStatus::Failed {
            return Err("只有明确失败的提醒可以重试".into());
        }
        occurrence.delivery = crate::reminders::DeliveryStatus::Pending;
        occurrence.last_error = None;
        // 主动重试是一次新的投递意图，必须解除完成留下的抑制。
        occurrence.delivery_suppressed = false;
        occurrence.submission_id = None;
        Ok(true)
    }

    #[cfg(test)]
    fn native_action(
        &mut self,
        entry_id: &str,
        occurrence_id: &str,
        revision: &str,
        action: NativeAction,
    ) -> Result<bool, String> {
        self.native_request(entry_id, occurrence_id, revision, occurrence_id, action)
    }

    // 同锁校验当前规则与原生请求。稍后后的新请求沿用发生 ID，但旧请求不能操作它。
    #[cfg(any(target_os = "macos", test))]
    fn native_request(
        &mut self,
        entry_id: &str,
        occurrence_id: &str,
        revision: &str,
        request_id: &str,
        action: NativeAction,
    ) -> Result<bool, String> {
        let (index, entry_updated_at) =
            self.validated_occurrence(entry_id, occurrence_id, revision)?;
        let occurrence = &self.reminder_state.occurrences[index];
        if occurrence.delivery_suppressed {
            return Err("提醒已完成或已取消投递，旧通知动作已失效".into());
        }
        let current_request = occurrence.submission_id.as_deref().unwrap_or(occurrence_id);
        if current_request != request_id
            || current_request.starts_with(crate::reminders::SUMMARY_PREFIX)
        {
            return Ok(false);
        }
        let actionable = occurrence.status == OccurrenceStatus::Pending
            && matches!(
                &occurrence.delivery,
                crate::reminders::DeliveryStatus::Submitted
                    | crate::reminders::DeliveryStatus::Submitting
            );
        match action {
            // 打开只恢复界面，不改写提醒记录，因此不产生落盘。
            NativeAction::Open => Ok(actionable),
            // 已完成、尚未提交或投递失败的记录收到原生动作时只视为无效，
            // 返回 false 而不是报错，避免系统重复回调被误判为数据损坏。
            NativeAction::Complete if !actionable => Ok(false),
            NativeAction::Complete => self.complete(entry_id, occurrence_id, &entry_updated_at),
            NativeAction::Snooze(_) if !actionable => Ok(false),
            NativeAction::Snooze(until) => {
                self.snooze(entry_id, occurrence_id, until, &entry_updated_at)
            }
        }
    }

    #[cfg(any(target_os = "macos", test))]
    fn validated_occurrence(
        &self,
        entry_id: &str,
        occurrence_id: &str,
        revision: &str,
    ) -> Result<(usize, String), String> {
        let entry = self
            .entries
            .iter()
            .find(|entry| entry.id == entry_id)
            .ok_or_else(|| "条目已被删除，提醒动作已取消".to_string())?;
        if entry.archived == Some(true) {
            return Err("条目已归档，提醒动作已取消".into());
        }
        let rule = entry
            .notification
            .as_ref()
            .ok_or_else(|| "条目已停用提醒，提醒动作已取消".to_string())?;
        if rule.revision != revision {
            return Err("通知规则已更新，旧提醒动作已失效".into());
        }
        let index = self
            .reminder_state
            .occurrences
            .iter()
            .position(|occurrence| occurrence.id == occurrence_id)
            .ok_or_else(|| "提醒发生记录不存在或已被清理".to_string())?;
        let occurrence = &self.reminder_state.occurrences[index];
        if occurrence.entry_id != entry_id {
            return Err("提醒发生记录与条目不一致".into());
        }
        if occurrence.revision != revision {
            return Err("通知规则已更新，旧提醒动作已失效".into());
        }
        if occurrence.planned_at < rule.enabled_at {
            return Err("提醒发生时间早于通知启用时间，旧动作已失效".into());
        }
        Ok((index, entry.updated_at.clone()))
    }

    #[cfg(test)]
    fn record_occurrence(&mut self, occurrence: Occurrence) -> Result<bool, String> {
        occurrence.validate()?;
        if self
            .reminder_state
            .occurrences
            .iter()
            .any(|existing| existing.id == occurrence.id)
        {
            return Ok(false);
        }
        let entry = self
            .entries
            .iter()
            .find(|entry| entry.id == occurrence.entry_id)
            .ok_or_else(|| "提醒发生记录引用的条目不存在".to_string())?;
        if entry.archived == Some(true) {
            return Err("已归档条目不能新增提醒发生记录".into());
        }
        let rule = entry
            .notification
            .as_ref()
            .ok_or_else(|| "条目未启用通知".to_string())?;
        if rule.revision != occurrence.revision {
            return Err("提醒发生记录与当前通知规则修订不一致".into());
        }
        if occurrence.planned_at < rule.enabled_at {
            return Err("提醒发生时间早于通知启用时间".into());
        }
        self.reminder_state.occurrences.push(occurrence);
        Ok(true)
    }

    fn pause(&mut self, until: DateTime<Utc>) -> bool {
        if self.reminder_state.paused_until == Some(until) {
            return false;
        }
        self.reminder_state.paused_until = Some(until);
        true
    }

    fn resume(&mut self) -> bool {
        if self.reminder_state.paused_until.is_none() {
            return false;
        }
        self.reminder_state.paused_until = None;
        true
    }

    fn snapshot(&self) -> EntrySnapshot {
        EntrySnapshot {
            entries: self.entries.clone(),
            near_isle_entry_id: self.near_isle_entry_id.clone(),
            reminder_state: self.reminder_state.clone(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntrySnapshot {
    pub(crate) entries: Vec<Entry>,
    pub(crate) near_isle_entry_id: Option<String>,
    pub(crate) reminder_state: ReminderState,
}

pub struct EntryStore(DataFile<Store>);

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg(any(target_os = "macos", test))]
pub(crate) enum NativeAction {
    Open,
    Complete,
    Snooze(DateTime<Utc>),
}

impl EntryStore {
    pub(crate) fn new(path: std::path::PathBuf) -> Self {
        Self(DataFile::new(path))
    }

    pub fn list(&self) -> Result<EntrySnapshot, String> {
        self.0.read().map(|store| store.snapshot())
    }
}

impl EntryStore {
    // 下列原语都通过 change_if 在同一文件锁内完成读取、校验与写盘，
    // P2-C 的调度和通知回调可以直接调用，不需要先读后写造成竞态。
    pub fn complete(
        &self,
        entry_id: &str,
        occurrence_id: &str,
        expected_updated_at: &str,
    ) -> Result<bool, String> {
        self.0
            .change_if(|store| store.complete(entry_id, occurrence_id, expected_updated_at))
    }

    pub fn revoke(
        &self,
        entry_id: &str,
        occurrence_id: &str,
        expected_updated_at: &str,
    ) -> Result<bool, String> {
        self.0
            .change_if(|store| store.revoke(entry_id, occurrence_id, expected_updated_at))
    }

    pub fn snooze(
        &self,
        entry_id: &str,
        occurrence_id: &str,
        until: DateTime<Utc>,
        expected_updated_at: &str,
    ) -> Result<bool, String> {
        self.0
            .change_if(|store| store.snooze(entry_id, occurrence_id, until, expected_updated_at))
    }

    // 失败重试仍要求界面的乐观锁令牌，避免用户在刷新前重试已经变化的记录。
    pub fn retry(
        &self,
        entry_id: &str,
        occurrence_id: &str,
        expected_updated_at: &str,
    ) -> Result<bool, String> {
        self.0
            .change_if(|store| store.retry(entry_id, occurrence_id, expected_updated_at))
    }

    #[cfg(test)]
    pub(crate) fn native_action(
        &self,
        entry_id: &str,
        occurrence_id: &str,
        revision: &str,
        action: NativeAction,
    ) -> Result<bool, String> {
        self.native_request(entry_id, occurrence_id, revision, occurrence_id, action)
    }

    // 原生通知没有界面快照令牌，使用当前规则修订和该次系统请求校验。
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn native_request(
        &self,
        entry_id: &str,
        occurrence_id: &str,
        revision: &str,
        request_id: &str,
        action: NativeAction,
    ) -> Result<bool, String> {
        let opens_window = action == NativeAction::Open;
        let mut accepted = false;
        self.0.change_if(|store| {
            accepted =
                store.native_request(entry_id, occurrence_id, revision, request_id, action)?;
            Ok(accepted && !opens_window)
        })?;
        Ok(accepted)
    }

    // 调度器在一把锁内读取条目与提醒状态，并通过 false 表示本次计算无需落盘。
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn transact_reminders<R>(
        &self,
        action: impl FnOnce(&[Entry], &mut ReminderState) -> Result<(R, bool), String>,
    ) -> Result<R, String> {
        let mut result = None;
        self.0.change_if(|store| {
            let (value, changed) = action(&store.entries, &mut store.reminder_state)?;
            result = Some(value);
            Ok(changed)
        })?;
        result.ok_or_else(|| "提醒事务未返回结果".to_string())
    }

    #[cfg(test)]
    pub fn record_occurrence(&self, occurrence: Occurrence) -> Result<bool, String> {
        self.0
            .change_if(|store| store.record_occurrence(occurrence))
    }

    pub fn pause(&self, until: DateTime<Utc>) -> Result<bool, String> {
        self.0.change_if(|store| Ok(store.pause(until)))
    }

    pub fn resume(&self) -> Result<bool, String> {
        self.0.change_if(|store| Ok(store.resume()))
    }
}

pub fn init(app: &AppHandle) -> tauri::Result<()> {
    let path = app.path().app_data_dir()?.join(ENTRIES_FILE);
    app.manage(EntryStore::new(path));
    Ok(())
}

#[tauri::command]
pub fn entry_list(state: State<'_, EntryStore>) -> Result<EntrySnapshot, String> {
    state.list()
}

#[tauri::command]
pub fn entry_save(
    app: AppHandle,
    state: State<'_, EntryStore>,
    entry: Entry,
    expected_updated_at: Option<String>,
    near_isle: Option<bool>,
) -> Result<(), String> {
    if entry.name.trim().is_empty()
        || !matches!(
            entry.entry_type.as_str(),
            "countdown" | "elapsed" | "reminder"
        )
    {
        return Err("请填写名称并选择有效类型".into());
    }
    state
        .0
        .change(|store| store.upsert(entry, expected_updated_at.as_deref(), near_isle))?;
    notify_changed(&app);
    Ok(())
}

#[tauri::command]
pub fn entry_delete(
    app: AppHandle,
    state: State<'_, EntryStore>,
    id: String,
) -> Result<(), String> {
    state.0.change(|store| {
        store.delete_entry(&id);
        Ok(())
    })?;
    notify_changed(&app);
    Ok(())
}

#[tauri::command]
pub fn entry_set_near_isle(
    app: AppHandle,
    state: State<'_, EntryStore>,
    id: Option<String>,
) -> Result<(), String> {
    state.0.change(|store| store.set_near_isle(id))?;
    notify_changed(&app);
    Ok(())
}

fn notify_changed(app: &AppHandle) {
    let _ = app.emit("entries-changed", ());
}

#[tauri::command]
pub fn entry_reorder(
    app: AppHandle,
    state: State<'_, EntryStore>,
    ids: Vec<String>,
    reset: Option<bool>,
) -> Result<(), String> {
    state.0.change(|store| {
        let active: std::collections::HashSet<_> = store
            .entries
            .iter()
            .filter(|e| e.archived != Some(true))
            .map(|e| &e.id)
            .collect();
        let requested: std::collections::HashSet<_> = ids.iter().collect();
        if requested != active || ids.len() != active.len() {
            return Err("条目已变化，请刷新完整列表后重新排序".into());
        }
        for (index, id) in ids.iter().enumerate() {
            if let Some(entry) = store.entries.iter_mut().find(|e| e.id == *id) {
                entry.sort_index = if reset.unwrap_or(false) {
                    None
                } else {
                    Some(index as i64)
                };
            }
        }
        Ok(())
    })?;
    notify_changed(&app);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reminders::DeliveryStatus;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;

    fn instant(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value).unwrap().into()
    }

    fn v2_document() -> String {
        r##"{"schema_version":2,"nearIsleEntryId":"a","entries":[{"id":"a","name":"生日","entryType":"countdown","date":"2026-09-01","time":"17:00","repeat":"daily","displayUnit":"week","note":"带全部字段","pinned":true,"sortIndex":3,"archived":false,"createdAt":"2026-08-01T00:00:00Z","updatedAt":"2026-08-02T00:00:00Z"},{"id":"b","name":"出发","entryType":"elapsed","date":"2026-07-01","pinned":false,"createdAt":"old","updatedAt":"b"}]}"##.to_string()
    }

    fn reminder_entry() -> Entry {
        Entry {
            id: "r".into(),
            name: "喝水".into(),
            entry_type: "reminder".into(),
            date: "2026-10-20".into(),
            time: Some("09:00".into()),
            repeat: Some("daily".into()),
            notification: Some(NotificationRule {
                revision: "rev-1".into(),
                enabled_at: instant("2026-10-19T00:00:00Z"),
                ..NotificationRule::default()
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

    fn occurrence(entry_id: &str, revision: &str, planned: &str) -> Occurrence {
        Occurrence::new(entry_id.into(), revision.into(), instant(planned)).unwrap()
    }

    fn fixture_store(entry: Entry, occurrence: Occurrence) -> Store {
        let mut store = Store {
            schema_version: SCHEMA_VERSION,
            near_isle_entry_id: None,
            entries: vec![entry],
            reminder_state: ReminderState::default(),
        };
        assert!(store.record_occurrence(occurrence).unwrap());
        store
    }

    fn mark_submitted(store: &mut Store, occurrence_id: &str) {
        let occurrence = store
            .reminder_state
            .occurrences
            .iter_mut()
            .find(|occurrence| occurrence.id == occurrence_id)
            .unwrap();
        occurrence.delivery = DeliveryStatus::Submitted;
        occurrence.submission_id = Some(occurrence_id.to_string());
    }

    struct Fixture(std::path::PathBuf);
    impl Fixture {
        fn new() -> Self {
            static ID: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "timelet-storage-v3-test-{}-{}",
                std::process::id(),
                ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn file(&self) -> DataFile<Store> {
            DataFile::new(self.0.join(ENTRIES_FILE))
        }
        fn path(&self, name: &str) -> std::path::PathBuf {
            self.0.join(name)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn new_files_are_written_as_v3_with_required_reminder_state() {
        let fixture = Fixture::new();
        let data = fixture.file();
        data.change(|store| {
            store.entries.push(reminder_entry());
            Ok(())
        })
        .unwrap();
        let raw: serde_json::Value =
            serde_json::from_slice(&fs::read(fixture.path(ENTRIES_FILE)).unwrap()).unwrap();
        assert_eq!(raw["schema_version"], 3);
        assert_eq!(raw["reminderState"]["occurrences"], serde_json::json!([]));
        assert!(raw.get("reminderState").is_some());
        assert_eq!(raw["entries"][0]["notification"]["revision"], "rev-1");
        assert_eq!(raw["entries"][0]["entryType"], "reminder");
    }

    #[test]
    fn v2_migration_preserves_original_fields_and_writes_permanent_backup() {
        let fixture = Fixture::new();
        let original = v2_document();
        fs::write(fixture.path(ENTRIES_FILE), &original).unwrap();
        let data = fixture.file();
        let store = data.read().unwrap();
        assert_eq!(store.schema_version, 3);
        assert_eq!(store.entries.len(), 2);
        let first = &store.entries[0];
        assert_eq!(first.id, "a");
        assert_eq!(first.name, "生日");
        assert_eq!(first.entry_type, "countdown");
        assert_eq!(first.date, "2026-09-01");
        assert_eq!(first.time.as_deref(), Some("17:00"));
        assert_eq!(first.repeat.as_deref(), Some("daily"));
        assert_eq!(first.display_unit.as_deref(), Some("week"));
        assert_eq!(first.note.as_deref(), Some("带全部字段"));
        assert!(first.pinned);
        assert_eq!(first.sort_index, Some(3));
        assert_eq!(first.archived, Some(false));
        assert_eq!(first.created_at, "2026-08-01T00:00:00Z");
        assert_eq!(first.updated_at, "2026-08-02T00:00:00Z");
        assert_eq!(first.notification, None);
        assert_eq!(store.near_isle_entry_id.as_deref(), Some("a"));
        assert!(store.reminder_state.occurrences.is_empty());
        assert_eq!(
            fs::read_to_string(fixture.path(V2_BACKUP)).unwrap(),
            original
        );
    }

    #[test]
    fn existing_permanent_v2_backup_is_never_overwritten() {
        let fixture = Fixture::new();
        fs::write(fixture.path(ENTRIES_FILE), v2_document()).unwrap();
        fs::write(fixture.path(V2_BACKUP), "保留的旧备份").unwrap();
        let data = fixture.file();
        assert!(data.read().is_ok());
        assert_eq!(
            fs::read_to_string(fixture.path(V2_BACKUP)).unwrap(),
            "保留的旧备份"
        );
        // 首次成功写入仍会生成常规 .bak，但不轮换独立迁移备份。
        data.change(|store| {
            store.entries[1].name = "新的名字".into();
            Ok(())
        })
        .unwrap();
        assert_eq!(
            fs::read_to_string(fixture.path(V2_BACKUP)).unwrap(),
            "保留的旧备份"
        );
    }

    #[test]
    fn unsupported_or_corrupt_versions_are_rejected_without_overwriting() {
        let fixture = Fixture::new();
        let data = fixture.file();
        let cases = [
            v2_document().replace("schema_version\":2", "schema_version\":1"),
            v2_document().replace("schema_version\":2", "schema_version\":4"),
            v2_document().replace(
                "\"name\":\"生日\"",
                "\"name\":\"生日\",\"notification\":null",
            ),
            v2_document().replace("\"entries\":[", "\"reminderState\":null,\"entries\":["),
            v2_document().replace("\"countdown\"", "\"reminder\""),
            v2_document().replace("\"name\":\"生日\"", "\"name\":\"生日\",\"future\":1"),
            "{broken".into(),
        ];
        for raw in cases {
            fs::write(fixture.path(ENTRIES_FILE), &raw).unwrap();
            assert!(data.read().is_err(), "应拒绝：{raw}");
            assert_eq!(fs::read_to_string(fixture.path(ENTRIES_FILE)).unwrap(), raw);
            assert!(!fixture.path(V2_BACKUP).exists());
        }
    }

    #[test]
    fn v2_still_rejects_rules_it_rejected_before() {
        let fixture = Fixture::new();
        let data = fixture.file();
        let repeat_without_time = v2_document().replace(",\"time\":\"17:00\"", "");
        let repeat_on_elapsed = v2_document().replace("\"countdown\"", "\"elapsed\"");
        let bad_date = v2_document().replace("2026-09-01", "2026-02-30");
        for raw in [repeat_without_time, repeat_on_elapsed, bad_date] {
            fs::write(fixture.path(ENTRIES_FILE), &raw).unwrap();
            assert!(data.read().is_err());
            assert_eq!(fs::read_to_string(fixture.path(ENTRIES_FILE)).unwrap(), raw);
        }
    }

    #[test]
    fn reminder_type_requires_a_time_and_known_repeat() {
        let mut entry = reminder_entry();
        entry.time = None;
        let mut store = Store::default();
        store.entries.push(entry);
        assert!(store.validate().is_err());

        store.entries[0].time = Some("+1:00".into());
        assert!(store.validate().is_err());

        let mut entry = reminder_entry();
        entry.repeat = Some("unknown".into());
        let mut store = Store::default();
        store.entries.push(entry);
        assert!(store.validate().is_err());

        let mut entry = reminder_entry();
        entry.repeat = None;
        let mut store = Store::default();
        store.entries.push(entry);
        assert!(store.validate().is_ok());

        let mut entry = reminder_entry();
        entry.entry_type = "countdown".into();
        let mut store = Store::default();
        store.entries.push(entry);
        assert!(store.validate().is_ok());
    }

    #[test]
    fn v3_accepts_legacy_repeat_spellings_and_optional_rules() {
        let mut entry = serde_json::to_value(reminder_entry()).unwrap();
        for (stored, canonical) in [
            ("none", None),
            ("daily", Some("daily")),
            ("weekdays", Some("workday")),
            ("workday", Some("workday")),
            ("weekly", Some("weekly")),
            ("monthly", Some("monthly")),
            ("yearly", Some("yearly")),
        ] {
            entry["repeat"] = serde_json::json!(stored);
            let store = Store {
                entries: vec![serde_json::from_value(entry.clone()).unwrap()],
                ..Store::default()
            };
            assert!(store.validate().is_ok());
            assert_eq!(store.entries[0].repeat.as_deref(), canonical);
            let rule = store.entries[0].notification.as_ref().unwrap();
            assert!(!rule.countdown_stages && !rule.anniversary && !rule.hundred_days);
        }
    }

    #[test]
    fn editing_milestones_requires_a_new_notification_revision() {
        let mut entry = reminder_entry();
        entry.entry_type = "elapsed".into();
        entry.repeat = None;
        let mut store = Store {
            entries: vec![entry.clone()],
            ..Store::default()
        };
        let planned = instant("2026-10-20T09:00:00Z");
        store
            .record_occurrence(Occurrence::new(entry.id.clone(), "rev-1".into(), planned).unwrap())
            .unwrap();

        entry.notification.as_mut().unwrap().anniversary = true;
        assert!(store.upsert(entry.clone(), Some("u1"), None).is_err());
        assert_eq!(store.reminder_state.occurrences.len(), 1);
        entry.notification.as_mut().unwrap().revision = "rev-2".into();
        store.upsert(entry, Some("u1"), None).unwrap();
        assert!(store.validate().is_ok());
        assert!(store.reminder_state.occurrences.is_empty());
        assert!(store.entries[0].notification.as_ref().unwrap().anniversary);
    }

    #[test]
    fn occurrences_must_match_an_active_entries_enabled_revision() {
        let entry = reminder_entry();
        let occurring = occurrence("r", "rev-1", "2026-10-20T09:00:00Z");
        let mut store = fixture_store(entry.clone(), occurring.clone());

        let mut missing = store.clone();
        missing.entries.clear();
        assert!(missing.validate().is_err());

        let mut wrong_revision = store.clone();
        wrong_revision.reminder_state.occurrences[0] =
            occurrence("r", "rev-2", "2026-10-20T09:00:00Z");
        assert!(wrong_revision.validate().is_err());

        let mut too_early = store.clone();
        too_early.reminder_state.occurrences[0] = occurrence("r", "rev-1", "2026-10-18T09:00:00Z");
        assert!(too_early.validate().is_err());

        let mut archived = store.clone();
        archived.entries[0].archived = Some(true);
        assert!(archived.validate().is_err());

        let mut no_rule = store.clone();
        no_rule.entries[0].notification = None;
        assert!(no_rule.validate().is_err());

        store.entries[0].updated_at = "u2".into();
        assert!(store.validate().is_ok());
        assert!(store.reminder_state.occurrences[0].validate().is_ok());
    }

    #[test]
    fn stale_edits_and_cross_entry_actions_are_rejected() {
        let mut store = Store {
            schema_version: SCHEMA_VERSION,
            near_isle_entry_id: None,
            entries: vec![reminder_entry()],
            reminder_state: ReminderState::default(),
        };
        let other = Entry {
            id: "other".into(),
            name: "另一条".into(),
            entry_type: "reminder".into(),
            time: Some("10:00".into()),
            notification: Some(NotificationRule {
                revision: "rev-o".into(),
                enabled_at: instant("2026-10-19T00:00:00Z"),
                ..NotificationRule::default()
            }),
            ..reminder_entry()
        };
        store.entries.push(other);
        let own = occurrence("r", "rev-1", "2026-10-20T09:00:00Z");
        let foreign = occurrence("other", "rev-o", "2026-10-20T10:00:00Z");
        store.record_occurrence(own.clone()).unwrap();
        store.record_occurrence(foreign.clone()).unwrap();

        assert!(store.complete("r", &foreign.id, "u1").is_err());
        assert!(store.complete("r", &own.id, "stale").is_err());
        store.entries[0].updated_at = "u2".into();
        assert!(store.complete("r", &own.id, "u1").is_err());
        assert!(store.complete("r", &own.id, "u2").unwrap());
        assert!(!store.complete("r", &own.id, "u2").unwrap());
        assert_eq!(
            store.reminder_state.occurrences[0].status,
            OccurrenceStatus::Completed
        );
    }

    #[test]
    fn complete_revoke_and_snooze_are_idempotent_and_guarded() {
        let mut store = fixture_store(
            reminder_entry(),
            occurrence("r", "rev-1", "2026-10-20T09:00:00Z"),
        );
        let occurrence_id = store.reminder_state.occurrences[0].id.clone();

        assert!(store
            .snooze("r", &occurrence_id, instant("2026-10-20T09:10:00Z"), "u1")
            .unwrap());
        let delivery = store.reminder_state.occurrences[0].delivery.clone();
        assert_eq!(delivery, DeliveryStatus::Pending);
        assert!(!store
            .snooze("r", &occurrence_id, instant("2026-10-20T09:10:00Z"), "u1")
            .unwrap());
        assert!(store
            .snooze("r", &occurrence_id, instant("2026-10-20T08:00:00Z"), "u1")
            .is_err());

        assert!(store.complete("r", &occurrence_id, "u1").unwrap());
        assert!(!store.complete("r", &occurrence_id, "u1").unwrap());
        assert!(store
            .snooze("r", &occurrence_id, instant("2026-10-20T09:20:00Z"), "u1")
            .is_err());
        assert_eq!(
            store.reminder_state.occurrences[0].status,
            OccurrenceStatus::Completed
        );

        store.reminder_state.occurrences[0].delivery = DeliveryStatus::Submitted;
        assert!(store.revoke("r", &occurrence_id, "u1").unwrap());
        assert!(!store.revoke("r", &occurrence_id, "u1").unwrap());
        assert_eq!(
            store.reminder_state.occurrences[0].status,
            OccurrenceStatus::Pending
        );
        // 撤销不得把已提交变成待提交，否则会重发旧通知。
        assert_eq!(
            store.reminder_state.occurrences[0].delivery,
            DeliveryStatus::Submitted
        );
    }

    #[test]
    fn plan_and_rule_changes_clear_only_invalid_history() {
        let mut store = fixture_store(
            reminder_entry(),
            occurrence("r", "rev-1", "2026-10-20T09:00:00Z"),
        );
        let mut metadata = reminder_entry();
        metadata.name = "改名".into();
        metadata.note = Some("仅元数据".into());
        metadata.updated_at = "u2".into();
        store.upsert(metadata, Some("u1"), None).unwrap();
        assert_eq!(store.reminder_state.occurrences.len(), 1);

        let mut plan = reminder_entry();
        plan.time = Some("10:00".into());
        plan.updated_at = "u3".into();
        assert!(store.upsert(plan, Some("u2"), None).is_err());
        assert_eq!(store.reminder_state.occurrences.len(), 1);

        let mut new_revision = reminder_entry();
        new_revision.time = Some("10:00".into());
        new_revision.updated_at = "u3".into();
        new_revision.notification.as_mut().unwrap().revision = "rev-2".into();
        store.upsert(new_revision, Some("u2"), None).unwrap();
        assert!(store.reminder_state.occurrences.is_empty());

        store
            .reminder_state
            .occurrences
            .push(occurrence("r", "rev-2", "2026-10-20T10:00:00Z"));
        let mut off = reminder_entry();
        off.notification = None;
        off.updated_at = "u4".into();
        store.upsert(off, Some("u3"), None).unwrap();
        assert!(store.reminder_state.occurrences.is_empty());
    }

    #[test]
    fn archive_and_delete_clear_records_but_restore_does_not_replay() {
        let mut store = fixture_store(
            reminder_entry(),
            occurrence("r", "rev-1", "2026-10-20T09:00:00Z"),
        );
        let mut archived = reminder_entry();
        archived.archived = Some(true);
        archived.updated_at = "u2".into();
        store.upsert(archived, Some("u1"), None).unwrap();
        assert!(store.reminder_state.occurrences.is_empty());

        let mut restored = reminder_entry();
        restored.updated_at = "u3".into();
        store.upsert(restored, Some("u2"), None).unwrap();
        assert!(store.reminder_state.occurrences.is_empty());
        let rule = store.entries[0].notification.as_ref().unwrap();
        assert_ne!(rule.revision, "rev-1");
        assert!(rule.enabled_at >= instant("2026-10-19T00:00:00Z"));

        store
            .reminder_state
            .occurrences
            .push(occurrence("r", "rev-1", "2026-10-20T09:00:00Z"));
        store.delete_entry("r");
        assert!(store.entries.is_empty());
        assert!(store.reminder_state.occurrences.is_empty());
    }

    #[test]
    fn snapshot_exposes_reminder_state_with_camel_case_keys() {
        let store = fixture_store(
            reminder_entry(),
            occurrence("r", "rev-1", "2026-10-20T09:00:00Z"),
        );
        let snapshot = serde_json::to_value(store.snapshot()).unwrap();
        assert_eq!(snapshot["reminderState"]["occurrences"][0]["entryId"], "r");
        assert_eq!(
            snapshot["reminderState"]["occurrences"][0]["status"],
            "pending"
        );
    }

    #[test]
    fn pause_and_resume_only_write_on_change() {
        let mut store = Store::default();
        let until = instant("2026-10-20T12:00:00Z");
        assert!(store.pause(until));
        assert_eq!(store.reminder_state.paused_until, Some(until));
        assert!(!store.pause(until));
        assert!(store.resume());
        assert_eq!(store.reminder_state.paused_until, None);
        assert!(!store.resume());
    }

    #[test]
    fn duplicate_occurrence_records_are_not_rewritten() {
        let mut store = Store::default();
        store.entries.push(reminder_entry());
        let record = occurrence("r", "rev-1", "2026-10-20T09:00:00Z");
        assert!(store.record_occurrence(record.clone()).unwrap());
        assert!(!store.record_occurrence(record).unwrap());
        assert_eq!(store.reminder_state.occurrences.len(), 1);
    }

    #[test]
    fn concurrent_edits_from_the_same_revision_are_serialized() {
        let fixture = Fixture::new();
        let data = Arc::new(fixture.file());
        data.change(|store| {
            store.entries.push(reminder_entry());
            Ok(())
        })
        .unwrap();
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let threads: Vec<_> = (0..2)
            .map(|index| {
                let data = data.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    data.change(|store| {
                        let mut edit = reminder_entry();
                        edit.name = format!("编辑 {index}");
                        edit.updated_at = format!("u-{index}");
                        store.upsert(edit, Some("u1"), None)
                    })
                })
            })
            .collect();
        let results: Vec<_> = threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect();
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        let stored = data.read().unwrap();
        assert!(matches!(
            stored.entries[0].updated_at.as_str(),
            "u-0" | "u-1"
        ));
    }

    #[test]
    fn an_edit_that_reuses_its_timestamp_still_invalidates_the_old_draft() {
        let entry = reminder_entry();
        let mut store = Store {
            entries: vec![entry.clone()],
            ..Store::default()
        };
        let mut edited = entry.clone();
        edited.name = "已更新".into();
        store.upsert(edited, Some(&entry.updated_at), None).unwrap();

        assert_ne!(store.entries[0].updated_at, entry.updated_at);
        assert!(store.upsert(entry, Some("u1"), None).is_err());
    }

    #[test]
    fn store_actions_are_serialized_under_one_file_lock() {
        let fixture = Fixture::new();
        fixture
            .file()
            .change(|store| {
                store.entries.push(reminder_entry());
                Ok(())
            })
            .unwrap();
        let store = Arc::new(EntryStore(fixture.file()));
        let record = occurrence("r", "rev-1", "2026-10-20T09:00:00Z");
        let occurrence_id = record.id.clone();
        store.record_occurrence(record).unwrap();
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let store = store.clone();
                let occurrence_id = occurrence_id.clone();
                std::thread::spawn(move || {
                    let _ = store.complete("r", &occurrence_id, "u1");
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        let snapshot = fixture.file().read().unwrap();
        assert_eq!(
            snapshot.reminder_state.occurrences[0].status,
            OccurrenceStatus::Completed
        );

        // 仍是同一个条目文件锁：完成之后旧的 updatedAt 不能继续编辑。
        assert!(fixture
            .file()
            .change(|store| store.upsert(
                {
                    let mut entry = reminder_entry();
                    entry.name = "过期编辑".into();
                    entry
                },
                Some("stale"),
                None,
            ))
            .is_err());
    }

    #[test]
    fn old_upsert_protection_still_rejects_stale_and_resurrected_entries() {
        let mut store: Store = serde_json::from_str(
            r##"{"schema_version":3,"reminderState":{"pausedUntil":null,"occurrences":[]},"entries":[{"id":"a","name":"日期","entryType":"countdown","date":"2026-09-01","pinned":false,"createdAt":"old","updatedAt":"new"}]}"##,
        )
        .unwrap();
        let mut stale = store.entries[0].clone();
        stale.name = "旧编辑".into();
        assert!(store.upsert(stale.clone(), Some("old"), None).is_err());
        assert_eq!(store.entries[0].name, "日期");
        assert!(store.upsert(stale.clone(), Some("new"), None).is_ok());
        store.entries.clear();
        assert!(store.upsert(stale, Some("new"), None).is_err());
        assert!(store.entries.is_empty());
    }

    #[test]
    fn invalid_calendar_dates_and_times_are_rejected() {
        assert!(valid_date("2024-02-29"));
        assert!(!valid_date("2026-02-29"));
        assert!(!valid_date("2026-04-31"));
        assert!(!valid_date("broken"));
        assert!(valid_time("23:59"));
        assert!(!valid_time("24:00"));
    }

    #[test]
    fn repeat_requires_a_timed_countdown_and_known_rule() {
        let json = r##"{"schema_version":3,"reminderState":{"pausedUntil":null,"occurrences":[]},"entries":[{"id":"a","name":"下班","entryType":"countdown","date":"2026-09-01","time":"17:00","repeat":"daily","pinned":false,"createdAt":"old","updatedAt":"new"}]}"##;
        let store: Store = serde_json::from_str(json).unwrap();
        assert!(store.validate().is_ok());

        let without_time: Store =
            serde_json::from_str(&json.replace(",\"time\":\"17:00\"", "")).unwrap();
        assert!(without_time.validate().is_err());

        let elapsed: Store =
            serde_json::from_str(&json.replace("\"countdown\"", "\"elapsed\"")).unwrap();
        assert!(elapsed.validate().is_err());

        let unknown: Store =
            serde_json::from_str(&json.replace("\"daily\"", "\"unknown\"")).unwrap();
        assert!(unknown.validate().is_err());
    }

    #[test]
    fn near_isle_is_single_and_clears_when_archived_or_deleted() {
        let mut store: Store = serde_json::from_str(
            r##"{"schema_version":3,"reminderState":{"pausedUntil":null,"occurrences":[]},"entries":[{"id":"a","name":"日期 A","entryType":"countdown","date":"2026-09-01","pinned":false,"createdAt":"old","updatedAt":"a"},{"id":"b","name":"日期 B","entryType":"elapsed","date":"2026-08-01","pinned":false,"createdAt":"old","updatedAt":"b"}]}"##,
        )
        .unwrap();
        store.set_near_isle(Some("a".into())).unwrap();
        assert_eq!(store.near_isle_entry_id.as_deref(), Some("a"));
        store.set_near_isle(Some("b".into())).unwrap();
        assert_eq!(store.near_isle_entry_id.as_deref(), Some("b"));

        let mut archived = store.entries[1].clone();
        archived.archived = Some(true);
        archived.updated_at = "b2".into();
        store.upsert(archived, Some("b"), None).unwrap();
        assert_eq!(store.near_isle_entry_id, None);
        assert!(store.set_near_isle(Some("missing".into())).is_err());
    }

    #[test]
    fn reminder_transactions_only_write_when_changed() {
        let fixture = Fixture::new();
        fixture
            .file()
            .change(|store| {
                store.entries.push(reminder_entry());
                Ok(())
            })
            .unwrap();
        let path = fixture.path(ENTRIES_FILE);
        let store = EntryStore::new(path.clone());
        let before = fs::read(&path).unwrap();

        let record = occurrence("r", "rev-1", "2026-10-20T09:00:00Z");
        let result = store
            .transact_reminders(|entries, state| {
                assert_eq!(entries.len(), 1);
                state.occurrences.push(record);
                Ok(("未变更", false))
            })
            .unwrap();
        assert_eq!(result, "未变更");
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(store.list().unwrap().reminder_state.occurrences.is_empty());

        let record = occurrence("r", "rev-1", "2026-10-20T09:00:00Z");
        let count = store
            .transact_reminders(|entries, state| {
                assert_eq!(entries.len(), 1);
                state.occurrences.push(record);
                Ok((state.occurrences.len(), true))
            })
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(store.list().unwrap().reminder_state.occurrences.len(), 1);

        let before = fs::read(&path).unwrap();
        let error = store
            .transact_reminders::<usize>(|_, state| {
                state.occurrences.clear();
                Err("模拟失败".into())
            })
            .unwrap_err();
        assert_eq!(error, "模拟失败");
        assert_eq!(fs::read(&path).unwrap(), before);
        assert_eq!(store.list().unwrap().reminder_state.occurrences.len(), 1);
    }

    #[test]
    fn native_callbacks_revalidate_stale_revision_cross_entry_and_reloaded_state() {
        let fixture = Fixture::new();
        let mut other = reminder_entry();
        other.id = "other".into();
        other.name = "另一条".into();
        other.notification.as_mut().unwrap().revision = "rev-o".into();
        fixture
            .file()
            .change(|store| {
                store.entries.push(reminder_entry());
                store.entries.push(other);
                Ok(())
            })
            .unwrap();
        let path = fixture.path(ENTRIES_FILE);
        let store = EntryStore::new(path.clone());
        let own = occurrence("r", "rev-1", "2026-10-20T09:00:00Z");
        let foreign = occurrence("other", "rev-o", "2026-10-20T10:00:00Z");
        assert!(store.record_occurrence(own.clone()).unwrap());
        assert!(store.record_occurrence(foreign.clone()).unwrap());
        store
            .transact_reminders(|_, state| {
                let target = state
                    .occurrences
                    .iter_mut()
                    .find(|occurrence| occurrence.id == own.id)
                    .unwrap();
                target.delivery = DeliveryStatus::Submitted;
                target.submission_id = Some(target.id.clone());
                Ok(((), true))
            })
            .unwrap();

        assert!(store
            .native_action("r", &own.id, "rev-0", NativeAction::Complete)
            .is_err());
        assert!(store
            .native_action("r", &foreign.id, "rev-o", NativeAction::Complete)
            .is_err());
        assert!(store
            .native_action("other", &own.id, "rev-1", NativeAction::Complete)
            .is_err());

        // 模拟应用刷新后到达的通知回调：重新打开同一文件仍能识别当前状态。
        drop(store);
        let store = EntryStore::new(path);
        assert!(store
            .native_action("r", &own.id, "rev-1", NativeAction::Complete)
            .unwrap());

        // 通知发出后规则已换修订；刷新前的旧回调不能作用到新计划。
        let mut edited = reminder_entry();
        edited.notification.as_mut().unwrap().revision = "rev-2".into();
        edited.updated_at = "u2".into();
        fixture
            .file()
            .change(|store| store.upsert(edited, Some("u1"), None))
            .unwrap();
        assert!(store
            .native_action("r", &own.id, "rev-1", NativeAction::Complete)
            .is_err());
    }

    #[test]
    fn native_actions_require_pending_submitted_or_submitting() {
        let mut store = fixture_store(
            reminder_entry(),
            occurrence("r", "rev-1", "2026-10-20T09:00:00Z"),
        );
        let occurrence_id = store.reminder_state.occurrences[0].id.clone();
        let snooze_at = instant("2026-10-20T09:10:00Z");

        assert!(!store
            .native_action("r", &occurrence_id, "rev-1", NativeAction::Complete)
            .unwrap());
        assert!(!store
            .native_action("r", &occurrence_id, "rev-1", NativeAction::Open)
            .unwrap());
        store.reminder_state.occurrences[0].delivery = DeliveryStatus::Failed;
        assert!(!store
            .native_action("r", &occurrence_id, "rev-1", NativeAction::Complete)
            .unwrap());
        assert!(!store
            .native_action(
                "r",
                &occurrence_id,
                "rev-1",
                NativeAction::Snooze(snooze_at),
            )
            .unwrap());
        store.reminder_state.occurrences[0].delivery = DeliveryStatus::NeedsConfirmation;
        assert!(!store
            .native_action("r", &occurrence_id, "rev-1", NativeAction::Complete)
            .unwrap());

        // 提交结果尚未落盘时系统回调可能先到；允许这一次完成。
        store.reminder_state.occurrences[0].delivery = DeliveryStatus::Submitting;
        assert!(store
            .native_action("r", &occurrence_id, "rev-1", NativeAction::Open)
            .unwrap());
        assert!(store
            .native_action("r", &occurrence_id, "rev-1", NativeAction::Complete)
            .unwrap());
        assert_eq!(
            store.reminder_state.occurrences[0].status,
            OccurrenceStatus::Completed
        );
        assert!(store.reminder_state.occurrences[0].delivery_suppressed);

        // 已完成但缺少抑制标记的历史记录收到重复动作只返回 false。
        store.reminder_state.occurrences[0].delivery = DeliveryStatus::Submitted;
        store.reminder_state.occurrences[0].delivery_suppressed = false;
        assert!(!store
            .native_action("r", &occurrence_id, "rev-1", NativeAction::Complete)
            .unwrap());
        assert!(!store
            .native_action(
                "r",
                &occurrence_id,
                "rev-1",
                NativeAction::Snooze(snooze_at),
            )
            .unwrap());

        // 有抑制标记的旧通知动作被明确拒绝，避免撤销后自动重发。
        store.reminder_state.occurrences[0].delivery_suppressed = true;
        assert!(store
            .native_action("r", &occurrence_id, "rev-1", NativeAction::Complete)
            .is_err());
    }

    #[test]
    fn native_snooze_resets_delivery_submission_and_suppression() {
        let mut store = fixture_store(
            reminder_entry(),
            occurrence("r", "rev-1", "2026-10-20T09:00:00Z"),
        );
        let occurrence_id = store.reminder_state.occurrences[0].id.clone();
        mark_submitted(&mut store, &occurrence_id);
        let until = instant("2026-10-20T09:10:00Z");

        assert!(store
            .native_action("r", &occurrence_id, "rev-1", NativeAction::Snooze(until),)
            .unwrap());
        let occurrence = &store.reminder_state.occurrences[0];
        assert_eq!(occurrence.effective_at, until);
        assert_eq!(occurrence.delivery, DeliveryStatus::Pending);
        assert_eq!(occurrence.submission_id, None);
        assert!(!occurrence.delivery_suppressed);
        assert_eq!(occurrence.status, OccurrenceStatus::Pending);
    }

    #[test]
    fn native_actions_allow_legacy_and_own_submission_but_not_summary() {
        let mut legacy = fixture_store(
            reminder_entry(),
            occurrence("r", "rev-1", "2026-10-20T09:00:00Z"),
        );
        let legacy_id = legacy.reminder_state.occurrences[0].id.clone();
        legacy.reminder_state.occurrences[0].delivery = DeliveryStatus::Submitted;
        assert!(legacy
            .native_action("r", &legacy_id, "rev-1", NativeAction::Complete)
            .unwrap());

        let mut own = fixture_store(
            reminder_entry(),
            occurrence("r", "rev-1", "2026-10-20T09:00:00Z"),
        );
        let own_id = own.reminder_state.occurrences[0].id.clone();
        mark_submitted(&mut own, &own_id);
        assert!(own
            .native_action("r", &own_id, "rev-1", NativeAction::Complete)
            .unwrap());

        let mut summary = fixture_store(
            reminder_entry(),
            occurrence("r", "rev-1", "2026-10-20T09:00:00Z"),
        );
        let summary_id = summary.reminder_state.occurrences[0].id.clone();
        summary.reminder_state.occurrences[0].delivery = DeliveryStatus::Submitted;
        summary.reminder_state.occurrences[0].submission_id = Some("timelet:summary:stable".into());
        assert!(!summary
            .native_action("r", &summary_id, "rev-1", NativeAction::Complete)
            .unwrap());
        assert!(!summary
            .native_action(
                "r",
                &summary_id,
                "rev-1",
                NativeAction::Snooze(instant("2026-10-20T09:10:00Z")),
            )
            .unwrap());
        assert!(!summary
            .native_action("r", &summary_id, "rev-1", NativeAction::Open)
            .unwrap());
        assert_eq!(
            summary.reminder_state.occurrences[0].status,
            OccurrenceStatus::Pending
        );
        assert_eq!(
            summary.reminder_state.occurrences[0].delivery,
            DeliveryStatus::Submitted
        );
    }

    #[test]
    fn snoozed_delivery_ignores_callbacks_from_its_old_system_request() {
        let mut store = fixture_store(
            reminder_entry(),
            occurrence("r", "rev-1", "2026-10-20T09:00:00Z"),
        );
        let id = store.reminder_state.occurrences[0].id.clone();
        let until = instant("2026-10-20T09:10:00Z");
        store.snooze("r", &id, until, "u1").unwrap();
        let snoozed = &mut store.reminder_state.occurrences[0];
        let request_id = snoozed.request_id();
        snoozed.submission_id = Some(request_id.clone());
        snoozed.delivery = DeliveryStatus::Submitted;
        assert!(store.validate().is_ok());

        assert!(!store
            .native_action("r", &id, "rev-1", NativeAction::Complete)
            .unwrap());
        assert!(store
            .native_request("r", &id, "rev-1", &request_id, NativeAction::Complete)
            .unwrap());
    }

    #[test]
    fn complete_suppresses_unsubmitted_delivery_until_new_intent() {
        let mut store = fixture_store(
            reminder_entry(),
            occurrence("r", "rev-1", "2026-10-20T09:00:00Z"),
        );
        let occurrence_id = store.reminder_state.occurrences[0].id.clone();

        assert!(store.complete("r", &occurrence_id, "u1").unwrap());
        let occurrence = &store.reminder_state.occurrences[0];
        assert_eq!(occurrence.status, OccurrenceStatus::Completed);
        // 完成不虚构投递结果，只禁用尚未发生的投递。
        assert_eq!(occurrence.delivery, DeliveryStatus::Pending);
        assert!(occurrence.delivery_suppressed);

        assert!(store.revoke("r", &occurrence_id, "u1").unwrap());
        let occurrence = &store.reminder_state.occurrences[0];
        assert_eq!(occurrence.status, OccurrenceStatus::Pending);
        assert_eq!(occurrence.delivery, DeliveryStatus::Pending);
        // 撤销保留抑制标记，旧提醒不会因回到待处理而自动补发。
        assert!(occurrence.delivery_suppressed);
        assert!(store
            .native_action("r", &occurrence_id, "rev-1", NativeAction::Complete)
            .is_err());

        assert!(store
            .snooze("r", &occurrence_id, instant("2026-10-20T09:10:00Z"), "u1",)
            .unwrap());
        let occurrence = &store.reminder_state.occurrences[0];
        assert!(!occurrence.delivery_suppressed);
        assert_eq!(occurrence.submission_id, None);
    }

    #[test]
    fn retry_reopens_only_pending_failed_records() {
        let mut store = fixture_store(
            reminder_entry(),
            occurrence("r", "rev-1", "2026-10-20T09:00:00Z"),
        );
        let occurrence_id = store.reminder_state.occurrences[0].id.clone();
        {
            let occurrence = &mut store.reminder_state.occurrences[0];
            occurrence.delivery = DeliveryStatus::Failed;
            occurrence.last_error = Some("系统拒绝".into());
            occurrence.delivery_suppressed = true;
        }
        assert!(store.retry("r", &occurrence_id, "u1").unwrap());
        let occurrence = &store.reminder_state.occurrences[0];
        assert_eq!(occurrence.delivery, DeliveryStatus::Pending);
        assert_eq!(occurrence.last_error, None);
        assert!(!occurrence.delivery_suppressed);
        assert!(store.retry("r", &occurrence_id, "u1").is_err());

        store.reminder_state.occurrences[0].delivery = DeliveryStatus::NeedsConfirmation;
        assert!(!store.retry("r", &occurrence_id, "u1").unwrap());
        assert_eq!(
            store.reminder_state.occurrences[0].delivery,
            DeliveryStatus::NeedsConfirmation
        );

        store.reminder_state.occurrences[0].status = OccurrenceStatus::Completed;
        store.reminder_state.occurrences[0].delivery = DeliveryStatus::Failed;
        assert!(store.retry("r", &occurrence_id, "u1").is_err());
        assert_eq!(
            store.reminder_state.occurrences[0].status,
            OccurrenceStatus::Completed
        );
    }

    #[test]
    fn entry_store_retry_keeps_optimistic_lock_and_writes_only_on_success() {
        let fixture = Fixture::new();
        fixture
            .file()
            .change(|store| {
                store.entries.push(reminder_entry());
                Ok(())
            })
            .unwrap();
        let path = fixture.path(ENTRIES_FILE);
        let store = EntryStore::new(path.clone());
        let record = occurrence("r", "rev-1", "2026-10-20T09:00:00Z");
        let occurrence_id = record.id.clone();
        assert!(store.record_occurrence(record).unwrap());
        store
            .transact_reminders(|_, state| {
                let occurrence = state
                    .occurrences
                    .iter_mut()
                    .find(|occurrence| occurrence.id == occurrence_id)
                    .unwrap();
                occurrence.delivery = DeliveryStatus::Failed;
                occurrence.last_error = Some("失败".into());
                Ok(((), true))
            })
            .unwrap();

        let failed = fs::read(&path).unwrap();
        assert!(store.retry("r", &occurrence_id, "stale").is_err());
        assert_eq!(fs::read(&path).unwrap(), failed);

        store
            .transact_reminders(|_, state| {
                let occurrence = state
                    .occurrences
                    .iter_mut()
                    .find(|occurrence| occurrence.id == occurrence_id)
                    .unwrap();
                occurrence.delivery = DeliveryStatus::NeedsConfirmation;
                Ok(((), true))
            })
            .unwrap();
        let uncertain = fs::read(&path).unwrap();
        assert!(store.retry("r", &occurrence_id, "stale").is_err());
        assert!(!store.retry("r", &occurrence_id, "u1").unwrap());
        assert_eq!(fs::read(&path).unwrap(), uncertain);

        store
            .transact_reminders(|_, state| {
                let occurrence = state
                    .occurrences
                    .iter_mut()
                    .find(|occurrence| occurrence.id == occurrence_id)
                    .unwrap();
                occurrence.delivery = DeliveryStatus::Failed;
                Ok(((), true))
            })
            .unwrap();
        assert!(store.retry("r", &occurrence_id, "u1").unwrap());
        let snapshot = store.list().unwrap();
        assert_eq!(
            snapshot.reminder_state.occurrences[0].delivery,
            DeliveryStatus::Pending
        );
    }
}
