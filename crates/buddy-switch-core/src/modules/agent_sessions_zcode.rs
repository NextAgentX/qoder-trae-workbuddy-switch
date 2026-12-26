//! ZCode 会话扫描（移植自 cc-switch providers/zcode.rs，2026-12 口径，只读 SQLite）。
//!
//! ## 落盘
//! - 库文件：`~/.zcode/cli/db/db.sqlite`（与用量同步共用一个库，WAL 模式）；
//! - 会话表 `session`：`id` / `title` / `directory` / `time_created` / `time_updated`；
//! - 消息表 `message`：`id` / `session_id` / `sequence` / `data`(JSON)；
//! - 分块表 `part`：`id` / `message_id` / `session_id` / `sequence` / `data`(JSON)。
//!
//! ## 取舍
//! - 会话共享同一个库，会话页**不提供删除**（删库会误伤全部会话），固定安全拒绝。
//! - 无稳定 CLI resume 契约，不伪造续跑命令；本机无数据时扫描正确、列表为空。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Map, Value};

use super::{extra_common::*, extract_plain_text, parse_ts};

pub(crate) const PROVIDER_ID: &str = "zcode";
pub(crate) const LABEL: &str = "ZCode";

/// ZCode 库文件路径：`<home>/.zcode/cli/db/db.sqlite`。
pub(crate) fn db_path(home: &Path) -> PathBuf {
    home.join(".zcode").join("cli").join("db").join("db.sqlite")
}

pub(crate) fn roots(home: &Path) -> Vec<PathBuf> {
    vec![db_path(home).parent().map(Path::to_path_buf).unwrap_or_default()]
}

fn open_readonly(path: &Path) -> Result<Connection, String> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("打开 ZCode 数据库失败：{e}"))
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

/// 扫描 ZCode 会话库；损坏 / 缺表容错返回空。
pub(crate) fn scan_sqlite(home: &Path) -> Vec<Value> {
    let db = db_path(home);
    let Ok(conn) = open_readonly(&db) else {
        return Vec::new();
    };
    if !has_table(&conn, "session") {
        return Vec::new();
    }

    let mut counts: HashMap<String, u32> = HashMap::new();
    if has_table(&conn, "message") {
        if let Ok(mut stmt) = conn.prepare("SELECT session_id, COUNT(*) FROM message GROUP BY session_id") {
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, u32>(1)?))
            });
            if let Ok(rows) = rows {
                for row in rows.flatten() {
                    counts.insert(row.0, row.1);
                }
            }
        }
    }

    let mut out = Vec::new();
    let mut stmt = match conn.prepare(
        "SELECT id, title, directory, time_created, time_updated FROM session ORDER BY time_updated DESC",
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
            let (id, title, directory, created_at, updated_at) = row;
            let mut meta = Map::new();
            meta.insert("providerId".into(), json!(PROVIDER_ID));
            meta.insert("sessionId".into(), json!(id));
            if let Some(title) = title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                meta.insert("title".into(), json!(title_of(title)));
            }
            if let Some(directory) = directory.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
                meta.insert("projectDir".into(), json!(directory));
            }
            if let Some(created_at) = created_at {
                meta.insert("createdAt".into(), json!(created_at));
            }
            if let Some(updated_at) = updated_at {
                meta.insert("lastActiveAt".into(), json!(updated_at));
            }
            meta.insert("sourcePath".into(), json!(db.to_string_lossy()));
            meta.insert("messageCount".into(), json!(counts.get(&id).copied().unwrap_or(0)));
            meta.insert("model".into(), json!(Value::Null));
            out.push(Value::Object(meta));
        }
    }
    out
}

/// 读取 ZCode 会话消息，归一化为简化 blocks。
pub(crate) fn parse_sqlite_messages(
    db_path: &Path,
    session_id: &str,
) -> Result<(Vec<Value>, Option<Value>), String> {
    let conn = open_readonly(db_path)?;
    if !has_table(&conn, "message") {
        return Err("ZCode 数据库缺少 message 表".to_string());
    }

    let mut messages: Vec<Value> = Vec::new();
    let mut session_model: Option<String> = None;
    let mut turn = 0u32;

    let mut stmt = conn
        .prepare(
            "SELECT id, data FROM message WHERE session_id = ?1 ORDER BY sequence ASC",
        )
        .map_err(|e| format!("查询 ZCode 消息失败：{e}"))?;
    let rows = stmt
        .query_map([session_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| format!("查询 ZCode 消息失败：{e}"))?;

    for row in rows.flatten() {
        let (message_id, data_json) = row;
        let Ok(data) = serde_json::from_str::<Value>(&data_json) else {
            continue;
        };
        let role = data.get("role").and_then(Value::as_str).unwrap_or("");
        if role != "user" && role != "assistant" {
            continue;
        }
        let ts = parse_ts(data.get("timestamp").unwrap_or(&Value::Null));

        let mut blocks: Vec<Value> = Vec::new();
        // part 表分块（text/reasoning/tool）
        if has_table(&conn, "part") {
            if let Ok(mut part_stmt) = conn.prepare(
                "SELECT data FROM part WHERE message_id = ?1 ORDER BY sequence ASC",
            ) {
                let parts = part_stmt.query_map([&message_id], |row| row.get::<_, String>(0));
                if let Ok(parts) = parts {
                    for part_json in parts.flatten() {
                        let Ok(part) = serde_json::from_str::<Value>(&part_json) else {
                            continue;
                        };
                        match part.get("type").and_then(Value::as_str) {
                            Some("text") => {
                                let t = part.get("text").and_then(Value::as_str).unwrap_or("");
                                if let Some(b) = text_block(t) {
                                    blocks.push(b);
                                }
                            }
                            Some("reasoning") | Some("thinking") => {
                                let t = part
                                    .get("text")
                                    .and_then(Value::as_str)
                                    .or_else(|| part.get("thinking").and_then(Value::as_str))
                                    .unwrap_or("");
                                if let Some(b) = thinking_block(t) {
                                    blocks.push(b);
                                }
                            }
                            Some("tool") | Some("tool_call") => {
                                blocks.push(tool_call_block(
                                    part.get("id").and_then(Value::as_str),
                                    part.get("name").and_then(Value::as_str),
                                    part.get("input").or_else(|| part.get("arguments")),
                                ));
                            }
                            // 图片/文件分块（对齐 opencode_blocks.rs：file mime=image/* 的 data:/file://）。
                            Some("file") | Some("image") => {
                                blocks.extend(super::content::extract_content_images(&part));
                            }
                            // cc-switch model.rs::Step：step-start / step-finish 归一为 event{kind:"step"}。
                            Some(ty @ ("step-start" | "step_finish" | "step-finish")) => {
                                let phase = if ty.contains("start") { "start" } else { "finish" };
                                blocks.push(json!({
                                    "type": "event",
                                    "kind": "step",
                                    "phase": phase,
                                }));
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        // 兜底：data.content 直读
        if blocks.is_empty() {
            match data.get("content") {
                Some(Value::Array(parts)) => {
                    for part in parts {
                        let t = extract_plain_text(part);
                        if let Some(b) = text_block(&t) {
                            blocks.push(b);
                        }
                    }
                    // 兜底 content 数组里的图片/文件块。
                    blocks.extend(super::content::extract_content_images(&Value::Array(parts.clone())));
                }
                Some(Value::String(text)) => {
                    if let Some(b) = text_block(text) {
                        blocks.push(b);
                    }
                }
                _ => {}
            }
        }
        if blocks.is_empty() {
            continue;
        }

        if role == "user" {
            turn += 1;
        }
        let model = data.get("model").and_then(Value::as_str).map(str::to_string);
        if model.is_some() {
            session_model = model.clone();
        }
        let tokens = tokens_meta(data.get("usage"));

        let mut msg = Map::new();
        msg.insert("role".into(), json!(role));
        if let Some(ts) = ts {
            msg.insert("ts".into(), json!(ts));
        }
        msg.insert("id".into(), json!(message_id));
        if role == "user" {
            msg.insert("turnId".into(), json!(format!("t{turn}")));
        }
        msg.insert("blocks".into(), json!(blocks));
        if let Some(meta) = message_meta(model.as_deref(), tokens.as_ref()) {
            msg.insert("meta".into(), meta);
        }
        messages.push(Value::Object(msg));
    }

    let meta = json!({
        "providerId": PROVIDER_ID,
        "sessionId": session_id,
        "model": session_model,
    });
    Ok((messages, Some(meta)))
}

/// ZCode 共享库固定拒绝删除。
pub(crate) fn delete_handler(_payload: &Value, _home: &Path) -> Result<Value, String> {
    refuse_delete(
        "ZCode 会话存储为共享 SQLite 数据库（db.sqlite），暂不支持在会话页删除；请在 ZCode 内删除会话。",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn create_db(conn: &Connection) {
        conn.execute_batch(
            "CREATE TABLE session (
                id TEXT PRIMARY KEY, title TEXT, directory TEXT,
                time_created INTEGER, time_updated INTEGER);
             CREATE TABLE message (
                id TEXT, session_id TEXT, sequence INTEGER, data TEXT);
             CREATE TABLE part (
                id TEXT, message_id TEXT, session_id TEXT, sequence INTEGER, data TEXT);
             INSERT INTO session VALUES
                ('z_public','Public session','/work/zcode',100,300);
             INSERT INTO message VALUES
                ('m1','z_public',1,'{\"role\":\"user\",\"content\":\"看下日志\"}');
             INSERT INTO part VALUES
                ('p1','m1','z_public',1,'{\"type\":\"text\",\"text\":\"看下日志\"}');",
        )
        .unwrap();
    }

    #[test]
    fn scan_lists_session_and_message_count() {
        let dir = tempdir().unwrap();
        let db = db_path(dir.path());
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        let conn = open_readonly(&db).unwrap_or_else(|_| {
            Connection::open(&db).unwrap()
        });
        create_db(&conn);

        let sessions = scan_sqlite(dir.path());
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0]["sessionId"], "z_public");
        assert_eq!(sessions[0]["title"], "Public session");
        assert_eq!(sessions[0]["projectDir"], "/work/zcode");
        assert_eq!(sessions[0]["messageCount"], 1);

        let (messages, detail) = parse_sqlite_messages(&db, "z_public").unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(messages[0]["blocks"][0]["type"], "text");
        assert_eq!(detail.unwrap()["sessionId"], "z_public");
    }

    #[test]
    fn delete_is_refused() {
        let result = delete_handler(&json!({"sourcePath":"x"}), Path::new("/")).unwrap();
        assert_eq!(result["success"], false);
    }
}
