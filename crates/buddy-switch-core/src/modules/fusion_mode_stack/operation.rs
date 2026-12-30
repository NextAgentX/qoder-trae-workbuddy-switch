//! 一次写客户端文件的操作：按文件记录写前意图（pending），逐个发布，崩溃后前滚或丢弃。
//!
//! 忠实移植上游 `src-tauri/src/mode/operation.rs` 的中断恢复决策：
//! - 没有文件是写后内容：还没开始发布，丢弃。有文件被外部改过也一样，什么都不动；
//! - 已经开始发布：用备好的临时文件补完还是写前内容的文件，再落定状态。被外部改过
//!   （两者都不是）的文件以外部为准，不再动，状态照样落定。
//!
//! 文件 IO 经 [`super::fs::FileStore`] 抽象；状态读写经 [`super::state::LiveState`]。

use std::path::PathBuf;

use super::fs::FileStore;
use super::model::digest;
use super::state::{AppLiveState, LiveState, Pending, PendingFile, PendingTarget};

/// 操作执行/恢复时的错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpError {
    Store(String),
    Conflict(String),
    Message(String),
}

impl std::fmt::Display for OpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OpError::Store(msg) => write!(f, "文件操作失败: {msg}"),
            OpError::Conflict(msg) => write!(f, "写入冲突: {msg}"),
            OpError::Message(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for OpError {}

impl From<super::fs::StoreError> for OpError {
    fn from(err: super::fs::StoreError) -> Self {
        OpError::Store(err.to_string())
    }
}

/// 恢复结果。对应上游 `RecoveryOutcome`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryOutcome {
    /// 还没开始发布，丢弃了。
    Discarded,
    /// 补完了剩下的文件和状态。
    RolledForward,
    /// 补完了其余文件和状态；这些文件被外部改过（或临时文件不可用），保持原样。
    RolledForwardExcept { paths: Vec<PathBuf> },
    /// 还没开始发布，这些文件就被外部改过了：丢弃这次操作，什么都没改。
    Abandoned { paths: Vec<PathBuf> },
}

/// 文件都写完之后落定状态。必须可以重复执行：崩溃恢复可能再跑一次。
pub type CommitTarget<'a> = &'a dyn Fn(&PendingTarget) -> Result<(), OpError>;

/// 操作里的一个文件计划：以当前内容为底算出的写后内容与写前摘要。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilePlan {
    pub path: PathBuf,
    pub pre: Option<String>,
    pub planned: Option<String>,
    /// 写后内容；`None` 表示这个操作要删掉它。
    pub planned_bytes: Option<Vec<u8>>,
}

fn pending_file(plan: &FilePlan, staged: Option<PathBuf>) -> PendingFile {
    PendingFile {
        path: plan.path.clone(),
        pre: plan.pre.clone(),
        planned: plan.planned.clone(),
        staged,
    }
}

fn discard_staged(store: &dyn FileStore, file: &PendingFile) {
    if let Some(staged) = &file.staged {
        let _ = store.remove(staged);
    }
}

fn discard_pending_files(store: &dyn FileStore, pending: &Pending) {
    for file in &pending.files {
        discard_staged(store, file);
    }
}

fn read_digest(store: &dyn FileStore, path: &std::path::Path) -> Result<Option<String>, OpError> {
    let bytes = store.read(path)?;
    Ok(digest(bytes.as_deref()))
}

/// 测试用故障注入点（对应上游 `failpoint::hit` 的各步骤）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashPoint {
    /// 临时文件已备好、意图尚未写入：pending 不落盘（上游 `staged`）。
    BeforePending,
    /// 意图已写入、发布尚未开始：`published=false`（上游 `pending`）。
    BeforePublish,
    /// 发布完第 `k` 个文件后崩溃（上游 `published:k`）。
    Published(usize),
    /// 文件已发布、状态落定之前崩溃（上游 `target`）。
    BeforeCommit,
}

/// 发布一个文件：用临时文件替换目标，或者删掉它。对应上游 `publish`。
fn publish(store: &dyn FileStore, file: &PendingFile) -> Result<(), OpError> {
    match &file.staged {
        Some(staged) => {
            let bytes = store.read(staged)?.ok_or_else(|| {
                OpError::Store(format!("临时文件不存在: {}", staged.display()))
            })?;
            store.write_atomic(&file.path, &bytes)
        }
        None => store.remove(&file.path),
    }?;
    Ok(())
}

/// 补完或放弃这个应用上一次未完成的操作。对应上游 `recover`。
pub fn recover(
    state: &mut LiveState,
    store: &dyn FileStore,
    app: &str,
    commit_target: CommitTarget<'_>,
) -> Result<Option<RecoveryOutcome>, OpError> {
    let Some(pending) = state
        .apps
        .get(app)
        .and_then(|entry| entry.pending.clone())
    else {
        return Ok(None);
    };

    enum At {
        Pre,
        Planned,
        Elsewhere,
    }
    let mut positions = Vec::with_capacity(pending.files.len());
    for file in &pending.files {
        let current = read_digest(store, &file.path)?;
        positions.push(if current == file.planned {
            At::Planned
        } else if current == file.pre {
            At::Pre
        } else {
            At::Elsewhere
        });
    }
    let elsewhere = || -> Vec<PathBuf> {
        pending
            .files
            .iter()
            .zip(&positions)
            .filter(|(_, at)| matches!(at, At::Elsewhere))
            .map(|(file, _)| file.path.clone())
            .collect()
    };

    if !pending.published && !positions.iter().any(|at| matches!(at, At::Planned)) {
        discard_pending_files(store, &pending);
        clear_pending(state, app);
        let paths = elsewhere();
        if paths.is_empty() {
            return Ok(Some(RecoveryOutcome::Discarded));
        }
        return Ok(Some(RecoveryOutcome::Abandoned { paths }));
    }

    let mut skipped = elsewhere();
    for (file, at) in pending.files.iter().zip(&positions) {
        if !matches!(at, At::Pre) {
            continue;
        }
        let staged_ok = match &file.staged {
            Some(staged) => {
                let staged_bytes = store.read(staged)?;
                digest(staged_bytes.as_deref()) == file.planned
            }
            None => file.planned.is_none(),
        };
        if !staged_ok {
            skipped.push(file.path.clone());
            continue;
        }
        publish(store, file)?;
    }
    commit_target(&pending.target)?;
    discard_pending_files(store, &pending);
    clear_pending(state, app);
    if skipped.is_empty() {
        return Ok(Some(RecoveryOutcome::RolledForward));
    }
    Ok(Some(RecoveryOutcome::RolledForwardExcept { paths: skipped }))
}

fn clear_pending(state: &mut LiveState, app: &str) {
    if let Some(entry) = state.apps.get_mut(app) {
        entry.pending = None;
    }
}

/// 执行一次操作。对应上游 `run`。
///
/// `crash` 为 `Some(point)` 时：在该步骤注入故障返回错误，不做任何清理，pending 留在
/// 状态里供启动恢复测试；`None` 表示正常跑完。
#[allow(clippy::too_many_arguments)]
pub fn run(
    state: &mut LiveState,
    store: &dyn FileStore,
    app: &str,
    op: &str,
    plans: &[FilePlan],
    target: PendingTarget,
    commit_target: CommitTarget<'_>,
    crash: Option<CrashPoint>,
) -> Result<(), OpError> {
    // 1. 备好所有临时文件（要删的文件没有）。
    let mut staged: Vec<Option<PathBuf>> = Vec::with_capacity(plans.len());
    for plan in plans {
        let staged_path = match &plan.planned_bytes {
            Some(bytes) => {
                let tmp = plan.path.with_extension(format!(
                    "tmp.{}",
                    digest(Some(bytes.as_slice())).unwrap_or_default()
                ));
                store.write_atomic(&tmp, bytes)?;
                Some(tmp)
            }
            None => None,
        };
        staged.push(staged_path);
    }
    if crash == Some(CrashPoint::BeforePending) {
        return Err(OpError::Message("injected crash at staged".to_string()));
    }

    // 2. 写下意图。
    let mut pending = Pending {
        op: op.to_string(),
        files: plans
            .iter()
            .zip(&staged)
            .map(|(plan, staged)| pending_file(plan, staged.clone()))
            .collect(),
        target,
        published: false,
    };
    set_pending(state, app, Some(pending.clone()));
    if crash == Some(CrashPoint::BeforePublish) {
        return Err(OpError::Message("injected crash at pending".to_string()));
    }

    // 3. 逐个发布。
    for (index, plan) in plans.iter().enumerate() {
        let current = read_digest(store, &plan.path)?;
        if current != plan.pre {
            // 被改过：按上游语义以外部为准，这里跳过发布（前滚时由 recover 判定）。
            continue;
        }
        if !pending.published {
            pending.published = true;
            set_pending(state, app, Some(pending.clone()));
        }
        let file = &pending.files[index];
        publish(store, file)?;

        if let Some(CrashPoint::Published(k)) = crash {
            if k == index {
                return Err(OpError::Message(format!(
                    "injected crash at published:{index}"
                )));
            }
        }
    }

    if crash == Some(CrashPoint::BeforeCommit) {
        return Err(OpError::Message("injected crash at target".to_string()));
    }

    // 4. 落定状态，再清掉意图。
    commit_target(&pending.target)?;
    set_pending(state, app, None);
    Ok(())
}

fn set_pending(state: &mut LiveState, app: &str, pending: Option<Pending>) {
    state
        .apps
        .entry(app.to_string())
        .or_insert_with(AppLiveState::default)
        .pending = pending;
}

/// 写入失败后用来判断要不要撤回刚存的供应商行：有的话下次操作或启动时会按它补完。
pub fn pending_published(state: &LiveState, app: &str) -> Option<bool> {
    state
        .apps
        .get(app)
        .and_then(|entry| entry.pending.as_ref())
        .map(|pending| pending.published)
}

/// 这个应用有没有已经发布、还没落定的操作。
pub fn has_pending(state: &LiveState, app: &str) -> bool {
    state
        .apps
        .get(app)
        .and_then(|entry| entry.pending.as_ref())
        .is_some()
}

/// 应用的写入函数拿到写锁后、读任何文件之前调用：补完上一次的操作；补完过就停下，
/// 让调用方按新状态重来。对应上游 `recover_before_write`。
pub fn recover_before_write(
    state: &mut LiveState,
    store: &dyn FileStore,
    app: &str,
    commit_target: CommitTarget<'_>,
) -> Result<(), OpError> {
    match recover(state, store, app, commit_target)? {
        None | Some(RecoveryOutcome::Discarded) | Some(RecoveryOutcome::Abandoned { .. }) => Ok(()),
        Some(_) => Err(OpError::Message(
            "上一次没做完的写入刚刚补完，当前状态已经变了。这次什么都没改，请重新操作一次".to_string(),
        )),
    }
}

/// 启动时补完所有应用未完成的操作。对应上游 `recover_all` / `recover_on_startup`。
pub fn recover_on_startup(
    state: &mut LiveState,
    store: &dyn FileStore,
    commit_target_by_app: &dyn Fn(&str, &PendingTarget) -> Result<(), OpError>,
) -> Vec<(String, Result<RecoveryOutcome, OpError>)> {
    let apps: Vec<String> = state
        .apps
        .iter()
        .filter(|(_, entry)| entry.pending.is_some())
        .map(|(app, _)| app.clone())
        .collect();
    apps.into_iter()
        .map(|app| {
            let commit = |target: &PendingTarget| commit_target_by_app(&app, target);
            let outcome = recover(state, store, &app, &commit)
                .map(|opt| opt.unwrap_or(RecoveryOutcome::Discarded));
            (app, outcome)
        })
        .collect()
}

/// 落定目标状态到 LiveState：模式状态、写入记录、Stack 模型整体替换；指针由调用方维护。
/// 对应上游 `commit_target` 的状态部分。
pub fn apply_target(state: &mut LiveState, app: &str, target: &PendingTarget) {
    let entry = state.apps.entry(app.to_string()).or_default();
    if let Some(mode) = &target.state {
        entry.set_mode_state(mode.clone());
    }
    if let Some(written) = &target.written {
        entry.written = Some(written.clone());
    }
    if let Some(stack) = &target.stack {
        entry.stack = stack.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::fs::InMemoryFs;
    use super::super::state::{op, AppLiveState, Mode, PendingTarget};

    fn sample_plan(path: &str, content: &str, pre: Option<&str>) -> FilePlan {
        let bytes = content.as_bytes().to_vec();
        let pre = pre.map(|pre| digest(Some(pre.as_bytes())).unwrap());
        FilePlan {
            path: PathBuf::from(path),
            pre,
            planned: Some(digest(Some(bytes.as_slice())).unwrap()),
            planned_bytes: Some(bytes),
        }
    }

    fn commit_ok(_target: &PendingTarget) -> Result<(), OpError> {
        Ok(())
    }

    #[test]
    fn unpublished_pending_is_discarded_on_recover() {
        let fs = InMemoryFs::new();
        // 文件本来不存在（pre = None）；没发布过：recover 丢弃临时文件和 pending，不写目标。
        let mut state = LiveState::default();
        let plan = sample_plan("a.json", "{\"k\":\"new\"}", None);
        run(
            &mut state,
            &fs,
            "claude",
            op::ENTER,
            &[plan],
            PendingTarget::default(),
            &commit_ok,
            Some(CrashPoint::BeforePublish),
        )
        .unwrap_err();
        let outcome = recover(&mut state, &fs, "claude", &commit_ok).unwrap();
        assert_eq!(outcome, Some(RecoveryOutcome::Discarded));
        assert!(!has_pending(&state, "claude"));
        assert_eq!(fs.read(&PathBuf::from("a.json")).unwrap(), None);
    }

    #[test]
    fn published_pending_is_rolled_forward_on_recover() {
        let fs = InMemoryFs::new();
        fs.write_atomic(&PathBuf::from("a.json"), br#"{"k":"old"}"#).unwrap();
        let mut state = LiveState::default();
        let plan = sample_plan("a.json", "{\"k\":\"new\"}", Some("{\"k\":\"old\"}"));
        run(
            &mut state,
            &fs,
            "claude",
            op::ENTER,
            &[plan],
            PendingTarget::default(),
            &commit_ok,
            None,
        )
        .unwrap();
        assert!(!has_pending(&state, "claude"));
        assert_eq!(
            fs.read(&PathBuf::from("a.json")).unwrap(),
            Some(br#"{"k":"new"}"#.to_vec())
        );
    }

    #[test]
    fn crash_after_first_publish_recovers_two_files() {
        let fs = InMemoryFs::new();
        fs.write_atomic(&PathBuf::from("a.json"), br#"{"k":"old"}"#).unwrap();
        fs.write_atomic(&PathBuf::from("b.json"), br#"{"k":"old"}"#).unwrap();
        let mut state = LiveState::default();
        let plans = vec![
            sample_plan("a.json", "{\"k\":\"new\"}", Some("{\"k\":\"old\"}")),
            sample_plan("b.json", "{\"k\":\"new\"}", Some("{\"k\":\"old\"}")),
        ];
        let result = run(
            &mut state,
            &fs,
            "claude",
            op::ENTER,
            &plans,
            PendingTarget::default(),
            &commit_ok,
            Some(CrashPoint::Published(0)),
        );
        assert!(result.is_err());
        assert!(has_pending(&state, "claude"));

        let outcome = recover(&mut state, &fs, "claude", &commit_ok).unwrap();
        assert_eq!(outcome, Some(RecoveryOutcome::RolledForward));
        assert!(!has_pending(&state, "claude"));
        assert_eq!(
            fs.read(&PathBuf::from("a.json")).unwrap(),
            Some(br#"{"k":"new"}"#.to_vec())
        );
        assert_eq!(
            fs.read(&PathBuf::from("b.json")).unwrap(),
            Some(br#"{"k":"new"}"#.to_vec())
        );
    }

    #[test]
    fn external_change_is_left_as_is_and_state_settles() {
        let fs = InMemoryFs::new();
        fs.write_atomic(&PathBuf::from("a.json"), br#"{"k":"old"}"#).unwrap();
        let mut state = LiveState::default();
        let plan = sample_plan("a.json", "{\"k\":\"new\"}", Some("{\"k\":\"old\"}"));
        run(
            &mut state,
            &fs,
            "claude",
            op::ENTER,
            &[plan],
            PendingTarget::default(),
            &commit_ok,
            Some(CrashPoint::Published(0)),
        )
        .unwrap_err();
        // 外部把文件改成第三种内容：既不是 pre 也不是 planned，恢复时保持原样。
        fs.write_atomic(&PathBuf::from("a.json"), br#"{"k":"user"}"#).unwrap();
        let outcome = recover(&mut state, &fs, "claude", &commit_ok).unwrap();
        assert!(matches!(outcome, Some(RecoveryOutcome::RolledForwardExcept { .. })));
        assert_eq!(
            fs.read(&PathBuf::from("a.json")).unwrap(),
            Some(br#"{"k":"user"}"#.to_vec())
        );
        assert!(!has_pending(&state, "claude"));
    }

    #[test]
    fn recover_on_startup_settles_every_app_with_pending() {
        let fs = InMemoryFs::new();
        fs.write_atomic(&PathBuf::from("a.json"), br#"{"k":"old"}"#).unwrap();
        let mut state = LiveState::default();
        state.apps.insert(
            "claude".to_string(),
            AppLiveState {
                mode: Some(Mode::Proxy),
                ..Default::default()
            },
        );
        let plan = sample_plan("a.json", "{\"k\":\"new\"}", Some("{\"k\":\"old\"}"));
        run(
            &mut state,
            &fs,
            "claude",
            op::ENTER,
            &[plan],
            PendingTarget::default(),
            &commit_ok,
            Some(CrashPoint::BeforePublish),
        )
        .unwrap_err();

        let results = recover_on_startup(&mut state, &fs, &|_app, _target| Ok(()));
        assert_eq!(results.len(), 1);
        assert!(results[0].1.is_ok());
        assert!(!has_pending(&state, "claude"));
    }

    #[test]
    fn apply_target_replaces_mode_written_stack() {
        let mut state = LiveState::default();
        let mode = super::super::state::ModeState {
            mode: Some(Mode::Proxy),
            attached: true,
            proxy_route: Some("a".to_string()),
            contract: None,
        };
        let target = PendingTarget {
            state: Some(mode),
            ..Default::default()
        };
        apply_target(&mut state, "claude", &target);
        let entry = state.apps.get("claude").unwrap();
        assert_eq!(entry.mode, Some(Mode::Proxy));
        assert!(entry.attached);
        assert_eq!(entry.proxy_route, Some("a".to_string()));
    }

    #[test]
    fn pending_published_flag_is_readable() {
        let mut state = LiveState::default();
        assert_eq!(pending_published(&state, "claude"), None);
        state.apps.insert(
            "claude".to_string(),
            AppLiveState {
                pending: Some(Pending {
                    op: op::ENTER.to_string(),
                    files: vec![],
                    target: PendingTarget::default(),
                    published: true,
                }),
                ..Default::default()
            },
        );
        assert_eq!(pending_published(&state, "claude"), Some(true));
    }

    #[test]
    fn corrupt_pending_with_bad_version_is_fail_closed() {
        // 损坏 pending（文件摘要对不上）不会被当成已发布而盲改；recover 按 Pre/Elsewhere 归类。
        let fs = InMemoryFs::new();
        fs.write_atomic(&PathBuf::from("a.json"), br#"{"k":"old"}"#).unwrap();
        let mut state = LiveState::default();
        let pending = Pending {
            op: op::ENTER.to_string(),
            files: vec![PendingFile {
                path: PathBuf::from("a.json"),
                pre: Some("deadbeef".to_string()),
                planned: Some("cafebabe".to_string()),
                staged: None,
            }],
            target: PendingTarget::default(),
            published: false,
        };
        state.apps.insert(
            "claude".to_string(),
            AppLiveState {
                pending: Some(pending),
                ..Default::default()
            },
        );
        let outcome = recover(&mut state, &fs, "claude", &commit_ok).unwrap();
        assert!(matches!(outcome, Some(RecoveryOutcome::Abandoned { .. })));
        assert_eq!(
            fs.read(&PathBuf::from("a.json")).unwrap(),
            Some(br#"{"k":"old"}"#.to_vec())
        );
    }

    #[test]
    fn empty_state_recovers_without_pending() {
        let fs = InMemoryFs::new();
        let mut state = LiveState::default();
        let results = recover_on_startup(&mut state, &fs, &|_app, _target| Ok(()));
        assert!(results.is_empty());
    }
}
