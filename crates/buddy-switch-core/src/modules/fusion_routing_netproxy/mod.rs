//! Wave 4 · H3 路由策略执行 + netproxy 分流 + 地址别名迁移（MG-06-01 / MG-08-01 / MG-04-01）。
//!
//! ## 子模块
//!
//! - [`strategies`]：13 个非 Smart 策略的纯选择引擎（上游 magpie `internal/routes/`）。
//! - [`netproxy`]：出站代理 URL 解析 / 凭据脱敏 / NO_PROXY 匹配 / 分层分流决策（上游
//!   magpie `internal/netproxy/`）。
//! - [`region_aliases`]：`regionAliases` / `movedEndpoints` 地址别名与端点迁移（上游
//!   magpie `internal/provider/presets.go`）。
//! - [`preview`]：供 MainAgent 跨层包装的两个纯函数入口（策略预览 / 代理分流预览）。
//!
//! ## 边界声明
//!
//! 本模块只提供 core 纯逻辑与规则匹配；Tauri command、server `/api` 路由、前端 wrapper、
//! 系统代理真实读取 / 探测均由 MainAgent 在交付后统一接线。模块内不读真实环境变量、
//! 不发起网络请求；代理凭据只在 `ProxySpec` 内部保留，对外展示 / Debug / API JSON
//! 一律走脱敏 URL。

pub mod netproxy;
pub mod preview;
pub mod region_aliases;
pub mod strategies;

pub use netproxy::{
    parse_proxy_url, redact_proxy_url, to_reqwest_proxy, DomainProxyRule, DefaultProxyPolicy,
    NetproxyError, NetproxyRouter, NoProxyMatcher, ProxyDecision, ProxyEnvSnapshot, ProxySpec,
    ProxyScheme,
};
pub use preview::{netproxy_decide_preview, strategy_pick_preview};
pub use region_aliases::{
    migrate_moved_endpoint, normalize_region_alias, EndpointMigration, MovedEndpointGolden,
};
pub use strategies::{
    StrategyCandidate, StrategyContext, StrategyError, StrategyKind, StrategySelector,
    USAGE_LAPSING_MIN,
};
