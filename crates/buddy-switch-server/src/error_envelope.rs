//! 带稳定 `code` 的 JSON 错误信封（A4-06）。
//!
//! ## 兼容策略
//!
//! 既有 `json_err(e, status)` 的响应体是 `{ "ok": false, "error": <message> }`。
//! 本 helper **保留 `error` 原键与原值**，只**追加** `"code": "<稳定码>"`：
//!
//! ```json
//! { "ok": false, "error": "导出目录不在允许的根目录内…", "code": "export.path_outside_roots" }
//! ```
//!
//! - 旧前端不认识 `code` 时忽略该字段，行为不变；
//! - 新前端可按 `code` 做差异化提示 / 重试 / 引导（如 `export.path_outside_roots`
//!   引导用户改用桌面端保存对话框或设置 `BUDDY_SWITCH_EXPORT_ALLOW_ANY_PATH=1`）；
//! - 不删除、不改写任何既有字段。
//!
//! 稳定 code 词表（新增码请在本文件注释登记，避免散落字符串）：
//!
//! | code | 含义 |
//! |---|---|
//! | `export.path_outside_roots` | 导出目标父目录不在允许根白名单内（403） |
//! | `export.bad_target` | 导出路径形态非法：空 / 非绝对 / 非 .json / 符号链接 / 目录 / 父目录缺失（400） |
//! | `export.write_failed` | 白名单通过后 core 实际写文件失败（400/500，按调用点状态码） |
//! | `backup.crypto_failed` | 加密备份加解密失败 |
//! | `provider.not_found` | 指定供应商不存在 |
//!
//! ### 第四轮存量 `json_err(` 域码批量迁移（A4-06）
//!
//! `api/` 下 574 处存量 `json_err(e, status)` 已机械迁移为
//! `json_err_in("<域>", e, status)`（见 `api/mod.rs`），域码规则：
//!
//! ```text
//! <domain>.<suffix>
//! ```
//!
//! - `<domain>`：`accounts` / `backup` / `external` / `gateway` / `misc` / `policy` /
//!   `qoder` / `sessions` / `skills` / `trae`；`api/mod.rs` 内联 handler 用 `api`。
//! - `<suffix>` 按 HTTP 状态：400 `bad_request`、401 `unauthorized`、403 `forbidden`、
//!   404 `not_found`、409 `conflict`、429 `rate_limited`、500 `internal_error`、
//!   其它 `request_failed`（见 [`domain_code_for_status`]）。
//! - **精确码保留**：迁移时显式 `json_err_code(status, "<精确码>", …)` 的 7 处不被域码覆盖
//!   （如 `policy.remote_readonly`、`key.budget_exceeded`、`export.path_outside_roots`）；
//!   新写的写失败路径优先直接用 `json_err_code` 给精确码。
//! - 旧 `json_err` 薄封装保留为 `#[allow(dead_code)]`，其兜底码走 [`default_code_for_status`]。
//!
//! 注：server 侧 `api_guard` 中间件自身的拒绝响应（`api_guard::deny_response`）
//! 已带 `reason` 字段（`host_not_allowed` / `admin_unauthorized` 等），不在本 helper 范围。

use axum::http::StatusCode;
use axum::Json;
use serde_json::{json, Value};

/// 构造带稳定 `code` 的错误响应元组（可直接 `.into_response()`）。
///
/// 响应体保留既有 `error` 键（值为 `message`），并追加 `code`。
/// `code` 接受 `&'static str`（精确领域码）或 `String`（按域 + 状态派生的动态码）。
pub fn json_err_code(
    status: StatusCode,
    code: impl Into<String>,
    message: impl Into<String>,
) -> (StatusCode, Json<Value>) {
    let code = code.into();
    (
        status,
        Json(json!({
            "ok": false,
            "error": message.into(),
            "code": code,
        })),
    )
}

/// 旧 `json_err(e, status)` 调用点在**未显式指定领域码**时的兜底稳定码：
/// 按 HTTP 状态派生一个粗粒度码，保证所有错误响应都带 `code`（A4-06 批量迁移的兼容层）。
///
/// 新写的写失败路径应直接用 [`json_err_code`] 给精确领域码（如 `policy.remote_readonly`、
/// `key.budget_exceeded`、`export.path_outside_roots`）；本映射只服务存量薄封装。
pub fn default_code_for_status(status: StatusCode) -> &'static str {
    match status {
        StatusCode::BAD_REQUEST => "request.invalid",
        StatusCode::UNAUTHORIZED => "auth.unauthorized",
        StatusCode::FORBIDDEN => "access.denied",
        StatusCode::NOT_FOUND => "resource.not_found",
        StatusCode::CONFLICT => "request.conflict",
        StatusCode::TOO_MANY_REQUESTS => "rate_limited",
        StatusCode::INTERNAL_SERVER_ERROR => "internal.error",
        _ => "request.failed",
    }
}

/// 按「handler 所属域 + HTTP 状态」派生精确域码：`<domain>.<suffix>`（A4-06 第四轮批量迁移）。
///
/// `domain` 取 `api/` 下 handler 文件域：`accounts`/`backup`/`external`/`gateway`/`misc`/
/// `policy`/`qoder`/`sessions`/`skills`/`trae`，`api/mod.rs` 内联 handler 用 `api`。
/// suffix 与 HTTP 状态一一对应；未列举状态回落 `request_failed`。
/// 与 [`default_code_for_status`]（无域粗粒度兜底）互补：存量 `json_err` 调用点迁移到
/// `json_err_in(domain, …)` 后走本函数；显式 `json_err_code(status, "精确码", …)` 不受影响。
pub fn domain_code_for_status(domain: &str, status: StatusCode) -> String {
    let suffix = match status {
        StatusCode::BAD_REQUEST => "bad_request",
        StatusCode::UNAUTHORIZED => "unauthorized",
        StatusCode::FORBIDDEN => "forbidden",
        StatusCode::NOT_FOUND => "not_found",
        StatusCode::CONFLICT => "conflict",
        StatusCode::TOO_MANY_REQUESTS => "rate_limited",
        StatusCode::INTERNAL_SERVER_ERROR => "internal_error",
        _ => "request_failed",
    };
    format!("{domain}.{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_keeps_error_key_and_appends_code() {
        let (status, Json(body)) =
            json_err_code(StatusCode::FORBIDDEN, "export.path_outside_roots", "越界");
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["ok"], json!(false));
        assert_eq!(body["error"], json!("越界"));
        assert_eq!(body["code"], json!("export.path_outside_roots"));
    }

    #[test]
    fn envelope_message_accepts_owned_string() {
        let (_, Json(body)) = json_err_code(
            StatusCode::BAD_REQUEST,
            "export.bad_target",
            String::from("非 .json"),
        );
        assert_eq!(body["error"], json!("非 .json"));
        assert_eq!(body["code"], json!("export.bad_target"));
    }

    #[test]
    fn default_code_maps_common_statuses() {
        assert_eq!(default_code_for_status(StatusCode::BAD_REQUEST), "request.invalid");
        assert_eq!(default_code_for_status(StatusCode::UNAUTHORIZED), "auth.unauthorized");
        assert_eq!(default_code_for_status(StatusCode::FORBIDDEN), "access.denied");
        assert_eq!(default_code_for_status(StatusCode::NOT_FOUND), "resource.not_found");
        assert_eq!(default_code_for_status(StatusCode::CONFLICT), "request.conflict");
        assert_eq!(default_code_for_status(StatusCode::TOO_MANY_REQUESTS), "rate_limited");
        assert_eq!(default_code_for_status(StatusCode::INTERNAL_SERVER_ERROR), "internal.error");
        // 未列举的状态码回落通用码，绝不返回空 / panic。
        assert_eq!(default_code_for_status(StatusCode::SERVICE_UNAVAILABLE), "request.failed");
    }

    #[test]
    fn domain_code_maps_domain_and_status() {
        assert_eq!(domain_code_for_status("accounts", StatusCode::BAD_REQUEST), "accounts.bad_request");
        assert_eq!(domain_code_for_status("accounts", StatusCode::UNAUTHORIZED), "accounts.unauthorized");
        assert_eq!(domain_code_for_status("gateway", StatusCode::FORBIDDEN), "gateway.forbidden");
        assert_eq!(domain_code_for_status("trae", StatusCode::NOT_FOUND), "trae.not_found");
        assert_eq!(domain_code_for_status("policy", StatusCode::CONFLICT), "policy.conflict");
        assert_eq!(domain_code_for_status("qoder", StatusCode::TOO_MANY_REQUESTS), "qoder.rate_limited");
        assert_eq!(domain_code_for_status("backup", StatusCode::INTERNAL_SERVER_ERROR), "backup.internal_error");
        // 未列举状态 → request_failed；域前缀原样保留。
        assert_eq!(domain_code_for_status("sessions", StatusCode::SERVICE_UNAVAILABLE), "sessions.request_failed");
        // 不同域同状态码前缀不同，互不串味。
        assert_eq!(domain_code_for_status("api", StatusCode::NOT_FOUND), "api.not_found");
    }

    #[test]
    fn json_err_code_accepts_dynamic_string_code() {
        let code = domain_code_for_status("skills", StatusCode::BAD_REQUEST);
        let (status, Json(body)) = json_err_code(StatusCode::BAD_REQUEST, code, "技能目录非法");
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["code"], json!("skills.bad_request"));
        assert_eq!(body["error"], json!("技能目录非法"));
    }
}
