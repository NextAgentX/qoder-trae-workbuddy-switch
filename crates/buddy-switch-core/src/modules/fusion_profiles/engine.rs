//! FP-14 激活事务状态机：四阶段原子切换 + 中断恢复。
//!
//! ## 上游锚点
//!
//! - cc-switch `commands/profile.rs:131` `PROFILE_LOCK`：写入口串行化；
//!   `:194-207` `apply_profile`：apply 后发事件 + 收尾。
//! - cc-switch `services/profile.rs:377-386`：切换前自动保存旧项目；
//!   `:395-400`：未拍过快照只标记 current 不改配置。
//! - Magpie `internal/profile/profile.go:280-296` `Apply`：先模型列表、再字段、
//!   最后 Library；遇首错即停。
//! - 状态机四阶段：`plan_switch`（校验）→ `begin_switch`（CAS + pre-switch 快照
//!   + 写 Applying）→ `commit_switch` / `rollback_switch`；`recover_interrupted`
//!   进程重启后幂等恢复。

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::error::ProfileError;
use super::model::{Scenario, WorkspaceProfile};
use super::persist::{read_json_failclosed, write_json_atomic};
use super::snapshot::SnapshotStore;

/// 激活事务 schema 版本。
pub const ACTIVE_SCHEMA_VERSION: u32 = 1;

/// 切换阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwitchPhase {
    /// 空闲：无进行中的切换。
    Idle,
    /// 切换进行中：pre-switch 快照已拍，目标状态正在落地。
    Applying,
    /// 切换已提交。
    Committed,
    /// 切换已回滚。
    RolledBack,
}

/// 进行中切换的待提交上下文。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingSwitch {
    pub target_profiles: Vec<String>,
    pub scenario_id: Option<String>,
    /// 切换前激活列表（回滚还原用）。
    pub prev_active: Vec<String>,
    pub expected_revision: u64,
    pub started_at_unix_ms: i64,
}

/// 持久化的激活 Profile 集合。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveProfileSet {
    pub schema_version: u32,
    pub active: Vec<String>,
    pub scenario_id: Option<String>,
    pub phase: SwitchPhase,
    pub revision: u64,
    pub pre_snapshot_id: Option<String>,
    pub pending: Option<PendingSwitch>,
    pub updated_at_unix_ms: i64,
}

impl Default for ActiveProfileSet {
    fn default() -> Self {
        Self {
            schema_version: ACTIVE_SCHEMA_VERSION,
            active: Vec::new(),
            scenario_id: None,
            phase: SwitchPhase::Idle,
            revision: 0,
            pre_snapshot_id: None,
            pending: None,
            updated_at_unix_ms: 0,
        }
    }
}

/// 计划阶段校验结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwitchPlan {
    pub target_profiles: Vec<String>,
    pub scenario_id: Option<String>,
}

/// 注册表抽象：计划阶段解析 Profile / 情景存在性与引用。
pub trait ProfileRegistry {
    fn get(&self, id: &str) -> Option<&WorkspaceProfile>;
    fn scenario(&self, id: &str) -> Option<&Scenario>;
}

/// 切换执行器：把目标 Profile 落到现场（故障注入点）。
pub trait SwitchExecutor {
    fn apply(&self, target: &[String]) -> Result<(), ProfileError>;
}

/// 中断恢复动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryAction {
    /// 无需恢复。
    NoOp,
    /// 回滚到 pre-switch 快照对应的激活列表。
    RolledBack,
    /// 清理了残留的残缺 Applying 上下文。
    ClearedPending,
}

/// 中断恢复结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryOutcome {
    pub action: RecoveryAction,
    pub revision: u64,
}

/// 计划阶段校验：互斥标签、继承环、引用存在性。
pub fn plan_switch(
    current: &ActiveProfileSet,
    target: &[String],
    scenario_id: Option<&str>,
    registry: &dyn ProfileRegistry,
) -> Result<SwitchPlan, ProfileError> {
    if target.is_empty() {
        return Err(ProfileError::InvalidInput("切换目标 Profile 列表为空".to_string()));
    }

    let mut tags: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for id in target {
        let profile = registry
            .get(id)
            .ok_or_else(|| ProfileError::NotFound(format!("Profile {id}")))?;
        // 继承链无环（深度上限在 resolver 内）。
        check_chain(id, registry)?;
        for tag in &profile.tags {
            if !seen.insert(tag.clone()) {
                tags.push(tag.clone());
            }
        }
    }

    let mut scenario: Option<&Scenario> = None;
    if let Some(sid) = scenario_id {
        let s = registry
            .scenario(sid)
            .ok_or_else(|| ProfileError::NotFound(format!("情景 {sid}")))?;
        for tag in &s.mutex_tags {
            if !seen.insert(tag.clone()) {
                tags.push(tag.clone());
            }
        }
        for pid in &s.profile_ids {
            if registry.get(pid).is_none() {
                return Err(ProfileError::ReferenceMissing {
                    path: format!("scenario/{sid}"),
                    id: pid.clone(),
                });
            }
        }
        scenario = Some(s);
    }

    if !tags.is_empty() {
        return Err(ProfileError::TagConflict { tags });
    }

    if let Some(s) = scenario {
        // 情景组合列表必须覆盖目标（目标即情景组合时一致）。
        if !s.profile_ids.is_empty() && target != s.profile_ids {
            return Err(ProfileError::InvalidInput(
                "目标 Profile 列表与情景组合不一致".to_string(),
            ));
        }
    }

    let _ = current;
    Ok(SwitchPlan {
        target_profiles: target.to_vec(),
        scenario_id: scenario_id.map(|s| s.to_string()),
    })
}

fn check_chain(root_id: &str, registry: &dyn ProfileRegistry) -> Result<(), ProfileError> {
    let mut visited: HashSet<String> = HashSet::new();
    let mut current = Some(root_id.to_string());
    while let Some(id) = current {
        if !visited.insert(id.clone()) {
            return Err(ProfileError::CycleDetected { chain: vec![id] });
        }
        if visited.len() > super::model::MAX_EXTENDS_DEPTH {
            return Err(ProfileError::CycleDetected { chain: vec![id] });
        }
        let profile = registry
            .get(&id)
            .ok_or_else(|| ProfileError::NotFound(format!("继承父 Profile {id}")))?;
        current = profile.extends.clone();
    }
    Ok(())
}

/// 激活集合持久化存储：`<root>/active-profiles.json`，CAS + 进程内互斥。
pub struct ActiveStore {
    root: PathBuf,
    lock: Mutex<()>,
    snapshots: SnapshotStore,
}

impl ActiveStore {
    pub fn new(root: PathBuf) -> Self {
        let snapshots = SnapshotStore::new(root.clone());
        Self {
            root,
            lock: Mutex::new(()),
            snapshots,
        }
    }

    /// 快照子存储（恢复 / 回滚取用）。
    pub fn snapshots(&self) -> &SnapshotStore {
        &self.snapshots
    }

    fn active_file(&self) -> PathBuf {
        self.root.join("active-profiles.json")
    }

    /// 读取激活集合：缺失返回默认；损坏隔离后 fail-closed。
    pub fn load(&self) -> Result<ActiveProfileSet, ProfileError> {
        match read_json_failclosed::<ActiveProfileSet>(&self.active_file()) {
            Ok(state) => Ok(state),
            Err(ProfileError::NotFound(_)) => Ok(ActiveProfileSet::default()),
            Err(e) => Err(e),
        }
    }

    fn persist(&self, state: &ActiveProfileSet) -> Result<(), ProfileError> {
        write_json_atomic(&self.active_file(), state)
    }

    /// 阶段二：CAS 校验 + 自动拍 pre-switch 快照 + 写 Applying。
    pub fn begin_switch(
        &self,
        expected_revision: u64,
        target: &[String],
        scenario_id: Option<&str>,
        current_state: &Value,
        now_ms: i64,
    ) -> Result<ActiveProfileSet, ProfileError> {
        let _guard = self.lock.lock().map_err(|e| ProfileError::Persistence(e.to_string()))?;
        let current = self.load()?;

        if current.phase == SwitchPhase::Applying {
            return Err(ProfileError::AlreadyApplying(
                "上一次切换尚未结束".to_string(),
            ));
        }
        if current.revision != expected_revision {
            return Err(ProfileError::RevisionConflict {
                expected: expected_revision,
                current: current.revision,
            });
        }

        let pre = self
            .snapshots
            .capture(current_state, current_state, &[], now_ms, false)?;

        let mut next = current.clone();
        next.phase = SwitchPhase::Applying;
        next.pre_snapshot_id = Some(pre.snapshot_id);
        next.pending = Some(PendingSwitch {
            target_profiles: target.to_vec(),
            scenario_id: scenario_id.map(|s| s.to_string()),
            prev_active: current.active.clone(),
            expected_revision,
            started_at_unix_ms: now_ms,
        });
        next.updated_at_unix_ms = now_ms;
        self.persist(&next)?;
        Ok(next)
    }

    /// 阶段三：提交切换。
    pub fn commit_switch(
        &self,
        expected_revision: u64,
        now_ms: i64,
    ) -> Result<ActiveProfileSet, ProfileError> {
        let _guard = self.lock.lock().map_err(|e| ProfileError::Persistence(e.to_string()))?;
        let current = self.load()?;
        let pending = current
            .pending
            .as_ref()
            .ok_or_else(|| ProfileError::InvalidInput("当前无待提交切换".to_string()))?;
        if current.phase != SwitchPhase::Applying {
            return Err(ProfileError::InvalidInput(format!(
                "当前阶段 {:?} 不在 Applying，无法提交",
                current.phase
            )));
        }
        if pending.expected_revision != expected_revision || current.revision != expected_revision {
            return Err(ProfileError::RevisionConflict {
                expected: expected_revision,
                current: current.revision,
            });
        }

        let mut next = current.clone();
        next.active = pending.target_profiles.clone();
        next.scenario_id = pending.scenario_id.clone();
        next.phase = SwitchPhase::Committed;
        next.pending = None;
        next.pre_snapshot_id = None;
        next.revision = current.revision + 1;
        next.updated_at_unix_ms = now_ms;
        self.persist(&next)?;
        Ok(next)
    }

    /// 阶段三备选：回滚切换到 pre-switch 激活列表。
    pub fn rollback_switch(
        &self,
        expected_revision: u64,
        now_ms: i64,
    ) -> Result<ActiveProfileSet, ProfileError> {
        let _guard = self.lock.lock().map_err(|e| ProfileError::Persistence(e.to_string()))?;
        let current = self.load()?;
        let pending = current
            .pending
            .clone()
            .ok_or_else(|| ProfileError::InvalidInput("当前无待回滚切换".to_string()))?;
        if current.phase != SwitchPhase::Applying {
            return Err(ProfileError::InvalidInput(format!(
                "当前阶段 {:?} 不在 Applying，无法回滚",
                current.phase
            )));
        }
        if pending.expected_revision != expected_revision || current.revision != expected_revision {
            return Err(ProfileError::RevisionConflict {
                expected: expected_revision,
                current: current.revision,
            });
        }

        let mut next = current.clone();
        next.active = pending.prev_active;
        next.phase = SwitchPhase::RolledBack;
        next.pending = None;
        next.pre_snapshot_id = None;
        next.updated_at_unix_ms = now_ms;
        self.persist(&next)?;
        Ok(next)
    }

    /// 阶段四：进程重启后恢复中断的 Applying 状态；幂等。
    ///
    /// 存在有效 pending 时回滚到 pre-switch 列表；残缺上下文则清理为 Idle。
    /// 重复调用返回 [`RecoveryAction::NoOp`]，不重复改状态。
    pub fn recover_interrupted(&self, now_ms: i64) -> Result<RecoveryOutcome, ProfileError> {
        let _guard = self.lock.lock().map_err(|e| ProfileError::Persistence(e.to_string()))?;
        let current = self.load()?;
        if current.phase != SwitchPhase::Applying {
            return Ok(RecoveryOutcome {
                action: RecoveryAction::NoOp,
                revision: current.revision,
            });
        }

        let action = match current.pending.clone() {
            Some(pending) => {
                let mut next = current.clone();
                next.active = pending.prev_active;
                next.phase = SwitchPhase::RolledBack;
                next.pending = None;
                next.pre_snapshot_id = None;
                next.updated_at_unix_ms = now_ms;
                self.persist(&next)?;
                RecoveryAction::RolledBack
            }
            None => {
                let mut next = current.clone();
                next.phase = SwitchPhase::Idle;
                next.pending = None;
                next.pre_snapshot_id = None;
                next.updated_at_unix_ms = now_ms;
                self.persist(&next)?;
                RecoveryAction::ClearedPending
            }
        };

        Ok(RecoveryOutcome {
            action,
            revision: current.revision,
        })
    }

    /// 编排一次完整切换：plan → begin → executor.apply → commit；执行失败自动回滚。
    pub fn execute_switch(
        &self,
        registry: &dyn ProfileRegistry,
        target: &[String],
        scenario_id: Option<&str>,
        current_state: &Value,
        executor: &dyn SwitchExecutor,
        now_ms: i64,
    ) -> Result<ActiveProfileSet, ProfileError> {
        let current = self.load()?;
        plan_switch(&current, target, scenario_id, registry)?;
        self.begin_switch(current.revision, target, scenario_id, current_state, now_ms)?;
        if let Err(e) = executor.apply(target) {
            self.rollback_switch(current.revision, now_ms)?;
            return Err(e);
        }
        self.commit_switch(current.revision, now_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TestRegistry {
        profiles: Vec<WorkspaceProfile>,
        scenarios: Vec<Scenario>,
    }

    impl ProfileRegistry for TestRegistry {
        fn get(&self, id: &str) -> Option<&WorkspaceProfile> {
            self.profiles.iter().find(|p| p.id == id)
        }
        fn scenario(&self, id: &str) -> Option<&Scenario> {
            self.scenarios.iter().find(|s| s.id == id)
        }
    }

    fn profile(id: &str, tags: &[&str], extends: Option<&str>) -> WorkspaceProfile {
        WorkspaceProfile {
            id: id.into(),
            name: id.into(),
            description: String::new(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            workspace: None,
            patch: json!({}),
            refs: Default::default(),
            enabled: true,
            extends: extends.map(|s| s.into()),
            revision: 0,
            created_at_unix_ms: 0,
            updated_at_unix_ms: 0,
        }
    }

    fn registry_two() -> TestRegistry {
        TestRegistry {
            profiles: vec![
                profile("p1", &["work"], None),
                profile("p2", &["review"], None),
            ],
            scenarios: Vec::new(),
        }
    }

    struct OkExecutor {
        applied: AtomicUsize,
    }
    impl SwitchExecutor for OkExecutor {
        fn apply(&self, target: &[String]) -> Result<(), ProfileError> {
            self.applied.fetch_add(1, Ordering::Relaxed);
            let _ = target;
            Ok(())
        }
    }

    struct FailExecutor {
        calls: AtomicUsize,
    }
    impl SwitchExecutor for FailExecutor {
        fn apply(&self, _target: &[String]) -> Result<(), ProfileError> {
            self.calls.fetch_add(1, Ordering::Relaxed);
            Err(ProfileError::InvalidInput("注入执行失败".into()))
        }
    }

    #[test]
    fn plan_switch_success() {
        let reg = registry_two();
        let cur = ActiveProfileSet::default();
        let plan = plan_switch(&cur, &["p1".to_string(), "p2".to_string()], None, &reg).unwrap();
        assert_eq!(plan.target_profiles, vec!["p1", "p2"]);
    }

    #[test]
    fn plan_switch_missing_target_rejected() {
        let reg = registry_two();
        let cur = ActiveProfileSet::default();
        assert!(matches!(
            plan_switch(&cur, &["ghost".to_string()], None, &reg),
            Err(ProfileError::NotFound(_))
        ));
    }

    #[test]
    fn plan_switch_mutex_tag_conflict_rejected() {
        let reg = TestRegistry {
            profiles: vec![
                profile("p1", &["shared"], None),
                profile("p2", &["shared"], None),
            ],
            scenarios: Vec::new(),
        };
        let cur = ActiveProfileSet::default();
        let err = plan_switch(&cur, &["p1".to_string(), "p2".to_string()], None, &reg).unwrap_err();
        assert!(matches!(err, ProfileError::TagConflict { .. }));
    }

    #[test]
    fn plan_switch_cycle_extends_rejected() {
        let reg = TestRegistry {
            profiles: vec![profile("a", &[], Some("b")), profile("b", &[], Some("a"))],
            scenarios: Vec::new(),
        };
        let cur = ActiveProfileSet::default();
        assert!(matches!(
            plan_switch(&cur, &["a".to_string()], None, &reg),
            Err(ProfileError::CycleDetected { .. })
        ));
    }

    #[test]
    fn begin_switch_cas_conflict_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let store = ActiveStore::new(dir.path().to_path_buf());
        let mut cur = store.load().unwrap();
        cur.revision = 5;
        store.persist(&cur).unwrap();
        let err = store
            .begin_switch(0, &["p1".to_string()], None, &json!({}), 1)
            .unwrap_err();
        assert!(matches!(err, ProfileError::RevisionConflict { .. }));
    }

    #[test]
    fn begin_and_commit_completes_with_revision_bump() {
        let dir = tempfile::tempdir().unwrap();
        let store = ActiveStore::new(dir.path().to_path_buf());
        let begin = store
            .begin_switch(0, &["p1".to_string()], None, &json!({"a": 1}), 1)
            .unwrap();
        assert_eq!(begin.phase, SwitchPhase::Applying);
        assert!(begin.pre_snapshot_id.is_some());
        let committed = store.commit_switch(0, 2).unwrap();
        assert_eq!(committed.phase, SwitchPhase::Committed);
        assert_eq!(committed.active, vec!["p1"]);
        assert_eq!(committed.revision, 1);
        assert!(committed.pending.is_none());
    }

    #[test]
    fn rollback_restores_previous_active() {
        let dir = tempfile::tempdir().unwrap();
        let store = ActiveStore::new(dir.path().to_path_buf());
        let mut prev = ActiveProfileSet::default();
        prev.active = vec!["old".to_string()];
        store.persist(&prev).unwrap();
        store
            .begin_switch(0, &["p1".to_string()], None, &json!({}), 1)
            .unwrap();
        let rolled = store.rollback_switch(0, 2).unwrap();
        assert_eq!(rolled.phase, SwitchPhase::RolledBack);
        assert_eq!(rolled.active, vec!["old".to_string()]);
        assert!(rolled.pending.is_none());
    }

    #[test]
    fn recover_interrupted_rolls_back_idempotently() {
        let dir = tempfile::tempdir().unwrap();
        let store = ActiveStore::new(dir.path().to_path_buf());
        let mut prev = ActiveProfileSet::default();
        prev.active = vec!["old".to_string()];
        store.persist(&prev).unwrap();
        store
            .begin_switch(0, &["p1".to_string()], None, &json!({}), 1)
            .unwrap();
        let out = store.recover_interrupted(2).unwrap();
        assert_eq!(out.action, RecoveryAction::RolledBack);
        let again = store.recover_interrupted(3).unwrap();
        assert_eq!(again.action, RecoveryAction::NoOp);
        let state = store.load().unwrap();
        assert_eq!(state.active, vec!["old".to_string()]);
    }

    #[test]
    fn recover_clears_stale_applying_without_pending() {
        let dir = tempfile::tempdir().unwrap();
        let store = ActiveStore::new(dir.path().to_path_buf());
        let mut stale = ActiveProfileSet::default();
        stale.phase = SwitchPhase::Applying;
        store.persist(&stale).unwrap();
        let out = store.recover_interrupted(1).unwrap();
        assert_eq!(out.action, RecoveryAction::ClearedPending);
        assert_eq!(store.load().unwrap().phase, SwitchPhase::Idle);
    }

    #[test]
    fn corrupt_active_file_is_fail_closed() {
        let dir = tempfile::tempdir().unwrap();
        let store = ActiveStore::new(dir.path().to_path_buf());
        std::fs::write(store.active_file(), "{broken").unwrap();
        match store.load() {
            Err(ProfileError::Corrupt { .. }) => {}
            other => panic!("expected Corrupt, got {other:?}"),
        }
    }

    #[test]
    fn executor_failure_triggers_rollback() {
        let dir = tempfile::tempdir().unwrap();
        let store = ActiveStore::new(dir.path().to_path_buf());
        let reg = registry_two();
        let executor = FailExecutor {
            calls: AtomicUsize::new(0),
        };
        let err = store
            .execute_switch(&reg, &["p1".to_string()], None, &json!({}), &executor, 1)
            .unwrap_err();
        assert!(matches!(err, ProfileError::InvalidInput(_)));
        let state = store.load().unwrap();
        assert!(state.active.is_empty());
        assert_eq!(state.revision, 0);
        assert_eq!(state.phase, SwitchPhase::RolledBack);
    }

    #[test]
    fn execute_switch_success_path() {
        let dir = tempfile::tempdir().unwrap();
        let store = ActiveStore::new(dir.path().to_path_buf());
        let reg = registry_two();
        let executor = OkExecutor {
            applied: AtomicUsize::new(0),
        };
        let done = store
            .execute_switch(&reg, &["p1".to_string(), "p2".to_string()], None, &json!({}), &executor, 1)
            .unwrap();
        assert_eq!(done.phase, SwitchPhase::Committed);
        assert_eq!(done.active, vec!["p1", "p2"]);
        assert_eq!(executor.applied.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn concurrent_begin_only_one_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let store = std::sync::Arc::new(ActiveStore::new(dir.path().to_path_buf()));
        let mut handles = Vec::new();
        let mut ok = 0usize;
        for _ in 0..4 {
            let store = store.clone();
            handles.push(std::thread::spawn(move || {
                store
                    .begin_switch(0, &["p1".to_string()], None, &json!({}), 1)
                    .is_ok()
            }));
        }
        for h in handles {
            if h.join().unwrap() {
                ok += 1;
            }
        }
        assert_eq!(ok, 1);
        let state = store.load().unwrap();
        assert_eq!(state.phase, SwitchPhase::Applying);
    }

    #[test]
    fn begin_rejects_already_applying() {
        let dir = tempfile::tempdir().unwrap();
        let store = ActiveStore::new(dir.path().to_path_buf());
        store
            .begin_switch(0, &["p1".to_string()], None, &json!({}), 1)
            .unwrap();
        let err = store
            .begin_switch(0, &["p2".to_string()], None, &json!({}), 2)
            .unwrap_err();
        assert!(matches!(err, ProfileError::AlreadyApplying(_)));
    }

    #[test]
    fn scenario_plan_validates_scenario_refs() {
        let reg = TestRegistry {
            profiles: vec![profile("p1", &[], None)],
            scenarios: vec![Scenario {
                id: "s1".into(),
                name: "s1".into(),
                profile_ids: vec!["p1".to_string(), "ghost".to_string()],
                mutex_tags: Vec::new(),
                params: json!({}),
                enabled: true,
                revision: 0,
                updated_at_unix_ms: 0,
            }],
        };
        let cur = ActiveProfileSet::default();
        let err = plan_switch(&cur, &["p1".to_string()], Some("s1"), &reg).unwrap_err();
        assert!(matches!(err, ProfileError::ReferenceMissing { .. }));
    }
}
