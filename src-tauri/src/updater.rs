//! Timelet 应用内更新。
//!
//! 自动模式并发测速，固定模式仅访问所选源。清单里的安装包地址和签名
//! 始终来自同一次检查结果；下载阶段只允许对固定的 GitHub 地址做镜像改写，绝不会
//! 接受用户或清单提供的任意 URL。安装包由 tauri-plugin-updater 完成签名校验和安装。
//!
//! 调试构建接受 `TIMELET_UPDATER_FIXTURE_BASES`，按镜像顺序配置回环地址，逗号分隔。
//! 验收夹具使用与生产格式一致的清单和签名。

use std::cmp::Ordering;
use std::future::Future;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::DateTime;
use semver::Version;
use serde::Serialize;
use serde_json::Value;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tauri_plugin_updater::UpdaterExt;
use url::Url;

use crate::settings::{SettingsStore, UpdateChannel};

const STABLE_MANIFEST: &str =
    "https://github.com/littleseven2003/Timelet/releases/latest/download/latest.json";
const BETA_MANIFEST: &str =
    "https://github.com/littleseven2003/Timelet/releases/download/updater-beta/beta.json";

const MIRROR_IDS: [&str; 5] = [
    "github",
    "ghfast",
    "gh-proxy",
    "gh-proxy-org",
    "gh-proxy-hk",
];
const GH_PROXY_ORG_PREFIX: &str = "https://gh-proxy.org/";
const GH_PROXY_HK_PREFIX: &str = "https://hk.gh-proxy.org/";
const GHFAST_PREFIX: &str = "https://ghfast.top/";
const GH_PROXY_PREFIX: &str = "https://gh-proxy.com/";
const PACKAGE_PATH_PREFIX: &str = "/littleseven2003/timelet/releases/download/";

const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const PROBE_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const UPDATER_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30 * 60);

#[cfg(debug_assertions)]
const FIXTURE_ENV: &str = "TIMELET_UPDATER_FIXTURE_BASES";

/// 桌面端共享的更新状态。由 `lib.rs` 通过 `app.manage(UpdaterState::default())` 注册。
pub struct UpdaterState {
    inner: Mutex<UpdaterInner>,
    #[cfg(debug_assertions)]
    fixture_bases: Vec<Url>,
}

#[derive(Default)]
struct UpdaterInner {
    // 每次操作递增。异步操作结束时只有代次仍然匹配才允许写回结果。
    epoch: u64,
    active: Option<ActiveOperation>,
    checked: Option<CachedCheck>,
    recent: Option<RecentCheck>,
    dismissed_version: Option<String>,
    staged: Option<StagedUpdate>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OpKind {
    Check,
    Download,
    Install,
}

struct ActiveOperation {
    epoch: u64,
    kind: OpKind,
}

impl Default for UpdaterState {
    fn default() -> Self {
        Self {
            inner: Mutex::new(UpdaterInner::default()),
            #[cfg(debug_assertions)]
            fixture_bases: initial_fixture_bases(),
        }
    }
}

impl UpdaterState {
    fn begin(&self, kind: OpKind) -> Result<u64, String> {
        let mut inner = self.inner.lock().map_err(|_| {
            crate::locale::tr(
                "更新状态不可用，请重启应用",
                "Restart Timelet to restore the updater.",
            )
        })?;
        if let Some(active) = &inner.active {
            let label = match active.kind {
                OpKind::Check => crate::locale::tr("更新检查", "Update check"),
                OpKind::Download => crate::locale::tr("更新下载", "Download"),
                OpKind::Install => crate::locale::tr("更新安装", "Installation"),
            };
            return Err(format!(
                "{label}{}",
                crate::locale::tr("正在进行，请稍候", " in progress. Please wait.")
            ));
        }
        inner.epoch = inner.epoch.wrapping_add(1);
        inner.active = Some(ActiveOperation {
            epoch: inner.epoch,
            kind,
        });
        // 新检查开始后旧清单立即失效；失败时下载会重新检查而不是复用旧结果。
        if kind == OpKind::Check {
            inner.checked = None;
        }
        Ok(inner.epoch)
    }

    fn finish(&self, epoch: u64) {
        if let Ok(mut inner) = self.inner.lock() {
            if inner
                .active
                .as_ref()
                .is_some_and(|active| active.epoch == epoch)
            {
                inner.active = None;
            }
        }
    }

    fn store_check(&self, epoch: u64, cached: Option<&CachedCheck>) -> Result<(), String> {
        let mut inner = self.inner.lock().map_err(|_| {
            crate::locale::tr(
                "更新状态不可用，请重启应用",
                "Restart Timelet to restore the updater.",
            )
        })?;
        if inner.epoch != epoch {
            return Err(crate::locale::tr(
                "更新检查已过期，请重新检查",
                "Check for updates again.",
            )
            .into());
        }
        inner.checked = cached.cloned();
        Ok(())
    }

    fn checked_for(
        &self,
        preferences: &UpdatePreferences,
        requested: &Version,
    ) -> Option<CachedCheck> {
        self.inner.lock().ok().and_then(|inner| {
            inner.checked.as_ref().and_then(|check| {
                (check.channel_stable == preferences.channel_stable
                    && check.mirror_mode == preferences.mirror_mode
                    && check.version.cmp_precedence(requested) == Ordering::Equal)
                    .then(|| check.clone())
            })
        })
    }

    fn stage(&self, epoch: u64, staged: StagedUpdate) -> Result<(), String> {
        let mut inner = self.inner.lock().map_err(|_| {
            crate::locale::tr(
                "更新状态不可用，请重启应用",
                "Restart Timelet to restore the updater.",
            )
        })?;
        if inner.epoch != epoch {
            return Err(crate::locale::tr(
                "下载结果已过期，请重新下载",
                "This download expired. Download the update again.",
            )
            .into());
        }
        inner.staged = Some(staged);
        Ok(())
    }

    fn take_staged(&self, requested: &Version) -> Result<StagedUpdate, String> {
        let mut inner = self.inner.lock().map_err(|_| {
            crate::locale::tr(
                "更新状态不可用，请重启应用",
                "Restart Timelet to restore the updater.",
            )
        })?;
        let Some(staged) = inner.staged.take() else {
            return Err(crate::locale::tr(
                "没有可安装的更新，请先下载",
                "Download an update before installing.",
            )
            .into());
        };
        if staged.check.version.cmp_precedence(requested) != Ordering::Equal {
            // 保留原下载内容，允许前端用正确版本再次调用安装。
            inner.staged = Some(staged);
            return Err(crate::locale::tr(
                "已下载的更新版本与请求不一致，请重新下载",
                "Version mismatch. Download the update again.",
            )
            .into());
        }
        Ok(staged)
    }

    fn fixture_bases(&self) -> Vec<Url> {
        #[cfg(debug_assertions)]
        {
            self.fixture_bases.clone()
        }
        #[cfg(not(debug_assertions))]
        {
            Vec::new()
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct UpdatePreferences {
    channel_stable: bool,
    mirror_mode: String,
}

#[derive(Clone)]
struct CachedCheck {
    channel_stable: bool,
    mirror_mode: String,
    version: Version,
    raw_json: Value,
    manifest_url: Url,
    // 探测成功镜像的下载回退顺序，首项就是发起检查的镜像。
    mirror_order: Vec<&'static str>,
    package_url: Url,
    signature: String,
}

struct StagedUpdate {
    check: CachedCheck,
    bytes: Vec<u8>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckResponse {
    pub current_version: String,
    pub dismissed_version: Option<String>,
    pub mirror: Option<MirrorInfo>,
    pub update: Option<UpdateInfo>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MirrorInfo {
    pub id: String,
    pub latency_ms: u64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub notes: Option<String>,
    pub pub_date: Option<String>,
    pub prerelease: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    // 0 表示服务器未提供 Content-Length；前端据此显示不确定进度。
    pub total_bytes: u64,
}

struct CheckOutcome {
    response: CheckResponse,
    cached: Option<CachedCheck>,
}

#[derive(Clone, Copy)]
enum MirrorPreference {
    Auto,
    Pinned(&'static str),
}

#[derive(Clone)]
struct ProbeTarget {
    order: usize,
    mirror_id: &'static str,
    manifest_url: Url,
}

struct ProbeOutcome {
    order: usize,
    mirror_id: &'static str,
    manifest_url: Url,
    latency: Duration,
    result: ProbeResult,
}

enum ProbeResult {
    Success(ProbeBody),
    Transport(String),
    Status(u16),
    InvalidManifest(String),
}

enum ProbeBody {
    Json(Value),
    NoContent,
}

struct Candidate {
    version: Version,
    notes: Option<String>,
    pub_date: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum DownloadFailure {
    Transport(String),
    Signature(String),
    Fatal(String),
}

impl std::fmt::Display for DownloadFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Transport(message) | Self::Signature(message) | Self::Fatal(message) => {
                formatter.write_str(message)
            }
        }
    }
}

// 下载尝试的错误来源。进度通道关闭属于致命错误，不应触发镜像回退。
enum FetchError {
    Updater(tauri_plugin_updater::Error),
    Aborted(String),
}

fn ensure_config_label(label: &str) -> Result<(), String> {
    if label == "config" {
        Ok(())
    } else {
        Err("更新操作只能在设置窗口发起".into())
    }
}

fn ensure_config_window(window: &WebviewWindow) -> Result<(), String> {
    ensure_config_label(window.label())
}

const CHECK_INTERVAL: Duration = Duration::from_secs(4 * 3600);
const WINDOW_NO_UPDATE_INTERVAL: Duration = Duration::from_secs(600);

#[derive(Clone, Copy, PartialEq, Eq)]
enum CheckTrigger {
    Manual,
    Window,
    Background,
}

struct RecentCheck {
    preferences: UpdatePreferences,
    finished: Instant,
    result: Result<CheckResponse, String>,
}

impl RecentCheck {
    fn reusable(&self, preferences: &UpdatePreferences, trigger: CheckTrigger) -> bool {
        let ttl = match (&self.result, trigger) {
            (_, CheckTrigger::Manual) => return false,
            (Err(_), _) => Duration::from_secs(120),
            (Ok(response), CheckTrigger::Window) if response.update.is_none() => {
                WINDOW_NO_UPDATE_INTERVAL
            }
            (Ok(_), _) => CHECK_INTERVAL,
        };
        self.preferences == *preferences && self.finished.elapsed() < ttl
    }
}

pub fn start_background_checks(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(45)).await;
        loop {
            // 仅发送缓存变更信号，窗口按当前设置读取，避免跨通道展示旧结果。
            if let Ok((_, true)) = run_check(&app, CheckTrigger::Background).await {
                let _ = app.emit("timelet://updates-checked", ());
            }
            tokio::time::sleep(CHECK_INTERVAL).await;
        }
    });
}

#[tauri::command]
pub async fn updater_check(
    app: AppHandle,
    window: WebviewWindow,
    automatic: Option<bool>,
) -> Result<CheckResponse, String> {
    ensure_config_window(&window)?;
    let trigger = if automatic.unwrap_or(false) {
        CheckTrigger::Window
    } else {
        CheckTrigger::Manual
    };
    let (mut response, _) = run_check(&app, trigger).await?;
    response.dismissed_version = app
        .state::<UpdaterState>()
        .inner
        .lock()
        .map_err(|_| crate::locale::tr("更新状态不可用", "The updater is unavailable."))?
        .dismissed_version
        .clone();
    Ok(response)
}

// 主窗关闭时 WebView 会销毁，关闭提示仅保存在常驻进程中，不写入忽略设置。
#[tauri::command]
pub fn updater_dismiss(
    app: AppHandle,
    window: WebviewWindow,
    version: String,
) -> Result<(), String> {
    ensure_config_window(&window)?;
    app.state::<UpdaterState>()
        .inner
        .lock()
        .map_err(|_| crate::locale::tr("更新状态不可用", "The updater is unavailable."))?
        .dismissed_version = Some(version);
    Ok(())
}

// 自动检查复用最近结果，设置页手动检查始终允许重试。
async fn run_check(
    app: &AppHandle,
    trigger: CheckTrigger,
) -> Result<(CheckResponse, bool), String> {
    let (preferences, enabled) = read_preferences(app).await?;
    let state = app.state::<UpdaterState>();
    if trigger != CheckTrigger::Manual && !enabled {
        return Err(crate::locale::tr("自动检查已关闭", "Automatic checks are off.").into());
    }
    {
        let inner = state
            .inner
            .lock()
            .map_err(|_| crate::locale::tr("更新状态不可用", "The updater is unavailable."))?;
        if let Some(recent) = inner
            .recent
            .as_ref()
            .filter(|r| r.reusable(&preferences, trigger))
        {
            return recent.result.clone().map(|response| (response, false));
        }
    }
    let epoch = state.begin(OpKind::Check)?;
    let result = check_inner(app, &preferences).await.and_then(|outcome| {
        state.store_check(epoch, outcome.cached.as_ref())?;
        Ok(outcome.response)
    });
    if let Ok(mut inner) = state.inner.lock() {
        inner.recent = Some(RecentCheck {
            preferences,
            finished: Instant::now(),
            result: result.clone(),
        });
    }
    state.finish(epoch);
    result.map(|response| (response, true))
}

/// 下载指定版本，并通过 `onProgress` 持续发送 `{downloadedBytes,totalBytes}`。
#[tauri::command]
pub async fn updater_download(
    app: AppHandle,
    window: WebviewWindow,
    version: String,
    on_progress: Channel<DownloadProgress>,
) -> Result<(), String> {
    ensure_config_window(&window)?;
    let requested = Version::parse(version.trim()).map_err(|error| {
        format!(
            "{} {error}",
            crate::locale::tr("更新版本无效：", "Invalid update version:")
        )
    })?;
    let state = app.state::<UpdaterState>();
    let epoch = state.begin(OpKind::Download)?;
    let result = download_inner(&app, &state, epoch, &requested, &on_progress).await;
    state.finish(epoch);
    result
}

/// 安装已下载的指定版本；签名校验通过后安装，并在 macOS/Linux 上重启应用。
#[tauri::command]
pub async fn updater_install(
    app: AppHandle,
    window: WebviewWindow,
    version: String,
) -> Result<(), String> {
    ensure_config_window(&window)?;
    let requested = Version::parse(version.trim()).map_err(|error| {
        format!(
            "{} {error}",
            crate::locale::tr("更新版本无效：", "Invalid update version:")
        )
    })?;
    let state = app.state::<UpdaterState>();
    let epoch = state.begin(OpKind::Install)?;
    let result = install_inner(&app, &state, epoch, &requested).await;
    state.finish(epoch);
    result
}

async fn read_preferences(app: &AppHandle) -> Result<(UpdatePreferences, bool), String> {
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let settings = handle.state::<SettingsStore>().read()?;
        Ok((
            UpdatePreferences {
                channel_stable: matches!(settings.update_channel, UpdateChannel::Stable),
                mirror_mode: settings.update_mirror_mode,
            },
            settings.auto_check_updates,
        ))
    })
    .await
    .map_err(|error| {
        format!(
            "{} {error}",
            crate::locale::tr("读取更新设置失败：", "Cannot read update settings:")
        )
    })?
}

async fn check_inner(
    app: &AppHandle,
    preferences: &UpdatePreferences,
) -> Result<CheckOutcome, String> {
    let state = app.state::<UpdaterState>();
    let fixture_bases = state.fixture_bases();
    if preferences.channel_stable {
        return check_feed(app, preferences, &fixture_bases, true).await;
    }

    let (stable, beta) = futures_util::future::join(
        check_feed(app, preferences, &fixture_bases, true),
        check_feed(app, preferences, &fixture_bases, false),
    )
    .await;
    select_channel_outcome(stable, beta)
}

fn select_channel_outcome(
    stable: Result<CheckOutcome, String>,
    beta: Result<CheckOutcome, String>,
) -> Result<CheckOutcome, String> {
    match (stable, beta) {
        (Ok(stable), Ok(beta)) => {
            let stable_version = stable.cached.as_ref().map(|check| &check.version);
            let beta_version = beta.cached.as_ref().map(|check| &check.version);
            match (stable_version, beta_version) {
                (Some(stable_version), Some(beta_version))
                    if beta_version.cmp_precedence(stable_version).is_gt() =>
                {
                    Ok(beta)
                }
                (None, Some(_)) => Ok(beta),
                _ => Ok(stable),
            }
        }
        (Ok(result), Err(_)) | (Err(_), Ok(result)) => Ok(result),
        (Err(stable), Err(beta)) => Err(format!("{stable}；{beta}")),
    }
}

async fn check_feed(
    app: &AppHandle,
    preferences: &UpdatePreferences,
    fixture_bases: &[Url],
    stable_feed: bool,
) -> Result<CheckOutcome, String> {
    let current = app.package_info().version.clone();
    let preference = parse_mirror_mode(&preferences.mirror_mode);
    let targets = probe_targets(stable_feed, preference, fixture_bases)?;
    let outcomes = probe_mirrors(targets).await;
    let chosen_index = select_probe(&outcomes, preference)?;
    let chosen = &outcomes[chosen_index];
    let mirror = Some(MirrorInfo {
        id: chosen.mirror_id.to_string(),
        latency_ms: chosen.latency.as_millis().min(u128::from(u64::MAX)) as u64,
    });

    let raw_json = match &chosen.result {
        ProbeResult::Success(ProbeBody::Json(body)) => body.clone(),
        ProbeResult::Success(ProbeBody::NoContent) | ProbeResult::Status(404) => {
            return Ok(no_update(current.to_string(), mirror));
        }
        ProbeResult::Transport(_) | ProbeResult::Status(_) | ProbeResult::InvalidManifest(_) => {
            return Err(crate::locale::tr(
                "更新镜像返回了无效结果",
                "The update mirror returned an invalid response.",
            )
            .into());
        }
    };

    let Some(candidate) = parse_candidate(&raw_json, stable_feed, &current)? else {
        return Ok(no_update(current.to_string(), mirror));
    };

    let manifest_url = chosen.manifest_url.clone();
    let update = build_update(app, &manifest_url, &raw_json)?;
    let restored = Version::parse(&update.version).map_err(|error| {
        format!(
            "{} {error}",
            crate::locale::tr("更新清单版本号无效：", "Invalid manifest version:")
        )
    })?;
    if restored.cmp_precedence(&candidate.version) != Ordering::Equal {
        return Err(crate::locale::tr(
            "更新清单版本与安装包信息不一致，已中止",
            "Stopped because the manifest and package versions differ.",
        )
        .into());
    }
    if update.signature.trim().is_empty() {
        return Err(crate::locale::tr(
            "更新清单缺少安装包签名，已中止",
            "Stopped because the manifest lacks a package signature.",
        )
        .into());
    }
    if fixture_bases.is_empty() {
        validate_production_package_url(&update.download_url)?;
    } else {
        validate_fixture_package_url(&update.download_url, fixture_bases)?;
    }

    let mirror_order = match preference {
        MirrorPreference::Pinned(id) => vec![id],
        MirrorPreference::Auto => ordered_mirrors(&outcomes, chosen.mirror_id),
    };
    let prerelease = !restored.pre.is_empty();
    let cached = CachedCheck {
        channel_stable: preferences.channel_stable,
        mirror_mode: preferences.mirror_mode.clone(),
        version: restored,
        raw_json,
        manifest_url,
        mirror_order,
        package_url: update.download_url.clone(),
        signature: update.signature.clone(),
    };
    let response = CheckResponse {
        current_version: current.to_string(),
        dismissed_version: None,
        mirror,
        update: Some(UpdateInfo {
            version: update.version.clone(),
            notes: update.body.clone().or(candidate.notes),
            pub_date: candidate.pub_date,
            prerelease,
        }),
    };
    Ok(CheckOutcome {
        response,
        cached: Some(cached),
    })
}

async fn download_inner(
    app: &AppHandle,
    state: &UpdaterState,
    epoch: u64,
    requested: &Version,
    on_progress: &Channel<DownloadProgress>,
) -> Result<(), String> {
    let (preferences, _) = read_preferences(app).await?;
    let check = match state.checked_for(&preferences, requested) {
        Some(check) => check,
        None => {
            let outcome = check_inner(app, &preferences).await?;
            state.store_check(epoch, outcome.cached.as_ref())?;
            let Some(check) = outcome.cached else {
                return Err(crate::locale::tr(
                    "该版本当前不可用，请重新检查更新",
                    "This version is unavailable. Check for updates again.",
                )
                .into());
            };
            if check.version.cmp_precedence(requested) != Ordering::Equal {
                return Err(crate::locale::tr(
                    "该版本当前不可用，请重新检查更新",
                    "This version is unavailable. Check for updates again.",
                )
                .into());
            }
            check
        }
    };
    let update = update_for_check(app, &check)?;
    let candidates = download_candidates(&check, &state.fixture_bases())?;
    let fetch = |url: Url| {
        let mut attempt = update.clone();
        attempt.download_url = url;
        attempt.timeout = Some(DOWNLOAD_TIMEOUT);
        let channel = on_progress.clone();
        async move {
            let _ = channel.send(DownloadProgress {
                downloaded_bytes: 0,
                total_bytes: 0,
            });
            let mut downloaded = 0_u64;
            let mut progress_closed = false;
            let result = attempt
                .download(
                    |length, total| {
                        downloaded = downloaded.saturating_add(length as u64);
                        if channel
                            .send(DownloadProgress {
                                downloaded_bytes: downloaded,
                                total_bytes: total.unwrap_or(0),
                            })
                            .is_err()
                        {
                            progress_closed = true;
                        }
                    },
                    || {},
                )
                .await;
            match result {
                Ok(bytes) if !progress_closed => Ok(bytes),
                Ok(_) => Err(FetchError::Aborted(
                    crate::locale::tr("更新进度通道已关闭", "Update progress channel closed.")
                        .into(),
                )),
                Err(error) => Err(FetchError::Updater(error)),
            }
        }
    };
    let (_, bytes) = download_candidates_async(candidates, fetch)
        .await
        .map_err(|failure| failure.to_string())?;
    // 官方 download 已经校验签名；这里再校验一次，确保暂存内容与清单身份一致。
    update.verify(&bytes).map_err(|error| {
        format!(
            "{} {error}",
            crate::locale::tr(
                "更新包签名校验失败，已中止：",
                "Invalid signature. Update stopped:"
            )
        )
    })?;
    state.stage(epoch, StagedUpdate { check, bytes })
}

async fn install_inner(
    app: &AppHandle,
    state: &UpdaterState,
    epoch: u64,
    requested: &Version,
) -> Result<(), String> {
    let (preferences, _) = read_preferences(app).await?;
    let staged = state.take_staged(requested)?;
    if staged.check.channel_stable != preferences.channel_stable
        || staged.check.mirror_mode != preferences.mirror_mode
    {
        return Err(crate::locale::tr(
            "更新设置已更改，请重新检查并下载",
            "Update settings changed. Check and download again.",
        )
        .into());
    }
    let update = update_for_check(app, &staged.check)?;
    if let Err(error) = update.verify(&staged.bytes) {
        return Err(format!(
            "{} {error}",
            crate::locale::tr(
                "更新包签名校验失败，已取消安装：",
                "Invalid signature. Installation canceled:"
            )
        ));
    }
    // Windows 安装器可能直接结束当前进程，macOS restart 会沿用 --autostart。
    let marker = match app
        .path()
        .app_data_dir()
        .and_then(|dir| Ok(crate::mark_update_restart(&dir)?))
    {
        Ok(marker) => marker,
        Err(error) => {
            state.stage(epoch, staged)?;
            return Err(format!(
                "{} {error}",
                crate::locale::tr(
                    "写入更新重启标记失败：",
                    "Failed to save update restart flag:"
                )
            ));
        }
    };
    let installation = tauri::async_runtime::spawn_blocking(move || {
        let result = update.install(&staged.bytes);
        (staged, result)
    })
    .await;
    if !matches!(installation, Ok((_, Ok(())))) {
        if let Err(error) = std::fs::remove_file(marker) {
            eprintln!("清理更新重启标记失败：{error}");
        }
    }
    let (staged, result) = installation.map_err(|error| {
        format!(
            "{} {error}",
            crate::locale::tr("安装任务失败：", "Installation task failed:")
        )
    })?;
    if let Err(error) = result {
        state.stage(epoch, staged)?;
        return Err(format!(
            "{} {error}",
            crate::locale::tr("安装更新失败：", "Update installation failed:")
        ));
    }

    #[cfg(target_os = "windows")]
    {
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        app.restart()
    }
}

fn no_update(current_version: String, mirror: Option<MirrorInfo>) -> CheckOutcome {
    CheckOutcome {
        response: CheckResponse {
            current_version,
            dismissed_version: None,
            mirror,
            update: None,
        },
        cached: None,
    }
}

fn parse_candidate(
    raw_json: &Value,
    stable_only: bool,
    current: &Version,
) -> Result<Option<Candidate>, String> {
    let version_text = raw_json
        .get("version")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            crate::locale::tr(
                "更新清单缺少 version 字段",
                "Missing version in update manifest.",
            )
            .to_string()
        })?;
    let version = Version::parse(version_text)
        .map_err(|error| format!("更新清单版本号不符合 SemVer：{error}"))?;
    if stable_only && !version.pre.is_empty() {
        return Ok(None);
    }
    if version.cmp_precedence(current) != Ordering::Greater {
        return Ok(None);
    }
    let notes = raw_json
        .get("notes")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let pub_date = raw_json
        .get("pub_date")
        .or_else(|| raw_json.get("pubDate"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    if let Some(date) = pub_date.as_deref() {
        DateTime::parse_from_rfc3339(date)
            .map_err(|error| format!("更新清单发布时间无效：{error}"))?;
    }
    Ok(Some(Candidate {
        version,
        notes,
        pub_date,
    }))
}

fn parse_mirror_mode(mode: &str) -> MirrorPreference {
    // 已移除或未知的镜像 ID 沿用自动模式，绝不把配置值当作 URL。
    MIRROR_IDS
        .into_iter()
        .find(|id| id.eq_ignore_ascii_case(mode.trim()))
        .map_or(MirrorPreference::Auto, MirrorPreference::Pinned)
}

fn probe_targets(
    channel_stable: bool,
    preference: MirrorPreference,
    fixture_bases: &[Url],
) -> Result<Vec<ProbeTarget>, String> {
    let canonical = Url::parse(if channel_stable {
        STABLE_MANIFEST
    } else {
        BETA_MANIFEST
    })
    .map_err(|error| format!("内置更新清单地址无效：{error}"))?;
    #[cfg(not(debug_assertions))]
    let _ = fixture_bases;
    let mut targets = Vec::new();
    for (order, mirror_id) in MIRROR_IDS.into_iter().enumerate() {
        if matches!(preference, MirrorPreference::Pinned(id) if id != mirror_id) {
            continue;
        }
        let manifest_url = rewrite_github_url(mirror_id, &canonical)?;
        #[cfg(debug_assertions)]
        let manifest_url = if fixture_bases.is_empty() {
            manifest_url
        } else {
            let Some(base) = fixture_bases.get(order) else {
                continue;
            };
            fixture_manifest_url(
                base,
                if channel_stable {
                    "latest.json"
                } else {
                    "beta.json"
                },
            )?
        };
        targets.push(ProbeTarget {
            order,
            mirror_id,
            manifest_url,
        });
    }
    Ok(targets)
}

async fn probe_mirrors(targets: Vec<ProbeTarget>) -> Vec<ProbeOutcome> {
    let client = match probe_client() {
        Ok(client) => client,
        Err(error) => {
            return targets
                .into_iter()
                .map(|target| ProbeOutcome {
                    order: target.order,
                    mirror_id: target.mirror_id,
                    manifest_url: target.manifest_url,
                    latency: Duration::MAX,
                    result: ProbeResult::Transport(error.clone()),
                })
                .collect();
        }
    };
    let probes = targets.into_iter().map(|target| {
        let client = client.clone();
        async move { probe_one(&client, target).await }
    });
    futures_util::future::join_all(probes).await
}

fn probe_client() -> Result<reqwest::Client, String> {
    install_crypto_provider();
    let builder = secure_redirects(reqwest::Client::builder());
    // 单元测试只探测回环地址，避免系统代理将断连转换为 HTTP 错误。
    #[cfg(test)]
    let builder = builder.no_proxy();
    builder
        .user_agent(concat!("Timelet/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(PROBE_CONNECT_TIMEOUT)
        .timeout(PROBE_TIMEOUT)
        .build()
        .map_err(|error| format!("创建更新检查客户端失败：{error}"))
}

// 允许同源 HTTPS 跳转及 GitHub 发布资源 CDN，禁止借重定向切换镜像。
fn allowed_redirect(url: &Url, previous: &[Url]) -> bool {
    url.scheme() == "https"
        && previous.len() < 5
        && previous.first().is_some_and(|origin| {
            origin.origin() == url.origin()
                || (origin.host_str() == Some("github.com")
                    && url.host_str() == Some("release-assets.githubusercontent.com")
                    && url.port().is_none())
        })
}

fn secure_redirects(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    builder.redirect(reqwest::redirect::Policy::custom(|attempt| {
        if allowed_redirect(attempt.url(), attempt.previous()) {
            attempt.follow()
        } else {
            attempt.stop()
        }
    }))
}

#[allow(deprecated)]
fn install_crypto_provider() {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        let _ = rustls::crypto::ring::default_provider().install_default();
    }
}

async fn probe_one(client: &reqwest::Client, target: ProbeTarget) -> ProbeOutcome {
    let started = Instant::now();
    let result = match client
        .get(target.manifest_url.clone())
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
    {
        Ok(response) => {
            let status = response.status();
            if status == reqwest::StatusCode::NO_CONTENT {
                ProbeResult::Success(ProbeBody::NoContent)
            } else if status.is_success() {
                match response.bytes().await {
                    Ok(body) => match serde_json::from_slice::<Value>(&body).and_then(|json| {
                        serde_json::from_value::<tauri_plugin_updater::RemoteRelease>(json.clone())
                            .map(|_| json)
                    }) {
                        Ok(json) => ProbeResult::Success(ProbeBody::Json(json)),
                        Err(error) => ProbeResult::InvalidManifest(error.to_string()),
                    },
                    Err(error) => ProbeResult::Transport(error.to_string()),
                }
            } else {
                ProbeResult::Status(status.as_u16())
            }
        }
        Err(error) => ProbeResult::Transport(error.to_string()),
    };
    ProbeOutcome {
        order: target.order,
        mirror_id: target.mirror_id,
        manifest_url: target.manifest_url,
        latency: started.elapsed(),
        result,
    }
}

fn select_probe(outcomes: &[ProbeOutcome], preference: MirrorPreference) -> Result<usize, String> {
    if let MirrorPreference::Pinned(id) = preference {
        let (index, outcome) = outcomes
            .iter()
            .enumerate()
            .find(|(_, o)| o.mirror_id == id)
            .ok_or_else(|| format!("更新镜像不可用：{id}"))?;
        return match outcome.result {
            ProbeResult::Success(_) => Ok(index),
            _ => Err(probe_error(std::slice::from_ref(outcome))),
        };
    }

    // 自动模式优先使用有效清单，其次是无更新，最后才将未发布的清单视为无更新。
    outcomes
        .iter()
        .enumerate()
        .filter_map(|(index, outcome)| {
            let priority = match outcome.result {
                ProbeResult::Success(ProbeBody::Json(_)) => 0,
                ProbeResult::Success(ProbeBody::NoContent) => 1,
                ProbeResult::Status(404) => 2,
                _ => return None,
            };
            Some((priority, outcome.latency, outcome.order, index))
        })
        .min()
        .map(|(_, _, _, index)| index)
        .ok_or_else(|| probe_error(outcomes))
}

fn probe_error(outcomes: &[ProbeOutcome]) -> String {
    let details = outcomes
        .iter()
        .map(|outcome| match &outcome.result {
            ProbeResult::Transport(error) => format!("{}：{error}", outcome.mirror_id),
            ProbeResult::Status(status) => format!("{}：HTTP {status}", outcome.mirror_id),
            ProbeResult::InvalidManifest(error) => {
                format!("{}：更新清单无效（{error}）", outcome.mirror_id)
            }
            ProbeResult::Success(_) => unreachable!(),
        })
        .collect::<Vec<_>>()
        .join("；");
    format!(
        "{} ({details})",
        crate::locale::tr("无法连接更新服务器", "Cannot reach update servers")
    )
}

fn ordered_mirrors(outcomes: &[ProbeOutcome], chosen: &'static str) -> Vec<&'static str> {
    let mut ranked: Vec<(Duration, usize, &'static str)> = outcomes
        .iter()
        .filter(|outcome| {
            matches!(outcome.result, ProbeResult::Success(ProbeBody::Json(_)))
                && outcome.mirror_id != chosen
        })
        .map(|outcome| (outcome.latency, outcome.order, outcome.mirror_id))
        .collect();
    ranked.sort_by_key(|(latency, order, _)| (*latency, *order));
    let mut order = vec![chosen];
    order.extend(ranked.into_iter().map(|(_, _, id)| id));
    order
}

fn update_for_check(
    app: &AppHandle,
    check: &CachedCheck,
) -> Result<tauri_plugin_updater::Update, String> {
    let update = build_update(app, &check.manifest_url, &check.raw_json)?;
    let restored = Version::parse(&update.version).map_err(|error| {
        format!(
            "{} {error}",
            crate::locale::tr("更新清单版本号无效：", "Invalid manifest version:")
        )
    })?;
    if restored.cmp_precedence(&check.version) != Ordering::Equal
        || update.download_url != check.package_url
        || update.signature != check.signature
    {
        return Err(crate::locale::tr(
            "更新清单内容与已检查结果不一致，已中止",
            "Stopped because the manifest changed after checking.",
        )
        .into());
    }
    Ok(update)
}

fn build_update(
    app: &AppHandle,
    manifest_url: &Url,
    raw_json: &Value,
) -> Result<tauri_plugin_updater::Update, String> {
    let updater = app
        .updater_builder()
        .endpoints(vec![manifest_url.clone()])
        .map_err(|error| {
            format!(
                "{} {error}",
                crate::locale::tr("更新清单地址不安全：", "Unsafe manifest URL:")
            )
        })?
        .timeout(UPDATER_TIMEOUT)
        .configure_client(secure_redirects)
        .build()
        .map_err(|error| {
            format!(
                "{} {error}",
                crate::locale::tr("初始化更新器失败：", "Cannot start updater:")
            )
        })?;
    updater
        .restore_update(raw_json.clone())
        .map_err(|error| {
            format!(
                "{} {error}",
                crate::locale::tr("更新清单校验失败：", "Manifest verification failed:")
            )
        })?
        .ok_or_else(|| {
            crate::locale::tr(
                "当前版本已不满足该更新的安装条件",
                "The installed version is no longer eligible for this update.",
            )
            .to_string()
        })
}

fn download_candidates(check: &CachedCheck, fixture_bases: &[Url]) -> Result<Vec<Url>, String> {
    if fixture_bases.is_empty() {
        production_download_candidates(&check.package_url, &check.mirror_order)
    } else {
        fixture_download_candidates(&check.package_url, &check.mirror_order, fixture_bases)
    }
}

fn production_download_candidates(
    package_url: &Url,
    mirror_order: &[&'static str],
) -> Result<Vec<Url>, String> {
    validate_production_package_url(package_url)?;
    mirror_order
        .iter()
        .map(|id| rewrite_github_url(id, package_url))
        .collect()
}

fn fixture_download_candidates(
    package_url: &Url,
    mirror_order: &[&'static str],
    fixture_bases: &[Url],
) -> Result<Vec<Url>, String> {
    let remainder = fixture_package_remainder(package_url, fixture_bases)?;
    mirror_order
        .iter()
        .filter_map(|id| MIRROR_IDS.iter().position(|candidate| candidate == id))
        .filter(|index| *index < fixture_bases.len())
        .map(|index| {
            Url::parse(&format!("{}{}", fixture_bases[index].as_str(), remainder))
                .map_err(|error| format!("更新镜像地址无效：{error}"))
        })
        .collect()
}

#[cfg(debug_assertions)]
fn fixture_manifest_url(base: &Url, file: &str) -> Result<Url, String> {
    Url::parse(&format!("{}{file}", base.as_str()))
        .map_err(|error| format!("更新夹具清单地址无效：{error}"))
}

fn fixture_package_remainder(package_url: &Url, fixture_bases: &[Url]) -> Result<String, String> {
    for base in fixture_bases {
        if let Some(remainder) = package_url.as_str().strip_prefix(base.as_str()) {
            if !remainder.is_empty() && !remainder.starts_with('/') {
                return Ok(remainder.to_string());
            }
        }
    }
    Err("更新清单的安装包地址不在验收夹具范围内，已中止".into())
}

fn validate_fixture_package_url(package_url: &Url, fixture_bases: &[Url]) -> Result<(), String> {
    fixture_package_remainder(package_url, fixture_bases).map(|_| ())
}

fn validate_production_package_url(url: &Url) -> Result<(), String> {
    if url.scheme() != "https" {
        return Err(crate::locale::tr(
            "更新安装包必须使用 HTTPS，已中止",
            "Blocked an update URL without HTTPS.",
        )
        .into());
    }
    if url.host_str() != Some("github.com") {
        return Err(crate::locale::tr(
            "更新安装包域名不在允许列表内，已中止",
            "Blocked an untrusted update host.",
        )
        .into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(crate::locale::tr(
            "更新安装包地址不能包含认证信息，已中止",
            "Blocked an update URL containing credentials.",
        )
        .into());
    }
    if url.port().is_some() && url.port() != Some(443) {
        return Err(crate::locale::tr(
            "更新安装包端口不在允许列表内，已中止",
            "Blocked an untrusted update port.",
        )
        .into());
    }
    let path = url.path().to_ascii_lowercase();
    if !path.starts_with(PACKAGE_PATH_PREFIX) {
        return Err(crate::locale::tr(
            "更新安装包路径不属于 Timelet 发布资源，已中止",
            "Blocked an update outside Timelet releases.",
        )
        .into());
    }
    Ok(())
}

fn rewrite_github_url(id: &str, canonical: &Url) -> Result<Url, String> {
    let prefix = match id {
        "github" => return Ok(canonical.clone()),
        "ghfast" => GHFAST_PREFIX,
        "gh-proxy" => GH_PROXY_PREFIX,
        "gh-proxy-org" => GH_PROXY_ORG_PREFIX,
        "gh-proxy-hk" => GH_PROXY_HK_PREFIX,
        _ => return Err(format!("未知的更新镜像：{id}")),
    };
    Url::parse(&format!("{prefix}{canonical}"))
        .map_err(|error| format!("镜像地址改写失败：{error}"))
}

fn classify_fetch_error(error: &FetchError) -> DownloadFailureClass {
    match error {
        FetchError::Aborted(_) => DownloadFailureClass::Fatal,
        FetchError::Updater(error) => classify_updater_error(error),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DownloadFailureClass {
    Transport,
    Signature,
    Fatal,
}

fn classify_updater_error(error: &tauri_plugin_updater::Error) -> DownloadFailureClass {
    use tauri_plugin_updater::Error;
    match error {
        Error::Reqwest(_) | Error::Network(_) => DownloadFailureClass::Transport,
        Error::Minisign(_)
        | Error::Base64(_)
        | Error::SignatureUtf8(_)
        | Error::SignedVersionMismatch { .. }
        | Error::MissingSignedVersion => DownloadFailureClass::Signature,
        _ => DownloadFailureClass::Fatal,
    }
}

async fn download_candidates_async<F, Fut>(
    candidates: Vec<Url>,
    mut fetch: F,
) -> Result<(Url, Vec<u8>), DownloadFailure>
where
    F: FnMut(Url) -> Fut,
    Fut: Future<Output = Result<Vec<u8>, FetchError>>,
{
    if candidates.is_empty() {
        return Err(DownloadFailure::Transport(
            crate::locale::tr("没有可用的更新镜像", "No update mirrors are available.").into(),
        ));
    }
    let total = candidates.len();
    let mut failures = Vec::new();
    for (index, url) in candidates.into_iter().enumerate() {
        match fetch(url.clone()).await {
            Ok(bytes) => return Ok((url, bytes)),
            Err(error) => match classify_fetch_error(&error) {
                DownloadFailureClass::Signature => {
                    return Err(DownloadFailure::Signature(format!(
                        "{} {}",
                        crate::locale::tr(
                            "更新包签名校验失败，已中止下载：",
                            "Invalid signature. Download stopped:"
                        ),
                        fetch_error_message(&error)
                    )));
                }
                DownloadFailureClass::Fatal => {
                    return Err(DownloadFailure::Fatal(format!(
                        "{} {}",
                        crate::locale::tr("下载更新失败：", "Download failed:"),
                        fetch_error_message(&error)
                    )));
                }
                DownloadFailureClass::Transport => {
                    failures.push(format!(
                        "{}：{}",
                        url.host_str().unwrap_or("镜像"),
                        fetch_error_message(&error)
                    ));
                    if index + 1 == total {
                        break;
                    }
                }
            },
        }
    }
    Err(DownloadFailure::Transport(format!(
        "{} ({})",
        crate::locale::tr("更新下载失败", "Download failed"),
        failures.join("；")
    )))
}

fn fetch_error_message(error: &FetchError) -> String {
    match error {
        FetchError::Updater(error) => error.to_string(),
        FetchError::Aborted(message) => message.clone(),
    }
}

#[cfg(debug_assertions)]
fn initial_fixture_bases() -> Vec<Url> {
    let Ok(raw) = std::env::var(FIXTURE_ENV) else {
        return Vec::new();
    };
    let bases: Vec<String> = raw
        .split(',')
        .map(str::trim)
        .filter(|base| !base.is_empty())
        .map(str::to_owned)
        .collect();
    match parse_fixture_bases(&bases) {
        Ok(bases) => bases,
        Err(error) => {
            eprintln!("忽略无效的 {FIXTURE_ENV}：{error}");
            Vec::new()
        }
    }
}

#[cfg(debug_assertions)]
fn parse_fixture_bases(bases: &[String]) -> Result<Vec<Url>, String> {
    if bases.len() > MIRROR_IDS.len() {
        return Err(format!("最多支持 {} 个验收夹具基地址", MIRROR_IDS.len()));
    }
    bases
        .iter()
        .map(|raw| {
            let raw = raw.trim();
            let mut url = Url::parse(raw).map_err(|error| format!("夹具地址无效：{error}"))?;
            if !matches!(url.scheme(), "http" | "https") {
                return Err("验收夹具只允许 http(s) 回环地址".into());
            }
            if !url.username().is_empty() || url.password().is_some() {
                return Err("验收夹具地址不能包含认证信息".into());
            }
            if url.query().is_some() || url.fragment().is_some() {
                return Err("验收夹具地址不能包含查询参数或片段".into());
            }
            let loopback = match url.host() {
                Some(url::Host::Domain(domain)) => domain.eq_ignore_ascii_case("localhost"),
                Some(url::Host::Ipv4(address)) => address.is_loopback(),
                Some(url::Host::Ipv6(address)) => address.is_loopback(),
                None => false,
            };
            if !loopback {
                return Err("验收夹具只允许回环地址".into());
            }
            if !url.path().ends_with('/') {
                url.set_path(&format!("{}/", url.path()));
            }
            Ok(url)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
    use std::sync::Arc;
    use std::thread;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn manifest(version: &str) -> Value {
        serde_json::json!({
            "version": version,
            "notes": "notes",
            "pub_date": "2026-12-12T00:00:00Z",
            "platforms": {
                "darwin-aarch64-app": {
                    "signature": "signature",
                    "url": "https://github.com/littleseven2003/Timelet/releases/download/v0.2.0/Timelet.app.tar.gz"
                }
            }
        })
    }

    #[test]
    fn strict_semver_ignores_build_metadata_and_respects_channels() {
        let current = version("1.2.3");
        assert!(parse_candidate(&manifest("1.2.3"), true, &current)
            .unwrap()
            .is_none());
        assert!(parse_candidate(&manifest("1.2.3+build.9"), true, &current)
            .unwrap()
            .is_none());
        assert!(parse_candidate(&manifest("1.2.4-beta.1"), true, &current)
            .unwrap()
            .is_none());
        assert_eq!(
            parse_candidate(&manifest("1.2.4-beta.1"), false, &current)
                .unwrap()
                .unwrap()
                .version,
            version("1.2.4-beta.1")
        );
        assert_eq!(
            parse_candidate(&manifest("1.2.4+build.1"), false, &current)
                .unwrap()
                .unwrap()
                .version,
            version("1.2.4+build.1")
        );
        assert!(parse_candidate(&manifest("1.2"), false, &current).is_err());
        assert!(parse_candidate(&manifest("v1.2.4"), false, &current).is_err());
        assert!(version("1.2.4-beta.10") > version("1.2.4-beta.2"));
        assert!(version("0.2.0-beta.1") < version("0.2.0-beta.2"));
        assert!(version("0.2.0-beta.2") < version("0.2.0-rc.1"));
        assert!(version("0.2.0-rc.1") < version("0.2.0"));
    }

    #[test]
    fn beta_channel_uses_highest_version_and_accepts_one_available_feed() {
        let outcome = |release: &str| {
            let manifest_url = Url::parse(STABLE_MANIFEST).unwrap();
            let mut outcome = no_update("0.1.0".into(), None);
            outcome.cached = Some(CachedCheck {
                channel_stable: false,
                mirror_mode: "auto".into(),
                version: version(release),
                raw_json: manifest(release),
                manifest_url: manifest_url.clone(),
                mirror_order: vec!["github"],
                package_url: manifest_url,
                signature: "signature".into(),
            });
            Ok(outcome)
        };
        for (stable, beta, expected) in [
            (outcome("0.2.0"), outcome("0.2.0-rc.1"), "0.2.0"),
            (outcome("0.2.0"), outcome("0.3.0-beta.1"), "0.3.0-beta.1"),
            (outcome("0.2.0"), Err("beta unavailable".into()), "0.2.0"),
            (
                Err("stable unavailable".into()),
                outcome("0.3.0-beta.1"),
                "0.3.0-beta.1",
            ),
        ] {
            let chosen = select_channel_outcome(stable, beta).unwrap();
            assert_eq!(chosen.cached.unwrap().version, version(expected));
        }
    }

    #[test]
    fn ignored_version_matches_release_ignoring_build_metadata() {
        // 忽略版本由前端展示和启动提示使用；后端始终返回清单结果，便于用户取消忽略。
        let ignored = version("1.2.4+build.1");
        assert_eq!(
            ignored.cmp_precedence(&version("1.2.4+build.2")),
            Ordering::Equal
        );
        assert_ne!(
            version("1.2.4").cmp_precedence(&version("1.2.4-beta.1")),
            Ordering::Equal
        );
    }

    #[test]
    fn package_urls_are_limited_to_timelet_github_releases() {
        let canonical = Url::parse(
            "https://github.com/littleseven2003/Timelet/releases/download/v0.2.0/Timelet.app.tar.gz",
        )
        .unwrap();
        assert!(validate_production_package_url(&canonical).is_ok());
        for rejected in [
            "http://github.com/littleseven2003/Timelet/releases/download/v0.2.0/app.tar.gz",
            "https://evil.example/littleseven2003/Timelet/releases/download/v0.2.0/app.tar.gz",
            "https://github.com/other/Timelet/releases/download/v0.2.0/app.tar.gz",
            "https://github.com/littleseven2003/Timelet/raw/main/app.tar.gz",
        ] {
            assert!(
                validate_production_package_url(&Url::parse(rejected).unwrap()).is_err(),
                "{rejected} should be rejected"
            );
        }
        let rewritten = rewrite_github_url("ghfast", &canonical).unwrap();
        assert_eq!(
            rewritten.as_str(),
            "https://ghfast.top/https://github.com/littleseven2003/Timelet/releases/download/v0.2.0/Timelet.app.tar.gz"
        );
        assert!(rewrite_github_url("mirror-ghproxy", &canonical).is_err());
    }

    #[test]
    fn origin_is_limited_to_the_config_window() {
        assert!(ensure_config_label("config").is_ok());
        assert!(ensure_config_label("panel").is_err());
        assert!(ensure_config_label("main").is_err());
    }

    #[test]
    fn window_rechecks_no_update_after_ten_minutes_while_background_waits_four_hours() {
        let mut recent = RecentCheck {
            preferences: UpdatePreferences {
                channel_stable: false,
                mirror_mode: "auto".into(),
            },
            finished: Instant::now() - Duration::from_secs(590),
            result: Ok(no_update("0.2.1".into(), None).response),
        };
        let preferences = &recent.preferences;
        assert!(recent.reusable(preferences, CheckTrigger::Window));
        assert!(!recent.reusable(preferences, CheckTrigger::Manual));
        recent.finished -= Duration::from_secs(10);
        assert!(!recent.reusable(preferences, CheckTrigger::Window));
        assert!(recent.reusable(preferences, CheckTrigger::Background));
        recent.finished = Instant::now() - CHECK_INTERVAL;
        assert!(!recent.reusable(preferences, CheckTrigger::Background));
    }

    #[test]
    fn automatic_cache_is_scoped_and_failures_expire_early() {
        let mut preferences = UpdatePreferences {
            channel_stable: true,
            mirror_mode: "auto".into(),
        };
        let mut recent = RecentCheck {
            preferences: preferences.clone(),
            finished: Instant::now(),
            result: Err("offline".into()),
        };
        assert!(recent.reusable(&preferences, CheckTrigger::Window));
        recent.finished -= Duration::from_secs(120);
        assert!(!recent.reusable(&preferences, CheckTrigger::Window));
        assert!(!recent.reusable(&preferences, CheckTrigger::Background));
        let mut response = no_update("1.0.0".into(), None).response;
        response.update = Some(UpdateInfo {
            version: "1.1.0".into(),
            notes: None,
            pub_date: None,
            prerelease: false,
        });
        recent.result = Ok(response);
        recent.finished = Instant::now() - Duration::from_secs(3 * 3600);
        assert!(recent.reusable(&preferences, CheckTrigger::Window));
        assert!(recent.reusable(&preferences, CheckTrigger::Background));
        preferences.channel_stable = false;
        assert!(!recent.reusable(&preferences, CheckTrigger::Window));
        preferences.channel_stable = true;
        preferences.mirror_mode = "github".into();
        assert!(!recent.reusable(&preferences, CheckTrigger::Window));
        recent.finished = Instant::now() - CHECK_INTERVAL;
        assert!(!recent.reusable(&recent.preferences, CheckTrigger::Window));
    }

    #[test]
    fn overlapping_operations_are_rejected_and_stale_results_cannot_be_stored() {
        let state = UpdaterState::default();
        let first = state.begin(OpKind::Check).unwrap();
        assert!(state.begin(OpKind::Download).is_err());
        state.finish(first);
        let second = state.begin(OpKind::Download).unwrap();
        assert!(state.store_check(first, None).is_err());
        assert!(state.store_check(second, None).is_ok());
        state.finish(second);
    }

    #[test]
    fn staged_version_must_match_install_request_ignoring_build_metadata() {
        let state = UpdaterState::default();
        let epoch = state.begin(OpKind::Download).unwrap();
        let check = CachedCheck {
            channel_stable: true,
            mirror_mode: "auto".into(),
            version: version("1.2.4+build.1"),
            raw_json: manifest("1.2.4+build.1"),
            manifest_url: Url::parse(STABLE_MANIFEST).unwrap(),
            mirror_order: vec!["github"],
            package_url: Url::parse(
                "https://github.com/littleseven2003/Timelet/releases/download/v1.2.4/app.tar.gz",
            )
            .unwrap(),
            signature: "signature".into(),
        };
        state
            .stage(
                epoch,
                StagedUpdate {
                    check,
                    bytes: vec![1, 2, 3],
                },
            )
            .unwrap();
        assert!(state.take_staged(&version("9.9.9")).is_err());
        let staged = state.take_staged(&version("1.2.4+build.2")).unwrap();
        assert_eq!(staged.bytes, vec![1, 2, 3]);
        assert!(state.take_staged(&version("1.2.4")).is_err());
    }

    #[test]
    fn download_falls_back_only_on_transport_errors() {
        let urls: Vec<Url> = (1..=3)
            .map(|index| Url::parse(&format!("https://mirror{index}.example/app")).unwrap())
            .collect();
        let attempts = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let calls = attempts.clone();
        let mut index = 0;
        let result =
            tauri::async_runtime::block_on(download_candidates_async(urls.clone(), move |url| {
                let position = index;
                index += 1;
                calls.lock().unwrap().push(url.clone());
                let result = match position {
                    0 => Err(FetchError::Updater(tauri_plugin_updater::Error::Network(
                        "502".into(),
                    ))),
                    1 => Ok(vec![7, 8, 9]),
                    _ => Ok(vec![0]),
                };
                std::future::ready(result)
            }))
            .unwrap();
        assert_eq!(result.1, vec![7, 8, 9]);
        assert_eq!(*attempts.lock().unwrap(), urls[..2].to_vec());
    }

    #[test]
    fn download_aborts_on_signature_failure_without_trying_another_mirror() {
        let urls: Vec<Url> = (1..=3)
            .map(|index| Url::parse(&format!("https://mirror{index}.example/app")).unwrap())
            .collect();
        let attempts = std::sync::Arc::new(std::sync::Mutex::new(0));
        let calls = attempts.clone();
        let mut index = 0;
        let failure =
            tauri::async_runtime::block_on(download_candidates_async(urls, move |_url| {
                index += 1;
                *calls.lock().unwrap() = index;
                let result = if index == 1 {
                    Err(FetchError::Updater(tauri_plugin_updater::Error::Network(
                        "502".into(),
                    )))
                } else if index == 2 {
                    Err(FetchError::Updater(
                        tauri_plugin_updater::Error::SignedVersionMismatch {
                            signed: "1.0.0".into(),
                            announced: "1.2.0".into(),
                        },
                    ))
                } else {
                    Ok(vec![1])
                };
                std::future::ready(result)
            }))
            .unwrap_err();
        assert!(matches!(failure, DownloadFailure::Signature(_)));
        assert_eq!(*attempts.lock().unwrap(), 2);

        let mut index = 0;
        let attempts = std::sync::Arc::new(std::sync::Mutex::new(0));
        let calls = attempts.clone();
        let failure = tauri::async_runtime::block_on(download_candidates_async(
            vec![
                Url::parse("https://mirror1.example/app").unwrap(),
                Url::parse("https://mirror2.example/app").unwrap(),
            ],
            move |_url| {
                index += 1;
                *calls.lock().unwrap() = index;
                std::future::ready(Err(FetchError::Updater(
                    tauri_plugin_updater::Error::SignatureUtf8("bad".into()),
                )))
            },
        ))
        .unwrap_err();
        assert!(matches!(failure, DownloadFailure::Signature(_)));
        assert_eq!(*attempts.lock().unwrap(), 1);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn fixture_bases_are_loopback_only_and_keep_package_identity() {
        let bases = parse_fixture_bases(&[
            "http://127.0.0.1:4001".into(),
            "http://localhost:4002/prefix/".into(),
            "https://[::1]:4003/".into(),
        ])
        .unwrap();
        assert_eq!(
            fixture_manifest_url(&bases[0], "latest.json")
                .unwrap()
                .as_str(),
            "http://127.0.0.1:4001/latest.json"
        );
        let package = Url::parse("http://127.0.0.1:4001/Timelet.app.tar.gz").unwrap();
        let candidates =
            fixture_download_candidates(&package, &["ghfast", "github"], &bases).unwrap();
        assert_eq!(
            candidates[0].as_str(),
            "http://localhost:4002/prefix/Timelet.app.tar.gz"
        );
        assert!(candidates.iter().any(|url| url == &package));
        assert_eq!(candidates.len(), 2);

        for rejected in [
            "https://github.com/littleseven2003/Timelet/releases/download/v1/app.tar.gz",
            "http://192.168.1.4:4001/latest.json",
            "file:///tmp/latest.json",
            "http://localhost:4001/?x=1",
        ] {
            assert!(
                parse_fixture_bases(&[rejected.into()]).is_err(),
                "{rejected} should be rejected"
            );
        }
        assert!(fixture_download_candidates(
            &Url::parse(
                "https://github.com/littleseven2003/Timelet/releases/download/v1/app.tar.gz"
            )
            .unwrap(),
            &[],
            &bases
        )
        .is_err());
    }

    struct Route {
        path: &'static str,
        status: u16,
        delay: Duration,
        body: Vec<u8>,
    }

    struct Server {
        address: std::net::SocketAddr,
        requests: Arc<Mutex<Vec<Instant>>>,
        stop: Arc<AtomicBool>,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl Server {
        fn start(routes: Vec<Route>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            listener.set_nonblocking(true).unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let requests = Arc::new(Mutex::new(Vec::new()));
            let received = requests.clone();
            let thread_stop = stop.clone();
            let thread = thread::spawn(move || {
                while !thread_stop.load(AtomicOrdering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            received.lock().unwrap().push(Instant::now());
                            handle_connection(stream, &routes);
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(2));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                address,
                requests,
                stop,
                thread: Some(thread),
            }
        }

        fn url(&self, path: &str) -> Url {
            Url::parse(&format!("http://{}{path}", self.address)).unwrap()
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            self.stop.store(true, AtomicOrdering::Relaxed);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    fn handle_connection(mut stream: TcpStream, routes: &[Route]) {
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let mut buffer = [0_u8; 4096];
        let mut read = 0;
        while read < buffer.len() {
            match stream.read(&mut buffer[read..]) {
                Ok(0) => break,
                Ok(count) => {
                    read += count;
                    if buffer[..read]
                        .windows(4)
                        .any(|window| window == b"\r\n\r\n")
                    {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        let request = String::from_utf8_lossy(&buffer[..read]);
        let path = request.split_whitespace().nth(1).unwrap_or("/");
        let route = routes.iter().find(|route| {
            path == route.path || (route.path.ends_with('/') && path.starts_with(route.path))
        });
        let Some(route) = route else {
            write_response(&mut stream, 404, b"not found");
            return;
        };
        if !route.delay.is_zero() {
            thread::sleep(route.delay);
        }
        write_response(&mut stream, route.status, &route.body);
    }

    fn write_response(stream: &mut TcpStream, status: u16, body: &[u8]) {
        if status == 0 {
            return;
        }
        let reason = if status == 200 { "OK" } else { "Error" };
        let header = format!(
            "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(header.as_bytes());
        let _ = stream.write_all(body);
        let _ = stream.flush();
    }

    fn probes(servers: &[(&'static str, &Server)]) -> Vec<ProbeTarget> {
        servers
            .iter()
            .enumerate()
            .map(|(index, (id, server))| ProbeTarget {
                order: index,
                mirror_id: id,
                manifest_url: server.url("/latest.json"),
            })
            .collect()
    }

    #[cfg(debug_assertions)]
    #[test]
    fn pinned_probes_only_one_site_and_never_retries_another() {
        let other = Server::start(vec![]);
        let pinned = Server::start(vec![Route {
            path: "/latest.json",
            status: 503,
            delay: Duration::ZERO,
            body: Vec::new(),
        }]);
        let bases = [other.url("/"), pinned.url("/")];
        let preference = parse_mirror_mode("ghfast");
        let targets = probe_targets(true, preference, &bases).unwrap();
        assert_eq!(targets.len(), 1);
        let outcomes = tauri::async_runtime::block_on(probe_mirrors(targets));
        assert!(select_probe(&outcomes, preference)
            .unwrap_err()
            .contains("ghfast：HTTP 503"));
        assert_eq!(pinned.requests.lock().unwrap().len(), 1);
        assert!(other.requests.lock().unwrap().is_empty());

        let urls = fixture_download_candidates(&other.url("/app"), &["ghfast"], &bases).unwrap();
        assert_eq!(urls, [pinned.url("/app")]);
        let mut attempts = 0;
        let result = tauri::async_runtime::block_on(download_candidates_async(urls, |_| {
            attempts += 1;
            std::future::ready(Err(FetchError::Updater(
                tauri_plugin_updater::Error::Network("502".into()),
            )))
        }));
        assert!(
            matches!(result, Err(DownloadFailure::Transport(message)) if message.contains("502"))
        );
        assert_eq!(attempts, 1);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn automatic_probes_all_sites_concurrently_and_ranks_downloads() {
        let servers: Vec<_> = (0..MIRROR_IDS.len())
            .map(|index| {
                Server::start(vec![Route {
                    path: "/latest.json",
                    status: 200,
                    delay: Duration::from_millis(if index == 0 { 300 } else { 0 }),
                    body: serde_json::to_vec(&manifest("0.2.0")).unwrap(),
                }])
            })
            .collect();
        let bases: Vec<_> = servers.iter().map(|server| server.url("/")).collect();
        let targets = probe_targets(true, MirrorPreference::Auto, &bases).unwrap();
        let outcomes = tauri::async_runtime::block_on(probe_mirrors(targets));
        let starts: Vec<_> = servers
            .iter()
            .map(|server| {
                let requests = server.requests.lock().unwrap();
                assert_eq!(requests.len(), 1);
                requests[0]
            })
            .collect();
        assert!(
            starts
                .iter()
                .max()
                .unwrap()
                .duration_since(*starts.iter().min().unwrap())
                < Duration::from_millis(300)
        );
        let chosen = select_probe(&outcomes, MirrorPreference::Auto).unwrap();
        let order = ordered_mirrors(&outcomes, outcomes[chosen].mirror_id);
        assert_eq!(order.len(), MIRROR_IDS.len());
        assert_eq!(order.last(), Some(&"github"));
        let mut ranked = outcomes.iter().collect::<Vec<_>>();
        ranked.sort_by_key(|probe| (probe.latency, probe.order));
        assert!(order
            .iter()
            .copied()
            .eq(ranked.iter().map(|probe| probe.mirror_id)));
        let urls = fixture_download_candidates(&servers[0].url("/app"), &order, &bases).unwrap();
        let mut attempts = Vec::new();
        let result =
            tauri::async_runtime::block_on(download_candidates_async(urls.clone(), |url| {
                attempts.push(url);
                std::future::ready(if attempts.len() == 1 {
                    Err(FetchError::Updater(tauri_plugin_updater::Error::Network(
                        "502".into(),
                    )))
                } else {
                    Ok(vec![1])
                })
            }))
            .unwrap();
        assert_eq!(result.0, servers[ranked[1].order].url("/app"));
        assert_eq!(attempts, urls[..2]);
    }

    #[test]
    fn pinned_rewrites_manifest_and_package_and_restricts_redirects() {
        let package = Url::parse(
            "https://github.com/littleseven2003/Timelet/releases/download/v1/app.tar.gz",
        )
        .unwrap();
        let prefixes = [
            "",
            "https://ghfast.top/",
            "https://gh-proxy.com/",
            "https://gh-proxy.org/",
            "https://hk.gh-proxy.org/",
        ];
        assert_eq!(prefixes.len(), MIRROR_IDS.len());
        for (id, prefix) in MIRROR_IDS.into_iter().zip(prefixes) {
            let targets = probe_targets(false, parse_mirror_mode(id), &[]).unwrap();
            assert_eq!(targets.len(), 1);
            let url = &targets[0].manifest_url;
            assert_eq!(url.as_str(), format!("{prefix}{BETA_MANIFEST}"));
            let urls = production_download_candidates(&package, &[id]).unwrap();
            assert_eq!(urls.len(), 1);
            assert_eq!(urls[0].as_str(), format!("{prefix}{package}"));
            let previous = std::slice::from_ref(url);
            assert!(allowed_redirect(&urls[0], previous));
            assert_eq!(
                allowed_redirect(
                    &Url::parse("https://release-assets.githubusercontent.com/asset").unwrap(),
                    previous
                ),
                id == "github"
            );
            assert!(!allowed_redirect(
                &Url::parse("http://release-assets.githubusercontent.com/asset").unwrap(),
                previous
            ));
            assert!(!allowed_redirect(
                &Url::parse("https://example.com/").unwrap(),
                previous
            ));
            assert!(!allowed_redirect(url, &vec![url.clone(); 5]));
            for other in MIRROR_IDS.into_iter().filter(|other| *other != id) {
                assert!(!allowed_redirect(
                    &rewrite_github_url(other, &package).unwrap(),
                    previous
                ));
            }
        }
    }

    #[test]
    fn concurrent_probes_rank_by_latency_and_fall_back_on_status_or_transport() {
        let fast = Server::start(vec![Route {
            path: "/latest.json",
            status: 200,
            delay: Duration::ZERO,
            body: serde_json::to_vec(&manifest("0.2.0")).unwrap(),
        }]);
        let slow = Server::start(vec![Route {
            path: "/latest.json",
            status: 200,
            delay: Duration::from_millis(150),
            body: serde_json::to_vec(&manifest("0.3.0")).unwrap(),
        }]);
        let failed = Server::start(vec![Route {
            path: "/latest.json",
            status: 500,
            delay: Duration::ZERO,
            body: b"error".to_vec(),
        }]);
        let transport = Server::start(vec![Route {
            path: "/latest.json",
            status: 0,
            delay: Duration::ZERO,
            body: Vec::new(),
        }]);

        let outcomes = tauri::async_runtime::block_on(probe_mirrors(probes(&[
            ("slow", &slow),
            ("failed", &failed),
            ("transport", &transport),
            ("fast", &fast),
        ])));
        let chosen = select_probe(&outcomes, MirrorPreference::Auto).unwrap();
        assert_eq!(outcomes[chosen].mirror_id, "fast");
        assert!(matches!(
            outcomes[chosen].result,
            ProbeResult::Success(ProbeBody::Json(_))
        ));

        let chosen = select_probe(&outcomes, MirrorPreference::Pinned("slow")).unwrap();
        assert_eq!(outcomes[chosen].mirror_id, "slow");

        let error = select_probe(&outcomes, MirrorPreference::Pinned("failed")).unwrap_err();
        assert!(error.contains("failed：HTTP 500"));
        assert!(!error.contains("transport"));
    }

    fn disconnected_server() -> Server {
        Server::start(vec![Route {
            path: "/latest.json",
            status: 0,
            delay: Duration::ZERO,
            body: Vec::new(),
        }])
    }

    #[test]
    fn missing_manifest_is_reachable_without_an_update() {
        let missing = Server::start(vec![]);
        let outcomes =
            tauri::async_runtime::block_on(probe_mirrors(probes(&[("github", &missing)])));
        let chosen = select_probe(&outcomes, MirrorPreference::Auto).unwrap();
        assert!(matches!(outcomes[chosen].result, ProbeResult::Status(404)));
        assert!(outcomes[chosen].latency < PROBE_TIMEOUT);
    }

    #[test]
    fn missing_manifest_survives_network_failure_but_does_not_hide_valid_feed() {
        let missing = Server::start(vec![]);
        let disconnected = disconnected_server();
        let valid = Server::start(vec![Route {
            path: "/latest.json",
            status: 200,
            delay: Duration::ZERO,
            body: serde_json::to_vec(&manifest("0.2.0")).unwrap(),
        }]);
        let outcomes = tauri::async_runtime::block_on(probe_mirrors(probes(&[
            ("github", &disconnected),
            ("ghfast", &missing),
            ("gh-proxy", &valid),
        ])));
        assert_eq!(select_probe(&outcomes[..2], MirrorPreference::Auto), Ok(1));
        assert!(select_probe(&outcomes, MirrorPreference::Pinned("ghfast"))
            .unwrap_err()
            .contains("ghfast：HTTP 404"));
    }

    #[test]
    fn all_transport_failures_are_errors() {
        let first = disconnected_server();
        let second = disconnected_server();
        let outcomes = tauri::async_runtime::block_on(probe_mirrors(probes(&[
            ("github", &first),
            ("ghfast", &second),
        ])));
        assert!(outcomes
            .iter()
            .all(|o| matches!(o.result, ProbeResult::Transport(_))));
        assert!(select_probe(&outcomes, MirrorPreference::Auto).is_err());
    }

    #[test]
    fn all_failed_probes_report_each_mirror() {
        let failed = Server::start(vec![Route {
            path: "/latest.json",
            status: 503,
            delay: Duration::ZERO,
            body: Vec::new(),
        }]);
        let outcomes =
            tauri::async_runtime::block_on(probe_mirrors(probes(&[("failed", &failed)])));
        let error = select_probe(&outcomes, MirrorPreference::Auto).unwrap_err();
        assert!(error.contains("failed"));
        assert!(error.contains("503"));
    }

    #[test]
    fn malformed_fast_manifest_does_not_outrank_a_usable_mirror() {
        let malformed = Server::start(vec![Route {
            path: "/latest.json",
            status: 200,
            delay: Duration::ZERO,
            body: b"{broken".to_vec(),
        }]);
        let valid = Server::start(vec![Route {
            path: "/latest.json",
            status: 200,
            delay: Duration::from_millis(100),
            body: serde_json::to_vec(&manifest("0.2.0")).unwrap(),
        }]);
        let outcomes = tauri::async_runtime::block_on(probe_mirrors(probes(&[
            ("malformed", &malformed),
            ("valid", &valid),
        ])));
        let chosen = select_probe(&outcomes, MirrorPreference::Auto).unwrap();
        assert_eq!(outcomes[chosen].mirror_id, "valid");
        assert!(matches!(
            outcomes[0].result,
            ProbeResult::InvalidManifest(_)
        ));
    }

    #[test]
    fn production_probe_targets_use_only_fixed_mirror_prefixes() {
        let targets = probe_targets(true, MirrorPreference::Auto, &[]).unwrap();
        assert_eq!(targets.len(), MIRROR_IDS.len());
        assert_eq!(targets[0].manifest_url.as_str(), STABLE_MANIFEST);
        assert!(targets[1]
            .manifest_url
            .as_str()
            .starts_with("https://ghfast.top/https://github.com/"));
        assert!(targets[2]
            .manifest_url
            .as_str()
            .starts_with("https://gh-proxy.com/https://github.com/"));
        assert!(matches!(
            parse_mirror_mode("mirror-ghproxy"),
            MirrorPreference::Auto
        ));
        assert!(matches!(
            parse_mirror_mode("unknown"),
            MirrorPreference::Auto
        ));
        let beta = probe_targets(false, MirrorPreference::Auto, &[]).unwrap();
        assert_eq!(beta[0].manifest_url.as_str(), BETA_MANIFEST);
    }
}
