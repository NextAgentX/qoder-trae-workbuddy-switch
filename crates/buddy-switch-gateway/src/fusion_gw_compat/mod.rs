//! 双上游移植融合 Wave 1 · 轨道 D 兼容层（COMP-13 / COMP-15 / COMP-16 / COMP-17）。
//!
//! 本目录由轨道 D 实施工程师独占维护；子模块划分：
//! - [`body_codec_mw`]：COMP-13 请求体解码 / 出站编码协商（算法在 core 纯库）；
//! - [`route_events`]：COMP-16 路由活动 SSE 流 + 快照；
//! - [`local_guard`]：本地管理面来源守卫（移植 magpie `lan.go`）；
//! - [`resilience_endpoints`]：COMP-17 并发 / unrest / told 端点（fail-closed）；
//! - [`catalog_and_search`]：COMP-15 目录裁剪 + 搜索请求校验。
//!
//! 后端能力通过 [`FusionCompatState`] 注入；未注入的 Provider 对应端点返回 503，
//! 绝不返回伪造的 200。主 Agent 挂载方式见目录内 `HANDOFF.md`。

pub mod body_codec_mw;
pub mod concurrency_gate;
pub mod catalog_and_search;
pub mod local_guard;
pub mod resilience_endpoints;
pub mod route_events;

use std::sync::Arc;

use axum::Router;

use catalog_and_search::{CatalogProvider, SearchProvider};
use resilience_endpoints::{ConcurrencyProvider, ToldProvider, UnrestProvider};
use route_events::RouteEventBus;

/// 兼容层注入状态：事件缓冲始终在；各业务后端由宿主层接线后注入。
#[derive(Default)]
pub struct FusionCompatState {
    /// 路由活动环形缓冲（COMP-16）。
    pub events: Arc<RouteEventBus>,
    /// 并发状态后端（COMP-17）。
    pub concurrency: Option<Arc<dyn ConcurrencyProvider>>,
    /// 解除限制后端（COMP-17）。
    pub unrest: Option<Arc<dyn UnrestProvider>>,
    /// 读数传话后端（COMP-17）。
    pub told: Option<Arc<dyn ToldProvider>>,
    /// 模型目录后端（COMP-15）。
    pub catalog: Option<Arc<dyn CatalogProvider>>,
    /// 搜索后端（COMP-15）。
    pub search: Option<Arc<dyn SearchProvider>>,
}

/// 构造可直接 merge 进主路由的兼容子路由（`Router<()>`，不依赖 `GatewayState`）。
pub fn compat_router(state: Arc<FusionCompatState>) -> Router<()> {
    Router::new()
        .merge(route_events::router(state.clone()))
        .merge(resilience_endpoints::router(state.clone()))
        .merge(catalog_and_search::router(state))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compat_router_builds_without_panic() {
        // 每个 Router 构造函数必须可构建；空状态下不应 panic。
        let state = Arc::new(FusionCompatState::default());
        let _router = compat_router(state);
    }
}
