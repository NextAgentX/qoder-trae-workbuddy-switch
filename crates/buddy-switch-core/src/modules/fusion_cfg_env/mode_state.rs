//! 设备级 Mode / Stack 持久状态机（COMP-02 核心）。
//!
//! 对齐 cc-switch `src-tauri/src/mode/{state.rs,controller.rs,stack.rs,operation.rs}`：
//! `live-state.json` 持久化当前模式、Stack 叠加层与 revision；纯内存迁移规划器
//! 只产出 [`TransitionPlan`]（零副作用），由 [`ModeExecutor`] 按序执行，失败逆序补偿。
//!
//! 模式命名（附录 FP-02 / 方案 2329 行）：`direct` / `local_proxy` / `route_mode` /
//! `stack`。`route_mode` 与 `stack` 都处于代理家族内，二者可互切；`stack` 必须
//! 带非空叠加层。

use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// 状态文件 schema 版本。
pub const STATE_SCHEMA_VERSION: u32 = 1;

/// 设备级模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModeKind {
    /// 直连：客户端指向供应商原生地址。
    Direct,
    /// 本地代理接管：客户端指向本机代理，保留直连快照。
    LocalProxy,
    /// 路由模式：代理内按模型/分桶路由。
    RouteMode,
    /// Stack 叠加：代理内发布带前缀的叠加模型直达各供应商。
    Stack,
}

/// 一个 Stack 叠加层。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct StackLayer {
    /// 稳定层标识（去重/出栈依据）。
    pub layer_id: String,
    /// 供应商 id。
    pub provider_id: String,
    /// 模型 id。
    pub model_id: String,
    /// 被本层遮蔽（shadowed）的其他层标识。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shadowed: Vec<String>,
}

/// 持久化的设备本地状态。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct LiveState {
    pub schema_version: u32,
    pub mode: ModeKind,
    pub stack: Vec<StackLayer>,
    pub revision: u64,
    pub updated_at_unix_ms: i64,
}

impl Default for LiveState {
    fn default() -> Self {
        Self {
            schema_version: STATE_SCHEMA_VERSION,
            mode: ModeKind::Direct,
            stack: Vec::new(),
            revision: 0,
            updated_at_unix_ms: 0,
        }
    }
}

/// 迁移请求。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct TransitionRequest {
    pub target_mode: ModeKind,
    /// 目标 Stack 层（仅 `stack` 模式使用）。
    #[serde(default)]
    pub layers: Vec<StackLayer>,
    /// 路由目标供应商（`route_mode` 使用）。
    #[serde(default)]
    pub route_target: Option<String>,
}

/// 状态机错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModeError {
    /// CAS 校验失败：期望 revision 与当前不一致，绝不覆盖。
    RevisionConflict { expected: u64, current: u64 },
    /// 非法迁移边。
    IllegalTransition { from: ModeKind, to: ModeKind },
    /// 进入 Stack 但叠加层为空。
    EmptyStack,
    /// 叠加层标识非法（空层 id 等）。
    InvalidLayer(String),
    /// 状态文件读写/解析失败。
    Persistence(String),
}

impl std::fmt::Display for ModeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ModeError::RevisionConflict { expected, current } => {
                write!(f, "revision 冲突：期望 {expected}，当前 {current}")
            }
            ModeError::IllegalTransition { from, to } => {
                write!(f, "非法迁移：{from:?} → {to:?}")
            }
            ModeError::EmptyStack => write!(f, "进入 Stack 模式但叠加层为空"),
            ModeError::InvalidLayer(m) => write!(f, "叠加层非法：{m}"),
            ModeError::Persistence(m) => write!(f, "状态持久化失败：{m}"),
        }
    }
}

impl std::error::Error for ModeError {}

/// 执行步骤（写配置、设环境、恢复直连快照、更新路由、发布 Stack 模型）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectStep {
    WriteClientConfig,
    SetEnvironment,
    RestoreDirectSnapshot,
    UpdateProxyRoute,
    PublishStackModels,
}

/// 一次迁移规划：下一状态 + 有序副作用步骤。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransitionPlan {
    pub next: LiveState,
    pub steps: Vec<EffectStep>,
    /// 本次是否为无变化的幂等操作。
    pub unchanged: bool,
}

/// 校验迁移边是否合法。
fn check_transition(cur: &LiveState, req: &TransitionRequest) -> Result<(), ModeError> {
    let from = cur.mode;
    let to = req.target_mode;

    if from == to {
        return Ok(());
    }

    match (from, to) {
        // 代理家族内互切允许。
        (ModeKind::LocalProxy, ModeKind::RouteMode)
        | (ModeKind::RouteMode, ModeKind::LocalProxy)
        | (ModeKind::RouteMode, ModeKind::Stack)
        | (ModeKind::Stack, ModeKind::RouteMode)
        | (ModeKind::LocalProxy, ModeKind::Stack)
        | (ModeKind::Stack, ModeKind::LocalProxy) => Ok(()),
        // 直连 ↔ 代理家族。
        (ModeKind::Direct, ModeKind::LocalProxy)
        | (ModeKind::LocalProxy, ModeKind::Direct)
        | (ModeKind::Direct, ModeKind::RouteMode)
        | (ModeKind::RouteMode, ModeKind::Direct) => Ok(()),
        // 直连 → Stack 必须带层。
        (ModeKind::Direct, ModeKind::Stack) => {
            if req.layers.is_empty() {
                Err(ModeError::EmptyStack)
            } else {
                Ok(())
            }
        }
        (ModeKind::Stack, ModeKind::Direct) => Ok(()),
        _ => Err(ModeError::IllegalTransition { from, to }),
    }
}

fn validate_layers(layers: &[StackLayer]) -> Result<(), ModeError> {
    for layer in layers {
        if layer.layer_id.is_empty() || layer.provider_id.is_empty() {
            return Err(ModeError::InvalidLayer(
                "层标识与供应商 id 不能为空".to_string(),
            ));
        }
    }
    Ok(())
}

/// 纯内存规划：CAS 校验 + 合法性矩阵 + 生成有序步骤；本身零副作用。
pub fn plan_transition(
    cur: &LiveState,
    req: &TransitionRequest,
    expected_revision: u64,
    now_ms: i64,
) -> Result<(LiveState, TransitionPlan), ModeError> {
    if expected_revision != cur.revision {
        return Err(ModeError::RevisionConflict {
            expected: expected_revision,
            current: cur.revision,
        });
    }

    check_transition(cur, req)?;
    validate_layers(&req.layers)?;

    // 幂等：同模式、同层视为无变化，不增加 revision。
    let unchanged = cur.mode == req.target_mode && cur.stack == req.layers;

    let mut next = cur.clone();
    next.mode = req.target_mode;
    next.stack = req.layers.clone();

    let mut steps = Vec::new();
    if unchanged {
        return Ok((
            next.clone(),
            TransitionPlan {
                next,
                steps,
                unchanged: true,
            },
        ));
    }

    match req.target_mode {
        ModeKind::Direct => {
            steps.push(EffectStep::RestoreDirectSnapshot);
            steps.push(EffectStep::WriteClientConfig);
        }
        ModeKind::LocalProxy | ModeKind::RouteMode => {
            steps.push(EffectStep::WriteClientConfig);
            steps.push(EffectStep::SetEnvironment);
            steps.push(EffectStep::UpdateProxyRoute);
        }
        ModeKind::Stack => {
            steps.push(EffectStep::WriteClientConfig);
            steps.push(EffectStep::SetEnvironment);
            steps.push(EffectStep::PublishStackModels);
        }
    }

    next.revision = cur.revision + 1;
    next.updated_at_unix_ms = now_ms;

    Ok((
        next.clone(),
        TransitionPlan {
            next,
            steps,
            unchanged: false,
        },
    ))
}

/// 执行器 trait：按序执行步骤，失败可逆序补偿。
pub trait ModeExecutor {
    /// 执行单个步骤；返回错误时由编排器逆序补偿已执行步骤。
    fn run_step(&self, step: EffectStep) -> Result<(), ModeExecError>;
    /// 补偿/回滚单个已执行步骤。
    fn compensate(&self, step: EffectStep) -> Result<(), ModeExecError>;
}

/// 执行阶段错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModeExecError {
    pub step: Option<EffectStep>,
    pub message: String,
}

impl std::fmt::Display for ModeExecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.step {
            Some(s) => write!(f, "步骤 {:?} 失败：{}", s, self.message),
            None => write!(f, "{}", self.message),
        }
    }
}

impl std::error::Error for ModeExecError {}

/// 编排执行计划：按序执行；某步失败时逆序补偿已执行步骤。
pub fn execute_transition_plan(
    plan: &TransitionPlan,
    exec: &dyn ModeExecutor,
) -> Result<(), ModeExecError> {
    let mut executed: Vec<EffectStep> = Vec::new();
    for step in &plan.steps {
        match exec.run_step(*step) {
            Ok(()) => executed.push(*step),
            Err(e) => {
                // 逆序补偿已执行步骤；收集补偿失败信息。
                let mut rollback_errors: Vec<String> = Vec::new();
                for done in executed.iter().rev() {
                    if let Err(c) = exec.compensate(*done) {
                        rollback_errors.push(c.message);
                    }
                }
                return Err(ModeExecError {
                    step: Some(*step),
                    message: if rollback_errors.is_empty() {
                        e.message
                    } else {
                        format!("{}；补偿阶段也有失败：{}", e.message, rollback_errors.join("; "))
                    },
                });
            }
        }
    }
    Ok(())
}

/// `live-state.json` CAS 存储。
pub struct LiveStateStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl LiveStateStore {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }

    /// 读取状态：不存在返回默认值；损坏文件改名隔离后返回默认值。
    pub fn load(&self) -> Result<LiveState, ModeError> {
        let bytes = match fs::read(&self.path) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(LiveState::default()),
            Err(e) => return Err(ModeError::Persistence(e.to_string())),
        };
        match serde_json::from_slice::<LiveState>(&bytes) {
            Ok(state) => Ok(state),
            Err(_) => {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis();
                let aside = self.path.with_file_name(format!(
                    "{}.corrupt-{}",
                    self.path.file_name().unwrap_or_default().to_string_lossy(),
                    stamp
                ));
                let _ = fs::rename(&self.path, &aside);
                Ok(LiveState::default())
            }
        }
    }

    /// CAS 保存：锁内重读当前文件 revision，一致才原子写入；返回写入后的状态。
    pub fn save_cas(
        &self,
        expected_revision: u64,
        next: &LiveState,
    ) -> Result<LiveState, ModeError> {
        let _guard = self.lock.lock().map_err(|e| ModeError::Persistence(e.to_string()))?;
        let current = self.load()?;
        if current.revision != expected_revision {
            return Err(ModeError::RevisionConflict {
                expected: expected_revision,
                current: current.revision,
            });
        }
        let bytes = serde_json::to_vec_pretty(next)
            .map_err(|e| ModeError::Persistence(e.to_string()))?;
        super::atomic_symlink::atomic_write_preserving_symlink(&self.path, &bytes)
            .map_err(|e| ModeError::Persistence(e.to_string()))?;
        Ok(next.clone())
    }

    /// 状态文件路径。
    pub fn path(&self) -> &PathBuf {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn direct() -> LiveState {
        LiveState::default()
    }

    fn layers() -> Vec<StackLayer> {
        vec![StackLayer {
            layer_id: "l1".into(),
            provider_id: "p1".into(),
            model_id: "m1".into(),
            shadowed: Vec::new(),
        }]
    }

    #[test]
    fn direct_to_local_proxy_plan_steps() {
        let cur = direct();
        let req = TransitionRequest {
            target_mode: ModeKind::LocalProxy,
            layers: Vec::new(),
            route_target: None,
        };
        let (next, plan) = plan_transition(&cur, &req, 0, 1000).unwrap();
        assert_eq!(next.mode, ModeKind::LocalProxy);
        assert_eq!(next.revision, 1);
        assert!(!plan.unchanged);
        assert!(plan.steps.contains(&EffectStep::WriteClientConfig));
        assert!(plan.steps.contains(&EffectStep::UpdateProxyRoute));
    }

    #[test]
    fn cas_conflict_rejects() {
        let cur = direct();
        let req = TransitionRequest {
            target_mode: ModeKind::LocalProxy,
            layers: Vec::new(),
            route_target: None,
        };
        let err = plan_transition(&cur, &req, 5, 1000).unwrap_err();
        assert_eq!(
            err,
            ModeError::RevisionConflict {
                expected: 5,
                current: 0
            }
        );
    }

    #[test]
    fn idempotent_same_mode_no_revision_bump() {
        let mut cur = direct();
        cur.mode = ModeKind::LocalProxy;
        cur.revision = 3;
        let req = TransitionRequest {
            target_mode: ModeKind::LocalProxy,
            layers: Vec::new(),
            route_target: None,
        };
        let (next, plan) = plan_transition(&cur, &req, 3, 1000).unwrap();
        assert!(plan.unchanged);
        assert_eq!(next.revision, 3);
    }

    #[test]
    fn direct_to_stack_requires_non_empty_layers() {
        let cur = direct();
        let empty = TransitionRequest {
            target_mode: ModeKind::Stack,
            layers: Vec::new(),
            route_target: None,
        };
        assert!(matches!(
            plan_transition(&cur, &empty, 0, 1).unwrap_err(),
            ModeError::EmptyStack
        ));
        let ok = TransitionRequest {
            target_mode: ModeKind::Stack,
            layers: layers(),
            route_target: None,
        };
        let (next, plan) = plan_transition(&cur, &ok, 0, 1).unwrap();
        assert_eq!(next.mode, ModeKind::Stack);
        assert_eq!(next.stack.len(), 1);
        assert!(plan.steps.contains(&EffectStep::PublishStackModels));
    }

    #[test]
    fn stack_to_direct_restores_snapshot() {
        let mut cur = direct();
        cur.mode = ModeKind::Stack;
        cur.stack = layers();
        cur.revision = 2;
        let req = TransitionRequest {
            target_mode: ModeKind::Direct,
            layers: Vec::new(),
            route_target: None,
        };
        let (next, plan) = plan_transition(&cur, &req, 2, 1).unwrap();
        assert_eq!(next.mode, ModeKind::Direct);
        assert!(plan.steps.first() == Some(&EffectStep::RestoreDirectSnapshot));
    }

    #[test]
    fn invalid_layer_rejected() {
        let cur = direct();
        let bad = TransitionRequest {
            target_mode: ModeKind::Stack,
            layers: vec![StackLayer {
                layer_id: String::new(),
                provider_id: "p".into(),
                model_id: "m".into(),
                shadowed: Vec::new(),
            }],
            route_target: None,
        };
        assert!(matches!(
            plan_transition(&cur, &bad, 0, 1).unwrap_err(),
            ModeError::InvalidLayer(_)
        ));
    }

    #[test]
    fn route_mode_to_stack_allowed() {
        let mut cur = direct();
        cur.mode = ModeKind::RouteMode;
        cur.revision = 1;
        let req = TransitionRequest {
            target_mode: ModeKind::Stack,
            layers: layers(),
            route_target: None,
        };
        assert!(plan_transition(&cur, &req, 1, 1).is_ok());
    }

    // 记录型执行器：统计步骤执行与补偿调用。
    struct RecordingExecutor {
        ran: AtomicUsize,
        compensated: AtomicUsize,
        fail_on: Option<EffectStep>,
    }

    impl ModeExecutor for RecordingExecutor {
        fn run_step(&self, step: EffectStep) -> Result<(), ModeExecError> {
            if Some(step) == self.fail_on {
                return Err(ModeExecError {
                    step: Some(step),
                    message: "注入失败".into(),
                });
            }
            self.ran.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
        fn compensate(&self, _step: EffectStep) -> Result<(), ModeExecError> {
            self.compensated.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
    }

    #[test]
    fn executor_runs_all_steps() {
        let cur = direct();
        let req = TransitionRequest {
            target_mode: ModeKind::LocalProxy,
            layers: Vec::new(),
            route_target: None,
        };
        let (_, plan) = plan_transition(&cur, &req, 0, 1).unwrap();
        let exec = RecordingExecutor {
            ran: AtomicUsize::new(0),
            compensated: AtomicUsize::new(0),
            fail_on: None,
        };
        execute_transition_plan(&plan, &exec).unwrap();
        assert_eq!(exec.ran.load(Ordering::Relaxed), plan.steps.len());
        assert_eq!(exec.compensated.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn executor_failure_compensates_previous_in_reverse() {
        let cur = direct();
        let req = TransitionRequest {
            target_mode: ModeKind::Stack,
            layers: layers(),
            route_target: None,
        };
        let (_, plan) = plan_transition(&cur, &req, 0, 1).unwrap();
        // 让最后一步失败。
        let fail = *plan.steps.last().unwrap();
        let exec = RecordingExecutor {
            ran: AtomicUsize::new(0),
            compensated: AtomicUsize::new(0),
            fail_on: Some(fail),
        };
        let err = execute_transition_plan(&plan, &exec).unwrap_err();
        assert_eq!(err.step, Some(fail));
        // 前两步被补偿。
        assert_eq!(exec.compensated.load(Ordering::Relaxed), plan.steps.len() - 1);
        assert_eq!(exec.ran.load(Ordering::Relaxed), plan.steps.len() - 1);
    }

    #[test]
    fn store_load_default_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let store = LiveStateStore::new(dir.path().join("live-state.json"));
        let state = store.load().unwrap();
        assert_eq!(state, LiveState::default());
    }

    #[test]
    fn store_save_cas_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let store = LiveStateStore::new(dir.path().join("live-state.json"));
        let next = LiveState {
            mode: ModeKind::RouteMode,
            revision: 1,
            updated_at_unix_ms: 42,
            ..Default::default()
        };
        store.save_cas(0, &next).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded, next);
    }

    #[test]
    fn store_cas_conflict_on_second_save() {
        let dir = tempfile::tempdir().unwrap();
        let store = LiveStateStore::new(dir.path().join("live-state.json"));
        let first = LiveState {
            mode: ModeKind::LocalProxy,
            revision: 1,
            ..Default::default()
        };
        store.save_cas(0, &first).unwrap();
        let second = LiveState {
            mode: ModeKind::RouteMode,
            revision: 2,
            ..Default::default()
        };
        // 用旧 expected=0 再保存，应冲突。
        let err = store.save_cas(0, &second).unwrap_err();
        assert!(matches!(err, ModeError::RevisionConflict { .. }));
    }

    #[test]
    fn corrupt_file_is_moved_aside_and_default_returned() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("live-state.json");
        fs::write(&path, "{ not json").unwrap();
        let store = LiveStateStore::new(path.clone());
        let state = store.load().unwrap();
        assert_eq!(state, LiveState::default());
        let names: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().any(|n| n.starts_with("live-state.json.corrupt-")));
    }

    #[test]
    fn concurrent_cas_only_one_succeeds() {
        let dir = tempfile::tempdir().unwrap();
        let store = std::sync::Arc::new(LiveStateStore::new(dir.path().join("live-state.json")));
        let mut ok = 0usize;
        let mut handles = Vec::new();
        for _ in 0..4 {
            let store = store.clone();
            handles.push(std::thread::spawn(move || {
                let next = LiveState {
                    mode: ModeKind::LocalProxy,
                    revision: 1,
                    ..Default::default()
                };
                store.save_cas(0, &next).is_ok()
            }));
        }
        for h in handles {
            if h.join().unwrap() {
                ok += 1;
            }
        }
        assert_eq!(ok, 1);
    }

    #[test]
    fn unknown_mode_serde_renamed_snake_case() {
        let value = serde_json::json!({
            "schema_version": 1,
            "mode": "route_mode",
            "stack": [],
            "revision": 0,
            "updated_at_unix_ms": 0
        });
        let state: LiveState = serde_json::from_value(value).unwrap();
        assert_eq!(state.mode, ModeKind::RouteMode);
    }

    #[test]
    fn persistence_read_error_propagates() {
        let dir = tempfile::tempdir().unwrap();
        // 用一个目录当作状态文件，read 会失败。
        let store = LiveStateStore::new(dir.path().join("adir"));
        fs::create_dir_all(store.path()).unwrap();
        assert!(store.load().is_err());
    }
}
