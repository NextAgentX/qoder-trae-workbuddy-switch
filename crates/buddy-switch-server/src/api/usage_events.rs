//! 用量记录实时变更 SSE 端点（独立 Web server 路径）。
//!
//! 桌面端走 Tauri 事件 `usage-log-recorded`；独立 Web server（npm 安装形态的
//! 本地 webui）没有 Tauri 事件总线，因此提供 `GET /api/usage-stats/events`：
//! core 的 [`buddy_switch_core::modules::usage_stats::events`] 中枢在
//! `scan_and_merge` 落盘后通知，本 handler 为每条 SSE 连接订阅一个 mpsc，
//! 收到通知即推送 `event: usage-log-recorded`，前端据此失效/重取 overview 与 logs。
//!
//! 连接断开（浏览器关闭 / 网络中断）时 axum 丢弃 stream，[`SubscriptionGuard`]
//! 的 Drop 负责取消 core 订阅，避免监听泄漏。心跳由 axum `KeepAlive` 负责。

// 与 gateway.rs 同形：经 `api/mod.rs` 的 `pub use usage_events_handlers::*` 重导出，
// `use super::*` 引入 json_ok / json_err_in / Json / Value / StatusCode 等宿主公共项。
use super::*;

use std::convert::Infallible;
use std::time::Duration;

use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::stream::unfold;
use tokio::sync::mpsc;

use buddy_switch_core::modules::usage_stats::events;

/// 订阅句柄守卫：stream 被丢弃时自动从 core 事件中枢取消订阅。
struct SubscriptionGuard(u64);

impl Drop for SubscriptionGuard {
    fn drop(&mut self) {
        events::unsubscribe(self.0);
    }
}

/// `GET /api/usage-stats/events` —— 用量记录变更事件流。
pub async fn api_usage_stats_events() -> Response {
    let (tx, rx) = mpsc::unbounded_channel::<()>();
    let subscription_id = events::subscribe(move || {
        // 回调在 core 扫描线程触发；仅做非阻塞 send，接收端断开时 send 失败可忽略。
        let _ = tx.send(());
    });
    let guard = SubscriptionGuard(subscription_id);

    let stream = unfold((rx, guard), |(mut rx, guard)| async move {
        match rx.recv().await {
            Some(()) => {
                let event = Event::default()
                    .event("usage-log-recorded")
                    .data("{}");
                Some((Ok::<Event, Infallible>(event), (rx, guard)))
            }
            None => None,
        }
    });

    Sse::new(stream)
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(25))
                .text("keepalive"),
        )
        .into_response()
}

/// POST /api/usage-stats/request-detail —— 单条请求明细（对齐 cc-switch `get_request_detail`）。
///
/// body 取 `payload` 字段（缺省 `{}`），转调 core `usage_stats::request_detail`；
/// 未命中时 core 返回 `{ found: false, record: null }`，HTTP 200 诚实空态，不抛错。
pub async fn api_usage_stats_request_detail(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::usage_stats::request_detail(payload) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("usage_events", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/usage-stats/delete-pricing —— 删除一条自定义模型定价。
pub async fn api_usage_stats_delete_pricing(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::usage_stats::delete_pricing(payload) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("usage_events", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/usage-stats/models-dev-config —— 读取 models.dev 同步配置（统一 payload 信封）。
pub async fn api_usage_stats_models_dev_config(Json(body): Json<Value>) -> Response {
    let _ = body;
    match buddy_switch_core::modules::usage_stats::models_dev_config_get(Value::Null) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("usage_events", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// POST /api/usage-stats/save-models-dev-config —— 保存 models.dev 同步配置。
pub async fn api_usage_stats_save_models_dev_config(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::usage_stats::save_models_dev_config(payload) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("usage_events", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/usage-stats/record-models-dev-sync —— 回写 models.dev 同步结果。
pub async fn api_usage_stats_record_models_dev_sync_result(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::usage_stats::record_models_dev_sync_result(payload) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("usage_events", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/usage-stats/models-dev-catalog —— models.dev 在线目录（模型选择器）。
pub async fn api_usage_stats_models_dev_catalog(Json(body): Json<Value>) -> Response {
    let _ = body;
    match buddy_switch_core::modules::usage_stats::models_dev_catalog(Value::Null).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("usage_events", error, StatusCode::BAD_GATEWAY),
    }
}

/// POST /api/usage-stats/exchange-rates —— USD 基准汇率。
pub async fn api_usage_stats_fetch_exchange_rates(Json(body): Json<Value>) -> Response {
    let _ = body;
    match buddy_switch_core::modules::usage_stats::fetch_exchange_rates(Value::Null).await {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("usage_events", error, StatusCode::BAD_GATEWAY),
    }
}

/// POST /api/usage-stats/rebuild-codex —— 重建 Codex 用量。
pub async fn api_usage_stats_rebuild_codex(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::usage_stats::rebuild_codex(payload) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("usage_events", error, StatusCode::BAD_REQUEST),
    }
}

/// POST /api/usage-stats/settings-get —— 读取用量页偏好设置（A2）。
///
/// 无 body 也可调用（统一 payload 信封，缺省 `{}`）；返回
/// `{ usageDisplay, usageDashboardRefreshIntervalMs, sessionAutoSyncEnabled, configPath }`。
pub async fn api_usage_stats_settings_get(Json(body): Json<Value>) -> Response {
    let _ = body;
    match buddy_switch_core::modules::usage_stats::settings_get(Value::Null) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("usage_events", error, StatusCode::INTERNAL_SERVER_ERROR),
    }
}

/// POST /api/usage-stats/settings-save —— 保存用量页偏好设置（部分字段合并）。
pub async fn api_usage_stats_settings_save(Json(body): Json<Value>) -> Response {
    let payload = body.get("payload").cloned().unwrap_or(Value::Null);
    match buddy_switch_core::modules::usage_stats::settings_save(payload) {
        Ok(value) => json_ok(value),
        Err(error) => json_err_in("usage_events", error, StatusCode::BAD_REQUEST),
    }
}
