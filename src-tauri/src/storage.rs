use crate::persistence::{DataFile, Document, ParseError, Parsed};
use crate::reminders::Occurrence;
use crate::reminders::{NotificationRule, OccurrenceStatus, ReminderState, RepeatKind};
use crate::settings::Settings;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

// 数据文件结构版本，字段演进时递增并编写迁移逻辑
const SCHEMA_VERSION: u32 = 4;
const V3_VERSION: u32 = 3;
const V3_BACKUP: &str = "entries.v3.backup.json";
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
    // 可选分组引用；删除分组时清空，旧文件缺失表示未分组
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EntryGroup {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Store {
    schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) settings: Option<Settings>,
    #[serde(
        rename = "nearIsleEntryId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) near_isle_entry_id: Option<String>,
    pub(crate) entries: Vec<Entry>,
    // 分组是版本 3 的可选增量：旧文件缺失时按空列表处理
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) groups: Vec<EntryGroup>,
    // 提醒运行状态是版本 3 的必需字段；新文件总会写入，旧文件只经迁移生成
    #[serde(rename = "reminderState")]
    pub(crate) reminder_state: ReminderState,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            settings: None,
            near_isle_entry_id: None,
            entries: Vec::new(),
            groups: Vec::new(),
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
            group_id: None,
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
            settings: None,
            near_isle_entry_id: legacy.near_isle_entry_id,
            entries: legacy
                .entries
                .into_iter()
                .map(V2Entry::into_entry)
                .collect(),
            groups: Vec::new(),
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
        if let Some(settings) = &self.settings {
            settings.validate()?;
        }
        let mut group_ids = std::collections::HashSet::new();
        let mut group_names = std::collections::HashSet::new();
        for group in &self.groups {
            if group.id.trim().is_empty()
                || group.id.contains('\0')
                || !group_ids.insert(group.id.as_str())
            {
                return Err("分组标识为空或重复".into());
            }
            if group.name.is_empty() || group.name != group.name.trim() || group.name.contains('\0')
            {
                return Err(format!(
                    "分组「{}」的名称不能为空或包含首尾空白",
                    group.name
                ));
            }
            if !group_names.insert(group.name.to_lowercase()) {
                return Err(format!("分组名称「{}」重复", group.name));
            }
        }
        // 条目 ID 同时用于重复校验和提醒记录索引，构建一次后复用。
        let mut entries_by_id = HashMap::with_capacity(self.entries.len());
        for entry in &self.entries {
            if entry.id.is_empty() || entries_by_id.insert(entry.id.as_str(), entry).is_some() {
                return Err("条目标识为空或重复".into());
            }
            let timing_valid = match entry.entry_type.as_str() {
                // 纯日期倒数日仅支持周/月/年重复；每天与工作日需配合具体时刻使用
                "countdown" => match (entry.time.as_ref(), entry.repeat.as_deref()) {
                    (Some(_), _) | (None, None) => true,
                    (None, Some(repeat)) => matches!(
                        RepeatKind::parse(repeat),
                        Some(RepeatKind::Weekly | RepeatKind::Monthly | RepeatKind::Yearly)
                    ),
                },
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
            if let Some(group_id) = &entry.group_id {
                if !group_ids.contains(group_id.as_str()) {
                    return Err(format!("条目「{}」引用的分组不存在", entry.name));
                }
            }
        }
        if self.near_isle_entry_id.as_ref().is_some_and(|id| {
            entries_by_id
                .get(id.as_str())
                .is_none_or(|entry| entry.archived == Some(true))
        }) {
            return Err("近屿条目不存在或已归档".into());
        }
        self.reminder_state.validate()?;
        for occurrence in &self.reminder_state.occurrences {
            let entry = entries_by_id
                .get(occurrence.entry_id.as_str())
                .copied()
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

    fn parse(bytes: &[u8]) -> Result<Parsed<Self>, ParseError> {
        // 当前版本结构完整时一次反序列化即可；只有解析失败才探测版本进入迁移。
        match serde_json::from_slice::<Self>(bytes) {
            Ok(mut store) => match store.schema_version {
                SCHEMA_VERSION => Ok(Parsed::Current(store)),
                V3_VERSION => {
                    // 版本 3 使用独立的设置文件，内嵌设置（即使写成 null）不能被静默忽略。
                    #[derive(Deserialize)]
                    struct V3Probe {
                        #[serde(default, deserialize_with = "field_present")]
                        settings: bool,
                    }
                    let shape: V3Probe =
                        serde_json::from_slice(bytes).map_err(ParseError::migration)?;
                    if shape.settings {
                        return Err(ParseError::migration("版本 3 不支持内嵌设置"));
                    }
                    store.schema_version = SCHEMA_VERSION;
                    Ok(Parsed::Migrated(store, V3_BACKUP))
                }
                // 即使形状看似完整，版本 2 仍按历史结构严格校验，不扩大旧格式。
                LEGACY_VERSION => migrate_v2(bytes),
                version => Err(ParseError::migration(format!(
                    "不支持的数据版本 {}，请使用兼容版本打开",
                    version
                ))),
            },
            Err(current_error) => {
                #[derive(Deserialize)]
                struct VersionProbe {
                    schema_version: u32,
                }
                let probe: VersionProbe = match serde_json::from_slice(bytes) {
                    Ok(probe) => probe,
                    // 无法读取版本说明不是可识别的旧文档，按当前版本内容损坏上报。
                    Err(_) => return Err(ParseError::current(current_error)),
                };
                match probe.schema_version {
                    SCHEMA_VERSION => Err(ParseError::current(current_error)),
                    LEGACY_VERSION => migrate_v2(bytes),
                    // 版本 3 的解析失败属于迁移失败；更高版本保持“不支持”的提示。
                    V3_VERSION => Err(ParseError::migration(current_error)),
                    version => Err(ParseError::migration(format!(
                        "不支持的数据版本 {}，请使用兼容版本打开",
                        version
                    ))),
                }
            }
        }
    }
}

fn field_present<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    serde::de::IgnoredAny::deserialize(deserializer).map(|_| true)
}

fn migrate_v2(bytes: &[u8]) -> Result<Parsed<Store>, ParseError> {
    let legacy: V2Store = serde_json::from_slice(bytes).map_err(|error| {
        ParseError::migration(format!("版本 2 内容无法识别，已停止写入：{error}"))
    })?;
    legacy.validate().map_err(ParseError::migration)?;
    Ok(Parsed::Migrated(legacy.into(), V2_BACKUP))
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
            return Err(crate::locale::tr(
                "归档条目不能设为近屿",
                "Archived entries cannot be featured.",
            )
            .into());
        }
        let id = entry.id.clone();
        let index = match self.entries.iter().position(|e| e.id == entry.id) {
            Some(index) => {
                let existing = &self.entries[index];
                if expected != Some(existing.updated_at.as_str()) {
                    return Err(crate::locale::tr(
                        "条目已在另一窗口变化，请保留草稿并重新打开最新条目",
                        "Another window changed this entry. Keep your draft and reopen the entry.",
                    )
                    .into());
                }
                let plan_changed = existing.date != entry.date
                    || existing.time != entry.time
                    || existing.repeat != entry.repeat
                    || existing.entry_type != entry.entry_type;
                // 计划变化但通知仍启用时，旧的规则修订不能再复用：
                // 已发生的记录会与新时间/频率错配，必须先得到新的修订标识。
                if let (Some(old), Some(new)) = (&existing.notification, &entry.notification) {
                    if old.revision == new.revision && (plan_changed || old != new) {
                        return Err(crate::locale::tr(
                            "提醒计划已变化，请生成新的通知规则修订后再保存",
                            "The reminder schedule changed. Refresh the rule before saving.",
                        )
                        .into());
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
                index
            }
            None if expected.is_some() => {
                return Err(crate::locale::tr(
                    "条目已被删除，未重新创建旧记录",
                    "This entry was deleted. It was not recreated.",
                )
                .into())
            }
            None => {
                self.entries.push(entry);
                self.entries.len() - 1
            }
        };
        self.cleanup_occurrences();
        if self.near_isle_entry_id.as_deref() == Some(id.as_str())
            && self.entries[index].archived == Some(true)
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
        let entries_by_id: HashMap<&str, &Entry> = self
            .entries
            .iter()
            .map(|entry| (entry.id.as_str(), entry))
            .collect();
        self.reminder_state.occurrences.retain(|occurrence| {
            match entries_by_id.get(occurrence.entry_id.as_str()) {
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
            .ok_or_else(|| {
                crate::locale::tr(
                    "条目已被删除，提醒动作已取消",
                    "The entry was deleted. Reminder action canceled.",
                )
                .to_string()
            })?;
        if entry.updated_at != expected_updated_at {
            return Err(crate::locale::tr(
                "条目已在另一窗口变化，请刷新后重试提醒操作",
                "Another window changed this entry. Refresh and retry.",
            )
            .into());
        }
        let index = self
            .reminder_state
            .occurrences
            .iter()
            .position(|occurrence| occurrence.id == occurrence_id)
            .ok_or_else(|| {
                crate::locale::tr(
                    "提醒发生记录不存在或已被清理",
                    "This reminder no longer exists.",
                )
                .to_string()
            })?;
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
            return Err(crate::locale::tr(
                "已完成的提醒不能稍后重开",
                "Completed reminders cannot be snoozed.",
            )
            .into());
        }
        if until < occurrence.planned_at {
            return Err(crate::locale::tr(
                "稍后时间不能早于原计划时间",
                "Choose a time after the original reminder.",
            )
            .into());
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
            return Err(crate::locale::tr(
                "已完成的提醒不能重试",
                "Completed reminders cannot be retried.",
            )
            .into());
        }
        if occurrence.delivery == crate::reminders::DeliveryStatus::NeedsConfirmation {
            // 保持原请求标识，交由调度器重新检查系统记录。
            return Ok(false);
        }
        if occurrence.delivery != crate::reminders::DeliveryStatus::Failed {
            return Err(crate::locale::tr(
                "只有明确失败的提醒可以重试",
                "Only failed reminders can be retried.",
            )
            .into());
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
            return Err(crate::locale::tr(
                "提醒已完成或已取消投递，旧通知动作已失效",
                "This reminder was completed or canceled.",
            )
            .into());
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
            .ok_or_else(|| {
                crate::locale::tr(
                    "条目已被删除，提醒动作已取消",
                    "The entry was deleted. Reminder action canceled.",
                )
                .to_string()
            })?;
        if entry.archived == Some(true) {
            return Err(crate::locale::tr(
                "条目已归档，提醒动作已取消",
                "The entry was archived. Reminder action canceled.",
            )
            .into());
        }
        let rule = entry.notification.as_ref().ok_or_else(|| {
            crate::locale::tr(
                "条目已停用提醒，提醒动作已取消",
                "Reminders are disabled for this entry.",
            )
            .to_string()
        })?;
        if rule.revision != revision {
            return Err(crate::locale::tr(
                "通知规则已更新，旧提醒动作已失效",
                "This notification is out of date.",
            )
            .into());
        }
        let index = self
            .reminder_state
            .occurrences
            .iter()
            .position(|occurrence| occurrence.id == occurrence_id)
            .ok_or_else(|| {
                crate::locale::tr(
                    "提醒发生记录不存在或已被清理",
                    "This reminder no longer exists.",
                )
                .to_string()
            })?;
        let occurrence = &self.reminder_state.occurrences[index];
        if occurrence.entry_id != entry_id {
            return Err("提醒发生记录与条目不一致".into());
        }
        if occurrence.revision != revision {
            return Err(crate::locale::tr(
                "通知规则已更新，旧提醒动作已失效",
                "This notification is out of date.",
            )
            .into());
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

    fn create_group(&mut self, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.contains('\0') {
            return Err(
                crate::locale::tr("请填写有效的分组名称", "Enter a valid group name.").into(),
            );
        }
        let name_key = name.to_lowercase();
        if self
            .groups
            .iter()
            .any(|group| group.name.to_lowercase() == name_key)
        {
            return Err(
                crate::locale::tr("分组名称已存在", "This group name is already in use.").into(),
            );
        }
        self.groups.push(EntryGroup {
            id: self.new_group_id(),
            name: name.to_string(),
        });
        Ok(())
    }

    fn rename_group(&mut self, id: &str, name: &str, expected_name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.contains('\0') {
            return Err(
                crate::locale::tr("请填写有效的分组名称", "Enter a valid group name.").into(),
            );
        }
        let index = self
            .groups
            .iter()
            .position(|group| group.id == id)
            .ok_or_else(|| {
                crate::locale::tr(
                    "分组不存在，可能已在另一窗口删除",
                    "This group no longer exists.",
                )
                .to_string()
            })?;
        if self.groups[index].name != expected_name {
            return Err(crate::locale::tr(
                "分组已在另一窗口变化，请刷新后重试",
                "Another window changed this group. Refresh and retry.",
            )
            .into());
        }
        let name_key = name.to_lowercase();
        let duplicate = self
            .groups
            .iter()
            .enumerate()
            .any(|(other, group)| other != index && group.name.to_lowercase() == name_key);
        if duplicate {
            return Err(
                crate::locale::tr("分组名称已存在", "This group name is already in use.").into(),
            );
        }
        self.groups[index].name = name.to_string();
        Ok(())
    }

    fn delete_group(&mut self, id: &str, expected_name: &str) -> Result<(), String> {
        let index = self
            .groups
            .iter()
            .position(|group| group.id == id)
            .ok_or_else(|| {
                crate::locale::tr(
                    "分组不存在，可能已在另一窗口删除",
                    "This group no longer exists.",
                )
                .to_string()
            })?;
        if self.groups[index].name != expected_name {
            return Err(crate::locale::tr(
                "分组已在另一窗口变化，请刷新后重试",
                "Another window changed this group. Refresh and retry.",
            )
            .into());
        }
        self.groups.remove(index);
        // 分组删除只解除引用，不删除条目或通知；批量推进时间戳让旧草稿全部失效。
        let now = Utc::now();
        for entry in &mut self.entries {
            if entry.group_id.as_deref() == Some(id) {
                entry.group_id = None;
                entry.updated_at = next_updated_at(&entry.updated_at, now);
            }
        }
        Ok(())
    }

    fn new_group_id(&self) -> String {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        loop {
            let id = format!(
                "group:{}:{}:{}",
                std::process::id(),
                Utc::now().timestamp_millis(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            );
            if !self.groups.iter().any(|group| group.id == id) {
                return id;
            }
        }
    }

    fn into_snapshot(self) -> EntrySnapshot {
        EntrySnapshot {
            entries: self.entries,
            groups: self.groups,
            near_isle_entry_id: self.near_isle_entry_id,
            reminder_state: self.reminder_state,
        }
    }

    // 主列表只需要条目（含 updatedAt 乐观锁版本）、分组与近屿，不携带可能很长的提醒历史。
    fn into_list_projection(self) -> EntryListSnapshot {
        EntryListSnapshot {
            schema_version: self.schema_version,
            entries: self.entries,
            groups: self.groups,
            near_isle_entry_id: self.near_isle_entry_id,
        }
    }
}

// 乐观锁按条目比较，时间戳须超过当前条目的版本，即使旧时间戳晚于系统时钟。
fn next_updated_at(current: &str, now: DateTime<Utc>) -> String {
    DateTime::parse_from_rfc3339(current)
        .ok()
        .and_then(|previous| DateTime::from_timestamp_millis(previous.timestamp_millis() + 1))
        .map_or(now, |previous| previous.max(now))
        .to_rfc3339_opts(SecondsFormat::Millis, true)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntrySnapshot {
    pub(crate) entries: Vec<Entry>,
    // 始终返回数组；旧文件没有分组时为空列表
    pub(crate) groups: Vec<EntryGroup>,
    pub(crate) near_isle_entry_id: Option<String>,
    pub(crate) reminder_state: ReminderState,
}

// entry_list 的轻量投影：保留数据版本和每个条目的 updatedAt（OCC 令牌），
// 但不复制 reminderState，避免列表刷新随提醒历史增长而变慢。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryListSnapshot {
    pub(crate) schema_version: u32,
    pub(crate) entries: Vec<Entry>,
    pub(crate) groups: Vec<EntryGroup>,
    pub(crate) near_isle_entry_id: Option<String>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub enum EntryAction {
    Archive,
    Restore,
    Delete,
}

// 只保留最近一次操作，撤销令牌不携带数据，前端不能伪造发生记录。
struct EntryUndo {
    token: String,
    original: Entry,
    position: usize,
    after: Option<Entry>,
    featured: bool,
    occurrences: Vec<Occurrence>,
}

fn undo_conflict() -> String {
    crate::locale::tr(
        "条目或关联数据已变化，无法执行此操作",
        "The entry or related data changed. This action cannot be applied.",
    )
    .into()
}

impl Store {
    fn change_entry_state(
        &mut self,
        id: &str,
        expected: &str,
        action: EntryAction,
        token: String,
    ) -> Result<EntryUndo, String> {
        let position = self
            .entries
            .iter()
            .position(|e| e.id == id && e.updated_at == expected)
            .ok_or_else(undo_conflict)?;
        let original = self.entries[position].clone();
        let featured = self.near_isle_entry_id.as_deref() == Some(id);
        let occurrences = self
            .reminder_state
            .occurrences
            .iter()
            .filter(|o| o.entry_id == id)
            .cloned()
            .collect();
        let after = match action {
            EntryAction::Delete => {
                self.delete_entry(id);
                None
            }
            EntryAction::Archive | EntryAction::Restore => {
                let mut next = original.clone();
                let archived = matches!(action, EntryAction::Archive);
                if archived == (original.archived == Some(true)) {
                    return Err(undo_conflict());
                }
                next.archived = Some(archived);
                next.updated_at = Utc::now().to_rfc3339();
                self.upsert(next, Some(expected), None)?;
                Some(self.entries[position].clone())
            }
        };
        Ok(EntryUndo {
            token,
            original,
            position,
            after,
            featured,
            occurrences,
        })
    }

    fn undo_entry_state(&mut self, undo: &EntryUndo) -> Result<(), String> {
        let id = &undo.original.id;
        let current = self.entries.iter().find(|e| &e.id == id);
        if current != undo.after.as_ref()
            || (undo.featured && self.near_isle_entry_id.is_some())
            || self.near_isle_entry_id.as_ref() == Some(id)
            || self
                .reminder_state
                .occurrences
                .iter()
                .any(|o| &o.entry_id == id)
            || undo
                .original
                .group_id
                .as_ref()
                .is_some_and(|group| !self.groups.iter().any(|g| &g.id == group))
        {
            return Err(undo_conflict());
        }
        let mut restored = undo.original.clone();
        restored.updated_at = Utc::now().to_rfc3339();
        if let Some(slot) = self.entries.iter_mut().find(|e| &e.id == id) {
            *slot = restored;
        } else {
            self.entries
                .insert(undo.position.min(self.entries.len()), restored);
        }
        if undo.featured {
            self.near_isle_entry_id = Some(id.clone());
        }
        self.reminder_state
            .occurrences
            .extend_from_slice(&undo.occurrences);
        Ok(())
    }
}

#[derive(Clone)]
pub struct EntryStore(
    pub(crate) Arc<DataFile<Store>>,
    Arc<Mutex<Option<EntryUndo>>>,
);

impl EntryStore {
    pub(crate) fn change_state(
        &self,
        id: &str,
        expected: &str,
        action: EntryAction,
        token: String,
    ) -> Result<(), String> {
        let mut slot = self.1.lock().map_err(|_| undo_conflict())?;
        let mut captured = None;
        self.0.change(|store| {
            captured = Some(store.change_entry_state(id, expected, action, token)?);
            Ok(())
        })?;
        *slot = captured;
        Ok(())
    }

    pub(crate) fn undo_state(&self, token: &str) -> Result<(), String> {
        let mut slot = self.1.lock().map_err(|_| undo_conflict())?;
        let undo = slot
            .as_ref()
            .filter(|undo| undo.token == token)
            .ok_or_else(undo_conflict)?;
        self.0.change(|store| store.undo_entry_state(undo))?;
        *slot = None;
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg(any(target_os = "macos", test))]
pub(crate) enum NativeAction {
    Open,
    Complete,
    Snooze(DateTime<Utc>),
}

impl EntryStore {
    pub(crate) fn new(path: std::path::PathBuf) -> Self {
        Self(Arc::new(DataFile::new(path)), Arc::default())
    }

    pub fn list(&self) -> Result<EntrySnapshot, String> {
        self.0.read().map(Store::into_snapshot)
    }

    pub fn list_entries(&self) -> Result<EntryListSnapshot, String> {
        self.0.read().map(Store::into_list_projection)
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

    pub fn group_create(&self, name: &str) -> Result<(), String> {
        self.0.change(|store| store.create_group(name))
    }

    pub fn group_rename(&self, id: &str, name: &str, expected_name: &str) -> Result<(), String> {
        self.0
            .change(|store| store.rename_group(id, name, expected_name))
    }

    pub fn group_delete(&self, id: &str, expected_name: &str) -> Result<(), String> {
        self.0.change(|store| store.delete_group(id, expected_name))
    }
}

pub fn init(app: &AppHandle) -> tauri::Result<()> {
    let path = app.path().app_data_dir()?.join(ENTRIES_FILE);
    app.manage(EntryStore::new(path));
    Ok(())
}

// The commands below run their reads and writes on the blocking pool; each
// transaction still owns the file lock and re-validates its optimistic token.
#[tauri::command]
pub async fn entry_list(app: AppHandle) -> Result<EntryListSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<EntryStore>().list_entries())
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn entry_save(
    app: AppHandle,
    mutation_id: Option<String>,
    entry: Entry,
    expected_updated_at: Option<String>,
    near_isle: Option<bool>,
) -> Result<(), String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if entry.name.trim().is_empty()
            || !matches!(
                entry.entry_type.as_str(),
                "countdown" | "elapsed" | "reminder"
            )
        {
            return Err("请填写名称并选择有效类型".into());
        }
        handle
            .state::<EntryStore>()
            .0
            .change(|store| store.upsert(entry, expected_updated_at.as_deref(), near_isle))
    })
    .await
    .map_err(|error| error.to_string())??;
    notify_changed(&app, mutation_id.as_deref());
    Ok(())
}

#[tauri::command]
pub async fn entry_change_state(
    app: AppHandle,
    mutation_id: String,
    id: String,
    expected_updated_at: String,
    action: EntryAction,
) -> Result<(), String> {
    let handle = app.clone();
    let token = mutation_id.clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle
            .state::<EntryStore>()
            .change_state(&id, &expected_updated_at, action, token)
    })
    .await
    .map_err(|error| error.to_string())??;
    notify_changed(&app, Some(&mutation_id));
    Ok(())
}

#[tauri::command]
pub async fn entry_undo_state(
    app: AppHandle,
    mutation_id: String,
    token: String,
) -> Result<(), String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || handle.state::<EntryStore>().undo_state(&token))
        .await
        .map_err(|error| error.to_string())??;
    notify_changed(&app, Some(&mutation_id));
    Ok(())
}

#[tauri::command]
pub async fn entry_set_near_isle(
    app: AppHandle,
    mutation_id: Option<String>,
    id: Option<String>,
) -> Result<(), String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle
            .state::<EntryStore>()
            .0
            .change(|store| store.set_near_isle(id))
    })
    .await
    .map_err(|error| error.to_string())??;
    notify_changed(&app, mutation_id.as_deref());
    Ok(())
}

#[tauri::command]
pub async fn group_create(
    app: AppHandle,
    mutation_id: Option<String>,
    name: String,
) -> Result<(), String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || handle.state::<EntryStore>().group_create(&name))
        .await
        .map_err(|error| error.to_string())??;
    notify_changed(&app, mutation_id.as_deref());
    Ok(())
}

#[tauri::command]
pub async fn group_rename(
    app: AppHandle,
    mutation_id: Option<String>,
    id: String,
    name: String,
    expected_name: String,
) -> Result<(), String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle
            .state::<EntryStore>()
            .group_rename(&id, &name, &expected_name)
    })
    .await
    .map_err(|error| error.to_string())??;
    notify_changed(&app, mutation_id.as_deref());
    Ok(())
}

#[tauri::command]
pub async fn group_delete(
    app: AppHandle,
    mutation_id: Option<String>,
    id: String,
    expected_name: String,
) -> Result<(), String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle
            .state::<EntryStore>()
            .group_delete(&id, &expected_name)
    })
    .await
    .map_err(|error| error.to_string())??;
    notify_changed(&app, mutation_id.as_deref());
    Ok(())
}

fn notify_changed(app: &AppHandle, mutation_id: Option<&str>) {
    let _ = app.emit("entries-changed", mutation_id);
}

#[tauri::command]
pub async fn entry_reorder(
    app: AppHandle,
    mutation_id: Option<String>,
    ids: Vec<String>,
    reset: Option<bool>,
) -> Result<(), String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle.state::<EntryStore>().0.change(|store| {
            let active: std::collections::HashSet<_> = store
                .entries
                .iter()
                .filter(|e| e.archived != Some(true))
                .map(|e| e.id.as_str())
                .collect();
            let requested: std::collections::HashSet<_> = ids.iter().map(String::as_str).collect();
            if requested != active || ids.len() != active.len() {
                return Err("条目已变化，请刷新完整列表后重新排序".into());
            }
            let order: HashMap<&str, usize> = ids
                .iter()
                .enumerate()
                .map(|(index, id)| (id.as_str(), index))
                .collect();
            for entry in &mut store.entries {
                if let Some(index) = order.get(entry.id.as_str()) {
                    entry.sort_index = if reset.unwrap_or(false) {
                        None
                    } else {
                        Some(*index as i64)
                    };
                }
            }
            Ok(())
        })
    })
    .await
    .map_err(|error| error.to_string())??;
    notify_changed(&app, mutation_id.as_deref());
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
            group_id: None,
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
            settings: None,
            near_isle_entry_id: None,
            entries: vec![entry],
            groups: Vec::new(),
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
    fn preview_reads_v3_without_migrating_then_regular_read_preserves_verbatim_source() {
        let fixture = Fixture::new();
        let path = fixture.path(ENTRIES_FILE);
        let raw = br#"{"schema_version":3,"reminderState":{"occurrences":[]},"entries":[]}"#;
        std::fs::write(&path, raw).unwrap();
        fixture
            .file()
            .inspect(|store| {
                assert_eq!(store.schema_version, SCHEMA_VERSION);
                Ok(())
            })
            .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), raw);
        assert!(!fixture.path(V3_BACKUP).exists());
        assert_eq!(
            fixture.file().read().unwrap().schema_version,
            SCHEMA_VERSION
        );
        assert_eq!(std::fs::read(fixture.path(V3_BACKUP)).unwrap(), raw);
    }

    #[test]
    fn new_files_are_written_with_current_schema_and_required_reminder_state() {
        let fixture = Fixture::new();
        let data = fixture.file();
        data.change(|store| {
            store.entries.push(reminder_entry());
            Ok(())
        })
        .unwrap();
        let raw: serde_json::Value =
            serde_json::from_slice(&fs::read(fixture.path(ENTRIES_FILE)).unwrap()).unwrap();
        assert_eq!(raw["schema_version"], SCHEMA_VERSION);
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
        assert_eq!(store.schema_version, SCHEMA_VERSION);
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
            v2_document().replace("schema_version\":2", "schema_version\":5"),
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
    fn store_accepts_legacy_repeat_spellings_and_optional_rules() {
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
            settings: None,
            near_isle_entry_id: None,
            entries: vec![reminder_entry()],
            groups: Vec::new(),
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
    fn undo_preserves_processed_and_snoozed_occurrences_and_feature() {
        for delete in [false, true] {
            let mut store = fixture_store(
                reminder_entry(),
                occurrence("r", "rev-1", "2026-10-20T09:00:00Z"),
            );
            store.near_isle_entry_id = Some("r".into());
            store.reminder_state.occurrences[0].status = OccurrenceStatus::Completed;
            let mut snoozed = occurrence("r", "rev-1", "2026-10-21T09:00:00Z");
            snoozed.effective_at = instant("2026-10-21T09:30:00Z");
            let mut delivered = occurrence("r", "rev-1", "2026-10-22T09:00:00Z");
            delivered.delivery = DeliveryStatus::Submitted;
            store
                .reminder_state
                .occurrences
                .extend([snoozed, delivered]);
            let before = store.reminder_state.clone();
            let action = if delete {
                EntryAction::Delete
            } else {
                EntryAction::Archive
            };
            assert!(store
                .change_entry_state("r", "stale", action, "old".into())
                .is_err());
            let undo = store
                .change_entry_state("r", "u1", action, "token".into())
                .unwrap();
            store.validate().unwrap();
            assert!(store.reminder_state.occurrences.is_empty());
            store.near_isle_entry_id = Some("another".into());
            assert!(store.undo_entry_state(&undo).is_err());
            store.near_isle_entry_id = None;
            store.undo_entry_state(&undo).unwrap();
            assert_ne!(store.entries[0].updated_at, "u1");
            assert_eq!(store.entries[0].notification, reminder_entry().notification);
            assert_eq!(store.reminder_state, before);
            assert_eq!(store.near_isle_entry_id.as_deref(), Some("r"));
            store.validate().unwrap();
        }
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
        let snapshot = serde_json::to_value(store.into_snapshot()).unwrap();
        assert_eq!(snapshot["reminderState"]["occurrences"][0]["entryId"], "r");
        assert_eq!(
            snapshot["reminderState"]["occurrences"][0]["status"],
            "pending"
        );
    }

    #[test]
    fn entry_list_projection_keeps_versions_without_reminder_history() {
        let store = fixture_store(
            reminder_entry(),
            occurrence("r", "rev-1", "2026-10-20T09:00:00Z"),
        );
        let value = serde_json::to_value(store.into_list_projection()).unwrap();
        assert_eq!(value["schemaVersion"], SCHEMA_VERSION);
        assert!(value.get("reminderState").is_none());
        assert_eq!(value["entries"][0]["id"], "r");
        assert_eq!(value["entries"][0]["updatedAt"], "u1");
        assert_eq!(value["groups"], serde_json::json!([]));
    }

    #[test]
    fn current_documents_parse_directly_while_legacy_versions_still_supply_backups() {
        let current = br#"{"schema_version":4,"reminderState":{"pausedUntil":null,"occurrences":[]},"entries":[]}"#;
        match Store::parse(current) {
            Ok(Parsed::Current(store)) => assert_eq!(store.schema_version, SCHEMA_VERSION),
            _ => panic!("当前版本应直接解析"),
        }

        let v3 = br#"{"schema_version":3,"reminderState":{"occurrences":[]},"entries":[]}"#;
        match Store::parse(v3) {
            Ok(Parsed::Migrated(store, backup)) => {
                assert_eq!(store.schema_version, SCHEMA_VERSION);
                assert_eq!(backup, V3_BACKUP);
            }
            _ => panic!("版本 3 应进入迁移"),
        }

        match Store::parse(v2_document().as_bytes()) {
            Ok(Parsed::Migrated(store, backup)) => {
                assert_eq!(store.schema_version, SCHEMA_VERSION);
                assert_eq!(backup, V2_BACKUP);
            }
            _ => panic!("版本 2 应进入迁移"),
        }

        let v3_with_settings =
            br#"{"schema_version":3,"settings":{},"reminderState":{"occurrences":[]},"entries":[]}"#;
        assert!(matches!(
            Store::parse(v3_with_settings),
            Err(ParseError::Migration(_))
        ));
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
        let store = EntryStore::new(fixture.path(ENTRIES_FILE));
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
            r##"{"schema_version":4,"reminderState":{"pausedUntil":null,"occurrences":[]},"entries":[{"id":"a","name":"日期","entryType":"countdown","date":"2026-09-01","pinned":false,"createdAt":"old","updatedAt":"new"}]}"##,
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
        let json = r##"{"schema_version":4,"reminderState":{"pausedUntil":null,"occurrences":[]},"entries":[{"id":"a","name":"下班","entryType":"countdown","date":"2026-09-01","time":"17:00","repeat":"daily","pinned":false,"createdAt":"old","updatedAt":"new"}]}"##;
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

        let workday_without_time: Store = serde_json::from_str(
            &json
                .replace(",\"time\":\"17:00\"", "")
                .replace("\"daily\"", "\"workday\""),
        )
        .unwrap();
        assert!(workday_without_time.validate().is_err());

        for rule in ["weekly", "monthly", "yearly"] {
            let date_only: Store = serde_json::from_str(
                &json
                    .replace(",\"time\":\"17:00\"", "")
                    .replace("\"daily\"", &format!("\"{rule}\"")),
            )
            .unwrap();
            assert!(date_only.validate().is_ok(), "rule {rule} should validate");
        }
    }

    #[test]
    fn near_isle_is_single_and_clears_when_archived_or_deleted() {
        let mut store: Store = serde_json::from_str(
            r##"{"schema_version":4,"reminderState":{"pausedUntil":null,"occurrences":[]},"entries":[{"id":"a","name":"日期 A","entryType":"countdown","date":"2026-09-01","pinned":false,"createdAt":"old","updatedAt":"a"},{"id":"b","name":"日期 B","entryType":"elapsed","date":"2026-08-01","pinned":false,"createdAt":"old","updatedAt":"b"}]}"##,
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

    #[test]
    fn files_without_groups_load_and_snapshot_always_returns_a_groups_array() {
        let fixture = Fixture::new();
        let raw = r##"{"schema_version":4,"reminderState":{"pausedUntil":null,"occurrences":[]},"entries":[{"id":"a","name":"日期","entryType":"countdown","date":"2026-09-01","pinned":false,"createdAt":"old","updatedAt":"new"}]}"##;
        fs::write(fixture.path(ENTRIES_FILE), raw).unwrap();

        let store = fixture.file().read().unwrap();
        assert!(store.groups.is_empty());
        assert_eq!(store.entries[0].group_id, None);
        let mut edit = store.entries[0].clone();
        let snapshot = serde_json::to_value(store.into_snapshot()).unwrap();
        assert_eq!(snapshot["groups"], serde_json::json!([]));
        assert!(snapshot["entries"][0].get("groupId").is_none());
        // 纯读取不改写当前版本的文件。
        assert_eq!(fs::read_to_string(fixture.path(ENTRIES_FILE)).unwrap(), raw);

        edit.name = "更名".into();
        fixture
            .file()
            .change(|store| store.upsert(edit, Some("new"), None))
            .unwrap();
        let updated = fixture.file().read().unwrap();
        assert_eq!(updated.schema_version, SCHEMA_VERSION);
        assert_eq!(updated.entries[0].name, "更名");
        assert!(updated.groups.is_empty());
    }

    #[test]
    fn group_crud_trims_names_and_rejects_blank_or_case_insensitive_duplicates() {
        let mut store = Store::default();
        store.create_group(" 工作 ").unwrap();
        let id = store.groups[0].id.clone();
        assert_eq!(store.groups[0].name, "工作");
        assert!(!id.trim().is_empty());
        assert!(store.create_group("工作").is_err());
        assert!(store.create_group("  WORK  ").is_ok());
        assert!(store.create_group("work").is_err());
        assert!(store.create_group("   ").is_err());
        assert!(store.create_group("a\0b").is_err());

        assert!(store.rename_group(&id, " 个人 ", "工作").is_ok());
        assert_eq!(store.groups[0].name, "个人");
        assert!(store.rename_group(&id, "work", "个人").is_err());
        assert!(store.rename_group(&id, "  ", "个人").is_err());
        // expectedName 是乐观锁：旧名称不能再改名。
        assert!(store.rename_group(&id, "新名字", "旧名字").is_err());
        assert_eq!(store.groups[0].name, "个人");
        assert!(store.rename_group("missing", "另一个", "不存在").is_err());
        assert!(store.delete_group(&id, "旧名字").is_err());
        assert_eq!(store.groups.len(), 2);
        assert!(store.validate().is_ok());

        store.delete_group(&id, "个人").unwrap();
        assert_eq!(store.groups.len(), 1);
        assert!(store.delete_group(&id, "个人").is_err());
        assert!(store.validate().is_ok());
    }

    #[test]
    fn group_validation_rejects_invalid_names_ids_and_dangling_references() {
        let group = EntryGroup {
            id: "g1".into(),
            name: "工作".into(),
        };
        let mut entry = reminder_entry();
        entry.group_id = Some("g1".into());
        let base = Store {
            groups: vec![group.clone()],
            entries: vec![entry],
            ..Store::default()
        };
        assert!(base.validate().is_ok());

        let mut dangling = base.clone();
        dangling.entries[0].group_id = Some("missing".into());
        assert!(dangling.validate().is_err());

        let mut blank_id = base.clone();
        blank_id.groups[0].id = " ".into();
        assert!(blank_id.validate().is_err());

        let mut duplicate_id = base.clone();
        duplicate_id.groups.push(EntryGroup {
            id: "g1".into(),
            name: "个人".into(),
        });
        assert!(duplicate_id.validate().is_err());

        let mut duplicate_name = base.clone();
        duplicate_name.groups.push(EntryGroup {
            id: "g2".into(),
            name: "工作".into(),
        });
        assert!(duplicate_name.validate().is_err());

        let mut duplicate_case = base.clone();
        duplicate_case.groups[0].name = "work".into();
        duplicate_case.groups.push(EntryGroup {
            id: "g2".into(),
            name: "WORK".into(),
        });
        assert!(duplicate_case.validate().is_err());

        let mut blank_name = base.clone();
        blank_name.groups[0].name = "  ".into();
        assert!(blank_name.validate().is_err());

        let mut untrimmed = base.clone();
        untrimmed.groups[0].name = " 工作 ".into();
        assert!(untrimmed.validate().is_err());
    }

    #[test]
    fn deleting_a_group_clears_active_and_archived_entries_and_advances_timestamps() {
        let group = EntryGroup {
            id: "g1".into(),
            name: "工作".into(),
        };
        let mut active = reminder_entry();
        active.group_id = Some("g1".into());
        active.updated_at = "2999-01-01T00:00:00Z".into();
        let stale = active.clone();
        let notification = active.notification.clone();

        let mut archived = Entry {
            id: "archived".into(),
            name: "归档条目".into(),
            archived: Some(true),
            group_id: Some("g1".into()),
            updated_at: "2999-01-01T00:00:00Z".into(),
            ..reminder_entry()
        };
        archived.notification = None;

        let mut untouched = reminder_entry();
        untouched.id = "other".into();
        untouched.name = "未分组".into();
        untouched.updated_at = "keep".into();

        let mut store = Store {
            groups: vec![group],
            entries: vec![active, archived, untouched],
            ..Store::default()
        };
        store
            .record_occurrence(occurrence("r", "rev-1", "2026-10-20T09:00:00Z"))
            .unwrap();

        store.delete_group("g1", "工作").unwrap();
        assert!(store.groups.is_empty());
        assert_eq!(store.entries[0].group_id, None);
        assert_eq!(store.entries[1].group_id, None);
        assert_eq!(store.entries[2].group_id, None);
        assert_eq!(store.entries[1].archived, Some(true));
        assert_eq!(store.entries[0].notification, notification);
        assert_eq!(store.entries[1].notification, None);
        assert_eq!(store.entries[2].updated_at, "keep");
        // 删除分组不清理提醒状态，仍属于条目的通知规则与发生记录保持有效。
        assert_eq!(store.reminder_state.occurrences.len(), 1);
        assert!(store.validate().is_ok());

        let first: DateTime<Utc> = DateTime::parse_from_rfc3339(&store.entries[0].updated_at)
            .unwrap()
            .into();
        let second: DateTime<Utc> = DateTime::parse_from_rfc3339(&store.entries[1].updated_at)
            .unwrap()
            .into();
        assert!(first > instant("2999-01-01T00:00:00Z"));
        assert!(second > instant("2999-01-01T00:00:00Z"));
        assert_eq!(store.entries[0].updated_at.len(), 24);
        assert!(store.entries[0].updated_at.ends_with(".001Z"));
        assert!(store.entries[1].updated_at.ends_with(".001Z"));
        assert!(store
            .upsert(stale, Some("2999-01-01T00:00:00Z"), None)
            .is_err());
    }

    #[test]
    fn group_store_operations_use_one_transaction_and_keep_stale_names_unwritten() {
        let fixture = Fixture::new();
        let path = fixture.path(ENTRIES_FILE);
        let store = EntryStore::new(path.clone());
        store.group_create(" 工作 ").unwrap();

        let created = store.list().unwrap();
        assert_eq!(created.groups.len(), 1);
        assert_eq!(created.groups[0].name, "工作");
        let id = created.groups[0].id.clone();

        let before = fs::read(&path).unwrap();
        assert!(store.group_rename(&id, "个人", "旧名字").is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(store.group_create("工作").is_err());
        assert_eq!(fs::read(&path).unwrap(), before);

        store.group_rename(&id, " 个人 ", "工作").unwrap();
        let renamed = store.list().unwrap();
        assert_eq!(renamed.groups[0].name, "个人");

        // 挂到分组上的条目通过同一个文件事务解除引用，通知规则保持不变。
        store
            .0
            .change(|data| {
                let mut entry = reminder_entry();
                entry.group_id = Some(id.clone());
                data.entries.push(entry);
                Ok(())
            })
            .unwrap();
        let before = fs::read(&path).unwrap();
        assert!(store.group_delete(&id, "工作").is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        assert!(store.group_delete(&id, "不存在").is_err());
        assert_eq!(fs::read(&path).unwrap(), before);

        store.group_delete(&id, "个人").unwrap();
        let snapshot = store.list().unwrap();
        assert!(snapshot.groups.is_empty());
        assert_eq!(snapshot.entries[0].group_id, None);
        assert!(snapshot.entries[0].notification.is_some());
        let raw: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(raw.get("groups").is_none());
    }
}
