//! 供应商域新增 HTTP handler（D4）。
//!
//! 与 `gateway.rs` 里既有的 `api_gateway_providers_*`（list/save/delete/test/models，
//! 只读参考、不在本文件改动）分开存放：本文件只放 D4 新增、且需要 webui 全链路的能力。
//! 经 `api/mod.rs` 的 `pub use providers::*;` 重导出（模块声明与路由行由 Organizer 接线，
//! 见 `.tmp/v18-handoff/D4-providers.md`「接线请求」）。
//!
//! 宿主契约与 Tauri 命令 `gateway_providers_stream_probe` 完全一致：
//! POST `/api/gateway/providers/stream-probe`，body `{ "payload": { ... } }`，
//! 两端都调同一个 core 函数 `buddy_switch_core::modules::providers::stream_probe`。

use super::*;

/// POST /api/gateway/providers/stream-probe —— D4 真实 SSE 流检查。
///
/// 发最小流式 POST（Chat / Responses / Anthropic / Gemini 按 `apiFormat` 选端点与请求体），
/// 读取首个 `data:` 事件，返回 `{ ok, status, latencyMs, message, sse, firstEvent, model }`。
/// 与 O2 `stream-check`（纯 GET 可达性、不带鉴权）区分；core 内部已起独立工作线程做阻塞 HTTP。
pub async fn api_gateway_providers_stream_probe(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::providers::stream_probe(payload) {
        Ok(value) => json_ok(value),
        Err(error) => {
            // 与 gateway.rs 的 map_provider_coded_error 同口径：稳定码透传到 HTTP 信封。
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
                json_err_in("gateway", error, StatusCode::BAD_REQUEST)
            }
        }
    }
}
