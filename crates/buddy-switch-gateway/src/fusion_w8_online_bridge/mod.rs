//! Wave 8 B3：网关在线主链接入桥。
//!
//! 本模块只在网关层（HTTP 路由 / 中间件 / 转发编排）装配，所有纯转换、解压、
//! 访问门闸、环形游标逻辑均复用 `buddy-switch-core` 既有 fusion 内核，不重写规则。
//!
//! ## 对外路由（`online_bridge_router`）
//!
//! | 方法 | 路径 | 职责 |
//! |:--|:--|:--|
//! | POST | `/v1/magpie/online/forward` | 四协议在线请求转换 → 转发上游 → 响应回包转换 |
//! | GET | `/v1/magpie/mcp` | Library MCP 服务器清单（不回显密钥 / env） |
//! | GET/POST/DELETE | `/mcp/{name}` | Library MCP HTTP/SSE 服务器直通 |
//! | GET | `/v1/magpie/route` | 按 session / id 取当前在途路由（本地聚合空态） |
//! | GET | `/v1/magpie/plan` | 按 model 取路由计划（池内账号本地聚合空态） |
//!
//! ## route-events v2（`route_events_v2_router`）
//!
//! | 方法 | 路径 | 职责 |
//! |:--|:--|:--|
//! | GET | `/v1/magpie/route-events/v2` | SSE 升级流（游标重放 + 心跳 + Key 复查） |
//! | GET | `/v1/magpie/route-events/v2/snapshot` | 当前在途路由快照 |
//!
//! 既有 `fusion_gw_compat::route_events` 的 `/v1/magpie/route-events` 兼容路由保持不变。
//!
//! ## 自带护栏
//!
//! - 入站解压中间件 [`compression_inbound_mw`]：有界输出预算、坏流/截断 400、超预算 413；
//! - Bearer / `x-api-key` 鉴权：本端面按安全默认统一校验有效网关 Key，不因回环免 Key；
//! - 同源 CSRF 守卫（非 GET：`Sec-Fetch-Site: cross-site`、`Origin: null`、Origin/Host 跨站）；
//! - 出站 SSRF 守卫（仅 http/https、禁 userinfo、拒链路本地/元数据地址与主机）；
//! - 直通转发不跟随重定向（`Policy::none`），不回传调用方凭据。

mod compression;
mod events_v2;
mod forward;
mod guard;
mod mcp_proxy;
mod route_plan;

#[cfg(test)]
mod tests;

pub use compression::compression_inbound_mw;
pub use events_v2::route_events_v2_router;

use std::sync::Arc;

use axum::Router;
use tokio::sync::Mutex;

use buddy_switch_core::modules::fusion_route_events::RouteActivityLog;

use crate::state::GatewayState;

/// 本模块子路由共享的宿主状态。
#[derive(Clone)]
pub(crate) struct BridgeState {
    gateway: GatewayState,
    /// route-events v2 环形日志（进程内共享，测试随 Router 各自构造）。
    events: Arc<Mutex<RouteActivityLog>>,
    /// 请求体字节上限（默认 16 MiB）。
    max_body_bytes: usize,
}

impl BridgeState {
    fn new(gateway: GatewayState) -> Self {
        Self {
            gateway,
            events: Arc::new(Mutex::new(RouteActivityLog::new_random_epoch())),
            max_body_bytes: 16 * 1024 * 1024,
        }
    }
}

/// 生产挂载入口：在线转发 / MCP 直通 / 路由查询子路由（`Router<()>`）。
///
/// 签名与主链 `lib.rs` 的合并调用保持一致：
/// `pub fn online_bridge_router(state: crate::state::GatewayState) -> axum::Router`。
pub fn online_bridge_router(state: GatewayState) -> Router<()> {
    let st = Arc::new(BridgeState::new(state));
    bridge_router(st)
}

/// 测试 / 内部接线：复用同一个 `BridgeState` 句柄构造路由（环形日志可被测试钩子写入）。
#[cfg(test)]
pub(crate) fn test_bridge(state: GatewayState) -> (Arc<BridgeState>, Router<()>) {
    let st = Arc::new(BridgeState::new(state));
    let router = bridge_router(st.clone());
    (st, router)
}

fn bridge_router(st: Arc<BridgeState>) -> Router<()> {
    Router::new()
        .route(
            "/v1/magpie/online/forward",
            axum::routing::post(forward::handle),
        )
        .route("/v1/magpie/mcp", axum::routing::get(mcp_proxy::list))
        .route(
            "/mcp/:name",
            axum::routing::get(mcp_proxy::proxy)
                .post(mcp_proxy::proxy)
                .delete(mcp_proxy::proxy),
        )
        .route("/v1/magpie/route", axum::routing::get(route_plan::route_handler))
        .route("/v1/magpie/plan", axum::routing::get(route_plan::plan_handler))
        // 入站解压：本端面所有路由统一先过有界解压，再进 handler。
        .route_layer(axum::middleware::from_fn(compression_inbound_mw))
        .with_state(st)
}
