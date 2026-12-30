//! Windows 显示回调注册表、无边框最大化工作区契约与进程资源审计。
//!
//! 上游事故对照（Magpie `docs/subsystems/gui-shell.md`、`internal/gui/screens_windows.go`、
//! `internal/gui/mainframe_windows.go`）：
//!
//! 1. **回调叠罗汉泄漏**：Wails 每次 `WM_DISPLAYCHANGE` / `WM_SETTINGCHANGE` 都经
//!    `w32.GetAllScreens` 新建 Win32 回调，Go 运行时不释放，超过约 2000 个后抛
//!    "too many callback functions" 杀死应用与网关（Discord 1111_13879）。本注册表
//!    对每个窗口标识只保留**一个**槽位；重复注册幂等，槽位数不随消息累积。
//! 2. **迟到消息触碰已注销窗口**：窗口销毁后迟到的 Windows 消息不能再触发读屏回调或
//!    重新分配资源。本注册表对已注销窗口的消息直接忽略（返回 `false`，不分配资源）。
//! 3. **工作区过期遮任务栏**：无边框最大化必须用实时 `rcWork`（已排除任务栏）而非
//!    `rcMonitor`；任务栏移到顶部/左/右后，最大化矩形四边必须落在实时工作区内。

use serde::{Deserialize, Serialize};
use std::collections::btree_map::Entry;
use std::collections::BTreeMap;

use crate::modules::fusion_desktop_shell::native;

/// 屏幕/工作区矩形（像素坐标，可负，多显示器副屏在左侧时 left/top 为负）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    /// 矩形宽度（右 - 左）。
    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    /// 矩形高度（底 - 顶）。
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    /// 矩形是否为非退化矩形（宽高均严格大于 0）。
    pub fn is_valid(&self) -> bool {
        self.width() > 0 && self.height() > 0
    }

    /// `self` 是否完整包含 `other`。
    pub fn contains(&self, other: &Rect) -> bool {
        other.left >= self.left
            && other.top >= self.top
            && other.right <= self.right
            && other.bottom <= self.bottom
    }
}

/// 静态缓存的显示器/工作区快照：只在收到系统通知（`WM_DISPLAYCHANGE` /
/// `WM_SETTINGCHANGE`）时刷新，不在每次读屏回调里重复枚举显示器。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonitorSnapshot {
    pub monitor: Rect,
    pub work: Rect,
}

/// 单个窗口在注册表里的回调槽位。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallbackRegistration {
    /// 注册代次：重复注册时递增，用于让旧 token 失效，但不新增槽位。
    pub generation: u64,
    /// 收到的 `WM_DISPLAYCHANGE` 次数。
    pub display_change_count: u64,
    /// 收到的 `WM_SETTINGCHANGE`（工作区变化）次数。
    pub setting_change_count: u64,
    /// 静态缓存的显示器/工作区快照。
    pub static_monitor_snapshot: MonitorSnapshot,
}

/// 注册成功后返回的逻辑 token（按窗口标识 + 代次区分）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistrationToken {
    pub hwnd_id: String,
    pub generation: u64,
}

/// 显示回调注册表：每个窗口标识对应唯一槽位，重复注册幂等。
#[derive(Debug, Default)]
pub struct DisplayCallbackRegistry {
    slots: BTreeMap<String, CallbackRegistration>,
    generation_counter: u64,
}

/// 一组显示消息压测的报告。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BurstReport {
    /// 请求分发的消息条数。
    pub messages: usize,
    /// 真正落到已注册窗口上的回调次数。
    pub callbacks_processed: u64,
    /// 因窗口已注销而被跳过的迟到消息次数。
    pub stale_messages_skipped: u64,
    /// 期间累计的工作区/显示器快照刷新次数。
    pub refresh_count: u64,
}

impl DisplayCallbackRegistry {
    /// 新建空注册表。
    pub fn new() -> Self {
        Self::default()
    }

    /// 注册一个窗口；同一 `hwnd_id` 重复注册**幂等**：复用既有槽位，仅递增代次，
    /// 回调槽位数量绝不增加。
    pub fn register_window(&mut self, hwnd_id: &str) -> RegistrationToken {
        self.generation_counter += 1;
        match self.slots.entry(hwnd_id.to_string()) {
            Entry::Occupied(mut entry) => {
                entry.get_mut().generation = self.generation_counter;
            }
            Entry::Vacant(entry) => {
                entry.insert(CallbackRegistration {
                    generation: self.generation_counter,
                    ..CallbackRegistration::default()
                });
            }
        }
        RegistrationToken {
            hwnd_id: hwnd_id.to_string(),
            generation: self.generation_counter,
        }
    }

    /// 注销窗口槽位；重复注销幂等，无副作用。
    pub fn unregister_window(&mut self, hwnd_id: &str) {
        self.slots.remove(hwnd_id);
    }

    /// 当前活跃回调槽位数（注册表口径，等价于已注册窗口数）。
    pub fn active_callback_slots(&self) -> usize {
        self.slots.len()
    }

    /// 处理 `WM_DISPLAYCHANGE`：只有窗口仍处于注册态才处理并刷新静态快照；
    /// 已注销窗口的迟到消息返回 `false`，不触发读屏、不分配资源。
    pub fn on_wm_displaychange(&mut self, hwnd_id: &str, snapshot: MonitorSnapshot) -> bool {
        let entry = match self.slots.get_mut(hwnd_id) {
            Some(entry) => entry,
            None => return false,
        };
        entry.display_change_count += 1;
        entry.static_monitor_snapshot = snapshot;
        true
    }

    /// 处理 `WM_SETTINGCHANGE`（工作区变化）：语义同 [`Self::on_wm_displaychange`]。
    pub fn on_wm_settingchange(&mut self, hwnd_id: &str, snapshot: MonitorSnapshot) -> bool {
        let entry = match self.slots.get_mut(hwnd_id) {
            Some(entry) => entry,
            None => return false,
        };
        entry.setting_change_count += 1;
        entry.static_monitor_snapshot = snapshot;
        true
    }

    /// 读取窗口当前静态快照；未注册返回 [`None`]。
    pub fn snapshot(&self, hwnd_id: &str) -> Option<&MonitorSnapshot> {
        self.slots.get(hwnd_id).map(|e| &e.static_monitor_snapshot)
    }

    /// 累计刷新次数（display + setting 变化之和）。
    pub fn refresh_count(&self) -> u64 {
        self.slots
            .values()
            .map(|e| e.display_change_count + e.setting_change_count)
            .sum()
    }

    /// 模拟一组 `WM_DISPLAYCHANGE` 压测消息：逐条分发到当前注册窗口，统计
    /// 已处理与被跳过的迟到消息。
    pub fn simulate_display_change_burst(&mut self, count: usize) -> BurstReport {
        let mut processed = 0u64;
        let mut skipped = 0u64;
        for _ in 0..count {
            let ids: Vec<String> = self.slots.keys().cloned().collect();
            for id in ids {
                let snapshot = match self.slots.get(&id) {
                    Some(entry) => entry.static_monitor_snapshot.clone(),
                    None => {
                        skipped += 1;
                        continue;
                    }
                };
                if self.on_wm_displaychange(&id, snapshot) {
                    processed += 1;
                } else {
                    skipped += 1;
                }
            }
        }
        BurstReport {
            messages: count,
            callbacks_processed: processed,
            stale_messages_skipped: skipped,
            refresh_count: self.refresh_count(),
        }
    }
}

/// 无边框最大化后的帧矩形与客户区描述。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaximizeFrame {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
    pub width: i32,
    pub height: i32,
    /// 客户区相对帧矩形的左上角偏移（无边框客户区即整帧，恒为 0）。
    pub client_left: i32,
    pub client_top: i32,
}

/// `WM_NCCALCSIZE` 最大化矩形计算：使用实时工作区 `work`（已排除任务栏），
/// 而非整屏 `monitor`。
///
/// 规则：
/// - `work` 为有效非退化矩形且完整落在 `monitor` 内时，最大化帧取 `work`；
/// - `work` 为零矩形/退化矩形或越界（上游 shell 异常）时回退 `monitor`，
///   绝不返回负宽高矩形。
pub fn maximized_frame_for_work_area(monitor: Rect, work: Rect) -> MaximizeFrame {
    let effective = if work.is_valid() && monitor.contains(&work) {
        work
    } else {
        monitor
    };
    MaximizeFrame {
        left: effective.left,
        top: effective.top,
        right: effective.right,
        bottom: effective.bottom,
        width: effective.width(),
        height: effective.height(),
        client_left: 0,
        client_top: 0,
    }
}

/// 最大化帧是否四边都落在给定工作区内（即不遮挡任务栏）。
pub fn frame_fits_work_area(frame: &MaximizeFrame, work: Rect) -> bool {
    frame.left >= work.left
        && frame.top >= work.top
        && frame.right <= work.right
        && frame.bottom <= work.bottom
}

/// 进程资源审计读数（句柄 / GDI / User 对象前后对比）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellResourceAudit {
    pub before_handles: Option<u32>,
    pub after_handles: Option<u32>,
    pub before_gdi: Option<u32>,
    pub after_gdi: Option<u32>,
    pub before_user: Option<u32>,
    pub after_user: Option<u32>,
    /// 审计时注册的回调槽位数。
    pub callbacks_registered: usize,
    /// 期间累计的快照刷新次数。
    pub refresh_count: u64,
    /// 压测期间网关探活是否健康（由装配层注入探针结果）。
    pub gateway_healthy: bool,
}

/// GDI/句柄泄漏基线监视器。
///
/// 在一组配对的分配/释放周期之前记录基线，周期结束后核对增量；允许 GDI 对象
/// 存在 Windows 懒缓存容差（默认 ±2），句柄容差由调用方给定（并发测试线程可能
/// 短暂持有 transient 句柄，故句柄也允许一个小正向容差；真实泄漏对照用 0）。
#[derive(Clone, Debug)]
pub struct GdiLeakMonitor {
    baseline_handles: Option<u32>,
    baseline_gdi: Option<u32>,
    baseline_user: Option<u32>,
    gdi_tolerance: i64,
    handle_tolerance: i64,
}

/// 泄漏核对结论。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeakDecision {
    pub handles_delta: Option<i64>,
    pub gdi_delta: Option<i64>,
    pub user_delta: Option<i64>,
    pub within_baseline: bool,
    pub reasons: Vec<String>,
}

impl GdiLeakMonitor {
    /// 读取当前进程资源作为基线；`gdi_tolerance` 为 GDI 对象正向增量容差，
    /// `handle_tolerance` 为内核句柄正向增量容差。
    pub fn capture_baseline(gdi_tolerance: i64, handle_tolerance: i64) -> Self {
        Self {
            baseline_handles: native::process_handle_count(),
            baseline_gdi: native::gdi_objects(),
            baseline_user: native::user_objects(),
            gdi_tolerance,
            handle_tolerance,
        }
    }

    /// 周期结束后核对当前读数是否回落基线以内。
    pub fn assert_within_baseline(&self) -> LeakDecision {
        let current_handles = native::process_handle_count();
        let current_gdi = native::gdi_objects();
        let current_user = native::user_objects();

        let handles_delta = match (self.baseline_handles, current_handles) {
            (Some(b), Some(c)) => Some(i64::from(c) - i64::from(b)),
            _ => None,
        };
        let gdi_delta = match (self.baseline_gdi, current_gdi) {
            (Some(b), Some(c)) => Some(i64::from(c) - i64::from(b)),
            _ => None,
        };
        let user_delta = match (self.baseline_user, current_user) {
            (Some(b), Some(c)) => Some(i64::from(c) - i64::from(b)),
            _ => None,
        };

        let mut reasons = Vec::new();
        let mut within = true;

        match handles_delta {
            Some(d) => {
                if d > self.handle_tolerance {
                    within = false;
                    reasons.push(format!(
                        "handle count grew by {d} (> tolerance {})",
                        self.handle_tolerance
                    ));
                }
            }
            None => reasons.push("handle count not measurable on this platform".to_string()),
        }
        match gdi_delta {
            Some(d) => {
                if d > self.gdi_tolerance {
                    within = false;
                    reasons.push(format!("GDI objects grew by {d} (> tolerance {})", self.gdi_tolerance));
                }
            }
            None => reasons.push("GDI count not measurable on this platform".to_string()),
        }
        if user_delta.is_none() {
            reasons.push("User count not measurable on this platform".to_string());
        }

        LeakDecision {
            handles_delta,
            gdi_delta,
            user_delta,
            within_baseline: within,
            reasons,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fusion_desktop_shell::native;

    fn sample_snapshot(bottom: i32) -> MonitorSnapshot {
        MonitorSnapshot {
            monitor: Rect {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            },
            work: Rect {
                left: 0,
                top: 0,
                right: 1920,
                bottom,
            },
        }
    }

    #[test]
    fn repeated_registration_is_idempotent_single_slot() {
        let mut registry = DisplayCallbackRegistry::new();
        for _ in 0..100 {
            registry.register_window("main");
        }
        assert_eq!(registry.active_callback_slots(), 1);
    }

    #[test]
    fn burst_then_stale_messages_are_skipped() {
        let mut registry = DisplayCallbackRegistry::new();
        registry.register_window("main");
        let burst = registry.simulate_display_change_burst(3_000);
        assert_eq!(burst.messages, 3_000);
        assert!(burst.callbacks_processed > 0);

        registry.unregister_window("main");
        let mut skipped = 0u64;
        for _ in 0..3_000 {
            if !registry.on_wm_displaychange("main", sample_snapshot(1040)) {
                skipped += 1;
            }
        }
        assert_eq!(skipped, 3_000);
        assert_eq!(registry.active_callback_slots(), 0);
    }

    #[test]
    fn taskbar_four_edges_frame_fits_work_area() {
        let monitor = Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let cases = [
            (Rect { left: 0, top: 0, right: 1920, bottom: 1040 }, 1040, 0),
            (Rect { left: 0, top: 40, right: 1920, bottom: 1080 }, 1080, 40),
            (Rect { left: 68, top: 0, right: 1920, bottom: 1080 }, 1080, 0),
            (Rect { left: 0, top: 0, right: 1860, bottom: 1080 }, 1080, 0),
        ];
        for (work, expect_bottom, expect_top) in cases {
            let frame = maximized_frame_for_work_area(monitor, work);
            assert!(frame_fits_work_area(&frame, work));
            assert_eq!(frame.bottom, expect_bottom);
            assert_eq!(frame.top, expect_top);
        }
    }

    #[test]
    fn live_work_area_switch_refreshes_top_immediately() {
        let monitor = Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let bottom = Rect { left: 0, top: 0, right: 1920, bottom: 1040 };
        let top = Rect { left: 0, top: 40, right: 1920, bottom: 1080 };
        let first = maximized_frame_for_work_area(monitor, bottom);
        assert_eq!(first.bottom, 1040);
        let second = maximized_frame_for_work_area(monitor, top);
        assert_eq!(second.top, 40);
    }

    #[test]
    fn negative_coordinate_side_monitor_frame_fits() {
        let monitor = Rect {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        let work = Rect {
            left: -1920,
            top: 0,
            right: -20,
            bottom: 1080,
        };
        let frame = maximized_frame_for_work_area(monitor, work);
        assert!(frame_fits_work_area(&frame, work));
        assert_eq!(frame.width, 1900);
    }

    #[test]
    fn degenerate_work_area_falls_back_to_monitor() {
        let monitor = Rect {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let zero = Rect { left: 0, top: 0, right: 0, bottom: 0 };
        let frame = maximized_frame_for_work_area(monitor, zero);
        assert_eq!(frame.left, 0);
        assert_eq!(frame.right, 1920);
        assert_eq!(frame.height, 1080);
    }

    #[test]
    fn audit_struct_serializes() {
        let audit = ShellResourceAudit {
            before_handles: Some(120),
            after_handles: Some(120),
            before_gdi: Some(40),
            after_gdi: Some(41),
            before_user: Some(18),
            after_user: Some(18),
            callbacks_registered: 1,
            refresh_count: 3_000,
            gateway_healthy: true,
        };
        let value = serde_json::to_value(&audit).unwrap();
        assert_eq!(value["gateway_healthy"], serde_json::json!(true));
        assert_eq!(value["refresh_count"], serde_json::json!(3_000));
    }

    #[cfg(windows)]
    #[test]
    fn paired_gdi_brush_cycle_stays_within_baseline() {
        let monitor = GdiLeakMonitor::capture_baseline(2, 2);
        let mut failures = 0u32;
        for _ in 0..3_000 {
            let handle = native::brush_create(0x0010_B981);
            if handle == 0 {
                failures += 1;
                continue;
            }
            if !native::brush_delete(handle) {
                failures += 1;
            }
        }
        // 非交互桌面可能创建画刷失败；失败次数为 0 时才做真实资源核对。
        if failures == 0 {
            let decision = monitor.assert_within_baseline();
            if decision.gdi_delta.is_some() {
                assert!(decision.within_baseline, "{:?}", decision);
            }
            if let Some(d) = decision.handles_delta {
                assert!(d <= 2, "handles grew: {:?}", decision);
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn leaked_brushes_are_detected_by_monitor() {
        let monitor = GdiLeakMonitor::capture_baseline(2, 0);
        let leaked: Vec<isize> = (0..10)
            .map(|_| native::brush_create(0x00F5_9E0B))
            .filter(|&h| h != 0)
            .collect();
        if leaked.is_empty() {
            return; // 非交互桌面无法创建 GDI 画刷，跳过对照组
        }
        let decision = monitor.assert_within_baseline();
        assert!(!decision.within_baseline, "leak must be flagged: {:?}", decision);
        assert!(decision
            .reasons
            .iter()
            .any(|r| r.contains("GDI")));
        // 清理对照组画刷，恢复环境。
        for handle in leaked {
            native::brush_delete(handle);
        }
    }
}
