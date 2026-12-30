//! 应用/功能门控求值：对齐 cc-switch `src-tauri/src/scope.rs` 的判定口径。
//!
//! # 上游锚点（`scope.rs` c4c6674d）
//!
//! - `:118-126` 应用是否启用：首启未完成＝全部关；名单 `None`＝全部开；`Some`＝只开名单内。
//! - `:128-135` 功能是否开：黑名单 `None`＝全开；再叠加依赖规则（Stack 依赖 Routing）。
//! - `:137-151` 要求某功能对某应用可用：先看功能，再看应用。
//! - `:153-167` 首启引导：完成前不展示/不切换任何应用。
//! - `:1008-1013 / :1037-1042` 未知功能 ID 原样保留，不影响其它功能。

use super::model::{AppId, Feature};
use super::store::PersistedScopeState;

/// 门控拒绝原因码（对齐上游 `scope.rs:121-149`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GateReason {
    /// 首启引导未完成。
    InitialSetupPending,
    /// 应用未启用。
    AppNotEnabled,
    /// 功能未开启。
    FeatureNotEnabled,
    /// 至少选一个可见应用。
    ChooseOneApp,
}

impl GateReason {
    /// 错误码字符串（前端/日志口径，对齐上游 `scope.rs` 里的 code）。
    pub fn code(self) -> &'static str {
        match self {
            GateReason::InitialSetupPending => "apps.initial_setup_pending",
            GateReason::AppNotEnabled => "apps.not_enabled",
            GateReason::FeatureNotEnabled => "features.not_enabled",
            GateReason::ChooseOneApp => "apps.choose_one",
        }
    }
}

/// 门控错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateError {
    pub reason: GateReason,
    pub detail: String,
}

impl std::fmt::Display for GateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.reason.code(), self.detail)
    }
}

impl std::error::Error for GateError {}

fn gate_error(reason: GateReason, detail: impl Into<String>) -> GateError {
    GateError {
        reason,
        detail: detail.into(),
    }
}

/// 首启引导是否待完成（上游 `scope.rs:153-157`）。
pub fn awaits_initial_setup(state: &PersistedScopeState) -> bool {
    state.initial_setup_pending
}

/// 某应用是否启用（上游 `scope.rs:118-126`）。
pub fn app_enabled(state: &PersistedScopeState, app: &str) -> bool {
    if state.initial_setup_pending {
        return false;
    }
    match &state.managed_apps {
        None => true,
        Some(list) => list.iter().any(|a| a == app),
    }
}

/// 当前启用的应用；首启未完成返回空。
pub fn enabled_apps(state: &PersistedScopeState) -> Vec<&str> {
    if state.initial_setup_pending {
        return Vec::new();
    }
    match &state.managed_apps {
        Some(list) => list.iter().map(|s| s.as_str()).collect(),
        None => AppId::KNOWN.iter().map(|(id, _)| *id).collect(),
    }
}

/// 要求某应用启用，否则返回类型化错误。
pub fn require_enabled(state: &PersistedScopeState, app: &str) -> Result<(), GateError> {
    if state.initial_setup_pending {
        return Err(gate_error(
            GateReason::InitialSetupPending,
            "首启引导未完成，暂不可切换应用",
        ));
    }
    if !app_enabled(state, app) {
        return Err(gate_error(
            GateReason::AppNotEnabled,
            format!("应用 {app} 未启用"),
        ));
    }
    Ok(())
}

/// 功能自己的开关是否拨到「开」（不看依赖）。
pub fn feature_switched_on(state: &PersistedScopeState, feature: Feature) -> bool {
    match &state.disabled_features {
        None => true,
        Some(list) => !list.iter().any(|f| f == feature.as_str()),
    }
}

/// 功能是否开着：自己开着且依赖功能也开着（上游 `scope.rs:128-135`）。
pub fn feature_enabled(state: &PersistedScopeState, feature: Feature) -> bool {
    feature_switched_on(state, feature)
        && feature
            .depends_on()
            .iter()
            .all(|dep| feature_switched_on(state, *dep))
}

/// 功能对某应用是否可用：应用启用且功能开启（上游 `scope.rs:137-145`）。
pub fn feature_enabled_for(state: &PersistedScopeState, feature: Feature, app: &str) -> bool {
    app_enabled(state, app) && feature_enabled(state, feature)
}

/// 要求某功能开启。
pub fn require_feature(state: &PersistedScopeState, feature: Feature) -> Result<(), GateError> {
    if !feature_enabled(state, feature) {
        let (zh, en) = feature.names();
        return Err(gate_error(
            GateReason::FeatureNotEnabled,
            format!("{zh}（{en}）未开启"),
        ));
    }
    Ok(())
}

/// 要求某功能对某应用可用；先看功能，再看应用（上游 `scope.rs:148-151`）。
pub fn require_feature_for(
    state: &PersistedScopeState,
    feature: Feature,
    app: &str,
) -> Result<(), GateError> {
    require_feature(state, feature)?;
    require_enabled(state, app)
}

/// 把某应用加入/移出启用名单。返回是否发生变更。
///
/// 未知应用 id 不做合法性拒绝（保留既有名单项），由上游解析层在录入前校验。
///
/// 边界：上游 `apps.keep_one_enabled` 守卫还要求「剩余应用在侧栏可见」，依赖
/// `visible_apps` 偏好（CC-SCOPE 未纳入本轨道）；本层把「清空名单」归一为
/// `None`（＝全部启用），不抛 keep-one 错误，待可见性偏好接线后再补守卫。
pub fn set_app_managed(
    state: &mut PersistedScopeState,
    app: &str,
    managed: bool,
) -> Result<bool, GateError> {
    let list = state.managed_apps.get_or_insert_with(Vec::new);
    let exists = list.iter().any(|a| a == app);
    let changed = match managed {
        true => {
            if exists {
                false
            } else {
                list.push(app.to_string());
                true
            }
        }
        false => {
            if exists {
                list.retain(|a| a != app);
                true
            } else {
                false
            }
        }
    };

    // 名单回到「全部启用」的缺省口径：空表归一为 None。
    if list.is_empty() {
        state.managed_apps = None;
    }
    Ok(changed)
}

/// 把某功能加入/移出黑名单。返回是否发生变更。
///
/// 既有名单里的未知功能 ID 原样保留（上游 `:1008-1013`）。
pub fn set_feature_enabled(
    state: &mut PersistedScopeState,
    feature: Feature,
    enabled: bool,
) -> Result<bool, GateError> {
    let list = state.disabled_features.get_or_insert_with(Vec::new);
    let id = feature.as_str();
    let exists = list.iter().any(|f| f == id);
    let changed = match enabled {
        // 功能启用 → 移出黑名单；发生变更 = 原本在黑名单里。
        true => {
            list.retain(|f| f != id);
            exists
        }
        // 功能关闭 → 加入黑名单；发生变更 = 原本不在黑名单里。
        false => {
            if exists {
                false
            } else {
                list.push(id.to_string());
                true
            }
        }
    };
    if list.is_empty() {
        state.disabled_features = None;
    }
    Ok(changed)
}

/// 完成首启引导：写入应用名单与功能黑名单。
///
/// - 应用名单为空 → [`GateReason::ChooseOneApp`]；
/// - 应用覆盖全部已知应用 → 归一为 `None`（全部启用）；
/// - 黑名单覆盖全部已知功能 → 归一为 `None`（全部开启）。
pub fn apply_initial_setup(
    state: &mut PersistedScopeState,
    apps: &[String],
    disabled_features: &[String],
) -> Result<(), GateError> {
    if apps.is_empty() {
        return Err(gate_error(
            GateReason::ChooseOneApp,
            "首启引导至少选择一个应用",
        ));
    }
    let all_apps: Vec<&str> = AppId::KNOWN.iter().map(|(id, _)| *id).collect();
    state.managed_apps = if apps.iter().all(|a| all_apps.contains(&a.as_str())) {
        None
    } else {
        Some(apps.to_vec())
    };

    let all_features: Vec<&str> = Feature::ALL.iter().map(|f| f.as_str()).collect();
    state.disabled_features = if disabled_features
        .iter()
        .all(|f| all_features.contains(&f.as_str()))
    {
        None
    } else {
        Some(disabled_features.to_vec())
    };

    state.initial_setup_pending = false;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> PersistedScopeState {
        PersistedScopeState::default()
    }

    #[test]
    fn pending_blocks_all_apps() {
        let s = fresh();
        assert!(awaits_initial_setup(&s));
        assert!(!app_enabled(&s, "codex"));
        assert!(enabled_apps(&s).is_empty());
    }

    #[test]
    fn no_list_means_all_enabled() {
        let mut s = fresh();
        s.initial_setup_pending = false;
        assert!(app_enabled(&s, "codex"));
        assert!(app_enabled(&s, "workbuddy"));
        assert_eq!(enabled_apps(&s).len(), AppId::KNOWN.len());
    }

    #[test]
    fn listed_only_apps_enabled() {
        let mut s = fresh();
        s.initial_setup_pending = false;
        s.managed_apps = Some(vec!["codex".into()]);
        assert!(app_enabled(&s, "codex"));
        assert!(!app_enabled(&s, "claude"));
    }

    #[test]
    fn require_enabled_pending_error_code() {
        let s = fresh();
        let err = require_enabled(&s, "codex").unwrap_err();
        assert_eq!(err.reason, GateReason::InitialSetupPending);
        assert_eq!(err.reason.code(), "apps.initial_setup_pending");
    }

    #[test]
    fn require_enabled_disabled_app_error() {
        let mut s = fresh();
        s.initial_setup_pending = false;
        s.managed_apps = Some(vec!["codex".into()]);
        let err = require_enabled(&s, "claude").unwrap_err();
        assert_eq!(err.reason, GateReason::AppNotEnabled);
    }

    #[test]
    fn disabled_feature_treats_all_apps_disabled() {
        let mut s = fresh();
        s.initial_setup_pending = false;
        s.disabled_features = Some(vec!["mcp".into()]);
        assert!(!feature_enabled(&s, Feature::Mcp));
        assert!(!feature_enabled_for(&s, Feature::Mcp, "codex"));
    }

    #[test]
    fn stack_off_when_routing_off() {
        let mut s = fresh();
        s.initial_setup_pending = false;
        s.disabled_features = Some(vec!["routing".into()]);
        assert!(!feature_enabled(&s, Feature::Stack));
        assert!(feature_enabled(&s, Feature::Routing) == false);
        assert!(feature_enabled(&s, Feature::Mcp));
    }

    #[test]
    fn routing_off_does_not_disable_other_features() {
        let mut s = fresh();
        s.initial_setup_pending = false;
        s.disabled_features = Some(vec!["routing".into()]);
        assert!(feature_enabled(&s, Feature::Mcp));
        assert!(feature_enabled(&s, Feature::Skills));
    }

    #[test]
    fn set_feature_enabled_toggles_and_normalizes_empty() {
        let mut s = fresh();
        let changed = set_feature_enabled(&mut s, Feature::Stack, false).unwrap();
        assert!(changed);
        assert!(feature_enabled(&s, Feature::Stack) == false);
        let changed = set_feature_enabled(&mut s, Feature::Stack, true).unwrap();
        assert!(changed);
        assert!(s.disabled_features.is_none());
    }

    #[test]
    fn unknown_feature_ids_preserved() {
        let mut s = fresh();
        s.disabled_features = Some(vec!["future_x".into(), "mcp".into()]);
        set_feature_enabled(&mut s, Feature::Mcp, true).unwrap();
        let list = s.disabled_features.as_ref().unwrap();
        assert!(list.contains(&"future_x".to_string()));
    }

    #[test]
    fn set_app_managed_adds_and_removes() {
        let mut s = fresh();
        s.initial_setup_pending = false;
        let changed = set_app_managed(&mut s, "codex", true).unwrap();
        assert!(changed);
        assert!(app_enabled(&s, "codex"));
        let changed = set_app_managed(&mut s, "codex", false).unwrap();
        assert!(changed);
        assert!(s.managed_apps.is_none());
    }

    #[test]
    fn apply_initial_setup_all_selected_normalizes_none() {
        let mut s = fresh();
        let all: Vec<String> = AppId::KNOWN.iter().map(|(id, _)| id.to_string()).collect();
        apply_initial_setup(&mut s, &all, &[]).unwrap();
        assert!(s.managed_apps.is_none());
        assert!(s.disabled_features.is_none());
        assert!(!s.initial_setup_pending);
    }

    #[test]
    fn apply_initial_setup_empty_apps_rejected() {
        let mut s = fresh();
        let err = apply_initial_setup(&mut s, &[], &[]).unwrap_err();
        assert_eq!(err.reason, GateReason::ChooseOneApp);
    }

    #[test]
    fn require_feature_for_checks_feature_before_app() {
        let mut s = fresh();
        s.initial_setup_pending = false;
        s.managed_apps = Some(vec!["codex".into()]);
        // mcp 关着：先报功能未开，即使 claude 也未启用。
        s.disabled_features = Some(vec!["mcp".into()]);
        let err = require_feature_for(&mut s, Feature::Mcp, "claude").unwrap_err();
        assert_eq!(err.reason, GateReason::FeatureNotEnabled);
        // 功能开着、应用未启用：再报应用未启用。
        s.disabled_features = None;
        let err = require_feature_for(&mut s, Feature::Mcp, "claude").unwrap_err();
        assert_eq!(err.reason, GateReason::AppNotEnabled);
    }

    #[test]
    fn removing_last_listed_app_normalizes_to_none() {
        let mut s = fresh();
        s.initial_setup_pending = false;
        s.managed_apps = Some(vec!["codex".into()]);
        let changed = set_app_managed(&mut s, "codex", false).unwrap();
        assert!(changed);
        // 空名单归一为 None＝全部启用；keep-one-visible 守卫待可见性偏好接线。
        assert!(s.managed_apps.is_none());
        assert!(app_enabled(&s, "claude"));
    }
}
