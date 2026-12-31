//! 桌面宿主（Tauri）的 WorkBuddy 网关接入（P5 §2.4 泛化）。
//!
//! - [`shared_state`]：进程内共享的 [`GatewayState`]（配置 / Key / 日志一致）。
//! - [`GatewayRuntime`]：由 `app.manage(...)` 托管，负责独立监听生命周期。
//!   独立监听与命令层复用**同一份** [`shared_state`]（E4），因此桌面端发出到
//!   57891 的真实请求日志 / 目录刷新结果都能在管理页看到。
//!
//! 生命周期逻辑由网关 crate 的泛型
//! [`GatewayHost<WbGateway>`](buddy_switch_gateway::GatewayHost) 提供；本模块只负责
//! Tauri 侧的托管与锁策略（见 [`GatewayRuntime`]）。
//!
//! ⚠️ 与 [`crate::trae_gateway`] **各持一个 `GatewayHost`**、各自端口
//! （WorkBuddy 57891 / Trae 57894）—— **绝不**把两个平台的路由合并（axum 同路径 merge
//! 会 panic，见 [`buddy_switch_gateway::GatewayProduct`]）。

use buddy_switch_gateway::{GatewayProduct, GatewayState, WbGateway};

/// 进程内共享的网关状态（惰性初始化，读一次配置）。
pub fn shared_state() -> GatewayState {
    <WbGateway as GatewayProduct>::shared_state()
}

/// 独立监听生命周期（Tauri managed state）。
///
/// 泛型句柄 [`HostRuntime<WbGateway>`](crate::gateway_registry::HostRuntime) 由
/// `gateway_registry` 统一提供（锁策略 / 锁外 `await`）—— 四个宿主只是产品线参数不同。
pub type GatewayRuntime = crate::gateway_registry::HostRuntime<WbGateway>;
