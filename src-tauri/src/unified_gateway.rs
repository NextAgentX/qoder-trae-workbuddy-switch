//! 桌面宿主（Tauri）的**统一网关**接入（第三个产品线，默认 `127.0.0.1:57892`）。
//!
//! 与 [`crate::gateway`]（WorkBuddy 57891）/ [`crate::trae_gateway`]（Trae 57894）/
//! [`crate::qoder_gateway`]（Qoder 57895）平行，**各持一个泛型 [`GatewayHost`]** ——
//! 四个监听入口、四个端口、四套 Key 库。
//!
//! ⚠️ 「第三个产品线」说的是**数据/策略**维度（WB / Trae / Qoder 之后的第四个入口）；
//! 端口分工上它是**第四个监听**。`src-tauri/src/lib.rs` 的 `setup` 必须有四段
//! `spawn + apply()` —— 只 `manage` 不 `apply` 会让开关「看起来开着、实际没监听」
//! （issue #52，统一网关就曾漏了这一段）。
//!
//! ## 为什么必须是独立端口
//!
//! `unified::router()` 挂的 `/v1/models` / `/v1/chat/completions` 与两个既有网关**逐字相同**，
//! axum 的同路径 `merge` 会**运行期 panic**（不是编译期）。故它只能走自己的端口；
//! 桌面端只经 `/api/unified-gateway/*` 走管理面。
//!
//! ## 与两个既有宿主的差异：**不持有账号池相关状态**
//!
//! 统一网关的状态里只有「配置 + 统一密钥库」（见 `unified::state` 模块头）——
//! 账号池与模型目录属于两个既有产品线的进程内单例，它只是**借用**。
//! ⇒ 因此本模块不需要任何「池同步 / 目录刷新」的托管逻辑，比另两个宿主更薄。

use buddy_switch_gateway::unified::{UnifiedGateway, UnifiedGatewayState};
use buddy_switch_gateway::GatewayProduct;

/// 进程内共享的统一网关状态（惰性初始化，读一次配置）。
///
/// 独立监听与管理面复用**同一份**状态 ⇒ 监听 57892 上的真实请求与配置改动互相可见。
pub fn shared_state() -> UnifiedGatewayState {
    <UnifiedGateway as GatewayProduct>::shared_state()
}

/// 独立监听生命周期（Tauri managed state）。
///
/// 泛型句柄 [`HostRuntime<UnifiedGateway>`](crate::gateway_registry::HostRuntime) 统一提供
/// 锁策略与锁外 `await`；单个入口起不来不阻断其它入口。
pub type UnifiedGatewayRuntime = crate::gateway_registry::HostRuntime<UnifiedGateway>;
