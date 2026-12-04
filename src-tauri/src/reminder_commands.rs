use chrono::{DateTime, Local, TimeDelta, Utc};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::{
    reminders::{calculate_schedule, ReminderSchedule, ReminderState},
    storage::{Entry, EntryStore},
};

const CHANGED: &str = "reminders-changed";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EntrySchedule {
    entry_id: String,
    schedule: ReminderSchedule,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReminderSnapshot {
    reminder_state: ReminderState,
    schedules: Vec<EntrySchedule>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PermissionStatus {
    authorization: String,
    alerts_enabled: bool,
    notification_center_enabled: bool,
}

#[tauri::command]
pub(crate) fn reminder_snapshot(state: State<'_, EntryStore>) -> Result<ReminderSnapshot, String> {
    let snapshot = state.list()?;
    let now = Utc::now();
    let schedules = snapshot
        .entries
        .iter()
        .filter_map(|entry| {
            calculate_schedule(entry, now, &Local).map(|schedule| EntrySchedule {
                entry_id: entry.id.clone(),
                schedule,
            })
        })
        .collect();
    Ok(ReminderSnapshot {
        reminder_state: snapshot.reminder_state,
        schedules,
    })
}

#[tauri::command]
pub(crate) fn reminder_preview(entry: Entry) -> Option<ReminderSchedule> {
    calculate_schedule(&entry, Utc::now(), &Local)
}

#[tauri::command]
pub(crate) async fn reminder_permission() -> Result<PermissionStatus, String> {
    #[cfg(target_os = "macos")]
    if crate::notifications::available() {
        return tauri::async_runtime::spawn_blocking(|| {
            native::wait_for(crate::notifications::permission).map(|status| PermissionStatus {
                authorization: status.authorization,
                alerts_enabled: status.alerts_enabled,
                notification_center_enabled: status.notification_center_enabled,
            })
        })
        .await
        .map_err(|error| error.to_string())?;
    }

    Ok(PermissionStatus {
        authorization: "unsupported".into(),
        alerts_enabled: false,
        notification_center_enabled: false,
    })
}

#[tauri::command]
pub(crate) async fn reminder_request_permission(app: AppHandle) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        use std::sync::mpsc::sync_channel;

        if !crate::notifications::available() {
            return Err("请在 macOS 应用包中请求系统通知权限".into());
        }
        let (reply, receiver) = sync_channel(1);
        app.run_on_main_thread(move || {
            crate::notifications::request_permission(move |result| {
                let _ = reply.try_send(result);
            });
        })
        .map_err(|error| error.to_string())?;
        tauri::async_runtime::spawn_blocking(move || {
            // 等待明确的用户选择，权限弹窗的交互时间独立于后台通知提交。
            receiver
                .recv_timeout(std::time::Duration::from_secs(120))
                .map_err(|_| "未收到系统授权结果".to_string())?
        })
        .await
        .map_err(|error| error.to_string())?
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Err("此平台尚未适配系统通知".into())
    }
}

#[tauri::command]
pub(crate) fn reminder_open_settings(app: AppHandle) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use tauri_plugin_opener::OpenerExt;

        app.opener()
            .open_url(
                "x-apple.systempreferences:com.apple.preference.notifications",
                None::<&str>,
            )
            .map_err(|error| error.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Err("此平台尚未适配系统通知".into())
    }
}

#[tauri::command]
pub(crate) fn reminder_complete(
    app: AppHandle,
    state: State<'_, EntryStore>,
    entry_id: String,
    occurrence_id: String,
    expected_updated_at: String,
) -> Result<bool, String> {
    let changed = state.complete(&entry_id, &occurrence_id, &expected_updated_at)?;
    Ok(publish(&app, changed, Some(occurrence_id)))
}

#[tauri::command]
pub(crate) fn reminder_revoke(
    app: AppHandle,
    state: State<'_, EntryStore>,
    entry_id: String,
    occurrence_id: String,
    expected_updated_at: String,
) -> Result<bool, String> {
    let changed = state.revoke(&entry_id, &occurrence_id, &expected_updated_at)?;
    Ok(publish(&app, changed, None))
}

#[tauri::command]
pub(crate) fn reminder_snooze(
    app: AppHandle,
    state: State<'_, EntryStore>,
    entry_id: String,
    occurrence_id: String,
    expected_updated_at: String,
    minutes: Option<u32>,
) -> Result<bool, String> {
    let until = snooze_until(Utc::now(), minutes)?;
    let changed = state.snooze(&entry_id, &occurrence_id, until, &expected_updated_at)?;
    Ok(publish(&app, changed, Some(occurrence_id)))
}

#[tauri::command]
pub(crate) fn reminder_pause(
    app: AppHandle,
    state: State<'_, EntryStore>,
    until: DateTime<Utc>,
) -> Result<bool, String> {
    if until <= Utc::now() {
        return Err("暂停截止时间必须在未来".into());
    }
    Ok(publish(&app, state.pause(until)?, None))
}

#[tauri::command]
pub(crate) fn reminder_resume(
    app: AppHandle,
    state: State<'_, EntryStore>,
) -> Result<bool, String> {
    Ok(publish(&app, state.resume()?, None))
}

#[tauri::command]
pub(crate) fn reminder_retry(
    app: AppHandle,
    state: State<'_, EntryStore>,
    entry_id: String,
    occurrence_id: String,
    expected_updated_at: String,
) -> Result<bool, String> {
    let changed = state.retry(&entry_id, &occurrence_id, &expected_updated_at)?;
    #[cfg(target_os = "macos")]
    if !changed {
        native::wake(&app);
    }
    Ok(publish(&app, changed, None))
}

fn snooze_until(now: DateTime<Utc>, minutes: Option<u32>) -> Result<DateTime<Utc>, String> {
    let minutes = minutes.unwrap_or(10);
    if !matches!(minutes, 5 | 10 | 30) {
        return Err("稍后提醒仅支持 5、10 或 30 分钟".into());
    }
    now.checked_add_signed(TimeDelta::minutes(i64::from(minutes)))
        .ok_or_else(|| "稍后时间超出可用范围".into())
}

fn publish(app: &AppHandle, changed: bool, withdraw: Option<String>) -> bool {
    if changed {
        #[cfg(target_os = "macos")]
        {
            if crate::notifications::available() {
                if let Some(id) = withdraw {
                    crate::notifications::remove(&[id]);
                }
            }
            native::wake(app);
        }
        #[cfg(not(target_os = "macos"))]
        let _ = withdraw;
        let _ = app.emit(CHANGED, ());
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snooze_uses_only_supported_wall_clock_independent_intervals() {
        let now = "2026-11-01T05:55:00Z".parse().unwrap();
        for (choice, expected) in [(None, 10), (Some(5), 5), (Some(10), 10), (Some(30), 30)] {
            assert_eq!(
                snooze_until(now, choice).unwrap() - now,
                TimeDelta::minutes(expected)
            );
        }
        assert!(snooze_until(now, Some(1)).is_err());
    }
}

#[cfg(target_os = "macos")]
pub(crate) use native::{init, stop};

#[cfg(target_os = "macos")]
mod native {
    use std::{
        sync::{
            atomic::{AtomicBool, Ordering},
            mpsc::{sync_channel, SyncSender},
            Arc,
        },
        time::{Duration, Instant},
    };

    use tauri::{Listener, Manager};

    use super::*;
    use crate::{
        notifications::{self, NotificationAction, NotificationResponse, ReminderNotification},
        reminders::{DeliveryStatus, OccurrenceStatus},
        scheduler::{
            NotificationAdapter, Scheduler, SubmitResult, SystemNotifications, SystemRequest,
        },
        storage::NativeAction,
        tray,
    };

    const INTERVAL: Duration = Duration::from_secs(5);
    const RECEIPT_TIMEOUT: Duration = Duration::from_secs(1);

    struct Wake {
        tx: SyncSender<()>,
        stopped: Arc<AtomicBool>,
    }

    struct MacNotifications;

    pub(crate) fn wait_for<T: Send + 'static>(
        start: impl FnOnce(Box<dyn Fn(T) + Send + Sync>),
    ) -> Result<T, String> {
        let (reply, receiver) = sync_channel(1);
        start(Box::new(move |response| {
            let _ = reply.try_send(response);
        }));
        receiver
            .recv_timeout(RECEIPT_TIMEOUT)
            .map_err(|_| "未收到系统通知中心回执".into())
    }

    impl NotificationAdapter for MacNotifications {
        fn snapshot(&self) -> Result<SystemNotifications, String> {
            wait_for(notifications::snapshot).map(|snapshot| SystemNotifications {
                pending: snapshot.pending,
                delivered: snapshot.delivered,
            })
        }

        fn submit(&self, request: &SystemRequest) -> SubmitResult {
            let (tx, rx) = sync_channel(1);
            let reply = move |result| {
                let _ = tx.try_send(result);
            };
            match request {
                SystemRequest::Reminder {
                    id,
                    occurrence_id,
                    entry_id,
                    revision,
                    title,
                } => {
                    if let Err(error) = notifications::send_request(
                        id.clone(),
                        ReminderNotification {
                            occurrence_id: occurrence_id.clone(),
                            entry_id: entry_id.clone(),
                            revision: revision.clone(),
                            title: title.clone(),
                            body: "点击查看提醒。".into(),
                        },
                        reply,
                    ) {
                        return SubmitResult::Failed(error);
                    }
                }
                SystemRequest::Summary { id, count } => {
                    notifications::send_summary(id.clone(), *count, reply);
                }
            }
            match rx.recv_timeout(RECEIPT_TIMEOUT) {
                Ok(Ok(())) => SubmitResult::Accepted,
                Ok(Err(error)) => SubmitResult::Failed(error),
                Err(_) => SubmitResult::Uncertain("未收到系统通知提交回执".into()),
            }
        }

        fn withdraw(&self, ids: &[String]) {
            notifications::remove(ids);
        }
    }

    pub(super) fn wake(app: &AppHandle) {
        if let Some(state) = app.try_state::<Wake>() {
            let _ = state.tx.try_send(());
        }
    }

    pub(crate) fn stop(app: &AppHandle) {
        if let Some(state) = app.try_state::<Wake>() {
            state.stopped.store(true, Ordering::Release);
            let _ = state.tx.try_send(());
        }
    }

    pub(crate) fn init(app: &AppHandle) -> tauri::Result<()> {
        if !notifications::available() {
            return Ok(());
        }
        let handle = app.clone();
        notifications::init(move |response| {
            let handle = handle.clone();
            tauri::async_runtime::spawn_blocking(move || {
                if let Err(error) = handle_response(&handle, response) {
                    eprintln!("处理提醒动作失败：{error}");
                }
            });
        })
        .map_err(std::io::Error::other)?;

        let (tx, rx) = sync_channel(1);
        let stopped = Arc::new(AtomicBool::new(false));
        app.manage(Wake {
            tx,
            stopped: stopped.clone(),
        });
        let handle = app.clone();
        app.listen("entries-changed", move |_| wake(&handle));
        let handle = app.clone();
        std::thread::Builder::new()
            .name("timelet-reminder-scheduler".into())
            .spawn(move || {
                let mut scheduler = Scheduler::default();
                let adapter = MacNotifications;
                let mut last_error = None;
                while !stopped.load(Ordering::Acquire) {
                    let started = Instant::now();
                    let store = handle.state::<EntryStore>();
                    match scheduler.tick(&store, &adapter, Utc::now(), &Local) {
                        Ok(changed) => {
                            last_error = None;
                            if changed {
                                let _ = handle.emit(CHANGED, ());
                            }
                        }
                        Err(error) if last_error.as_ref() != Some(&error) => {
                            eprintln!("提醒调度暂未完成：{error}");
                            last_error = Some(error);
                        }
                        Err(_) => {}
                    }
                    let _ = rx.recv_timeout(INTERVAL.saturating_sub(started.elapsed()));
                }
            })?;
        Ok(())
    }

    fn handle_response(app: &AppHandle, response: NotificationResponse) -> Result<(), String> {
        let store = app.state::<EntryStore>();
        let open = match response.action {
            NotificationAction::OpenSummary => {
                let eligible =
                    store
                        .list()?
                        .reminder_state
                        .occurrences
                        .into_iter()
                        .any(|occurrence| {
                            occurrence.submission_id.as_deref() == Some(&response.occurrence_id)
                                && occurrence.status == OccurrenceStatus::Pending
                                && !occurrence.delivery_suppressed
                                && matches!(
                                    occurrence.delivery,
                                    DeliveryStatus::Submitting
                                        | DeliveryStatus::Submitted
                                        | DeliveryStatus::NeedsConfirmation
                                )
                        });
                if !eligible {
                    return Ok(());
                }
                None
            }
            action => {
                let action = match action {
                    NotificationAction::Open => NativeAction::Open,
                    NotificationAction::Complete => NativeAction::Complete,
                    NotificationAction::Snooze => {
                        NativeAction::Snooze(snooze_until(Utc::now(), None)?)
                    }
                    NotificationAction::OpenSummary => unreachable!(),
                };
                let opens_window = action == NativeAction::Open;
                let accepted = store.native_request(
                    &response.entry_id,
                    &response.occurrence_id,
                    &response.revision,
                    &response.request_id,
                    action,
                )?;
                if !accepted {
                    return Ok(());
                }
                if !opens_window {
                    publish(app, true, Some(response.request_id));
                    return Ok(());
                }
                Some(response.entry_id)
            }
        };
        let handle = app.clone();
        app.run_on_main_thread(move || {
            if let Some(id) = open {
                tray::open_main(&handle, Some(id));
            } else {
                tray::open_reminders(&handle);
            }
        })
        .map_err(|error| error.to_string())
    }
}
