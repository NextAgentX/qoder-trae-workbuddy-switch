//! 双上游移植融合 · Wave 4 轨道 H5：fork 审计与循环引用防护 + 搜索/视觉替身与 HEIC 预检。
//!
//! 独占目录（其他 `fusion_*` 模块禁止写入）。依据固定 SHA 上游：
//! - Magpie `1161d7fa`：`third_party/` 5 个 Go fork、`internal/gateway/heic.go`、`search.go`、
//!   `middleware.go`、`plugins/search`；
//! - cc-switch `c4c6674d`：本轨道无直接移植面。
//!
//! 子模块：
//! - [`json_schema_safety`]：JSON Schema `$ref` 循环防护、有界解析与实例校验（COMP-07 验收 2）。
//! - [`yaml_merge`]：YAML 合并键 `<<` / 锚点别名有界展开（COMP-07 tasks 2 前半）。
//! - [`toast_router`]：toast 动作载荷路由与激活幂等状态机（COMP-07 tasks 2 剩余）。
//! - [`standins`]：HEIF 预检 / ownAsk 内部上下文与非重入槽 / 搜索替身编排（MG-05-06）。
//! - [`audit_records_check`]：5 份 fork-delta 审计 JSON 的自洽性校验。

pub mod audit_records_check;
pub mod json_schema_safety;
pub mod standins;
pub mod toast_router;
pub mod yaml_merge;

// 供 MainAgent 跨层接线的两个纯函数入口（签名见 HANDOFF）。
pub use json_schema_safety::schema_safety_check;
pub use yaml_merge::yaml_merge_expand_preview;
