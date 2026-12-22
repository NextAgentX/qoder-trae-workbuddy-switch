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
