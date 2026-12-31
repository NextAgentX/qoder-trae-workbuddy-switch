//! COMP-03 配置安全落盘事务 + COMP-09 真实分页拉取 + COMP-14 代理契约收口（Wave 4 · H4）。
//!
//! 本模块是 H4 轨道独占实现，依赖以下只读复用的既有模块（不修改它们的任何文件）：
//!
//! - `crate::modules::fusion_cli_dialects`（G1）：`WireProvider` / `FileFragment` /
//!   `FragmentBody` / `build_targets` 等方言投影结果。
//! - `crate::modules::fusion_cfg_env`（B）：写前形状预检、托管块字节保留、symlink 安全写、
//!   根目录逃逸校验。
//! - `crate::modules::fusion_provider_schema`（G2）：记录 ID 提取、游标解析、分页护栏配置。
//! - `crate::modules::fusion_proxy_hardening`（G4）：出站 SSRF 守卫策略与目标校验。
//!
//! 边界：本模块只提供纯逻辑 / 落盘事务 / async 分页拉取内核；Tauri command、server `/api`
//! 路由、前端 wrapper 与 demo 均由主 Agent 在 core API 交付后统一接线。

pub mod apply_txn;
pub mod file_plan;
pub mod golden_13;
pub mod http_pager;
pub mod proxy_contracts;

// ---- 公开 API 再导出 ----

pub use apply_txn::{
    apply_config_preview, apply_fragments_transaction, TxnFilePlan, TxnReport, TxnError,
};
pub use golden_13::{
    all_h4_clients, build_codex_catalog_entry, h4_sample_provider, CODEX_REASONING_LEVELS,
};
pub use http_pager::{
    fetch_models_paged, PageAuth, PageFetchError, PageFetchPolicy, PageFetchReport,
};
pub use proxy_contracts::{
    is_management_loopback_target, map_proxy_strategy_name, merge_aggregate_models,
    merge_aggregate_models_json, normalize_strategy_params, AggMember, AggregateReport,
    ServeEvent, ServeFsmError, ServeLifecycleFsm, ServeState,
};
