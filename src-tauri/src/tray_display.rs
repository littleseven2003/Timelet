use std::{
    sync::{
        atomic::{AtomicU8, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender},
        Arc,
    },
    time::Duration,
};

use chrono::{DateTime, Local, LocalResult, TimeZone, Utc};
use tauri::{AppHandle, Listener, Manager};

use crate::reminders::{entry_deadline, entry_target_date};
use crate::settings::{self, TrayDisplay};
use crate::storage::Entry;

pub(crate) const TRAY_ID: &str = "main-tray";
const ENTRIES_CHANGED: u8 = 1;
const SETTINGS_CHANGED: u8 = 2;

struct Refresh {
    wake: SyncSender<()>,
    changes: Arc<AtomicU8>,
}

pub(crate) fn start(app: &AppHandle) -> tauri::Result<()> {
    let (sender, receiver) = mpsc::sync_channel(1);
    let changes = Arc::new(AtomicU8::new(SETTINGS_CHANGED));
    app.manage(Refresh {
        wake: sender,
        changes: changes.clone(),
    });
    for (event, mask) in [
        ("entries-changed", ENTRIES_CHANGED),
        ("settings-changed", SETTINGS_CHANGED),
    ] {
        let handle = app.clone();
        app.listen(event, move |_| {
            let refresh = handle.state::<Refresh>();
            refresh.changes.fetch_or(mask, Ordering::Release);
            let _ = refresh.wake.try_send(());
        });
    }
    #[cfg(target_os = "macos")]
    {
        let handle = app.clone();
        app.listen(crate::notifications::CLOCK_CHANGED, move |_| {
            let _ = handle.state::<Refresh>().wake.try_send(());
        });
    }

    let app = app.clone();
    std::thread::Builder::new()
        .name("timelet-tray".into())
        .spawn(move || {
            let Some(tray) = app.tray_by_id(TRAY_ID) else {
                return;
            };
            let mut mode = TrayDisplay::Icon;
            let mut entry: Option<Entry> = None;
            let mut applied = None;
            // 读取失败时保留图标状态，并在下一次显式事件时重试，避免定时空转读盘。
            let mut degraded = false;

            loop {
                let dirty = changes.swap(0, Ordering::AcqRel);
                if dirty & SETTINGS_CHANGED != 0
                    || (dirty & ENTRIES_CHANGED != 0
                        && (!matches!(mode, TrayDisplay::Icon) || degraded))
                {
                    match settings::tray_snapshot(&app) {
                        Ok((settings, entries)) => {
                            if crate::locale::apply(crate::locale::resolve(
                                settings.language.as_deref(),
                            )) {
                                crate::tray::refresh_language(&app);
                                applied = None;
                            }
                            mode = settings.tray_display;
                            entry = select_entry(&mode, entries);
                            degraded = false;
                        }
                        Err(error) => {
                            eprintln!("读取菜单栏设置或条目失败：{error}");
                            mode = TrayDisplay::Icon;
                            entry = None;
                            degraded = true;
                        }
                    }
                }

                let now = Utc::now();
                let summary = entry
                    .as_ref()
                    .and_then(|entry| summarize(entry, now, &Local));
                let display = platform_display(std::env::consts::OS, summary.as_deref());
                if applied.as_ref() != Some(&display) {
                    let result = match &display {
                        // 当前 macOS 实现收到 None 时会保留旧标题，清空需传空字符串。
                        PlatformDisplay::Title(title) => tray.set_title(Some(title)),
                        PlatformDisplay::Tooltip(summary) => {
                            let base = super::tray::default_tooltip(&app);
                            let tooltip = match summary {
                                Some(summary) => format!("{base} · {summary}"),
                                None => base,
                            };
                            tray.set_tooltip(Some(tooltip))
                        }
                        PlatformDisplay::Icon => Ok(()),
                    };
                    if let Err(error) = result {
                        eprintln!("刷新菜单栏显示失败：{error}");
                    } else {
                        applied = Some(display);
                    }
                }

                // 纯图标模式完全等待事件；选中条目只在分钟或本地午夜边界刷新。
                let wait = entry
                    .as_ref()
                    .map(|entry| refresh_delay(entry, now, &Local))
                    .or(degraded.then_some(Duration::from_secs(30)));
                if let Some(wait) = wait {
                    match receiver.recv_timeout(wait) {
                        Err(RecvTimeoutError::Disconnected) => return,
                        Err(RecvTimeoutError::Timeout) if degraded => {
                            changes.fetch_or(SETTINGS_CHANGED, Ordering::Release);
                        }
                        _ => {}
                    }
                } else if receiver.recv().is_err() {
                    return;
                }
            }
        })?;
    Ok(())
}

fn select_entry(display: &TrayDisplay, entries: Vec<Entry>) -> Option<Entry> {
    let mut active = entries
        .into_iter()
        .filter(|entry| entry.archived != Some(true));
    match display {
        TrayDisplay::Icon => None,
        TrayDisplay::Specific { entry_id } => active.find(|entry| &entry.id == entry_id),
        TrayDisplay::Recent => active.max_by(|a, b| {
            let updated = |entry: &Entry| DateTime::parse_from_rfc3339(&entry.updated_at).ok();
            updated(a).cmp(&updated(b)).then_with(|| b.id.cmp(&a.id))
        }),
    }
}

// 带时刻的显示精确到分钟；纯日期只在本地午夜换日。
fn refresh_delay<Tz: TimeZone>(entry: &Entry, now: DateTime<Utc>, tz: &Tz) -> Duration {
    if entry.time.is_some() {
        let Some(deadline) = entry_deadline(entry, now, tz) else {
            return Duration::from_secs(60);
        };
        let delta = (deadline - now).num_milliseconds();
        let magnitude = delta.unsigned_abs();
        let unit = timed_unit(magnitude).0;
        let wait = match delta.cmp(&0) {
            std::cmp::Ordering::Equal => 1,
            std::cmp::Ordering::Greater if magnitude < unit => magnitude,
            std::cmp::Ordering::Greater => magnitude % unit + 1,
            std::cmp::Ordering::Less => unit - magnitude % unit,
        };
        Duration::from_millis(wait)
    } else {
        next_local_midnight(now, tz)
            .and_then(|midnight| (midnight - now).to_std().ok())
            .unwrap_or(Duration::from_secs(60))
            .max(Duration::from_secs(1))
    }
}

fn timed_unit(magnitude: u64) -> (u64, &'static str) {
    match magnitude {
        86_400_000.. => (86_400_000, "d"),
        3_600_000.. => (3_600_000, "h"),
        _ => (60_000, "m"),
    }
}

fn next_local_midnight<Tz: TimeZone>(now: DateTime<Utc>, tz: &Tz) -> Option<DateTime<Utc>> {
    let date = now.with_timezone(tz).date_naive().succ_opt()?;
    let local = date.and_hms_opt(0, 0, 0)?;
    let resolved = match tz.from_local_datetime(&local) {
        LocalResult::Single(value) => value,
        // 回拨歧义取较早的 UTC 一次，与提醒计划的本地时刻规则一致。
        LocalResult::Ambiguous(value, _) => value,
        // 极少数午夜跳变的地区顺延到第一个有效本地时刻。
        LocalResult::None => match tz.from_local_datetime(&(local + chrono::Duration::hours(1))) {
            LocalResult::Single(value) => value,
            LocalResult::Ambiguous(value, _) => value,
            LocalResult::None => return None,
        },
    };
    Some(resolved.with_timezone(&Utc))
}

#[derive(Debug, PartialEq, Eq)]
enum PlatformDisplay {
    Title(String),
    Tooltip(Option<String>),
    Icon,
}

fn platform_display(platform: &str, summary: Option<&str>) -> PlatformDisplay {
    match platform {
        "macos" => PlatformDisplay::Title(summary.unwrap_or_default().to_owned()),
        "windows" => PlatformDisplay::Tooltip(summary.map(str::to_owned)),
        _ => PlatformDisplay::Icon,
    }
}

// 用本地日历计算纯日期条目，带时刻的条目使用实际的时间间隔。
fn summarize<Tz: TimeZone>(entry: &Entry, now: DateTime<Utc>, tz: &Tz) -> Option<String> {
    let elapsed = entry.entry_type == "elapsed";
    let (delta, amount, unit) = if entry.time.is_some() {
        let deadline = entry_deadline(entry, now, tz)?;
        let millis = (deadline - now).num_milliseconds();
        let magnitude = millis.unsigned_abs();
        let (unit_size, unit) = timed_unit(magnitude);
        (millis, magnitude / unit_size, unit)
    } else {
        let today = now.with_timezone(tz).date_naive();
        let days = (entry_target_date(entry, today)? - today).num_days();
        (days, days.unsigned_abs(), "d")
    };
    let sign = match (elapsed, delta.signum()) {
        (true, -1) => "↑",
        (false, 1) => "↓",
        (_, 0) => "",
        _ => "−",
    };
    Some(if amount == 0 && delta != 0 {
        format!("{sign}<1{unit}")
    } else {
        format!("{sign}{amount}{unit}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn at(instant: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(instant).unwrap().to_utc()
    }

    fn entry(id: &str, updated_at: &str) -> Entry {
        Entry {
            id: id.into(),
            name: "Trip".into(),
            entry_type: "countdown".into(),
            date: "2026-12-09".into(),
            time: None,
            repeat: None,
            notification: None,
            display_unit: None,
            note: None,
            group_id: None,
            pinned: false,
            sort_index: None,
            archived: None,
            created_at: updated_at.into(),
            updated_at: updated_at.into(),
        }
    }

    #[test]
    fn date_only_repeats_use_the_local_calendar_target_on_both_platforms() {
        let tz = FixedOffset::east_opt(8 * 3600).unwrap();
        for (date, repeat, instant, expected) in [
            ("2024-02-29", Some("yearly"), "2026-02-28T15:59:59Z", "0d"),
            (
                "2024-02-29",
                Some("yearly"),
                "2026-02-28T16:00:00Z",
                "↓364d",
            ),
            ("2026-01-31", Some("monthly"), "2026-02-28T04:00:00Z", "0d"),
            (
                "2026-01-31",
                Some("monthly"),
                "2026-02-28T16:00:00Z",
                "↓30d",
            ),
            ("2026-02-21", Some("weekly"), "2026-02-28T16:00:00Z", "↓6d"),
            ("2026-02-28", None, "2026-02-28T16:00:00Z", "−1d"),
        ] {
            let mut target = entry("a", "old");
            target.date = date.into();
            target.repeat = repeat.map(String::from);
            let summary = summarize(&target, at(instant), &tz);
            assert_eq!(
                platform_display("macos", summary.as_deref()),
                PlatformDisplay::Title(expected.into())
            );
            assert_eq!(
                platform_display("windows", summary.as_deref()),
                PlatformDisplay::Tooltip(Some(expected.into()))
            );
        }
    }

    #[test]
    fn recent_selection_compares_actual_timestamps_and_skips_archived_entries() {
        let older = entry("older", "2026-12-08T19:00:00+08:00");
        let newest = entry("a", "2026-12-08T12:00:00Z");
        let tie = entry("z", "2026-12-08T13:00:00+01:00");
        let legacy = entry("legacy", "old");
        let archived = Entry {
            archived: Some(true),
            ..entry("archived", "2026-12-08T13:00:00Z")
        };
        assert!(select_entry(&TrayDisplay::Recent, vec![archived.clone()]).is_none());
        assert_eq!(
            select_entry(
                &TrayDisplay::Recent,
                vec![tie, archived, older, legacy, newest]
            )
            .unwrap()
            .id,
            "a"
        );
    }

    #[test]
    fn specific_selection_uses_id_and_icon_mode_ignores_entries() {
        let target = entry("a", "old");
        let other = entry("b", "2026-12-08T12:00:00Z");
        assert!(select_entry(&TrayDisplay::Icon, vec![target.clone()]).is_none());
        assert_eq!(
            select_entry(
                &TrayDisplay::Specific {
                    entry_id: "a".into()
                },
                vec![other, target]
            )
            .unwrap()
            .id,
            "a"
        );
    }

    #[test]
    fn date_only_values_advance_at_local_midnight() {
        let tz = FixedOffset::east_opt(8 * 3600).unwrap();
        let mut target = entry("a", "old");
        assert_eq!(
            summarize(&target, at("2026-12-08T15:59:59Z"), &tz).as_deref(),
            Some("↓1d")
        );
        assert_eq!(
            summarize(&target, at("2026-12-08T16:00:00Z"), &tz).as_deref(),
            Some("0d")
        );
        let day_after = at("2026-12-09T16:00:00Z");
        assert_eq!(summarize(&target, day_after, &tz).as_deref(), Some("−1d"));
        target.entry_type = "elapsed".into();
        assert_eq!(summarize(&target, day_after, &tz).as_deref(), Some("↑1d"));
    }

    #[test]
    fn timed_entries_cross_zero_and_recurring_targets_advance() {
        let mut target = entry("a", "old");
        target.time = Some("09:00".into());
        let before = at("2026-12-09T08:59:59Z");
        let due = at("2026-12-09T09:00:00Z");
        let after = at("2026-12-09T09:00:01Z");
        assert_eq!(summarize(&target, before, &Utc).as_deref(), Some("↓<1m"));
        assert_eq!(summarize(&target, due, &Utc).as_deref(), Some("0m"));
        assert_eq!(summarize(&target, after, &Utc).as_deref(), Some("−<1m"));
        target.repeat = Some("weekly".into());
        assert_eq!(summarize(&target, after, &Utc).as_deref(), Some("↓6d"));
    }

    #[test]
    fn refresh_waits_for_next_minute_or_local_midnight() {
        let tz = FixedOffset::east_opt(8 * 3600).unwrap();
        let mut timed = entry("a", "old");
        timed.time = Some("09:00".into());
        assert_eq!(
            refresh_delay(&timed, at("2026-12-09T08:59:20.500Z"), &tz),
            Duration::from_millis(39_500)
        );
        assert_eq!(
            refresh_delay(&timed, at("2026-12-09T00:59:00Z"), &tz),
            Duration::from_millis(1)
        );

        let date_only = entry("b", "old");
        assert_eq!(
            refresh_delay(&date_only, at("2026-12-08T15:59:59Z"), &tz),
            Duration::from_secs(1)
        );
        assert_eq!(
            refresh_delay(&date_only, at("2026-12-08T16:00:00Z"), &tz),
            Duration::from_secs(24 * 3600)
        );
    }

    #[test]
    fn platform_capabilities_keep_unsupported_surfaces_untouched() {
        assert_eq!(
            platform_display("macos", Some("↓1d")),
            PlatformDisplay::Title("↓1d".into())
        );
        assert_eq!(
            platform_display("windows", Some("↓1d")),
            PlatformDisplay::Tooltip(Some("↓1d".into()))
        );
        assert_eq!(
            platform_display("linux", Some("↓1d")),
            PlatformDisplay::Icon
        );
        assert_eq!(
            platform_display("macos", None),
            PlatformDisplay::Title(String::new())
        );
        assert_eq!(
            platform_display("windows", None),
            PlatformDisplay::Tooltip(None)
        );
    }
}
