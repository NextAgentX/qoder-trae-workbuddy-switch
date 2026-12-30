//! 本机兼容端面收口（Magpie 上游 `/v1/magpie/omarchy`、`/v1/magpie/claude-runs`、
//! `/v1/magpie/claude/permission` 及上游路径变量 `CPUPath = "/v1/magpie/cpu"` 的 CPU 采样补齐、
//! `/v1/live` 语音票据守卫入口）。
//!
//! 各端面自带精确上游守卫（不依赖外层 `browser_guard`，因此需要挂载在 `browser_guard` 之外的同级位置）。

pub mod claude_surface;
pub mod omarchy;
pub mod pprof_wire;
pub mod rest_ledger;
pub mod thread_cpu;
pub mod voice_ticket;

#[cfg(test)]
mod integration_tests;

use std::sync::Arc;

use axum::routing::{get, post};
use axum::Router;

pub fn local_surface_router() -> Router<()> {
    local_surface_router_with(
        claude_surface::shared_permission_runtime(),
        claude_surface::shared_runs_runtime(),
    )
}

pub fn local_surface_router_with(
    perm_rt: Arc<claude_surface::ClaudePermissionRuntime>,
    runs_rt: Arc<claude_surface::ClaudeRunsRuntime>,
) -> Router<()> {
    Router::new()
        .route("/v1/magpie/omarchy", get(omarchy::omarchy_get).options(omarchy::omarchy_options))
        .route(
            "/v1/magpie/claude-runs",
            get(claude_surface::claude_runs_get)
                .layer(axum::Extension(runs_rt)),
        )
        .route(
            "/v1/magpie/claude/permission",
            post(claude_surface::claude_permission_post)
                .layer(axum::Extension(perm_rt)),
        )
        .route(
            "/v1/live",
            get(voice_ticket::voice_live_handler)
                .post(voice_ticket::voice_live_handler)
                .layer(axum::middleware::from_fn(voice_ticket::take_voice_call_mw)),
        )
        // axum 0.7 的 Router::layer 在路由匹配之后才执行；故用显式路径参数路由 `/v1/live/:call_id`
        // 接住带票据 URL，并由 MethodRouter 层的 take_voice_call_mw（先于 handler 与内层路由中间件）剥离票据与改写 URI。
        .route(
            "/v1/live/:call_id",
            get(voice_ticket::voice_live_handler)
                .post(voice_ticket::voice_live_handler)
                .layer(axum::middleware::from_fn(voice_ticket::take_voice_call_mw)),
        )
}
