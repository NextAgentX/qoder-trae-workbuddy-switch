//! P6 · 供应商导入（cc-switch / Claude Code / Codex / Alma / 剪贴板 / 导入链接）的 HTTP 薄接线。
//!
//! 与 Tauri 侧 `commands::providers_import` 以及前端 `src/lib/api/providers-import.ts` 共用同一 core 函数：
//! - POST `/api/providers/import/preview`：body `{ "source": "cc-switch", "text": "<可选：剪贴板 / 链接文本>" }`，
//!   返回单个来源的可读状态（`ok | not_found | empty | parse_error`）、脱敏候选与跳过说明；
//! - POST `/api/providers/import/apply`：body `{ "source": "...", "candidateIds": [...], "text": "..." }`，
//!   只导入用户显式勾选的候选到既有 Provider 台账（id 冲突跳过并报告，绝不写授权账号 / 凭据存储）。
//!
//! 模块声明、`pub use` 与路由行由 `api/mod.rs` 接线；本文件不登记路由。

use super::*;

fn coded_or_bad_request(error: String) -> Response {
    if let Some((code, message)) =
        buddy_switch_core::modules::providers::split_coded_error(&error)
    {
        crate::error_envelope::json_err_code(
            StatusCode::BAD_REQUEST,
            code.to_string(),
            message.to_string(),
        )
        .into_response()
    } else {
        json_err_in("providers_import", error, StatusCode::BAD_REQUEST)
    }
}

/// POST /api/providers/import/preview —— 预览指定来源的可导入供应商（只读、脱敏、单源失败降级）。
pub async fn api_providers_import_preview(Json(body): Json<Value>) -> Response {
    let source = body
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if source.is_empty() {
        return json_err_in(
            "providers_import",
            "缺少 source 参数".to_string(),
            StatusCode::BAD_REQUEST,
        );
    }
    let text = body
        .get("text")
        .and_then(Value::as_str)
        .map(str::to_string);
    match buddy_switch_core::modules::providers_import::preview(&source, text.as_deref()) {
        Ok(value) => json_ok(value),
        Err(error) => coded_or_bad_request(error),
    }
}

/// POST /api/providers/import/apply —— 把用户勾选的候选导入既有 Provider 台账（id 冲突跳过）。
pub async fn api_providers_import_apply(Json(body): Json<Value>) -> Response {
    let source = body
        .get("source")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if source.is_empty() {
        return json_err_in(
            "providers_import",
            "缺少 source 参数".to_string(),
            StatusCode::BAD_REQUEST,
        );
    }
    let text = body
        .get("text")
        .and_then(Value::as_str)
        .map(str::to_string);
    let candidate_ids: Option<Vec<String>> = body
        .get("candidateIds")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        });
    match buddy_switch_core::modules::providers_import::apply(
        &source,
        text.as_deref(),
        candidate_ids.as_deref(),
    ) {
        Ok(value) => json_ok(value),
        Err(error) => coded_or_bad_request(error),
    }
}