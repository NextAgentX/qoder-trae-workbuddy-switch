//! MCode（MiniMax CLI）会话扫描（移植自 cc-switch providers/mcode.rs，2026-12 口径，只读 SQLite）。
//!
//! ## 落盘
//! - 库文件：`~/.minimax/v2/sqlite/runtime-state.sqlite`；
//! - 会话表 `local_runtime_sessions`：`session_id` / `title` / `workspace_dir` /
//!   `created_at_ms` / `updated_at_ms` / `visibility` / `parent_session_id` / `session_kind` / `archived`；
//! - 消息两张形态：已迁移 `local_runtime_message_rows`（`role` / `data_json` / `created_at_ms`），
//!   旧版 `local_runtime_messages.display_messages_json`（json_each，`value.role` / `value.msg_content`）。
//!
//! ## 取舍
//! - 会话共享同一个库，会话页**不提供删除**（删库会误伤全部会话），固定安全拒绝。
//! - MCode 展示行只有 Text，不投影执行过程；本机无数据时扫描正确、列表为空。

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Map, Value};

use super::{extra_common::*, extract_plain_text};

pub(crate) const PROVIDER_ID: &str = "mcode";
pub(crate) const LABEL: &str = "MCode";

/// MCode 库文件路径：`<home>/.minimax/v2/sqlite/runtime-state.sqlite`。
pub(crate) fn db_path(home: &Path) -> PathBuf {
    home.join(".minimax").join("v2").join("sqlite").join("runtime-state.sqlite")
}

pub(crate) fn roots(home: &Path) -> Vec<PathBuf> {
    vec![db_path(home).parent().map(Path::to_path_buf).unwrap_or_default()]
}

fn open_readonly(path: &Path) -> Result<Connection, String> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("打开 MCode 数据库失败：{e}"))
}

fn has_table(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [table],
        |row| row.get::<_, i64>(0),
    )
    .map(|value| value != 0)
    .unwrap_or(false)
}

/// 扫描 MCode 会话库；损坏 / 缺表容错返回空。
pub(crate) fn scan_sqlite(home: &Path) -> Vec<Value> {
    let db = db_path(home);
    let Ok(conn) = open_readonly(&db) else {
        return Vec::new();
    };
    if !has_table(&conn, "local_runtime_sessions") {
        return Vec::new();
    }

    let mut out = Vec::new();
    let mut stmt = match conn.prepare(
        "SELECT session_id, title, workspace_dir, created_at_ms, updated_at_ms \
         FROM local_runtime_sessions \
         WHERE visibility <> 'hidden' AND archived = 0 \
         AND parent_session_id IS NULL \
         AND session_kind NOT IN ('peek', 'channel', 'cron') \
         ORDER BY updated_at_ms DESC",
    ) {
        Ok(stmt) => stmt,
        Err(_) => return out,
    };
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, Option<i64>>(3)?,
            row.get::<_, Option<i64>>(4)?,
        ))
    });
    if let Ok(rows) = rows {
        for row in rows.flatten() {
            let (id, title, workspace_dir, created_at, updated_at) = row;
            let mut meta = Map::new();
            meta.insert("providerId".into(), json!(PROVIDER_ID));
            meta.insert("sessionId".into(), json!(id));
            if let Some(title) = title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                meta.insert("title".into(), json!(title_of(title)));
            }
            if let Some(workspace_dir) = workspace_dir.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
                meta.insert("projectDir".into(), json!(workspace_dir));
            }
            if let Some(created_at) = created_at {
                meta.insert("createdAt".into(), json!(created_at));
            }
            if let Some(updated_at) = updated_at {
                meta.insert("lastActiveAt".into(), json!(updated_at));
            }
            meta.insert("sourcePath".into(), json!(db.to_string_lossy()));
            meta.insert("messageCount".into(), json!(0u32));
            meta.insert("model".into(), json!(Value::Null));
            out.push(Value::Object(meta));
        }
    }
    out
}

/// 读取 MCode 会话消息，归一化为简化 blocks（仅 Text）。
pub(crate) fn parse_sqlite_messages(
    db_path: &Path,
    session_id: &str,
) -> Result<(Vec<Value>, Option<Value>), String> {
    let conn = open_readonly(db_path)?;
    if !has_table(&conn, "local_runtime_sessions") {
        return Err("MCode 数据库缺少 local_runtime_sessions 表".to_string());
    }

    let mut messages: Vec<Value> = Vec::new();
    let mut session_model: Option<String> = None;
    let mut turn = 0u32;

    let migrated = has_table(&conn, "local_runtime_message_row_migrations")
        && conn
            .query_row(
                "SELECT 1 FROM local_runtime_message_row_migrations WHERE session_id = ?1",
                [session_id],
                |row| row.get::<_, i64>(0),
            )
            .is_ok();

    if migrated {
        let mut stmt = conn
            .prepare(
                "SELECT role, data_json, created_at_ms FROM local_runtime_message_rows \
                 WHERE session_id = ?1 AND role IN ('user', 'assistant') ORDER BY id ASC",
            )
            .map_err(|e| format!("查询 MCode 消息失败：{e}"))?;
        let rows = stmt
            .query_map([session_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<i64>>(2)?,
                ))
            })
            .map_err(|e| format!("查询 MCode 消息失败：{e}"))?;
        for row in rows.flatten() {
            let (role, data_json, ts) = row;
            let Ok(data) = serde_json::from_str::<Value>(&data_json) else {
                continue;
            };
            push_message(&mut messages, &mut turn, &mut session_model, &role, ts, &data);
        }
    } else if has_table(&conn, "local_runtime_messages") {
        let mut stmt = conn
            .prepare(
                "SELECT message.value FROM local_runtime_messages, \
                 json_each(display_messages_json) AS message \
                 WHERE session_id = ?1",
            )
            .map_err(|e| format!("查询 MCode 消息失败：{e}"))?;
        let rows = stmt
            .query_map([session_id], |row| row.get::<_, String>(0))
            .map_err(|e| format!("查询 MCode 消息失败：{e}"))?;
        for value_json in rows.flatten() {
            let Ok(data) = serde_json::from_str::<Value>(&value_json) else {
                continue;
            };
            let role = data.get("role").and_then(Value::as_str).unwrap_or("");
            if role != "user" && role != "assistant" {
                continue;
            }
            let ts = parse_ts_ms(data.get("timestamp").or_else(|| data.get("created_at")));
            push_message(&mut messages, &mut turn, &mut session_model, role, ts, &data);
        }
    }

    let meta = json!({
        "providerId": PROVIDER_ID,
        "sessionId": session_id,
        "model": session_model,
    });
    Ok((messages, Some(meta)))
}

fn push_message(
    messages: &mut Vec<Value>,
    turn: &mut u32,
    session_model: &mut Option<String>,
    role: &str,
    ts: Option<i64>,
    data: &Value,
) {
    let text = extract_plain_text(data.get("msg_content").unwrap_or(&Value::Null));
    if text.trim().is_empty() {
        return;
    }
    if role == "user" {
        *turn += 1;
    }
    let model = data.get("model").and_then(Value::as_str).map(str::to_string);
    if model.is_some() {
        *session_model = model.clone();
    }
    let tokens = tokens_meta(data.get("usage"));

    let mut msg = Map::new();
    msg.insert("role".into(), json!(role));
    if let Some(ts) = ts {
        msg.insert("ts".into(), json!(ts));
    }
    if role == "user" {
        msg.insert("turnId".into(), json!(format!("t{turn}")));
    }
    msg.insert("blocks".into(), json!(vec![text_block(&text)]));
    if let Some(meta) = message_meta(model.as_deref(), tokens.as_ref()) {
        msg.insert("meta".into(), meta);
    }
    messages.push(Value::Object(msg));
}

/// 兼容 ms 整数 / RFC3339 / 秒浮点的时间戳。
fn parse_ts_ms(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    if let Some(ms) = value.as_i64() {
        return Some(ms);
    }
    if let Some(secs) = value.as_f64() {
        if secs.is_finite() {
            return Some((secs * 1000.0).floor() as i64);
        }
    }
    super::parse_ts(value)
}

/// MCode 共享库固定拒绝删除。
pub(crate) fn delete_handler(_payload: &Value, _home: &Path) -> Result<Value, String> {
    refuse_delete(
        "MCode 会话存储为共享 SQLite 数据库（runtime-state.sqlite），暂不支持在会话页删除；请在 MCode 内删除会话。",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn scan_lists_visible_root_sessions() {
        let dir = tempdir().unwrap();
        let db = db_path(dir.path());
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE local_runtime_sessions (
                session_id TEXT, title TEXT, workspace_dir TEXT, created_at_ms INTEGER,
                updated_at_ms INTEGER, visibility TEXT, parent_session_id TEXT, session_kind TEXT, archived INTEGER);
             INSERT INTO local_runtime_sessions VALUES
                ('mvs_public','MCode 会话','/work/mcode',100,300,'visible',NULL,'interactive',0);
             INSERT INTO local_runtime_sessions VALUES
                ('mvs_hidden','隐藏','/work',101,301,'hidden',NULL,'interactive',0);
             CREATE TABLE local_runtime_messages (session_id TEXT, display_messages_json TEXT);
             INSERT INTO local_runtime_messages (session_id, display_messages_json) VALUES
                ('mvs_public', '[{\"role\":\"user\",\"msg_content\":\"帮我写脚本\"}]');",
        )
        .unwrap();

        let sessions = scan_sqlite(dir.path());
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0]["sessionId"], "mvs_public");
        assert_eq!(sessions[0]["title"], "MCode 会话");
        assert_eq!(sessions[0]["projectDir"], "/work/mcode");

        let (messages, detail) = parse_sqlite_messages(&db, "mvs_public").unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["blocks"][0]["type"], "text");
        assert_eq!(messages[0]["blocks"][0]["text"], "帮我写脚本");
        assert_eq!(detail.unwrap()["sessionId"], "mvs_public");
    }

    #[test]
    fn delete_is_refused() {
        let result = delete_handler(&json!({"sourcePath":"x"}), Path::new("/")).unwrap();
        assert_eq!(result["success"], false);
    }
}
