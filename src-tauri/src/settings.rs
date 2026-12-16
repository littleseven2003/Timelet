use crate::persistence::{DataFile, Document};
use crate::scaling::{display_zoom, fit_zoom, CONFIG};
use crate::storage::{Entry, EntryStore, Store};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

const SETTINGS_FILE: &str = "settings.json";
const WINDOW_STATE_FILE: &str = "window-state.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase", deny_unknown_fields)]
pub enum TrayDisplay {
    #[default]
    Icon,
    Recent,
    Specific {
        #[serde(rename = "entryId")]
        entry_id: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrayFallback {
    Archived,
    Missing,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Beta,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Settings {
    // 开机自启（开关状态与系统自启项同步，由前端调用自启插件维护）
    pub launch_at_login: bool,
    pub hide_app_icon: bool,
    // 面板是否显示已过期的倒计时条目
    pub show_expired: bool,
    // 外观主题（system/light/dark），缺失跟随系统
    pub theme: Option<String>,
    pub language: Option<String>,
    pub panel_limit: usize,
    pub tray_display: TrayDisplay,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tray_fallback: Option<TrayFallback>,
    pub update_channel: UpdateChannel,
    pub auto_check_updates: bool,
    pub update_mirror_mode: String,
    pub ignored_update_version: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            launch_at_login: false,
            hide_app_icon: false,
            show_expired: true,
            theme: None,
            language: None,
            panel_limit: 6,
            tray_display: TrayDisplay::default(),
            tray_fallback: None,
            update_channel: UpdateChannel::default(),
            auto_check_updates: true,
            update_mirror_mode: "auto".into(),
            ignored_update_version: None,
        }
    }
}

impl Document for Settings {
    fn validate(&self) -> Result<(), String> {
        if !matches!(
            self.language.as_deref(),
            None | Some("system" | "zh-CN" | "en-US")
        ) {
            return Err(crate::locale::tr("不支持的界面语言", "Unsupported language").into());
        }
        if !matches!(
            self.theme.as_deref(),
            None | Some("system" | "light" | "dark")
        ) || !(5..=8).contains(&self.panel_limit)
        {
            return Err("不支持的外观或面板条数设置，请使用兼容版本打开".into());
        }
        Ok(())
    }
}

pub struct SettingsStore {
    legacy: DataFile<Settings>,
    entries: EntryStore,
    // Serialize settings writes and their OS effects with backup restore.
    update_lock: Mutex<()>,
}

impl SettingsStore {
    pub(crate) fn new(path: PathBuf, entries: EntryStore) -> Self {
        Self {
            legacy: DataFile::new(path),
            entries,
            update_lock: Mutex::new(()),
        }
    }

    pub(crate) fn update_guard(&self) -> Result<std::sync::MutexGuard<'_, ()>, String> {
        self.update_lock
            .lock()
            .map_err(|_| "设置正在恢复，请重启应用".into())
    }

    pub(crate) fn effective(&self, store: &Store) -> Result<Settings, String> {
        match &store.settings {
            Some(settings) => Ok(settings.clone()),
            None => self.legacy.read(),
        }
    }

    pub(crate) fn read(&self) -> Result<Settings, String> {
        self.entries.0.inspect(|store| self.effective(&store))
    }

    fn save(
        &self,
        mut settings: Settings,
        tray_display: Option<TrayDisplay>,
        mut apply: impl FnMut(bool) -> Result<(), String>,
    ) -> Result<(), String> {
        let _guard = self.update_guard()?;
        settings.validate()?;
        let previous = self.read()?;
        settings.tray_display = tray_display.clone().unwrap_or(previous.tray_display);
        settings.tray_fallback = if tray_display.is_some() {
            None
        } else {
            previous.tray_fallback
        };
        let changed = previous.hide_app_icon != settings.hide_app_icon;
        if changed {
            apply(settings.hide_app_icon)?;
        }
        if let Err(error) = self.entries.0.change(|store| {
            settings.reconcile_tray(&store.entries);
            store.settings = Some(settings);
            Ok(())
        }) {
            if changed {
                apply(previous.hide_app_icon).map_err(|rollback| {
                    format!("{error}；图标状态恢复失败，请重启应用：{rollback}")
                })?;
            }
            return Err(error);
        }
        Ok(())
    }

    fn tray_snapshot(&self) -> Result<(Settings, Vec<Entry>, bool), String> {
        let _guard = self.update_guard()?;
        let (settings, entries, fallback) = self.entries.0.inspect(|store| {
            let mut settings = self.effective(&store)?;
            let fallback = settings.reconcile_tray(&store.entries);
            Ok((settings, store.entries, fallback))
        })?;
        let changed = fallback
            && match self.entries.0.change_if(|store| {
                let mut effective = self.effective(store)?;
                if !effective.reconcile_tray(&store.entries) {
                    return Ok(false);
                }
                store.settings = Some(effective);
                Ok(true)
            }) {
                Ok(changed) => changed,
                Err(error) => {
                    eprintln!("保存菜单栏回退设置失败：{error}");
                    false
                }
            };
        Ok((settings, entries, changed))
    }
}

impl Settings {
    pub(crate) fn reconcile_tray(&mut self, entries: &[Entry]) -> bool {
        let TrayDisplay::Specific { entry_id } = &self.tray_display else {
            return false;
        };
        self.tray_fallback = Some(match entries.iter().find(|entry| &entry.id == entry_id) {
            Some(entry) if entry.archived == Some(true) => TrayFallback::Archived,
            Some(_) => return false,
            None => TrayFallback::Missing,
        });
        self.tray_display = TrayDisplay::Icon;
        true
    }
}

pub(crate) fn tray_snapshot(app: &AppHandle) -> Result<(Settings, Vec<Entry>), String> {
    let (settings, entries, changed) = app.state::<SettingsStore>().tray_snapshot()?;
    if changed {
        let _ = app.emit("settings-changed", ());
    }
    Ok((settings, entries))
}

pub fn init(app: &AppHandle) -> tauri::Result<()> {
    app.manage(SettingsStore::new(
        path(app)?,
        app.state::<EntryStore>().inner().clone(),
    ));
    let settings = app.state::<SettingsStore>().read().unwrap_or_default();
    crate::locale::apply(crate::locale::resolve(settings.language.as_deref()));
    Ok(())
}

fn path(app: &AppHandle) -> tauri::Result<PathBuf> {
    Ok(app.path().app_data_dir()?.join(SETTINGS_FILE))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsResponse {
    #[serde(flatten)]
    settings: Settings,
    resolved_language: crate::locale::Locale,
}

#[tauri::command]
pub async fn settings_get(app: AppHandle) -> Result<SettingsResponse, String> {
    tauri::async_runtime::spawn_blocking(move || {
        tray_snapshot(&app).map(|(settings, _)| SettingsResponse {
            resolved_language: crate::locale::resolve(settings.language.as_deref()),
            settings,
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

pub fn apply_startup_visibility(app: &AppHandle) {
    let result = app.state::<SettingsStore>().read().and_then(|settings| {
        if settings.hide_app_icon {
            apply_icon_visibility(app, true)?;
        }
        Ok(())
    });
    if let Err(error) = result {
        // 保留默认图标和托盘入口，让用户仍能打开设置处理错误。
        eprintln!("恢复应用图标设置失败：{error}");
    }
}

#[cfg(target_os = "windows")]
pub fn hide_app_icon(app: &AppHandle) -> bool {
    app.state::<SettingsStore>()
        .read()
        .map(|settings| settings.hide_app_icon)
        .unwrap_or(false)
}

pub(crate) fn apply_icon_visibility(app: &AppHandle, hidden: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let focused = app.webview_windows().into_values().find(|window| {
            window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false)
        });
        app.set_activation_policy(if hidden {
            tauri::ActivationPolicy::Accessory
        } else {
            tauri::ActivationPolicy::Regular
        })
        .map_err(|error| format!("无法切换 Dock 图标：{error}"))?;
        // 切换应用策略可能移走焦点，不应打断用户正在操作的设置窗口。
        if let Some(window) = focused {
            let _ = window.show();
            let _ = window.set_focus();
        }
    }
    #[cfg(target_os = "windows")]
    if let Some(window) = app.get_webview_window("config") {
        window
            .set_skip_taskbar(hidden)
            .map_err(|error| format!("无法切换任务栏图标：{error}"))?;
    }
    Ok(())
}

#[tauri::command]
pub async fn settings_set(
    app: AppHandle,
    mutation_id: Option<String>,
    settings: Settings,
    tray_display: Option<TrayDisplay>,
) -> Result<(), String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        handle
            .state::<SettingsStore>()
            .save(settings, tray_display, |hidden| {
                apply_icon_visibility(&handle, hidden)
            })
    })
    .await
    .map_err(|error| error.to_string())??;
    // 数据已经保存，广播失败不能被误报为写入失败。
    let _ = app.emit("settings-changed", mutation_id.as_deref());
    Ok(())
}

// 主界面窗口的边界（逻辑坐标），用于关闭后恢复
#[derive(Debug, Serialize, Deserialize)]
pub struct WindowBounds {
    #[serde(skip)]
    scale: f64,
    #[serde(skip)]
    zoom: f64,
    automatic: Option<bool>,
    #[serde(default)]
    monitor: Option<String>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

pub fn save_window_bounds(app: &AppHandle, window: &tauri::WebviewWindow) -> Result<(), String> {
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    if !scale.is_finite() || scale <= 0.0 {
        return Err("无效的窗口缩放比例".into());
    }
    let size = window.inner_size().map_err(|e| e.to_string())?;
    let position = window.outer_position().map_err(|e| e.to_string())?;

    let monitor = window.current_monitor().ok().flatten();
    let logical = size.to_logical::<f64>(scale);
    let automatic = monitor
        .as_ref()
        .and_then(WindowBounds::work_area)
        .map(|area| {
            let default = area.fit(None);
            (default.width - logical.width).abs() < 0.5
                && (default.height - logical.height).abs() < 0.5
        });
    let bounds = WindowBounds {
        scale,
        zoom: 1.,
        automatic,
        monitor: monitor.and_then(|m| m.name().cloned()),
        x: position.x as f64 / scale,
        y: position.y as f64 / scale,
        width: logical.width,
        height: logical.height,
    };
    let text = serde_json::to_string_pretty(&bounds).map_err(|e| e.to_string())?;

    let mut file = app.path().app_data_dir().expect("无法定位应用数据目录");
    fs::create_dir_all(&file).ok();
    file.push(WINDOW_STATE_FILE);
    let tmp = file.with_extension("json.tmp");
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &file).map_err(|e| e.to_string())?;
    Ok(())
}

impl WindowBounds {
    fn work_area(monitor: &tauri::Monitor) -> Option<Self> {
        let scale = monitor.scale_factor();
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let area = monitor.work_area();
        let origin = area.position.to_logical::<f64>(scale);
        let size = area.size.to_logical::<f64>(scale);
        Some(Self {
            scale,
            zoom: display_zoom(*monitor.size(), scale),
            automatic: None,
            monitor: monitor.name().cloned(),
            x: origin.x,
            y: origin.y,
            width: size.width,
            height: size.height,
        })
    }

    fn contains(&self, saved: &Self) -> bool {
        saved.x >= self.x
            && saved.x < self.x + self.width
            && saved.y >= self.y
            && saved.y < self.y + self.height
    }

    fn fit(&self, saved: Option<&Self>) -> Self {
        // 非覆盖式标题栏与边框占用额外的工作区。
        let (frame_w, frame_h) = if cfg!(target_os = "macos") {
            (0., 0.)
        } else {
            (16., 48.)
        };
        let available_w = (self.width - frame_w).max(375.);
        let available_h = (self.height - frame_h).max(520.);
        let zoom = fit_zoom(CONFIG, self.zoom, available_w, available_h).max(1.);
        // 旧状态只有尺寸，恰好等于旧默认值时才跟随屏幕升级。
        let manual = saved.filter(|b| !b.automatic.unwrap_or((b.width, b.height) == CONFIG));
        let width = manual
            .map_or((CONFIG.0 * zoom).round(), |b| b.width)
            .clamp(375., available_w);
        let height = manual
            .map_or((CONFIG.1 * zoom).round(), |b| b.height)
            .clamp(520., available_h);
        let dx = (self.width - width - frame_w).max(0.);
        let dy = (self.height - height - frame_h).max(0.);
        let anchor = saved.filter(|b| {
            self.contains(b)
                && (manual.is_some()
                    || ((b.width - width).abs() < 0.5 && (b.height - height).abs() < 0.5))
        });
        Self {
            scale: self.scale,
            zoom,
            automatic: Some(manual.is_none()),
            monitor: self.monitor.clone(),
            width,
            height,
            x: anchor.map_or(self.x + dx / 2., |b| b.x.min(self.x + dx)),
            y: anchor.map_or(self.y + dy / 2., |b| b.y.min(self.y + dy)),
        }
    }

    pub fn restore(&self, window: &tauri::WebviewWindow) -> tauri::Result<()> {
        let position = tauri::LogicalPosition::new(self.x, self.y);
        // Windows 的虚拟桌面坐标为物理像素，创建时的 DPI 可能属于另一块屏幕。
        #[cfg(target_os = "windows")]
        let position = position.to_physical::<i32>(self.scale);
        window.set_position(position)?;
        window.set_size(tauri::LogicalSize::new(self.width, self.height))?;
        window.set_position(position)
    }
}

pub fn load_window_bounds(app: &AppHandle) -> Option<WindowBounds> {
    let file = app.path().app_data_dir().ok()?.join(WINDOW_STATE_FILE);
    let saved = fs::read(file)
        .ok()
        .and_then(|data| serde_json::from_slice::<WindowBounds>(&data).ok())
        .filter(|b| b.width > 0. && b.height > 0.);
    let monitors = app.available_monitors().ok()?;
    let areas: Vec<_> = monitors
        .iter()
        .filter_map(WindowBounds::work_area)
        .collect();
    let target = saved.as_ref().and_then(|b| {
        areas
            .iter()
            .filter(|a| b.monitor.is_none() || a.monitor == b.monitor)
            .max_by_key(|a| a.contains(b))
            .filter(|a| b.monitor.is_some() || a.contains(b))
    });
    let primary = app
        .primary_monitor()
        .ok()
        .flatten()
        .as_ref()
        .and_then(WindowBounds::work_area);
    let area = target.or(primary.as_ref()).or(areas.first())?;
    Some(area.fit(saved.as_ref()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn restore_legacy_bounds_after_display_change() {
        let mut saved: WindowBounds =
            serde_json::from_str(r#"{"x":3200,"y":-600,"width":3840,"height":2160}"#).unwrap();
        let area = WindowBounds {
            scale: 2.,
            zoom: 1.,
            automatic: None,
            monitor: None,
            x: -1280.,
            y: 24.,
            width: 1280.,
            height: 800.,
        };
        let fit = area.fit(Some(&saved));
        assert_eq!((fit.x, fit.y), (-1280., 24.));
        assert!(fit.width <= area.width && fit.height <= area.height);
        saved.width = 780.;
        saved.height = 560.;
        assert_eq!(area.fit(Some(&saved)).x, area.fit(None).x);
        saved.x = -1200.;
        saved.y = 80.;
        assert_eq!(area.fit(Some(&saved)).x, -1200.);
    }

    #[test]
    fn automatic_and_manual_bounds_round_trip_across_displays() {
        let mut area = WindowBounds {
            scale: 1.,
            zoom: display_zoom(tauri::PhysicalSize::new(3840, 2160), 1.),
            automatic: None,
            monitor: None,
            x: -3840.,
            y: 30.,
            width: 3840.,
            height: 2100.,
        };
        let mut state: WindowBounds =
            serde_json::from_str(r#"{"x":0,"y":0,"width":780,"height":560}"#).unwrap();
        for _ in 0..5 {
            let next = area.fit(Some(&state));
            assert_eq!((next.width, next.height), (936., 672.));
            assert_eq!((next.x, next.y), (area.fit(None).x, area.fit(None).y));
            state = serde_json::from_str(&serde_json::to_string(&next).unwrap()).unwrap();
        }
        area.zoom = display_zoom(tauri::PhysicalSize::new(3840, 2160), 1.5);
        let next = area.fit(Some(&state));
        assert_eq!((next.width, next.height), (897., 644.));
        state.automatic = Some(false);
        state.width = 375.;
        state.height = 560.;
        assert_eq!(area.fit(Some(&state)).width, 375.);
        area.height = 650.;
        let fitted = area.fit(None);
        assert!(fitted.height <= 650. && fitted.width <= 906.);
    }

    fn save(
        store: &SettingsStore,
        settings: &Settings,
        apply: impl FnMut(bool) -> Result<(), String>,
    ) -> Result<(), String> {
        store.save(settings.clone(), None, apply)
    }

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static ID: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "timelet-settings-test-{}-{}",
                std::process::id(),
                ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn store(&self) -> SettingsStore {
            SettingsStore::new(
                self.0.join(SETTINGS_FILE),
                EntryStore::new(self.0.join("entries.json")),
            )
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn set_entries(store: &SettingsStore, entries: Vec<Entry>) {
        store
            .entries
            .0
            .change(|store| {
                store.entries = entries;
                Ok(())
            })
            .unwrap();
    }

    fn tray_entry(archived: bool) -> Entry {
        serde_json::from_value(serde_json::json!({
            "id": "trip",
            "name": "Trip",
            "entryType": "countdown",
            "date": "2026-12-09",
            "pinned": false,
            "archived": archived,
            "createdAt": "2026-12-08T12:00:00Z",
            "updatedAt": "2026-12-08T12:00:00Z"
        }))
        .unwrap()
    }

    #[test]
    fn legacy_settings_load_update_defaults_and_choices_survive_reload() {
        let fixture = Fixture::new();
        fs::write(fixture.0.join(SETTINGS_FILE), r#"{"theme":"dark"}"#).unwrap();
        let store = fixture.store();
        let mut settings = store.read().unwrap();
        assert_eq!(settings.update_channel, UpdateChannel::Stable);
        assert!(settings.auto_check_updates);
        assert_eq!(settings.update_mirror_mode, "auto");
        assert_eq!(settings.ignored_update_version, None);

        settings.update_channel = UpdateChannel::Beta;
        settings.auto_check_updates = false;
        settings.update_mirror_mode = "ghfast".into();
        settings.ignored_update_version = Some("0.2.0-beta.2".into());
        save(&store, &settings, |_| Ok(())).unwrap();
        assert_eq!(fixture.store().read().unwrap(), settings);
    }

    #[test]
    fn old_settings_default_to_icon_and_specific_selection_survives_reload() {
        let fixture = Fixture::new();
        fs::write(fixture.0.join(SETTINGS_FILE), r#"{"theme":"dark"}"#).unwrap();
        let store = fixture.store();
        let settings = store.read().unwrap();
        assert_eq!(settings.tray_display, TrayDisplay::Icon);
        assert_eq!(settings.tray_fallback, None);
        set_entries(&store, vec![tray_entry(false)]);
        let specific = TrayDisplay::Specific {
            entry_id: "trip".into(),
        };
        store
            .save(settings, Some(specific.clone()), |_| Ok(()))
            .unwrap();
        let disk = fixture.store().read().unwrap();
        assert_eq!(disk.tray_display, specific);
        assert_eq!(disk.theme.as_deref(), Some("dark"));
        assert_eq!(
            serde_json::to_value(disk.tray_display).unwrap(),
            serde_json::json!({"mode":"specific","entryId":"trip"})
        );
    }

    #[test]
    fn archive_and_delete_persist_the_reason_and_stale_settings_cannot_restore_the_target() {
        for (entries, reason) in [
            (vec![tray_entry(true)], TrayFallback::Archived),
            (Vec::new(), TrayFallback::Missing),
        ] {
            let fixture = Fixture::new();
            let store = fixture.store();
            set_entries(&store, vec![tray_entry(false)]);
            store
                .save(
                    Settings::default(),
                    Some(TrayDisplay::Specific {
                        entry_id: "trip".into(),
                    }),
                    |_| Ok(()),
                )
                .unwrap();
            let stale = store.read().unwrap();
            let live_path = fixture.0.join("entries.json");
            let saved = fs::read(&live_path).unwrap();
            fs::write(&live_path, "{broken").unwrap();
            assert!(store.tray_snapshot().is_err());
            assert_eq!(fs::read_to_string(&live_path).unwrap(), "{broken");
            fs::write(&live_path, saved).unwrap();
            set_entries(&store, entries);
            let (effective, _, changed) = store.tray_snapshot().unwrap();
            assert!(changed);
            assert_eq!(effective.tray_display, TrayDisplay::Icon);
            assert_eq!(effective.tray_fallback, Some(reason));

            let reloaded = fixture.store();
            save(&reloaded, &stale, |_| Ok(())).unwrap();
            let saved = reloaded.read().unwrap();
            assert_eq!(saved.tray_display, TrayDisplay::Icon);
            assert_eq!(saved.tray_fallback, Some(reason));
            reloaded
                .save(saved, Some(TrayDisplay::Recent), |_| Ok(()))
                .unwrap();
            let saved = reloaded.read().unwrap();
            assert_eq!(saved.tray_display, TrayDisplay::Recent);
            assert_eq!(saved.tray_fallback, None);
        }
    }

    #[test]
    fn selecting_an_already_missing_target_immediately_falls_back() {
        let fixture = Fixture::new();
        let store = fixture.store();
        store
            .save(
                Settings::default(),
                Some(TrayDisplay::Specific {
                    entry_id: "missing".into(),
                }),
                |_| Ok(()),
            )
            .unwrap();
        let saved = store.read().unwrap();
        assert_eq!(saved.tray_display, TrayDisplay::Icon);
        assert_eq!(saved.tray_fallback, Some(TrayFallback::Missing));
    }

    #[test]
    fn missing_icon_setting_defaults_to_visible_and_choice_survives_reload() {
        let fixture = Fixture::new();
        fs::write(fixture.0.join(SETTINGS_FILE), r#"{"theme":"dark"}"#).unwrap();
        let store = fixture.store();
        let mut settings = store.read().unwrap();
        assert!(!settings.hide_app_icon);
        settings.hide_app_icon = true;
        save(&store, &settings, |_| Ok(())).unwrap();
        let reloaded = fixture.store().read().unwrap();
        assert!(reloaded.hide_app_icon);
        assert_eq!(reloaded.theme.as_deref(), Some("dark"));
    }

    #[test]
    fn system_failure_keeps_saved_settings_and_other_saves_do_not_toggle_icon() {
        let fixture = Fixture::new();
        let store = fixture.store();
        let mut settings = Settings {
            hide_app_icon: true,
            ..Settings::default()
        };
        assert!(save(&store, &settings, |_| Err("系统拒绝切换".into())).is_err());
        assert!(!store.read().unwrap().hide_app_icon);
        settings.hide_app_icon = false;
        settings.theme = Some("dark".into());
        save(&store, &settings, |_| panic!("主题保存不应重复切换图标")).unwrap();
    }

    #[test]
    fn save_failure_restores_icon_and_rollback_failure_is_reported() {
        let fixture = Fixture::new();
        let store = fixture.store();
        save(&store, &Settings::default(), |_| Ok(())).unwrap();
        fs::create_dir(fixture.0.join("entries.json.bak.tmp")).unwrap();
        let settings = Settings {
            hide_app_icon: true,
            ..Settings::default()
        };
        let mut applied = Vec::new();
        assert!(save(&store, &settings, |hidden| {
            applied.push(hidden);
            Ok(())
        })
        .is_err());
        assert_eq!(applied, vec![true, false]);
        assert!(!fixture.store().read().unwrap().hide_app_icon);
        let error = save(&store, &settings, |hidden| {
            if hidden {
                Ok(())
            } else {
                Err("系统拒绝恢复".into())
            }
        })
        .unwrap_err();
        assert!(error.contains("图标状态恢复失败，请重启应用"));
    }

    #[test]
    fn unreadable_or_invalid_settings_do_not_change_system_icon() {
        let fixture = Fixture::new();
        let store = fixture.store();
        let mut settings = Settings {
            hide_app_icon: true,
            ..Settings::default()
        };
        settings.panel_limit = 0;
        assert!(save(&store, &settings, |_| panic!("无效设置不应改变图标")).is_err());
        settings.panel_limit = 6;
        fs::write(fixture.0.join(SETTINGS_FILE), "{broken").unwrap();
        assert!(save(&store, &settings, |_| panic!("读取失败不应改变图标")).is_err());
        assert_eq!(
            fs::read_to_string(fixture.0.join(SETTINGS_FILE)).unwrap(),
            "{broken"
        );
    }
}

#[test]
fn language_migrates_and_round_trips() {
    let mut settings: Settings = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
    assert_eq!(settings.language, None);
    for language in [None, Some("zh-CN"), Some("en-US"), Some("system")] {
        settings.language = language.map(str::to_owned);
        settings.validate().unwrap();
        let json = serde_json::to_value(&settings).unwrap();
        assert_eq!(serde_json::from_value::<Settings>(json).unwrap(), settings);
    }
    settings.language = Some("fr".into());
    assert!(settings.validate().is_err());
}
