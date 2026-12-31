//! 同步适配器共享一个内存视图；同一文件的添新、清旧只提交一次。
use std::cell::RefCell;
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use super::{apps, library_path, McpApp, Value};
use crate::modules::config::{atomic_write_with_fsync, resolve_symlink_target};

#[derive(serde::Serialize)]
struct Change {
    label: &'static str,
    path: PathBuf,
    target: PathBuf,
    before: Option<String>,
    #[serde(skip)]
    after: Option<String>,
}

fn current(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        result => result.map(Some),
    }
}

impl Change {
    fn matches(&self, expected: &Option<String>) -> bool {
        resolve_symlink_target(&self.path) == self.target
            && current(&self.target).is_ok_and(|value| &value == expected)
    }

    fn check(&self, expected: &Option<String>) -> Result<(), String> {
        if self.matches(expected) {
            Ok(())
        } else {
            Err(format!(
                "{}：配置已变化或回读失败，请刷新后重试",
                self.label
            ))
        }
    }

    fn preflight(&self) -> io::Result<()> {
        let parent = self.target.parent().ok_or(ErrorKind::InvalidInput)?;
        fs::create_dir_all(parent)?;
        if self.before.is_some() {
            if fs::metadata(&self.path)?.permissions().readonly() {
                return Err(ErrorKind::PermissionDenied.into());
            }
            File::options().write(true).open(&self.path)?;
        } else if fs::symlink_metadata(&self.path).is_ok() {
            return Err(ErrorKind::AlreadyExists.into());
        }
        let probe = parent.join(format!(".mcp-probe-{}", uuid::Uuid::new_v4()));
        drop(File::create_new(&probe)?);
        fs::remove_file(probe)
    }

    fn restore(&self) -> bool {
        if self.matches(&self.before) {
            return true;
        }
        if !self.matches(&self.after) {
            return false;
        }
        let result = match &self.before {
            Some(text) => atomic_write_with_fsync(&self.target, text, true),
            None => fs::remove_file(&self.target),
        };
        result.is_ok() && self.matches(&self.before)
    }
}

#[derive(Default)]
struct Plan {
    label: &'static str,
    files: Vec<Change>,
}

impl Plan {
    fn file(&mut self, path: &Path) -> Result<&mut Change, String> {
        let label = self.label;
        let index = match self.files.iter().position(|c| c.path == path) {
            Some(i) if self.files[i].label == label => i,
            Some(_) => return Err(format!("{label}：与其他客户端共用同一配置路径")),
            None => {
                let target = resolve_symlink_target(path);
                if self.files.iter().any(|c| c.target == target) {
                    return Err(format!("{label}：配置路径指向同一文件"));
                }
                let before = current(&target).map_err(|_| format!("{label}：读取配置失败"))?;
                self.files.push(Change {
                    label,
                    path: path.into(),
                    target,
                    after: before.clone(),
                    before,
                });
                self.files.len() - 1
            }
        };
        Ok(&mut self.files[index])
    }

    fn commit(mut self, journal: &Path) -> Result<(), String> {
        // 备份优先，中心库最后；不变的输入也参与漂移校验。
        self.files.sort_by_key(|c| match c.label {
            "DSH 备份" => 0,
            "MCP 中心库" => 2,
            _ => 1,
        });
        let changes: Vec<_> = self.files.iter().filter(|c| c.before != c.after).collect();
        for c in &changes {
            c.preflight()
                .map_err(|_| format!("{}：配置不可写", c.label))?;
        }
        for c in &self.files {
            c.check(&c.before)?;
        }
        if changes.is_empty() {
            return Ok(());
        }
        // 只保存原值，使用私有文件权限。中断后绝不按磁盘日志自动覆写任意路径。
        let data = serde_json::to_string_pretty(&changes).map_err(|_| "生成 MCP 恢复文件失败")?;
        atomic_write_with_fsync(journal, &data, true).map_err(|_| "保存 MCP 恢复文件失败")?;
        let mut written = 0;
        let result = (|| -> Result<(), String> {
            for c in &changes {
                #[cfg(test)]
                BEFORE_WRITE
                    .with_borrow(|hook| match hook {
                        Some(f) => f(written, &c.path),
                        None => Ok(()),
                    })
                    .map_err(|_| format!("{}：写入失败", c.label))?;
                c.check(&c.before)?;
                atomic_write_with_fsync(&c.target, c.after.as_deref().unwrap(), true)
                    .map_err(|_| format!("{}：写入失败", c.label))?;
                written += 1;
                c.check(&c.after)?;
            }
            for c in &self.files {
                c.check(&c.after)?;
            }
            Ok(())
        })();
        if let Err(error) = &result {
            let conflicts: Vec<_> = changes[..written]
                .iter()
                .rev()
                .filter(|c| !c.restore())
                .map(|c| c.label)
                .collect();
            if !conflicts.is_empty() {
                return Err(format!(
                    "{error}；{} 未恢复。{}",
                    conflicts.join("、"),
                    recovery(journal)
                ));
            }
        }
        fs::remove_file(journal).map_err(|_| {
            let state = if result.is_ok() {
                "已提交"
            } else {
                "已回滚"
            };
            format!(
                "MCP {state}，但恢复文件清理失败：{}，核对后请移走此文件",
                journal.display()
            )
        })?;
        result
    }
}

fn recovery(path: &Path) -> String {
    format!("MCP 操作未清理，请按 {} 中的 path 和 before 手动核对恢复后移走此文件（含敏感配置，请勿分享）", path.display())
}

// 仅同步配置适配器进入此作用域，不跨 await；提前返回和 panic 都丢弃未提交计划。
thread_local! {
    static ACTIVE: RefCell<Option<Plan>> = const { RefCell::new(None) };
    #[cfg(test)]
    static BEFORE_WRITE: RefCell<Option<WriteHook>> = const { RefCell::new(None) };
}

#[cfg(test)]
type WriteHook = Box<dyn Fn(usize, &Path) -> io::Result<()>>;

pub(crate) struct Transaction {
    _lock: File,
    journal: PathBuf,
    _local: std::marker::PhantomData<std::rc::Rc<()>>,
}

impl Drop for Transaction {
    fn drop(&mut self) {
        ACTIVE.take();
        #[cfg(test)]
        BEFORE_WRITE.take();
    }
}

impl Transaction {
    pub(crate) fn begin() -> Result<Self, String> {
        let path = library_path();
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir).map_err(|_| "MCP 中心库目录不可写")?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("sync.lock"))
            .map_err(|_| "打开 MCP 同步锁失败")?;
        lock.try_lock().map_err(|_| "MCP 同步中，请稍后重试")?;
        let journal = dir.join("sync-recovery.json");
        if !matches!(fs::symlink_metadata(&journal), Err(e) if e.kind() == ErrorKind::NotFound) {
            return Err(recovery(&journal));
        }
        ACTIVE.set(Some(Plan::default()));
        Ok(Self {
            _lock: lock,
            journal,
            _local: std::marker::PhantomData,
        })
    }

    pub(crate) fn commit(self) -> Result<(), String> {
        ACTIVE.take().unwrap().commit(&self.journal)
    }
}

pub(crate) fn read(path: &Path) -> Result<Option<String>, String> {
    ACTIVE.with_borrow_mut(|active| match active {
        Some(plan) => Ok(plan.file(path)?.after.clone()),
        None => current(path).map_err(|_| "读取 MCP 配置失败".into()),
    })
}

pub(crate) fn write(path: &Path, text: &str) -> Result<(), String> {
    ACTIVE.with_borrow_mut(|active| {
        let plan = active.as_mut().ok_or("缺少 MCP 写入计划")?;
        plan.file(path)?.after = Some(text.into());
        Ok(())
    })
}

pub(crate) fn backup(path: &Path, backup: &Path) -> Result<(), String> {
    ACTIVE.with_borrow_mut(|active| {
        let plan = active.as_mut().ok_or("缺少 MCP 写入计划")?;
        let file = plan.file(path)?;
        if file.before == file.after && file.before.is_some() {
            let before = file.before.clone();
            let label = plan.label;
            plan.label = "DSH 备份";
            let target = plan.file(backup)?;
            if target.after.is_some() {
                return Err("DSH 备份已存在".into());
            }
            target.after = before;
            plan.label = label;
        }
        Ok(())
    })
}

pub(super) fn library() {
    ACTIVE.with_borrow_mut(|active| active.as_mut().unwrap().label = "MCP 中心库");
}

pub(super) fn read_app(
    app: McpApp,
) -> Result<std::collections::BTreeMap<String, (Value, bool)>, String> {
    ACTIVE.with_borrow_mut(|active| active.as_mut().unwrap().label = app.label());
    apps::read_app(app)
}

pub(crate) fn project(
    app: McpApp,
    id: &str,
    spec: Option<&Value>,
    new: bool,
) -> Result<(), String> {
    let label = app.label();
    ACTIVE.with_borrow_mut(|active| active.as_mut().unwrap().label = label);
    if new
        && apps::read_app(app)
            .map_err(|_| format!("{label}：读取配置失败"))?
            .contains_key(id)
    {
        return Err(format!("{label}：目标服务器 ID 已存在，请先处理同名配置"));
    }
    if let Some(spec) = spec {
        apps::validate_server_spec(spec)?;
    }
    apps::stage_app(app, id, spec)
        .map_err(|_| format!("{label}：配置预检失败，请检查文件格式、冲突及传输类型"))
}

#[cfg(test)]
mod tests {
    use super::super::{delete_server, resync, save_server, toggle_app, McpServerDraft};
    use super::*;
    use crate::modules::config::HomeOverrideGuard;
    use serde_json::json;

    fn draft(id: &str, original: Option<&str>) -> McpServerDraft {
        serde_json::from_value(json!({
            "id": id, "originalId": original,
            "server": {"command": "fixture", "env": {"TOKEN": "fixture-secret"}},
            "apps": {"claude": true, "gemini": true}
        }))
        .unwrap()
    }

    fn setup(root: &Path) -> (HomeOverrideGuard, PathBuf, PathBuf, PathBuf) {
        let guard = HomeOverrideGuard::set(root);
        let claude = root.join(".claude.json");
        let gemini = root.join(".gemini/settings.json");
        fs::create_dir(root.join(".gemini")).unwrap();
        fs::write(&claude, "{ \"keep\": true }\n").unwrap();
        let library = library_path();
        assert!(library.starts_with(root));
        (guard, claude, gemini, library)
    }

    #[test]
    fn bad_second_client_aborts_before_first_write_and_retry_merges_rename() {
        let tmp = tempfile::tempdir().unwrap();
        let (_guard, a, b, lib) = setup(tmp.path());
        save_server(draft("old", None)).unwrap();
        let first = fs::read(&a).unwrap();
        let second = fs::read(&b).unwrap();
        let library = fs::read(&lib).unwrap();
        fs::write(&b, "{fixture-secret").unwrap();
        BEFORE_WRITE.set(Some(Box::new(|_, _| panic!("预检失败前不应写入"))));
        let err = save_server(draft("new", Some("old"))).unwrap_err();
        assert!(err.contains("Gemini") && !err.contains("fixture-secret"));
        let mut update = draft("old", None);
        update.server["command"] = json!("changed");
        assert!(save_server(update).is_err());
        assert!(delete_server("old").is_err());
        assert!(toggle_app("old", "gemini", false).is_err());
        assert!(resync(Some(vec!["claude".into(), "gemini".into()]))
            .iter()
            .all(|o| !o.ok));
        assert_eq!(fs::read(&a).unwrap(), first);
        assert_eq!(fs::read_to_string(&b).unwrap(), "{fixture-secret");
        assert_eq!(fs::read(&lib).unwrap(), library);

        fs::write(&b, second).unwrap();
        let mut rename = draft("new", Some("old"));
        rename.apps.gemini = false;
        save_server(rename.clone()).unwrap();
        assert!(save_server(rename).is_err());
        let read = |p| serde_json::from_slice::<Value>(&fs::read(p).unwrap()).unwrap();
        assert!(read(&a)["mcpServers"].get("old").is_none());
        assert!(read(&a)["mcpServers"]["new"].is_object());
        assert_eq!(read(&b)["mcpServers"], json!({}));
        assert!(read(&lib)["servers"].get("old").is_none());
        assert_eq!(read(&lib)["servers"]["new"]["apps"]["gemini"], false);
    }

    #[test]
    fn rename_rejects_unmanaged_target_and_connector_owned_old_entry() {
        let tmp = tempfile::tempdir().unwrap();
        let (_guard, a, b, lib) = setup(tmp.path());
        let mut old = draft("old", None);
        old.apps.workbuddy = true;
        save_server(old).unwrap();
        let first = fs::read(&a).unwrap();
        let library = fs::read(&lib).unwrap();
        let second = fs::read(&b).unwrap();
        let foreign = r#"{"mcpServers":{"new":{"command":"other"}}}"#;
        fs::write(&b, foreign).unwrap();
        assert!(save_server(draft("new", Some("old")))
            .unwrap_err()
            .contains("同名"));
        assert_eq!(fs::read_to_string(&b).unwrap(), foreign);
        fs::write(&b, second).unwrap();
        let workbuddy = tmp.path().join(".workbuddy/mcp.json");
        let owned = r#"{"mcpServers":{"old":{"managedBy":"connector"}}}"#;
        fs::write(&workbuddy, owned).unwrap();
        assert!(save_server(draft("new", Some("old")))
            .unwrap_err()
            .contains("WorkBuddy"));
        assert_eq!(fs::read_to_string(workbuddy).unwrap(), owned);
        assert_eq!(fs::read(&a).unwrap(), first);
        assert_eq!(fs::read(&lib).unwrap(), library);
    }

    #[test]
    fn failed_library_write_restores_exact_bytes_and_removes_new_files() {
        let tmp = tempfile::tempdir().unwrap();
        let (_guard, a, b, lib) = setup(tmp.path());
        let first = fs::read(&a).unwrap();
        let fail = lib.clone();
        BEFORE_WRITE.set(Some(Box::new(move |_, path| {
            if path == fail.as_path() {
                return Err(ErrorKind::WriteZero.into());
            }
            Ok(())
        })));
        assert!(save_server(draft("old", None))
            .unwrap_err()
            .contains("中心库"));
        assert_eq!(fs::read(&a).unwrap(), first);
        assert!(!b.exists() && !lib.exists());
        save_server(draft("old", None)).unwrap();
        let previous = fs::read(&a).unwrap();
        BEFORE_WRITE.set(Some(Box::new(|index, path| {
            if index == 1 {
                fs::write(path, "external")?;
            }
            Ok(())
        })));
        assert!(delete_server("old").is_err());
        assert_eq!(fs::read(&a).unwrap(), previous);
        assert_eq!(fs::read_to_string(&b).unwrap(), "external");
    }

    #[test]
    fn rollback_conflict_preserves_external_edit_and_blocks_next_transaction() {
        let tmp = tempfile::tempdir().unwrap();
        let (_guard, a, b, lib) = setup(tmp.path());
        let external = a.clone();
        BEFORE_WRITE.set(Some(Box::new(move |index, _| {
            if index == 1 {
                fs::write(&external, "external")?;
                return Err(ErrorKind::WriteZero.into());
            }
            Ok(())
        })));
        let err = save_server(draft("old", None)).unwrap_err();
        assert!(err.contains("Claude") && err.contains("sync-recovery.json"));
        assert!(!err.contains("fixture-secret"));
        assert_eq!(fs::read_to_string(&a).unwrap(), "external");
        assert!(!b.exists() && !lib.exists());
        assert!(save_server(draft("old", None))
            .unwrap_err()
            .contains("sync-recovery.json"));
    }

    #[test]
    fn only_missing_library_defaults_to_empty() {
        use super::super::{list_view, load_raw, scan_unmanaged_servers};
        let tmp = tempfile::tempdir().unwrap();
        let (_guard, _, _, lib) = setup(tmp.path());
        assert!(load_raw().unwrap().servers.is_empty());
        assert!(!lib.exists());
        fs::create_dir_all(lib.parent().unwrap()).unwrap();
        for invalid in [
            "{fixture-secret",
            r#"{"version":2,"servers":{}}"#,
            r#"{"servers":[]}"#,
            r#"{"servers":{},"ignored":[false]}"#,
        ] {
            fs::write(&lib, invalid).unwrap();
            let error = list_view().expect_err("corrupt library");
            assert!(!error.contains("fixture-secret"));
            assert_eq!(scan_unmanaged_servers().err(), Some(error));
            assert_eq!(fs::read_to_string(&lib).unwrap(), invalid);
        }
        fs::write(&lib, r#"{"servers":{}}"#).unwrap();
        assert!(load_raw().unwrap().servers.is_empty());
        fs::remove_file(&lib).unwrap();
        fs::create_dir(&lib).unwrap();
        assert!(list_view().is_err());
    }

    #[test]
    fn interrupted_commit_leaves_manual_recovery_and_corrupt_library_fails_closed() {
        let tmp = tempfile::tempdir().unwrap();
        let (_guard, a, b, lib) = setup(tmp.path());
        let before = fs::read_to_string(&a).unwrap();
        fs::create_dir_all(lib.parent().unwrap()).unwrap();
        fs::write(&lib, "{fixture-secret").unwrap();
        assert!(!save_server(draft("old", None))
            .unwrap_err()
            .contains("fixture-secret"));
        assert_eq!(fs::read_to_string(&a).unwrap(), before);
        assert!(!b.exists());
        fs::write(&lib, r#"{"servers":{}}"#).unwrap();
        BEFORE_WRITE.set(Some(Box::new(|index, _| {
            assert_ne!(index, 1, "simulate interruption");
            Ok(())
        })));
        assert!(std::panic::catch_unwind(|| save_server(draft("old", None))).is_err());
        let journal = lib.with_file_name("sync-recovery.json");
        let recovery: Value = serde_json::from_slice(&fs::read(journal).unwrap()).unwrap();
        assert_eq!(recovery[0]["before"], before);
        assert!(save_server(draft("old", None))
            .unwrap_err()
            .contains("sync-recovery.json"));
    }
}
