//! FP-14 覆写合并引擎：Merge Patch / 严格模式 / 锁定键 / 继承环检测 / 脱敏审计 + 反打补丁。
//!
//! ## 上游锚点
//!
//! - RFC 7396 JSON Merge Patch：`null` 删键、对象递归合并（RecursivePatch 模式）。
//! - cc-switch `services/profile.rs:150-182` `merge_scope_from` / `scope_captured`：
//!   跨 scope 合并只取目标槽位；`None`=未拍过不动，`Some(空)`=拍到空集清空。
//! - cc-switch `services/profile.rs:428-477` `plan_toggles`：最小 diff，悬空 id 跳过。
//! - Magpie `internal/profile/profile.go:303-356` `ApplyFields`：只写与当前不同的值；
//!   `agent.go:177-182` `Own` 用户自有字段不被覆写（本层落到受保护键规则）。
//! - Magpie `agent.go:165-168` `Follows` 跟随键：保存/恢复保持跟随联动，不固化死值。

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::Value;

use super::error::ProfileError;
use super::model::{
    ArrayStrategy, MergeMode, MAX_EXTENDS_DEPTH, ValueKind, WorkspaceProfile, canonical_json,
    sha256_hex,
};

/// 单条参与合并的覆写层（按切片顺序，先低优先级、后高优先级）。
#[derive(Debug, Clone, Serialize)]
pub struct ScopedOverlay {
    /// 来源 Profile id（审计记录用）。
    pub source: String,
    pub mode: MergeMode,
    pub array: ArrayStrategy,
    /// 覆写补丁（JSON 对象）。
    pub patch: Value,
    /// 本层写入后锁定的路径（后续层不可再覆写）。
    pub locks: Vec<String>,
}

/// 受保护键规则。
#[derive(Debug, Clone, Serialize)]
pub struct OverlayPolicy {
    /// 显式受保护路径（点分隔，精确匹配）。
    pub protected_paths: Vec<String>,
    /// 视为密钥的路径段后缀（命中即受保护，审计不落明文）。
    pub secret_hints: Vec<String>,
}

impl Default for OverlayPolicy {
    fn default() -> Self {
        Self {
            protected_paths: Vec::new(),
            secret_hints: vec![
                "token".into(),
                "secret".into(),
                "password".into(),
                "passwd".into(),
                "api_key".into(),
                "apikey".into(),
                "authorization".into(),
                "credential".into(),
                "private_key".into(),
                "access_key".into(),
                "secret_key".into(),
            ],
        }
    }
}

/// 一条被变更的键路径（审计脱敏：只记类型，不记值）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeEntry {
    pub path: String,
    pub source: String,
    pub old_kind: ValueKind,
    pub new_kind: ValueKind,
}

/// 一条被删除的键路径。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedEntry {
    pub path: String,
    pub source: String,
}

/// 反打补丁操作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevertOp {
    /// 把路径还原为旧值。
    Set { path: String, value: Value },
    /// 删除路径。
    Delete { path: String },
}

/// 反打补丁：对合并结果再打此补丁可回到基底；带结果哈希防 TOCTOU 覆盖他人新改动。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevertPatch {
    pub base_hash: String,
    pub result_hash: String,
    pub ops: Vec<RevertOp>,
}

/// 一次合并的完整报告。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeReport {
    pub changes: Vec<ChangeEntry>,
    pub removed: Vec<RemovedEntry>,
    /// 被受保护规则跳过的路径（路径, 来源）。
    pub skipped_protected: Vec<(String, String)>,
    /// 本次合并锁定的路径。
    pub locked: Vec<String>,
    pub revert: RevertPatch,
    pub base_hash: String,
    pub result_hash: String,
}

impl OverlayPolicy {
    /// 判断路径是否属于受保护 / 密钥类。
    pub fn is_protected(&self, path: &str) -> bool {
        if self.protected_paths.iter().any(|p| p == path) {
            return true;
        }
        let segment = path.rsplit('.').next().unwrap_or(path);
        self.secret_hints.iter().any(|hint| {
            segment.eq_ignore_ascii_case(hint) || segment.to_ascii_lowercase().ends_with(hint)
        })
    }
}

/// 合并入口：把 `overlays` 按顺序叠到 `base` 上，只返回报告。
///
/// 切片顺序即优先级：先出现的层为低优先级，后出现的为高优先级。
pub fn apply_overlays(
    base: &Value,
    overlays: &[ScopedOverlay],
    policy: &OverlayPolicy,
) -> Result<MergeReport, ProfileError> {
    let (_, report) = apply_overlays_result(base, overlays, policy)?;
    Ok(report)
}

/// 合并入口：返回合并结果与报告（测试 / 上层编排需要结果时使用）。
pub fn apply_overlays_result(
    base: &Value,
    overlays: &[ScopedOverlay],
    policy: &OverlayPolicy,
) -> Result<(Value, MergeReport), ProfileError> {
    let mut result = base.clone();
    let mut changes: Vec<ChangeEntry> = Vec::new();
    let mut removed: Vec<RemovedEntry> = Vec::new();
    let mut skipped: Vec<(String, String)> = Vec::new();
    let mut locked: BTreeSet<String> = BTreeSet::new();

    let base_hash = sha256_hex(&canonical_json(base));

    for overlay in overlays {
        if !overlay.patch.is_object() {
            return Err(ProfileError::InvalidInput(format!(
                "overlay '{}' 的 patch 必须是 JSON 对象",
                overlay.source
            )));
        }
        result = merge_object(
            &result,
            &overlay.patch,
            "",
            overlay,
            policy,
            &mut locked,
            &mut changes,
            &mut removed,
            &mut skipped,
        )?;
        for lock in &overlay.locks {
            locked.insert(lock.clone());
        }
    }

    let result_hash = sha256_hex(&canonical_json(&result));
    let revert = build_revert(base, &result, &base_hash, &result_hash);

    let report = MergeReport {
        changes,
        removed,
        skipped_protected: skipped,
        locked: locked.into_iter().collect(),
        revert,
        base_hash,
        result_hash,
    };
    Ok((result, report))
}

#[allow(clippy::too_many_arguments)]
fn merge_object(
    base: &Value,
    patch: &Value,
    path: &str,
    overlay: &ScopedOverlay,
    policy: &OverlayPolicy,
    locked: &mut BTreeSet<String>,
    changes: &mut Vec<ChangeEntry>,
    removed: &mut Vec<RemovedEntry>,
    skipped: &mut Vec<(String, String)>,
) -> Result<Value, ProfileError> {
    // 删键：补丁显式给 null。
    if patch.is_null() {
        if !base.is_null() {
            removed.push(RemovedEntry {
                path: path.to_string(),
                source: overlay.source.clone(),
            });
        }
        return Ok(Value::Null);
    }

    // 受保护 / 已锁定键：低优先级覆写一律跳过，原值保留。
    if locked.contains(path) || policy.is_protected(path) {
        skipped.push((path.to_string(), overlay.source.clone()));
        return Ok(base.clone());
    }

    match (base, patch) {
        (Value::Object(base_map), Value::Object(patch_map)) => match overlay.mode {
            MergeMode::RecursivePatch => {
                let mut out = base_map.clone();
                for (key, pval) in patch_map {
                    let child_path = child_path(path, key);
                    let bval = out.get(key).cloned().unwrap_or(Value::Null);
                    let merged = merge_object(
                        &bval,
                        pval,
                        &child_path,
                        overlay,
                        policy,
                        locked,
                        changes,
                        removed,
                        skipped,
                    )?;
                    if merged.is_null() {
                        out.remove(key);
                    } else {
                        out.insert(key.clone(), merged);
                    }
                }
                Ok(Value::Object(out))
            }
            MergeMode::StrictOverride => {
                // 严格覆写：同名基底对象被补丁对象整体替换（不递归补全基底独有键）；
                // 本层未提供的基底键保留；受保护 / 锁定键原样保留。
                let mut out = base_map.clone();
                for (key, pval) in patch_map {
                    let child_path = child_path(path, key);
                    let bval = out.get(key).cloned().unwrap_or(Value::Null);
                    if policy.is_protected(&child_path) || locked.contains(&child_path) {
                        skipped.push((child_path.clone(), overlay.source.clone()));
                        continue;
                    }
                    if bval != *pval {
                        record_change(path, overlay.source.as_str(), &bval, pval, changes);
                    }
                    out.insert(key.clone(), pval.clone());
                }
                Ok(Value::Object(out))
            }
        },
        (Value::Array(base_arr), Value::Array(patch_arr)) => match &overlay.array {
            ArrayStrategy::Replace => {
                record_change(path, overlay.source.as_str(), base, patch, changes);
                Ok(Value::Array(patch_arr.clone()))
            }
            ArrayStrategy::MergeByKey { key } => Ok(Value::Array(merge_by_key(
                base_arr, patch_arr, key, path, overlay.source.as_str(), changes,
            )?)),
        },
        _ => {
            if base != patch {
                record_change(path, overlay.source.as_str(), base, patch, changes);
            }
            Ok(patch.clone())
        }
    }
}

fn record_change(
    path: &str,
    source: &str,
    old: &Value,
    new: &Value,
    changes: &mut Vec<ChangeEntry>,
) {
    changes.push(ChangeEntry {
        path: path.to_string(),
        source: source.to_string(),
        old_kind: ValueKind::from_value(old),
        new_kind: ValueKind::from_value(new),
    });
}

fn merge_by_key(
    base: &[Value],
    patch: &[Value],
    key: &str,
    path: &str,
    source: &str,
    changes: &mut Vec<ChangeEntry>,
) -> Result<Vec<Value>, ProfileError> {
    let mut index: BTreeMap<String, Value> = BTreeMap::new();
    let mut order: Vec<String> = Vec::new();
    for entry in base {
        if let Some(obj) = entry.as_object() {
            if let Some(Value::String(k)) = obj.get(key) {
                let k = k.as_str().to_string();
                index.insert(k.clone(), entry.clone());
                order.push(k);
            }
        }
    }
    for entry in patch {
        match entry.as_object() {
            Some(obj) => {
                let k = obj
                    .get(key)
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if k.is_empty() {
                    return Err(ProfileError::InvalidInput(format!(
                        "数组主键 {key} 取值为空（路径 {path}）"
                    )));
                }
                if index.contains_key(&k) {
                    record_change(path, source, &index[&k], entry, changes);
                }
                index.insert(k, entry.clone());
            }
            None => {
                if !base.contains(entry) {
                    record_change(path, source, &Value::Null, entry, changes);
                }
                index.insert(format!("__nonobj__{}", index.len()), entry.clone());
            }
        }
    }
    let mut out: Vec<Value> = Vec::new();
    for k in &order {
        if let Some(v) = index.get(k) {
            out.push(v.clone());
        }
    }
    for (k, v) in index.iter() {
        if !order.contains(k) {
            out.push(v.clone());
        }
    }
    Ok(out)
}

fn child_path(parent: &str, key: &str) -> String {
    if parent.is_empty() {
        key.to_string()
    } else {
        format!("{parent}.{key}")
    }
}

/// 由 base 与合并结果之差构造反打补丁。
fn build_revert(base: &Value, result: &Value, base_hash: &str, result_hash: &str) -> RevertPatch {
    let mut ops = Vec::new();
    collect_revert(base, result, "", &mut ops);
    RevertPatch {
        base_hash: base_hash.to_string(),
        result_hash: result_hash.to_string(),
        ops,
    }
}

fn collect_revert(base: &Value, result: &Value, path: &str, ops: &mut Vec<RevertOp>) {
    match (base, result) {
        (Value::Object(b), Value::Object(r)) => {
            for key in b.keys() {
                let child = child_path(path, key);
                let bv = &b[key];
                match r.get(key) {
                    // 结果中缺失：还原为基底旧值。
                    None => ops.push(RevertOp::Set {
                        path: child,
                        value: bv.clone(),
                    }),
                    Some(rv) => collect_revert(bv, rv, &child, ops),
                }
            }
            for key in r.keys() {
                // 结果新增：反打时删除。
                if !b.contains_key(key) {
                    ops.push(RevertOp::Delete {
                        path: child_path(path, key),
                    });
                }
            }
        }
        _ => {
            if base != result {
                ops.push(RevertOp::Set {
                    path: path.to_string(),
                    value: base.clone(),
                });
            }
        }
    }
}

/// 应用反打补丁前先做 TOCTOU 哈希校验：当前值必须仍是合并结果。
pub fn apply_revert_patch(
    current: &Value,
    revert: &RevertPatch,
) -> Result<Value, ProfileError> {
    let current_hash = sha256_hex(&canonical_json(current));
    if current_hash != revert.result_hash {
        return Err(ProfileError::HashMismatch {
            expected: revert.result_hash.clone(),
            actual: current_hash,
        });
    }
    let mut out = current.clone();
    for op in &revert.ops {
        match op {
            RevertOp::Set { path, value } => set_by_path(&mut out, path, value.clone())?,
            RevertOp::Delete { path } => delete_by_path(&mut out, path)?,
        }
    }
    Ok(out)
}

fn set_by_path(root: &mut Value, path: &str, value: Value) -> Result<(), ProfileError> {
    let segments: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return Err(ProfileError::InvalidInput("空路径".to_string()));
    }
    let mut cur = root;
    for seg in &segments[..segments.len() - 1] {
        if !cur.is_object() {
            return Err(ProfileError::InvalidInput(format!("路径 {path} 中间段不是对象")));
        }
        let map = cur.as_object_mut().unwrap();
        if !map.contains_key(*seg) {
            map.insert((*seg).to_string(), serde_json::Map::new().into());
        }
        cur = map.get_mut(*seg).unwrap();
    }
    match cur.as_object_mut() {
        Some(map) => {
            map.insert((*segments[segments.len() - 1]).to_string(), value);
        }
        None => return Err(ProfileError::InvalidInput(format!("路径 {path} 不是对象"))),
    }
    Ok(())
}

fn delete_by_path(root: &mut Value, path: &str) -> Result<(), ProfileError> {
    let segments: Vec<&str> = path.split('.').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return Ok(());
    }
    let mut cur = root;
    for seg in &segments[..segments.len() - 1] {
        let map = match cur.as_object_mut() {
            Some(m) => m,
            None => return Ok(()),
        };
        match map.get_mut(*seg) {
            Some(next) => cur = next,
            None => return Ok(()),
        }
    }
    if let Some(map) = cur.as_object_mut() {
        map.remove(segments[segments.len() - 1]);
    }
    Ok(())
}

/// 解析 `extends` 继承链：返回从 root 到祖先的有序序列；成环 / 超深报错。
///
/// `lookup` 返回某 id 对应的 Profile；`None` 视为链断（NotFound 由调用方在
/// 计划阶段统一校验）。
pub fn resolve_extends_chain<'a>(
    root_id: &str,
    lookup: &dyn Fn(&str) -> Option<&'a WorkspaceProfile>,
) -> Result<Vec<&'a WorkspaceProfile>, ProfileError> {
    let mut chain: Vec<&'a WorkspaceProfile> = Vec::new();
    let mut visited: BTreeSet<String> = BTreeSet::new();
    let mut current = Some(root_id.to_string());

    while let Some(id) = current {
        if !visited.insert(id.clone()) {
            return Err(ProfileError::CycleDetected {
                chain: chain_ids(&chain),
            });
        }
        let profile = lookup(&id)
            .ok_or_else(|| ProfileError::NotFound(format!("继承父 Profile {id}")))?;
        chain.push(profile);
        if chain.len() > MAX_EXTENDS_DEPTH {
            return Err(ProfileError::CycleDetected {
                chain: chain_ids(&chain),
            });
        }
        current = profile.extends.clone();
    }
    Ok(chain)
}

fn chain_ids(chain: &[&WorkspaceProfile]) -> Vec<String> {
    chain.iter().map(|p| p.id.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn overlay(source: &str, patch: Value, mode: MergeMode) -> ScopedOverlay {
        ScopedOverlay {
            source: source.to_string(),
            mode,
            array: ArrayStrategy::Replace,
            patch,
            locks: Vec::new(),
        }
    }

    fn merge(
        base: &Value,
        overlays: &[ScopedOverlay],
    ) -> (Value, MergeReport) {
        apply_overlays_result(base, overlays, &OverlayPolicy::default()).unwrap()
    }

    #[test]
    fn recursive_patch_null_deletes_key() {
        let base = json!({"a": 1, "b": {"c": 2, "d": 3}});
        let (result, report) = merge(
            &base,
            &[overlay("o1", json!({"b": {"c": null}}), MergeMode::RecursivePatch)],
        );
        assert_eq!(result, json!({"a": 1, "b": {"d": 3}}));
        assert!(report.removed.iter().any(|r| r.path == "b.c"));
        let restored = apply_revert_patch(&result, &report.revert).unwrap();
        assert_eq!(restored, base);
    }

    #[test]
    fn recursive_patch_deep_merges_objects() {
        let base = json!({"a": {"x": 1, "y": 2}, "keep": 3});
        let (result, _) = merge(
            &base,
            &[overlay("o1", json!({"a": {"y": 20, "z": 30}}), MergeMode::RecursivePatch)],
        );
        assert_eq!(
            result,
            json!({"a": {"x": 1, "y": 20, "z": 30}, "keep": 3})
        );
    }

    #[test]
    fn strict_override_replaces_object_wholesale() {
        let base = json!({"a": {"x": 1, "y": 2}, "keep": 3});
        let (result, _) = merge(
            &base,
            &[overlay("o1", json!({"a": {"z": 30}}), MergeMode::StrictOverride)],
        );
        assert_eq!(result, json!({"a": {"z": 30}, "keep": 3}));
    }

    #[test]
    fn array_replace_strategy() {
        let base = json!({"list": [1, 2, 3]});
        let (result, _) = merge(
            &base,
            &[overlay("o1", json!({"list": [9, 8]}), MergeMode::RecursivePatch)],
        );
        assert_eq!(result["list"], json!([9, 8]));
    }

    #[test]
    fn array_merge_by_key_updates_appends_keeps() {
        let base = json!({"list": [
            {"id": "a", "v": 1},
            {"id": "b", "v": 2}
        ]});
        let mut o = overlay(
            "o1",
            json!({"list": [{"id": "a", "v": 10}, {"id": "c", "v": 3}]}),
            MergeMode::RecursivePatch,
        );
        o.array = ArrayStrategy::MergeByKey { key: "id".into() };
        let (result, _) = merge(&base, &[o]);
        let list = result["list"].as_array().unwrap();
        assert_eq!(list.len(), 3);
        assert!(list.iter().any(|e| e["id"] == json!("b") && e["v"] == json!(2)));
        assert!(list.iter().any(|e| e["id"] == json!("a") && e["v"] == json!(10)));
        assert!(list.iter().any(|e| e["id"] == json!("c")));
    }

    #[test]
    fn secret_key_is_protected_and_not_in_changes_value() {
        let base = json!({"provider": "p1", "api_token": "plaintext-secret"});
        let (result, report) = merge(
            &base,
            &[overlay("o1", json!({"provider": "p2", "api_token": "leaked"}), MergeMode::RecursivePatch)],
        );
        assert_eq!(result["api_token"], json!("plaintext-secret"));
        assert_eq!(result["provider"], json!("p2"));
        assert!(report.skipped_protected.iter().any(|(p, s)| p == "api_token" && s == "o1"));
        for c in &report.changes {
            assert!(!format!("{c:?}").contains("plaintext-secret"));
        }
    }

    #[test]
    fn locked_path_resists_later_overlay() {
        let base = json!({"a": 1, "b": 2});
        let first = ScopedOverlay {
            source: "o1".into(),
            mode: MergeMode::RecursivePatch,
            array: ArrayStrategy::Replace,
            patch: json!({"a": 10}),
            locks: vec!["a".into()],
        };
        let second = overlay("o2", json!({"a": 99, "b": 20}), MergeMode::RecursivePatch);
        let (result, report) = merge(&base, &[first, second]);
        assert_eq!(result["a"], json!(10));
        assert_eq!(result["b"], json!(20));
        assert!(report.locked.contains(&"a".to_string()));
    }

    #[test]
    fn lower_priority_cannot_override_protected_explicit_path() {
        let policy = OverlayPolicy {
            protected_paths: vec!["credentials".into()],
            secret_hints: Vec::new(),
        };
        let base = json!({"credentials": {"k": "v"}});
        let (result, _) = apply_overlays_result(
            &base,
            &[overlay("o1", json!({"credentials": {"k": "changed"}}), MergeMode::StrictOverride)],
            &policy,
        )
        .unwrap();
        assert_eq!(result, base);
    }

    #[test]
    fn revert_patch_restores_base_and_hash_mismatch_blocks() {
        let base = json!({"a": 1, "b": {"c": 2}});
        let (result, report) = merge(
            &base,
            &[overlay("o1", json!({"b": {"c": 20}}), MergeMode::RecursivePatch)],
        );
        let restored = apply_revert_patch(&result, &report.revert).unwrap();
        assert_eq!(restored, base);
        let tampered = json!({"a": 1, "b": {"c": 999}});
        assert!(matches!(
            apply_revert_patch(&tampered, &report.revert),
            Err(ProfileError::HashMismatch { .. })
        ));
    }

    #[test]
    fn chain_cycle_is_detected() {
        let p = |id: &str, parent: Option<&str>| WorkspaceProfile {
            id: id.into(),
            name: id.into(),
            description: String::new(),
            tags: Vec::new(),
            workspace: None,
            patch: json!({}),
            refs: Default::default(),
            enabled: true,
            extends: parent.map(|s| s.into()),
            revision: 0,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        };
        let a = p("a", Some("b"));
        let b = p("b", Some("c"));
        let c = p("c", Some("a"));
        let lookup = |id: &str| match id {
            "a" => Some(&a),
            "b" => Some(&b),
            "c" => Some(&c),
            _ => None,
        };
        let err = resolve_extends_chain("a", &lookup).unwrap_err();
        assert!(matches!(err, ProfileError::CycleDetected { .. }));
    }

    #[test]
    fn chain_depth_limit_rejects_too_long() {
        let mut profiles: Vec<WorkspaceProfile> = Vec::new();
        for i in 0..=MAX_EXTENDS_DEPTH {
            let parent = if i == 0 { None } else { Some(format!("p{}", i - 1)) };
            profiles.push(WorkspaceProfile {
                id: format!("p{i}"),
                name: format!("p{i}"),
                description: String::new(),
                tags: Vec::new(),
                workspace: None,
                patch: json!({}),
                refs: Default::default(),
                enabled: true,
                extends: parent,
                revision: 0,
                created_at_unix_ms: 0,
                updated_at_unix_ms: 0,
            });
        }
        let lookup = |id: &str| profiles.iter().find(|p| p.id == id);
        let err = resolve_extends_chain("p16", &lookup).unwrap_err();
        assert!(matches!(err, ProfileError::CycleDetected { .. }));
    }

    #[test]
    fn linear_chain_resolves_root_to_ancestor() {
        let a = WorkspaceProfile {
            id: "a".into(),
            name: "a".into(),
            description: String::new(),
            tags: Vec::new(),
            workspace: None,
            patch: json!({}),
            refs: Default::default(),
            enabled: true,
            extends: Some("b".into()),
            revision: 0,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        };
        let b = WorkspaceProfile {
            id: "b".into(),
            name: "b".into(),
            description: String::new(),
            tags: Vec::new(),
            workspace: None,
            patch: json!({}),
            refs: Default::default(),
            enabled: true,
            extends: None,
            revision: 0,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        };
        let lookup = |id: &str| match id {
            "a" => Some(&a),
            "b" => Some(&b),
            _ => None,
        };
        let chain = resolve_extends_chain("a", &lookup).unwrap();
        assert_eq!(chain.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), vec!["a", "b"]);
    }

    #[test]
    fn non_object_patch_rejected() {
        let base = json!({});
        let err = apply_overlays(
            &base,
            &[overlay("o1", json!([1, 2]), MergeMode::RecursivePatch)],
            &OverlayPolicy::default(),
        )
        .unwrap_err();
        assert!(matches!(err, ProfileError::InvalidInput(_)));
    }

    #[test]
    fn change_entry_records_old_and_new_kind() {
        let base = json!({"n": 1});
        let (_, report) = merge(
            &base,
            &[overlay("o1", json!({"n": "text"}), MergeMode::RecursivePatch)],
        );
        let entry = report.changes.iter().find(|c| c.path == "n").unwrap();
        assert_eq!(entry.old_kind, ValueKind::Number);
        assert_eq!(entry.new_kind, ValueKind::String);
    }

    #[test]
    fn missing_chain_parent_is_not_found() {
        let lookup = |_id: &str| None;
        let err = resolve_extends_chain("ghost", &lookup).unwrap_err();
        assert!(matches!(err, ProfileError::NotFound(_)));
    }
}
