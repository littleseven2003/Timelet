use std::{
    fs,
    io::Write,
    path::{Component, Path, PathBuf},
    sync::Mutex,
};

use serde::{de::DeserializeOwned, Serialize};

// 一次解析的结果：当前版本直接使用，旧版本同时给出永久备份文件名。
pub enum Parsed<T> {
    Current(T),
    Migrated(T, &'static str),
}

// 当前版本内容无法识别与旧版本迁移失败需要不同提示，避免把损坏文件误报为迁移失败。
pub enum ParseError {
    Current(String),
    Migration(String),
}

impl ParseError {
    pub fn current(error: impl std::fmt::Display) -> Self {
        Self::Current(error.to_string())
    }

    pub fn migration(error: impl std::fmt::Display) -> Self {
        Self::Migration(error.to_string())
    }
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Current(error) | Self::Migration(error) => formatter.write_str(error),
        }
    }
}

pub trait Document: Default + Serialize + DeserializeOwned {
    fn validate(&self) -> Result<(), String>;

    // 当前版本只反序列化一次；需要识别版本或兼容旧结构的文档再覆盖此方法。
    fn parse(bytes: &[u8]) -> Result<Parsed<Self>, ParseError> {
        serde_json::from_slice(bytes)
            .map(Parsed::Current)
            .map_err(ParseError::current)
    }
}

// 同一文件的读取、校验、迁移、备份和替换必须在同一把锁内，磁盘始终是唯一事实来源。
pub struct DataFile<T> {
    path: PathBuf,
    lock: Mutex<()>,
    document: std::marker::PhantomData<T>,
}

struct Snapshot<T> {
    value: T,
    // 文件存在时的原始字节，用于日常备份与迁移备份。
    original: Option<Vec<u8>>,
    // 命中迁移钩子时的永久备份文件名。
    backup: Option<&'static str>,
}

impl<T: Document> DataFile<T> {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
            document: std::marker::PhantomData,
        }
    }

    fn load(&self) -> Result<Snapshot<T>, String> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Snapshot {
                    value: T::default(),
                    original: None,
                    backup: None,
                });
            }
            Err(error) => {
                return Err(self.error(
                    crate::locale::tr(
                        "读取失败，原文件未被覆盖",
                        "Could not read the file. The original is intact.",
                    ),
                    error,
                ))
            }
        };
        // 当前版本一次解析完成；旧版本由各自的 parse 覆盖返回迁移值与永久备份名。
        let (value, backup) = match T::parse(&bytes) {
            Ok(Parsed::Current(value)) => (value, None),
            Ok(Parsed::Migrated(value, backup)) => (value, Some(backup)),
            Err(ParseError::Current(error)) => return Err(self.error(
                crate::locale::tr(
                    "内容无法识别，已停止写入；请保留原文件并检查备份",
                    "Unrecognized data. Writes stopped. Keep the original and check your backup.",
                ),
                error,
            )),
            Err(ParseError::Migration(error)) => {
                return Err(self.error(
                    crate::locale::tr("迁移失败，已停止写入", "Migration failed. Writes stopped."),
                    error,
                ))
            }
        };
        if backup.is_some() {
            value.validate().map_err(|error| {
                self.error(
                    crate::locale::tr(
                        "迁移后的数据校验失败，已停止写入",
                        "Migrated data failed validation. Writes stopped.",
                    ),
                    error,
                )
            })?;
        } else {
            value.validate().map_err(|error| {
                self.error(
                    crate::locale::tr("校验失败，已停止写入", "Validation failed. Writes stopped."),
                    error,
                )
            })?;
        }
        Ok(Snapshot {
            value,
            original: Some(bytes),
            backup,
        })
    }

    // Preview and export may inspect migrated values without changing either live file.
    pub(crate) fn inspect<R>(
        &self,
        inspect: impl FnOnce(T) -> Result<R, String>,
    ) -> Result<R, String> {
        let _guard = self.lock.lock().map_err(|_| {
            crate::locale::tr(
                "数据正在恢复，请重启应用",
                "Restart Timelet to recover your data.",
            )
        })?;
        inspect(self.load()?.value)
    }

    pub fn read(&self) -> Result<T, String> {
        let _guard = self.lock.lock().map_err(|_| {
            crate::locale::tr(
                "数据正在恢复，请重启应用",
                "Restart Timelet to recover your data.",
            )
        })?;
        let snapshot = self.load()?;
        if let Some(backup) = snapshot.backup {
            // 旧文件先落永久备份，再通过同一原子替换路径升级；失败时 read 报错而不是返回未落盘状态。
            let source = snapshot
                .original
                .as_deref()
                .ok_or_else(|| self.error("迁移源文件缺失，已停止写入", "内部状态不一致"))?;
            let bytes = serde_json::to_vec_pretty(&snapshot.value).map_err(|e| e.to_string())?;
            self.commit(Some(source), Some(backup), false, &bytes)?;
        }
        Ok(snapshot.value)
    }

    pub fn change(&self, mutate: impl FnOnce(&mut T) -> Result<(), String>) -> Result<(), String> {
        self.change_if(|value| {
            mutate(value)?;
            Ok(true)
        })
        .map(|_| ())
    }

    // 返回 false 表示动作没有变化：当前版本不写盘；旧版本仍会完成一次迁移提交。
    // 返回值原样告知调用方本次动作是否真的改变了数据。
    pub fn change_if(
        &self,
        mutate: impl FnOnce(&mut T) -> Result<bool, String>,
    ) -> Result<bool, String> {
        let _guard = self.lock.lock().map_err(|_| {
            crate::locale::tr(
                "数据正在恢复，请重启应用",
                "Restart Timelet to recover your data.",
            )
        })?;
        // 每次写入前重新校验，外部损坏或高版本文件同样不能被旧状态覆盖。
        let mut snapshot = self.load()?;
        let changed = mutate(&mut snapshot.value)?;
        if !changed && snapshot.backup.is_none() {
            return Ok(false);
        }
        if !changed {
            // false 表示没有数据变化：即使旧文件必须迁移，也不能落盘动作可能留下的内存改动，
            // 因此从未变动的原始字节重新生成迁移值。
            let source = snapshot
                .original
                .as_deref()
                .ok_or_else(|| self.error("迁移源文件缺失，已停止写入", "内部状态不一致"))?;
            let (value, backup) = match T::parse(source) {
                Ok(Parsed::Migrated(value, backup)) => (value, backup),
                Ok(Parsed::Current(_)) => {
                    return Err(self.error("迁移源文件无法重新迁移，已停止写入", "内部状态不一致"))
                }
                Err(error) => {
                    return Err(self.error(
                        crate::locale::tr(
                            "迁移失败，已停止写入",
                            "Migration failed. Writes stopped.",
                        ),
                        error,
                    ))
                }
            };
            value.validate().map_err(|error| {
                self.error(
                    crate::locale::tr(
                        "迁移后的数据校验失败，已停止写入",
                        "Migrated data failed validation. Writes stopped.",
                    ),
                    error,
                )
            })?;
            let bytes = serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?;
            self.commit(Some(source), Some(backup), true, &bytes)?;
            return Ok(false);
        }
        snapshot.value.validate()?;
        let bytes = serde_json::to_vec_pretty(&snapshot.value).map_err(|e| e.to_string())?;
        // 旧文件即使在内存中完成动作、校验通过，也必须先备份成功再一次性提交当前版本。
        self.commit(snapshot.original.as_deref(), snapshot.backup, true, &bytes)?;
        Ok(true)
    }

    fn commit(
        &self,
        previous: Option<&[u8]>,
        migration_backup: Option<&'static str>,
        daily_backup: bool,
        bytes: &[u8],
    ) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                self.error(
                    crate::locale::tr("无法创建数据目录", "Could not create the data folder."),
                    e,
                )
            })?;
        }
        self.ensure_writable()?;

        if let Some(name) = migration_backup {
            let source = previous
                .ok_or_else(|| self.error("迁移源文件缺失，已停止写入", "内部状态不一致"))?;
            let target = self
                .permanent_path(name)
                .map_err(|e| self.error("永久备份文件名无效", e))?;
            self.publish_permanent(&target, source).map_err(|e| {
                self.error(
                    crate::locale::tr(
                        "迁移备份失败，原文件未被覆盖",
                        "Migration backup failed. The original is intact.",
                    ),
                    e,
                )
            })?;
        }

        if daily_backup {
            if let Some(previous) = previous {
                let backup = self.path.with_extension("json.bak");
                Self::replace(&backup, previous).map_err(|e| {
                    self.error(
                        crate::locale::tr(
                            "备份失败，本次保存已取消",
                            "Backup failed. Save canceled.",
                        ),
                        e,
                    )
                })?;
            }
        }

        Self::replace(&self.path, bytes).map_err(|e| {
            self.error(
                crate::locale::tr(
                    "保存失败，原文件保持不变",
                    "Save failed. The original is intact.",
                ),
                e,
            )
        })
    }

    // 原文件只读或权限异常时不能靠原子重命名绕过限制。
    fn ensure_writable(&self) -> Result<(), String> {
        match fs::symlink_metadata(&self.path) {
            Ok(metadata) if metadata.is_file() && !metadata.permissions().readonly() => {
                fs::OpenOptions::new()
                    .write(true)
                    .open(&self.path)
                    .map(|_| ())
                    .map_err(|e| {
                        self.error(
                            crate::locale::tr(
                                "数据文件无法写入，已停止保存",
                                "Cannot write to the data file. Save stopped.",
                            ),
                            e,
                        )
                    })
            }
            Ok(_) => Err(self.error(
                crate::locale::tr(
                    "数据文件只读或不是普通文件，已停止写入",
                    "Read-only or invalid data file. Writes stopped.",
                ),
                crate::locale::tr("权限不足", "Permission denied."),
            )),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(self.error(
                crate::locale::tr(
                    "无法检查数据文件权限",
                    "Cannot check data file permissions.",
                ),
                error,
            )),
        }
    }

    fn permanent_path(&self, name: &str) -> std::io::Result<PathBuf> {
        let mut components = Path::new(name).components();
        let single_name = matches!(components.next(), Some(Component::Normal(_)))
            && components.next().is_none()
            && name != ".";
        if !single_name {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "永久备份必须是同目录文件名",
            ));
        }
        let target = self.path.with_file_name(name);
        if target == self.path {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "永久备份不能覆盖原数据文件",
            ));
        }
        Ok(target)
    }

    // 永久备份保留原始字节：同目录临时文件 + sync_all + 不覆盖的硬链接发布。
    // 已存在的普通文件保持原样；目录、链接等异常占用直接拒绝。
    fn publish_permanent(&self, target: &Path, bytes: &[u8]) -> std::io::Result<()> {
        if Self::regular_backup_exists(target)? {
            return Self::confirm_backup(target);
        }
        let tmp = Self::temporary_path(target);
        Self::write_new_file(&tmp, bytes)?;
        let result = match fs::hard_link(&tmp, target) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                // 并发发布时先到者获胜，已有普通文件必须保留。
                Self::regular_backup_exists(target).and_then(|exists| {
                    if exists {
                        Ok(())
                    } else {
                        Err(error)
                    }
                })
            }
            Err(error) => Err(error),
        };
        let _ = fs::remove_file(&tmp);
        result?;
        Self::confirm_backup(target)
    }

    // A new export or rollback must never silently reuse a previous file.
    pub(crate) fn publish_new(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = Self::temporary_path(target);
        Self::write_new_file(&tmp, bytes)?;
        let result = fs::hard_link(&tmp, target);
        let _ = fs::remove_file(&tmp);
        result?;
        Self::sync_directory(target)
    }

    fn confirm_backup(target: &Path) -> std::io::Result<()> {
        fs::File::open(target)?.sync_all()?;
        Self::sync_directory(target)
    }

    fn regular_backup_exists(target: &Path) -> std::io::Result<bool> {
        match fs::symlink_metadata(target) {
            Ok(metadata) if metadata.file_type().is_file() => Ok(true),
            Ok(_) => Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "永久备份路径已被目录或链接占用",
            )),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn temporary_path(target: &Path) -> PathBuf {
        static TEMP_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = TEMP_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let name = target
            .file_name()
            .map(|name| name.to_string_lossy())
            .unwrap_or_default();
        target.with_file_name(format!(".{name}.{}.{}.tmp", std::process::id(), sequence))
    }

    #[cfg(unix)]
    fn sync_directory(path: &Path) -> std::io::Result<()> {
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        fs::File::open(parent)?.sync_all()
    }

    #[cfg(not(unix))]
    fn sync_directory(_path: &Path) -> std::io::Result<()> {
        Ok(())
    }

    fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let tmp = path.with_extension(format!(
            "{}.tmp",
            path.extension().unwrap_or_default().to_string_lossy()
        ));
        // 上次在替换前中断时，可以清掉残留的普通临时文件。
        if fs::symlink_metadata(&tmp).is_ok_and(|metadata| metadata.is_file()) {
            fs::remove_file(&tmp)?;
        }
        Self::write_new_file(&tmp, bytes)?;
        let result = fs::rename(&tmp, path);
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result
    }

    fn write_new_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(path)?;
        let result = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file);
        if result.is_err() {
            let _ = fs::remove_file(path);
        }
        result
    }

    fn error(&self, message: &str, error: impl std::fmt::Display) -> String {
        format!("{message}（{}）：{error}", self.path.display())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    };

    #[derive(Default, Serialize, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Sample {
        count: usize,
    }
    impl Document for Sample {
        fn validate(&self) -> Result<(), String> {
            Ok(())
        }
    }
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static ID: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "timelet-storage-test-{}-{}",
                std::process::id(),
                ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn file(&self) -> DataFile<Sample> {
            DataFile::new(self.0.join("data.json"))
        }
        fn versioned(&self) -> DataFile<Versioned> {
            DataFile::new(self.0.join("versioned.json"))
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const CURRENT_VERSION: u32 = 3;

    #[derive(Debug, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Versioned {
        version: u32,
        count: usize,
        migrated: bool,
    }
    impl Default for Versioned {
        fn default() -> Self {
            Self {
                version: CURRENT_VERSION,
                count: 0,
                migrated: false,
            }
        }
    }
    impl Document for Versioned {
        fn validate(&self) -> Result<(), String> {
            if self.version != CURRENT_VERSION {
                return Err(format!("不支持的数据版本 {}", self.version));
            }
            Ok(())
        }

        fn parse(bytes: &[u8]) -> Result<Parsed<Self>, ParseError> {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase", deny_unknown_fields)]
            struct Shape {
                version: u32,
                count: usize,
                #[serde(default)]
                migrated: bool,
            }
            let shape: Shape = serde_json::from_slice(bytes).map_err(ParseError::current)?;
            if shape.version == CURRENT_VERSION {
                return Ok(Parsed::Current(Self {
                    version: shape.version,
                    count: shape.count,
                    migrated: shape.migrated,
                }));
            }
            let backup = match shape.version {
                1 => "versioned.v1.json",
                2 => "versioned.v2.json",
                version => {
                    return Err(ParseError::migration(format!("不支持的数据版本 {version}")))
                }
            };
            Ok(Parsed::Migrated(
                Self {
                    version: CURRENT_VERSION,
                    count: shape.count,
                    migrated: true,
                },
                backup,
            ))
        }
    }

    #[test]
    fn concurrent_writes_survive_reload_and_keep_backup() {
        let fixture = Fixture::new();
        let data = Arc::new(fixture.file());
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let data = data.clone();
                std::thread::spawn(move || {
                    for _ in 0..8 {
                        data.change(|v| {
                            v.count += 1;
                            Ok(())
                        })
                        .unwrap();
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(fixture.file().read().unwrap().count, 64);
        let backup: Sample =
            serde_json::from_slice(&fs::read(fixture.0.join("data.json.bak")).unwrap()).unwrap();
        assert_eq!(backup.count, 63);
    }

    #[test]
    fn corrupt_or_unknown_content_is_not_overwritten_and_can_be_retried() {
        let fixture = Fixture::new();
        let data = fixture.file();
        for raw in ["{broken", r#"{"count":2,"future":true}"#] {
            fs::write(&data.path, raw).unwrap();
            assert!(data.read().is_err());
            assert!(data
                .change(|v| {
                    v.count = 0;
                    Ok(())
                })
                .is_err());
            assert_eq!(fs::read_to_string(&data.path).unwrap(), raw);
        }
        fs::write(&data.path, r#"{"count":7}"#).unwrap();
        assert_eq!(data.read().unwrap().count, 7);
    }

    #[test]
    fn failed_backup_or_replacement_does_not_publish_mutation() {
        let fixture = Fixture::new();
        let data = fixture.file();
        data.change(|v| {
            v.count = 1;
            Ok(())
        })
        .unwrap();
        let blocked_backup = fixture.0.join("data.json.bak.tmp");
        fs::create_dir(&blocked_backup).unwrap();
        assert!(data
            .change(|v| {
                v.count = 2;
                Ok(())
            })
            .is_err());
        assert_eq!(data.read().unwrap().count, 1);
        fs::remove_dir(blocked_backup).unwrap();
        fs::create_dir(fixture.0.join("data.json.tmp")).unwrap();
        assert!(data
            .change(|v| {
                v.count = 3;
                Ok(())
            })
            .is_err());
        assert_eq!(fixture.file().read().unwrap().count, 1);
    }

    #[cfg(unix)]
    #[test]
    fn temporary_symlink_cannot_modify_the_migration_source() {
        let fixture = Fixture::new();
        let data = fixture.versioned();
        let source = br#"{"version":1,"count":7}"#;
        fs::write(&data.path, source).unwrap();
        let temp = fixture.0.join("versioned.json.tmp");
        std::os::unix::fs::symlink(&data.path, &temp).unwrap();

        assert!(data.read().is_err());
        assert_eq!(fs::read(&data.path).unwrap(), source);
        assert_eq!(
            fs::read(fixture.0.join("versioned.v1.json")).unwrap(),
            source
        );
        fs::remove_file(&temp).unwrap();
        assert_eq!(data.read().unwrap().count, 7);
    }

    #[test]
    fn missing_file_reads_default_without_creating_and_first_change_writes() {
        let fixture = Fixture::new();
        let data = fixture.versioned();
        assert!(!data.path.exists());
        let value = data.read().unwrap();
        assert_eq!(value.version, CURRENT_VERSION);
        assert_eq!(value.count, 0);
        assert!(!data.path.exists());
        data.change(|v| {
            v.count = 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(fixture.versioned().read().unwrap().count, 1);
        assert!(!fixture.0.join("versioned.v1.json").exists());
    }

    #[test]
    fn read_migrates_legacy_file_with_verbatim_permanent_backup() {
        let fixture = Fixture::new();
        let data = fixture.versioned();
        let raw: &[u8] = br#"{"version":1,"count":7}"#;
        fs::write(&data.path, raw).unwrap();

        let value = data.read().unwrap();
        assert_eq!(value.version, CURRENT_VERSION);
        assert_eq!(value.count, 7);
        assert!(value.migrated);

        let stored: Versioned = serde_json::from_slice(&fs::read(&data.path).unwrap()).unwrap();
        assert_eq!(stored.version, CURRENT_VERSION);
        assert_eq!(stored.count, 7);
        assert_eq!(fs::read(fixture.0.join("versioned.v1.json")).unwrap(), raw);
        // 纯读取迁移不额外制造日常备份，保持原有 read 行为。
        assert!(!fixture.0.join("versioned.json.bak").exists());
    }

    #[test]
    fn legacy_change_applies_in_memory_then_commits_current_version_once() {
        let fixture = Fixture::new();
        let data = fixture.versioned();
        let raw: &[u8] = br#"{"version":2,"count":3}"#;
        fs::write(&data.path, raw).unwrap();

        data.change(|v| {
            v.count += 4;
            Ok(())
        })
        .unwrap();

        let stored: Versioned = serde_json::from_slice(&fs::read(&data.path).unwrap()).unwrap();
        assert_eq!(stored.version, CURRENT_VERSION);
        assert_eq!(stored.count, 7);
        assert!(stored.migrated);
        assert_eq!(fs::read(fixture.0.join("versioned.v2.json")).unwrap(), raw);
        assert_eq!(fs::read(fixture.0.join("versioned.json.bak")).unwrap(), raw);
    }

    #[test]
    fn legacy_change_error_never_publishes_migration() {
        let fixture = Fixture::new();
        let data = fixture.versioned();
        let raw: &[u8] = br#"{"version":1,"count":5}"#;
        fs::write(&data.path, raw).unwrap();

        assert!(data
            .change(|v| {
                v.count += 1;
                Err("模拟动作失败".into())
            })
            .is_err());
        assert_eq!(fs::read(&data.path).unwrap(), raw);
        assert!(!fixture.0.join("versioned.v1.json").exists());
        assert!(!fixture.0.join("versioned.json.bak").exists());
    }

    #[test]
    fn invalid_migrated_value_is_rejected_before_backup_or_replace() {
        #[derive(Default, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Invalid {
            value: usize,
        }
        impl Document for Invalid {
            fn validate(&self) -> Result<(), String> {
                Err("升级值无效".into())
            }
            fn parse(_bytes: &[u8]) -> Result<Parsed<Self>, ParseError> {
                Ok(Parsed::Migrated(Self { value: 1 }, "invalid.v1.json"))
            }
        }

        let fixture = Fixture::new();
        let data = DataFile::<Invalid>::new(fixture.0.join("invalid.json"));
        let raw: &[u8] = br#"{"value":0}"#;
        fs::write(&data.path, raw).unwrap();

        assert!(data.read().is_err());
        assert!(data
            .change(|value| {
                value.value = 2;
                Ok(())
            })
            .is_err());
        assert_eq!(fs::read(&data.path).unwrap(), raw);
        assert!(!fixture.0.join("invalid.v1.json").exists());
    }

    #[test]
    fn concurrent_reads_migrate_legacy_file_once() {
        let fixture = Fixture::new();
        let data = Arc::new(fixture.versioned());
        let raw: &[u8] = br#"{"version":1,"count":11}"#;
        fs::write(&data.path, raw).unwrap();

        let threads: Vec<_> = (0..8)
            .map(|_| {
                let data = data.clone();
                std::thread::spawn(move || data.read().unwrap().count)
            })
            .collect();
        for thread in threads {
            assert_eq!(thread.join().unwrap(), 11);
        }

        let stored: Versioned = serde_json::from_slice(&fs::read(&data.path).unwrap()).unwrap();
        assert_eq!(stored.version, CURRENT_VERSION);
        assert_eq!(fs::read(fixture.0.join("versioned.v1.json")).unwrap(), raw);
    }

    #[test]
    fn concurrent_changes_on_legacy_file_apply_after_one_migration() {
        let fixture = Fixture::new();
        let data = Arc::new(fixture.versioned());
        let raw: &[u8] = br#"{"version":1,"count":10}"#;
        fs::write(&data.path, raw).unwrap();

        let threads: Vec<_> = (0..8)
            .map(|_| {
                let data = data.clone();
                std::thread::spawn(move || {
                    for _ in 0..4 {
                        data.change(|v| {
                            v.count += 1;
                            Ok(())
                        })
                        .unwrap();
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }

        assert_eq!(fixture.versioned().read().unwrap().count, 42);
        assert_eq!(fs::read(fixture.0.join("versioned.v1.json")).unwrap(), raw);
    }

    #[test]
    fn permanent_backup_target_directory_blocks_migration_until_retried() {
        let fixture = Fixture::new();
        let data = fixture.versioned();
        let raw: &[u8] = br#"{"version":1,"count":9}"#;
        fs::write(&data.path, raw).unwrap();
        let backup = fixture.0.join("versioned.v1.json");
        fs::create_dir(&backup).unwrap();

        assert!(data.read().is_err());
        assert_eq!(fs::read(&data.path).unwrap(), raw);
        assert!(backup.is_dir());

        fs::remove_dir(&backup).unwrap();
        assert_eq!(data.read().unwrap().count, 9);
        assert_eq!(fs::read(&backup).unwrap(), raw);
    }

    #[test]
    fn legacy_change_backup_failure_keeps_original_and_retry_commits() {
        let fixture = Fixture::new();
        let data = fixture.versioned();
        let raw: &[u8] = br#"{"version":1,"count":4}"#;
        fs::write(&data.path, raw).unwrap();
        let backup = fixture.0.join("versioned.v1.json");
        fs::create_dir(&backup).unwrap();

        assert!(data
            .change(|v| {
                v.count += 1;
                Ok(())
            })
            .is_err());
        assert_eq!(fs::read(&data.path).unwrap(), raw);
        assert!(!fixture.0.join("versioned.json.bak").exists());

        fs::remove_dir(&backup).unwrap();
        data.change(|v| {
            v.count += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(fixture.versioned().read().unwrap().count, 5);
        assert_eq!(fs::read(&backup).unwrap(), raw);
    }

    #[test]
    fn existing_regular_permanent_backup_is_never_overwritten() {
        let fixture = Fixture::new();
        let data = fixture.versioned();
        let raw: &[u8] = br#"{"version":1,"count":6}"#;
        let kept: &[u8] = b"pre-existing permanent backup";
        fs::write(&data.path, raw).unwrap();
        fs::write(fixture.0.join("versioned.v1.json"), kept).unwrap();

        data.read().unwrap();
        assert_eq!(fs::read(fixture.0.join("versioned.v1.json")).unwrap(), kept);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_permanent_backup_is_rejected_without_replacing_original() {
        let fixture = Fixture::new();
        let data = fixture.versioned();
        let raw: &[u8] = br#"{"version":1,"count":2}"#;
        fs::write(&data.path, raw).unwrap();
        let outside = fixture.0.join("outside.bin");
        fs::write(&outside, b"outside").unwrap();
        let backup = fixture.0.join("versioned.v1.json");
        std::os::unix::fs::symlink(&outside, &backup).unwrap();

        assert!(data.read().is_err());
        assert_eq!(fs::read(&data.path).unwrap(), raw);
        assert!(fs::symlink_metadata(&backup)
            .unwrap()
            .file_type()
            .is_symlink());
    }

    #[test]
    fn legacy_replacement_failure_keeps_original_and_retry_succeeds() {
        let fixture = Fixture::new();
        let data = fixture.versioned();
        let raw: &[u8] = br#"{"version":1,"count":8}"#;
        fs::write(&data.path, raw).unwrap();
        fs::create_dir(fixture.0.join("versioned.json.tmp")).unwrap();

        assert!(data.read().is_err());
        assert_eq!(fs::read(&data.path).unwrap(), raw);

        fs::remove_dir(fixture.0.join("versioned.json.tmp")).unwrap();
        assert_eq!(data.read().unwrap().count, 8);
        assert_eq!(fs::read(fixture.0.join("versioned.v1.json")).unwrap(), raw);
    }

    #[cfg(unix)]
    #[test]
    fn read_only_original_file_cannot_be_migrated_or_changed() {
        use std::os::unix::fs::PermissionsExt;

        let fixture = Fixture::new();
        let data = fixture.versioned();
        let raw: &[u8] = br#"{"version":1,"count":3}"#;
        fs::write(&data.path, raw).unwrap();
        fs::set_permissions(&data.path, fs::Permissions::from_mode(0o444)).unwrap();

        assert!(data.read().is_err());
        assert!(data
            .change(|v| {
                v.count += 1;
                Ok(())
            })
            .is_err());
        assert_eq!(fs::read(&data.path).unwrap(), raw);
        assert!(!fixture.0.join("versioned.v1.json").exists());

        fs::set_permissions(&data.path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(data.read().unwrap().count, 3);
    }

    #[test]
    fn change_if_skips_noop_current_file_but_still_migrates_legacy() {
        let fixture = Fixture::new();
        let data = fixture.versioned();
        data.change(|v| {
            v.count = 5;
            Ok(())
        })
        .unwrap();
        let before = fs::read(&data.path).unwrap();
        assert!(!data.change_if(|_| Ok(false)).unwrap());
        assert_eq!(fs::read(&data.path).unwrap(), before);

        let raw: &[u8] = br#"{"version":1,"count":5}"#;
        fs::write(&data.path, raw).unwrap();
        assert!(!data
            .change_if(|v| {
                assert_eq!(v.count, 5);
                // false 语义下这次内存改动不能被落盘，迁移只写入升级后的原值。
                v.count = 99;
                Ok(false)
            })
            .unwrap());
        let stored: Versioned = serde_json::from_slice(&fs::read(&data.path).unwrap()).unwrap();
        assert_eq!(stored.version, CURRENT_VERSION);
        assert_eq!(stored.count, 5);
        assert_eq!(fs::read(fixture.0.join("versioned.v1.json")).unwrap(), raw);
    }
}
