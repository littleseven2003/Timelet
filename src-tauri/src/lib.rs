mod backup;
mod persistence;
mod reminder_commands;
pub mod reminders;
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
use tauri_plugin_autostart::MacosLauncher;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();

    #[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || tray::open_main(&handle, None));
    }));

    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .setup(|app| {
            app.manage(updater::UpdaterState::default());
            app.manage(tray::PendingEntryAction::default());
            storage::init(app.handle())?;
            settings::init(app.handle())?;
            app.manage(backup::ImportPreview::default());
            tray::init(app.handle())?;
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
            storage::entry_delete,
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
        .run(|_app, _event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Exit = _event {
                reminder_commands::stop(_app);
            }
        });
}
