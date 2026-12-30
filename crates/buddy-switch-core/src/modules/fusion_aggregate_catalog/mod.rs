//! COMP-14 `CC-PRX-10`：聚合网关模型目录与路由合成内核（Wave 6 轨道 B）。
//!
//! 本模块忠实移植 cc-switch 固定 SHA `c4c6674d53fcbe511d9880bd089f2ee062ab169a`
//! 上游 `src-tauri/src/` 下与聚合目录相关的纯规则：
//!
//! - `mode/stack.rs`：成员模型 id 前缀编码 / 解码（`ccs-claude-<key>--<model>`、
//!   `ccs-<key>/<model>`、`claude-fable-ccs-<6 位数字>`、`ccs-<key>--<model>`）；
//! - `commands/provider.rs::suggested_claude_desktop_routes`：共享上游合并、`supports_1m` OR；
//! - `claude_desktop_config.rs` + `live/project/claude.rs`：Claude Desktop 槽位安全判定、
//!   角色排序、小版本目录 id、借用防撞名、Haiku 新旧版回退；
//! - `codex_config.rs`：Codex `model_catalog` 条目合成、推理档位 canonical 化、模态推断、
//!   `base_instructions` REQUIRED 与显式覆盖优先级。
//!
//! 本轨道源码自包含：不引用任何兄弟 `fusion_*` 模块，仅依赖标准库与白名单 crate。
//! 合入主仓时只需在 `buddy-switch-core` 模块入口加一行 `pub mod fusion_aggregate_catalog;`。

pub mod claude_desktop;
pub mod codex;
pub mod member;
pub mod one_m;
pub mod prefix;
pub mod preview;

pub use claude_desktop::{
    derive_gateway_token, is_gateway_token, is_safe_model_id, next_catalog_safe_route_id,
    published_route_id, resolve_gateway_token, resolve_requested_route, ClaudeRoute,
};
pub use codex::{
    build_catalog, build_entry, canonical_efforts, parse_specs, resolve_input_modalities,
    CodexProfile, CodexSpec, DEFAULT_CONTEXT_WINDOW,
};
pub use member::{
    build_aggregation_catalog, dedup_by_published_id, AggregationCatalog, AggregationMember,
    CatalogConflict, CatalogEntry, MemberModel,
};
pub use prefix::{decode, decode_member_model_id, encode, encode_member_model_id, AppType, Decoded};
pub use preview::{aggregate_catalog_preview, codex_catalog_preview};

/// 模块版本标识。
pub const MODULE_VERSION: &str = "w6-b";
