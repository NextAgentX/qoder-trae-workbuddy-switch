//! 功能依赖/冲突/作用域守卫、依赖环检测、批量变更预检（CAS + 幂等 + 脱敏审计）。
//!
//! # 上游口径
//!
//! - cc-switch `src-tauri/src/scope.rs:103-106`：聚合（Stack）依赖路由（Routing）；
//!   路由关着时聚合一定关着。
//! - Magpie `internal/settings/settings.go`：并发写序列化；预检阶段一次性收集全部错误，
//!   任一项非法则整批拒绝；秘密字段不回明文（`settings_mcp.go:83`）。

use std::collections::BTreeMap;

use serde_json::Value;

use super::model::{ScopeKey, ScopeLevel};
use super::registry::Registry;
use super::resolver::normalize;

/// 功能门控规则。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateRule {
    pub feature: String,
    /// 必须同时开启的功能。
    pub depends_on: Vec<String>,
    /// 必须关闭的冲突功能。
    pub conflicts_with: Vec<String>,
    /// 要求的最低作用域层级；不满足则禁用。
    pub requires_scope: Option<ScopeLevel>,
}

/// 求值结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateState {
    Enabled,
    Disabled {
        reason_code: &'static str,
        reason_detail: String,
    },
}

/// 单个功能的门控结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateEvaluation {
    pub feature: String,
    pub state: GateState,
}

/// 策略预检错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyError {
    UnknownKey(String),
    Validation { key: String, reason: String },
    NotOverridable { key: String, scope: String },
    PrecheckFailed { errors: Vec<String> },
}

impl std::fmt::Display for PolicyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PolicyError::UnknownKey(k) => write!(f, "未登记的设置键 `{k}`"),
            PolicyError::Validation { key, reason } => {
                write!(f, "`{key}` 取值非法：{reason}")
            }
            PolicyError::NotOverridable { key, scope } => {
                write!(f, "`{key}` 不允许在 {scope} 作用域覆写")
            }
            PolicyError::PrecheckFailed { errors } => {
                write!(f, "批量预检失败（{} 项）：{}", errors.len(), errors.join("; "))
            }
        }
    }
}

impl std::error::Error for PolicyError {}

/// 内置规则：Stack 依赖 Routing（上游 `scope.rs:103-106`）。
pub fn builtin_rules() -> Vec<GateRule> {
    vec![GateRule {
        feature: "stack".to_string(),
        depends_on: vec!["routing".to_string()],
        conflicts_with: vec![],
        requires_scope: None,
    }]
}

/// 求一组功能在当前开关/作用域下的门控结论。
pub fn evaluate_gates(
    flags: &BTreeMap<String, bool>,
    rules: &[GateRule],
    active_scope: Option<ScopeLevel>,
) -> Result<Vec<GateEvaluation>, PolicyError> {
    rules
        .iter()
        .map(|rule| {
            let on = flags.get(&rule.feature).copied().unwrap_or(false);
            let state = if !on {
                GateState::Disabled {
                    reason_code: "feature_switched_off",
                    reason_detail: format!("功能 {} 开关为关", rule.feature),
                }
            } else if let Some(missing) = rule
                .depends_on
                .iter()
                .find(|d| !flags.get(*d).copied().unwrap_or(false))
            {
                GateState::Disabled {
                    reason_code: "dep_disabled",
                    reason_detail: format!("{} 依赖的 {} 未开启", rule.feature, missing),
                }
            } else if let Some(conflict) = rule
                .conflicts_with
                .iter()
                .find(|c| flags.get(*c).copied().unwrap_or(false))
            {
                GateState::Disabled {
                    reason_code: "conflict_active",
                    reason_detail: format!("{} 与开启中的 {} 冲突", rule.feature, conflict),
                }
            } else if let Some(required) = rule.requires_scope {
                match active_scope {
                    Some(level) if level >= required => GateState::Enabled,
                    _ => GateState::Disabled {
                        reason_code: "scope_insufficient",
                        reason_detail: format!("{} 要求至少 {} 作用域", rule.feature, required.as_str()),
                    },
                }
            } else {
                GateState::Enabled
            };
            Ok(GateEvaluation {
                feature: rule.feature.clone(),
                state,
            })
        })
        .collect()
}

/// 依赖环检测：返回环上的功能 id 路径（含重复的起点），无环返回 `None`。
pub fn detect_dependency_cycle(rules: &[GateRule]) -> Option<Vec<String>> {
    let mut graph: BTreeMap<&str, &[String]> = BTreeMap::new();
    for rule in rules {
        graph.insert(rule.feature.as_str(), rule.depends_on.as_slice());
    }

    let mut color: BTreeMap<&str, u8> = BTreeMap::new(); // 0 white, 1 gray, 2 black
    let mut stack: Vec<&str> = Vec::new();

    fn dfs<'a>(
        node: &'a str,
        graph: &'a BTreeMap<&'a str, &'a [String]>,
        color: &mut BTreeMap<&'a str, u8>,
        stack: &mut Vec<&'a str>,
    ) -> Option<Vec<String>> {
        color.insert(node, 1);
        stack.push(node);
        for dep in graph.get(node).copied().unwrap_or(&[]) {
            match color.get(dep.as_str()).copied().unwrap_or(0) {
                1 => {
                    let mut cycle = stack.clone();
                    cycle.push(dep.as_str());
                    return Some(cycle.into_iter().map(|s| s.to_string()).collect());
                }
                0 => {
                    if let Some(cyc) = dfs(dep.as_str(), graph, color, stack) {
                        return Some(cyc);
                    }
                }
                _ => {}
            }
        }
        stack.pop();
        color.insert(node, 2);
        None
    }

    for node in graph.keys() {
        if color.get(node).copied().unwrap_or(0) == 0 {
            if let Some(cyc) = dfs(node, &graph, &mut color, &mut stack) {
                return Some(cyc);
            }
        }
    }
    None
}

/// 单条变更请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub key: String,
    pub scope: ScopeKey,
    pub value: Value,
}

/// 预检通过后的单条计划项（前后值已归一；秘密项已脱敏）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedChange {
    pub key: String,
    pub scope: ScopeKey,
    pub before: Option<Value>,
    pub after: Value,
    pub secret: bool,
    pub effective: bool,
}

/// 批量变更计划。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangePlan {
    pub expected_revision: u64,
    pub next_revision: u64,
    pub changes: Vec<PlannedChange>,
    pub audit: String,
}

/// 批量预检：一次性收集全部错误；任一非法则整批拒绝，不产生半成品。
///
/// `current` 为当前已存值（作用域 → 键 → 值）；`expected_revision` 用于 CAS 比对。
pub fn plan_changes(
    registry: &Registry,
    current: &BTreeMap<ScopeKey, BTreeMap<String, Value>>,
    changes: Vec<Change>,
    expected_revision: u64,
) -> Result<ChangePlan, PolicyError> {
    let mut errors: Vec<String> = Vec::new();
    let mut planned: Vec<PlannedChange> = Vec::new();

    for change in &changes {
        let Some(spec) = registry.get(&change.key) else {
            errors.push(PolicyError::UnknownKey(change.key.clone()).to_string());
            continue;
        };
        let canonical = registry.resolve_key(&change.key).unwrap().to_string();

        if !spec.overridable && change.scope.level > ScopeLevel::Device {
            errors.push(
                PolicyError::NotOverridable {
                    key: canonical.clone(),
                    scope: change.scope.to_string(),
                }
                .to_string(),
            );
            continue;
        }

        let normalized = match normalize(&spec.kind, &change.value) {
            Ok(v) => v,
            Err(reason) => {
                errors.push(PolicyError::Validation {
                    key: canonical.clone(),
                    reason,
                }
                .to_string());
                continue;
            }
        };

        let before = current
            .get(&change.scope)
            .and_then(|m| m.get(&canonical))
            .cloned();
        let effective = before.as_ref() != Some(&normalized);

        planned.push(PlannedChange {
            key: canonical,
            scope: change.scope.clone(),
            before,
            after: normalized,
            secret: spec.is_secret,
            effective,
        });
    }

    if !errors.is_empty() {
        return Err(PolicyError::PrecheckFailed { errors });
    }

    let has_effective = planned.iter().any(|p| p.effective);
    let next_revision = if has_effective {
        expected_revision + 1
    } else {
        expected_revision
    };

    let audit = build_audit(&planned);

    Ok(ChangePlan {
        expected_revision,
        next_revision,
        changes: planned,
        audit,
    })
}

fn mask(secret: bool, value: &Value) -> String {
    if secret {
        "***".to_string()
    } else {
        value.to_string()
    }
}

fn build_audit(planned: &[PlannedChange]) -> String {
    planned
        .iter()
        .map(|p| {
            let before = p
                .before
                .as_ref()
                .map(|b| mask(p.secret, b))
                .unwrap_or_else(|| "<none>".to_string());
            let after = mask(p.secret, &p.after);
            format!("{} @ {}: {} -> {}", p.key, p.scope.to_string(), before, after)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fusion_scope_gate::registry::Registry;

    fn reg() -> Registry {
        let mut r = Registry::new(1);
        let specs = [
            super::super::registry::SettingSpec {
                key: "feature_x".into(),
                kind: super::super::registry::ValueKind::Bool,
                default: serde_json::json!(false),
                domain: "feature".into(),
                overridable: true,
                aliases: vec![],
                schema_version: 1,
                is_secret: false,
                description: String::new(),
            },
            super::super::registry::SettingSpec {
                key: "secret_token".into(),
                kind: super::super::registry::ValueKind::StringList,
                default: serde_json::json!([]),
                domain: "privacy".into(),
                overridable: false,
                aliases: vec![],
                schema_version: 1,
                is_secret: true,
                description: String::new(),
            },
        ];
        for s in specs {
            r.register(s).unwrap();
        }
        r
    }

    #[test]
    fn enabled_when_flag_on_and_deps_on() {
        let mut flags = BTreeMap::new();
        flags.insert("routing".to_string(), true);
        flags.insert("stack".to_string(), true);
        let eval = evaluate_gates(&flags, &builtin_rules(), None).unwrap();
        let stack = eval.iter().find(|e| e.feature == "stack").unwrap();
        assert_eq!(stack.state, GateState::Enabled);
    }

    #[test]
    fn stack_disabled_when_routing_off() {
        let mut flags = BTreeMap::new();
        flags.insert("routing".to_string(), false);
        flags.insert("stack".to_string(), true);
        let eval = evaluate_gates(&flags, &builtin_rules(), None).unwrap();
        let stack = eval.iter().find(|e| e.feature == "stack").unwrap();
        assert!(matches!(stack.state, GateState::Disabled { reason_code: "dep_disabled", .. }));
    }

    #[test]
    fn conflict_disables() {
        let rules = vec![GateRule {
            feature: "a".into(),
            depends_on: vec![],
            conflicts_with: vec!["b".into()],
            requires_scope: None,
        }];
        let mut flags = BTreeMap::new();
        flags.insert("a".into(), true);
        flags.insert("b".into(), true);
        let eval = evaluate_gates(&flags, &rules, None).unwrap();
        assert!(matches!(
            eval[0].state,
            GateState::Disabled { reason_code: "conflict_active", .. }
        ));
    }

    #[test]
    fn insufficient_scope_disables() {
        let rules = vec![GateRule {
            feature: "a".into(),
            depends_on: vec![],
            conflicts_with: vec![],
            requires_scope: Some(ScopeLevel::App),
        }];
        let mut flags = BTreeMap::new();
        flags.insert("a".into(), true);
        let eval = evaluate_gates(&flags, &rules, Some(ScopeLevel::Device)).unwrap();
        assert!(matches!(
            eval[0].state,
            GateState::Disabled { reason_code: "scope_insufficient", .. }
        ));
        let eval2 = evaluate_gates(&flags, &rules, Some(ScopeLevel::App)).unwrap();
        assert_eq!(eval2[0].state, GateState::Enabled);
    }

    #[test]
    fn cycle_detected_a_b_a() {
        let rules = vec![
            GateRule {
                feature: "a".into(),
                depends_on: vec!["b".into()],
                conflicts_with: vec![],
                requires_scope: None,
            },
            GateRule {
                feature: "b".into(),
                depends_on: vec!["a".into()],
                conflicts_with: vec![],
                requires_scope: None,
            },
        ];
        let cyc = detect_dependency_cycle(&rules).unwrap();
        assert!(cyc.contains(&"a".to_string()));
        assert!(cyc.contains(&"b".to_string()));
    }

    #[test]
    fn acyclic_has_no_cycle() {
        let rules = vec![
            GateRule {
                feature: "stack".into(),
                depends_on: vec!["routing".into()],
                conflicts_with: vec![],
                requires_scope: None,
            },
            GateRule {
                feature: "routing".into(),
                depends_on: vec![],
                conflicts_with: vec![],
                requires_scope: None,
            },
        ];
        assert!(detect_dependency_cycle(&rules).is_none());
    }

    #[test]
    fn valid_plan_bumps_revision() {
        let r = reg();
        let current = BTreeMap::new();
        let changes = vec![Change {
            key: "feature_x".into(),
            scope: ScopeKey::device(),
            value: serde_json::json!(true),
        }];
        let plan = plan_changes(&r, &current, changes, 7).unwrap();
        assert_eq!(plan.expected_revision, 7);
        assert_eq!(plan.next_revision, 8);
        assert!(plan.changes[0].effective);
    }

    #[test]
    fn invalid_batch_collects_all_errors_and_rejects() {
        let r = reg();
        let current = BTreeMap::new();
        let changes = vec![
            Change {
                key: "missing".into(),
                scope: ScopeKey::device(),
                value: serde_json::json!(1),
            },
            Change {
                key: "feature_x".into(),
                scope: ScopeKey::device(),
                value: serde_json::json!("not-a-bool"),
            },
        ];
        let err = plan_changes(&r, &current, changes, 0).unwrap_err();
        match err {
            PolicyError::PrecheckFailed { errors } => assert_eq!(errors.len(), 2),
            other => panic!("expected precheck failed, got {other:?}"),
        }
    }

    #[test]
    fn secret_change_masked_in_audit() {
        let r = reg();
        let current = BTreeMap::new();
        let changes = vec![Change {
            key: "secret_token".into(),
            scope: ScopeKey::device(),
            value: serde_json::json!(["sk-secret-123"]),
        }];
        let plan = plan_changes(&r, &current, changes, 0).unwrap();
        assert!(plan.audit.contains("***"));
        assert!(!plan.audit.contains("sk-secret-123"));
    }

    #[test]
    fn idempotent_plan_keeps_revision() {
        let r = reg();
        let mut current: BTreeMap<ScopeKey, BTreeMap<String, Value>> = BTreeMap::new();
        current
            .entry(ScopeKey::device())
            .or_default()
            .insert("feature_x".into(), serde_json::json!(true));
        let changes = vec![Change {
            key: "feature_x".into(),
            scope: ScopeKey::device(),
            value: serde_json::json!(true),
        }];
        let plan = plan_changes(&r, &current, changes, 3).unwrap();
        assert!(!plan.changes[0].effective);
        assert_eq!(plan.next_revision, 3);
    }

    #[test]
    fn non_overridable_rejected_at_app_scope() {
        let r = reg();
        let current = BTreeMap::new();
        let changes = vec![Change {
            key: "secret_token".into(),
            scope: ScopeKey::app("codex"),
            value: serde_json::json!(["x"]),
        }];
        let err = plan_changes(&r, &current, changes, 0).unwrap_err();
        assert!(matches!(err, PolicyError::PrecheckFailed { .. }));
    }
}
