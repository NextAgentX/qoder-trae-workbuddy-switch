//! 三.7 远程只读守卫（server / webui 宿主侧）。
//!
//! ## 语义（与 `api_guard` 同一套「回环=本机可信」风格）
//!
//! 当 core `v4_policies.remoteReadonly.enabled == true` 时，对**写方法**
//! （POST / PUT / DELETE / PATCH）做 fail-closed 拦截：
//!
//! - **GET / HEAD / OPTIONS** 一律放行（只读，不读策略文件，避免无谓 IO）；
//! - **回环 Host**（`127.0.0.1` / `localhost` / `::1`）放行 —— 与 [`crate::api_guard`]
//!   一致，本机桌面 / 本机 webui 不被锁死；本守卫针对的是**远程非回环**写请求；
//! - **只读 POST 白名单**（查询 / 列表 / 统计 / 探测 / 预检 / diff / 预览）放行，
//!   例如 `POST /api/usage-stats/forecast`、`/quality-ledger`、`/logs`、`/overview`、
//!   `/api/gateway/providers/list`、`/api/agent-wiring/test` 等；
//! - **admin 逃生**：请求头 `X-Buddy-Remote-Admin: <secret>`，secret 命中
//!   `BUDDY_SWITCH_ADMIN_TOKEN`（复用 [`crate::api_guard::check_admin_token`] 的常量时间比较）
//!   或策略里的 `remoteReadonly.pairingCode` 即放行；两者都未配置时**无逃生**（fail-closed）。
//!
//! 被拦时返回 **403** + 稳定 code `policy.remote_readonly`（保留 `error` 键，追加 `code`，
//! 与 A4-06 信封一致），并写一条 `runtime_log` Warn 审计行 + stderr。
//!
//! ## 边界
//!
//! - 本中间件只覆盖 server HTTP 通道；桌面 Tauri 写命令的同款守卫为可选项（见报告）。
//! - gateway crate 侧（独立网关端口）由 B1 负责，接口对齐：同一策略段
//!   `v4_policies.remoteReadonly.enabled` 与同一 code `policy.remote_readonly`。
//! - 白名单是**精确路径**匹配（不用前缀，避免 `/api/gateway/providers/` 前缀误放 save/delete）；
//!   新增只读 POST 端点时在此登记。

use axum::extract::Request;
use axum::http::{header, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};

use buddy_switch_core::modules::runtime_log;

/// 被拦截时返回的稳定错误码（前端可据此提示「远程只读」）。
pub const CODE: &str = "policy.remote_readonly";

/// 远程只读 admin 逃生请求头。
pub const ADMIN_HEADER: &str = "x-buddy-remote-admin";

/// 只读 POST 白名单：这些 POST 不持久化业务数据（查询 / 统计 / 探测 / 预检 / diff / 预览）。
///
/// 精确匹配；**不要**用前缀。写操作（save/delete/apply/import/export/clear/switch 等）
/// 一律不在此列，远程只读开启时会被拦。
const READONLY_POST_PATHS: &[&str] = &[
    // 用量统计（forecast / quality-ledger 为三.2 新增只读命令）
    "/api/usage-stats/overview",
    "/api/usage-stats/logs",
    "/api/usage-stats/pricing",
    "/api/usage-stats/forecast",
    "/api/usage-stats/quality-ledger",
    // 会话 / 绑定只读
    "/api/agent-sessions/list",
    "/api/agent-sessions/messages",
    "/api/agent-bindings/list",
    "/api/agent-bindings/verify",
    // 供应商台账只读 / 连通性探测（不写 provider 台账）
    "/api/gateway/providers/list",
    "/api/gateway/providers/test",
    "/api/gateway/providers/models",
    // agent_wiring 只读预检 / 探测（apply/restore 是写，不在此列）
    "/api/agent-wiring/plan",
    "/api/agent-wiring/test",
    // 出口 IP 诊断（只发一次只读探测，不写任何业务数据）
    "/api/exit-ip/diagnose",
    // 其它明确只读的查询 / 状态轮询 / diff / 导入预览
    "/api/credits/query",
    "/api/checkin/status/query",
    "/api/oauth/status",
    "/api/trae/oauth/status",
    "/api/client-settings/diff",
    "/api/import/preview",
];

/// 读 `v4_policies.remoteReadonly.enabled`（缺省 / 错型 = false，不臆造开启）。
fn remote_readonly_enabled() -> bool {
    buddy_switch_core::modules::v4_policies::load_v4_policies()
        .get("remoteReadonly")
        .and_then(|segment| segment.get("enabled"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// 读 `v4_policies.remoteReadonly.pairingCode`（缺省 / 非字符串 = None）。
fn remote_readonly_pairing_code() -> Option<String> {
    buddy_switch_core::modules::v4_policies::load_v4_policies()
        .get("remoteReadonly")
        .and_then(|segment| segment.get("pairingCode"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|code| !code.is_empty())
        .map(str::to_string)
}

/// 常量时间字符串比较（不引外部依赖；长度差异先比长度，再逐字节异或）。
fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.as_bytes().iter().zip(b.as_bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// admin 逃生判定（纯函数，便于单测）。
///
/// - `admin_token`：`BUDDY_SWITCH_ADMIN_TOKEN`（已配置才参与）；
/// - `pairing_code`：策略里的 `remoteReadonly.pairingCode`；
/// - `presented`：请求头 `X-Buddy-Remote-Admin` 的值。
pub fn escape_matches(
    presented: Option<&str>,
    admin_token: Option<&str>,
    pairing_code: Option<&str>,
) -> bool {
    let Some(presented) = presented.map(str::trim).filter(|v| !v.is_empty()) else {
        return false;
    };
    if let Some(token) = admin_token.filter(|t| !t.is_empty()) {
        if crate::api_guard::check_admin_token(None, Some(presented), Some(token)).is_ok() {
            return true;
        }
    }
    if let Some(code) = pairing_code.filter(|c| !c.is_empty()) {
        if constant_time_eq(presented, code) {
            return true;
        }
    }
    false
}

/// 取 Host 主机名（去 `:port`，兼容 IPv6 字面量），与 `api_guard` 同判据。
fn host_name_of(host: &str) -> &str {
    let host = host.trim();
    if let Some(rest) = host.strip_prefix('[') {
        return match rest.find(']') {
            Some(end) => &rest[..end],
            None => rest,
        };
    }
    host.split(':').next().unwrap_or(host)
}

/// 是否回环主机（`127.0.0.1` / `localhost` / `::1`，大小写不敏感）。
fn host_is_loopback(host: Option<&str>) -> bool {
    let Some(host) = host else {
        return false;
    };
    matches!(
        host_name_of(host).to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "::1"
    )
}

/// 纯决策：该请求是否应被远程只读守卫拦截。
///
/// 返回 `Some(CODE)` 表示拦截；`None` 表示放行。入参全部显式，便于并行单测。
pub fn decide(
    method: &Method,
    path: &str,
    host: Option<&str>,
    enabled: bool,
    admin_escape: bool,
) -> Option<&'static str> {
    if !enabled {
        return None;
    }
    // 只读 HTTP 方法放行（GET/HEAD/OPTIONS）。
    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return None;
    }
    // admin 逃生优先。
    if admin_escape {
        return None;
    }
    // 回环本机可信（与 api_guard 一致），不拦。
    if host_is_loopback(host) {
        return None;
    }
    // 只读 POST 白名单放行（精确路径）。
    if READONLY_POST_PATHS.contains(&path) {
        return None;
    }
    Some(CODE)
}

/// axum 中间件：在 `api_guard` 之后（或同层）对写请求做远程只读拦截。
pub async fn guard(request: Request, next: Next) -> Response {
    let method = request.method().clone();
    // 只读方法直接放行，不读策略文件。
    if matches!(method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return next.run(request).await;
    }

    let path = request.uri().path().to_string();
    let enabled = remote_readonly_enabled();
    if !enabled {
        return next.run(request).await;
    }

    let headers = request.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let presented = headers
        .get(ADMIN_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .map(str::to_string);
    let admin_token = crate::api_guard::configured_admin_token();
    let pairing = remote_readonly_pairing_code();
    let admin_escape = escape_matches(
        presented.as_deref(),
        admin_token.as_deref(),
        pairing.as_deref(),
    );

    if let Some(code) = decide(&method, &path, host.as_deref(), enabled, admin_escape) {
        let audit = format!(
            "远程只读策略拦截写请求：{} {} host={:?} admin_escape={}",
            method, path, host, admin_escape
        );
        runtime_log::log(runtime_log::Level::Warn, "remote-readonly", &audit);
        eprintln!("[remote-readonly] {audit}");
        return (
            StatusCode::FORBIDDEN,
            axum::Json(json!({
                "ok": false,
                "error": "当前已开启远程只读：远程写操作被禁止。请在本机关闭「远程只读」策略，或在请求头 X-Buddy-Remote-Admin 提供管理凭证。",
                "code": code,
            })),
        )
            .into_response();
    }

    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post() -> Method {
        Method::POST
    }

    #[test]
    fn disabled_policy_allows_every_write() {
        assert_eq!(decide(&post(), "/api/accounts/delete", Some("192.168.1.5"), false, false), None);
    }

    #[test]
    fn get_head_options_always_allowed_even_when_enabled() {
        for method in [Method::GET, Method::HEAD, Method::OPTIONS] {
            assert_eq!(decide(&method, "/api/accounts/delete", Some("192.168.1.5"), true, false), None);
        }
    }

    #[test]
    fn remote_write_to_non_whitelisted_path_is_blocked() {
        assert_eq!(
            decide(&post(), "/api/gateway/providers/save", Some("192.168.1.5:57890"), true, false),
            Some(CODE)
        );
        assert_eq!(
            decide(&post(), "/api/accounts/delete", Some("nas.local"), true, false),
            Some(CODE)
        );
        // PUT/DELETE/PATCH 同样拦。
        assert_eq!(decide(&Method::PUT, "/api/x", Some("10.0.0.1"), true, false), Some(CODE));
        assert_eq!(decide(&Method::DELETE, "/api/x", Some("10.0.0.1"), true, false), Some(CODE));
    }

    #[test]
    fn loopback_host_is_trusted_and_not_blocked() {
        for host in ["127.0.0.1:57890", "localhost", "LOCALHOST", "[::1]:57890"] {
            assert_eq!(decide(&post(), "/api/accounts/delete", Some(host), true, false), None);
        }
    }

    #[test]
    fn admin_escape_bypasses_block() {
        assert_eq!(
            decide(&post(), "/api/accounts/delete", Some("192.168.1.5"), true, true),
            None
        );
    }

    #[test]
    fn readonly_post_whitelist_allows_stats_and_queries() {
        for path in [
            "/api/usage-stats/forecast",
            "/api/usage-stats/quality-ledger",
            "/api/usage-stats/logs",
            "/api/usage-stats/overview",
            "/api/usage-stats/pricing",
            "/api/gateway/providers/list",
            "/api/gateway/providers/test",
            "/api/agent-wiring/test",
            "/api/agent-wiring/plan",
            "/api/agent-sessions/list",
            "/api/credits/query",
        ] {
            assert_eq!(
                decide(&post(), path, Some("192.168.1.5"), true, false),
                None,
                "只读 POST {path} 应放行"
            );
        }
    }

    #[test]
    fn whitelist_is_exact_not_prefix() {
        // 前缀相似但属于写操作，不得被放行。
        assert_eq!(
            decide(&post(), "/api/gateway/providers/save", Some("192.168.1.5"), true, false),
            Some(CODE)
        );
        assert_eq!(
            decide(&post(), "/api/usage-stats/pricing/save", Some("192.168.1.5"), true, false),
            Some(CODE)
        );
    }

    #[test]
    fn escape_matches_admin_token_and_pairing_code() {
        // 无任何配置 ⇒ 拒绝（fail-closed）。
        assert!(!escape_matches(Some("x"), None, None));
        // admin token 命中。
        assert!(escape_matches(Some("s3cr3t"), Some("s3cr3t"), None));
        assert!(!escape_matches(Some("wrong"), Some("s3cr3t"), None));
        // pairing code 命中（独立于 admin token）。
        assert!(escape_matches(Some("pair-123"), None, Some("pair-123")));
        assert!(!escape_matches(Some("pair-123"), None, Some("other")));
        // 空白 / 空值拒绝。
        assert!(!escape_matches(Some("   "), Some("s3cr3t"), Some("p")));
        assert!(!escape_matches(None, Some("s3cr3t"), Some("p")));
    }
}
