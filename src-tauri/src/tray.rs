use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Position, Size, WebviewWindow, WindowEvent};

// 面板逻辑尺寸（物理像素 = 逻辑像素 × 缩放比），与前端面板视图保持一致
const PANEL_LOGICAL_WIDTH: f64 = 320.0;
// 仅 Windows 定位需要面板高度（面板贴任务栏上方）；窗口实际高度由窗口配置提供
#[cfg(target_os = "windows")]
const PANEL_LOGICAL_HEIGHT: f64 = 420.0;
// 面板与托盘图标的间距（逻辑像素）
const PANEL_GAP: f64 = 5.0;
// 失焦收起后短时间内的托盘点击视为"收起"动作，避免收起后又被立刻弹出
const BLUR_RACE_WINDOW: Duration = Duration::from_millis(250);

// 记录面板最近一次因失焦而收起的时刻，用于托盘点击的竞态判断
#[derive(Default)]
struct PanelBlurState(Mutex<Option<Instant>>);

pub(crate) fn default_tooltip(app: &AppHandle) -> String {
    format!(
        "{}（时屿）",
        app.config().product_name.as_deref().unwrap_or("Timelet")
    )
}

pub fn init(app: &AppHandle) -> tauri::Result<()> {
    #[cfg(target_os = "windows")]
    app.manage(MainWindowOpenLock::default());
    app.manage(PanelBlurState::default());
    app.manage(PanelMenuEntry::default());
    watch_panel_blur(app);
    watch_panel_menu_events(app);

    let open_main_item = MenuItem::with_id(app, "open-main", "打开主界面", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出 Timelet", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open_main_item, &quit])?;

    TrayIconBuilder::with_id(crate::tray_display::TRAY_ID)
        // 托盘使用独立的黑色字形图标：实底应用图标作模板渲染会变成色块
        .icon_templated(tauri::include_image!("icons/tray.png"))
        .tooltip(default_tooltip(app))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            if event.id() == "open-main" {
                open_main(app, None);
            } else if event.id() == "quit" {
                app.exit(0);
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                position: _,
                rect,
                ..
            } = event
            {
                toggle_panel(tray.app_handle(), rect.position, rect.size);
            }
        })
        .build(app)?;
    crate::tray_display::start(app)
}

// 面板右键菜单选中的条目 id：菜单事件在全局处理器中消费
#[derive(Default)]
struct PanelMenuEntry(Mutex<Option<String>>);

// 面板右键菜单事件走 App 级监听，id 加前缀与托盘菜单区分
fn watch_panel_menu_events(app: &AppHandle) {
    app.on_menu_event(move |app, event| {
        let id = event.id().0.as_str();
        if id == "panel-edit" {
            let state = app.state::<PanelMenuEntry>();
            let entry_id = state.0.lock().unwrap().take();
            open_main(app, entry_id);
        } else if id == "panel-open-main" {
            open_main(app, None);
        }
    });
}

// 待执行动作：面板"编辑详情/新增条目"先于配置窗口就绪时暂存，窗口挂载后取走
#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum EntryAction {
    List,
    #[cfg(target_os = "macos")]
    Reminders,
    Create,
    Edit {
        id: String,
    },
}

#[derive(Default)]
pub struct PendingEntryAction(Mutex<Option<EntryAction>>);

#[cfg(target_os = "windows")]
#[derive(Default)]
struct MainWindowOpenLock(Mutex<()>);

// 打开（或聚焦已存在的）主界面；带 entry_id 时进入该条目的编辑态
pub fn open_main(app: &AppHandle, entry_id: Option<String>) {
    open_main_with(app, entry_id.map(|id| EntryAction::Edit { id }));
}

#[cfg(target_os = "macos")]
pub(crate) fn open_reminders(app: &AppHandle) {
    open_main_with(app, Some(EntryAction::Reminders));
}

fn open_main_with(app: &AppHandle, action: Option<EntryAction>) {
    #[cfg(target_os = "windows")]
    {
        // WebView2 创建窗口时需要主线程继续处理消息，不能在同步命令或菜单回调内等待。
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let state = app.state::<MainWindowOpenLock>();
            // 锁只在后台任务内等待，串行检查窗口存在性与创建，避免快速点击重复创建。
            let _guard = state.0.lock().unwrap_or_else(|error| error.into_inner());
            open_main_now(&app, action);
        });
    }
    #[cfg(not(target_os = "windows"))]
    open_main_now(app, action);
}

fn open_main_now(app: &AppHandle, action: Option<EntryAction>) {
    use tauri::Emitter;

    let pending = app.state::<PendingEntryAction>();
    *pending.0.lock().unwrap() = Some(action.unwrap_or(EntryAction::List));
    if let Some(window) = app.get_webview_window("config") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        let _ = app.emit("open-entry-action", ());
        return;
    }

    #[cfg(target_os = "macos")]
    let page = "index.html?titlebar=overlay";
    #[cfg(not(target_os = "macos"))]
    let page = "index.html";

    let mut builder = tauri::webview::WebviewWindowBuilder::new(
        app,
        "config",
        tauri::WebviewUrl::App(page.into()),
    )
    .title(format!(
        "时屿 · {}",
        app.config().product_name.as_deref().unwrap_or("Timelet")
    ))
    .min_inner_size(375.0, 520.0);

    #[cfg(target_os = "macos")]
    {
        builder = builder
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true);
    }

    #[cfg(target_os = "windows")]
    {
        builder = builder.skip_taskbar(crate::settings::hide_app_icon(app));
    }

    // 创建时系统会按初始屏幕限高。先移至目标屏，再设置尺寸，避免跨屏恢复被截断。
    let bounds = crate::settings::load_window_bounds(app);
    match builder
        .visible(false)
        .inner_size(780.0, 560.0)
        .center()
        .build()
    {
        Ok(window) => {
            if let Some(bounds) = bounds {
                if let Err(error) = bounds.restore(&window) {
                    eprintln!("恢复窗口位置失败: {error}");
                    let _ = window.center();
                }
            }
            watch_config_close(app, &window);
            let _ = window.show();
            let _ = window.set_focus();
        }
        Err(err) => eprintln!("打开主界面失败: {err}"),
    }
}

// 主界面关闭时记录窗口大小与位置，供下次打开恢复
fn watch_config_close(app: &AppHandle, window: &tauri::WebviewWindow) {
    let handle = app.clone();
    let closer = window.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { .. } = event {
            if let Err(err) = crate::settings::save_window_bounds(&handle, &closer) {
                eprintln!("保存窗口状态失败: {err}");
            }
        }
    });
}

// 面板"新增条目"直达主界面的新建表单
#[tauri::command]
pub fn open_main_create(app: AppHandle) {
    open_main_with(&app, Some(EntryAction::Create));
}

// 面板"查看全部条目"打开主窗口列表（不进入新建表单）
#[tauri::command]
pub fn open_main_window(app: AppHandle) {
    open_main(&app, None);
}

// 面板缩略详情"编辑"直达该条目的编辑表单
#[tauri::command]
pub fn open_entry_editor(app: AppHandle, id: String) {
    open_main(&app, Some(id));
}

// 面板右键菜单：条目上为"编辑详情 / 打开主界面"，空白处为"打开主界面"
#[tauri::command]
pub fn show_panel_menu(
    app: AppHandle,
    window: tauri::Window,
    entry_id: Option<String>,
) -> Result<(), String> {
    use tauri::menu::{ContextMenu, Menu, MenuItem};

    let state = app.state::<PanelMenuEntry>();
    *state.0.lock().unwrap() = entry_id.clone();

    let edit_item = MenuItem::with_id(
        &app,
        "panel-edit",
        "编辑详情",
        entry_id.is_some(),
        None::<&str>,
    )
    .map_err(|e| e.to_string())?;
    let open_item = MenuItem::with_id(&app, "panel-open-main", "打开主界面", true, None::<&str>)
        .map_err(|e| e.to_string())?;
    let menu = Menu::with_items(&app, &[&edit_item, &open_item]).map_err(|e| e.to_string())?;

    menu.popup(window).map_err(|e| e.to_string())
}

// 配置窗口挂载后取走暂存的待执行动作
#[tauri::command]
pub fn take_pending_action(state: tauri::State<'_, PendingEntryAction>) -> Option<EntryAction> {
    state.0.lock().unwrap().take()
}

// 左键点击托盘图标时切换面板显隐，并在显示前按图标位置重新定位
fn toggle_panel(app: &AppHandle, icon_pos: Position, icon_size: Size) {
    let Some(panel) = app.get_webview_window("panel") else {
        return;
    };
    let state = app.state::<PanelBlurState>();

    if panel.is_visible().unwrap_or(false) {
        hide_panel(app, &panel, &state);
    } else {
        let recently_hidden = state
            .0
            .lock()
            .unwrap()
            .map(|t| t.elapsed() < BLUR_RACE_WINDOW)
            .unwrap_or(false);
        if recently_hidden {
            return;
        }
        if position_panel(&panel, icon_pos, icon_size).is_ok() {
            let _ = panel.show();
            let _ = panel.set_focus();
            let _ = app.emit("panel-visibility", true);
        }
    }
}

// 失焦时收起面板；macOS 点击菜单栏与 Windows 点击任务栏均会触发
fn watch_panel_blur(app: &AppHandle) {
    let Some(panel) = app.get_webview_window("panel") else {
        return;
    };
    let handle = app.clone();
    let blur_panel = panel.clone();
    panel.on_window_event(move |event| {
        if let WindowEvent::Focused(false) = event {
            let state = handle.state::<PanelBlurState>();
            hide_panel(&handle, &blur_panel, &state);
        }
    });
}

fn hide_panel(app: &AppHandle, panel: &WebviewWindow, state: &PanelBlurState) {
    *state.0.lock().unwrap() = Some(Instant::now());
    if panel.hide().is_ok() {
        // 隐藏的 WebView 不跑秒级时钟与提醒轮询；重新显示时前端只追赶一次。
        let _ = app.emit("panel-visibility", false);
    }
}

// 双平台定位：macOS 面板出现在菜单栏图标正下方，Windows 出现在任务栏图标上方
#[cfg(not(target_os = "macos"))]
fn position_panel(panel: &WebviewWindow, icon_pos: Position, icon_size: Size) -> tauri::Result<()> {
    let scale = panel.scale_factor()?;
    let width = PANEL_LOGICAL_WIDTH * scale;
    #[cfg(target_os = "windows")]
    let height = PANEL_LOGICAL_HEIGHT * scale;

    // 托盘事件坐标可能是逻辑值，统一转成物理坐标参与计算
    let icon_pos: tauri::PhysicalPosition<f64> = icon_pos.to_physical(scale);
    let icon_size: tauri::PhysicalSize<f64> = icon_size.to_physical(scale);

    let icon_center_x = icon_pos.x + icon_size.width / 2.0;
    let icon_edge_y = icon_pos.y + icon_size.height;

    let mut x = icon_center_x - width / 2.0;
    #[cfg(target_os = "macos")]
    let mut y = icon_edge_y + PANEL_GAP * scale;
    #[cfg(target_os = "windows")]
    let mut y = icon_pos.y - height - PANEL_GAP * scale;

    // 防止水平越界：限制在托盘图标所在显示器的范围内
    if let Ok(Some(monitor)) = panel.monitor_from_point(icon_center_x, icon_edge_y) {
        let origin = monitor.position();
        let size = monitor.size();
        let max_x = (origin.x + size.width as i32) as f64 - width;
        x = x.clamp(origin.x as f64, max_x);

        #[cfg(target_os = "macos")]
        {
            let min_y = origin.y as f64;
            if y < min_y {
                y = min_y;
            }
        }
        #[cfg(target_os = "windows")]
        {
            let max_y = (origin.y + size.height as i32) as f64 - height;
            if y > max_y {
                y = max_y;
            }
        }
    }

    panel.set_position(tauri::PhysicalPosition::new(x, y))
}

#[cfg(target_os = "macos")]
fn position_panel(panel: &WebviewWindow, icon_pos: Position, icon_size: Size) -> tauri::Result<()> {
    let Some(primary) = panel.primary_monitor()? else {
        return Err(std::io::Error::other("无法获取主显示器").into());
    };
    // macOS 指针接口以主屏比例输出，不能按隐藏面板原屏幕的比例还原。
    let cursor = panel
        .cursor_position()?
        .to_logical::<f64>(primary.scale_factor());
    // 当前运行时的 macOS 屏幕查询接收桌面逻辑坐标。
    let Some(monitor) = panel.monitor_from_point(cursor.x, cursor.y)? else {
        return Err(std::io::Error::other("无法获取点击所在显示器").into());
    };
    let scale = monitor.scale_factor();
    let origin = monitor.position().to_logical::<f64>(scale);
    let size = monitor.size().to_logical::<f64>(scale);
    let icon = icon_pos.to_logical::<f64>(scale);
    let icon_size = icon_size.to_logical::<f64>(scale);
    let height = panel
        .outer_size()?
        .to_logical::<f64>(panel.scale_factor()?)
        .height;

    // 系统多屏菜单栏可能保留另一屏的图标矩形，此时以本次点击位置为锚点。
    let matches_click = cursor.x >= icon.x
        && cursor.x <= icon.x + icon_size.width
        && cursor.y >= icon.y
        && cursor.y <= icon.y + icon_size.height;
    let (center_x, bottom_y) = if matches_click {
        (icon.x + icon_size.width / 2.0, icon.y + icon_size.height)
    } else {
        (cursor.x, origin.y + icon_size.height)
    };
    let (x, y) = panel_position_in_bounds(
        center_x,
        bottom_y,
        (origin.x, origin.y, size.width, size.height),
        height,
    );
    // 直接传逻辑坐标，跨屏移动不依赖窗口移动前的 backing scale。
    panel.set_position(tauri::LogicalPosition::new(x, y))
}

#[cfg(any(target_os = "macos", test))]
fn panel_position_in_bounds(
    center_x: f64,
    bottom_y: f64,
    bounds: (f64, f64, f64, f64),
    height: f64,
) -> (f64, f64) {
    let (left, top, width, screen_height) = bounds;
    let right = left + (width - PANEL_LOGICAL_WIDTH).max(0.0);
    let bottom = top + (screen_height - height).max(0.0);
    (
        (center_x - PANEL_LOGICAL_WIDTH / 2.0).clamp(left, right),
        (bottom_y + PANEL_GAP).clamp(top, bottom),
    )
}

#[cfg(test)]
mod positioning_tests {
    use super::panel_position_in_bounds;

    #[test]
    fn mixed_scale_anchor_is_independent_of_previous_panel_screen() {
        let desktop_anchor = tauri::LogicalPosition::new(1600.0, 24.0);
        for clicked_scale in [1.0, 2.0] {
            let event = desktop_anchor.to_physical::<f64>(clicked_scale);
            let anchor = event.to_logical::<f64>(clicked_scale);
            let position =
                panel_position_in_bounds(anchor.x, anchor.y, (1470.0, 0.0, 1920.0, 1080.0), 420.0);
            assert_eq!(position, (1470.0, 29.0));
        }
    }

    #[test]
    fn panel_stays_on_clicked_screen_across_desktop_arrangements() {
        for (bounds, anchor, expected) in [
            ((0.0, 0.0, 1470.0, 956.0), (1000.0, 25.0), (840.0, 30.0)),
            (
                (-1920.0, 0.0, 1920.0, 1080.0),
                (-20.0, 24.0),
                (-320.0, 29.0),
            ),
            (
                (0.0, -1080.0, 1920.0, 1080.0),
                (15.0, -1056.0),
                (0.0, -1051.0),
            ),
            (
                (1470.0, 956.0, 1920.0, 1080.0),
                (2000.0, 980.0),
                (1840.0, 985.0),
            ),
        ] {
            assert_eq!(
                panel_position_in_bounds(anchor.0, anchor.1, bounds, 420.0),
                expected
            );
        }
    }

    #[test]
    fn small_screen_and_bottom_edge_do_not_invert_bounds() {
        assert_eq!(
            panel_position_in_bounds(200.0, 270.0, (0.0, 0.0, 250.0, 300.0), 420.0),
            (0.0, 0.0)
        );
        assert_eq!(
            panel_position_in_bounds(1000.0, 900.0, (0.0, 0.0, 1470.0, 956.0), 420.0),
            (840.0, 536.0)
        );
    }
}
