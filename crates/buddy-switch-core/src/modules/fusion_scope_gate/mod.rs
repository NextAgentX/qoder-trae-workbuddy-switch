//! Wave 2 轨道 F1：双上游移植融合「作用域门控（fusion_scope_gate）」。
//!
//! # 职责
//!
//! - 作用域层级/作用域键、功能枚举、应用标识（[`model`]）；
//! - 单源设置 schema：类型、默认值、覆写权、别名、敏感标记（[`registry`]）；
//! - 优先级链求值、环境覆写、非法值逐层回退、脱敏快照、资源绑定（[`resolver`]）；
//! - 依赖/冲突/作用域守卫、依赖环检测、CAS 批量预检与脱敏审计（[`policy`]）；
//! - CAS 持久化、原子写入、损坏 fail-closed 备份（[`store`]）；
//! - 应用/功能门控求值，对齐 cc-switch `scope.rs` 口径（[`gate`]）。
//!
//! # 边界
//!
//! 本模块不接 Tauri command、不读前端、不直接写 `settings.json` 真实路径；
//! 持久化路径由装配层（后续轨道）通过 [`store::ScopeStore`] 注入。

pub mod gate;
pub mod model;
pub mod policy;
pub mod registry;
pub mod resolver;
pub mod store;

pub use gate::{
    app_enabled, awaits_initial_setup, enabled_apps, feature_enabled, feature_enabled_for,
    feature_switched_on, require_enabled, require_feature, require_feature_for,
    set_app_managed, set_feature_enabled, apply_initial_setup, GateError, GateReason,
};
pub use model::{
    AppId, Feature, ScopeKey, ScopeLevel, ScopeParseError, UnknownApp, UnknownFeature,
};
pub use policy::{
    builtin_rules, detect_dependency_cycle, evaluate_gates, plan_changes, Change, ChangePlan,
    GateEvaluation, GateRule, GateState, PolicyError,
};
pub use registry::{builtin_registry, Registry, RegistryError, SettingSpec, ValueKind};
pub use resolver::{
    binding_active, redacted_snapshot, resolve, resolve_snapshot, OriginKind, ResolveContext,
    ResolveError, ResolvedValue,
};
pub use store::{PersistedScopeState, ScopeStore, StoreError};

#[cfg(test)]
mod golden_tests {
    use super::*;
    use serde_json::Value;
    use std::str::FromStr;

    const GOLDEN: &str = include_str!("golden_scope_gate.json");

    #[test]
    fn golden_features_match_model_all() {
        let json: Value = serde_json::from_str(GOLDEN).expect("golden JSON 合法");
        let golden: Vec<&str> = json["features"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let model: Vec<&str> = Feature::ALL.iter().map(|f| f.as_str()).collect();
        assert_eq!(golden, model);
        for id in &golden {
            assert!(Feature::from_str(id).is_ok());
        }
    }

    #[test]
    fn golden_apps_match_model_known() {
        let json: Value = serde_json::from_str(GOLDEN).expect("golden JSON 合法");
        let golden: Vec<&str> = json["apps"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        let model: Vec<&str> = AppId::KNOWN.iter().map(|(id, _)| *id).collect();
        assert_eq!(golden, model);
        for id in &golden {
            assert!(AppId::parse(id).is_ok());
        }
    }

    #[test]
    fn golden_ids_are_unique() {
        let json: Value = serde_json::from_str(GOLDEN).expect("golden JSON 合法");
        for field in ["features", "apps"] {
            let arr: Vec<&str> = json[field]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect();
            let mut sorted = arr.clone();
            sorted.sort();
            sorted.dedup();
            assert_eq!(arr.len(), sorted.len(), "{field} 存在重复 id");
        }
    }
}
