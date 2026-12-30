//! 跨层自检汇总入口：把本模块各子模块的契约状态机跑一遍并汇总为 JSON。
//!
//! 供 MainAgent 包装为 Tauri command 与 server `/api` 路由；本模块不做真实托盘交互、
//! 不接真实 X11/Wayland 粘贴板，所有结论来自本机可执行的契约状态机与资源读数。

use serde_json::json;

use crate::modules::fusion_desktop_shell::brand_icons::{
    generate_icon_ico, generate_icon_png, icon_state_from_str, sha256_hex, ICO_SIZES,
};
use crate::modules::fusion_desktop_shell::clipboard_linux::{
    copy_with_linux_contract, plan_clipboard_fallback, MockClipboardBackend,
};
use crate::modules::fusion_desktop_shell::display_shell::{
    frame_fits_work_area, maximized_frame_for_work_area, DisplayCallbackRegistry, MonitorSnapshot,
    Rect,
};
use crate::modules::fusion_desktop_shell::hook_lifecycle::{
    ClosureUnhook, HookKind, HookLifecycleManager,
};
use crate::modules::fusion_desktop_shell::power_mode::{
    PowerMode, PowerModeController, PowerModeInput,
};

/// 本机回环 TCP 探活：绑定 `127.0.0.1:0` 并尝试连接，验证本机网络栈与网关端口
/// 探活通道可用。真实网关健康状态由装配层接入，这里只提供本机探针。
fn loopback_probe_healthy() -> bool {
    match std::net::TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => match listener.local_addr() {
            Ok(addr) => std::net::TcpStream::connect(addr).is_ok(),
            Err(_) => false,
        },
        Err(_) => false,
    }
}

/// 显示回调与工作区自检。
fn display_self_check(ticks: usize, failures: &mut Vec<String>) -> serde_json::Value {
    let mut registry = DisplayCallbackRegistry::new();
    let hwnd = "main-window";

    // 1. 重复注册幂等：100 次注册后槽位恒为 1。
    for _ in 0..100 {
        registry.register_window(hwnd);
    }
    let idempotent_slots = registry.active_callback_slots() == 1;
    if !idempotent_slots {
        failures.push(format!(
            "display: repeated registration grew slots to {}",
            registry.active_callback_slots()
        ));
    }

    // 2. 显示消息压测。
    let snapshot = MonitorSnapshot {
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
            bottom: 1040,
        },
    };
    registry.on_wm_displaychange(hwnd, snapshot.clone());
    let burst = registry.simulate_display_change_burst(ticks);

    // 3. 注销后迟到消息必须被忽略。
    registry.unregister_window(hwnd);
    let mut skipped = 0u64;
    for _ in 0..ticks {
        if !registry.on_wm_displaychange(hwnd, snapshot.clone()) {
            skipped += 1;
        }
    }
    if skipped != ticks as u64 {
        failures.push(format!(
            "display: stale messages skipped {skipped} != {ticks}"
        ));
    }

    json!({
        "idempotentSlots": idempotent_slots,
        "burst": burst,
        "lateMessagesSkipped": skipped,
    })
}

/// 任务栏四方位 + 副屏负坐标最大化不遮挡自检。
fn taskbar_self_check(failures: &mut Vec<String>) -> (bool, bool) {
    let monitor = Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    let cases = [
        // 任务栏底部
        Rect { left: 0, top: 0, right: 1920, bottom: 1040 },
        // 任务栏顶部
        Rect { left: 0, top: 40, right: 1920, bottom: 1080 },
        // 任务栏左侧
        Rect { left: 68, top: 0, right: 1920, bottom: 1080 },
        // 任务栏右侧
        Rect { left: 0, top: 0, right: 1860, bottom: 1080 },
    ];
    let mut all_ok = true;
    for work in cases {
        let frame = maximized_frame_for_work_area(monitor, work);
        if !frame_fits_work_area(&frame, work) {
            all_ok = false;
            failures.push(format!("taskbar: frame {:?} escapes work {:?}", frame, work));
        }
    }

    // 同一实例先底部、后顶部：实时工作区切换后 top 立刻变 40。
    let bottom = Rect { left: 0, top: 0, right: 1920, bottom: 1040 };
    let top = Rect { left: 0, top: 40, right: 1920, bottom: 1080 };
    let first = maximized_frame_for_work_area(monitor, bottom);
    let second = maximized_frame_for_work_area(monitor, top);
    let live_update = first.bottom == 1040 && second.top == 40;
    if !live_update {
        failures.push("taskbar: live work-area update did not refresh top".to_string());
    }

    // 副屏负坐标。
    let side_monitor = Rect {
        left: -1920,
        top: 0,
        right: 0,
        bottom: 1080,
    };
    let side_work = Rect {
        left: -1920,
        top: 0,
        right: -20,
        bottom: 1080,
    };
    let side_frame = maximized_frame_for_work_area(side_monitor, side_work);
    let side_ok = frame_fits_work_area(&side_frame, side_work);
    if !side_ok {
        failures.push("taskbar: negative-coordinate monitor frame escapes work area".to_string());
    }

    (all_ok && live_update, side_ok)
}

/// 电源模式 16 组合矩阵自检。
fn power_self_check(failures: &mut Vec<String>) -> bool {
    let mut ok = true;
    for on_ac in [false, true] {
        for saver in [false, true] {
            for fg in [false, true] {
                for minimized in [false, true] {
                    let mut ctl = PowerModeController::new();
                    let input = PowerModeInput {
                        on_ac_power: on_ac,
                        energy_saver_mode: saver,
                        window_foreground: fg,
                        window_visible: true,
                        window_minimized: minimized,
                    };
                    let action = ctl.transition(&input);
                    let expect_throttle = !on_ac && (!fg || minimized);
                    let expected_mode = if expect_throttle {
                        PowerMode::PowerThrottled
                    } else {
                        PowerMode::FullSpeed
                    };
                    if ctl.current_mode() != expected_mode {
                        ok = false;
                        failures.push(format!(
                            "power: input {:?} -> {:?}, expected {:?}",
                            input,
                            ctl.current_mode(),
                            expected_mode
                        ));
                    }
                    if action.child_priority_change.is_some() {
                        ok = false;
                        failures.push("power: child priority change leaked into action".to_string());
                    }
                }
            }
        }
    }
    ok
}

/// 钩子退出注销幂等自检。
fn hook_self_check(failures: &mut Vec<String>) -> bool {
    let calls = std::sync::Arc::new(std::sync::Mutex::<Vec<(u32, u64)>>::new(Vec::new()));
    let calls_clone = calls.clone();
    let executor = ClosureUnhook {
        f: move |hook_id: u32, token: u64| -> Result<(), String> {
            calls_clone.lock().unwrap().push((hook_id, token));
            Ok(())
        },
    };
    let mut manager = HookLifecycleManager::new(Box::new(executor));
    manager.register(1, HookKind::Cbt, 101, "main-thread".into(), None);
    manager.register(2, HookKind::KeyboardLowLevel, 102, "low-level".into(), None);

    let first = manager.shutdown_sequence();
    let second = manager.shutdown_sequence();
    let ok = first.call_count == 2 && second.already_completed && second.call_count == 2;
    if !ok {
        failures.push(format!(
            "hook: shutdown not idempotent (first={}, second={})",
            first.call_count, second.call_count
        ));
    }
    ok
}

/// 剪贴板 501 语义与三级回退自检。
fn clipboard_self_check(failures: &mut Vec<String>) -> bool {
    let mut ok = true;

    // 成功路径 200。
    let mut backend = MockClipboardBackend::new();
    let happy = copy_with_linux_contract(&mut backend, "audit text");
    if happy.status != 200 || !happy.verified {
        ok = false;
        failures.push("clipboard: happy path did not return 200".to_string());
    }

    // 回读不一致 501。
    let mut backend = MockClipboardBackend::new();
    backend.tamper_readback();
    let mismatch = copy_with_linux_contract(&mut backend, "audit text");
    if mismatch.status != 501 {
        ok = false;
        failures.push("clipboard: readback mismatch did not return 501".to_string());
    }

    // 三级回退计划顺序。
    let plan = plan_clipboard_fallback(501, true, true);
    let expected = vec!["clipboard_api", "system_command", "manual_copy_dialog"];
    if plan.steps != expected {
        ok = false;
        failures.push(format!("clipboard: fallback plan {:?} != {:?}", plan.steps, expected));
    }
    ok
}

/// 运行桌面壳自检汇总。
///
/// `simulate_ticks` 覆盖压测消息条数（默认 3000，钳制在 1..=10000）；返回 JSON 可直接
/// 序列化给 Tauri command 或 server `/api`。
pub fn run_desktop_shell_audit(simulate_ticks: Option<i64>) -> serde_json::Value {
    let ticks = simulate_ticks
        .map(|v| v.clamp(1, 10_000) as usize)
        .unwrap_or(3_000);

    let mut failures: Vec<String> = Vec::new();

    let display = display_self_check(ticks, &mut failures);
    let (taskbar_four, taskbar_side) = taskbar_self_check(&mut failures);
    let power_ok = power_self_check(&mut failures);
    let hook_ok = hook_self_check(&mut failures);
    let clipboard_ok = clipboard_self_check(&mut failures);
    let gateway_healthy = loopback_probe_healthy();

    let ok = failures.is_empty();

    json!({
        "ok": ok,
        "display": display,
        "taskbarFourEdgesOk": taskbar_four,
        "taskbarNegativeMonitorOk": taskbar_side,
        "powerMatrixOk": power_ok,
        "hookCleanupOk": hook_ok,
        "clipboard501FallbackOk": clipboard_ok,
        "gatewayHealthy": gateway_healthy,
        "failures": failures,
    })
}

/// 生成指定状态的多尺寸 PNG + ICO 预览报告（纯内存计算，不写盘）。
///
/// `state` 缺省为 `normal`；小尺寸（≤64）PNG 带 base64，ICO 报告含 `icoBase64` 预览。
pub fn generate_brand_icons_report(state: Option<String>) -> Result<serde_json::Value, String> {
    let state = state
        .and_then(|s| icon_state_from_str(&s))
        .unwrap_or(icon_state_from_str("normal").expect("normal state exists"));

    let pngs: Vec<serde_json::Value> = ICO_SIZES
        .iter()
        .chain([512u32, 1024u32].iter())
        .map(|&size| -> Result<serde_json::Value, String> {
            let bytes = generate_icon_png(size, state)?;
            let mut entry = json!({
                "size": size,
                "width": size,
                "height": size,
                "sha256": sha256_hex(&bytes),
                "byteLen": bytes.len(),
            });
            if size <= 64 {
                entry["pngBase64"] = serde_json::Value::String(base64_encode(&bytes));
            }
            Ok(entry)
        })
        .collect::<Result<Vec<_>, _>>()?;

    let ico = generate_icon_ico(&ICO_SIZES, state)?;
    let report = json!({
        "state": state.as_str(),
        "pngs": pngs,
        "icoSha256": sha256_hex(&ico),
        "icoByteLen": ico.len(),
        "icoSizes": ICO_SIZES,
        "icoBase64": base64_encode(&ico),
    });
    Ok(report)
}

fn base64_encode(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_reports_ok_with_empty_failures() {
        let report = run_desktop_shell_audit(Some(500));
        assert!(report["ok"].as_bool().unwrap());
        assert!(report["failures"].as_array().unwrap().is_empty());
        assert!(report["display"]["idempotentSlots"].as_bool().unwrap());
        assert!(report["taskbarFourEdgesOk"].as_bool().unwrap());
        assert!(report["powerMatrixOk"].as_bool().unwrap());
        assert!(report["hookCleanupOk"].as_bool().unwrap());
        assert!(report["clipboard501FallbackOk"].as_bool().unwrap());
        assert!(report["gatewayHealthy"].as_bool().unwrap());
    }

    #[test]
    fn audit_default_ticks_are_3000() {
        let report = run_desktop_shell_audit(None);
        assert_eq!(
            report["display"]["burst"]["messages"].as_u64().unwrap(),
            3_000
        );
    }

    #[test]
    fn icon_report_roundtrips_state_and_hashes() {
        let report = generate_brand_icons_report(Some("warning".to_string())).unwrap();
        assert_eq!(report["state"].as_str().unwrap(), "warning");
        let pngs = report["pngs"].as_array().unwrap();
        assert!(!pngs.is_empty());
        for entry in pngs {
            assert!(entry["sha256"].as_str().unwrap().len() == 64);
        }
        assert!(report["icoSha256"].as_str().unwrap().len() == 64);
        assert!(!report["icoBase64"].as_str().unwrap().is_empty());
    }

    #[test]
    fn icon_report_unknown_state_falls_back_to_normal() {
        let report = generate_brand_icons_report(Some("nope".to_string())).unwrap();
        assert_eq!(report["state"].as_str().unwrap(), "normal");
    }
}
