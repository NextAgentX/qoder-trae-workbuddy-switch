//! COMP-09 · 按 AppType 分治的专属 FieldSpec 表单 Schema 后端 + CC-PRV-11 模型列表分页拉取。
//!
//! ## 子模块
//!
//! - [`app_type`]：20 个 AppType 枚举（ID / 别名 / 功能表元数据），对齐 cc-switch 快照 `c4c6674d`。
//! - [`field_spec`]：FieldSpec / ProviderSchema 数据模型与共享字段预设。
//! - [`validation`]：字段值校验（URL / 头名 / 控制字符 / 枚举 / 范围 / 条目上限）与 secret 脱敏。
//! - [`registry`]：20 个 AppType 的 Schema 注册表与自检。
//! - [`paged_fetch`]：`PageSource` 抽象 + 游标 / 页号分页拉取器（防死循环、护栏、去重、错误脱敏）。
//! - [`error`]：统一类型化错误。
//!
//! ## 边界声明
//!
//! 本模块**只提供后端 Schema 生成、校验规则与分页拉取内核**；尚未挂载前端表单页面，
//! 也未接 HTTP 路由 / Tauri command。宿主接线点见目录内 `HANDOFF.md`。

pub mod app_type;
pub mod error;
pub mod field_spec;
pub mod paged_fetch;
pub mod registry;
pub mod validation;

pub use app_type::{AppSpecMeta, AppType};
pub use error::SchemaError;
pub use field_spec::{
    FieldCondition, FieldKind, FieldSpec, FieldValidation, ProviderSchema,
};
pub use paged_fetch::{
    FetchError, FetchOutcome, InMemorySource, PageRequest, PageResult, PageSource, Pager,
    PagerConfig, SqliteTableSource, StopReason,
};
pub use registry::{all_schemas, build_schema, describe_all, describe, schema_for, schema_for_str};
pub use validation::{
    condition_matches, has_control_chars, is_valid_header_name, is_valid_url, redact_secret,
    schema_secret_defaults_safe, validate_field, validate_provider_schema, FieldIssue,
};

/// serde `skip_serializing_if` 谓词：跳过 `false` 值。
pub(crate) fn is_false(b: &bool) -> bool {
    !*b
}
