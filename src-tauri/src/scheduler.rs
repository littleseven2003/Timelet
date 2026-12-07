use std::collections::HashSet;

use chrono::{DateTime, TimeDelta, TimeZone, Utc};

use crate::{
    reminders::{
        calculate_schedule, DeliveryStatus, Occurrence, OccurrenceStatus, ReminderState,
        SUMMARY_PREFIX,
    },
    storage::{Entry, EntryStore},
};

const POLL_SECONDS: i64 = 5;
const SENDS_PER_TICK: usize = 3;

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

#[derive(Default)]
pub(crate) struct Scheduler {
    previous_tick: Option<DateTime<Utc>>,
}

struct Submission {
    id: String,
    occurrences: Vec<(String, DateTime<Utc>)>,
    request: SystemRequest,
}

impl Submission {
    fn matches(&self, occurrence: &Occurrence) -> bool {
        occurrence.submission_id.as_deref() == Some(&self.id)
            && occurrence.delivery == DeliveryStatus::Submitting
            && self
                .occurrences
                .iter()
                .any(|(id, time)| *id == occurrence.id && *time == occurrence.effective_at)
    }
}

impl Scheduler {
    pub(crate) fn tick<Tz: TimeZone>(
        &mut self,
        store: &EntryStore,
        adapter: &impl NotificationAdapter,
        now: DateTime<Utc>,
        tz: &Tz,
    ) -> Result<bool, String> {
        let system = adapter.snapshot().ok();
        let previous_tick = self.previous_tick;
        let (submissions, obsolete, prepared, paused) =
            store.transact_reminders(|entries, state| {
                let mut changed = reconcile(state, system.as_ref());
                let obsolete = obsolete_requests(state, system.as_ref());
                let paused = is_paused(state, now);
                changed |= materialize(entries, state, now, previous_tick, tz, paused)?;
                let submissions = if paused {
                    Vec::new()
                } else {
                    claim(entries, state, now, previous_tick)
                };
                changed |= !submissions.is_empty();
                Ok(((submissions, obsolete, changed, paused), changed))
            })?;
        self.previous_tick = (!paused).then_some(now);
        if !obsolete.is_empty() {
            adapter.withdraw(&obsolete);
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
            if !keep && outcome.is_some() {
                adapter.withdraw(&[submission.id]);
            }
            changed |= updated;
        }
        Ok(changed)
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
                occurrence.last_error = Some("系统中找不到提交记录，需要确认".into());
                DeliveryStatus::NeedsConfirmation
            };
            changed = true;
        }
    }
    changed
}

fn obsolete_requests(state: &ReminderState, system: Option<&SystemNotifications>) -> Vec<String> {
    let Some(system) = system else {
        return Vec::new();
    };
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
    let obsolete: HashSet<_> = system
        .ids()
        .filter(|id| {
            (id.starts_with("timelet:") || id.starts_with(SUMMARY_PREFIX)) && !live.contains(id)
        })
        .map(str::to_owned)
        .collect();
    obsolete.into_iter().collect()
}

fn materialize<Tz: TimeZone>(
    entries: &[Entry],
    state: &mut ReminderState,
    now: DateTime<Utc>,
    previous_tick: Option<DateTime<Utc>>,
    tz: &Tz,
    paused: bool,
) -> Result<bool, String> {
    let mut changed = false;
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
        let Some(due) = calculate_schedule(entry, now, tz).and_then(|schedule| schedule.latest)
        else {
            continue;
        };
        if entry.entry_type == "elapsed"
            && due.planned_at != now
            && !previous_tick.is_some_and(|previous| {
                previous < due.planned_at && now - previous <= TimeDelta::seconds(POLL_SECONDS * 2)
            })
        {
            continue;
        }
        let already_recorded = state.occurrences.iter().any(|occurrence| {
            occurrence.entry_id == entry.id
                && occurrence.revision == rule.revision
                && (!multiple
                    || occurrence.planned_at == due.planned_at
                    || occurrence
                        .local_date
                        .unwrap_or_else(|| occurrence.planned_at.with_timezone(tz).date_naive())
                        >= due.local_date)
        });
        if already_recorded {
            continue;
        }
        let mut occurrence =
            Occurrence::new(entry.id.clone(), rule.revision.clone(), due.planned_at)?;
        occurrence.local_date = Some(due.local_date);
        state.occurrences.push(occurrence);
        changed = true;
    }
    Ok(changed)
}

fn claim(
    entries: &[Entry],
    state: &mut ReminderState,
    now: DateTime<Utc>,
    previous: Option<DateTime<Utc>>,
) -> Vec<Submission> {
    let recent_tick = previous.filter(|previous| {
        now >= *previous && now - *previous <= TimeDelta::seconds(POLL_SECONDS * 2)
    });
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
            && recent_tick.is_none_or(|previous| occurrence.effective_at <= previous)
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
        let occurrences = vec![prepare(occurrence, &id)];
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
    }

    impl NotificationAdapter for Adapter {
        fn snapshot(&self) -> Result<SystemNotifications, String> {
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
        scheduler.tick(&fixture.store, &adapter, due, &Utc).unwrap();
        let records = fixture.occurrences();
        assert_eq!(records[0].delivery, DeliveryStatus::Submitted);
        assert_eq!(records[1].delivery, DeliveryStatus::Submitted);
        assert_eq!(records[2].delivery, DeliveryStatus::NeedsConfirmation);
        assert!(adapter.sends.borrow().is_empty());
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
