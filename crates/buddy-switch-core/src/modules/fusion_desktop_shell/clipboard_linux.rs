//! Linux 剪贴板 `PRIMARY` → `CLIPBOARD` 顺序、回读校验 501 契约与三级复制回退链。
//!
//! 上游对照：Magpie `internal/gui/clipboard_gtk3.go` / `clipboard_gtk3.h`、
//! `docs/subsystems/gui-shell.md`。Linux 复制必须先写 `PRIMARY` 再写 `CLIPBOARD`
//! （GTK 3 在无 primary selection 的合成器上先写 CLIPBOARD 会被 PRIMARY 顶空，
//! KDE Plasma 中键粘贴关闭，issue #1881）；Wayland 下经合成器回读，回读不完整时
//! `/api/copy` 诚实返回 **501**，前端再走三级回退：浏览器剪贴板 API → 系统复制命令
//! → 手动复制框（`copy-fallback.test.cjs`）。
//!
//! 本模块不依赖真实 X11/Wayland 会话：后端由 [`ClipboardBackend`] 抽象注入，
//! 真机粘贴板行为需在 Linux 桌面环境另行验证。

use serde::{Deserialize, Serialize};

/// 回读校验失败时的 HTTP 状态码（必须精确为 501，对齐卡片验收与上游）。
pub const HTTP_STATUS_CLIPBOARD_UNVERIFIED: u16 = 501;
/// 复制成功时的 HTTP 状态码。
pub const HTTP_STATUS_OK: u16 = 200;

/// 剪贴板目标。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClipboardTarget {
    Primary,
    Clipboard,
}

/// 可注入剪贴板后端：测试用内存 mock，生产装配层接 GTK/X11/Wayland 实现。
pub trait ClipboardBackend {
    /// 写入 `PRIMARY` 选择。
    fn write_primary(&mut self, text: &str) -> Result<(), String>;
    /// 写入 `CLIPBOARD` 选择。
    fn write_clipboard(&mut self, text: &str) -> Result<(), String>;
    /// 回读 `CLIPBOARD` 校验。
    fn read_clipboard(&mut self) -> Result<String, String>;
}

/// 复制结果。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardOutcome {
    /// HTTP 状态码：成功 200，校验失败 501。
    pub status: u16,
    /// 回读是否逐字节一致并通过校验。
    pub verified: bool,
    /// 失败错误码（成功时为 `None`）。
    pub error_code: Option<String>,
    /// 按实际执行顺序记录的事件轨迹。
    pub order_trace: Vec<String>,
}

const STAGE_WRITE_PRIMARY: &str = "write_primary";
const STAGE_WRITE_CLIPBOARD: &str = "write_clipboard";
const STAGE_READBACK: &str = "read_clipboard";

/// 按 Linux 契约复制：`PRIMARY` → `CLIPBOARD` → 回读校验。
///
/// 任一步失败或回读内容与原文不一致，都诚实返回 501 与明确错误码，绝不用 200
/// 假装成功。
pub fn copy_with_linux_contract<B: ClipboardBackend>(
    backend: &mut B,
    text: &str,
) -> ClipboardOutcome {
    let mut trace = Vec::new();

    trace.push(STAGE_WRITE_PRIMARY.to_string());
    if backend.write_primary(text).is_err() {
        return ClipboardOutcome {
            status: HTTP_STATUS_CLIPBOARD_UNVERIFIED,
            verified: false,
            error_code: Some("clipboard_primary_write_failed".to_string()),
            order_trace: trace,
        };
    }

    trace.push(STAGE_WRITE_CLIPBOARD.to_string());
    if backend.write_clipboard(text).is_err() {
        return ClipboardOutcome {
            status: HTTP_STATUS_CLIPBOARD_UNVERIFIED,
            verified: false,
            error_code: Some("clipboard_clipboard_write_failed".to_string()),
            order_trace: trace,
        };
    }

    trace.push(STAGE_READBACK.to_string());
    match backend.read_clipboard() {
        Err(_) => ClipboardOutcome {
            status: HTTP_STATUS_CLIPBOARD_UNVERIFIED,
            verified: false,
            error_code: Some("clipboard_readback_failed".to_string()),
            order_trace: trace,
        },
        Ok(actual) if actual != text => ClipboardOutcome {
            status: HTTP_STATUS_CLIPBOARD_UNVERIFIED,
            verified: false,
            error_code: Some("clipboard_readback_mismatch".to_string()),
            order_trace: trace,
        },
        Ok(_) => ClipboardOutcome {
            status: HTTP_STATUS_OK,
            verified: true,
            error_code: None,
            order_trace: trace,
        },
    }
}

// ---------------------------------------------------------------------------
// 三级复制回退链契约
// ---------------------------------------------------------------------------

/// 第 1 级：浏览器 `navigator.clipboard.writeText`。
pub const FALLBACK_CLIPBOARD_API: &str = "clipboard_api";
/// 第 2 级：系统剪贴板命令（`xclip` / `wl-copy` 等）。
pub const FALLBACK_SYSTEM_COMMAND: &str = "system_command";
/// 第 3 级：手动复制对话框（始终保留在计划末尾，不可被裁掉）。
pub const FALLBACK_MANUAL_COPY_DIALOG: &str = "manual_copy_dialog";

/// 前端回退计划。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardFallbackPlan {
    /// 是否需要回退。
    pub needed: bool,
    /// 按上游固定优先级排列的回退步骤标识。
    pub steps: Vec<String>,
}

/// 依据回读状态与可用能力生成前端回退计划。
///
/// - `readback_status == 200` 且已验证 → 不需要回退，`steps` 为空；
/// - 501（或其它非成功状态）→ 需要回退：第 1 级剪贴板 API（可用时）、
///   第 2 级系统命令（可用时）、第 3 级手动复制框（无条件保留在末尾）。
pub fn plan_clipboard_fallback(
    readback_status: u16,
    has_clipboard_api: bool,
    has_system_clipboard_cmd: bool,
) -> ClipboardFallbackPlan {
    if readback_status == HTTP_STATUS_OK {
        return ClipboardFallbackPlan {
            needed: false,
            steps: Vec::new(),
        };
    }
    let mut steps = Vec::new();
    if has_clipboard_api {
        steps.push(FALLBACK_CLIPBOARD_API.to_string());
    }
    if has_system_clipboard_cmd {
        steps.push(FALLBACK_SYSTEM_COMMAND.to_string());
    }
    steps.push(FALLBACK_MANUAL_COPY_DIALOG.to_string());
    ClipboardFallbackPlan { needed: true, steps }
}

/// 推进结论。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FallbackAdvance {
    /// 当前级成功，回退在此步骤停止。
    SucceededAt { step: String },
    /// 当前级失败，前进到下一级（索引）。
    Next { next_index: usize },
    /// 全部自动级别失败，落在手动复制框。
    ManualFallback { step: String },
}

/// 按当前级成败推进回退计划；不修改计划本身。
pub fn advance_clipboard_fallback(
    plan: &ClipboardFallbackPlan,
    current_index: usize,
    step_succeeded: bool,
) -> FallbackAdvance {
    if !plan.needed {
        return FallbackAdvance::SucceededAt {
            step: "none".to_string(),
        };
    }
    let Some(step) = plan.steps.get(current_index).cloned() else {
        return FallbackAdvance::ManualFallback {
            step: FALLBACK_MANUAL_COPY_DIALOG.to_string(),
        };
    };
    if step_succeeded {
        return FallbackAdvance::SucceededAt { step };
    }
    if current_index + 1 < plan.steps.len() {
        FallbackAdvance::Next {
            next_index: current_index + 1,
        }
    } else {
        FallbackAdvance::ManualFallback {
            step: FALLBACK_MANUAL_COPY_DIALOG.to_string(),
        }
    }
}

// ---------------------------------------------------------------------------
// 测试用内存 mock 后端
// ---------------------------------------------------------------------------

/// 内存 mock 剪贴板后端：记录写入顺序，可注入回读失败 / 回读篡改。
#[derive(Clone, Debug, Default)]
pub struct MockClipboardBackend {
    primary: String,
    clipboard: String,
    write_order: Vec<String>,
    readback_override: Option<Result<String, String>>,
    fail_stage: Option<String>,
    readback_tamper: bool,
}

impl MockClipboardBackend {
    /// 新建空 mock。
    pub fn new() -> Self {
        Self::default()
    }

    /// 指定在某个阶段失败（`write_primary` / `write_clipboard` / `read_clipboard`）。
    pub fn fail_at(&mut self, stage: &str) {
        self.fail_stage = Some(stage.to_string());
    }

    /// 注入回读结果（覆盖默认回读）。
    pub fn set_readback(&mut self, value: Result<String, String>) {
        self.readback_override = Some(value);
    }

    /// 回读时篡改一个字节（用于回读不一致场景）。
    pub fn tamper_readback(&mut self) {
        self.readback_tamper = true;
    }

    /// 已记录的写入顺序。
    pub fn write_order(&self) -> &[String] {
        &self.write_order
    }
}

impl ClipboardBackend for MockClipboardBackend {
    fn write_primary(&mut self, text: &str) -> Result<(), String> {
        self.write_order.push(STAGE_WRITE_PRIMARY.to_string());
        if self.fail_stage.as_deref() == Some(STAGE_WRITE_PRIMARY) {
            return Err("mock: primary write failed".to_string());
        }
        self.primary = text.to_string();
        Ok(())
    }

    fn write_clipboard(&mut self, text: &str) -> Result<(), String> {
        self.write_order.push(STAGE_WRITE_CLIPBOARD.to_string());
        if self.fail_stage.as_deref() == Some(STAGE_WRITE_CLIPBOARD) {
            return Err("mock: clipboard write failed".to_string());
        }
        self.clipboard = text.to_string();
        Ok(())
    }

    fn read_clipboard(&mut self) -> Result<String, String> {
        if let Some(override_) = &self.readback_override {
            return override_.clone();
        }
        if self.fail_stage.as_deref() == Some(STAGE_READBACK) {
            return Err("mock: readback failed".to_string());
        }
        if self.readback_tamper {
            return Ok(format!("{}!", self.clipboard));
        }
        Ok(self.clipboard.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn happy_path_writes_primary_then_clipboard_and_reads_back() {
        let mut backend = MockClipboardBackend::new();
        let outcome = copy_with_linux_contract(&mut backend, "hello world");
        assert_eq!(outcome.status, HTTP_STATUS_OK);
        assert!(outcome.verified);
        assert_eq!(
            outcome.order_trace,
            vec!["write_primary", "write_clipboard", "read_clipboard"]
        );
        assert_eq!(
            backend.write_order(),
            vec!["write_primary", "write_clipboard"]
        );
    }

    #[test]
    fn primary_failure_returns_501() {
        let mut backend = MockClipboardBackend::new();
        backend.fail_at(STAGE_WRITE_PRIMARY);
        let outcome = copy_with_linux_contract(&mut backend, "x");
        assert_eq!(outcome.status, HTTP_STATUS_CLIPBOARD_UNVERIFIED);
        assert!(!outcome.verified);
        assert_eq!(outcome.error_code.as_deref(), Some("clipboard_primary_write_failed"));
        assert_eq!(outcome.order_trace, vec!["write_primary"]);
    }

    #[test]
    fn clipboard_failure_returns_501() {
        let mut backend = MockClipboardBackend::new();
        backend.fail_at(STAGE_WRITE_CLIPBOARD);
        let outcome = copy_with_linux_contract(&mut backend, "x");
        assert_eq!(outcome.status, HTTP_STATUS_CLIPBOARD_UNVERIFIED);
        assert_eq!(outcome.error_code.as_deref(), Some("clipboard_clipboard_write_failed"));
        assert_eq!(
            outcome.order_trace,
            vec!["write_primary", "write_clipboard"]
        );
    }

    #[test]
    fn readback_err_returns_501() {
        let mut backend = MockClipboardBackend::new();
        backend.fail_at(STAGE_READBACK);
        let outcome = copy_with_linux_contract(&mut backend, "x");
        assert_eq!(outcome.status, HTTP_STATUS_CLIPBOARD_UNVERIFIED);
        assert_eq!(outcome.error_code.as_deref(), Some("clipboard_readback_failed"));
    }

    #[test]
    fn readback_mismatch_returns_501() {
        let mut backend = MockClipboardBackend::new();
        backend.tamper_readback();
        let outcome = copy_with_linux_contract(&mut backend, "exact text");
        assert_eq!(outcome.status, HTTP_STATUS_CLIPBOARD_UNVERIFIED);
        assert!(!outcome.verified);
        assert_eq!(outcome.error_code.as_deref(), Some("clipboard_readback_mismatch"));
    }

    #[test]
    fn readback_override_err_is_honest_501() {
        let mut backend = MockClipboardBackend::new();
        backend.set_readback(Err("no compositor".to_string()));
        let outcome = copy_with_linux_contract(&mut backend, "x");
        assert_eq!(outcome.status, HTTP_STATUS_CLIPBOARD_UNVERIFIED);
        assert_eq!(outcome.error_code.as_deref(), Some("clipboard_readback_failed"));
    }

    #[test]
    fn fallback_plan_orders_three_levels_and_keeps_manual_last() {
        let plan = plan_clipboard_fallback(501, true, true);
        assert!(plan.needed);
        assert_eq!(
            plan.steps,
            vec![
                FALLBACK_CLIPBOARD_API,
                FALLBACK_SYSTEM_COMMAND,
                FALLBACK_MANUAL_COPY_DIALOG
            ]
        );
    }

    #[test]
    fn fallback_plan_drops_unavailable_auto_levels_but_keeps_manual() {
        let plan = plan_clipboard_fallback(501, false, false);
        assert!(plan.needed);
        assert_eq!(plan.steps, vec![FALLBACK_MANUAL_COPY_DIALOG]);

        let plan = plan_clipboard_fallback(501, true, false);
        assert_eq!(
            plan.steps,
            vec![FALLBACK_CLIPBOARD_API, FALLBACK_MANUAL_COPY_DIALOG]
        );
    }

    #[test]
    fn successful_readback_needs_no_fallback() {
        let plan = plan_clipboard_fallback(200, true, true);
        assert!(!plan.needed);
        assert!(plan.steps.is_empty());
    }

    #[test]
    fn advance_stops_on_success_and_moves_on_failure() {
        let plan = plan_clipboard_fallback(501, true, true);
        match advance_clipboard_fallback(&plan, 0, true) {
            FallbackAdvance::SucceededAt { step } => assert_eq!(step, FALLBACK_CLIPBOARD_API),
            other => panic!("unexpected {:?}", other),
        }
        match advance_clipboard_fallback(&plan, 0, false) {
            FallbackAdvance::Next { next_index } => assert_eq!(next_index, 1),
            other => panic!("unexpected {:?}", other),
        }
        match advance_clipboard_fallback(&plan, 1, false) {
            FallbackAdvance::Next { next_index } => assert_eq!(next_index, 2),
            other => panic!("unexpected {:?}", other),
        }
        match advance_clipboard_fallback(&plan, 2, false) {
            FallbackAdvance::ManualFallback { step } => assert_eq!(step, FALLBACK_MANUAL_COPY_DIALOG),
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn advance_after_last_level_falls_back_to_manual_dialog() {
        let plan = plan_clipboard_fallback(501, false, false);
        match advance_clipboard_fallback(&plan, 0, false) {
            FallbackAdvance::ManualFallback { step } => assert_eq!(step, FALLBACK_MANUAL_COPY_DIALOG),
            other => panic!("unexpected {:?}", other),
        }
    }

    #[test]
    fn advance_on_non_needed_plan_is_noop_success() {
        let plan = plan_clipboard_fallback(200, true, true);
        match advance_clipboard_fallback(&plan, 0, false) {
            FallbackAdvance::SucceededAt { step } => assert_eq!(step, "none"),
            other => panic!("unexpected {:?}", other),
        }
    }
}
