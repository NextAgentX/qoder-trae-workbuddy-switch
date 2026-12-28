//! CodeBuddy 国内版（桌面客户端 WorkBuddy Code CN）会话的列表 / 复制 / 关联登记。
//!
//! ## 数据布局（2026-12 本机实测，Windows）
//!
//! - 数据库：`~/.codebuddy/codebuddy.db`，会话元数据在 `conversations` 一行，
//!   运行时登记在 `conversation_runtime_sources`；
//! - 正文：`~/.codebuddy/projects/<project-dir>/<conversation-id>.jsonl`，一个会话一个文件。
//!
//! 该目录与 CodeBuddy IDE 国际版 / 旧 `CodeBuddyExtension` 数据仓（`CODEBUDDY_IDE_STORE`）
//! 完全无关：桌面客户端国内版把会话元数据放在 SQLite 行里，`~/.codebuddy/projects` 里
//! 的 JSONL 是正文。「用量 · 会话 token 排行」只扫 JSONL，所以它看得见、而按账号过滤的
//! 会话列表看不见 —— 后者必须以 `conversations.user_id` 为准，这正是本模块存在的理由。
//!
//! ## 复制语义
//!
//! - 新会话 id（uuid）：插入目标账号的 `conversations` 行（`user_id = 目标 uid`、
//!   `runtime_session_id = 新 id`、`fork_source_id = 旧 id`，清掉 pinned / deleted / archived，
//!   `created_at` / `last_message_at` 设为当前时间）；
//! - 正文写成 `projects/<原项目目录>/<新 id>.jsonl`，把正文里的旧会话 id 文本替换成新 id
//!   （与 `session_link::normalize_jsonl` 的「只替换本副本自己的 sessionId」口径一致）；
//! - `conversation_runtime_sources` 随行复制；源会话属于 CLI 运行时（`runtime_provider = cbc`）
//!   却没有登记行时补一条同形态登记；
//! - `conversation_usage` / `media_artifacts` 等其它附属表不复制。
//!
//! ## 暂不支持
//!
//! 同步 / 覆盖 / 扫描已有副本 / 合并重复副本要改写既有 JSONL 与 DB 行；在未取证客户端
//! 一致性约束前不做，`session_groups` 对这些入口返回明确文案的拒绝。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};

use crate::modules::account;
use crate::modules::codebuddy_cn_ide;
use crate::modules::config::{home_dir, now_ms};
use crate::modules::linked_vscode_session::is_safe_uid;
use crate::modules::linked_workbuddy::{SessionPaths, WbVariant};
use crate::modules::region::region_spec;
use crate::modules::session_backup;
use crate::modules::session_link::{
    self, ContentSnapshot, ContentState, LinkGroup, LinkMember, MemberState, NORMALIZATION_VERSION,
};

const DB_FILE: &str = "codebuddy.db";
const PROJECTS_DIR: &str = "projects";
const CONVERSATIONS_TABLE: &str = "conversations";
const RUNTIME_SOURCES_TABLE: &str = "conversation_runtime_sources";
const CLIENT_RUNNING_ERROR: &str = "检测到 CodeBuddy 国内版正在运行，请先完全退出后再复制会话。";

/// `~/.codebuddy`（桌面客户端国内版与 CLI 共用的数据根）。目录不存在时 `None`。
pub fn data_root() -> Option<PathBuf> {
    let dir = home_dir().join(".codebuddy");
    dir.is_dir().then_some(dir)
}

fn db_path(root: &Path) -> PathBuf {
    root.join(DB_FILE)
}

fn projects_path(root: &Path) -> PathBuf {
    root.join(PROJECTS_DIR)
}

fn open_db(path: &Path, read_only: bool) -> Option<Connection> {
    let conn = if read_only {
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?
    } else {
        Connection::open(path).ok()?
    };
    let _ = conn.busy_timeout(Duration::from_secs(5));
    Some(conn)
}

fn table_exists(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [name],
        |row| row.get::<_, i64>(0),
    )
    .unwrap_or(0)
        == 1
}

/// 表自身列序的列名（`SELECT * LIMIT 0`）。
fn table_columns(conn: &Connection, table: &str) -> Vec<String> {
    let Ok(stmt) = conn.prepare(&format!("SELECT * FROM {table} LIMIT 0")) else {
        return Vec::new();
    };
    stmt.column_names()
        .iter()
        .map(|name| name.to_string())
        .collect()
}

fn json_to_sql(value: &Value) -> SqlValue {
    match value {
        Value::Null => SqlValue::Null,
        Value::Bool(flag) => SqlValue::Integer(i64::from(*flag)),
        Value::Number(number) => number
            .as_i64()
            .map(SqlValue::Integer)
            .or_else(|| number.as_f64().map(SqlValue::Real))
            .unwrap_or(SqlValue::Null),
        Value::String(text) => SqlValue::Text(text.clone()),
        other => SqlValue::Text(other.to_string()),
    }
}

/// 查询结果转成「列名 → JSON 值」的映射：缺列的老库与新库共用同一套调用方。
fn query_maps(
    conn: &Connection,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
) -> Result<Vec<HashMap<String, Value>>, String> {
    let mut stmt = conn.prepare(sql).map_err(|error| error.to_string())?;
    let columns: Vec<String> = stmt
        .column_names()
        .iter()
        .map(|name| name.to_string())
        .collect();
    let mut rows = stmt.query(params).map_err(|error| error.to_string())?;
    let mut out = Vec::new();
    while let Some(row) = rows.next().map_err(|error| error.to_string())? {
        let mut map = HashMap::with_capacity(columns.len());
        for (index, column) in columns.iter().enumerate() {
            let value = match row.get::<_, SqlValue>(index) {
                Ok(SqlValue::Null) => Value::Null,
                Ok(SqlValue::Integer(number)) => json!(number),
                Ok(SqlValue::Real(number)) => serde_json::Number::from_f64(number)
                    .map(Value::Number)
                    .unwrap_or(Value::Null),
                Ok(SqlValue::Text(text)) => Value::String(text),
                Ok(SqlValue::Blob(_)) | Err(_) => Value::Null,
            };
            map.insert(column.clone(), value);
        }
        out.push(map);
    }
    Ok(out)
}

/// 会话 id 是否可安全用作文件名（uuid 形态；不允许路径分隔符与空白）。
fn is_safe_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id != "."
        && id != ".."
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn basename(path: &str) -> String {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or("")
        .to_string()
}

// ---------------------------------------------------------------------------
// JSONL 正文定位
// ---------------------------------------------------------------------------

/// `projects/*/*.jsonl` → (会话 id = 文件名去掉 `.jsonl`, 路径, 字节数)。
fn jsonl_files(projects: &Path) -> Vec<(String, PathBuf, u64)> {
    let mut out = Vec::new();
    let Ok(dirs) = std::fs::read_dir(projects) else {
        return out;
    };
    for dir_entry in dirs.flatten() {
        let dir = dir_entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Ok(files) = std::fs::read_dir(&dir) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let Some(stem) = name.strip_suffix(".jsonl") else {
                continue;
            };
            if stem.is_empty() {
                continue;
            }
            let size = file.metadata().map(|meta| meta.len()).unwrap_or(0);
            out.push((stem.to_string(), path, size));
        }
    }
    out
}

/// 有正文（非空 jsonl）的会话 id 集合。
fn jsonl_index(projects: &Path) -> HashSet<String> {
    jsonl_files(projects)
        .into_iter()
        .filter(|(_, _, size)| *size > 0)
        .map(|(stem, _, _)| stem)
        .collect()
}

/// 按会话 id 在 `projects/*` 下定位正文。
///
/// 项目目录名由客户端按工作区路径归一而来（大小写 / 盘符写法不统一），不能由 `workspace`
/// 反推，所以按文件名扫一遍；同一个 id 出现在多个目录时取最近修改的那个（实测唯一）。
fn locate_jsonl(projects: &Path, session_id: &str) -> Option<PathBuf> {
    if !is_safe_session_id(session_id) {
        return None;
    }
    let dirs = std::fs::read_dir(projects).ok()?;
    let file_name = format!("{session_id}.jsonl");
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for dir_entry in dirs.flatten() {
        let path = dir_entry.path().join(&file_name);
        if !path.is_file() {
            continue;
        }
        let modified = std::fs::metadata(&path)
            .and_then(|meta| meta.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let replace = match &best {
            None => true,
            Some((best_time, best_path)) => {
                modified > *best_time || (modified == *best_time && path < *best_path)
            }
        };
        if replace {
            best = Some((modified, path));
        }
    }
    best.map(|(_, path)| path)
}

/// 某条会话正文的定位：正文文件名可能取 `runtime_session_id`（实测与 id 相同，留兼容）。
fn resolve_jsonl(
    projects: &Path,
    row: &HashMap<String, Value>,
    conversation_id: &str,
) -> Option<(PathBuf, String)> {
    let runtime = row
        .get("runtime_session_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(runtime) = runtime {
        if runtime != conversation_id {
            if let Some(path) = locate_jsonl(projects, runtime) {
                return Some((path, runtime.to_string()));
            }
        }
    }
    locate_jsonl(projects, conversation_id).map(|path| (path, conversation_id.to_string()))
}

// ---------------------------------------------------------------------------
// 会话列表（复制 / 关联对话框的来源账号列表）
// ---------------------------------------------------------------------------

struct ConversationView {
    title: String,
    workspace: String,
    workspace_label: String,
    created_at: i64,
    updated_at: i64,
    is_playground: bool,
    kind: String,
}

fn non_empty(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

fn conversation_view(row: &HashMap<String, Value>) -> ConversationView {
    let custom = non_empty(row.get("custom_title"));
    let plain = non_empty(row.get("title"));
    let title = if !custom.is_empty() {
        custom
    } else if !plain.is_empty() {
        plain
    } else {
        "(无标题)".to_string()
    };
    let workspace = non_empty(row.get("workspace"));
    let display = non_empty(row.get("workspace_display_name"));
    let workspace_label = if display.is_empty() {
        basename(&workspace)
    } else {
        display
    };
    let created_at = row.get("created_at").and_then(Value::as_i64).unwrap_or(0);
    let last_message_at = row
        .get("last_message_at")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let updated_at = if last_message_at > 0 {
        last_message_at
    } else {
        created_at
    };
    ConversationView {
        title,
        workspace,
        workspace_label,
        created_at,
        updated_at,
        is_playground: row.get("is_playground").and_then(Value::as_i64) == Some(1),
        kind: non_empty(row.get("type")),
    }
}

fn session_from_row(row: &HashMap<String, Value>, history: &HashSet<String>) -> Option<Value> {
    let id = row
        .get("id")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    if !is_safe_session_id(&id) {
        return None;
    }
    if row.get("deleted_at").is_some_and(|value| !value.is_null()) {
        return None;
    }
    let view = conversation_view(row);
    let mut has_history = history.contains(&id);
    if !has_history {
        if let Some(runtime) = row
            .get("runtime_session_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            has_history = history.contains(runtime);
        }
    }
    Some(json!({
        "id": id,
        "title": view.title,
        "cwd": view.workspace,
        "workspaceHash": view.workspace_label,
        "createdAt": view.created_at,
        "updatedAt": view.updated_at,
        "hasHistory": has_history,
        "isPlayground": view.is_playground,
        "type": view.kind,
    }))
}

/// 列出 CodeBuddy 国内版某账号（`conversations.user_id`）的会话。
pub fn list_sessions_for_uid(uid: &str) -> Value {
    match data_root() {
        Some(root) => list_sessions_at(&root, uid),
        None => json!({
            "sourceUid": uid,
            "sessions": [],
            "skipped": 0,
            "dataRoot": Value::Null,
        }),
    }
}

/// [`list_sessions_for_uid`] 的可测实现：显式传入 `~/.codebuddy` 等价目录。
///
/// 返回 `{ sourceUid, sessions: [{ id, title, cwd, workspaceHash, createdAt, updatedAt,
/// hasHistory, isPlayground, type }], skipped: 0, dataRoot }`。
pub fn list_sessions_at(root: &Path, uid: &str) -> Value {
    let data_root_text = root.to_string_lossy().into_owned();
    let mut sessions: Vec<Value> = Vec::new();
    if !is_safe_uid(uid) {
        return json!({
            "sourceUid": uid,
            "sessions": sessions,
            "skipped": 0,
            "dataRoot": data_root_text,
        });
    }
    let db = db_path(root);
    if db.is_file() {
        let history = jsonl_index(&projects_path(root));
        if let Some(conn) = open_db(&db, true) {
            if table_exists(&conn, CONVERSATIONS_TABLE) {
                let params: [&dyn rusqlite::ToSql; 1] = [&uid];
                if let Ok(rows) = query_maps(
                    &conn,
                    "SELECT * FROM conversations WHERE user_id = ?1",
                    &params,
                ) {
                    for row in &rows {
                        if let Some(session) = session_from_row(row, &history) {
                            sessions.push(session);
                        }
                    }
                }
            }
        }
    }
    let updated = |value: &Value| value.get("updatedAt").and_then(Value::as_i64).unwrap_or(0);
    let id_of = |value: &Value| {
        value
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    sessions.sort_by(|left, right| {
        updated(right)
            .cmp(&updated(left))
            .then_with(|| id_of(left).cmp(&id_of(right)))
    });
    json!({
        "sourceUid": uid,
        "sessions": sessions,
        "skipped": 0,
        "dataRoot": data_root_text,
    })
}

// ---------------------------------------------------------------------------
// 会话组详情用的成员快照
// ---------------------------------------------------------------------------

fn load_conversation(
    conn: &Connection,
    uid: &str,
    session_id: &str,
) -> Result<Option<HashMap<String, Value>>, String> {
    let params: [&dyn rusqlite::ToSql; 2] = [&session_id, &uid];
    let rows = query_maps(
        conn,
        "SELECT * FROM conversations WHERE id = ?1 AND user_id = ?2",
        &params,
    )?;
    Ok(rows
        .into_iter()
        .find(|row| row.get("deleted_at").is_none_or(Value::is_null)))
}

fn read_conversation_row(db: &Path, uid: &str, session_id: &str) -> Option<HashMap<String, Value>> {
    if !db.is_file() || !is_safe_session_id(session_id) {
        return None;
    }
    let conn = open_db(db, true)?;
    if !table_exists(&conn, CONVERSATIONS_TABLE) {
        return None;
    }
    load_conversation(&conn, uid, session_id).ok().flatten()
}

/// 某账号某会话的正文状态（按会话 id 扫 `projects/*`）。
pub fn session_content_state(session_id: &str) -> ContentState {
    match data_root() {
        Some(root) => session_content_state_in(&projects_path(&root), session_id),
        None => ContentState::Unavailable("未找到 CodeBuddy 国内版会话数据目录".to_string()),
    }
}

fn session_content_state_in(projects: &Path, session_id: &str) -> ContentState {
    match locate_jsonl(projects, session_id) {
        Some(path) => session_link::read_content_snapshot(&path, session_id),
        None => ContentState::Missing,
    }
}

/// 会话组成员快照：`(标题, 项目标签, 最近活动时间, 正文状态)`。
///
/// 与 WorkBuddy / VS Code 侧同构：会话行不在（被删 / 未同步）时标题回落占位文案、正文
/// 记为 `Missing`。
pub fn member_snapshot_at(
    root: &Path,
    uid: &str,
    session_id: &str,
) -> (String, String, i64, ContentState) {
    let Some(row) = read_conversation_row(&db_path(root), uid, session_id) else {
        return (
            "会话标题暂不可用".to_string(),
            String::new(),
            0,
            ContentState::Missing,
        );
    };
    let view = conversation_view(&row);
    let project = basename(&view.workspace);
    let content = session_content_state_in(&projects_path(root), session_id);
    (
        view.title,
        if project.is_empty() {
            String::new()
        } else {
            format!("项目 {project}")
        },
        view.updated_at,
        content,
    )
}

// ---------------------------------------------------------------------------
// 复制
// ---------------------------------------------------------------------------

struct PreparedCopy {
    old_id: String,
    new_id: String,
    workspace_label: String,
    title: String,
    updated_at: i64,
    runtime_provider: String,
    row: HashMap<String, Value>,
    source_path: PathBuf,
    source_stem: String,
    snapshot: ContentSnapshot,
}

fn unique_backup_path(dir: &Path, file_name: &str) -> PathBuf {
    let first = dir.join(file_name);
    if !first.exists() {
        return first;
    }
    let stem = file_name.strip_suffix(".db").unwrap_or(file_name);
    for index in 1..1000 {
        let candidate = dir.join(format!("{stem}-{index}.db"));
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{stem}-{}", uuid::Uuid::new_v4().simple()))
}

/// SQLite 在线备份 API 生成一致性快照，并核验 `quick_check` 与 `conversations` 表存在。
fn snapshot_db(source: &Path, dest: &Path) -> Result<(), String> {
    if !source.is_file() {
        return Err("会话数据不存在，无法备份".to_string());
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|error| format!("创建备份目录失败：{error}"))?;
    }
    if dest.exists() {
        return Err("备份数据库已存在同名文件，未覆盖".to_string());
    }
    let src = open_db(source, false).ok_or_else(|| "会话数据库无法打开，未复制".to_string())?;
    {
        let mut dst =
            Connection::open(dest).map_err(|error| format!("备份数据库创建失败：{error}"))?;
        let backup = rusqlite::backup::Backup::new(&src, &mut dst)
            .map_err(|error| format!("数据库快照初始化失败：{error}"))?;
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            match backup.step(1024) {
                Ok(rusqlite::backup::StepResult::Done) => break,
                Ok(rusqlite::backup::StepResult::Busy)
                | Ok(rusqlite::backup::StepResult::Locked) => {
                    if std::time::Instant::now() >= deadline {
                        return Err("数据库快照超时（数据库被占用），未复制".to_string());
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                Ok(_) => {}
                Err(error) => return Err(format!("数据库快照失败：{error}")),
            }
        }
    }
    verify_db_snapshot(dest)
}

fn verify_db_snapshot(path: &Path) -> Result<(), String> {
    let conn =
        open_db(path, true).ok_or_else(|| "备份数据库无法回读，未按备份成功处理".to_string())?;
    let check: String = conn
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .map_err(|error| format!("备份数据库完整性校验失败：{error}"))?;
    if check != "ok" {
        return Err(format!("备份数据库完整性校验未通过：{check}"));
    }
    if !table_exists(&conn, CONVERSATIONS_TABLE) {
        return Err("备份数据库缺少 conversations 表，未按备份成功处理".to_string());
    }
    Ok(())
}

/// 把勾选的会话复制到目标账号（新 id、加法）。返回复制报告。
///
/// 逐条隔离：单条失败回滚该条的 JSONL 与 DB 行并记入 `errors[]`，继续其余条目。
/// 任何写入之前先做整库在线备份（失败即整批拒绝）。
pub fn copy_sessions_at(
    root: &Path,
    backup_root: &Path,
    source_uid: &str,
    target_uid: &str,
    session_ids: &[String],
) -> Result<Value, String> {
    copy_sessions_inner(
        root,
        backup_root,
        source_uid,
        target_uid,
        session_ids,
        codebuddy_cn_ide::is_codebuddy_cn_running(),
    )
}

pub(crate) fn copy_sessions_inner(
    root: &Path,
    backup_root: &Path,
    source_uid: &str,
    target_uid: &str,
    session_ids: &[String],
    client_running: bool,
) -> Result<Value, String> {
    if !is_safe_uid(source_uid) {
        return Err("来源账号 uid 非法".to_string());
    }
    if !is_safe_uid(target_uid) {
        return Err("目标账号 uid 非法".to_string());
    }
    if source_uid == target_uid {
        return Err("来源账号与目标账号相同，无需复制会话".to_string());
    }
    if session_ids.is_empty() {
        return Err("缺少要复制的会话".to_string());
    }
    let db = db_path(root);
    if !db.is_file() {
        return Err("未找到 CodeBuddy 国内版会话数据库（~/.codebuddy/codebuddy.db）".to_string());
    }
    let projects = projects_path(root);
    let mut conn =
        open_db(&db, false).ok_or_else(|| "CodeBuddy 国内版会话数据库无法打开".to_string())?;
    if !table_exists(&conn, CONVERSATIONS_TABLE) {
        return Err("CodeBuddy 国内版会话数据库缺少 conversations 表".to_string());
    }

    let mut skipped: Vec<Value> = Vec::new();
    let mut already_linked: Vec<Value> = Vec::new();
    let mut errors: Vec<Value> = Vec::new();
    let mut items: Vec<PreparedCopy> = Vec::new();

    // 目标账号已有的同源副本（fork_source_id = 来源会话 id）→ 已复制过，不重复建。
    let existing_by_source = existing_copies_by_source(&conn, target_uid);

    for session_id in session_ids {
        let trimmed = session_id.trim();
        if !is_safe_session_id(trimmed) {
            errors.push(json!({ "id": session_id, "error": "会话 id 非法" }));
            continue;
        }
        if let Some(existing_id) = existing_by_source.get(trimmed) {
            already_linked.push(json!({
                "id": trimmed,
                "sessionId": existing_id,
                "groupId": Value::Null,
            }));
            continue;
        }
        let row = match load_conversation(&conn, source_uid, trimmed) {
            Ok(Some(row)) => row,
            Ok(None) => {
                skipped.push(json!({ "id": trimmed, "error": "来源会话不存在或已删除" }));
                continue;
            }
            Err(error) => {
                errors
                    .push(json!({ "id": trimmed, "error": format!("读取来源会话失败：{error}") }));
                continue;
            }
        };
        let Some((source_path, source_stem)) = resolve_jsonl(&projects, &row, trimmed) else {
            skipped.push(json!({ "id": trimmed, "error": "来源会话正文文件不存在" }));
            continue;
        };
        let snapshot = match session_link::read_content_snapshot(&source_path, &source_stem) {
            ContentState::Ready(snapshot) => snapshot,
            ContentState::Missing => {
                skipped.push(json!({ "id": trimmed, "error": "来源会话正文文件不存在" }));
                continue;
            }
            ContentState::Unavailable(reason) => {
                skipped.push(
                    json!({ "id": trimmed, "error": format!("来源会话内容无法确认：{reason}") }),
                );
                continue;
            }
        };
        let view = conversation_view(&row);
        items.push(PreparedCopy {
            old_id: trimmed.to_string(),
            new_id: uuid::Uuid::new_v4().to_string(),
            workspace_label: view.workspace_label,
            title: view.title,
            updated_at: view.updated_at,
            runtime_provider: non_empty(row.get("runtime_provider")),
            row,
            source_path,
            source_stem,
            snapshot,
        });
    }
    if items.is_empty() {
        if already_linked.is_empty() {
            return Err("勾选的会话都没有可复制的内容".to_string());
        }
        // 全部勾选的会话在目标账号已有同源副本：不写任何东西，直接如实报告「已复制过」。
        return Ok(json!({
            "sourceUid": source_uid,
            "targetUid": target_uid,
            "copied": [],
            "alreadyLinked": already_linked,
            "skipped": skipped,
            "errors": errors,
        }));
    }
    if client_running {
        return Err(CLIENT_RUNNING_ERROR.to_string());
    }

    // 写入前整库备份（失败即整批拒绝；用户可据此人工回滚）。
    std::fs::create_dir_all(backup_root).map_err(|error| format!("创建备份目录失败：{error}"))?;
    let backup_file = unique_backup_path(backup_root, DB_FILE);
    snapshot_db(&db, &backup_file)?;

    session_backup::ensure_full_synchronous(&conn)?;
    let target_columns = table_columns(&conn, CONVERSATIONS_TABLE);
    let has_runtime_sources = table_exists(&conn, RUNTIME_SOURCES_TABLE);
    let now = now_ms();

    let mut copied: Vec<Value> = Vec::new();
    for item in &items {
        let new_id = item.new_id.clone();
        let dest_path = item.source_path.with_file_name(format!("{new_id}.jsonl"));
        let outcome: Result<(), String> = (|| {
            if dest_path.exists() {
                return Err("目标会话文件已存在，未覆盖".to_string());
            }
            let text = item.snapshot.text.replace(&item.source_stem, &new_id);
            if let Some(parent) = dest_path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| format!("创建项目目录失败：{error}"))?;
            }
            session_backup::durable_write_str(&dest_path, &text)
                .map_err(|error| format!("写入会话正文失败：{error}"))?;

            let db_outcome = (|| -> Result<(), String> {
                let tx = conn
                    .transaction()
                    .map_err(|error| format!("开启数据库事务失败：{error}"))?;
                insert_conversation_row(&tx, &target_columns, item, target_uid, now)?;
                if has_runtime_sources {
                    copy_runtime_sources(
                        &tx,
                        source_uid,
                        target_uid,
                        &item.old_id,
                        &new_id,
                        &item.runtime_provider,
                        now,
                    )?;
                }
                tx.commit()
                    .map_err(|error| format!("提交数据库事务失败：{error}"))?;
                Ok(())
            })();
            if let Err(error) = db_outcome {
                let _ = std::fs::remove_file(&dest_path);
                return Err(error);
            }

            let row_check = verify_copied_conversation(&conn, &new_id, target_uid, &item.old_id);
            let content_ok = match session_link::read_content_snapshot(&dest_path, &new_id) {
                ContentState::Ready(snapshot) => {
                    snapshot.normalized.line_digests == item.snapshot.normalized.line_digests
                }
                ContentState::Missing => false,
                ContentState::Unavailable(reason) => {
                    return Err(format!("副本正文回读失败：{reason}"));
                }
            };
            if let Err(error) = row_check {
                rollback_copied_row(&conn, &new_id, has_runtime_sources);
                let _ = std::fs::remove_file(&dest_path);
                return Err(error);
            }
            if !content_ok {
                rollback_copied_row(&conn, &new_id, has_runtime_sources);
                let _ = std::fs::remove_file(&dest_path);
                return Err("副本正文与来源内容不一致，已回退本次复制".to_string());
            }
            Ok(())
        })();
        match outcome {
            Ok(()) => copied.push(json!({
                "oldId": item.old_id,
                "newId": item.new_id,
                "workspaceHash": item.workspace_label,
                "title": item.title,
                "updatedAt": item.updated_at,
                "outcome": "copied",
            })),
            Err(error) => errors.push(json!({ "id": item.old_id, "error": error })),
        }
    }

    Ok(json!({
        "sourceUid": source_uid,
        "targetUid": target_uid,
        "copied": copied,
        "alreadyLinked": already_linked,
        "skipped": skipped,
        "errors": errors,
        "backup": backup_file.to_string_lossy(),
    }))
}

fn existing_copies_by_source(conn: &Connection, target_uid: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let columns = table_columns(conn, CONVERSATIONS_TABLE);
    if !columns.iter().any(|column| column == "fork_source_id") {
        return map;
    }
    let params: [&dyn rusqlite::ToSql; 1] = [&target_uid];
    let Ok(rows) = query_maps(
        conn,
        "SELECT id, fork_source_id, deleted_at FROM conversations WHERE user_id = ?1 AND fork_source_id IS NOT NULL",
        &params,
    ) else {
        return map;
    };
    for row in rows {
        if row.get("deleted_at").is_some_and(|value| !value.is_null()) {
            continue;
        }
        if let (Some(source), Some(id)) = (
            row.get("fork_source_id").and_then(Value::as_str),
            row.get("id").and_then(Value::as_str),
        ) {
            map.entry(source.to_string())
                .or_insert_with(|| id.to_string());
        }
    }
    map
}

fn insert_conversation_row(
    conn: &Connection,
    target_columns: &[String],
    item: &PreparedCopy,
    target_uid: &str,
    now: i64,
) -> Result<(), String> {
    let mut columns: Vec<String> = Vec::with_capacity(target_columns.len());
    let mut values: Vec<SqlValue> = Vec::with_capacity(target_columns.len());
    for column in target_columns {
        let Some(source_value) = item.row.get(column) else {
            continue;
        };
        let value = match column.as_str() {
            "id" => SqlValue::Text(item.new_id.clone()),
            "user_id" => SqlValue::Text(target_uid.to_string()),
            "runtime_session_id" => SqlValue::Text(item.new_id.clone()),
            "created_at" | "last_message_at" => SqlValue::Integer(now),
            "pinned" => SqlValue::Integer(0),
            "pinned_at" | "pinned_changed_at" => SqlValue::Null,
            "deleted_at" | "archived_at" | "fork_source_request_id" => SqlValue::Null,
            "revision" => SqlValue::Integer(0),
            "fork_source_id" => SqlValue::Text(item.old_id.clone()),
            "discovery_empty" => SqlValue::Integer(0),
            _ => json_to_sql(source_value),
        };
        columns.push(column.clone());
        values.push(value);
    }
    let placeholders = vec!["?"; columns.len()].join(", ");
    let sql = format!(
        "INSERT INTO conversations ({}) VALUES ({placeholders})",
        columns.join(", ")
    );
    let params: Vec<&dyn rusqlite::ToSql> = values
        .iter()
        .map(|value| value as &dyn rusqlite::ToSql)
        .collect();
    conn.execute(&sql, params.as_slice())
        .map_err(|error| format!("会话记录保存失败：{error}"))?;
    Ok(())
}

fn copy_runtime_sources(
    conn: &Connection,
    source_uid: &str,
    target_uid: &str,
    old_id: &str,
    new_id: &str,
    runtime_provider: &str,
    now: i64,
) -> Result<(), String> {
    let columns = table_columns(conn, RUNTIME_SOURCES_TABLE);
    if columns.is_empty() {
        return Ok(());
    }
    let params: [&dyn rusqlite::ToSql; 2] = [&old_id, &source_uid];
    let rows = query_maps(
        conn,
        "SELECT * FROM conversation_runtime_sources WHERE conversation_id = ?1 AND user_id = ?2",
        &params,
    )?;
    if rows.is_empty() {
        // 源会话属于 CLI 运行时（cbc）却没有登记行（实测存在）：新副本补一条同形态登记，
        // 让客户端能把运行时会话重新挂到副本上；codebuddy-ide-4 等不补。
        let needed = [
            "authority",
            "provider",
            "runtime_session_id",
            "conversation_id",
        ];
        if runtime_provider == "cbc"
            && needed
                .iter()
                .all(|name| columns.iter().any(|column| column == name))
        {
            conn.execute(
                "INSERT INTO conversation_runtime_sources (user_id, authority, provider, runtime_session_id, conversation_id, registered_at) VALUES (?1, '', 'cbc', ?2, ?2, ?3)",
                rusqlite::params![target_uid, new_id, now],
            )
            .map_err(|error| format!("运行时会话登记保存失败：{error}"))?;
        }
        return Ok(());
    }
    for row in rows {
        let mut cols: Vec<String> = Vec::with_capacity(columns.len());
        let mut vals: Vec<SqlValue> = Vec::with_capacity(columns.len());
        for column in &columns {
            let Some(source_value) = row.get(column) else {
                continue;
            };
            let value = match column.as_str() {
                "user_id" => SqlValue::Text(target_uid.to_string()),
                "runtime_session_id" | "conversation_id" => SqlValue::Text(new_id.to_string()),
                "registered_at" => SqlValue::Integer(now),
                _ => json_to_sql(source_value),
            };
            cols.push(column.clone());
            vals.push(value);
        }
        let placeholders = vec!["?"; cols.len()].join(", ");
        let sql = format!(
            "INSERT INTO conversation_runtime_sources ({}) VALUES ({placeholders})",
            cols.join(", ")
        );
        let params: Vec<&dyn rusqlite::ToSql> = vals
            .iter()
            .map(|value| value as &dyn rusqlite::ToSql)
            .collect();
        conn.execute(&sql, params.as_slice())
            .map_err(|error| format!("运行时会话登记保存失败：{error}"))?;
    }
    Ok(())
}

fn verify_copied_conversation(
    conn: &Connection,
    new_id: &str,
    target_uid: &str,
    source_id: &str,
) -> Result<(), String> {
    let params: [&dyn rusqlite::ToSql; 1] = [&new_id];
    let rows = query_maps(conn, "SELECT * FROM conversations WHERE id = ?1", &params)?;
    let row = rows
        .first()
        .ok_or_else(|| "会话记录保存后不可见，未按成功处理".to_string())?;
    if row.get("user_id").and_then(Value::as_str) != Some(target_uid) {
        return Err("会话记录归属校验失败：user_id 不是目标账号".to_string());
    }
    if row.get("deleted_at").is_some_and(|value| !value.is_null()) {
        return Err("会话记录保存后被标记为已删除".to_string());
    }
    if row.contains_key("fork_source_id")
        && row.get("fork_source_id").and_then(Value::as_str) != Some(source_id)
    {
        return Err("会话记录同源标识校验失败".to_string());
    }
    if row.contains_key("runtime_session_id")
        && row.get("runtime_session_id").and_then(Value::as_str) != Some(new_id)
    {
        return Err("会话运行时会话标识校验失败".to_string());
    }
    Ok(())
}

fn rollback_copied_row(conn: &Connection, new_id: &str, has_runtime_sources: bool) {
    let _ = conn.execute(
        "DELETE FROM conversations WHERE id = ?1",
        rusqlite::params![new_id],
    );
    if has_runtime_sources {
        let _ = conn.execute(
            "DELETE FROM conversation_runtime_sources WHERE conversation_id = ?1",
            rusqlite::params![new_id],
        );
    }
}

// ---------------------------------------------------------------------------
// 复制成功后登记「源 ↔ 副本」关联（组 / 成员 / 配对基线）
// ---------------------------------------------------------------------------

fn value_uid(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|uid| !uid.is_empty())
        .map(str::to_string)
}

/// 账号 id（展示用）与档位：按 uid 反查账号库（唯一命中才采用）。
fn account_metadata_for_uid(
    paths: &SessionPaths,
    uid: &str,
) -> (Option<String>, Option<WbVariant>) {
    let mut matches = WbVariant::ALL.into_iter().filter_map(|variant| {
        let file = paths
            .store_root
            .join(region_spec(variant.region()).accounts_filename);
        account::load_accounts_from_path(&file)
            .into_iter()
            .find(|account| account.get("uid").and_then(Value::as_str) == Some(uid))
            .map(|account| (account::get_str(&account, "id"), Some(variant)))
    });
    match matches.next() {
        Some(found) if matches.next().is_none() => found,
        _ => (None, None),
    }
}

/// 为本次复制成功的会话登记「源 ↔ 副本」关联，返回逐条失败原因。
///
/// 登记失败不回滚复制（复制已完成、文件已落盘）：失败原因由调用方并入 `linkErrors[]`。
pub fn register_copied_sessions(
    paths: &SessionPaths,
    expected_group: Option<&str>,
    report: &Value,
) -> Vec<Value> {
    match data_root() {
        Some(root) => register_copied_sessions_at(&root, paths, expected_group, report),
        None => vec![json!({ "error": "未找到 CodeBuddy 国内版会话数据目录，未能建立会话关联" })],
    }
}

pub(crate) fn register_copied_sessions_at(
    root: &Path,
    paths: &SessionPaths,
    expected_group: Option<&str>,
    report: &Value,
) -> Vec<Value> {
    let source_uid = value_uid(report, "sourceUid");
    let target_uid = value_uid(report, "targetUid");
    let (Some(source_uid), Some(target_uid)) = (source_uid, target_uid) else {
        return vec![json!({ "error": "复制报告缺少账号信息，未能建立会话关联" })];
    };
    if !is_safe_uid(&source_uid) || !is_safe_uid(&target_uid) || source_uid == target_uid {
        return vec![json!({ "error": "复制报告的账号身份无效，未能建立会话关联" })];
    }
    let copied = report
        .get("copied")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut errors: Vec<Value> = Vec::new();
    for item in &copied {
        let old_id = item.get("oldId").and_then(Value::as_str);
        let new_id = item.get("newId").and_then(Value::as_str);
        let (Some(old_id), Some(new_id)) = (old_id, new_id) else {
            errors.push(json!({ "error": "复制报告条目缺少会话信息，未能建立会话关联" }));
            continue;
        };
        if let Err(error) = register_one(
            root,
            paths,
            expected_group,
            &source_uid,
            &target_uid,
            old_id,
            new_id,
        ) {
            errors.push(json!({ "conversationId": old_id, "error": error }));
        }
    }
    errors
}

fn ready_snapshot(
    projects: &Path,
    session_id: &str,
    what: &str,
) -> Result<ContentSnapshot, String> {
    let Some(path) = locate_jsonl(projects, session_id) else {
        return Err(format!("已复制但找不到{what}内容，未建立关联"));
    };
    match session_link::read_content_snapshot(&path, session_id) {
        ContentState::Ready(snapshot) => Ok(snapshot),
        ContentState::Missing => Err(format!("已复制但找不到{what}内容，未建立关联")),
        ContentState::Unavailable(reason) => Err(format!("内容无法确认（{reason}），未建立关联")),
    }
}

fn ensure_member(
    group: &mut LinkGroup,
    uid: &str,
    session_id: &str,
    account_id: Option<String>,
    variant: WbVariant,
) -> String {
    match session_link::find_member(group, uid, session_id).map(|member| member.member_id.clone()) {
        Some(member_id) => {
            session_link::set_member_state(group, &member_id, MemberState::Active);
            if let Some(member) = group
                .members
                .iter_mut()
                .find(|member| member.member_id == member_id)
            {
                member.variant = Some(variant);
            }
            member_id
        }
        None => {
            let member_id = uuid::Uuid::new_v4().to_string();
            session_link::add_active_member(
                group,
                LinkMember {
                    member_id: member_id.clone(),
                    account_id,
                    uid: uid.to_string(),
                    session_id: session_id.to_string(),
                    variant: Some(variant),
                    state: MemberState::Active,
                    linked_at: now_ms(),
                    last_synced_at: None,
                },
            );
            member_id
        }
    }
}

/// 登记单个副本：核对双方归一化摘要一致 → 写组 / 成员 / 配对基线（同一存储写内完成）。
#[allow(clippy::too_many_arguments)]
fn register_one(
    root: &Path,
    paths: &SessionPaths,
    expected_group: Option<&str>,
    source_uid: &str,
    target_uid: &str,
    source_id: &str,
    target_id: &str,
) -> Result<(), String> {
    let projects = projects_path(root);
    let source_content = ready_snapshot(&projects, source_id, "来源")?;
    let target_content = ready_snapshot(&projects, target_id, "副本")?;
    if source_content.normalized.line_digests != target_content.normalized.line_digests {
        return Err("已复制但副本内容与来源不一致，未建立关联".to_string());
    }
    let normalized = source_content.normalized.clone();
    let (source_account_id, _) = account_metadata_for_uid(paths, source_uid);
    let (target_account_id, _) = account_metadata_for_uid(paths, target_uid);
    let variant = WbVariant::Cn;
    let (source_uid, target_uid) = (source_uid.to_string(), target_uid.to_string());
    let (source_id, target_id) = (source_id.to_string(), target_id.to_string());
    let expected_group = expected_group.map(str::to_string);
    session_link::with_link_store_write(paths, move |store| {
        let index = match expected_group.as_deref() {
            Some(group_id) => store
                .groups
                .iter()
                .position(|group| group.id == group_id && group.variant == variant)
                .ok_or_else(|| "会话关联组不存在".to_string())?,
            None => {
                // 同一逻辑会话复用同一组：先按来源成员精确匹配，再按目标成员匹配，都没有才新建。
                let by_source = store.groups.iter().position(|group| {
                    group.variant == variant
                        && group.members.iter().any(|member| {
                            member.uid == source_uid && member.session_id == source_id
                        })
                });
                match by_source {
                    Some(index) => index,
                    None => {
                        let by_target = store.groups.iter().position(|group| {
                            group.variant == variant
                                && group.members.iter().any(|member| {
                                    member.uid == target_uid && member.session_id == target_id
                                })
                        });
                        match by_target {
                            Some(index) => index,
                            None => {
                                store.groups.push(LinkGroup {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    variant,
                                    created_at: now_ms(),
                                    members: Vec::new(),
                                    pair_bases: Vec::new(),
                                });
                                store.groups.len() - 1
                            }
                        }
                    }
                }
            }
        };
        let group = &mut store.groups[index];
        let source_member_id = ensure_member(
            group,
            &source_uid,
            &source_id,
            source_account_id.clone(),
            variant,
        );
        let target_member_id = ensure_member(
            group,
            &target_uid,
            &target_id,
            target_account_id.clone(),
            variant,
        );
        // 复制完成时的双方内容即共同基线。
        let baseline_ref = uuid::Uuid::new_v4().to_string();
        session_link::save_baseline(paths, &baseline_ref, &normalized)?;
        session_link::set_pair_base(
            group,
            &source_member_id,
            &target_member_id,
            &baseline_ref,
            NORMALIZATION_VERSION,
        );
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const SOURCE_UID: &str = "uid-source-a";
    const TARGET_UID: &str = "uid-target-b";
    const THIRD_UID: &str = "uid-third-c";
    const FOURTH_UID: &str = "uid-fourth-d";
    const SESSION_A: &str = "11111111-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    const SESSION_B: &str = "22222222-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    const PROJECT_DIR: &str = "E-codes-demo";
    const WORKSPACE: &str = "e:\\codes\\demo";

    fn fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(PROJECTS_DIR)).unwrap();
        let conn = Connection::open(db_path(dir.path())).unwrap();
        conn.execute_batch(
            "CREATE TABLE conversations (
                id TEXT PRIMARY KEY, user_id TEXT NOT NULL, workspace TEXT NOT NULL,
                display_cwd TEXT,
                workspace_key TEXT, workspace_uri TEXT, workspace_authority TEXT,
                workspace_display_name TEXT,
                type TEXT NOT NULL DEFAULT 'craft', title TEXT NOT NULL DEFAULT '', custom_title TEXT,
                created_at INTEGER NOT NULL, last_message_at INTEGER NOT NULL,
                pinned INTEGER NOT NULL DEFAULT 0, pinned_at INTEGER,
                deleted_at INTEGER, archived_at INTEGER, status TEXT NOT NULL DEFAULT 'Pending',
                is_playground INTEGER NOT NULL DEFAULT 0, revision INTEGER NOT NULL DEFAULT 0,
                updated_by TEXT, runtime_provider TEXT, runtime_session_id TEXT,
                fork_source_id TEXT, fork_source_request_id TEXT,
                discovery_empty INTEGER NOT NULL DEFAULT 0, pinned_changed_at INTEGER);
            CREATE TABLE conversation_runtime_sources (
                user_id TEXT NOT NULL, authority TEXT NOT NULL, provider TEXT NOT NULL,
                runtime_session_id TEXT NOT NULL, conversation_id TEXT NOT NULL,
                registered_at INTEGER NOT NULL,
                PRIMARY KEY (user_id, authority, provider, runtime_session_id));",
        )
        .unwrap();
        dir
    }

    fn insert_session(
        conn: &Connection,
        id: &str,
        uid: &str,
        title: &str,
        custom_title: Option<&str>,
        at: i64,
        deleted: bool,
        provider: &str,
    ) {
        conn.execute(
            "INSERT INTO conversations (id, user_id, workspace, display_cwd, workspace_key, workspace_uri, workspace_authority, workspace_display_name, type, title, custom_title, created_at, last_message_at, pinned, pinned_at, deleted_at, archived_at, status, is_playground, revision, updated_by, runtime_provider, runtime_session_id, fork_source_id, fork_source_request_id, discovery_empty, pinned_changed_at) VALUES (?1, ?2, ?3, NULL, 'uri-v1:file:///w', NULL, NULL, 'demo', 'craft', ?4, ?5, ?6, ?6, 0, NULL, ?7, NULL, 'Completed', 0, 7, 'ide', ?8, ?1, NULL, NULL, 0, NULL)",
            rusqlite::params![
                id,
                uid,
                WORKSPACE,
                title,
                custom_title,
                at,
                deleted.then_some(at + 1),
                provider
            ],
        )
        .unwrap();
    }

    fn write_jsonl(root: &Path, id: &str) -> PathBuf {
        let dir = root.join(PROJECTS_DIR).join(PROJECT_DIR);
        fs::create_dir_all(&dir).unwrap();
        let text = format!(
            "{}\n{}\n{}\n",
            json!({"id": "m1", "type": "message", "role": "user", "content": [{"type": "input_text", "text": "你好"}], "sessionId": id}),
            json!({"type": "ai-title", "aiTitle": "t", "sessionId": id}),
            json!({"type": "file-history-snapshot", "_meta": {"baggage": format!("codebuddy.session_id={id}")}}),
        );
        let path = dir.join(format!("{id}.jsonl"));
        fs::write(&path, text).unwrap();
        path
    }

    fn jsonl_path(root: &Path, id: &str) -> PathBuf {
        root.join(PROJECTS_DIR)
            .join(PROJECT_DIR)
            .join(format!("{id}.jsonl"))
    }

    fn copy_fixture(dir: &tempfile::TempDir, ids: &[&str]) -> Value {
        let backup = dir.path().join("backups").join("run1");
        let session_ids: Vec<String> = ids.iter().map(|id| id.to_string()).collect();
        copy_sessions_inner(
            dir.path(),
            &backup,
            SOURCE_UID,
            TARGET_UID,
            &session_ids,
            false,
        )
        .unwrap()
    }

    fn maps(
        conn: &Connection,
        sql: &str,
        params: &[&dyn rusqlite::ToSql],
    ) -> Vec<HashMap<String, Value>> {
        query_maps(conn, sql, params).unwrap()
    }

    fn store_paths_for(dir: &Path) -> SessionPaths {
        let store_root = dir.join("store");
        fs::create_dir_all(&store_root).unwrap();
        SessionPaths::for_codebuddy_ide_at(store_root)
    }

    #[test]
    fn list_reads_only_account_rows_with_titles_and_history() {
        let dir = fixture();
        let conn = Connection::open(db_path(dir.path())).unwrap();
        insert_session(
            &conn,
            "s-a1",
            SOURCE_UID,
            "计算 1+1",
            None,
            1_700_000_000_100,
            false,
            "cbc",
        );
        insert_session(
            &conn,
            "s-a2",
            SOURCE_UID,
            "",
            Some("自定义标题"),
            1_700_000_000_300,
            false,
            "cbc",
        );
        insert_session(
            &conn,
            "s-a3",
            SOURCE_UID,
            "已删除",
            None,
            1_700_000_000_400,
            true,
            "cbc",
        );
        insert_session(
            &conn,
            "s-b1",
            TARGET_UID,
            "别人的",
            None,
            1_700_000_000_500,
            false,
            "cbc",
        );
        write_jsonl(dir.path(), "s-a1");
        fs::write(jsonl_path(dir.path(), "s-a2"), "").unwrap();
        drop(conn);

        let list = list_sessions_at(dir.path(), SOURCE_UID);
        let sessions = list["sessions"].as_array().unwrap();
        assert_eq!(sessions.len(), 2, "{list}");
        // 按 updatedAt 降序；已删除行不出现
        assert_eq!(sessions[0]["id"], "s-a2");
        assert_eq!(sessions[0]["title"], "自定义标题");
        assert_eq!(sessions[0]["hasHistory"], false);
        assert_eq!(sessions[1]["id"], "s-a1");
        assert_eq!(sessions[1]["title"], "计算 1+1");
        assert_eq!(sessions[1]["cwd"], WORKSPACE);
        assert_eq!(sessions[1]["workspaceHash"], "demo");
        assert_eq!(sessions[1]["createdAt"], 1_700_000_000_100i64);
        assert_eq!(sessions[1]["updatedAt"], 1_700_000_000_100i64);
        assert_eq!(sessions[1]["hasHistory"], true);
        assert_eq!(sessions[1]["isPlayground"], false);
        assert_eq!(list["sourceUid"], SOURCE_UID);
        assert_eq!(list["skipped"], 0);
        assert!(list["dataRoot"].as_str().unwrap().len() > 0);

        let other = list_sessions_at(dir.path(), TARGET_UID);
        let other_sessions = other["sessions"].as_array().unwrap();
        assert_eq!(other_sessions.len(), 1);
        assert_eq!(other_sessions[0]["id"], "s-b1");
    }

    #[test]
    fn list_is_empty_for_missing_database_and_unsafe_uid() {
        let dir = tempfile::tempdir().unwrap();
        let list = list_sessions_at(dir.path(), SOURCE_UID);
        assert_eq!(list["sessions"].as_array().unwrap().len(), 0);
        assert_eq!(list["skipped"], 0);

        let unsafe_uid = list_sessions_at(dir.path(), "../escape");
        assert_eq!(unsafe_uid["sessions"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn member_snapshot_reports_title_project_and_content() {
        let dir = fixture();
        let conn = Connection::open(db_path(dir.path())).unwrap();
        insert_session(
            &conn,
            SESSION_A,
            SOURCE_UID,
            "计算 1+1",
            None,
            1_700_000_000_100,
            false,
            "cbc",
        );
        write_jsonl(dir.path(), SESSION_A);
        drop(conn);
        let (title, project, updated, content) =
            member_snapshot_at(dir.path(), SOURCE_UID, SESSION_A);
        assert_eq!(title, "计算 1+1");
        assert_eq!(project, "项目 demo");
        assert_eq!(updated, 1_700_000_000_100);
        assert!(matches!(content, ContentState::Ready(_)));
        // 不属于该账号的成员：行不存在 → 占位标题 + Missing
        let (title, project, updated, content) =
            member_snapshot_at(dir.path(), TARGET_UID, SESSION_A);
        assert_eq!(title, "会话标题暂不可用");
        assert!(project.is_empty());
        assert_eq!(updated, 0);
        assert_eq!(content, ContentState::Missing);
    }

    #[test]
    fn copy_inserts_target_row_and_rewrites_jsonl() {
        let dir = fixture();
        let conn = Connection::open(db_path(dir.path())).unwrap();
        insert_session(
            &conn,
            SESSION_A,
            SOURCE_UID,
            "计算 1+1",
            None,
            1_700_000_000_100,
            false,
            "cbc",
        );
        insert_session(
            &conn,
            SESSION_B,
            SOURCE_UID,
            "第二段会话",
            None,
            1_700_000_000_200,
            false,
            "cbc",
        );
        conn.execute(
            "INSERT INTO conversation_runtime_sources (user_id, authority, provider, runtime_session_id, conversation_id, registered_at) VALUES (?1, '', 'cbc', ?2, ?2, 5)",
            rusqlite::params![SOURCE_UID, SESSION_B],
        )
        .unwrap();
        write_jsonl(dir.path(), SESSION_A);
        let source_path_b = write_jsonl(dir.path(), SESSION_B);
        drop(conn);

        let report = copy_fixture(&dir, &[SESSION_A, SESSION_B]);
        let copied = report["copied"].as_array().unwrap();
        assert_eq!(copied.len(), 2, "{report}");
        assert!(report["errors"].as_array().unwrap().is_empty(), "{report}");
        assert!(report["skipped"].as_array().unwrap().is_empty(), "{report}");
        assert_eq!(copied[0]["oldId"], SESSION_A);
        assert_eq!(copied[0]["workspaceHash"], "demo");
        let new_a = copied[0]["newId"].as_str().unwrap().to_string();
        let new_b = copied[1]["newId"].as_str().unwrap().to_string();
        assert_ne!(new_a, SESSION_A);
        assert_ne!(new_a, new_b);

        let conn = Connection::open(db_path(dir.path())).unwrap();
        let target_rows = maps(
            &conn,
            "SELECT * FROM conversations WHERE user_id = ?1",
            &[&TARGET_UID],
        );
        assert_eq!(target_rows.len(), 2);
        let row_a = target_rows
            .iter()
            .find(|row| row["id"] == new_a.as_str())
            .unwrap();
        assert_eq!(row_a["user_id"], TARGET_UID);
        assert_eq!(row_a["fork_source_id"], SESSION_A);
        assert_eq!(row_a["runtime_session_id"], new_a.as_str());
        assert_eq!(row_a["title"], "计算 1+1");
        assert_eq!(row_a["workspace"], WORKSPACE);
        assert_eq!(row_a["pinned"], 0);
        assert!(row_a["pinned_at"].is_null());
        assert!(row_a["deleted_at"].is_null());
        assert!(row_a["archived_at"].is_null());
        assert_eq!(row_a["revision"], 0);
        assert!(row_a["last_message_at"].as_i64().unwrap() >= 1_700_000_000_000);

        // 源行保持原样（没被改写、没被删）
        let source_rows = maps(
            &conn,
            "SELECT * FROM conversations WHERE user_id = ?1",
            &[&SOURCE_UID],
        );
        assert_eq!(source_rows.len(), 2);
        assert!(source_rows
            .iter()
            .all(|row| row["fork_source_id"].is_null()));

        // conversation_runtime_sources：SESSION_B 源行随行复制；SESSION_A 是 cbc 但源无行 → 补一条
        let rs = maps(
            &conn,
            "SELECT * FROM conversation_runtime_sources WHERE user_id = ?1",
            &[&TARGET_UID],
        );
        assert_eq!(rs.len(), 2, "{rs:?}");
        let rs_a = rs
            .iter()
            .find(|row| row["conversation_id"] == new_a.as_str())
            .unwrap();
        assert_eq!(rs_a["provider"], "cbc");
        assert_eq!(rs_a["authority"], "");
        assert_eq!(rs_a["runtime_session_id"], new_a.as_str());
        let rs_b = rs
            .iter()
            .find(|row| row["conversation_id"] == new_b.as_str())
            .unwrap();
        assert_eq!(rs_b["runtime_session_id"], new_b.as_str());

        // 源正文未被改动；副本正文把旧会话 id 全部换成新 id，且归一化摘要与源一致
        assert!(fs::read_to_string(&source_path_b)
            .unwrap()
            .contains(SESSION_B));
        let dest_a = jsonl_path(dir.path(), &new_a);
        assert!(dest_a.is_file());
        let dest_text = fs::read_to_string(&dest_a).unwrap();
        assert!(!dest_text.contains(SESSION_A));
        assert!(dest_text.contains(&new_a));
        let ContentState::Ready(source_snap) =
            session_link::read_content_snapshot(&jsonl_path(dir.path(), SESSION_A), SESSION_A)
        else {
            panic!("源正文不可读");
        };
        let ContentState::Ready(copy_snap) = session_link::read_content_snapshot(&dest_a, &new_a)
        else {
            panic!("副本正文不可读");
        };
        assert_eq!(
            source_snap.normalized.line_digests,
            copy_snap.normalized.line_digests
        );

        // 写入前整库备份存在、可读且通过 quick_check
        let backup = PathBuf::from(report["backup"].as_str().unwrap());
        assert!(backup.is_file());
        let backup_conn = Connection::open(&backup).unwrap();
        let check: String = backup_conn
            .query_row("PRAGMA quick_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(check, "ok");
    }

    #[test]
    fn copy_second_run_reports_already_linked_without_writing() {
        let dir = fixture();
        let conn = Connection::open(db_path(dir.path())).unwrap();
        insert_session(
            &conn,
            SESSION_A,
            SOURCE_UID,
            "计算 1+1",
            None,
            1_700_000_000_100,
            false,
            "cbc",
        );
        write_jsonl(dir.path(), SESSION_A);
        drop(conn);
        let first = copy_fixture(&dir, &[SESSION_A]);
        let new_a = first["copied"][0]["newId"].as_str().unwrap().to_string();

        let backup = dir.path().join("backups").join("run2");
        let second = copy_sessions_inner(
            dir.path(),
            &backup,
            SOURCE_UID,
            TARGET_UID,
            &[SESSION_A.to_string()],
            false,
        )
        .unwrap();
        assert!(second["copied"].as_array().unwrap().is_empty());
        assert_eq!(second["alreadyLinked"].as_array().unwrap().len(), 1);
        assert_eq!(second["alreadyLinked"][0]["id"], SESSION_A);
        assert_eq!(second["alreadyLinked"][0]["sessionId"], new_a.as_str());
        assert!(!backup.exists());
        let conn = Connection::open(db_path(dir.path())).unwrap();
        let rows = maps(
            &conn,
            "SELECT id FROM conversations WHERE user_id = ?1",
            &[&TARGET_UID],
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], new_a.as_str());
    }

    #[test]
    fn copy_skips_sessions_without_content() {
        let dir = fixture();
        let conn = Connection::open(db_path(dir.path())).unwrap();
        insert_session(
            &conn,
            SESSION_A,
            SOURCE_UID,
            "没有正文",
            None,
            1,
            false,
            "cbc",
        );
        insert_session(
            &conn,
            SESSION_B,
            SOURCE_UID,
            "空正文",
            None,
            2,
            false,
            "cbc",
        );
        drop(conn);
        fs::create_dir_all(dir.path().join(PROJECTS_DIR).join(PROJECT_DIR)).unwrap();
        fs::write(jsonl_path(dir.path(), SESSION_B), "").unwrap();
        let backup = dir.path().join("backups").join("empty");
        let error = copy_sessions_inner(
            dir.path(),
            &backup,
            SOURCE_UID,
            TARGET_UID,
            &[SESSION_A.to_string(), SESSION_B.to_string()],
            false,
        )
        .unwrap_err();
        assert!(error.contains("没有可复制的内容"), "{error}");
        assert!(!backup.exists());

        // 给 SESSION_A 补上正文：部分成功（1 copied + 1 skipped）
        write_jsonl(dir.path(), SESSION_A);
        let report = copy_sessions_inner(
            dir.path(),
            &backup,
            SOURCE_UID,
            TARGET_UID,
            &[SESSION_A.to_string(), SESSION_B.to_string()],
            false,
        )
        .unwrap();
        assert_eq!(report["copied"].as_array().unwrap().len(), 1);
        assert_eq!(report["skipped"].as_array().unwrap().len(), 1);
        assert_eq!(report["skipped"][0]["id"], SESSION_B);
        assert!(report["errors"].as_array().unwrap().is_empty());
    }

    #[test]
    fn copy_refuses_while_client_is_running() {
        let dir = fixture();
        let conn = Connection::open(db_path(dir.path())).unwrap();
        insert_session(
            &conn,
            SESSION_A,
            SOURCE_UID,
            "计算 1+1",
            None,
            1,
            false,
            "cbc",
        );
        write_jsonl(dir.path(), SESSION_A);
        drop(conn);
        let backup = dir.path().join("backups").join("running");
        let error = copy_sessions_inner(
            dir.path(),
            &backup,
            SOURCE_UID,
            TARGET_UID,
            &[SESSION_A.to_string()],
            true,
        )
        .unwrap_err();
        assert!(error.contains("正在运行"), "{error}");
        assert!(!backup.exists());
        let conn = Connection::open(db_path(dir.path())).unwrap();
        assert!(maps(
            &conn,
            "SELECT id FROM conversations WHERE user_id = ?1",
            &[&TARGET_UID]
        )
        .is_empty());
    }

    #[test]
    fn register_creates_cn_group_with_baseline() {
        let dir = fixture();
        let conn = Connection::open(db_path(dir.path())).unwrap();
        insert_session(
            &conn,
            SESSION_A,
            SOURCE_UID,
            "计算 1+1",
            None,
            1,
            false,
            "cbc",
        );
        write_jsonl(dir.path(), SESSION_A);
        drop(conn);
        let report = copy_fixture(&dir, &[SESSION_A]);
        let paths = store_paths_for(dir.path());
        let errors = register_copied_sessions_at(dir.path(), &paths, None, &report);
        assert!(errors.is_empty(), "{errors:?}");
        let session_link::StoreState::Ready(store) = session_link::load_store(&paths) else {
            panic!("关联存储没有落盘");
        };
        assert_eq!(store.groups.len(), 1);
        let group = &store.groups[0];
        assert_eq!(group.variant, WbVariant::Cn);
        assert_eq!(group.members.len(), 2);
        assert!(group
            .members
            .iter()
            .all(|member| member.state == MemberState::Active
                && member.variant == Some(WbVariant::Cn)));
        let new_a = report["copied"][0]["newId"].as_str().unwrap();
        assert!(group
            .members
            .iter()
            .any(|member| member.uid == SOURCE_UID && member.session_id == SESSION_A));
        assert!(group
            .members
            .iter()
            .any(|member| member.uid == TARGET_UID && member.session_id == new_a));
        assert_eq!(group.pair_bases.len(), 1);
        let baseline =
            session_link::load_baseline(&paths, &group.pair_bases[0].baseline_ref).unwrap();
        assert_eq!(baseline.record_count, 3);
    }

    #[test]
    fn register_reuses_group_and_expected_group_adds_member() {
        let dir = fixture();
        let conn = Connection::open(db_path(dir.path())).unwrap();
        insert_session(
            &conn,
            SESSION_A,
            SOURCE_UID,
            "计算 1+1",
            None,
            1,
            false,
            "cbc",
        );
        write_jsonl(dir.path(), SESSION_A);
        drop(conn);
        let paths = store_paths_for(dir.path());

        let first = copy_fixture(&dir, &[SESSION_A]);
        assert!(register_copied_sessions_at(dir.path(), &paths, None, &first).is_empty());

        // SOURCE → THIRD：不带 expected_group 也按来源成员复用同一组。
        let backup = dir.path().join("backups").join("third");
        let second = copy_sessions_inner(
            dir.path(),
            &backup,
            SOURCE_UID,
            THIRD_UID,
            &[SESSION_A.to_string()],
            false,
        )
        .unwrap();
        assert_eq!(second["copied"].as_array().unwrap().len(), 1);
        assert!(register_copied_sessions_at(dir.path(), &paths, None, &second).is_empty());

        let session_link::StoreState::Ready(store) = session_link::load_store(&paths) else {
            panic!("关联存储没有落盘");
        };
        assert_eq!(store.groups.len(), 1);
        let group_id = store.groups[0].id.clone();
        assert_eq!(
            store.groups[0]
                .members
                .iter()
                .filter(|member| member.state == MemberState::Active)
                .count(),
            3
        );

        // ADD MEMBER 路径：把来源成员复制给第四个账号，并显式登记进已有组。
        let backup = dir.path().join("backups").join("fourth");
        let third = copy_sessions_inner(
            dir.path(),
            &backup,
            SOURCE_UID,
            FOURTH_UID,
            &[SESSION_A.to_string()],
            false,
        )
        .unwrap();
        assert_eq!(third["copied"].as_array().unwrap().len(), 1);
        let errors = register_copied_sessions_at(dir.path(), &paths, Some(&group_id), &third);
        assert!(errors.is_empty(), "{errors:?}");

        let session_link::StoreState::Ready(store) = session_link::load_store(&paths) else {
            panic!("关联存储没有落盘");
        };
        assert_eq!(store.groups.len(), 1);
        assert_eq!(store.groups[0].id, group_id);
        assert_eq!(
            store.groups[0]
                .members
                .iter()
                .filter(|member| member.state == MemberState::Active)
                .count(),
            4
        );
        // 每个账号在组内至多一条 active 成员（validate_store 不变量）
        let mut uids: Vec<&str> = store.groups[0]
            .members
            .iter()
            .filter(|member| member.state == MemberState::Active)
            .map(|member| member.uid.as_str())
            .collect();
        uids.sort_unstable();
        uids.dedup();
        assert_eq!(uids.len(), 4);
    }

    #[test]
    fn register_rejects_divergent_copy_content() {
        let dir = fixture();
        let conn = Connection::open(db_path(dir.path())).unwrap();
        insert_session(
            &conn,
            SESSION_A,
            SOURCE_UID,
            "计算 1+1",
            None,
            1,
            false,
            "cbc",
        );
        write_jsonl(dir.path(), SESSION_A);
        drop(conn);
        let report = copy_fixture(&dir, &[SESSION_A]);
        let new_a = report["copied"][0]["newId"].as_str().unwrap().to_string();
        let dest = jsonl_path(dir.path(), &new_a);
        let mut text = fs::read_to_string(&dest).unwrap();
        text.push_str("{\"type\":\"extra\"}\n");
        fs::write(&dest, text).unwrap();

        let paths = store_paths_for(dir.path());
        let errors = register_copied_sessions_at(dir.path(), &paths, None, &report);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(
            errors[0]["error"].as_str().unwrap().contains("不一致"),
            "{errors:?}"
        );
        assert!(matches!(
            session_link::load_store(&paths),
            session_link::StoreState::Missing
        ));
    }

    #[test]
    fn register_requires_valid_report_identity() {
        let dir = fixture();
        let paths = store_paths_for(dir.path());
        let errors = register_copied_sessions_at(
            dir.path(),
            &paths,
            None,
            &json!({"sourceUid": SOURCE_UID, "targetUid": SOURCE_UID, "copied": []}),
        );
        assert_eq!(errors.len(), 1);
        assert!(errors[0]["error"]
            .as_str()
            .unwrap()
            .contains("账号身份无效"));
        assert!(matches!(
            session_link::load_store(&paths),
            session_link::StoreState::Missing
        ));
    }
}
