//! 三.7 远程只读（gateway 侧写面守卫，**本机默认放行**）。
//!
//! ## 分层口径：host 边界强制 + store 层默认本地放行
//!
//! 「远程只读」**只约束远程访问**，不得拦截本机操作。否则用户在信任页打开策略后，
//! 本机回环管理请求（先过 server 中间件放行、再进 store）与 Tauri 桌面 Key 管理都会被
//! store 层无条件拒掉，形成**本机自锁**。因此分两层：
//!
//! 1. **宿主边界强制（远程拒绝的主防线）**：
//!    - `buddy-switch-server` HTTP 中间件（`crates/buddy-switch-server/src/remote_readonly.rs`，
//!      fail-closed + 回环信任 + admin 逃生）在 HTTP 边界拦截远程写，远程请求正常到不了 store；
//!    - Tauri 桌面命令不经 HTTP，天然是本机可信上下文，直接放行。
//! 2. **store 层默认本地放行（纵深防御 seam）**：`apikey.rs` 六个管理写方法以
//!    [`AccessContext::Local`] 调用 [`guard`]，[`evaluate`] 对 Local 恒为 `false`（不拒）；
//!    store 层另保留 [`AccessContext::Remote`] 与 [`guard_with`]，供宿主在需要时显式注入。
//!
//! 上下文由调用方**显式传参**，不使用 thread_local：tokio 任务会跨线程迁移，线程局部
//! 存储不可靠。
//!
//! ## 拒绝形态
//! 策略开启且来源为 Remote 时，返回 HTTP 403 语义与稳定机器码 [`POLICY_CODE`]
//! （`policy.remote_readonly`）：
//! - 库方法返回 `Err(String)`，字符串以 `policy.remote_readonly:` 前缀开头；
//! - B2 用 [`is_denied_error`] 判定、[`parse_denied`] 取文案，或用 [`Denied::to_json`]
//!   拼 `{ "error": { "code", "message" } }`；
//! - 宿主在 gateway 内新增写路由时可用 [`forbidden_response`] 产出 403 响应。
//!
//! ## 审计与失败策略
//! - gateway 层无统一管理操作审计通道（[`crate::logging::RequestLog`] 只记录代理数据面），
//!   拒绝时写一行 `eprintln!`（[`audit_denied`]）；宿主层应在映射 403 时额外落审计。
//! - `touch`（Key 最近使用时间的高频节流遥测写）**刻意不拦截**：它是数据面用量统计，
//!   拦截会导致只读模式下用量遥测中断；管理写（增删改吊销恢复）才是本策略目标。
//! - 策略文件缺失 / 损坏时 core `load_v4_policies()` 归一化为 `enabled=false`（默认关闭），
//!   守卫**默认放行**（可用性优先，绝不因配置读取异常锁死本地管理）；仅显式 `true` 且
//!   来源为 Remote 时才拒绝。

use serde_json::{json, Value};

/// 稳定错误码（契约冻结，不得改名）。
pub const POLICY_CODE: &str = "policy.remote_readonly";

/// 对应的 HTTP 状态码（403 Forbidden）。
pub const HTTP_STATUS: u16 = 403;

/// 只读拒绝错误：携带稳定 code 与可读文案。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Denied {
    pub code: &'static str,
    pub message: String,
}

impl Denied {
    /// 标准错误信封（与 gateway 既有 `{ "error": { "code", "message" } }` 形状一致）。
    pub fn to_json(&self) -> Value {
        json!({
            "error": {
                "code": self.code,
                "message": self.message
            }
        })
    }

    /// 库层 `Result<_, String>` 用的稳定字符串：`policy.remote_readonly: <message>`。
    pub fn to_error_string(&self) -> String {
        format!("{}: {}", self.code, self.message)
    }
}

impl std::fmt::Display for Denied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for Denied {}

/// 构造标准拒绝（文案固定，避免各处漂移）。
pub fn denied() -> Denied {
    Denied {
        code: POLICY_CODE,
        message: "远程只读模式已开启：远程网关管理写操作（创建 / 修改 / 吊销 / 恢复 / 删除 API Key 等）\
                  已被策略禁止；本机桌面与回环管理不受影响。请在设置中关闭「远程只读」后重试。"
            .to_string(),
    }
}

/// 纯函数：从 core `v4_policies` JSON 判定 `remoteReadonly.enabled`。
///
/// 严格布尔：缺失 / 非 bool / 错型一律 `false`（不把字符串 `"true"` 当开启，避免误锁）。
pub fn enabled_from_policies(policies: &Value) -> bool {
    policies
        .pointer("/remoteReadonly/enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// 读取 core 生产策略并判定是否开启。
///
/// `load_v4_policies` 本身永不失败（缺失/损坏回落默认）；这里再包一层 catch_unwind，
/// 任何意外 panic 都按「未开启」放行并记录，绝不因守卫自身异常阻断本地管理。
pub fn is_enabled() -> bool {
    let result = std::panic::catch_unwind(|| {
        buddy_switch_core::modules::v4_policies::load_v4_policies()
    });
    match result {
        Ok(policies) => enabled_from_policies(&policies),
        Err(_) => {
            eprintln!("[remote_readonly] 读取 v4_policies 发生 panic，按未开启处理（fail-open）");
            false
        }
    }
}

/// 访问来源上下文（store 层守卫据此区分本机与远程）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessContext {
    /// 本机可信写入：Tauri 桌面命令、本机回环 HTTP 管理请求。store 层默认放行，
    /// 远程只读策略不得拦截本机操作（否则用户开启后会把自己锁在门外）。
    Local,
    /// 远程写入：经 server HTTP 边界进入。正常由 server 中间件在宿主层拦截；
    /// store 层保留此上下文作为纵深防御 seam。
    Remote,
}

impl AccessContext {
    /// 是否为远程来源。
    pub fn is_remote(self) -> bool {
        matches!(self, AccessContext::Remote)
    }
}

/// 纯判定：仅当策略开启 **且** 来源为远程时才拒绝；[`AccessContext::Local`] 恒放行。
pub fn evaluate(policy_enabled: bool, ctx: AccessContext) -> bool {
    policy_enabled && ctx.is_remote()
}

/// 生产库层守卫：读 core 策略 + 来源上下文；拒绝时审计并转成稳定 `String` 错误。
///
/// `apikey.rs` 管理写方法统一以 [`AccessContext::Local`] 调用（本机桌面 / 回环必须成功）；
/// 远程 HTTP 写由 server 中间件在宿主边界拦截，正常不会走到这里。
pub fn guard(ctx: AccessContext, method: &str, target: &str) -> Result<(), String> {
    guard_with_enabled(is_enabled(), ctx, method, target)
}

/// 可注入策略开关的纯版本（单测用；生产走 [`guard`]）。
pub fn guard_with_enabled(
    enabled: bool,
    ctx: AccessContext,
    method: &str,
    target: &str,
) -> Result<(), String> {
    if evaluate(enabled, ctx) {
        let denied = denied();
        audit_denied(method, target, &denied.message);
        Err(denied.to_error_string())
    } else {
        Ok(())
    }
}

/// 以已加载策略 JSON 为状态的守卫（宿主可注入；返回结构化 [`Denied`]，便于映射 403）。
///
/// 与 [`guard`] 的区别：不读全局策略文件，由调用方传入 `v4_policies` JSON；
/// 本机上下文 [`AccessContext::Local`] 即使策略开启也返回 `Ok`。
pub fn guard_with(policies: &Value, ctx: AccessContext) -> Result<(), Denied> {
    if evaluate(enabled_from_policies(policies), ctx) {
        Err(denied())
    } else {
        Ok(())
    }
}

/// 审计一行（gateway 层无统一管理审计通道，先写 stderr；宿主可在 server 层补审计落盘）。
pub fn audit_denied(method: &str, target: &str, message: &str) {
    eprintln!(
        "[remote_readonly] DENIED code={POLICY_CODE} method={method} target={target} reason={message}"
    );
}

/// 判定库层错误字符串是否为本守卫产生（B2 宿主映射 403 用）。
pub fn is_denied_error(error: &str) -> bool {
    error.starts_with(POLICY_CODE)
}

/// 从库层错误字符串解析出 [`Denied`]（非本守卫错误返回 `None`）。
pub fn parse_denied(error: &str) -> Option<Denied> {
    let rest = error.strip_prefix(POLICY_CODE)?;
    let message = rest.trim_start_matches(':').trim().to_string();
    Some(Denied {
        code: POLICY_CODE,
        message,
    })
}

/// 直接产出 axum 403 JSON 响应（供 gateway 内未来新增的写路由复用）。
pub fn forbidden_response() -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    (StatusCode::FORBIDDEN, axum::Json(denied().to_json())).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn enabled_from_policies_strict_bool() {
        assert!(enabled_from_policies(&json!({
            "remoteReadonly": { "enabled": true }
        })));
        assert!(!enabled_from_policies(&json!({
            "remoteReadonly": { "enabled": false }
        })));
        // 缺失段 / 错型（字符串、数字）一律 false，避免误锁。
        assert!(!enabled_from_policies(&json!({})));
        assert!(!enabled_from_policies(&json!({ "remoteReadonly": {} })));
        assert!(!enabled_from_policies(&json!({
            "remoteReadonly": { "enabled": "true" }
        })));
        assert!(!enabled_from_policies(&json!({
            "remoteReadonly": { "enabled": 1 }
        })));
    }

    #[test]
    fn evaluate_only_denies_remote_when_enabled() {
        // 本机上下文：即使策略开启也放行（不得自锁）。
        assert!(!evaluate(true, AccessContext::Local));
        assert!(!evaluate(false, AccessContext::Local));
        // 远程上下文：仅在开启时拒绝。
        assert!(!evaluate(false, AccessContext::Remote));
        assert!(evaluate(true, AccessContext::Remote));
        assert!(AccessContext::Remote.is_remote());
        assert!(!AccessContext::Local.is_remote());
    }

    #[test]
    fn guard_with_policy_json_returns_403_denied_for_remote() {
        let enabled = json!({ "remoteReadonly": { "enabled": true } });
        // Local 即使开启也 Ok。
        assert!(guard_with(&enabled, AccessContext::Local).is_ok());
        // Remote 开启 → 结构化 Denied，code 稳定。
        let denied = guard_with(&enabled, AccessContext::Remote).expect_err("远程必须拒绝");
        assert_eq!(denied.code, POLICY_CODE);
        assert_eq!(denied.code, "policy.remote_readonly");
        assert_eq!(HTTP_STATUS, 403);
        let body = denied.to_json();
        assert_eq!(body["error"]["code"], POLICY_CODE);
        assert!(
            body["error"]["message"].as_str().unwrap_or("").contains("远程只读"),
            "文案必须点明原因：{body}"
        );
        assert!(denied.to_error_string().starts_with(POLICY_CODE));
        // 关闭时 Remote 也放行。
        let disabled = json!({ "remoteReadonly": { "enabled": false } });
        assert!(guard_with(&disabled, AccessContext::Remote).is_ok());
    }

    #[test]
    fn guard_with_enabled_string_and_parse() {
        // 关闭：任意上下文放行。
        assert!(guard_with_enabled(false, AccessContext::Remote, "apikey", "revoke").is_ok());
        // 开启 + Local：本机写必须成功（自锁回归守卫）。
        assert!(guard_with_enabled(true, AccessContext::Local, "apikey", "revoke").is_ok());
        // 开启 + Remote：拒绝且可解析。
        let error = guard_with_enabled(true, AccessContext::Remote, "apikey", "revoke")
            .expect_err("开启时远程写方法必须 Err");
        assert!(is_denied_error(&error));
        let parsed = parse_denied(&error).expect("可解析回 Denied");
        assert_eq!(parsed.code, POLICY_CODE);
        assert!(parsed.message.contains("远程只读"));
        // 非本守卫错误不得误判。
        assert!(!is_denied_error("API Key 不存在"));
        assert!(parse_denied("API Key 不存在").is_none());
    }

    #[test]
    fn forbidden_response_is_403_json() {
        let response = forbidden_response();
        assert_eq!(response.status(), axum::http::StatusCode::FORBIDDEN);
    }
}
