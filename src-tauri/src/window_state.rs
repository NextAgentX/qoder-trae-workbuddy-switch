//! 主窗口几何（size / position / maximized）持久化与启动恢复。
//!
//! 参考 cc-switch `window_fit.rs`（工作区夹紧、异常尺寸回收、最小/默认边界）与
//! `linux_window_geometry.rs`（normal size 与 maximized 分离、退出时落盘）。
//!
//! 本模块不引入 `tauri-plugin-window-state`：几何存到 `store_dir().join("window-geometry.json")`，
//! 与现有配置同目录、同「临时文件 + rename」原子写纪律。
//!
//! 兼容点：
//! - 最小化 / 最大化 / 隐藏期间不把瞬时几何当成正常尺寸写盘（避免托盘唤回后窗口塌成一条）；
//! - 与 `close_to_tray` 配合：关闭请求被拦下、窗口隐藏时跳过几何采样；
//! - 退出（`ExitRequested` 带显式 code 或 `Exit`）时把最近一次几何补落盘。

use buddy_switch_core::modules::config;
use buddy_switch_core::modules::runtime_log;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{
    AppHandle, Manager, Monitor, PhysicalPosition, PhysicalSize, Runtime, WebviewWindow, Window,
    WindowEvent,
};

const MAIN_WINDOW_LABEL: &str = "main";
const GEOMETRY_FILE: &str = "window-geometry.json";
/// 拖动 / 缩放期间连续事件的落盘防抖间隔。
const SAVE_DEBOUNCE: Duration = Duration::from_millis(500);
/// 显示器热插拔 / 分辨率变化轮询间隔（tauri 无专门 monitor-changed 事件，低频轮询兜底）。
const MONITOR_WATCH_INTERVAL_MS: u64 = 1500;
/// 几何 JSON 的结构版本。v1：新增 `version` 与 `monitor`（按屏恢复）字段。
/// 读取时 `version` 缺失按 0 处理（v16 及更早的旧文件），高于本版本只告警不拒绝。
const CURRENT_GEOMETRY_VERSION: u32 = 1;

/// 配置里的默认 / 最小内容区尺寸（逻辑像素，见 `tauri.windows.conf.json`）。
const DEFAULT_LOGICAL: PhysicalSize<f64> = PhysicalSize::new(1000.0, 720.0);
const MIN_LOGICAL: PhysicalSize<f64> = PhysicalSize::new(720.0, 520.0);

/// 保存的窗口几何（物理像素；与 Tauri 窗口事件、显示器工作区一致）。
///
/// `version` / `monitor` 均带 `#[serde(default)]`：v16 及更早的旧 JSON 没有这两个字段，
/// 反序列化时分别回落 `0` / `None`，不丢窗、不回退首次启动。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
    /// 几何结构版本；旧文件缺失时为 0。
    #[serde(default)]
    pub version: u32,
    /// 保存时窗口所在显示器的标识 / 工作区；旧文件缺失时为 `None`。
    #[serde(default)]
    pub monitor: Option<SavedMonitor>,
}

/// 显示器工作区矩形（物理像素）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkArea {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// 落盘的显示器标识与工作区（物理像素），用于下次启动按屏恢复。
///
/// `name` 取 `Monitor::name()`（Windows 通常为 `\\.\DISPLAY1`）；`scale_factor` 仅作
/// 诊断 / 兼容记录，恢复时一律以**当前**显示器的 `scale_factor()` 为准。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedMonitor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub scale_factor: f64,
}

/// 显示器的运行期纯数据视图（便于单测注入；运行期由 tauri [`Monitor`] 转换）。
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorInfo {
    pub name: Option<String>,
    pub work: WorkArea,
    pub scale: f64,
}

impl SavedMonitor {
    fn from_info(info: &MonitorInfo) -> Self {
        Self {
            name: info.name.clone(),
            x: info.work.x,
            y: info.work.y,
            width: info.work.width,
            height: info.work.height,
            scale_factor: info.scale,
        }
    }
}

/// 运行期缓存的最近几何 + 上次落盘时间（主线程窗口事件内读写）。
struct GeometryState {
    latest: Mutex<Option<SavedGeometry>>,
    last_save: Mutex<Option<Instant>>,
    /// 启动时保存为最大化、但窗口此刻仍隐藏（`visible: false`，等托盘流程 show）：
    /// 对隐藏窗口直接 `maximize()` 时 Windows 不记录正确的“普通态位置”，之后点还原会
    /// 跳回默认位置。故先记下标记，等窗口首次可见 / 收到尺寸事件时再最大化。
    pending_maximize: AtomicBool,
}

impl GeometryState {
    fn new() -> Self {
        Self {
            latest: Mutex::new(None),
            last_save: Mutex::new(None),
            pending_maximize: AtomicBool::new(false),
        }
    }
}

/// 把逻辑像素尺寸按缩放因子换算成物理像素。
fn to_physical(size: PhysicalSize<f64>, scale: f64) -> PhysicalSize<u32> {
    PhysicalSize::new(
        (size.width * scale).round().max(1.0) as u32,
        (size.height * scale).round().max(1.0) as u32,
    )
}

/// 纯函数：把保存的几何夹紧到某块显示器工作区内。
///
/// - 工作区无效（宽 / 高为 0）→ 不修正，原样返回（避免把窗口压垮）；
/// - 尺寸小于最小边界 → 回收默认尺寸；大于工作区 → 收到工作区；
/// - 位置夹到工作区内，左上角不得落在工作区外；
/// - `maximized` 标记原样保留。
///
/// 返回 `None` 表示已经在工作区内、无需修正；`Some` 为夹紧后的几何。
pub fn fit_into(
    saved: SavedGeometry,
    work: WorkArea,
    minimum: PhysicalSize<u32>,
    default: PhysicalSize<u32>,
) -> Option<SavedGeometry> {
    if work.width == 0 || work.height == 0 {
        return None;
    }

    let fit_dimension = |current: u32, minimum: u32, default: u32, available: u32| -> u32 {
        if current < minimum.min(available) {
            default.max(minimum).min(available)
        } else {
            current.min(available)
        }
    };

    let width = fit_dimension(saved.width, minimum.width, default.width, work.width);
    let height = fit_dimension(saved.height, minimum.height, default.height, work.height);

    let max_x = work.x.saturating_add((work.width - width) as i32);
    let max_y = work.y.saturating_add((work.height - height) as i32);
    let fitted = SavedGeometry {
        x: saved.x.clamp(work.x, max_x),
        y: saved.y.clamp(work.y, max_y),
        width,
        height,
        maximized: saved.maximized,
        version: saved.version,
        monitor: saved.monitor.clone(),
    };

    (fitted != saved).then_some(fitted)
}

/// 两个工作区矩形的交集面积（物理像素²）；不相交返回 `None`。
fn intersection_area(a: WorkArea, b: WorkArea) -> Option<u64> {
    let left = a.x.max(b.x);
    let top = a.y.max(b.y);
    let right = a.x.saturating_add(a.width as i32).min(b.x.saturating_add(b.width as i32));
    let bottom = a.y.saturating_add(a.height as i32).min(b.y.saturating_add(b.height as i32));
    let width = right - left;
    let height = bottom - top;
    (width > 0 && height > 0).then(|| width as u64 * height as u64)
}

/// 纯函数：按保存的显示器信息在当前显示器列表中选择恢复目标。
///
/// 匹配顺序：
/// 1. **名称精确匹配**：`Monitor::name()` 相同（显示器改名 / 换接口但仍是同一块屏）；
/// 2. **工作区重合度最大**：名称缺失或变化时，按物理矩形交集兜底，覆盖主屏更换、
///    负坐标副屏、分辨率 / 缩放变化；
/// 3. 都不命中（显示器被拔、旧文件无 `monitor` 字段、显示器列表为空）→ `None`，
///    调用方回退到窗口当前所在 / 主屏工作区（见 [`current_monitor_info`]）。
///
/// 抽成纯函数是为了在无显示器的 `cargo test` 环境下覆盖拔屏 / 改名 / 负坐标等分支。
pub fn select_monitor_work_area(
    saved: Option<&SavedMonitor>,
    monitors: &[MonitorInfo],
) -> Option<MonitorInfo> {
    let saved = saved?;
    if monitors.is_empty() {
        return None;
    }
    if let Some(name) = saved.name.as_deref() {
        if let Some(found) = monitors.iter().find(|monitor| monitor.name.as_deref() == Some(name)) {
            return Some(found.clone());
        }
    }
    let saved_work = WorkArea {
        x: saved.x,
        y: saved.y,
        width: saved.width,
        height: saved.height,
    };
    let mut best: Option<(u64, &MonitorInfo)> = None;
    for monitor in monitors {
        if let Some(area) = intersection_area(saved_work, monitor.work) {
            if best.map_or(true, |(best_area, _)| area > best_area) {
                best = Some((area, monitor));
            }
        }
    }
    best.map(|(_, monitor)| monitor.clone())
}

/// 显示器运行期指纹（有序、可比较）：name / 工作区位置尺寸 / scale。
///
/// 轮询时把 `available_monitors()` 转成指纹与上一轮比较，以检测热插拔、分辨率 /
/// 缩放变化；排序后与枚举顺序无关。`f64` 仅用于 `PartialEq`（测试与同源 tauri 读数比较）。
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorFingerprint {
    pub name: Option<String>,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

/// 生成与枚举顺序无关的显示器指纹（按位置 / 名称排序）。
pub fn monitor_signature(monitors: &[MonitorInfo]) -> Vec<MonitorFingerprint> {
    let mut signature: Vec<MonitorFingerprint> = monitors
        .iter()
        .map(|monitor| MonitorFingerprint {
            name: monitor.name.clone(),
            x: monitor.work.x,
            y: monitor.work.y,
            width: monitor.work.width,
            height: monitor.work.height,
            scale: monitor.scale,
        })
        .collect();
    signature.sort_by(|a, b| {
        (a.x, a.y, a.name.clone()).cmp(&(b.x, b.y, b.name.clone()))
    });
    signature
}

/// 轮询决策结果：无动作 / 当前屏夹回 / 迁移到指定显示器。
#[derive(Debug, Clone, PartialEq)]
pub enum MonitorAction {
    /// 列表无实质变化，或窗口处于隐藏 / 最小化 / 最大化 / 全屏态：不动。
    None,
    /// 原显示器仍在，但窗口越界：按当前屏工作区 refit 夹回。
    RefitCurrent,
    /// 窗口所在显示器消失（热拔）：迁移到目标显示器工作区。
    Migrate { target: MonitorInfo },
}

/// 窗口外框是否完整落在某工作区内（含边界）。
fn geometry_inside_work(geometry: &SavedGeometry, work: WorkArea) -> bool {
    let right = geometry.x.saturating_add(geometry.width as i32);
    let bottom = geometry.y.saturating_add(geometry.height as i32);
    let work_right = work.x.saturating_add(work.width as i32);
    let work_bottom = work.y.saturating_add(work.height as i32);
    geometry.x >= work.x
        && geometry.y >= work.y
        && right <= work_right
        && bottom <= work_bottom
}

/// 窗口外框是否与所有显示器工作区都不相交（彻底丢失，如被外部 `SetWindowPos`
/// 移到屏外）。贴边 / 部分相交不算丢失，避免与用户刻意贴边放置冲突。
pub fn window_off_all_monitors(geometry: &SavedGeometry, monitors: &[MonitorInfo]) -> bool {
    if monitors.is_empty() {
        return false;
    }
    let right = geometry.x.saturating_add(geometry.width as i32);
    let bottom = geometry.y.saturating_add(geometry.height as i32);
    !monitors.iter().any(|monitor| {
        let work_right = monitor.work.x.saturating_add(monitor.work.width as i32);
        let work_bottom = monitor.work.y.saturating_add(monitor.work.height as i32);
        // 严格正面积相交；边界接触（==）视为仍在屏上。
        geometry.x < work_right
            && right > monitor.work.x
            && geometry.y < work_bottom
            && bottom > monitor.work.y
    })
}

/// 热拔迁移目标选择：优先主显示器（按名称匹配），否则选与旧窗口中心最近的屏。
fn pick_migration_target<'a>(
    monitors: &'a [MonitorInfo],
    primary_name: Option<&str>,
    geometry: &SavedGeometry,
) -> Option<&'a MonitorInfo> {
    if let Some(name) = primary_name {
        if let Some(primary) = monitors
            .iter()
            .find(|monitor| monitor.name.as_deref() == Some(name))
        {
            return Some(primary);
        }
    }
    let center_x = geometry.x.saturating_add((geometry.width / 2) as i32);
    let center_y = geometry.y.saturating_add((geometry.height / 2) as i32);
    monitors.iter().min_by_key(|monitor| {
        let monitor_center_x = monitor.work.x.saturating_add((monitor.work.width / 2) as i32);
        let monitor_center_y = monitor.work.y.saturating_add((monitor.work.height / 2) as i32);
        (monitor_center_x - center_x).abs() + (monitor_center_y - center_y).abs()
    })
}

/// 纯函数：根据上一轮指纹与当前显示器列表决定轮询动作。
///
/// - 窗口非普通态（隐藏 / 最小化 / 最大化 / 全屏）或列表为空 → [`MonitorAction::None`]；
/// - 指纹无变化 → [`MonitorAction::None`]（热插但窗口仍在屏内也不动作）；
/// - 窗口当前所在屏消失（热拔，或读不到当前屏名但窗口已不在任何屏内）→
///   [`MonitorAction::Migrate`]（主显示器优先，否则最近屏）；
/// - 原屏仍在但窗口越界 → [`MonitorAction::RefitCurrent`]；
/// - 其余（热插增屏、窗口仍在原屏工作区内）→ [`MonitorAction::None`]。
pub fn decide_monitor_change(
    prev_sig: &[MonitorFingerprint],
    curr_monitors: &[MonitorInfo],
    current_monitor_name: Option<&str>,
    current_geometry: &SavedGeometry,
    window_normal: bool,
    primary_name: Option<&str>,
) -> MonitorAction {
    if !window_normal || curr_monitors.is_empty() {
        return MonitorAction::None;
    }
    let curr_sig = monitor_signature(curr_monitors);
    if curr_sig == prev_sig {
        return MonitorAction::None;
    }

    let current_present = match current_monitor_name {
        Some(name) => curr_monitors
            .iter()
            .any(|monitor| monitor.name.as_deref() == Some(name)),
        None => curr_monitors
            .iter()
            .any(|monitor| geometry_inside_work(current_geometry, monitor.work)),
    };
    if !current_present {
        return pick_migration_target(curr_monitors, primary_name, current_geometry)
            .map(|target| MonitorAction::Migrate {
                target: target.clone(),
            })
            .unwrap_or(MonitorAction::None);
    }

    // 读不到当前屏名但窗口仍在某块屏内：不主动 refit（避免误判到第一块屏）。
    let Some(name) = current_monitor_name else {
        return MonitorAction::None;
    };
    let Some(current_monitor) = curr_monitors
        .iter()
        .find(|monitor| monitor.name.as_deref() == Some(name))
    else {
        return MonitorAction::None;
    };
    if !geometry_inside_work(current_geometry, current_monitor.work) {
        return MonitorAction::RefitCurrent;
    }
    MonitorAction::None
}

/// 纯函数：把迁移窗口的几何夹到目标显示器工作区，并刷新 monitor / version 字段。
pub fn migrate_into_target(current: &SavedGeometry, target: &MonitorInfo) -> SavedGeometry {
    let minimum = to_physical(MIN_LOGICAL, target.scale);
    let default = to_physical(DEFAULT_LOGICAL, target.scale);
    let mut fitted = fit_into(current.clone(), target.work, minimum, default)
        .unwrap_or_else(|| current.clone());
    fitted.version = CURRENT_GEOMETRY_VERSION;
    fitted.monitor = Some(SavedMonitor::from_info(target));
    fitted
}

/// 启动入口：在 `setup` 里调用。先恢复落盘几何，再按既有托盘可见性路径呈现。
pub fn init<R: Runtime>(app: &AppHandle<R>) {
    app.manage(GeometryState::new());
    restore(app);
}

/// 读取落盘几何；文件缺失 / 解析失败都视为首次启动（不阻断）。
fn read_saved() -> Option<SavedGeometry> {
    let path = config::store_dir().join(GEOMETRY_FILE);
    let bytes = std::fs::read(&path).ok()?;
    match serde_json::from_slice::<SavedGeometry>(&bytes) {
        Ok(geometry) => {
            // 前向兼容：更高版本只告警，仍按当前结构读取（serde 忽略未知字段），不丢窗。
            if geometry.version > CURRENT_GEOMETRY_VERSION {
                runtime_log::warn(
                    "window-state",
                    format!(
                        "几何文件 version={} 高于当前支持 {CURRENT_GEOMETRY_VERSION}，按兼容模式读取",
                        geometry.version
                    ),
                );
            }
            Some(geometry)
        }
        Err(error) => {
            runtime_log::warn("window-state", format!("解析窗口几何失败，按默认尺寸启动: {error}"));
            None
        }
    }
}

/// 原子写落盘几何；目录不存在先建。
fn write_saved(geometry: &SavedGeometry) {
    let directory = config::store_dir();
    if let Err(error) = config::ensure_private_dir(&directory) {
        runtime_log::warn("window-state", format!("创建配置目录失败: {error}"));
        return;
    }
    let path = directory.join(GEOMETRY_FILE);
    let content = match serde_json::to_vec(geometry) {
        Ok(content) => content,
        Err(error) => {
            runtime_log::warn("window-state", format!("编码窗口几何失败: {error}"));
            return;
        }
    };
    if let Err(error) = config::atomic_write_bytes(&path, &content) {
        runtime_log::warn("window-state", format!("保存窗口几何失败: {error}"));
    }
}

/// 把 tauri [`Monitor`] 转成纯数据 [`MonitorInfo`]。
fn monitor_info_from_tauri(monitor: &Monitor) -> MonitorInfo {
    let work = monitor.work_area();
    MonitorInfo {
        name: monitor.name().map(String::clone),
        work: WorkArea {
            x: work.position.x,
            y: work.position.y,
            width: work.size.width,
            height: work.size.height,
        },
        scale: monitor.scale_factor(),
    }
}

/// 列出显示器列表并转成纯数据视图；读取失败按空列表处理。
fn monitors_to_infos(monitors: tauri::Result<Vec<Monitor>>) -> Vec<MonitorInfo> {
    monitors
        .map(|list| list.iter().map(monitor_info_from_tauri).collect())
        .unwrap_or_default()
}

/// 取「当前显示器，取不到回退主屏」的纯数据视图。
fn current_monitor_from_results(
    current: tauri::Result<Option<Monitor>>,
    primary: tauri::Result<Option<Monitor>>,
) -> Option<MonitorInfo> {
    let monitor = current.ok().flatten().or_else(|| primary.ok().flatten())?;
    Some(monitor_info_from_tauri(&monitor))
}

// tauri 2 的 `WebviewWindow` 不实现 `Deref<Target = Window>`，两者各自暴露同名的
// `current_monitor / primary_monitor / available_monitors` 委托方法；restore/refit 持有
// `WebviewWindow`，故这里只提供 webview 接收者版本（`Window` 接收者仅需 current_monitor_info）。
fn list_monitor_infos_webview<R: Runtime>(window: &WebviewWindow<R>) -> Vec<MonitorInfo> {
    monitors_to_infos(window.available_monitors())
}

fn current_monitor_info<R: Runtime>(window: &Window<R>) -> Option<MonitorInfo> {
    current_monitor_from_results(window.current_monitor(), window.primary_monitor())
}

fn current_monitor_info_webview<R: Runtime>(window: &WebviewWindow<R>) -> Option<MonitorInfo> {
    current_monitor_from_results(window.current_monitor(), window.primary_monitor())
}

/// 启动恢复：优先回到保存时所在显示器，尺寸 / 位置夹紧到该屏工作区后再应用；
/// 保存为最大化的，恢复后最大化。
fn restore<R: Runtime>(app: &AppHandle<R>) {
    let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
        return;
    };
    let Some(mut saved) = read_saved() else {
        return;
    };

    // 多屏按屏恢复：先在当前显示器列表里匹配保存的 monitor（名称 / 工作区重合度），
    // 匹配不到（拔屏 / 改名 / 旧文件无 monitor）再回退窗口当前所在 / 主屏。
    let monitors = list_monitor_infos_webview(&window);
    let Some(monitor) = select_monitor_work_area(saved.monitor.as_ref(), &monitors)
        .or_else(|| current_monitor_info_webview(&window))
    else {
        return;
    };
    let minimum = to_physical(MIN_LOGICAL, monitor.scale);
    let default = to_physical(DEFAULT_LOGICAL, monitor.scale);

    if let Some(fitted) = fit_into(saved.clone(), monitor.work, minimum, default) {
        saved = fitted;
    }

    // 升级落盘：旧格式（无 version / monitor）在启动恢复后立即写回，使下次启动可按屏
    // 恢复，也便于真机脚本读文件断言结构已升级。monitor 记录本次实际使用的显示器。
    saved.version = CURRENT_GEOMETRY_VERSION;
    saved.monitor = Some(SavedMonitor::from_info(&monitor));

    // 落盘 / 回读的 `width/height` 是**外框**尺寸（`outer_size`），而 Tauri 的 `set_size`
    // 收的是**内容区**尺寸（对齐 cc-switch `window_fit.rs:184-192`）。直接回填外框尺寸会
    // 让窗口每启动一次就变大一圈边框厚度，故这里按「外框 − 当前边框」换算后再设置。
    let frame = current_frame(&window);
    let inner = inner_size_for_outer(
        PhysicalSize::new(saved.width, saved.height),
        frame,
    );

    // 最大化窗口的正常几何由系统负责；这里只恢复普通态尺寸 / 位置，再请求最大化。
    let _ = window.set_size(inner);
    let _ = window.set_position(PhysicalPosition::new(saved.x, saved.y));
    write_saved(&saved);

    let Some(state) = app.try_state::<GeometryState>() else {
        return;
    };
    if saved.maximized {
        // 让内存缓存与磁盘一致：退出前未再收到事件也能把 normal 几何 + maximized 正确落盘。
        *state.latest.lock().unwrap() = Some(saved);
        if window.is_visible().unwrap_or(false) {
            let _ = window.maximize();
        } else {
            state.pending_maximize.store(true, Ordering::SeqCst);
        }
    }
}

/// 当前窗口的边框厚度（外框 − 内容区）；任一读取失败时按 0 处理（不缩放尺寸）。
fn current_frame<R: Runtime>(window: &WebviewWindow<R>) -> PhysicalSize<u32> {
    let (Ok(outer), Ok(inner)) = (window.outer_size(), window.inner_size()) else {
        return PhysicalSize::new(0, 0);
    };
    PhysicalSize::new(
        outer.width.saturating_sub(inner.width),
        outer.height.saturating_sub(inner.height),
    )
}

/// 纯函数：把外框尺寸换算成 `set_size` 需要的内容区尺寸（至少 1px，避免无符号下溢）。
fn inner_size_for_outer(outer: PhysicalSize<u32>, frame: PhysicalSize<u32>) -> PhysicalSize<u32> {
    PhysicalSize::new(
        outer.width.saturating_sub(frame.width).max(1),
        outer.height.saturating_sub(frame.height).max(1),
    )
}

/// 窗口显示（含从托盘唤回）后再次把当前普通态几何夹紧到工作区。
///
/// 对齐 cc-switch：每次 show 都调 `fit_to_work_area`（`lib.rs:748,1604`），避免任务栏 /
/// 显示器在运行期变化后，从托盘唤回的窗口压在任务栏下或落到屏幕外。
/// 最大化 / 全屏 / 最小化由系统负责，不在这里改尺寸。
pub fn refit<R: Runtime>(window: &WebviewWindow<R>) {
    if window.is_minimized().unwrap_or(false)
        || window.is_maximized().unwrap_or(false)
        || window.is_fullscreen().unwrap_or(false)
    {
        return;
    }
    let (Ok(position), Ok(outer), Ok(inner)) = (
        window.outer_position(),
        window.outer_size(),
        window.inner_size(),
    ) else {
        return;
    };
    // show 路径按窗口**当前所在**显示器的工作区夹紧（运行期换屏 / 任务栏变化都兜底）。
    let Some(monitor) = current_monitor_info_webview(window) else {
        return;
    };
    let frame = PhysicalSize::new(
        outer.width.saturating_sub(inner.width),
        outer.height.saturating_sub(inner.height),
    );
    let current = SavedGeometry {
        x: position.x,
        y: position.y,
        width: outer.width,
        height: outer.height,
        maximized: false,
        version: CURRENT_GEOMETRY_VERSION,
        monitor: None,
    };
    let Some(fitted) = fit_into(
        current.clone(),
        monitor.work,
        to_physical(MIN_LOGICAL, monitor.scale),
        to_physical(DEFAULT_LOGICAL, monitor.scale),
    ) else {
        return;
    };
    if fitted.width != current.width || fitted.height != current.height {
        let _ = window.set_size(inner_size_for_outer(
            PhysicalSize::new(fitted.width, fitted.height),
            frame,
        ));
    }
    if fitted.x != current.x || fitted.y != current.y {
        let _ = window.set_position(PhysicalPosition::new(fitted.x, fitted.y));
    }
}

/// 从当前窗口实时采样**普通态**几何；最小化 / 隐藏 / 外框读取失败返回 `None`。
fn sample_normal<R: Runtime>(window: &Window<R>) -> Option<SavedGeometry> {
    let position = window.outer_position().ok()?;
    let size = window.outer_size().ok()?;
    let monitor = current_monitor_info(window).as_ref().map(SavedMonitor::from_info);
    Some(SavedGeometry {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
        maximized: false,
        version: CURRENT_GEOMETRY_VERSION,
        monitor,
    })
}

/// 事件循环内采样并按防抖落盘。
///
/// 最大化态**不覆盖**普通尺寸 / 位置（对齐 cc-switch 的 normal 与 maximized 分离）：
/// 只把已缓存的普通几何的 `maximized` 标记翻成 true，否则「最大化状态下退出，下次
/// 还原」会得到一个几乎铺满屏幕的“普通”窗口。
fn track<R: Runtime>(window: &Window<R>, state: &GeometryState) {
    if window.is_minimized().unwrap_or(false) || !window.is_visible().unwrap_or(true) {
        return;
    }

    let maximized = window.is_maximized().unwrap_or(false);
    if maximized {
        let mut guard = state.latest.lock().unwrap();
        let Some(geometry) = guard.as_mut() else {
            // 还没有采到过普通几何（例如启动即最大化）：保持磁盘上的既有记录不动。
            return;
        };
        if geometry.maximized {
            return;
        }
        geometry.maximized = true;
        geometry.version = CURRENT_GEOMETRY_VERSION;
        // 最大化可能发生在另一块显示器（Win+Shift+方向键等）：把 monitor 刷新为当前屏，
        // 普通几何的 x/y/w/h 仍保留最大化前的值（normal / maximized 分离）。
        if let Some(info) = current_monitor_info(window) {
            geometry.monitor = Some(SavedMonitor::from_info(&info));
        }
        let snapshot = geometry.clone();
        drop(guard);
        save_throttled(state, snapshot);
        return;
    }

    let Some(geometry) = sample_normal(window) else {
        return;
    };
    *state.latest.lock().unwrap() = Some(geometry.clone());
    save_throttled(state, geometry);
}

/// 防抖落盘：距上次落盘不足 [`SAVE_DEBOUNCE`] 时只更新内存缓存（退出 / 收托盘前由
/// [`flush_latest`] 补落盘）。
fn save_throttled(state: &GeometryState, geometry: SavedGeometry) {
    let should_save = match *state.last_save.lock().unwrap() {
        Some(last) => last.elapsed() >= SAVE_DEBOUNCE,
        None => true,
    };
    if should_save {
        *state.last_save.lock().unwrap() = Some(Instant::now());
        write_saved(&geometry);
    }
}

/// 把最近一次采样的几何立即落盘（进程退出 / 主窗口关闭转托盘前兜底防抖窗口内的改动）。
fn flush_latest(state: &GeometryState) {
    let latest = state.latest.lock().unwrap().clone();
    if let Some(geometry) = latest {
        *state.last_save.lock().unwrap() = Some(Instant::now());
        write_saved(&geometry);
    }
}

/// 应用级窗口事件转发：只处理主窗口；拖动 / 缩放时更新缓存并防抖保存。
pub fn on_window_event<R: Runtime>(window: &Window<R>, event: &WindowEvent) {
    if window.label() != MAIN_WINDOW_LABEL {
        return;
    }
    let Some(state) = window.app_handle().try_state::<GeometryState>() else {
        return;
    };
    // 隐藏态启动且保存为最大化：等窗口首次可见（show / focus / 尺寸事件）后再最大化。
    if state.pending_maximize.load(Ordering::SeqCst) && window.is_visible().unwrap_or(false) {
        if state.pending_maximize.swap(false, Ordering::SeqCst) {
            let _ = window.maximize();
        }
    }
    match event {
        WindowEvent::Resized(_) | WindowEvent::Moved(_) => track(window, state.inner()),
        WindowEvent::CloseRequested { .. } => flush_latest(state.inner()),
        // DPI / 缩放运行期变化（含把窗口拖到不同 scale 的显示器）：v17.2 用户裁决改为
        // **普通态主动 refit**——按事件新 scale 换算 MIN/DEFAULT 物理边界并夹到当前屏
        // 工作区（`handle_scale_factor_changed`），避免跨 scale 后窗口越界 / 过小；
        // 最大化 / 最小化 / 全屏由系统负责，处理器内部守卫跳过。
        WindowEvent::ScaleFactorChanged {
            scale_factor,
            new_inner_size,
            ..
        } => handle_scale_factor_changed(window, *scale_factor, *new_inner_size),
        _ => {}
    }
}

/// 退出事件：把最近一次几何补落盘（兜底防抖窗口内未写盘的部分）。
pub fn on_run_event<R: Runtime>(app: &AppHandle<R>, event: &tauri::RunEvent) {
    let flush = matches!(event, tauri::RunEvent::Exit)
        || matches!(event, tauri::RunEvent::ExitRequested { code: Some(_), .. });
    if !flush {
        return;
    }
    let Some(state) = app.try_state::<GeometryState>() else {
        return;
    };
    flush_latest(state.inner());
}

/// 纯函数：跨 scale（含拖到不同缩放显示器）后按新 scale 重新夹取当前物理几何。
///
/// 输入为事件时刻窗口的当前物理外框几何、事件给出的新 scale 与目标显示器信息；
/// 输出夹取后的几何（`monitor` 刷新为目标屏、`version` 置当前版本）。调用方比较
/// 返回值与实时外框 / 位置决定是否 `set_size` / `set_position`。
///
/// - 小 scale → 大 scale：旧物理尺寸可能低于新 MIN 物理边界，`fit_into` 回收默认尺寸，
///   再夹到工作区，保证不产生超出屏幕的窗口；
/// - 大 scale → 小 scale：超出工作区的尺寸被收缩；
/// - 已在工作区内时仍返回刷新了 `monitor.scale_factor` 的几何（供落盘更新 scale 字段）。
pub fn reclamp_for_scale(
    current: SavedGeometry,
    new_scale: f64,
    monitor: &MonitorInfo,
) -> SavedGeometry {
    let minimum = to_physical(MIN_LOGICAL, new_scale);
    let default = to_physical(DEFAULT_LOGICAL, new_scale);
    let mut fitted = fit_into(current.clone(), monitor.work, minimum, default)
        .unwrap_or_else(|| current.clone());
    fitted.version = CURRENT_GEOMETRY_VERSION;
    fitted.monitor = Some(SavedMonitor::from_info(monitor));
    fitted
}

/// `ScaleFactorChanged` 事件的主动重排：普通态下按新 scale 夹到当前显示器工作区。
///
/// 守卫与 [`refit`] 一致：最小化 / 最大化 / 全屏由系统负责，不在这里改尺寸；
/// 任一几何读取失败即放弃（不 panic）。`new_inner_size` 为事件载荷的新内容区物理尺寸，
/// 用于推算外框边框厚度。
fn handle_scale_factor_changed<R: Runtime>(
    window: &Window<R>,
    scale_factor: f64,
    new_inner_size: PhysicalSize<u32>,
) {
    if window.is_minimized().unwrap_or(false)
        || window.is_maximized().unwrap_or(false)
        || window.is_fullscreen().unwrap_or(false)
    {
        return;
    }
    let (Ok(position), Ok(outer)) = (window.outer_position(), window.outer_size()) else {
        return;
    };
    let Some(monitor) = current_monitor_info(window) else {
        return;
    };
    let current = SavedGeometry {
        x: position.x,
        y: position.y,
        width: outer.width,
        height: outer.height,
        maximized: false,
        version: CURRENT_GEOMETRY_VERSION,
        monitor: None,
    };
    let fitted = reclamp_for_scale(current.clone(), scale_factor, &monitor);
    let frame = PhysicalSize::new(
        outer.width.saturating_sub(new_inner_size.width),
        outer.height.saturating_sub(new_inner_size.height),
    );
    if fitted.width != outer.width || fitted.height != outer.height {
        let _ = window.set_size(inner_size_for_outer(
            PhysicalSize::new(fitted.width, fitted.height),
            frame,
        ));
    }
    if fitted.x != position.x || fitted.y != position.y {
        let _ = window.set_position(PhysicalPosition::new(fitted.x, fitted.y));
    }
    write_saved(&fitted);
    if let Some(state) = window.app_handle().try_state::<GeometryState>() {
        *state.latest.lock().unwrap() = Some(fitted);
    }
}

/// 显示器热插拔 / 分辨率 / 缩放变化的轮询兜底（tauri 无专门 monitor-changed 事件）。
///
/// 每 [`MONITOR_WATCH_INTERVAL_MS`] 枚举一次显示器并与上一轮指纹比较：
/// - 热拔当前屏 → 迁移到主屏 / 最近屏并夹取；
/// - 列表变化但原屏仍在 → 仅在窗口越界时 refit；
/// - 指纹不变但窗口彻底离开所有屏（外部 `SetWindowPos` 等）→ 迁移 / 夹回；
/// - 隐藏 / 最小化 / 最大化 / 全屏态不动作。
///
/// 直接在 tokio 异步任务里调用 `WebviewWindow` 方法：tauri 的 `set_size` /
/// `set_position` / 枚举方法经 dispatcher 线程安全派发（与 `external_login_webview`
/// 在 `async_runtime::spawn` 内 `handle.destroy()` 同模式）。
#[cfg(desktop)]
pub fn spawn_monitor_watch<R: Runtime>(app: AppHandle<R>) {
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(MONITOR_WATCH_INTERVAL_MS));
        let mut prev_sig: Option<Vec<MonitorFingerprint>> = None;
        loop {
            interval.tick().await;
            let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) else {
                continue;
            };
            let normal = window.is_visible().unwrap_or(false)
                && !window.is_minimized().unwrap_or(false)
                && !window.is_maximized().unwrap_or(false)
                && !window.is_fullscreen().unwrap_or(false);
            let monitors = list_monitor_infos_webview(&window);
            if monitors.is_empty() {
                continue;
            }
            let sig = monitor_signature(&monitors);
            let Some(previous) = prev_sig.clone() else {
                prev_sig = Some(sig);
                continue;
            };

            let current_name = window
                .current_monitor()
                .ok()
                .flatten()
                .and_then(|monitor| monitor.name().map(String::clone));
            let primary_name = window
                .primary_monitor()
                .ok()
                .flatten()
                .and_then(|monitor| monitor.name().map(String::clone));
            let geometry = match (window.outer_position(), window.outer_size()) {
                (Ok(position), Ok(size)) => SavedGeometry {
                    x: position.x,
                    y: position.y,
                    width: size.width,
                    height: size.height,
                    maximized: false,
                    version: CURRENT_GEOMETRY_VERSION,
                    monitor: None,
                },
                _ => {
                    prev_sig = Some(sig);
                    continue;
                }
            };

            let mut action = decide_monitor_change(
                &previous,
                &monitors,
                current_name.as_deref(),
                &geometry,
                normal,
                primary_name.as_deref(),
            );
            // 指纹未变但窗口被外部移到所有屏之外：兜底迁移 / 夹回（不与贴边放置冲突）。
            if matches!(action, MonitorAction::None)
                && normal
                && window_off_all_monitors(&geometry, &monitors)
            {
                action = pick_migration_target(&monitors, primary_name.as_deref(), &geometry)
                    .map(|target| MonitorAction::Migrate {
                        target: target.clone(),
                    })
                    .unwrap_or(MonitorAction::None);
            }

            match action {
                MonitorAction::None => {}
                MonitorAction::RefitCurrent => refit(&window),
                MonitorAction::Migrate { target } => {
                    let migrated = migrate_into_target(&geometry, &target);
                    let frame = current_frame(&window);
                    if migrated.width != geometry.width || migrated.height != geometry.height {
                        let _ = window.set_size(inner_size_for_outer(
                            PhysicalSize::new(migrated.width, migrated.height),
                            frame,
                        ));
                    }
                    let _ = window.set_position(PhysicalPosition::new(migrated.x, migrated.y));
                    write_saved(&migrated);
                    if let Some(state) = app.try_state::<GeometryState>() {
                        *state.latest.lock().unwrap() = Some(migrated);
                    }
                }
            }
            prev_sig = Some(sig);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: WorkArea = WorkArea {
        x: 0,
        y: 0,
        width: 1920,
        height: 1032,
    };
    const MINIMUM: PhysicalSize<u32> = PhysicalSize::new(720, 520);
    const DEFAULT: PhysicalSize<u32> = PhysicalSize::new(1000, 720);

    fn saved(x: i32, y: i32, width: u32, height: u32, maximized: bool) -> SavedGeometry {
        SavedGeometry {
            x,
            y,
            width,
            height,
            maximized,
            version: CURRENT_GEOMETRY_VERSION,
            monitor: None,
        }
    }

    fn monitor(name: Option<&str>, x: i32, y: i32, width: u32, height: u32, scale: f64) -> MonitorInfo {
        MonitorInfo {
            name: name.map(str::to_string),
            work: WorkArea { x, y, width, height },
            scale,
        }
    }

    fn saved_monitor(name: Option<&str>, x: i32, y: i32, width: u32, height: u32) -> SavedMonitor {
        SavedMonitor {
            name: name.map(str::to_string),
            x,
            y,
            width,
            height,
            scale_factor: 1.0,
        }
    }

    #[test]
    fn window_inside_work_area_is_left_alone() {
        assert_eq!(
            fit_into(saved(100, 100, 1000, 650, false), WORK, MINIMUM, DEFAULT),
            None,
        );
        assert_eq!(
            fit_into(saved(0, 0, 1920, 1032, true), WORK, MINIMUM, DEFAULT),
            None,
        );
    }

    #[test]
    fn corrupted_strip_recovers_to_default_size() {
        for (width, height) in [(180u32, 30u32), (0u32, 0u32), (1u32, 1u32)] {
            assert_eq!(
                fit_into(saved(100, 100, width, height, false), WORK, MINIMUM, DEFAULT),
                Some(saved(100, 100, 1000, 720, false)),
            );
        }
    }

    #[test]
    fn window_under_taskbar_moves_up() {
        // 底部压在任务栏下 100px：650 高、y=482 → y 收到 382。
        assert_eq!(
            fit_into(saved(300, 482, 1000, 650, false), WORK, MINIMUM, DEFAULT),
            Some(saved(300, 382, 1000, 650, false)),
        );
    }

    #[test]
    fn window_past_left_and_top_edges_moves_in() {
        assert_eq!(
            fit_into(saved(-200, -40, 1000, 650, false), WORK, MINIMUM, DEFAULT),
            Some(saved(0, 0, 1000, 650, false)),
        );
    }

    #[test]
    fn window_larger_than_work_area_shrinks_to_it() {
        assert_eq!(
            fit_into(saved(50, 50, 2400, 1400, false), WORK, MINIMUM, DEFAULT),
            Some(saved(0, 0, 1920, 1032, false)),
        );
    }

    #[test]
    fn secondary_monitor_with_negative_coordinates() {
        let work = WorkArea {
            x: -1860,
            y: 0,
            width: 1860,
            height: 1080,
        };
        assert_eq!(
            fit_into(saved(-1950, 200, 1000, 650, false), work, MINIMUM, DEFAULT),
            Some(saved(-1860, 200, 1000, 650, false)),
        );
        assert_eq!(
            fit_into(saved(-1500, 200, 1000, 650, false), work, MINIMUM, DEFAULT),
            None,
        );
    }

    #[test]
    fn invalid_work_area_does_not_collapse_window() {
        for work in [
            WorkArea { x: 0, y: 0, width: 0, height: 1032 },
            WorkArea { x: 0, y: 0, width: 1920, height: 0 },
        ] {
            assert_eq!(
                fit_into(saved(100, 100, 1000, 720, true), work, MINIMUM, DEFAULT),
                None,
            );
        }
    }

    #[test]
    fn maximized_flag_is_preserved_through_fit() {
        let fitted = fit_into(saved(-200, -40, 180, 30, true), WORK, MINIMUM, DEFAULT)
            .expect("should be fitted");
        assert!(fitted.maximized);
        assert_eq!(fitted.width, 1000);
        assert_eq!(fitted.height, 720);
    }

    #[test]
    fn only_corrupted_dimension_is_reset() {
        assert_eq!(
            fit_into(saved(100, 100, 1400, 30, false), WORK, MINIMUM, DEFAULT),
            Some(saved(100, 100, 1400, 720, false)),
        );
        assert_eq!(
            fit_into(saved(100, 100, 30, 800, false), WORK, MINIMUM, DEFAULT),
            Some(saved(100, 100, 1000, 800, false)),
        );
    }

    #[test]
    fn logical_size_converts_to_physical_at_fractional_scale() {
        let size = to_physical(MIN_LOGICAL, 1.25);
        assert_eq!(size, PhysicalSize::new(900, 650));
        let size = to_physical(DEFAULT_LOGICAL, 1.5);
        assert_eq!(size, PhysicalSize::new(1500, 1080));
    }

    #[test]
    fn outer_size_is_converted_back_to_inner_size_before_restore() {
        // 无边框窗口外框 = 内容区 + 阴影边框（实测 1014×728 外框对应 1000×720 内容区）。
        let frame = PhysicalSize::new(14, 8);
        let outer = PhysicalSize::new(1014, 728);
        assert_eq!(inner_size_for_outer(outer, frame), PhysicalSize::new(1000, 720));
        // 往返稳定：restore 写回内容区尺寸后，下次采到的外框仍等于上次落盘的外框。
        let restored_outer = PhysicalSize::new(
            inner_size_for_outer(outer, frame).width + frame.width,
            inner_size_for_outer(outer, frame).height + frame.height,
        );
        assert_eq!(restored_outer, outer);
        // 边框读取失败（0）时原样回填；外框小于边框时不下溢，最低 1px。
        assert_eq!(inner_size_for_outer(outer, PhysicalSize::new(0, 0)), outer);
        assert_eq!(
            inner_size_for_outer(PhysicalSize::new(6, 4), PhysicalSize::new(14, 8)),
            PhysicalSize::new(1, 1)
        );
    }

    // ---- v17：version / monitor 兼容与按屏选择 ----

    #[test]
    fn old_json_without_version_and_monitor_deserializes_with_defaults() {
        // v16 及更早的落盘格式：无 version / monitor 字段。
        let json = r#"{"x":200,"y":150,"width":1016,"height":729,"maximized":false}"#;
        let geometry: SavedGeometry = serde_json::from_str(json).expect("旧格式必须能解析");
        assert_eq!(geometry.x, 200);
        assert_eq!(geometry.y, 150);
        assert_eq!(geometry.width, 1016);
        assert_eq!(geometry.height, 729);
        assert!(!geometry.maximized);
        assert_eq!(geometry.version, 0, "缺失 version 回落 0");
        assert!(geometry.monitor.is_none(), "缺失 monitor 回落 None");
    }

    #[test]
    fn json_with_monitor_and_version_round_trips() {
        let mut geometry = saved(200, 150, 1016, 729, false);
        geometry.version = CURRENT_GEOMETRY_VERSION;
        geometry.monitor = Some(saved_monitor(Some("\\\\.\\DISPLAY2"), 0, 0, 1080, 1872));
        let json = serde_json::to_string(&geometry).expect("序列化");
        let back: SavedGeometry = serde_json::from_str(&json).expect("回读");
        assert_eq!(back, geometry);
        let monitor = back.monitor.expect("monitor 应保留");
        assert_eq!(monitor.name.as_deref(), Some("\\\\.\\DISPLAY2"));
        assert_eq!((monitor.x, monitor.y, monitor.width, monitor.height), (0, 0, 1080, 1872));
    }

    #[test]
    fn unknown_future_version_is_accepted_without_panic() {
        // 更高版本（如 99）：不拒绝、不丢窗，serde 忽略未知字段。
        let json = r#"{"x":1,"y":2,"width":100,"height":200,"maximized":false,"version":99,"future_field":42}"#;
        let geometry: SavedGeometry = serde_json::from_str(json).expect("未知 version 也应解析");
        assert_eq!(geometry.version, 99);
        assert_eq!(geometry.width, 100);
    }

    #[test]
    fn corrupted_json_fails_to_parse_and_falls_back_to_first_launch() {
        assert!(serde_json::from_str::<SavedGeometry>("{not json").is_err());
        assert!(serde_json::from_str::<SavedGeometry>("").is_err());
        // 缺关键字段同样失败（read_saved 据此回退 None → 首次启动）。
        assert!(serde_json::from_str::<SavedGeometry>(r#"{"x":1}"#).is_err());
    }

    #[test]
    fn select_monitor_matches_by_name_even_when_work_area_differs() {
        let saved_mon = saved_monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080);
        let monitors = vec![
            monitor(Some("\\\\.\\DISPLAY2"), 0, 0, 1080, 1920, 1.0),
            monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 2560, 1440, 1.25),
        ];
        let selected = select_monitor_work_area(Some(&saved_mon), &monitors).expect("应按名称命中");
        assert_eq!(selected.name.as_deref(), Some("\\\\.\\DISPLAY1"));
        assert_eq!(selected.work.width, 2560, "名称命中后用当前工作区（分辨率已变）");
        assert_eq!(selected.scale, 1.25);
    }

    #[test]
    fn select_monitor_falls_back_to_overlap_when_name_changed() {
        // 保存时名为 DISPLAY1，当前改名 DISPLAY3，但工作区矩形仍重合（主屏更换 / 改名）。
        let saved_mon = saved_monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080);
        let monitors = vec![monitor(Some("\\\\.\\DISPLAY3"), 0, 0, 1920, 1080, 1.0)];
        let selected = select_monitor_work_area(Some(&saved_mon), &monitors).expect("重合度兜底");
        assert_eq!(selected.name.as_deref(), Some("\\\\.\\DISPLAY3"));
    }

    #[test]
    fn select_monitor_returns_none_when_saved_monitor_unplugged() {
        // 保存的副屏在负坐标 (-1860,0)，当前只剩主屏 (0,0)：无名称、无交集 → None。
        let saved_mon = saved_monitor(Some("\\\\.\\DISPLAY2"), -1860, 0, 1860, 1080);
        let monitors = vec![monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0)];
        assert!(select_monitor_work_area(Some(&saved_mon), &monitors).is_none());
    }

    #[test]
    fn select_monitor_handles_negative_coordinate_secondary() {
        let saved_mon = saved_monitor(Some("\\\\.\\DISPLAY2"), -1860, 0, 1860, 1080);
        let monitors = vec![
            monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0),
            monitor(Some("\\\\.\\DISPLAY2"), -1860, 0, 1860, 1080, 1.0),
        ];
        let selected = select_monitor_work_area(Some(&saved_mon), &monitors).expect("负坐标副屏命中");
        assert_eq!(selected.work.x, -1860);
        assert_eq!(selected.work.width, 1860);
    }

    #[test]
    fn select_monitor_none_for_old_record_without_monitor_field() {
        let monitors = vec![monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0)];
        // 旧 JSON 无 monitor 字段 → saved=None → 直接 None，由调用方回退当前 / 主屏。
        assert!(select_monitor_work_area(None, &monitors).is_none());
    }

    #[test]
    fn select_monitor_empty_list_returns_none() {
        let saved_mon = saved_monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080);
        assert!(select_monitor_work_area(Some(&saved_mon), &[]).is_none());
    }

    #[test]
    fn select_monitor_picks_largest_overlap_when_multiple_intersect() {
        // 保存矩形跨两块屏（例如窗口曾横跨）：选交集面积更大的那块。
        let saved_mon = saved_monitor(None, 900, 0, 1200, 1080);
        let monitors = vec![
            monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0), // 交集 1020*1080
            monitor(Some("\\\\.\\DISPLAY2"), 1920, 0, 1920, 1080, 1.0), // 交集 180*1080
        ];
        let selected = select_monitor_work_area(Some(&saved_mon), &monitors).expect("应选最大交集");
        assert_eq!(selected.name.as_deref(), Some("\\\\.\\DISPLAY1"));
    }

    #[test]
    fn fit_into_preserves_version_and_monitor() {
        let mut geometry = saved(-200, -40, 180, 30, true);
        geometry.version = CURRENT_GEOMETRY_VERSION;
        geometry.monitor = Some(saved_monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1032));
        let fitted = fit_into(geometry, WORK, MINIMUM, DEFAULT).expect("应夹紧");
        assert_eq!(fitted.version, CURRENT_GEOMETRY_VERSION);
        assert_eq!(
            fitted.monitor.as_ref().and_then(|m| m.name.as_deref()),
            Some("\\\\.\\DISPLAY1")
        );
    }

    #[test]
    fn dpi_change_recomputes_physical_bounds_at_restore() {
        // 100% 下保存的 720×520 物理窗口；运行期 / 换屏到 150% 后，MIN 物理边界变为
        // 1080×780，restore 时按新 scale 回收默认尺寸（纯逻辑，不依赖真实显示器）。
        let scale = 1.5;
        let minimum = to_physical(MIN_LOGICAL, scale);
        let default = to_physical(DEFAULT_LOGICAL, scale);
        assert_eq!(minimum, PhysicalSize::new(1080, 780));
        assert_eq!(default, PhysicalSize::new(1500, 1080));
        let work = WorkArea { x: 0, y: 0, width: 1920, height: 1032 };
        let fitted = fit_into(saved(100, 100, 720, 520, false), work, minimum, default)
            .expect("低于新 MIN 应被回收");
        assert_eq!(fitted.width, 1500);
        assert_eq!(fitted.height, 1032, "默认高度 1080 超过工作区 1032 → 收到工作区");
    }

    // ---- v17.2：跨 scale 主动 refit ----

    #[test]
    fn reclamp_cross_scale_1_to_1_25_keeps_inside_and_updates_scale() {
        // 100% 下窗口 1016×729 位于 (64,150)；拖到 125% 屏（物理工作区 2560×1440）。
        let current = saved(64, 150, 1016, 729, false);
        let target = monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 2560, 1440, 1.25);
        let fitted = reclamp_for_scale(current, 1.25, &target);
        assert_eq!(
            fitted.monitor.as_ref().unwrap().scale_factor,
            1.25,
            "保存的 scale 字段更新为新值"
        );
        assert_eq!(
            fitted.monitor.as_ref().unwrap().name.as_deref(),
            Some("\\\\.\\DISPLAY1")
        );
        assert!(fitted.x >= 0 && fitted.y >= 0);
        assert!(fitted.x + fitted.width as i32 <= 2560);
        assert!(fitted.y + fitted.height as i32 <= 1440);
        // 1016 宽 >= 1.25 下 MIN 物理 900、729 高 >= 650：尺寸保留。
        assert_eq!(fitted.width, 1016);
        assert_eq!(fitted.height, 729);
    }

    #[test]
    fn reclamp_small_to_large_scale_recovers_min_and_clamps_work() {
        // 旧 100% 物理尺寸 720×520 带到 150% 屏：低于新 MIN 物理 1080×780 → 回收默认，
        // 默认高度 1080 超工作区 1032 → 收到工作区。
        let current = saved(100, 100, 720, 520, false);
        let target = monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1032, 1.5);
        let fitted = reclamp_for_scale(current, 1.5, &target);
        assert_eq!(fitted.width, 1500);
        assert_eq!(fitted.height, 1032);
        assert!(fitted.x + fitted.width as i32 <= 1920);
        assert!(fitted.y + fitted.height as i32 <= 1032);
    }

    #[test]
    fn reclamp_large_to_small_scale_shrinks_to_work() {
        let current = saved(50, 50, 3000, 2000, false);
        let target = monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1032, 1.0);
        let fitted = reclamp_for_scale(current, 1.0, &target);
        assert_eq!(fitted.width, 1920);
        assert_eq!(fitted.height, 1032);
        assert_eq!(fitted.x, 0);
        assert_eq!(fitted.y, 0);
    }

    #[test]
    fn reclamp_refreshes_monitor_scale_even_when_geometry_unchanged() {
        // 尺寸已在新 scale 边界内、位置也在工作区内：几何不变，但 monitor.scale 仍刷新。
        let current = saved(100, 100, 1200, 900, false);
        let target = monitor(Some("\\\\.\\DISPLAY2"), 0, 0, 2560, 1440, 1.5);
        let fitted = reclamp_for_scale(current, 1.5, &target);
        assert_eq!(fitted.width, 1200);
        assert_eq!(fitted.height, 900);
        assert_eq!(fitted.monitor.as_ref().unwrap().scale_factor, 1.5);
        assert_eq!(
            fitted.monitor.as_ref().unwrap().name.as_deref(),
            Some("\\\\.\\DISPLAY2")
        );
    }

    #[test]
    fn reclamp_negative_position_clamped_on_cross_scale() {
        let current = saved(-1950, 200, 1000, 650, false);
        let target = monitor(Some("\\\\.\\DISPLAY2"), -1860, 0, 1860, 1080, 1.0);
        let fitted = reclamp_for_scale(current, 1.0, &target);
        assert_eq!(fitted.x, -1860);
        assert!(fitted.y >= 0 && fitted.y + fitted.height as i32 <= 1080);
    }

    // ---- v17.2：显示器热插拔轮询纯决策 ----

    #[test]
    fn monitor_signature_is_order_independent_and_detects_scale_change() {
        let a = vec![
            monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0),
            monitor(Some("\\\\.\\DISPLAY2"), 1920, 0, 1920, 1080, 1.0),
        ];
        let b = vec![
            monitor(Some("\\\\.\\DISPLAY2"), 1920, 0, 1920, 1080, 1.0),
            monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0),
        ];
        assert_eq!(monitor_signature(&a), monitor_signature(&b));
        let mut changed = a.clone();
        changed[0].scale = 1.25;
        assert_ne!(monitor_signature(&a), monitor_signature(&changed));
    }

    #[test]
    fn decide_hot_unplug_current_monitor_migrates_to_primary() {
        let prev = monitor_signature(&[
            monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0),
            monitor(Some("\\\\.\\DISPLAY2"), -1860, 0, 1860, 1080, 1.0),
        ]);
        let curr = vec![monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0)];
        let geo = saved(-1500, 200, 1000, 650, false);
        let action = decide_monitor_change(
            &prev,
            &curr,
            Some("\\\\.\\DISPLAY2"),
            &geo,
            true,
            Some("\\\\.\\DISPLAY1"),
        );
        assert_eq!(action, MonitorAction::Migrate { target: curr[0].clone() });
    }

    #[test]
    fn decide_hot_plug_added_monitor_in_bounds_returns_none() {
        let prev = monitor_signature(&[monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0)]);
        let curr = vec![
            monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0),
            monitor(Some("\\\\.\\DISPLAY2"), 1920, 0, 1920, 1080, 1.0),
        ];
        let geo = saved(100, 100, 1000, 650, false);
        let action = decide_monitor_change(
            &prev,
            &curr,
            Some("\\\\.\\DISPLAY1"),
            &geo,
            true,
            Some("\\\\.\\DISPLAY1"),
        );
        assert_eq!(action, MonitorAction::None);
    }

    #[test]
    fn decide_hot_plug_out_of_bounds_refits_current() {
        let prev = monitor_signature(&[monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0)]);
        let curr = vec![
            monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0),
            monitor(Some("\\\\.\\DISPLAY2"), 1920, 0, 1920, 1080, 1.0),
        ];
        // 窗口在 DISPLAY1 但右边界超出工作区（x=1500,w=1000 → 2500 > 1920）。
        let geo = saved(1500, 100, 1000, 650, false);
        let action = decide_monitor_change(
            &prev,
            &curr,
            Some("\\\\.\\DISPLAY1"),
            &geo,
            true,
            Some("\\\\.\\DISPLAY1"),
        );
        assert_eq!(action, MonitorAction::RefitCurrent);
    }

    #[test]
    fn decide_unchanged_signature_returns_none() {
        // 指纹无变化时决策内核一律 None（窗口被外部移到屏外由 watcher 的
        // window_off_all_monitors 兜底，不在本函数内处理）。
        let monitors = vec![monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0)];
        let prev = monitor_signature(&monitors);
        let geo = saved(-5000, -5000, 1000, 650, false);
        let action = decide_monitor_change(
            &prev,
            &monitors,
            Some("\\\\.\\DISPLAY1"),
            &geo,
            true,
            Some("\\\\.\\DISPLAY1"),
        );
        assert_eq!(action, MonitorAction::None);
    }

    #[test]
    fn decide_non_normal_state_returns_none() {
        // 隐藏 / 最小化 / 最大化 / 全屏态：即使当前屏消失也不主动迁移。
        let prev = monitor_signature(&[
            monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0),
            monitor(Some("\\\\.\\DISPLAY2"), -1860, 0, 1860, 1080, 1.0),
        ]);
        let curr = vec![monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0)];
        let geo = saved(-1500, 200, 1000, 650, false);
        let action = decide_monitor_change(
            &prev,
            &curr,
            Some("\\\\.\\DISPLAY2"),
            &geo,
            false,
            Some("\\\\.\\DISPLAY1"),
        );
        assert_eq!(action, MonitorAction::None);
    }

    #[test]
    fn decide_migrate_falls_back_to_nearest_without_primary() {
        let prev = monitor_signature(&[
            monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0),
            monitor(Some("\\\\.\\DISPLAY2"), 1920, 0, 1920, 1080, 1.0),
        ]);
        // 旧窗口中心 ~3500（在已拔的 DISPLAY2）；当前剩 DISPLAY1(0,0) 与 DISPLAY3(3840,0)。
        let curr = vec![
            monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0),
            monitor(Some("\\\\.\\DISPLAY3"), 3840, 0, 1920, 1080, 1.0),
        ];
        let geo = saved(3000, 200, 1000, 650, false);
        let action = decide_monitor_change(
            &prev,
            &curr,
            Some("\\\\.\\DISPLAY2"),
            &geo,
            true,
            None,
        );
        match action {
            MonitorAction::Migrate { target } => {
                assert_eq!(target.name.as_deref(), Some("\\\\.\\DISPLAY3"));
            }
            other => panic!("期望 Migrate，实际 {other:?}"),
        }
    }

    #[test]
    fn migrate_into_target_clamps_and_refreshes_monitor() {
        let old = saved(-1950, 200, 1000, 650, false);
        let target = monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1032, 1.0);
        let migrated = migrate_into_target(&old, &target);
        assert_eq!(migrated.x, 0);
        assert!(migrated.y >= 0 && migrated.y + migrated.height as i32 <= 1032);
        assert_eq!(
            migrated.monitor.as_ref().unwrap().name.as_deref(),
            Some("\\\\.\\DISPLAY1")
        );
        assert_eq!(migrated.version, CURRENT_GEOMETRY_VERSION);
    }

    #[test]
    fn window_off_all_monitors_detects_lost_window() {
        let monitors = vec![monitor(Some("\\\\.\\DISPLAY1"), 0, 0, 1920, 1080, 1.0)];
        let lost = saved(-6000, -6000, 1000, 650, false);
        assert!(window_off_all_monitors(&lost, &monitors));
        let inside = saved(100, 100, 1000, 650, false);
        assert!(!window_off_all_monitors(&inside, &monitors));
        // 贴边 / 部分相交不算丢失（1800..2000 与 0..1920 有正面积交集）。
        let edge = saved(1800, 100, 200, 650, false);
        assert!(!window_off_all_monitors(&edge, &monitors));
    }

    #[test]
    fn decide_empty_monitors_returns_none() {
        let geo = saved(100, 100, 1000, 650, false);
        let action = decide_monitor_change(
            &[],
            &[],
            Some("\\\\.\\DISPLAY1"),
            &geo,
            true,
            Some("\\\\.\\DISPLAY1"),
        );
        assert_eq!(action, MonitorAction::None);
    }
}
