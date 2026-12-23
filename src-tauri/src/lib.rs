mod backup;
mod locale;
mod persistence;
mod reminder_commands;
pub mod reminders;
mod scaling;
#[cfg(any(target_os = "macos", test))]
mod scheduler;
mod settings;
mod storage;
mod tray;
mod tray_display;
mod updater;

#[cfg(target_os = "macos")]
pub mod notifications;

use tauri::Manager;
use tauri_plugin_autostart::{MacosLauncher, ManagerExt};

const SHOW_AFTER_UPDATE: &str = "force-show-main-once";
const AUTOSTART: &str = "--autostart";

fn manual_launch(args: impl IntoIterator<Item = impl AsRef<std::ffi::OsStr>>) -> bool {
    !args.into_iter().any(|arg| arg.as_ref() == AUTOSTART)
}

fn mark_update_restart(data_dir: &std::path::Path) -> std::io::Result<std::path::PathBuf> {
    std::fs::create_dir_all(data_dir)?;
    let marker = data_dir.join(SHOW_AFTER_UPDATE);
    std::fs::write(&marker, [])?;
    Ok(marker)
}

fn show_on_launch(
    args: impl IntoIterator<Item = impl AsRef<std::ffi::OsStr>>,
    data_dir: &std::path::Path,
) -> bool {
    // 直接删除即消费，即使本次启动没有继承登录参数也不能留给下次登录。
    match std::fs::remove_file(data_dir.join(SHOW_AFTER_UPDATE)) {
        Ok(()) => true,
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                eprintln!("清理更新重启标记失败：{error}");
            }
            manual_launch(args)
        }
    }
}

#[test]
fn only_login_without_an_update_stays_in_tray() {
    let dir = std::env::temp_dir().join(format!("timelet-launch-{}", std::process::id()));
    let login = ["Timelet", "--autostart"];
    assert!(show_on_launch(["Timelet"], &dir));
    assert!(show_on_launch(["Timelet", "--autostart-disabled"], &dir));
    assert!(!show_on_launch(login, &dir));
    for args in [login.as_slice(), &["Timelet"]] {
        let marker = mark_update_restart(&dir).unwrap();
        assert!(show_on_launch(args, &dir));
        assert!(!marker.exists());
        assert!(!show_on_launch(login, &dir));
    }
    std::fs::remove_dir(dir).unwrap();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
        if !manual_launch(args) {
            return;
        }
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || tray::open_main(&handle, None));
    }));

    let mut show_main = false;
    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![AUTOSTART]),
        ))
        .setup(|app| {
            app.manage(updater::UpdaterState::default());
            app.manage(tray::PendingEntryAction::default());
            storage::init(app.handle())?;
            settings::init(app.handle())?;
            app.manage(backup::ImportPreview::default());
            tray::init(app.handle())?;
            updater::start_background_checks(app.handle().clone());
            #[cfg(target_os = "macos")]
            {
                use tauri::Emitter;

                reminder_commands::init(app.handle())?;
                let handle = app.handle().clone();
                notifications::observe_clock(move || {
                    let _ = handle.emit(notifications::CLOCK_CHANGED, ());
                });
            }
            settings::apply_startup_visibility(app.handle());
            if manual_launch(std::env::args_os()) {
                // 旧版登录项没有静默参数。只迁移系统中仍启用的登录项。
                if !cfg!(debug_assertions) && app.autolaunch().is_enabled().unwrap_or(false) {
                    let marker = app.path().app_data_dir()?.join("autostart-v1");
                    if !marker.exists() {
                        match app.autolaunch().enable() {
                            Ok(()) => {
                                let _ = std::fs::write(marker, []);
                            }
                            Err(error) => eprintln!("更新登录项失败: {error}"),
                        }
                    }
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "config" && matches!(event, tauri::WindowEvent::Destroyed) {
                window.state::<backup::ImportPreview>().clear();
            }
        })
        .invoke_handler(tauri::generate_handler![
            storage::entry_list,
            storage::entry_save,
            storage::entry_change_state,
            storage::entry_undo_state,
            storage::entry_set_near_isle,
            storage::entry_reorder,
            storage::group_create,
            storage::group_rename,
            storage::group_delete,
            reminder_commands::reminder_snapshot,
            reminder_commands::reminder_history,
            reminder_commands::reminder_preview,
            reminder_commands::reminder_permission,
            reminder_commands::reminder_request_permission,
            reminder_commands::reminder_open_settings,
            reminder_commands::reminder_complete,
            reminder_commands::reminder_revoke,
            reminder_commands::reminder_snooze,
            reminder_commands::reminder_pause,
            reminder_commands::reminder_resume,
            reminder_commands::reminder_retry,
            backup::backup_export,
            backup::backup_open_folder,
            backup::backup_preview,
            backup::backup_cancel_preview,
            backup::backup_import,
            settings::settings_get,
            settings::settings_set,
            updater::updater_check,
            updater::updater_dismiss,
            updater::updater_download,
            updater::updater_install,
            tray::show_panel_menu,
            tray::take_pending_action,
            tray::open_main_create,
            tray::open_main_window,
            tray::open_entry_editor
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(move |app, event| match event {
            tauri::RunEvent::Ready => {
                show_main = match app.path().app_data_dir() {
                    Ok(dir) => show_on_launch(std::env::args_os(), &dir),
                    Err(_) => manual_launch(std::env::args_os()),
                };
            }
            // Ready 仍在 macOS 启动回调中。等首轮事件处理完、Dock 策略生效再置前。
            tauri::RunEvent::MainEventsCleared if show_main => {
                show_main = false;
                tray::open_main_on_launch(app);
            }
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => tray::open_main(app, None),
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Exit => reminder_commands::stop(app),
            _ => {}
        });
}
