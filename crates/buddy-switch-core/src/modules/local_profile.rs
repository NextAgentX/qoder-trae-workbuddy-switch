//! 本机个人覆写层 `profile.local.json`（第五轮，共享契约 §4）。
//!
//! ## 约定来源
//! 仓库内 `.buddy/profile.local.json` 是**项目级个人覆写层**（见
//! `docs/specs/VOCABULARY.md`、`docs/specs/INTERACTION-REDESIGN-2026-12.md`）；
//! 运行时控制面把同名文件落在 `store_dir`（`~/.buddy-switch/profile.local.json`，
//! `BUDDY_SWITCH_HOME` 生效），供双宿主（Tauri 命令 / server 路由）经
//! `get_local_profile` / `save_local_profile` 读写。
//!
//! ## 安全语义
//! - `content` 必须是非空、可解析为 JSON **对象**的文本，否则返回含 `invalid_json` 语义的错误；
//! - 已有文件**损坏**（存在但不是合法 JSON 对象）且未显式 `force=true` 时拒绝覆盖，
//!   避免静默抹掉用户原文；`force=true` 才允许覆盖损坏文件；
//! - 内容体积上限 256 KiB；写入走 [`state_store::write_bytes_atomic`]（临时文件 + rename）。
//! - 读取永不因缺失 / 损坏而 `Err`：缺失时 `exists=false, valid=true, content=""`；
//!   存在但损坏时 `exists=true, valid=false` 且 `content` 保留原文。

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::config::store_dir;
use super::state_store;

/// 文件名（`store_dir` 根下，与 `v4-policies.json` 同级）。
pub const FILE_NAME: &str = "profile.local.json";

/// 内容体积上限（256 KiB）。
const MAX_BYTES: usize = 256 * 1024;

/// 生产路径：`<store_dir>/profile.local.json`（env `BUDDY_SWITCH_HOME` 生效）。
pub fn local_profile_file() -> PathBuf {
    store_dir().join(FILE_NAME)
}

/// 读取生产路径的个人 profile（缺失 / 损坏均不返回 `Err`）。
pub fn get_local_profile() -> Value {
    get_local_profile_at(&local_profile_file())
}

/// 可指定路径的读取（测试隔离用；生产走 [`get_local_profile`]）。
pub fn get_local_profile_at(path: &Path) -> Value {
    let path_str = path.display().to_string();
    match std::fs::read(path) {
        Ok(bytes) => {
            // 保留原文（非法 UTF-8 用 lossy 替换，不丢字节语义）。
            let content = String::from_utf8_lossy(&bytes).into_owned();
            let valid = serde_json::from_str::<Value>(&content)
                .map(|value| value.is_object())
                .unwrap_or(false);
            json!({
                "path": path_str,
                "exists": true,
                "valid": valid,
                "content": content,
            })
        }
        Err(_) => json!({
            "path": path_str,
            "exists": false,
            "valid": true,
            "content": "",
        }),
    }
}

/// 保存到生产路径；成功返回保存后的 [`get_local_profile`] 同结构。
pub fn save_local_profile(payload: &Value) -> Result<Value, String> {
    save_local_profile_at(&local_profile_file(), payload)
}

/// 可指定路径的保存（测试隔离用；生产走 [`save_local_profile`]）。
pub fn save_local_profile_at(path: &Path, payload: &Value) -> Result<Value, String> {
    let content = payload.get("content").and_then(Value::as_str).unwrap_or("");

    // 1) 非空 + 可解析为 JSON 对象。
    if content.trim().is_empty() {
        return Err("invalid_json: content 必须是非空 JSON 对象文本".to_string());
    }
    let parsed = serde_json::from_str::<Value>(content)
        .map_err(|error| format!("invalid_json: content 不是合法 JSON：{error}"))?;
    if !parsed.is_object() {
        return Err("invalid_json: content 必须是 JSON 对象（{...}）".to_string());
    }

    // 2) 体积上限。
    if content.len() > MAX_BYTES {
        return Err(format!(
            "profile.local.json 内容超过 {} KiB 上限",
            MAX_BYTES / 1024
        ));
    }

    let force = payload.get("force").and_then(Value::as_bool).unwrap_or(false);

    // 3) 已有文件损坏且未 force → 拒绝覆盖（保留用户原文）。
    if path.exists() {
        let existing = get_local_profile_at(path);
        let corrupt = existing["exists"].as_bool() == Some(true)
            && existing["valid"].as_bool() == Some(false);
        if corrupt && !force {
            return Err(
                "corrupt_existing: 已有 profile.local.json 损坏；确认覆盖请传 force=true".to_string()
            );
        }
    }

    // 4) 原子写（父目录不存在则创建）。
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("创建目录失败：{error}"))?;
    }
    state_store::write_bytes_atomic(path, content.as_bytes())
        .map_err(|error| format!("写入 profile.local.json 失败：{error}"))?;

    Ok(get_local_profile_at(path))
}

// ─────────────────────────────────────────────────────────────────────────────
// 第六轮 §7：项目级 `<projectRoot>/.buddy/profile.local.json`（后端落盘）
// ─────────────────────────────────────────────────────────────────────────────
//
// 项目根来自 `v4_policies.config.projects[]`（按 `id` 精确匹配，`path` 必须是
// 存在目录的绝对路径，canonicalize 后作为唯一允许的根）。相对该根：
// - `.buddy` 若存在，必须是真实目录且 canonicalize 后仍在根内（挡目录符号链接/联接）；
// - 读取时目标文件若是符号链接，canonicalize 后必须在根内，否则 `path_outside_project`；
// - 写入时拒绝任何符号链接目标 / 符号链接 `.buddy`（不跟随写）；
// - 其余语义同控制面副本：`invalid_json` / `corrupt_existing`（需 force）/ 256KiB 上限 /
//   原子写；成功与读取都返回 `{projectId,projectRoot,path,exists,valid,content}`。

/// 项目级 `.buddy` 目录名与文件名（与仓库约定一致）。
const PROJECT_BUDDY_DIR: &str = ".buddy";

/// Windows `canonicalize` 会带 `\\?\` 前缀；展示/返回路径时去掉（不改变实际写入路径）。
fn display_path(path: &Path) -> String {
    let text = path.display().to_string();
    if let Some(rest) = text.strip_prefix(r"\\?\") {
        if rest.as_bytes().get(1) == Some(&b':') {
            return rest.to_string();
        }
    }
    text
}

/// 从策略里按 `projectId` 解析项目根（canonical 绝对目录）。
fn resolve_project_root(policies: &Value, project_id: &str) -> Result<(String, PathBuf), String> {
    let id = project_id.trim();
    if id.is_empty() {
        return Err("project_not_found: projectId 不能为空".to_string());
    }
    let projects = policies
        .get("config")
        .and_then(|config| config.get("projects"))
        .and_then(Value::as_array);
    let entry = projects.and_then(|items| {
        items.iter().find(|item| {
            item.get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                == Some(id)
        })
    });
    let Some(entry) = entry else {
        return Err(format!("project_not_found: 未登记的 projectId：{id}"));
    };
    let raw_path = entry
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if raw_path.is_empty() {
        return Err(format!("project_not_found: 项目 {id} 未配置 path"));
    }
    let root = PathBuf::from(raw_path);
    if !root.is_absolute() {
        return Err(format!(
            "project_not_found: 项目 {id} 的 path 必须是绝对路径：{raw_path}"
        ));
    }
    let canonical = std::fs::canonicalize(&root)
        .map_err(|error| format!("project_not_found: 项目 {id} 目录不可用（{error}）：{raw_path}"))?;
    if !canonical.is_dir() {
        return Err(format!(
            "project_not_found: 项目 {id} 的 path 不是目录：{raw_path}"
        ));
    }
    Ok((id.to_string(), canonical))
}

/// 在已 canonicalize 的项目根内解析 `.buddy/profile.local.json`。
///
/// `for_write=true` 时拒绝任何符号链接（目录或文件）；读取时允许解析后仍在根内的符号链接。
/// 返回 `(buddy_dir, target_path)`（`.buddy` 尚不存在时 `buddy_dir` 为 `root.len/.buddy`）。
fn resolve_project_profile_path(
    root: &Path,
    for_write: bool,
) -> Result<(PathBuf, PathBuf), String> {
    let buddy = root.join(PROJECT_BUDDY_DIR);
    let buddy_meta = std::fs::symlink_metadata(&buddy);
    match buddy_meta {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                if for_write {
                    return Err(
                        "path_outside_project: 项目内 .buddy 是符号链接，拒绝写入".to_string()
                    );
                }
                // 读取：解析后必须仍在项目根内。
                let resolved = std::fs::canonicalize(&buddy).map_err(|error| {
                    format!("path_outside_project: .buddy 符号链接无法解析（{error}）")
                })?;
                if !resolved.starts_with(root) {
                    return Err(
                        "path_outside_project: .buddy 符号链接指向项目根之外".to_string()
                    );
                }
                if !resolved.is_dir() {
                    return Err("path_outside_project: .buddy 不是目录".to_string());
                }
                let target = resolved.join(FILE_NAME);
                return resolve_target_file(&resolved, &target, root, for_write);
            }
            if !meta.is_dir() {
                return Err("path_outside_project: 项目内 .buddy 不是目录".to_string());
            }
            let canonical_buddy = std::fs::canonicalize(&buddy).map_err(|error| {
                format!("path_outside_project: .buddy 目录无法解析（{error}）")
            })?;
            if !canonical_buddy.starts_with(root) {
                return Err("path_outside_project: .buddy 解析后位于项目根之外".to_string());
            }
            let target = canonical_buddy.join(FILE_NAME);
            resolve_target_file(&canonical_buddy, &target, root, for_write)
        }
        Err(_) => {
            // `.buddy` 尚不存在：读取走缺失路径；写入会创建真实目录。
            let target = buddy.join(FILE_NAME);
            Ok((buddy, target))
        }
    }
}

/// 目标文件本身的符号链接检查（读取容许根内链接，写入一律拒绝）。
fn resolve_target_file(
    _buddy_dir: &Path,
    target: &Path,
    root: &Path,
    for_write: bool,
) -> Result<(PathBuf, PathBuf), String> {
    if let Ok(meta) = std::fs::symlink_metadata(target) {
        if meta.file_type().is_symlink() {
            if for_write {
                return Err(
                    "path_outside_project: 项目内 profile.local.json 是符号链接，拒绝写入"
                        .to_string(),
                );
            }
            let resolved = std::fs::canonicalize(target).map_err(|error| {
                format!("path_outside_project: profile.local.json 符号链接无法解析（{error}）")
            })?;
            if !resolved.starts_with(root) {
                return Err(
                    "path_outside_project: profile.local.json 符号链接指向项目根之外".to_string()
                );
            }
            return Ok((target.parent().unwrap_or(root).to_path_buf(), resolved));
        }
    }
    Ok((target.parent().unwrap_or(root).to_path_buf(), target.to_path_buf()))
}

fn project_profile_snapshot(
    project_id: &str,
    root: &Path,
    target: &Path,
) -> Value {
    let project_root = display_path(root);
    let path = display_path(target);
    match std::fs::read(target) {
        Ok(bytes) => {
            let content = String::from_utf8_lossy(&bytes).into_owned();
            let valid = serde_json::from_str::<Value>(&content)
                .map(|value| value.is_object())
                .unwrap_or(false);
            json!({
                "projectId": project_id,
                "projectRoot": project_root,
                "path": path,
                "exists": true,
                "valid": valid,
                "content": content,
            })
        }
        Err(_) => json!({
            "projectId": project_id,
            "projectRoot": project_root,
            "path": path,
            "exists": false,
            "valid": true,
            "content": "",
        }),
    }
}

/// 可注入策略的读取（测试隔离用；生产走 [`get_project_local_profile`]）。
pub fn get_project_local_profile_with(policies: &Value, project_id: &str) -> Result<Value, String> {
    let (id, root) = resolve_project_root(policies, project_id)?;
    let (_buddy, target) = resolve_project_profile_path(&root, false)?;
    Ok(project_profile_snapshot(&id, &root, &target))
}

/// 读取项目级 `<项目根>/.buddy/profile.local.json`。
///
/// 未知项目 / 路径非法 → `project_not_found: …`；符号链接越界 → `path_outside_project: …`；
/// 文件缺失 / 损坏由 `exists/valid` 表达（不返 Err）。
pub fn get_project_local_profile(project_id: &str) -> Result<Value, String> {
    let policies = super::v4_policies::load_v4_policies();
    get_project_local_profile_with(&policies, project_id)
}

/// 可注入策略的保存（测试隔离用；生产走 [`save_project_local_profile`]）。
pub fn save_project_local_profile_with(
    policies: &Value,
    payload: &Value,
) -> Result<Value, String> {
    let project_id = payload
        .get("projectId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let content = payload.get("content").and_then(Value::as_str).unwrap_or("");

    // 1) 非空 + 合法 JSON 对象（先校验内容，再做路径解析，错误语义与控制面副本一致）。
    if content.trim().is_empty() {
        return Err("invalid_json: content 必须是非空 JSON 对象文本".to_string());
    }
    let parsed = serde_json::from_str::<Value>(content)
        .map_err(|error| format!("invalid_json: content 不是合法 JSON：{error}"))?;
    if !parsed.is_object() {
        return Err("invalid_json: content 必须是 JSON 对象（{...}）".to_string());
    }
    if content.len() > MAX_BYTES {
        return Err(format!(
            "profile.local.json 内容超过 {} KiB 上限",
            MAX_BYTES / 1024
        ));
    }

    // 2) 项目根 + 路径安全（拒绝符号链接目录/文件）。
    let (id, root) = resolve_project_root(policies, project_id)?;
    let (buddy_dir, target) = resolve_project_profile_path(&root, true)?;
    let force = payload.get("force").and_then(Value::as_bool).unwrap_or(false);

    // 3) 已有文件损坏且未 force → 拒绝覆盖。
    if target.exists() {
        let existing = project_profile_snapshot(&id, &root, &target);
        let corrupt = existing["exists"].as_bool() == Some(true)
            && existing["valid"].as_bool() == Some(false);
        if corrupt && !force {
            return Err(
                "corrupt_existing: 已有项目 profile.local.json 损坏；确认覆盖请传 force=true"
                    .to_string(),
            );
        }
    }

    // 4) 原子写（`.buddy` 不存在则创建）。
    std::fs::create_dir_all(&buddy_dir)
        .map_err(|error| format!("创建 .buddy 目录失败：{error}"))?;
    // 创建后复核目录仍在根内（挡住并发替换为联接）。
    let canonical_buddy = std::fs::canonicalize(&buddy_dir)
        .map_err(|error| format!("path_outside_project: .buddy 目录无法解析（{error}）"))?;
    if !canonical_buddy.starts_with(&root) {
        return Err("path_outside_project: .buddy 解析后位于项目根之外".to_string());
    }
    let write_target = canonical_buddy.join(FILE_NAME);
    if let Ok(meta) = std::fs::symlink_metadata(&write_target) {
        if meta.file_type().is_symlink() {
            return Err(
                "path_outside_project: 项目内 profile.local.json 是符号链接，拒绝写入".to_string(),
            );
        }
    }
    state_store::write_bytes_atomic(&write_target, content.as_bytes())
        .map_err(|error| format!("写入项目 profile.local.json 失败：{error}"))?;

    Ok(project_profile_snapshot(&id, &root, &write_target))
}

/// 保存到 `<已登记项目根>/.buddy/profile.local.json`；成功返回快照。
///
/// 入参 `{projectId, content, force?}`；错误前缀：`invalid_json` / `corrupt_existing` /
/// `project_not_found` / `path_outside_project`。
pub fn save_project_local_profile(payload: &Value) -> Result<Value, String> {
    let policies = super::v4_policies::load_v4_policies();
    save_project_local_profile_with(&policies, payload)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-local-profile-{tag}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(FILE_NAME)
    }

    #[test]
    fn missing_file_returns_empty_valid_profile() {
        let path = temp_path("missing");
        let value = get_local_profile_at(&path);
        assert_eq!(value["exists"], false);
        assert_eq!(value["valid"], true);
        assert_eq!(value["content"], "");
        assert_eq!(value["path"], path.display().to_string());
    }

    #[test]
    fn normal_write_then_read_round_trips() {
        let path = temp_path("ok");
        let payload = json!({ "content": "{\"enabled\":true,\"note\":\"hi\"}" });
        let saved = save_local_profile_at(&path, &payload).expect("正常写入应成功");
        assert_eq!(saved["exists"], true);
        assert_eq!(saved["valid"], true);
        assert!(saved["content"].as_str().unwrap().contains("\"enabled\":true"));

        let reread = get_local_profile_at(&path);
        assert_eq!(reread["valid"], true);
        assert_eq!(reread["content"], saved["content"]);
    }

    #[test]
    fn corrupt_existing_refuses_overwrite_without_force() {
        let path = temp_path("corrupt");
        std::fs::write(&path, "{broken json").unwrap();

        let payload = json!({ "content": "{\"a\":1}" });
        let error = save_local_profile_at(&path, &payload).expect_err("损坏且未 force 必须拒绝");
        assert!(error.contains("corrupt_existing"), "实际：{error}");
        // 原文未被覆盖。
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{broken json");

        // force=true 允许覆盖。
        let forced = json!({ "content": "{\"a\":1}", "force": true });
        let saved = save_local_profile_at(&path, &forced).expect("force 覆盖应成功");
        assert_eq!(saved["valid"], true);
        assert_eq!(saved["content"].as_str().unwrap(), "{\"a\":1}");
    }

    #[test]
    fn invalid_content_is_rejected() {
        let path = temp_path("invalid");
        for bad in ["", "   ", "[1,2,3]", "{\"a\":", "not-json"] {
            let payload = json!({ "content": bad });
            let error = save_local_profile_at(&path, &payload).expect_err("非法 content 必须拒绝");
            assert!(error.contains("invalid_json"), "bad={bad:?} 实际：{error}");
        }
        assert!(!path.exists(), "校验失败不得落盘");
    }

    #[test]
    fn oversized_content_is_rejected() {
        let path = temp_path("big");
        // 构造 >256KiB 的合法 JSON 对象文本。
        let pad = "x".repeat(260 * 1024);
        let content = format!("{{\"pad\":\"{pad}\"}}");
        assert!(content.len() > MAX_BYTES);
        let payload = json!({ "content": content });
        let error = save_local_profile_at(&path, &payload).expect_err("超体积必须拒绝");
        assert!(error.contains("上限"), "实际：{error}");
        assert!(!path.exists());
    }

    #[test]
    fn valid_existing_file_can_be_overwritten_without_force() {
        let path = temp_path("valid-overwrite");
        std::fs::write(&path, "{\"old\":1}").unwrap();
        let payload = json!({ "content": "{\"new\":2}" });
        let saved = save_local_profile_at(&path, &payload).expect("合法旧文件允许直接覆盖");
        assert_eq!(saved["valid"], true);
        assert!(saved["content"].as_str().unwrap().contains("\"new\":2"));
    }

    // ── 第六轮 §7：项目级 `.buddy/profile.local.json` ──────────────────────

    fn temp_project(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "buddy-switch-project-profile-{tag}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn policies_with_project(root: &Path, raw_path: Option<&str>) -> Value {
        let path = raw_path
            .map(str::to_string)
            .unwrap_or_else(|| root.to_string_lossy().to_string());
        json!({
            "config": {
                "activeProject": "proj-1",
                "projects": [
                    { "id": "proj-1", "name": "P1", "path": path, "profile": "{}", "overlay": "" }
                ]
            }
        })
    }

    #[test]
    fn project_unknown_id_or_bad_path_is_rejected() {
        let root = temp_project("bad-path");
        let policies = policies_with_project(&root, None);
        let unknown = get_project_local_profile_with(&policies, "nope").expect_err("未知项目应 Err");
        assert!(unknown.starts_with("project_not_found"), "实际：{unknown}");
        let blank = get_project_local_profile_with(&policies, "  ").expect_err("空白 id 应 Err");
        assert!(blank.starts_with("project_not_found"), "实际：{blank}");

        let relative = policies_with_project(&root, Some("relative/dir"));
        let err = get_project_local_profile_with(&relative, "proj-1").expect_err("相对路径应 Err");
        assert!(err.starts_with("project_not_found"), "实际：{err}");

        let missing = policies_with_project(&root, Some(&root.join("does-not-exist").to_string_lossy()));
        let err = get_project_local_profile_with(&missing, "proj-1").expect_err("不存在目录应 Err");
        assert!(err.starts_with("project_not_found"), "实际：{err}");

        let no_projects = json!({ "config": { "projects": [] } });
        let err = get_project_local_profile_with(&no_projects, "proj-1").expect_err("无项目应 Err");
        assert!(err.starts_with("project_not_found"), "实际：{err}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn project_missing_read_returns_empty_valid_snapshot() {
        let root = temp_project("missing");
        let policies = policies_with_project(&root, None);
        let snapshot = get_project_local_profile_with(&policies, "proj-1").expect("缺失不应 Err");
        assert_eq!(snapshot["projectId"], "proj-1");
        assert_eq!(snapshot["exists"], false);
        assert_eq!(snapshot["valid"], true);
        assert_eq!(snapshot["content"], "");
        let path = snapshot["path"].as_str().unwrap();
        assert!(path.ends_with(".buddy\\profile.local.json") || path.ends_with(".buddy/profile.local.json"), "path={path}");
        let project_root = snapshot["projectRoot"].as_str().unwrap();
        assert!(!project_root.starts_with(r"\\?\"), "projectRoot 不应带 verbatim 前缀：{project_root}");
        assert!(!Path::new(path).exists(), "读取缺失不得创建文件");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn project_save_then_read_round_trips_to_dot_buddy() {
        let root = temp_project("roundtrip");
        let policies = policies_with_project(&root, None);
        let payload = json!({ "projectId": "proj-1", "content": "{\"enabled\":true}" });
        let saved = save_project_local_profile_with(&policies, &payload).expect("正常保存应成功");
        assert_eq!(saved["projectId"], "proj-1");
        assert_eq!(saved["exists"], true);
        assert_eq!(saved["valid"], true);
        assert_eq!(saved["content"], "{\"enabled\":true}");
        let file = root.join(".buddy").join(FILE_NAME);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"enabled\":true}");

        let reread = get_project_local_profile_with(&policies, "proj-1").expect("回读应成功");
        assert_eq!(reread["exists"], true);
        assert_eq!(reread["valid"], true);
        assert_eq!(reread["content"], saved["content"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn project_corrupt_existing_requires_force() {
        let root = temp_project("corrupt");
        let policies = policies_with_project(&root, None);
        let file = root.join(".buddy").join(FILE_NAME);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "{broken").unwrap();

        // 读取：valid=false 且保留原文。
        let snapshot = get_project_local_profile_with(&policies, "proj-1").expect("损坏读取不 Err");
        assert_eq!(snapshot["exists"], true);
        assert_eq!(snapshot["valid"], false);
        assert_eq!(snapshot["content"], "{broken");

        let err = save_project_local_profile_with(
            &policies,
            &json!({ "projectId": "proj-1", "content": "{\"a\":1}" }),
        )
        .expect_err("损坏未 force 应拒绝");
        assert!(err.starts_with("corrupt_existing"), "实际：{err}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{broken");

        let saved = save_project_local_profile_with(
            &policies,
            &json!({ "projectId": "proj-1", "content": "{\"a\":1}", "force": true }),
        )
        .expect("force 覆盖应成功");
        assert_eq!(saved["valid"], true);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"a\":1}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn project_rejects_invalid_json_and_oversized_content() {
        let root = temp_project("invalid");
        let policies = policies_with_project(&root, None);
        for bad in ["", "   ", "[1,2,3]", "{\"a\":", "not-json"] {
            let err = save_project_local_profile_with(
                &policies,
                &json!({ "projectId": "proj-1", "content": bad }),
            )
            .expect_err("非法 content 必须拒绝");
            assert!(err.starts_with("invalid_json"), "bad={bad:?} 实际：{err}");
        }
        let pad = "x".repeat(260 * 1024);
        let huge = format!("{{\"pad\":\"{pad}\"}}");
        let err = save_project_local_profile_with(
            &policies,
            &json!({ "projectId": "proj-1", "content": huge }),
        )
        .expect_err("超体积必须拒绝");
        assert!(err.contains("上限"), "实际：{err}");
        assert!(!root.join(".buddy").exists(), "校验失败不得创建 .buddy 或落盘");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn project_dot_buddy_as_regular_file_is_rejected() {
        let root = temp_project("dot-buddy-file");
        let policies = policies_with_project(&root, None);
        std::fs::write(root.join(".buddy"), "not a dir").unwrap();
        let read_err = get_project_local_profile_with(&policies, "proj-1").expect_err("应拒绝");
        assert!(read_err.starts_with("path_outside_project"), "实际：{read_err}");
        let save_err = save_project_local_profile_with(
            &policies,
            &json!({ "projectId": "proj-1", "content": "{\"a\":1}" }),
        )
        .expect_err("应拒绝");
        assert!(save_err.starts_with("path_outside_project"), "实际：{save_err}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
    #[test]
    fn project_symlink_file_outside_root_is_rejected() {
        use std::os::windows::fs::symlink_file;
        let root = temp_project("symlink-file");
        let outside = temp_project("symlink-outside");
        let outside_file = outside.join("secret.json");
        std::fs::write(&outside_file, "{\"secret\":true}").unwrap();
        std::fs::create_dir_all(root.join(".buddy")).unwrap();
        let link = root.join(".buddy").join(FILE_NAME);
        // Windows 建符号链接可能需要开发者模式/管理员；建不了就只验证不了该场景（不失败）。
        if symlink_file(&outside_file, &link).is_err() {
            let _ = std::fs::remove_dir_all(&root);
            let _ = std::fs::remove_dir_all(&outside);
            return;
        }
        let policies = policies_with_project(&root, None);
        let read_err = get_project_local_profile_with(&policies, "proj-1").expect_err("越界链接读应拒绝");
        assert!(read_err.starts_with("path_outside_project"), "实际：{read_err}");
        let save_err = save_project_local_profile_with(
            &policies,
            &json!({ "projectId": "proj-1", "content": "{\"a\":1}" }),
        )
        .expect_err("符号链接写应拒绝");
        assert!(save_err.starts_with("path_outside_project"), "实际：{save_err}");
        assert_eq!(std::fs::read_to_string(&outside_file).unwrap(), "{\"secret\":true}", "根外文件不得被改写");
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[cfg(windows)]
    #[test]
    fn project_symlink_dir_outside_root_is_rejected() {
        use std::os::windows::fs::symlink_dir;
        let root = temp_project("symlink-dir");
        let outside = temp_project("symlink-dir-outside");
        let link = root.join(".buddy");
        if symlink_dir(&outside, &link).is_err() {
            let _ = std::fs::remove_dir_all(&root);
            let _ = std::fs::remove_dir_all(&outside);
            return;
        }
        let policies = policies_with_project(&root, None);
        let read_err = get_project_local_profile_with(&policies, "proj-1").expect_err("越界目录链接读应拒绝");
        assert!(read_err.starts_with("path_outside_project"), "实际：{read_err}");
        let save_err = save_project_local_profile_with(
            &policies,
            &json!({ "projectId": "proj-1", "content": "{\"a\":1}" }),
        )
        .expect_err("目录符号链接写应拒绝");
        assert!(save_err.starts_with("path_outside_project"), "实际：{save_err}");
        assert!(!outside.join(FILE_NAME).exists(), "根外目录不得被写入");
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&outside);
    }
}
