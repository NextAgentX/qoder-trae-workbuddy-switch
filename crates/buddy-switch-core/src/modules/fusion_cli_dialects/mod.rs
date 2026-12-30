//! COMP-03 · 双上游移植融合 Wave 3 轨道 G1：CC-CLI 13 条客户端接入方言尾款。
//!
//! 范围（只做专属字段映射 / 目标文件位置 / 还原规则，不重复底层 config_io 引擎）：
//!
//! | 编号 | 客户端 | 方言要点 |
//! |:--|:--|:--|
//! | CC-CLI-01 | claude | `settings.json` 顶层 `env` 托管；MCP 段只读；官方 OAuth 凭据保留 |
//! | CC-CLI-03 | codex | `config.toml` `[model_providers.<id>]` 原位 upsert；auth.json 凭据策略独立；模型目录逐字镜像 |
//! | CC-CLI-04 | gemini | `.env` 标记块 + `settings.json` 根级双文件联动 |
//! | CC-CLI-09 | pi | `models.json` `providers.<id>` 累加；usageScript / thinking 元数据；auth.json 只读 |
//! | CC-CLI-10 | mcode | `config.yaml` `custom_provider.<id>` 结构化 YAML 合并 |
//! | CC-CLI-11 | kimi | `config.toml` `[providers.<id>]`；credentials 快照独立保留 |
//! | CC-CLI-12 | dsh | 四 profile `cordis.patch.yml` + refs + `.env` 联动；legacy 清理由调用方显式触发 |
//! | CC-CLI-13 | agy | 只写 `config/config.json` 顶层 `gateway`/`models`；`antigravity-cli/settings.json` 只读 |
//! | CC-CLI-14 | omp | `models.yml`/`config.yml`/`mcp.json` 多文件联动；provider 条目对齐 omp v18.12 schema |
//! | CC-CLI-15 | copilot | 混合语义：官方登录卡启动式不写盘；BYOK 累加 providers.json；settings 仅模型/env |
//! | CC-CLI-17 | codebuddy | `models.json` 严格 JSON；全局登录独立文件；目录可 override |
//! | CC-CLI-18 | zcode | `v2/provider_config.json` 个人规则层；会话 sqlite 只读 |
//! | CC-CLI-19 | qoder | BYOK provider 累加进所选版本 `settings.json` `providers`；其余用户字段保留 |
//!
//! 复用 `super::fusion_cfg_env`：`precheck_document`（fail-closed 预检）、`splice_managed_block`
//! （块外字节保留）、`atomic_write_preserving_symlink`（symlink 安全写入）。本模块不引入 `regex`，
//! 不使用 chrono 的 serde feature；敏感值不进入错误消息。

pub mod copilot;
pub mod error;
pub mod model;
pub mod ports;
pub mod projection;
pub mod qoder;

pub use copilot::{CopilotCard, CopilotPlan, BYOK_ENV_KEYS};
pub use error::DialectError;
pub use model::{
    all_specs, resolve_dir, resolve_file, spec_for, DialectFile, DialectSpec, EnvLookup, FileRole,
    REGISTRY, UsageScript, WireModel, WireProvider, WritePolicy,
};
pub use projection::{build_targets, FileFragment, FragmentBody};
pub use qoder::{QoderEdition, edition_from_str};
