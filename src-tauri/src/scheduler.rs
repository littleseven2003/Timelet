use std::collections::{HashMap, HashSet};

use chrono::{DateTime, TimeDelta, TimeZone, Utc};

use crate::{
    reminders::{
        calculate_schedule, DeliveryStatus, Occurrence, OccurrenceStatus, ReminderState,
        SUMMARY_PREFIX,
    },
    storage::{Entry, EntryStore},
};

// 事件驱动调度只在活动窗口内补发“刚跨过”的提醒；窗口外的旧记录不补发。
const ACTIVE_CROSSING_SECONDS: i64 = 10;
const SENDS_PER_TICK: usize = 3;
const RETRY_SECONDS: i64 = 30;
const DUE_BACKLOG_DELAY_SECONDS: i64 = 1;
const OWNED_PREFIX: &str = "timelet:";

pub(crate) trait NotificationAdapter {
    fn snapshot(&self) -> Result<SystemNotifications, String>;
    fn submit(&self, request: &SystemRequest) -> SubmitResult;
    fn withdraw(&self, ids: &[String]);
}

#[derive(Default)]
pub(crate) struct SystemNotifications {
    pub pending: Vec<String>,
    pub delivered: Vec<String>,
}

impl SystemNotifications {
    fn ids(&self) -> impl Iterator<Item = &str> {
        self.pending
            .iter()
            .chain(&self.delivered)
            .map(String::as_str)
    }
}

pub(crate) enum SystemRequest {
    Reminder {
        id: String,
        occurrence_id: String,
        entry_id: String,
        revision: String,
        title: String,
    },
    Summary {
        id: String,
        count: usize,
    },
}

pub(crate) enum SubmitResult {
    Accepted,
    Failed(String),
    Uncertain(String),
}

pub(crate) struct Scheduler {
    previous_tick: Option<DateTime<Utc>>,
    armed_deadline: Option<DateTime<Utc>>,
    // 首次运行或系统提交状态未知时才查询通知中心，避免空闲时反复 IPC。
    snapshot_due: bool,
    snapshot_not_before: Option<DateTime<Utc>>,
    // 本进程已提交但尚未确认撤销的系统标识；用于无快照时清理归档/完成的通知。
    tracked: HashSet<String>,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self {
            previous_tick: None,
            armed_deadline: None,
            snapshot_due: true,
            snapshot_not_before: None,
            tracked: HashSet::new(),
        }
    }
}

pub(crate) struct TickOutcome {
    pub(crate) changed: bool,
    pub(crate) wake_at: Option<DateTime<Utc>>,
}

struct Submission {
    id: String,
    occurrences: HashMap<String, DateTime<Utc>>,
    request: SystemRequest,
}

impl Submission {
    fn matches(&self, occurrence: &Occurrence) -> bool {
        occurrence.submission_id.as_deref() == Some(&self.id)
            && occurrence.delivery == DeliveryStatus::Submitting
            && self.occurrences.get(&occurrence.id) == Some(&occurrence.effective_at)
    }
}

impl Scheduler {
    pub(crate) fn clock_changed(&mut self) {
        self.previous_tick = None;
        self.armed_deadline = None;
        self.snapshot_not_before = None;
    }

    pub(crate) fn invalidate_receipts(&mut self) {
        self.snapshot_due = true;
    }

    pub(crate) fn tick<Tz: TimeZone>(
        &mut self,
        store: &EntryStore,
        adapter: &impl NotificationAdapter,
        now: DateTime<Utc>,
        tz: &Tz,
    ) -> Result<TickOutcome, String> {
        // 仅在启动恢复或存在待确认提交时读取系统通知快照。
        let requested_snapshot = self.snapshot_due
            && self
                .snapshot_not_before
                .is_none_or(|retry_at| now >= retry_at);
        let mut snapshot_failed = false;
        let system = if requested_snapshot {
            self.snapshot_not_before = Some(now + TimeDelta::seconds(RETRY_SECONDS));
            match adapter.snapshot() {
                Ok(system) => {
                    self.tracked = system
                        .ids()
                        .filter(|id| owned_system_id(id))
                        .map(str::to_owned)
                        .collect();
                    Some(system)
                }
                Err(_) => {
                    snapshot_failed = true;
                    None
                }
            }
        } else {
            None
        };
        // 长时间正常睡眠后，只把此前实际预约过的边界当作主动跨越。
        let crossing = self
            .previous_tick
            .filter(|previous| {
                now >= *previous && now - *previous <= TimeDelta::seconds(ACTIVE_CROSSING_SECONDS)
            })
            .or_else(|| {
                self.armed_deadline
                    .filter(|deadline| {
                        now >= *deadline
                            && now - *deadline <= TimeDelta::seconds(ACTIVE_CROSSING_SECONDS)
                    })
                    .map(|deadline| deadline - TimeDelta::nanoseconds(1))
            });
        let tracked = &self.tracked;
        let (submissions, obsolete, prepared, paused, mut snapshot_due, mut wake_at) = store
            .transact_reminders(|entries, state| {
                let mut changed = reconcile(state, system.as_ref());
                let obsolete = obsolete_requests(state, tracked);
                let paused = is_paused(state, now);
                // claim 会把记录标为 Submitting；待确认只统计 claim 之前的未知状态。
                let snapshot_due = unresolved(state);
                let (materialized, next_plan) =
                    materialize(entries, state, now, crossing, tz, paused)?;
                changed |= materialized;
                let submissions = if paused {
                    Vec::new()
                } else {
                    claim(entries, state, now, crossing)
                };
                changed |= !submissions.is_empty();
                let wake_at = next_wake(state, now, next_plan, paused);
                Ok((
                    (
                        submissions,
                        obsolete,
                        changed,
                        paused,
                        snapshot_due,
                        wake_at,
                    ),
                    changed,
                ))
            })?;
        self.previous_tick = (!paused).then_some(now);
        self.armed_deadline = (!paused).then_some(wake_at).flatten();
        if !obsolete.is_empty() {
            adapter.withdraw(&obsolete);
            for id in &obsolete {
                self.tracked.remove(id);
            }
        }
        let mut changed = prepared;
        for mut submission in submissions {
            let snapshot = store.list()?;
            let state = &snapshot.reminder_state;
            let active = state
                .occurrences
                .iter()
                .filter(|occurrence| submission.matches(occurrence) && visible(occurrence))
                .count();
            if let SystemRequest::Summary { count, .. } = &mut submission.request {
                *count = active;
            }
            let paused = is_paused(state, now);
            let outcome = if active > 0 && !paused {
                Some(adapter.submit(&submission.request))
            } else {
                None
            };
            let (updated, keep) = store.transact_reminders(|_, state| {
                let mut updated = false;
                let mut keep = false;
                for occurrence in &mut state.occurrences {
                    if !submission.matches(occurrence) {
                        continue;
                    }
                    let (delivery, error) = match &outcome {
                        Some(SubmitResult::Accepted) => (DeliveryStatus::Submitted, None),
                        Some(SubmitResult::Failed(error)) => {
                            (DeliveryStatus::Failed, Some(error.clone()))
                        }
                        Some(SubmitResult::Uncertain(error)) => {
                            (DeliveryStatus::NeedsConfirmation, Some(error.clone()))
                        }
                        None => (DeliveryStatus::Pending, None),
                    };
                    keep |= visible(occurrence)
                        && matches!(
                            delivery,
                            DeliveryStatus::Submitted | DeliveryStatus::NeedsConfirmation
                        );
                    occurrence.delivery = delivery;
                    occurrence.last_error = error;
                    if outcome.is_none() {
                        occurrence.submission_id = None;
                    }
                    updated = true;
                }
                Ok(((updated, keep), updated))
            })?;
            match &outcome {
                Some(SubmitResult::Accepted) => {
                    if keep {
                        self.tracked.insert(submission.id.clone());
                    }
                }
                Some(SubmitResult::Uncertain(_)) => {
                    snapshot_due = true;
                    if keep {
                        self.tracked.insert(submission.id.clone());
                    }
                }
                Some(SubmitResult::Failed(_)) | None => {}
            }
            if !keep && outcome.is_some() {
                adapter.withdraw(std::slice::from_ref(&submission.id));
                self.tracked.remove(&submission.id);
            }
            changed |= updated;
        }
        if (requested_snapshot && snapshot_failed) || (self.snapshot_due && !requested_snapshot) {
            snapshot_due = true;
        }
        self.snapshot_due = snapshot_due;
        if snapshot_due {
            // 丢失回执或系统状态未知时稍后重新核对，而不是退回高频轮询。
            let confirm_at = self
                .snapshot_not_before
                .filter(|retry_at| *retry_at > now)
                .unwrap_or(now + TimeDelta::seconds(RETRY_SECONDS));
            self.snapshot_not_before = Some(confirm_at);
            wake_at = Some(wake_at.map_or(confirm_at, |wake| wake.min(confirm_at)));
        }
        Ok(TickOutcome { changed, wake_at })
    }
}

fn is_paused(state: &ReminderState, now: DateTime<Utc>) -> bool {
    state.paused_until.is_some_and(|until| until > now)
}

fn visible(occurrence: &Occurrence) -> bool {
    occurrence.status == OccurrenceStatus::Pending && !occurrence.delivery_suppressed
}

fn system_id(occurrence: &Occurrence) -> &str {
    occurrence
        .submission_id
        .as_deref()
        .unwrap_or(&occurrence.id)
}

fn owned_system_id(id: &str) -> bool {
    id.starts_with(OWNED_PREFIX) || id.starts_with(SUMMARY_PREFIX)
}

// 本进程记录中仍需要存在的系统请求。找不到的系统标识交由撤销清理。
fn unresolved(state: &ReminderState) -> bool {
    state.occurrences.iter().any(|occurrence| {
        visible(occurrence)
            && matches!(
                occurrence.delivery,
                DeliveryStatus::Submitting | DeliveryStatus::NeedsConfirmation
            )
    })
}

fn reconcile(state: &mut ReminderState, system: Option<&SystemNotifications>) -> bool {
    let Some(system) = system else { return false };
    let known: HashSet<_> = system.ids().collect();
    let mut changed = false;
    for occurrence in &mut state.occurrences {
        let accepted = known.contains(system_id(occurrence));
        if occurrence.delivery == DeliveryStatus::Submitting
            || (occurrence.delivery == DeliveryStatus::NeedsConfirmation && accepted)
        {
            occurrence.delivery = if accepted {
                occurrence.last_error = None;
                DeliveryStatus::Submitted
            } else {
                occurrence.last_error = Some(
                    crate::locale::tr(
                        "系统中找不到提交记录，需要确认",
                        "No system record found. Check notification delivery.",
                    )
                    .into(),
                );
                DeliveryStatus::NeedsConfirmation
            };
            changed = true;
        }
    }
    changed
}

fn obsolete_requests(state: &ReminderState, tracked: &HashSet<String>) -> Vec<String> {
    let live: HashSet<_> = state
        .occurrences
        .iter()
        .filter(|occurrence| {
            visible(occurrence)
                && matches!(
                    occurrence.delivery,
                    DeliveryStatus::Submitting
                        | DeliveryStatus::Submitted
                        | DeliveryStatus::NeedsConfirmation
                )
        })
        .map(system_id)
        .collect();
    tracked
        .iter()
        .filter(|id| !live.contains(id.as_str()))
        .cloned()
        .collect()
}

// 下一次需要调度器醒来的时间：暂停结束、待发送/稍后重开的发生，或条目的下一计划节点。
fn next_wake(
    state: &ReminderState,
    now: DateTime<Utc>,
    next_plan: Option<DateTime<Utc>>,
    paused: bool,
) -> Option<DateTime<Utc>> {
    if paused {
        return state.paused_until;
    }
    let mut next = next_plan;
    let mut consider = |when: DateTime<Utc>| {
        if when > now && next.is_none_or(|current| when < current) {
            next = Some(when);
        }
    };
    for occurrence in &state.occurrences {
        if !visible(occurrence) {
            continue;
        }
        if occurrence.delivery == DeliveryStatus::Pending {
            if occurrence.effective_at > now {
                consider(occurrence.effective_at);
            } else {
                // 本拍受发送上限限制的到期记录，很快再补发。
                consider(now + TimeDelta::seconds(DUE_BACKLOG_DELAY_SECONDS));
            }
        }
    }
    next
}

fn materialize<Tz: TimeZone>(
    entries: &[Entry],
    state: &mut ReminderState,
    now: DateTime<Utc>,
    previous_tick: Option<DateTime<Utc>>,
    tz: &Tz,
    paused: bool,
) -> Result<(bool, Option<DateTime<Utc>>), String> {
    let mut latest_by_rule = HashMap::new();
    let mut planned = HashSet::new();
    for occurrence in &state.occurrences {
        let key = (occurrence.entry_id.as_str(), occurrence.revision.as_str());
        let date = occurrence
            .local_date
            .unwrap_or_else(|| occurrence.planned_at.with_timezone(tz).date_naive());
        let latest = latest_by_rule.entry(key).or_insert(date);
        *latest = (*latest).max(date);
        planned.insert((key, occurrence.planned_at));
    }
    let mut new_occurrences = Vec::new();
    let mut next_plan = None;
    for entry in entries {
        let Some(rule) = &entry.notification else {
            continue;
        };
        let multiple = entry.repeat.is_some()
            || rule.countdown_stages
            || rule.anniversary
            || rule.hundred_days;
        if paused && (multiple || entry.entry_type == "elapsed") {
            // 暂停结束后只补算最新节点，不累积暂停期间的旧周期。
            continue;
        }
        let Some(schedule) = calculate_schedule(entry, now, tz) else {
            continue;
        };
        if let Some(next) = schedule.next {
            let deadline = next.planned_at;
            if deadline > now && next_plan.is_none_or(|current| deadline < current) {
                next_plan = Some(deadline);
            }
        }
        let Some(due) = schedule.latest else {
            continue;
        };
        if entry.entry_type == "elapsed"
            && due.planned_at != now
            && previous_tick.is_none_or(|previous| previous >= due.planned_at)
        {
            // 重启、唤醒或长时间空闲跨过的旧时刻不补发；仅在活动窗口内生效。
            continue;
        }
        let rule_key = (entry.id.as_str(), rule.revision.as_str());
        let already_recorded = latest_by_rule.get(&rule_key).is_some_and(|latest| {
            !multiple || *latest >= due.local_date || planned.contains(&(rule_key, due.planned_at))
        });
        if already_recorded {
            continue;
        }
        let mut occurrence =
            Occurrence::new(entry.id.clone(), rule.revision.clone(), due.planned_at)?;
        occurrence.local_date = Some(due.local_date);
        new_occurrences.push(occurrence);
    }
    let changed = !new_occurrences.is_empty();
    state.occurrences.extend(new_occurrences);
    Ok((changed, next_plan))
}

fn claim(
    entries: &[Entry],
    state: &mut ReminderState,
    now: DateTime<Utc>,
    previous: Option<DateTime<Utc>>,
) -> Vec<Submission> {
    let mut due: Vec<_> = state
        .occurrences
        .iter_mut()
        .filter(|occurrence| {
            visible(occurrence)
                && occurrence.delivery == DeliveryStatus::Pending
                && occurrence.effective_at <= now
        })
        .collect();
    due.sort_by(|a, b| a.effective_at.cmp(&b.effective_at).then(a.id.cmp(&b.id)));
    let overdue_end = due.partition_point(|occurrence| {
        occurrence.effective_at < now
            && previous.is_none_or(|previous| occurrence.effective_at <= previous)
    });
    let mut submissions = Vec::new();
    if overdue_end > 3 {
        let id = format!("{SUMMARY_PREFIX}{}:{}", due[0].id, now.to_rfc3339());
        let occurrences = due
            .drain(..overdue_end)
            .map(|occurrence| prepare(occurrence, &id))
            .collect();
        let request = SystemRequest::Summary {
            id: id.clone(),
            count: overdue_end,
        };
        submissions.push(Submission {
            id,
            occurrences,
            request,
        });
    }
    for occurrence in due.into_iter().take(SENDS_PER_TICK - submissions.len()) {
        let Some(entry) = entries.iter().find(|entry| entry.id == occurrence.entry_id) else {
            continue;
        };
        let id = occurrence.request_id();
        let occurrences = HashMap::from([prepare(occurrence, &id)]);
        let request = SystemRequest::Reminder {
            id: id.clone(),
            occurrence_id: occurrence.id.clone(),
            entry_id: occurrence.entry_id.clone(),
            revision: occurrence.revision.clone(),
            title: entry.name.clone(),
        };
        submissions.push(Submission {
            id,
            occurrences,
            request,
        });
    }
    submissions
}

fn prepare(occurrence: &mut Occurrence, id: &str) -> (String, DateTime<Utc>) {
    occurrence.delivery = DeliveryStatus::Submitting;
    occurrence.submission_id = Some(id.to_owned());
    (occurrence.id.clone(), occurrence.effective_at)
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        fs,
        path::PathBuf,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use chrono::FixedOffset;
    use serde_json::{json, Value};

    use super::*;

    struct Fixture {
        dir: PathBuf,
        store: EntryStore,
    }

    impl Fixture {
        fn new(entries: &[Value]) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "timelet-scheduler-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            let path = dir.join("entries.json");
            fs::write(
                &path,
                serde_json::to_vec(&json!({
                    "schema_version": 3,
                    "entries": entries,
                    "reminderState": { "occurrences": [] }
                }))
                .unwrap(),
            )
            .unwrap();
            Self {
                dir,
                store: EntryStore::new(path),
            }
        }

        fn occurrences(&self) -> Vec<Occurrence> {
            self.store.list().unwrap().reminder_state.occurrences
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[derive(Default)]
    struct Adapter {
        pending: RefCell<Vec<String>>,
        delivered: RefCell<Vec<String>>,
        sends: RefCell<Vec<(String, usize)>>,
        removed: RefCell<Vec<String>>,
        fail: Cell<bool>,
        lose_receipt: Cell<bool>,
        snapshot_error: Cell<bool>,
        snapshots: Cell<usize>,
    }

    impl NotificationAdapter for Adapter {
        fn snapshot(&self) -> Result<SystemNotifications, String> {
            self.snapshots.set(self.snapshots.get() + 1);
            if self.snapshot_error.get() {
                return Err("系统快照暂不可用".into());
            }
            Ok(SystemNotifications {
                pending: self.pending.borrow().clone(),
                delivered: self.delivered.borrow().clone(),
            })
        }

        fn submit(&self, request: &SystemRequest) -> SubmitResult {
            let (id, count) = match request {
                SystemRequest::Reminder {
                    id,
                    occurrence_id,
                    entry_id,
                    revision,
                    title,
                } => {
                    assert!(id.starts_with(occurrence_id.as_str()));
                    assert!(!entry_id.is_empty() && !revision.is_empty() && !title.is_empty());
                    (id, 1)
                }
                SystemRequest::Summary { id, count } => (id, *count),
            };
            self.sends.borrow_mut().push((id.clone(), count));
            if self.fail.get() {
                SubmitResult::Failed("提交被拒绝".into())
            } else {
                self.delivered.borrow_mut().push(id.clone());
                if self.lose_receipt.get() {
                    SubmitResult::Uncertain("系统回执丢失".into())
                } else {
                    SubmitResult::Accepted
                }
            }
        }

        fn withdraw(&self, ids: &[String]) {
            self.removed.borrow_mut().extend_from_slice(ids);
            self.pending.borrow_mut().retain(|id| !ids.contains(id));
            self.delivered.borrow_mut().retain(|id| !ids.contains(id));
        }
    }

    fn instant(value: &str) -> DateTime<Utc> {
        value.parse().unwrap()
    }

    fn entry(id: &str, kind: &str, repeat: Option<&str>) -> Value {
        json!({
            "id": id, "name": id, "entryType": kind, "date": "2026-10-19",
            "time": if kind == "reminder" { Some("09:00") } else { None },
            "repeat": repeat, "pinned": false, "createdAt": "created", "updatedAt": "updated",
            "notification": { "revision": "r1", "enabledAt": "2026-10-18T00:00:00Z" }
        })
    }

    #[test]
    fn undo_after_withdrawal_does_not_resubmit_a_delivered_occurrence() {
        use crate::storage::EntryAction;
        for action in [EntryAction::Archive, EntryAction::Delete] {
            let due = instant("2026-10-19T09:00:00Z");
            let fixture = Fixture::new(&[entry("r", "reminder", Some("daily"))]);
            let adapter = Adapter::default();
            let mut scheduler = Scheduler::default();
            scheduler.tick(&fixture.store, &adapter, due, &Utc).unwrap();
            let before = fixture.occurrences();
            assert_eq!(adapter.sends.borrow().len(), 1);
            fixture
                .store
                .change_state("r", "updated", action, "undo".into())
                .unwrap();
            scheduler.tick(&fixture.store, &adapter, due, &Utc).unwrap();
            assert!(fixture.store.undo_state("wrong").is_err());
            fixture.store.undo_state("undo").unwrap();
            assert!(fixture.store.undo_state("undo").is_err());
            Scheduler::default()
                .tick(&fixture.store, &adapter, due + TimeDelta::seconds(1), &Utc)
                .unwrap();
            assert_eq!(fixture.occurrences(), before);
            assert_eq!(adapter.sends.borrow().len(), 1);
        }
    }

    #[test]
    fn elapsed_is_submitted_at_a_live_crossing_and_ignored_after_restart() {
        let due = instant("2026-10-19T09:00:00Z");
        let adapter = Adapter::default();
        let fixture = Fixture::new(&[entry("elapsed", "elapsed", None)]);
        Scheduler::default()
            .tick(&fixture.store, &adapter, due + TimeDelta::seconds(1), &Utc)
            .unwrap();
        assert!(fixture.occurrences().is_empty());

        let mut scheduler = Scheduler::default();
        scheduler
            .tick(&fixture.store, &adapter, due - TimeDelta::seconds(1), &Utc)
            .unwrap();
        scheduler.tick(&fixture.store, &adapter, due, &Utc).unwrap();
        assert_eq!(fixture.occurrences()[0].delivery, DeliveryStatus::Submitted);
        assert_eq!(adapter.sends.borrow().len(), 1);
    }

    #[test]
    fn next_deadline_wakes_the_loop_and_long_idle_still_keeps_the_active_window() {
        let due = instant("2026-10-19T09:00:00Z");
        let fixture = Fixture::new(&[entry("elapsed", "elapsed", None)]);
        let adapter = Adapter::default();
        let mut scheduler = Scheduler::default();
        let outcome = scheduler
            .tick(&fixture.store, &adapter, due - TimeDelta::hours(1), &Utc)
            .unwrap();
        assert_eq!(outcome.wake_at, Some(due));
        assert!(fixture.occurrences().is_empty());

        // 计时器在截止后 1 秒唤醒时仍属于活动跨越，即使上一拍在一小时前。
        scheduler
            .tick(&fixture.store, &adapter, due + TimeDelta::seconds(1), &Utc)
            .unwrap();
        assert_eq!(fixture.occurrences()[0].delivery, DeliveryStatus::Submitted);

        let late = Fixture::new(&[entry("elapsed", "elapsed", None)]);
        let mut restarted = Scheduler::default();
        restarted
            .tick(&late.store, &adapter, due - TimeDelta::hours(1), &Utc)
            .unwrap();
        restarted
            .tick(&late.store, &adapter, due + TimeDelta::seconds(11), &Utc)
            .unwrap();
        assert!(late.occurrences().is_empty());
    }

    #[test]
    fn weekly_target_and_stage_collide_once_without_blocking_other_stages() {
        let mut countdown = entry("stages", "countdown", Some("weekly"));
        countdown["time"] = json!("09:00");
        countdown["notification"]["countdownStages"] = json!(true);
        let fixture = Fixture::new(&[countdown]);
        let adapter = Adapter::default();
        let mut scheduler = Scheduler::default();
        for time in [
            "2026-10-18T09:00:00Z",
            "2026-10-19T09:00:00Z",
            "2026-10-19T09:00:01Z",
            "2026-10-25T09:00:00Z",
            "2026-10-26T09:00:00Z",
        ] {
            scheduler
                .tick(&fixture.store, &adapter, instant(time), &Utc)
                .unwrap();
        }
        let occurrences = fixture.occurrences();
        assert_eq!(occurrences.len(), 4);
        assert_eq!(adapter.sends.borrow().len(), 4);
        assert_eq!(
            occurrences
                .iter()
                .filter(|item| item.planned_at == instant("2026-10-19T09:00:00Z"))
                .count(),
            1,
        );
    }

    #[test]
    fn elapsed_milestones_can_deliver_after_start_and_collide_once() {
        let mut elapsed = entry("milestones", "elapsed", None);
        elapsed["date"] = json!("2024-02-29");
        elapsed["notification"]["enabledAt"] = json!("2024-02-28T00:00:00Z");
        elapsed["notification"]["hundredDays"] = json!(true);
        elapsed["notification"]["anniversary"] = json!(true);
        let fixture = Fixture::new(&[elapsed]);
        let adapter = Adapter::default();
        let mut scheduler = Scheduler::default();
        for time in [
            "2024-02-29T09:00:00Z",
            "2024-06-08T08:59:59Z",
            "2024-06-08T09:00:01Z",
            // 平年周年与第 8400 天重合。
            "2047-02-28T09:00:00Z",
            "2047-02-28T09:00:01Z",
        ] {
            scheduler
                .tick(&fixture.store, &adapter, instant(time), &Utc)
                .unwrap();
        }
        assert_eq!(fixture.occurrences().len(), 3);
        assert_eq!(adapter.sends.borrow().len(), 3);
    }

    #[test]
    fn restart_and_timezone_change_do_not_replay_a_local_cycle() {
        let fixture = Fixture::new(&[entry("daily", "reminder", Some("daily"))]);
        let adapter = Adapter::default();
        let mut scheduler = Scheduler::default();
        let due = instant("2026-10-22T09:00:00Z");
        scheduler.tick(&fixture.store, &adapter, due, &Utc).unwrap();
        let west = FixedOffset::west_opt(3600).unwrap();
        let mut restarted = Scheduler::default();
        restarted
            .tick(&fixture.store, &adapter, due - TimeDelta::hours(24), &west)
            .unwrap();
        restarted
            .tick(&fixture.store, &adapter, due + TimeDelta::hours(1), &west)
            .unwrap();
        assert_eq!(fixture.occurrences().len(), 1);
        assert_eq!(adapter.sends.borrow().len(), 1);
        restarted
            .tick(&fixture.store, &adapter, due + TimeDelta::hours(25), &west)
            .unwrap();
        assert_eq!(fixture.occurrences().len(), 2);
    }

    #[test]
    fn restart_confirms_system_requests_and_leaves_unseen_attempts_for_review() {
        let fixture = Fixture::new(&[
            entry("pending", "countdown", None),
            entry("delivered", "countdown", None),
            entry("missing", "countdown", None),
        ]);
        let due = instant("2026-10-19T09:00:00Z");
        for id in ["pending", "delivered", "missing"] {
            let mut occurrence = Occurrence::new(id.into(), "r1".into(), due).unwrap();
            occurrence.delivery = DeliveryStatus::Submitting;
            fixture.store.record_occurrence(occurrence).unwrap();
        }
        let records = fixture.occurrences();
        let adapter = Adapter::default();
        adapter.pending.borrow_mut().push(records[0].id.clone());
        adapter.delivered.borrow_mut().push(records[1].id.clone());
        adapter.snapshot_error.set(true);
        let mut scheduler = Scheduler::default();
        scheduler.tick(&fixture.store, &adapter, due, &Utc).unwrap();
        assert!(fixture
            .occurrences()
            .iter()
            .all(|o| o.delivery == DeliveryStatus::Submitting));
        adapter.snapshot_error.set(false);
        scheduler.invalidate_receipts();
        scheduler.tick(&fixture.store, &adapter, due, &Utc).unwrap();
        assert!(fixture
            .occurrences()
            .iter()
            .all(|o| o.delivery == DeliveryStatus::Submitting));
        scheduler
            .tick(
                &fixture.store,
                &adapter,
                due + TimeDelta::seconds(RETRY_SECONDS),
                &Utc,
            )
            .unwrap();
        let records = fixture.occurrences();
        assert_eq!(records[0].delivery, DeliveryStatus::Submitted);
        assert_eq!(records[1].delivery, DeliveryStatus::Submitted);
        assert_eq!(records[2].delivery, DeliveryStatus::NeedsConfirmation);
        assert!(adapter.sends.borrow().is_empty());
    }

    #[test]
    fn a_clock_change_does_not_treat_a_sleep_crossing_as_active() {
        let due = instant("2026-10-19T09:00:00Z");
        let fixture = Fixture::new(&[entry("elapsed", "elapsed", None)]);
        let adapter = Adapter::default();
        let mut scheduler = Scheduler::default();
        scheduler
            .tick(&fixture.store, &adapter, due - TimeDelta::hours(1), &Utc)
            .unwrap();
        scheduler.clock_changed();
        scheduler
            .tick(&fixture.store, &adapter, due + TimeDelta::seconds(1), &Utc)
            .unwrap();
        assert!(fixture.occurrences().is_empty());
    }

    #[test]
    fn overdue_records_share_a_summary_and_a_lost_receipt_can_be_reconciled() {
        let entries: Vec<_> = (0..4)
            .map(|i| entry(&i.to_string(), "reminder", None))
            .collect();
        let fixture = Fixture::new(&entries);
        let adapter = Adapter::default();
        adapter.lose_receipt.set(true);
        let now = instant("2026-10-22T09:00:00Z");
        Scheduler::default()
            .tick(&fixture.store, &adapter, now, &Utc)
            .unwrap();
        let sent = adapter.sends.borrow();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].1, 4);
        assert!(sent[0].0.starts_with(SUMMARY_PREFIX));
        for record in fixture.occurrences() {
            assert_eq!(record.submission_id.as_ref(), Some(&sent[0].0));
            assert_eq!(record.delivery, DeliveryStatus::NeedsConfirmation);
        }
        Scheduler::default()
            .tick(&fixture.store, &adapter, now, &Utc)
            .unwrap();
        assert!(fixture
            .occurrences()
            .iter()
            .all(|record| record.delivery == DeliveryStatus::Submitted));
        assert_eq!(sent.len(), 1);
    }

    #[test]
    fn pause_completion_undo_and_snooze_control_delivery() {
        let fixture = Fixture::new(&[entry("task", "reminder", None)]);
        let adapter = Adapter::default();
        let mut scheduler = Scheduler::default();
        let now = instant("2026-10-19T09:00:00Z");
        let later = now + TimeDelta::minutes(10);
        fixture.store.pause(later).unwrap();
        scheduler.tick(&fixture.store, &adapter, now, &Utc).unwrap();
        assert!(adapter.sends.borrow().is_empty());
        assert_eq!(fixture.occurrences()[0].delivery, DeliveryStatus::Pending);
        fixture.store.resume().unwrap();
        scheduler.tick(&fixture.store, &adapter, now, &Utc).unwrap();
        let id = fixture.occurrences()[0].id.clone();
        fixture.store.complete("task", &id, "updated").unwrap();
        scheduler.tick(&fixture.store, &adapter, now, &Utc).unwrap();
        assert_eq!(
            adapter.removed.borrow().as_slice(),
            std::slice::from_ref(&id)
        );
        fixture.store.revoke("task", &id, "updated").unwrap();
        scheduler.tick(&fixture.store, &adapter, now, &Utc).unwrap();
        assert_eq!(adapter.sends.borrow().len(), 1);
        fixture.store.snooze("task", &id, later, "updated").unwrap();
        scheduler.tick(&fixture.store, &adapter, now, &Utc).unwrap();
        assert_eq!(adapter.sends.borrow().len(), 1);
        scheduler
            .tick(&fixture.store, &adapter, later, &Utc)
            .unwrap();
        assert_eq!(adapter.sends.borrow().len(), 2);
        assert_ne!(adapter.sends.borrow()[0].0, adapter.sends.borrow()[1].0);
    }

    #[test]
    fn a_failed_submission_waits_for_an_explicit_retry() {
        let fixture = Fixture::new(&[entry("task", "reminder", None)]);
        let adapter = Adapter::default();
        adapter.fail.set(true);
        let now = instant("2026-10-19T09:00:01Z");
        let mut scheduler = Scheduler::default();
        scheduler.tick(&fixture.store, &adapter, now, &Utc).unwrap();
        scheduler.tick(&fixture.store, &adapter, now, &Utc).unwrap();
        let record = fixture.occurrences().pop().unwrap();
        assert_eq!(record.delivery, DeliveryStatus::Failed);
        assert_eq!(adapter.sends.borrow().len(), 1);
        fixture.store.retry("task", &record.id, "updated").unwrap();
        adapter.fail.set(false);
        scheduler.tick(&fixture.store, &adapter, now, &Utc).unwrap();
        assert_eq!(fixture.occurrences()[0].delivery, DeliveryStatus::Submitted);
        assert_eq!(adapter.sends.borrow().len(), 2);
    }

    #[test]
    fn archive_withdraws_only_owned_notifications() {
        let fixture = Fixture::new(&[entry("task", "reminder", None)]);
        let adapter = Adapter::default();
        let now = instant("2026-10-19T09:00:01Z");
        let mut scheduler = Scheduler::default();
        scheduler.tick(&fixture.store, &adapter, now, &Utc).unwrap();
        let id = fixture.occurrences()[0].id.clone();
        adapter
            .delivered
            .borrow_mut()
            .push("other-app-request".into());
        let path = fixture.dir.join("entries.json");
        let mut doc: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        doc["entries"][0]["archived"] = json!(true);
        doc["reminderState"]["occurrences"] = json!([]);
        fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
        scheduler.tick(&fixture.store, &adapter, now, &Utc).unwrap();
        assert_eq!(*adapter.removed.borrow(), [id]);
        assert_eq!(*adapter.delivered.borrow(), ["other-app-request"]);
    }

    #[test]
    fn external_invalidation_wakes_without_reopening_the_system_snapshot() {
        let fixture = Fixture::new(&[entry("task", "reminder", Some("daily"))]);
        let adapter = Adapter::default();
        let now = instant("2026-10-19T09:00:01Z");
        let mut scheduler = Scheduler::default();
        let outcome = scheduler.tick(&fixture.store, &adapter, now, &Utc).unwrap();
        assert_eq!(adapter.snapshots.get(), 1);
        assert!(outcome.wake_at.is_some_and(|wake| wake > now));
        let id = fixture.occurrences()[0].id.clone();

        // entries-changed 等外部失效事件会立即唤醒；归档后无需再次查询系统快照。
        let path = fixture.dir.join("entries.json");
        let mut doc: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        doc["entries"][0]["archived"] = json!(true);
        doc["reminderState"]["occurrences"] = json!([]);
        fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
        let outcome = scheduler.tick(&fixture.store, &adapter, now, &Utc).unwrap();
        assert_eq!(adapter.snapshots.get(), 1);
        assert_eq!(*adapter.removed.borrow(), [id]);
        assert_eq!(outcome.wake_at, None);
    }

    #[test]
    fn a_completion_during_submission_withdraws_the_late_system_receipt() {
        struct CompleteDuringSubmit<'a> {
            fixture: &'a Fixture,
            withdrawn: RefCell<Vec<String>>,
        }
        impl NotificationAdapter for CompleteDuringSubmit<'_> {
            fn snapshot(&self) -> Result<SystemNotifications, String> {
                Ok(SystemNotifications::default())
            }

            fn submit(&self, request: &SystemRequest) -> SubmitResult {
                let SystemRequest::Reminder { id, .. } = request else {
                    panic!("测试使用单条提醒");
                };
                let before = self.fixture.occurrences();
                assert_eq!(before[0].id, *id);
                assert_eq!(before[0].delivery, DeliveryStatus::Submitting);
                assert!(self.fixture.store.complete("task", id, "updated").unwrap());
                SubmitResult::Accepted
            }

            fn withdraw(&self, ids: &[String]) {
                self.withdrawn.borrow_mut().extend_from_slice(ids);
            }
        }

        let fixture = Fixture::new(&[entry("task", "reminder", None)]);
        let adapter = CompleteDuringSubmit {
            fixture: &fixture,
            withdrawn: RefCell::new(Vec::new()),
        };
        let now = instant("2026-10-19T09:00:01Z");
        Scheduler::default()
            .tick(&fixture.store, &adapter, now, &Utc)
            .unwrap();
        let records = fixture.occurrences();
        assert_eq!(records[0].status, OccurrenceStatus::Completed);
        assert!(records[0].delivery_suppressed);
        assert_eq!(*adapter.withdrawn.borrow(), [records[0].id.clone()]);
    }
}
