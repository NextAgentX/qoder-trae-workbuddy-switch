//! 电池 / 节能 Efficiency Mode（Power Throttling）契约状态机。
//!
//! 上游对照：Magpie `internal/proc/efficiency_windows.go`、`internal/proc/efficiency.go`
//! 在电池供电且无可见非最小化窗口处于前台时，对本进程（与运行时宿主）开启 Windows
//! Efficiency Mode：`SetProcessInformation(ProcessPowerThrottling,
//! PROCESS_POWER_THROTTLING_EXECUTION_SPEED)`；插 AC 或窗口回前台即解除，**保持进程
//! 优先级不变、子进程不被节流**（`TestEfficiencyActivePolicy`、
//! `TestSetEfficiencyModeMarksEcoQoSWithoutChangingPriority`、
//! `TestChildrenStartedInEfficiencyModeRunNormally`）。
//!
//! 本模块提供纯状态机 + 可注入执行器；真实 FFI 封装在 [`apply_power_throttling_to_process`]。
//! 所有输出动作恒为 [`PowerAction::child_priority_change`] = `None`，本状态机绝不生成
//! 子进程优先级调整指令。

use core::ffi::c_void;
use serde::{Deserialize, Serialize};

/// `ProcessPowerThrottling` 信息类（`PROCESS_INFORMATION_CLASS = 4`）。
pub const PROCESS_POWER_THROTTLING: u32 = 4;
/// `PROCESS_POWER_THROTTLING_CURRENT_VERSION = 1`。
pub const PROCESS_POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
/// `PROCESS_POWER_THROTTLING_EXECUTION_SPEED = 0x1`。
pub const PROCESS_POWER_THROTTLING_EXECUTION_SPEED: u32 = 1;

/// 进程电源模式。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PowerMode {
    /// 全速运行（未节流）。
    FullSpeed,
    /// 已被 Power Throttling / Efficiency Mode 降速。
    PowerThrottled,
}

/// 一次电源/窗口事件输入。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerModeInput {
    /// 是否插着 AC 电源。
    pub on_ac_power: bool,
    /// 系统节能模式是否开启。
    pub energy_saver_mode: bool,
    /// 主窗口是否在前台。
    pub window_foreground: bool,
    /// 主窗口是否可见。
    pub window_visible: bool,
    /// 主窗口是否最小化。
    pub window_minimized: bool,
}

impl PowerModeInput {
    /// 窗口是否处于后台：不在前台、不可见或被最小化。
    pub fn is_background(&self) -> bool {
        !self.window_foreground || self.window_minimized || !self.window_visible
    }
}

/// 一次状态迁移产出的动作。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerAction {
    /// 是否应开启节流（false 表示解除节流）。
    pub apply_throttling: bool,
    /// Win32 标志位：开启 = 1，关闭 = 0（`EXECUTION_SPEED`）。
    pub win32_flag: u32,
    pub previous_mode: PowerMode,
    pub current_mode: PowerMode,
    /// 本次事件是否引起了模式迁移。
    pub changed: bool,
    /// 恒为 `None`：本状态机不调整子进程优先级。
    pub child_priority_change: Option<String>,
    /// 由节流恢复全速是否为即时迁移（插 AC / 回前台立即解除）。
    pub immediate_restore: bool,
}

/// 节流判定纯函数：电池供电且处于后台时才节流。
///
/// 节能模式标志作为输入被记录，但核心规则对齐上游事故描述：
/// 「电池供电切后台后进程 Power Throttling 生效、插 AC 立即恢复」。
pub fn should_throttle(input: &PowerModeInput) -> bool {
    !input.on_ac_power && input.is_background()
}

/// Power Throttling 状态机。
#[derive(Clone, Debug)]
pub struct PowerModeController {
    current: PowerMode,
    last_action: Option<PowerAction>,
}

impl Default for PowerModeController {
    fn default() -> Self {
        Self {
            current: PowerMode::FullSpeed,
            last_action: None,
        }
    }
}

impl PowerModeController {
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前模式。
    pub fn current_mode(&self) -> PowerMode {
        self.current
    }

    /// 最近一次动作（无迁移时为 `None`）。
    pub fn last_action(&self) -> Option<PowerAction> {
        self.last_action.clone()
    }

    /// 输入一次电源/窗口事件，产出迁移动作。
    pub fn transition(&mut self, input: &PowerModeInput) -> PowerAction {
        let target = if should_throttle(input) {
            PowerMode::PowerThrottled
        } else {
            PowerMode::FullSpeed
        };
        let previous = self.current;
        let changed = target != previous;
        let immediate_restore = changed
            && previous == PowerMode::PowerThrottled
            && target == PowerMode::FullSpeed;
        let action = PowerAction {
            apply_throttling: target == PowerMode::PowerThrottled,
            win32_flag: if target == PowerMode::PowerThrottled {
                PROCESS_POWER_THROTTLING_EXECUTION_SPEED
            } else {
                0
            },
            previous_mode: previous,
            current_mode: target,
            changed,
            child_priority_change: None,
            immediate_restore,
        };
        if changed {
            self.current = target;
        }
        self.last_action = Some(action.clone());
        action
    }
}

/// `PROCESS_POWER_THROTTLING_STATE` 原生结构（`#[repr(C)]`，备查）。
#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ProcessPowerThrottlingState {
    pub version: u32,
    pub control_mask: u32,
    pub state_mask: u32,
}

#[cfg(windows)]
extern "system" {
    fn SetProcessInformation(
        hProcess: *mut c_void,
        processInformationClass: u32,
        processInformation: *mut c_void,
        processInformationSize: u32,
    ) -> i32;
}

/// 受控 FFI 封装：Windows 调用方借出有效进程句柄，本函数不接管句柄所有权。
///
/// - `enable = true`：`control_mask = state_mask = EXECUTION_SPEED`；
/// - `enable = false`：两个 mask 均为 0（解除节流）。
///
/// 不在单测里直接改测试进程自身的电源节流状态；生产装配层调用，平台不支持时返回
/// [`Err`]。绝不触碰子进程优先级。
pub fn apply_power_throttling_to_process(
    #[cfg(windows)] process_handle: std::os::windows::io::BorrowedHandle<'_>,
    #[cfg(not(windows))] process_handle: *mut c_void,
    enable: bool,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        let process_handle = process_handle.as_raw_handle();
        if process_handle.is_null() {
            return Err("process handle is null".to_string());
        }
        let mask = if enable {
            PROCESS_POWER_THROTTLING_EXECUTION_SPEED
        } else {
            0
        };
        let mut state = ProcessPowerThrottlingState {
            version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            control_mask: mask,
            state_mask: mask,
        };
        // SAFETY: 句柄的借用覆盖本次调用；state 是有效的 repr(C) 缓冲区，长度参数为 DWORD。
        let ok = unsafe {
            SetProcessInformation(
                process_handle,
                PROCESS_POWER_THROTTLING,
                (&mut state as *mut ProcessPowerThrottlingState).cast(),
                core::mem::size_of::<ProcessPowerThrottlingState>() as u32,
            )
        };
        if ok == 0 {
            return Err("SetProcessInformation failed".to_string());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (process_handle, enable);
        Err("power throttling FFI is only available on Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(on_ac: bool, saver: bool, foreground: bool, minimized: bool, visible: bool) -> PowerModeInput {
        PowerModeInput {
            on_ac_power: on_ac,
            energy_saver_mode: saver,
            window_foreground: foreground,
            window_visible: visible,
            window_minimized: minimized,
        }
    }

    #[test]
    fn battery_background_throttles_and_ac_restores_immediately() {
        let mut ctl = PowerModeController::new();
        let bg = input(false, false, false, false, true);
        let act = ctl.transition(&bg);
        assert_eq!(ctl.current_mode(), PowerMode::PowerThrottled);
        assert!(act.apply_throttling);
        assert_eq!(act.win32_flag, 1);
        assert!(act.changed);
        assert!(act.child_priority_change.is_none());

        let on_ac = input(true, false, false, false, true);
        let act = ctl.transition(&on_ac);
        assert_eq!(ctl.current_mode(), PowerMode::FullSpeed);
        assert!(!act.apply_throttling);
        assert_eq!(act.win32_flag, 0);
        assert!(act.immediate_restore);
        assert!(act.child_priority_change.is_none());
    }

    #[test]
    fn battery_foreground_restores_full_speed() {
        let mut ctl = PowerModeController::new();
        ctl.transition(&input(false, false, false, false, true));
        assert_eq!(ctl.current_mode(), PowerMode::PowerThrottled);
        let act = ctl.transition(&input(false, false, true, false, true));
        assert_eq!(ctl.current_mode(), PowerMode::FullSpeed);
        assert!(act.immediate_restore);
    }

    #[test]
    fn full_matrix_16_combinations() {
        // 16 种 (on_ac_power, energy_saver, foreground, minimized) 组合；
        // visible 恒为 true。
        let mut results = Vec::new();
        for on_ac in [false, true] {
            for saver in [false, true] {
                for fg in [false, true] {
                    for minimized in [false, true] {
                        let mut ctl = PowerModeController::new();
                        let act = ctl.transition(&input(on_ac, saver, fg, minimized, true));
                        results.push((on_ac, saver, fg, minimized, ctl.current_mode(), act.win32_flag));
                    }
                }
            }
        }
        assert_eq!(results.len(), 16);
        for (on_ac, _saver, fg, minimized, mode, flag) in &results {
            let expect_throttle = !*on_ac && (!*fg || *minimized);
            if expect_throttle {
                assert_eq!(mode, &PowerMode::PowerThrottled);
                assert_eq!(flag, &1);
            } else {
                assert_eq!(mode, &PowerMode::FullSpeed);
                assert_eq!(flag, &0);
            }
        }
    }

    #[test]
    fn never_adjusts_child_priority() {
        let mut ctl = PowerModeController::new();
        let combos = [
            input(false, false, false, false, true),
            input(true, false, false, false, true),
            input(false, true, true, false, true),
            input(false, false, true, true, true),
        ];
        for i in combos {
            let act = ctl.transition(&i);
            assert!(act.child_priority_change.is_none());
            let serialized = serde_json::to_string(&act).unwrap();
            assert!(!serialized.contains("SetPriorityClass"));
            assert!(!serialized.contains("childPriority"));
        }
    }

    #[test]
    fn repeated_same_state_does_not_change() {
        let mut ctl = PowerModeController::new();
        let bg = input(false, false, false, false, true);
        let first = ctl.transition(&bg);
        let second = ctl.transition(&bg);
        assert!(first.changed);
        assert!(!second.changed);
    }
}
