use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_autostart::ManagerExt;
use tauri_plugin_opener::OpenerExt;

use crate::{
    persistence::{DataFile, Document},
    settings::{self, Settings, SettingsStore, TrayDisplay},
    storage::{EntryStore, Store},
};

const FORMAT: &str = "timelet-backup";
const VERSION: u32 = 1;
const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Backup {
    format: String,
    version: u32,
    exported_at: DateTime<Utc>,
    data: Store,
}

impl Backup {
    fn parse(json: &str) -> Result<Store, String> {
        if json.len() > MAX_BYTES {
            return Err(
                crate::locale::tr("备份文件超过 32 MiB", "The backup exceeds 32 MiB.").into(),
            );
        }
        let backup: Self = serde_json::from_str(json).map_err(|error| error.to_string())?;
        if backup.format != FORMAT || backup.version != VERSION {
            return Err(crate::locale::tr(
                "无法识别备份格式或版本",
                "Unknown backup format or version.",
            )
            .into());
        }
        validate_shape(&serde_json::from_str(json).map_err(|error| error.to_string())?)?;
        validate(&backup.data)?;
        Ok(backup.data)
    }

    fn write(data: Store, folder: &Path, prefix: &str) -> Result<PathBuf, String> {
        validate(&data)?;
        let backup = Self {
            format: FORMAT.into(),
            version: VERSION,
            exported_at: Utc::now(),
            data,
        };
        let bytes = serde_json::to_vec_pretty(&backup).map_err(|error| error.to_string())?;
        if bytes.len() > MAX_BYTES {
            return Err(
                crate::locale::tr("备份文件超过 32 MiB", "The backup exceeds 32 MiB.").into(),
            );
        }
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let file = folder.join(format!(
            "{prefix}-{}-{}-{}.json",
            backup.exported_at.format("%Y%m%dT%H%M%S%.9fZ"),
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed),
        ));
        DataFile::<Store>::publish_new(&file, &bytes)
            .map_err(|error| format!("{}：{error}", file.display()))?;
        Ok(file)
    }
}

fn validate_shape(json: &serde_json::Value) -> Result<(), String> {
    use serde_json::Value;

    fn object_list(value: Option<&Value>) -> bool {
        value
            .and_then(Value::as_array)
            .is_some_and(|items| items.iter().all(Value::is_object))
    }

    // Serde structs also accept positional arrays. The public format uses named fields,
    // and all portable non-optional settings must be present even on older destinations.
    let data = json
        .get("data")
        .and_then(Value::as_object)
        .ok_or(crate::locale::tr(
            "备份数据必须是对象",
            "Backup data must be an object.",
        ))?;
    let settings = data
        .get("settings")
        .and_then(Value::as_object)
        .ok_or(crate::locale::tr(
            "设置必须是对象",
            "Settings must be an object.",
        ))?;
    for key in [
        "launchAtLogin",
        "hideAppIcon",
        "showExpired",
        "panelLimit",
        "trayDisplay",
    ] {
        if !settings.contains_key(key) {
            return Err(format!(
                "{} {key}",
                crate::locale::tr("备份缺少设置字段", "Missing backup setting")
            ));
        }
    }

    let entries = data
        .get("entries")
        .and_then(Value::as_array)
        .ok_or(crate::locale::tr(
            "备份条目必须是数组",
            "Backup entries must be an array.",
        ))?;
    if entries.iter().any(|entry| {
        !entry.is_object()
            || entry
                .get("notification")
                .is_some_and(|rule| !rule.is_null() && !rule.is_object())
    }) || data
        .get("groups")
        .is_some_and(|groups| !object_list(Some(groups)))
        || !object_list(
            data.get("reminderState")
                .and_then(|state| state.get("occurrences")),
        )
    {
        return Err(crate::locale::tr(
            "备份条目、分组或提醒必须使用具名字段",
            "Backup entries, groups and reminders require named fields.",
        )
        .into());
    }
    Ok(())
}

fn validate(store: &Store) -> Result<(), String> {
    store.validate()?;
    let settings = store.settings.as_ref().ok_or(crate::locale::tr(
        "备份缺少设置",
        "Missing backup settings.",
    ))?;
    if let TrayDisplay::Specific { entry_id } = &settings.tray_display {
        if settings.tray_fallback.is_some()
            || !store
                .entries
                .iter()
                .any(|entry| entry.id == *entry_id && entry.archived != Some(true))
        {
            return Err(crate::locale::tr("菜单栏条目引用无效", "Invalid menu bar entry.").into());
        }
    } else if settings.tray_display == TrayDisplay::Recent && settings.tray_fallback.is_some() {
        return Err(crate::locale::tr("菜单栏回退状态无效", "Invalid menu bar fallback.").into());
    }
    for entry in &store.entries {
        if entry.id.trim().is_empty()
            || entry.id.contains('\0')
            || entry.name.trim().is_empty()
            || entry.name.contains('\0')
            || !matches!(
                entry.display_unit.as_deref(),
                None | Some("day" | "week" | "month" | "year")
            )
            || entry.time.as_ref().is_some_and(|time| {
                time.bytes()
                    .enumerate()
                    .any(|(index, byte)| index != 2 && !byte.is_ascii_digit())
            })
            || [&entry.created_at, &entry.updated_at]
                .iter()
                .any(|stamp| stamp.trim().is_empty() || stamp.contains('\0'))
        {
            return Err(format!(
                "条目「{}」的标识、名称、单位或时间戳无效",
                entry.name
            ));
        }
    }
    Ok(())
}

fn snapshot(mut store: Store, settings: &SettingsStore) -> Result<Store, String> {
    let mut effective = settings.effective(&store)?;
    effective.reconcile_tray(&store.entries);
    store.settings = Some(effective);
    Ok(store)
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Strategy {
    Merge,
    Replace,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Counts {
    added: usize,
    conflicts: usize,
    overwritten: usize,
    removed: usize,
}

#[derive(Default, Serialize)]
struct OccurrenceCounts {
    completed: usize,
    snoozed: usize,
    pending: usize,
}

fn occurrence_counts(store: &Store) -> OccurrenceCounts {
    let mut counts = OccurrenceCounts::default();
    for row in &store.reminder_state.occurrences {
        if row.status == crate::reminders::OccurrenceStatus::Completed {
            counts.completed += 1;
        } else if row.effective_at > row.planned_at {
            counts.snoozed += 1;
        } else {
            counts.pending += 1;
        }
    }
    counts
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    token: String,
    entries: Counts,
    groups: Counts,
    replace_group_additions: usize,
    local_occurrences: OccurrenceCounts,
    incoming_occurrences: OccurrenceCounts,
    changed_occurrences: usize,
}

struct Prepared {
    token: String,
    baseline: Store,
    incoming: Store,
}

#[derive(Default)]
pub struct ImportPreview(Mutex<PendingPreview>);

#[derive(Default)]
struct PendingPreview {
    generation: u64,
    prepared: Option<Prepared>,
}

impl ImportPreview {
    fn reset(&self) -> Result<u64, String> {
        let (generation, previous) = {
            let mut state = self.0.lock().map_err(|error| error.to_string())?;
            state.generation += 1;
            (state.generation, state.prepared.take())
        };
        drop(previous);
        Ok(generation)
    }

    pub(crate) fn clear(&self) {
        let _ = self.reset();
    }

    fn install(&self, generation: u64, prepared: Prepared) -> Result<(), String> {
        let mut state = self.0.lock().map_err(|error| error.to_string())?;
        if state.generation != generation {
            return Err(crate::locale::tr(
                "导入预览已失效，请重新选择文件",
                "Preview expired. Select the file again.",
            )
            .into());
        }
        state.prepared = Some(prepared);
        Ok(())
    }

    fn take(&self, token: &str) -> Result<Option<Prepared>, String> {
        let mut state = self.0.lock().map_err(|error| error.to_string())?;
        Ok(match state.prepared.as_ref() {
            Some(preview) if preview.token == token => state.prepared.take(),
            _ => None,
        })
    }
}

fn summarize(current: &Store, incoming: &Store, token: String) -> Preview {
    let mut entries = Counts::default();
    let current_entries: HashMap<_, _> = current
        .entries
        .iter()
        .map(|entry| (&entry.id, entry))
        .collect();
    let incoming_entries: HashSet<_> = incoming.entries.iter().map(|entry| &entry.id).collect();
    for entry in &incoming.entries {
        match current_entries.get(&entry.id) {
            Some(previous) => {
                entries.conflicts += 1;
                entries.overwritten += usize::from(*previous != entry);
            }
            None => entries.added += 1,
        }
    }
    entries.removed = current_entries
        .keys()
        .filter(|id| !incoming_entries.contains(*id))
        .count();

    let mut groups = Counts::default();
    let current_groups: HashMap<_, _> = current
        .groups
        .iter()
        .map(|group| (&group.id, group))
        .collect();
    let current_names: HashSet<_> = current
        .groups
        .iter()
        .map(|group| group.name.to_lowercase())
        .collect();
    let incoming_groups: HashSet<_> = incoming.groups.iter().map(|group| &group.id).collect();
    let mut replace_group_additions = 0;
    for group in &incoming.groups {
        if !current_groups.contains_key(&group.id) {
            replace_group_additions += 1;
        }
        if current_names.contains(&group.name.to_lowercase())
            || current_groups.contains_key(&group.id)
        {
            groups.conflicts += 1;
        } else {
            groups.added += 1;
        }
        groups.overwritten += usize::from(
            current_groups
                .get(&group.id)
                .is_some_and(|old| *old != group),
        );
    }
    groups.removed = current_groups
        .keys()
        .filter(|id| !incoming_groups.contains(*id))
        .count();
    // 同样的总数可能对应不同计划、稍后时间或投递状态。
    let mut rows: HashMap<_, _> = current
        .reminder_state
        .occurrences
        .iter()
        .map(|o| (&o.id, o))
        .collect();
    let changed = incoming
        .reminder_state
        .occurrences
        .iter()
        .filter(|o| rows.remove(&o.id) != Some(*o))
        .count();
    Preview {
        token,
        entries,
        groups,
        replace_group_additions,
        local_occurrences: occurrence_counts(current),
        incoming_occurrences: occurrence_counts(incoming),
        changed_occurrences: changed + rows.len(),
    }
}

fn merge(mut current: Store, mut incoming: Store) -> Store {
    let mut ids: HashSet<_> = current
        .groups
        .iter()
        .map(|group| group.id.clone())
        .collect();
    let mut names: HashMap<_, _> = current
        .groups
        .iter()
        .map(|group| (group.name.to_lowercase(), group.id.clone()))
        .collect();
    let mut redirect = HashMap::new();
    for group in incoming.groups {
        if ids.contains(&group.id) {
            continue;
        }
        let name = group.name.to_lowercase();
        if let Some(local_id) = names.get(&name) {
            redirect.insert(group.id, local_id.clone());
        } else {
            ids.insert(group.id.clone());
            names.insert(name, group.id.clone());
            current.groups.push(group);
        }
    }

    let local_ids: HashSet<_> = current
        .entries
        .iter()
        .map(|entry| entry.id.clone())
        .collect();
    let mut added = HashSet::new();
    for mut entry in incoming.entries {
        if local_ids.contains(&entry.id) {
            continue;
        }
        if let Some(id) = entry.group_id.as_ref().and_then(|id| redirect.get(id)) {
            entry.group_id = Some(id.clone());
        }
        added.insert(entry.id.clone());
        current.entries.push(entry);
    }
    current.reminder_state.occurrences.extend(
        incoming
            .reminder_state
            .occurrences
            .drain(..)
            .filter(|record| added.contains(&record.entry_id)),
    );
    if current.near_isle_entry_id.is_none() {
        current.near_isle_entry_id = incoming.near_isle_entry_id.filter(|id| added.contains(id));
    }
    current
}

fn restore(
    live: &DataFile<Store>,
    prepared: Prepared,
    strategy: Strategy,
    folder: &Path,
    settings: &SettingsStore,
) -> Result<(PathBuf, Settings, Settings), String> {
    let mut result = None;
    live.change(|store| {
        let baseline = prepared.baseline;
        let current = snapshot(store.clone(), settings)?;
        if matches!(strategy,Strategy::Replace) && current.reminder_state.occurrences != baseline.reminder_state.occurrences {
            return Err(crate::locale::tr("提醒记录已变化，未替换数据。请重新选择文件，核对差异后再确认。","Reminder records changed. Nothing was replaced. Select the file again to review and confirm the changes.").into());
        }
        if current.entries != baseline.entries
            || current.groups != baseline.groups
            || current.settings != baseline.settings
            || current.near_isle_entry_id != baseline.near_isle_entry_id
            || current.reminder_state.paused_until != baseline.reminder_state.paused_until
        {
            return Err(crate::locale::tr(
                "本地数据已变化，请重新选择文件预览",
                "Local data changed. Select the file again to preview.",
            )
            .into());
        }
        let mut next = match strategy {
            Strategy::Merge => merge(current.clone(), prepared.incoming),
            Strategy::Replace => prepared.incoming,
        };
        // A stale open editor must not match a different imported entry with the same edit token.
        let old: HashMap<_, _> = current
            .entries
            .iter()
            .map(|entry| (&entry.id, entry))
            .collect();
        for entry in &mut next.entries {
            if old
                .get(&entry.id)
                .is_some_and(|old| *old != entry && old.updated_at == entry.updated_at)
            {
                entry.updated_at = Utc::now().to_rfc3339();
            }
        }
        validate(&next)?;
        let file = Backup::write(current.clone(), folder, "before-import")?;
        // Publish the restored entries, reminder state and settings in a single rename.
        let before = current.settings.ok_or(crate::locale::tr(
            "当前设置缺失",
            "Missing current settings.",
        ))?;
        let after = next.settings.clone().ok_or(crate::locale::tr(
            "导入设置缺失",
            "Missing imported settings.",
        ))?;
        *store = next;
        result = Some((file, before, after));
        Ok(())
    })?;
    result.ok_or_else(|| "导入事务未返回结果".into())
}

fn folder(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?
        .join("backups"))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedBackup {
    path: String,
    warnings: Vec<String>,
}

#[tauri::command]
pub async fn backup_export(app: AppHandle) -> Result<SavedBackup, String> {
    tauri::async_runtime::spawn_blocking(move || export(&app))
        .await
        .map_err(|error| error.to_string())?
}

fn export(app: &AppHandle) -> Result<SavedBackup, String> {
    let live = app.state::<EntryStore>();
    let settings = app.state::<SettingsStore>();
    let folder = folder(app)?;
    let current = live.0.inspect(|store| snapshot(store, &settings))?;
    let path = Backup::write(current, &folder, FORMAT)?;
    let warnings = app
        .opener()
        .reveal_item_in_dir(&path)
        .err()
        .map(|error| error.to_string())
        .into_iter()
        .collect();
    Ok(SavedBackup {
        path: path.to_string_lossy().into_owned(),
        warnings,
    })
}

#[tauri::command]
pub async fn backup_open_folder(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let folder = folder(&app)?;
        fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        app.opener()
            .open_path(folder.to_string_lossy(), None::<&str>)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn backup_preview(
    app: AppHandle,
    window: tauri::WebviewWindow,
    json: String,
) -> Result<Preview, String> {
    let generation = app.state::<ImportPreview>().reset()?;
    tauri::async_runtime::spawn_blocking(move || {
        // The close event invalidates a preview while parsing is in progress.
        window.is_visible().map_err(|error| error.to_string())?;
        prepare(&app, json, generation)
    })
    .await
    .map_err(|error| error.to_string())?
}

fn prepare(app: &AppHandle, json: String, generation: u64) -> Result<Preview, String> {
    let live = app.state::<EntryStore>();
    let settings = app.state::<SettingsStore>();
    let incoming = Backup::parse(&json)?;
    let baseline = live.0.inspect(|store| snapshot(store, &settings))?;
    let token = generation.to_string();
    let preview = summarize(&baseline, &incoming, token.clone());
    app.state::<ImportPreview>().install(
        generation,
        Prepared {
            token,
            baseline,
            incoming,
        },
    )?;
    Ok(preview)
}

#[tauri::command]
pub fn backup_cancel_preview(state: State<'_, ImportPreview>, token: String) -> Result<(), String> {
    drop(state.take(&token)?);
    Ok(())
}

#[tauri::command]
pub async fn backup_import(
    app: AppHandle,
    token: String,
    strategy: Strategy,
) -> Result<SavedBackup, String> {
    tauri::async_runtime::spawn_blocking(move || import(&app, token, strategy))
        .await
        .map_err(|error| error.to_string())?
}

fn import(app: &AppHandle, token: String, strategy: Strategy) -> Result<SavedBackup, String> {
    let live = app.state::<EntryStore>();
    let settings = app.state::<SettingsStore>();
    let prepared = app
        .state::<ImportPreview>()
        .take(&token)?
        .ok_or(crate::locale::tr(
            "导入预览已失效，请重新选择文件",
            "Preview expired. Select the file again.",
        ))?;
    let guard = settings.update_guard()?;
    let (path, before, after) = restore(&live.0, prepared, strategy, &folder(app)?, &settings)?;
    let mut warnings = Vec::new();
    if before.hide_app_icon != after.hide_app_icon {
        if let Err(error) = settings::apply_icon_visibility(app, after.hide_app_icon) {
            warnings.push(error);
        }
    }
    if matches!(strategy, Strategy::Replace) {
        let launch = app.autolaunch();
        let result =
            launch
                .is_enabled()
                .and_then(|enabled| match (enabled, after.launch_at_login) {
                    (false, true) => launch.enable(),
                    (true, false) => launch.disable(),
                    _ => Ok(()),
                });
        if let Err(error) = result {
            warnings.push(error.to_string());
        }
    }
    drop(guard);
    let _ = app.emit("entries-changed", ());
    let _ = app.emit("settings-changed", ());
    Ok(SavedBackup {
        path: path.to_string_lossy().into_owned(),
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_invalidates_late_parses_and_cancellation_matches_only_its_token() {
        let preview = ImportPreview::default();
        let prepared = |generation: u64| Prepared {
            token: generation.to_string(),
            baseline: Store::default(),
            incoming: Store::default(),
        };
        let closed = preview.reset().unwrap();
        preview.clear();
        let current = preview.reset().unwrap();
        preview.install(current, prepared(current)).unwrap();
        assert!(preview.install(closed, prepared(closed)).is_err());
        assert!(preview.take(&closed.to_string()).unwrap().is_none());
        assert!(preview.take(&current.to_string()).unwrap().is_some());
        assert!(preview.take(&current.to_string()).unwrap().is_none());
    }
    use crate::reminders::{Occurrence, OccurrenceStatus};
    use serde_json::json;

    struct Fixture {
        root: PathBuf,
        live: EntryStore,
        settings: SettingsStore,
    }

    impl Fixture {
        fn new() -> Self {
            static ID: AtomicU64 = AtomicU64::new(0);
            let root = std::env::temp_dir().join(format!(
                "timelet-backup-test-{}-{}",
                std::process::id(),
                ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            let live = EntryStore::new(root.join("entries.json"));
            let settings = SettingsStore::new(root.join("settings.json"), live.clone());
            Self {
                root,
                live,
                settings,
            }
        }

        fn persist(&self, store: Store) {
            self.live
                .0
                .change(|current| {
                    *current = store;
                    Ok(())
                })
                .unwrap();
        }

        fn prepare(&self, incoming: Store) -> Prepared {
            let baseline = self
                .live
                .0
                .inspect(|store| snapshot(store, &self.settings))
                .unwrap();
            Prepared {
                token: "test".into(),
                baseline,
                incoming,
            }
        }

        fn apply(&self, prepared: Prepared, strategy: Strategy) -> Result<PathBuf, String> {
            restore(
                &self.live.0,
                prepared,
                strategy,
                &self.root.join("backups"),
                &self.settings,
            )
            .map(|(path, _, _)| path)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn sample() -> Store {
        let mut store: Store = serde_json::from_value(json!({
            "schema_version": 4,
            "entries": [
                {"id":"trip","name":"Trip","entryType":"countdown","date":"2026-12-10",
                 "time":"09:00","repeat":"weekly","groupId":"travel","pinned":true,
                 "notification":{"revision":"trip-rule","enabledAt":"2026-12-09T00:00:00Z","countdownStages":true},
                 "displayUnit":"week","note":"Train","sortIndex":1,
                 "createdAt":"2026-12-09T00:00:00Z","updatedAt":"2026-12-09T00:00:00Z"},
                {"id":"old","name":"Archived","entryType":"elapsed","date":"2026-12-07","groupId":"travel",
                 "pinned":false,"archived":true,"createdAt":"2026-12-07T00:00:00Z","updatedAt":"2026-12-08T00:00:00Z"}
            ],
            "groups": [{"id":"travel","name":"Travel"}],
            "nearIsleEntryId":"trip",
            "reminderState":{"pausedUntil":"2026-12-12T00:00:00Z","occurrences":[]},
            "settings": {"launchAtLogin":true,"hideAppIcon":true,"showExpired":false,"panelLimit":8,
                         "theme":"dark","trayDisplay":{"mode":"specific","entryId":"trip"}}
        })).unwrap();
        let mut occurrence = Occurrence::new(
            "trip".into(),
            "trip-rule".into(),
            "2026-12-10T09:00:00Z".parse().unwrap(),
        )
        .unwrap();
        occurrence.status = OccurrenceStatus::Completed;
        store.reminder_state.occurrences.push(occurrence);
        store
    }

    fn read_backup(path: &Path) -> Store {
        Backup::parse(&fs::read_to_string(path).unwrap()).unwrap()
    }

    #[test]
    fn export_and_replace_round_trip_and_rollback_restore_durable_snapshots() {
        let fixture = Fixture::new();
        let initial = sample();
        fixture.persist(initial.clone());
        let export = Backup::write(initial.clone(), &fixture.root, FORMAT).unwrap();
        let target = Fixture::new();
        fs::write(target.root.join("settings.json"), r#"{"theme":"light"}"#).unwrap();
        let rollback = target
            .apply(target.prepare(read_backup(&export)), Strategy::Replace)
            .unwrap();
        let actual = target.live.0.read().unwrap();
        assert_eq!(actual.entries, initial.entries);
        assert_eq!(actual.groups, initial.groups);
        assert_eq!(actual.near_isle_entry_id, initial.near_isle_entry_id);
        assert_eq!(actual.reminder_state, initial.reminder_state);
        assert_eq!(actual.settings, initial.settings);

        let old = read_backup(&rollback);
        assert!(old.entries.is_empty());
        assert_eq!(
            old.settings.as_ref().unwrap().theme.as_deref(),
            Some("light")
        );
        target
            .apply(target.prepare(old), Strategy::Replace)
            .unwrap();
        assert!(target.live.0.read().unwrap().entries.is_empty());
        assert_eq!(
            fs::read_to_string(target.root.join("settings.json")).unwrap(),
            r#"{"theme":"light"}"#
        );
        assert!(rollback.is_file());
    }

    #[test]
    fn merge_preserves_conflicts_relinks_groups_and_ignores_imported_settings() {
        let current = sample();
        let mut incoming = sample();
        incoming.entries[0].name = "Conflict".into();
        incoming.entries[1].id = "new".into();
        incoming.groups[0].id = "same-name".into();
        incoming
            .entries
            .iter_mut()
            .for_each(|entry| entry.group_id = Some("same-name".into()));
        incoming.settings.as_mut().unwrap().theme = Some("light".into());
        let counts = summarize(&current, &incoming, "test".into());
        assert_eq!(
            (
                counts.entries.added,
                counts.entries.conflicts,
                counts.entries.overwritten,
                counts.entries.removed
            ),
            (1, 1, 1, 1)
        );
        assert_eq!(
            (
                counts.groups.added,
                counts.groups.conflicts,
                counts.replace_group_additions,
                counts.groups.removed
            ),
            (0, 1, 1, 1)
        );
        let fixture = Fixture::new();
        fixture.persist(current.clone());
        let rollback = fixture
            .apply(fixture.prepare(incoming), Strategy::Merge)
            .unwrap();
        let merged = fixture.live.0.read().unwrap();
        assert_eq!(&merged.entries[..2], current.entries.as_slice());
        assert_eq!(merged.entries[2].group_id.as_deref(), Some("travel"));
        assert_eq!(merged.groups, current.groups);
        assert_eq!(merged.settings, current.settings);
        assert_eq!(merged.reminder_state, current.reminder_state);
        assert_eq!(read_backup(&rollback).entries, current.entries);
    }

    #[test]
    fn invalid_and_corrupt_backups_cannot_modify_live_or_produce_rollback() {
        let fixture = Fixture::new();
        let initial = sample();
        fixture.persist(initial.clone());
        let path = fixture.root.join("entries.json");
        let before = fs::read(&path).unwrap();
        let backup = Backup::write(initial, &fixture.root, FORMAT).unwrap();
        let json = fs::read_to_string(backup).unwrap();
        assert!(Backup::parse("{broken").is_err());
        assert!(Backup::parse(&json.replace(r#""version": 1"#, r#""version": 2"#)).is_err());
        assert!(Backup::parse(
            &json.replace(r#""name": "Trip""#, r#""name": "Trip", "id": "again""#)
        )
        .is_err());
        assert!(Backup::parse(&json.replace("2026-12-10", "2026-02-30")).is_err());
        assert!(Backup::parse(&json.replace(r#""panelLimit": 8"#, r#""panelLimit": 0"#)).is_err());
        assert!(Backup::parse(&json.replace(r#""panelLimit": 8,"#, "")).is_err());
        assert!(
            Backup::parse(&json.replace(r#""entryId": "trip""#, r#""entryId": "missing""#))
                .is_err()
        );
        assert_eq!(fs::read(path).unwrap(), before);
        assert!(!fixture.root.join("backups").exists());
    }

    #[test]
    fn positional_struct_arrays_are_rejected() {
        let fixture = Fixture::new();
        let path = Backup::write(sample(), &fixture.root, FORMAT).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();

        let mut malformed = json.clone();
        malformed["data"]["groups"] = json!([["travel", "Travel"]]);
        assert!(Backup::parse(&malformed.to_string()).is_err());

        let mut malformed = json;
        malformed["data"]["settings"] = json!([
            true, true, false, "dark", 8, {"mode":"specific","entryId":"trip"}, null
        ]);
        assert!(Backup::parse(&malformed.to_string()).is_err());
    }

    #[test]
    fn replace_invalidates_preview_on_occurrence_only_changes_but_merge_preserves_them() {
        for change in ["complete", "snooze", "delivery", "remove"] {
            let fixture = Fixture::new();
            let mut old = sample();
            old.reminder_state.occurrences[0].status = OccurrenceStatus::Pending;
            fixture.persist(old.clone());
            let replace = fixture.prepare(old.clone());
            let merge = fixture.prepare(old.clone());
            let mut changed = old;
            let row = &mut changed.reminder_state.occurrences[0];
            match change {
                "complete" => row.status = OccurrenceStatus::Completed,
                "snooze" => row.effective_at += chrono::Duration::minutes(5),
                "delivery" => row.delivery = crate::reminders::DeliveryStatus::Submitted,
                _ => changed.reminder_state.occurrences.clear(),
            }
            let preview = summarize(&changed, &replace.incoming, "test".into());
            assert_eq!(preview.changed_occurrences, 1);
            assert_eq!(preview.incoming_occurrences.pending, 1);
            assert_eq!(
                preview.local_occurrences.snoozed,
                usize::from(change == "snooze")
            );
            assert_eq!(
                preview.local_occurrences.completed,
                usize::from(change == "complete")
            );
            fixture.persist(changed.clone());
            assert!(
                fixture.apply(replace, Strategy::Replace).is_err(),
                "{change}"
            );
            assert!(!fixture.root.join("backups").exists());
            fixture.apply(merge, Strategy::Merge).unwrap();
            assert_eq!(
                fixture.live.list().unwrap().reminder_state,
                changed.reminder_state
            );
        }
    }

    #[test]
    fn stale_preview_and_failed_backup_leave_live_data_unchanged() {
        let fixture = Fixture::new();
        fixture.persist(sample());
        let stale = fixture.prepare(sample());
        let mut changed = sample();
        changed.entries[0].name = "A new local title".into();
        fixture.persist(changed);
        let path = fixture.root.join("entries.json");
        let before = fs::read(&path).unwrap();
        assert!(fixture.apply(stale, Strategy::Replace).is_err());
        assert!(!fixture.root.join("backups").exists());
        fs::write(fixture.root.join("backups"), "blocked").unwrap();
        assert!(fixture
            .apply(fixture.prepare(sample()), Strategy::Replace)
            .is_err());
        assert_eq!(fs::read(path).unwrap(), before);
    }

    #[test]
    fn failed_live_replace_keeps_original_and_reimportable_rollback() {
        let fixture = Fixture::new();
        let original = sample();
        fixture.persist(original.clone());
        let path = fixture.root.join("entries.json");
        let before = fs::read(&path).unwrap();
        fs::create_dir(fixture.root.join("entries.json.tmp")).unwrap();
        let mut replacement = sample();
        replacement.entries[0].name = "Replacement".into();
        assert!(fixture
            .apply(fixture.prepare(replacement), Strategy::Replace)
            .is_err());
        assert_eq!(fs::read(path).unwrap(), before);
        let backups = fixture.root.join("backups");
        let rollback = fs::read_dir(backups)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(read_backup(&rollback).entries, original.entries);
    }
}
