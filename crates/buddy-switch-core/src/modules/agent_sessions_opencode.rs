//! OpenCode 会话扫描（2026-12-20 本机真机核实，只读 SQLite）。
//!
//! ## 落盘与真实 schema（Windows 用户 Jackey 抽样）
//! - 库文件：`~/.local/share/opencode/opencode.db`（WAL 模式，另有 `opencode.db-wal/-shm`）。
//! - 会话表 `session_v2`：`id`(text PK)、`title`(text)、`model`(text，**可为 NULL**；
//!   非空时是 JSON 字符串 `{"id":"<model>","providerID":"<provider>"}`，也兼容纯字符串)、
//!   `time_created`/`time_updated`（毫秒整数）、`directory`、`slug`。
//! - 消息表 `session_message`：`id`、`session_id`、`type`（`user`/`assistant`/`agent-switched`/
//!   `idle`/`synthetic`）、`seq`、`time_created`、`data`(JSON 文本)。
//!   - user `data`：`{"time":{"created":ms},"text":"...","files":[]}`（`text` 偶发被再 JSON 编码一层）。
//!   - assistant `data`：`{"time":{...},"agent":"build","model":{"id":"...","providerID":"..."},
//!     "content":[{"type":"reasoning","text":"..."},{"type":"text","text":"..."}]}`。
//!
//! ## 取舍
//! - **只读**打开（`SQLITE_OPEN_READ_ONLY`），绝不写库；列表扫描对损坏/缺表容错返回空。
//! - OpenCode 会话共享同一个 `opencode.db`，会话页**不提供删除**（删库会误伤全部会话），
//!   [`delete_handler`] 固定返回 `success:false` 并给出可在 OpenCode 内删除的提示。
//! - 仅归一化 `reasoning`/`text` 文本块；工具调用块未在本机样本中稳定出现，不臆造 schema，跳过。
//! - 不伪造 `resumeCommand`（OpenCode CLI resume 契约未在本轮核实）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Map, Value};

use super::{extract_plain_text, extract_session_model, truncate_chars};

pub(crate) const PROVIDER_ID: &str = "opencode";
pub(crate) const LABEL: &str = "OpenCode";

const TITLE_MAX_CHARS: usize = 80;
const SUMMARY_MAX_CHARS: usize = 160;

/// OpenCode 扫描根：`~/.local/share/opencode`（库文件 `opencode.db` 位于其下）。
pub(crate) fn roots(home: &Path) -> Vec<PathBuf> {
    vec![home.join(".local").join("share").join("opencode")]
}

/// 主库文件路径：`<home>/.local/share/opencode/opencode.db`。
pub(crate) fn db_path(home: &Path) -> PathBuf {
    roots(home)[0].join("opencode.db")
}

fn open_readonly(path: &Path) -> Result<Connection, String> {
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("打开 OpenCode 数据库失败：{e}"))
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

/// `session_v2.model` 列：可能是 JSON 对象串 `{"id":"...","providerID":"..."}`、
/// 纯模型名字符串（JSON 字符串或裸文本）或 NULL。
fn model_id_from_column(raw: Option<String>) -> Option<String> {
    let raw = raw?.trim().to_string();
    if raw.is_empty() {
        return None;
    }
    if let Ok(value) = serde_json::from_str::<Value>(&raw) {
        // 列值本身就是模型对象：直接取 `id`（真机形态 `{"id":"big-pickle","providerID":"opencode"}`）。
        if let Some(id) = value.get("id").and_then(Value::as_str) {
            let id = id.trim();
            if !id.is_empty() {
                return Some(id.to_string());
            }
        }
        // JSON 字符串形态：`"big-pickle"`。
        if let Some(name) = value.as_str() {
            let name = name.trim();
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
        // 兼容列里再包一层 `{"model": {...}}` 的信封形态。
        return extract_session_model(&value);
    }
    // 非 JSON 裸文本：直接当作模型名。
    Some(raw)
}

/// 列表扫描：返回 `session_v2` 全部会话 meta（按 `time_updated` 倒序）。
/// 库缺失 / 打不开 / 缺表均返回空 Vec（与其它扫描器“目录不存在即空清单”一致）。
pub(crate) fn scan_sqlite(home: &Path) -> Vec<Value> {
    let db = db_path(home);
    if !db.is_file() {
        return Vec::new();
    }
    let Ok(conn) = open_readonly(&db) else {
        return Vec::new();
    };
    if !has_table(&conn, "session_v2") {
        return Vec::new();
    }

    // 每个会话的消息数（一次 GROUP BY，避免 N+1）。
    let mut counts: HashMap<String, i64> = HashMap::new();
    if has_table(&conn, "session_message") {
        if let Ok(mut stmt) =
            conn.prepare("SELECT session_id, COUNT(*) FROM session_message GROUP BY session_id")
        {
            if let Ok(rows) = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            }) {
                for row in rows.flatten() {
                    counts.insert(row.0, row.1);
                }
            }
        }
    }

    let mut out = Vec::new();
    let mut stmt = match conn.prepare(
        "SELECT id, title, model, time_created, time_updated, directory \
         FROM session_v2 ORDER BY time_updated DESC",
    ) {
        Ok(stmt) => stmt,
        Err(_) => return out,
    };
    let rows = match stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<String>>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, i64>(4)?,
            row.get::<_, Option<String>>(5)?,
        ))
    }) {
        Ok(rows) => rows,
        Err(_) => return out,
    };

    for row in rows.flatten() {
        let (id, title, model, created_at, updated_at, directory) = row;
        let mut meta = Map::new();
        meta.insert("providerId".into(), json!(PROVIDER_ID));
        meta.insert("sessionId".into(), json!(id));
        if let Some(title) = title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            meta.insert("title".into(), json!(truncate_chars(title, TITLE_MAX_CHARS)));
        }
        if let Some(directory) = directory.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
            meta.insert("summary".into(), json!(truncate_chars(directory, SUMMARY_MAX_CHARS)));
        }
        meta.insert("createdAt".into(), json!(created_at));
        meta.insert("lastActiveAt".into(), json!(updated_at));
        meta.insert("sourcePath".into(), json!(db.to_string_lossy()));
        meta.insert(
            "messageCount".into(),
            json!(counts.get(&id).copied().unwrap_or(0)),
        );
        // 始终输出 model 键（无模型时为 null），前端按 `model ?? null` 消费。
        meta.insert("model".into(), json!(model_id_from_column(model)));
        out.push(Value::Object(meta));
    }
    out
}

/// 读取单个 OpenCode 会话消息，归一化为 `{role, ts, turnId/content | blocks/meta}`。
pub(crate) fn parse_sqlite_messages(
    db_path: &Path,
    session_id: &str,
) -> Result<(Vec<Value>, Option<Value>), String> {
    let conn = open_readonly(db_path)?;
    if !has_table(&conn, "session_message") {
        return Err("OpenCode 数据库缺少 session_message 表".to_string());
    }

    // 会话级 model（session_v2.model 列）；缺失时回退首条 assistant 消息内的 model。
    let mut session_model: Option<String> = None;
    if has_table(&conn, "session_v2") {
        if let Ok(raw) = conn.query_row(
            "SELECT model FROM session_v2 WHERE id = ?1",
            [session_id],
            |row| row.get::<_, Option<String>>(0),
        ) {
            session_model = model_id_from_column(raw);
        }
    }

    let mut messages: Vec<Value> = Vec::new();
    let mut turn = 0u32;
    let mut stmt = conn
        .prepare(
            "SELECT type, time_created, data FROM session_message \
             WHERE session_id = ?1 ORDER BY seq ASC",
        )
        .map_err(|e| format!("查询 OpenCode 消息失败：{e}"))?;
    let rows = stmt
        .query_map([session_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<i64>>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| format!("查询 OpenCode 消息失败：{e}"))?;

    for row in rows.flatten() {
        let (mtype, ts, data_json) = row;
        let Ok(data) = serde_json::from_str::<Value>(&data_json) else {
            continue;
        };
        match mtype.as_str() {
            "user" => {
                let text = extract_user_text(&data);
                // 用户消息可能只带 files 图片（data.files / data.content），不能因无文本而丢弃。
                let image_source = data
                    .get("files")
                    .or_else(|| data.get("content"))
                    .unwrap_or(&Value::Null);
                let images = super::content::extract_content_images(image_source);
                if text.trim().is_empty() && images.is_empty() {
                    continue;
                }
                turn += 1;
                let mut msg = Map::new();
                msg.insert("role".into(), json!("user"));
                if let Some(ts) = ts {
                    msg.insert("ts".into(), json!(ts));
                }
                msg.insert("turnId".into(), json!(format!("t{turn}")));
                msg.insert("content".into(), json!(text));
                if !images.is_empty() {
                    msg.insert("blocks".into(), json!(images));
                }
                messages.push(Value::Object(msg));
            }
            "assistant" => {
                let blocks = assistant_blocks(&data);
                if blocks.is_empty() {
                    continue;
                }
                if session_model.is_none() {
                    session_model = extract_session_model(&data);
                }
                let mut msg = Map::new();
                msg.insert("role".into(), json!("assistant"));
                if let Some(ts) = ts {
                    msg.insert("ts".into(), json!(ts));
                }
                msg.insert("blocks".into(), json!(blocks));
                if let Some(model) = extract_session_model(&data) {
                    let mut meta = Map::new();
                    meta.insert("model".into(), json!(model));
                    msg.insert("meta".into(), Value::Object(meta));
                }
                messages.push(Value::Object(msg));
            }
            // agent-switched / idle / synthetic 等非对话消息不投影。
            _ => {}
        }
    }

    let meta = json!({
        "providerId": PROVIDER_ID,
        "sessionId": session_id,
        "model": session_model,
    });
    Ok((messages, Some(meta)))
}

/// OpenCode 会话页删除：整库共享，固定安全拒绝，不做任何文件写操作。
pub(crate) fn delete_handler(_payload: &Value, _home: &Path) -> Result<Value, String> {
    Ok(json!({
        "success": false,
        "error": "OpenCode 会话存储为共享 SQLite 数据库（opencode.db），暂不支持在会话页删除；请在 OpenCode 内删除会话。"
    }))
}

/// user `data.text`：普通字符串，或被再 JSON 编码一层的字符串（首尾带引号）。
fn extract_user_text(data: &Value) -> String {
    if let Some(text) = data.get("text").and_then(Value::as_str) {
        let text = text.trim();
        if text.starts_with('"') && text.ends_with('"') {
            if let Ok(unwrapped) = serde_json::from_str::<String>(text) {
                return unwrapped;
            }
        }
        return text.to_string();
    }
    // 兜底：个别版本把正文放在 content 数组里。
    extract_plain_text(data)
}

/// assistant `data.content` 块数组 → 归一化 blocks（仅 text/reasoning，不臆造工具块）。
fn assistant_blocks(data: &Value) -> Vec<Value> {
    let mut blocks = Vec::new();
    let Some(items) = data.get("content").and_then(Value::as_array) else {
        return blocks;
    };
    for item in items {
        let ty = item.get("type").and_then(Value::as_str).unwrap_or("");
        let Some(text) = item.get("text").and_then(Value::as_str) else {
            continue;
        };
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let mapped = match ty {
            "reasoning" => "thinking",
            "text" => "text",
            other => other,
        };
        blocks.push(json!({ "type": mapped, "text": text }));
    }
    // opencode_blocks.rs::push_file_block：content 数组里的 {type:"file",mime,url}
    // （data: 内联 / file:// 本地）；与文本块并存。
    blocks.extend(super::content::extract_content_images(
        data.get("content").unwrap_or(&Value::Null),
    ));
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    /// 在临时 home 下构造与真机同构的 opencode.db（V2 schema）。
    fn seed_db(home: &Path) -> PathBuf {
        let dir = home.join(".local").join("share").join("opencode");
        fs::create_dir_all(&dir).unwrap();
        let db = dir.join("opencode.db");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE session_v2 (
                id TEXT PRIMARY KEY, project_id TEXT NOT NULL, title TEXT,
                model TEXT, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL,
                directory TEXT, slug TEXT NOT NULL DEFAULT 's', version TEXT NOT NULL DEFAULT '1');
             CREATE TABLE session_message (
                id TEXT PRIMARY KEY, session_id TEXT NOT NULL, type TEXT NOT NULL,
                seq INTEGER NOT NULL, time_created INTEGER NOT NULL, time_updated INTEGER NOT NULL,
                data TEXT NOT NULL);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_v2 (id,project_id,title,model,time_created,time_updated,directory)
             VALUES (?1,'p1',?2,?3,1000,2000,?4)",
            rusqlite::params![
                "ses_1",
                "任务 A",
                r#"{"id":"big-pickle","providerID":"opencode"}"#,
                r"C:\proj\a"
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_v2 (id,project_id,title,model,time_created,time_updated,directory)
             VALUES (?1,'p1',?2,NULL,1001,2001,?3)",
            rusqlite::params!["ses_2", "无模型会话", r"C:\proj\b"],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_message (id,session_id,type,seq,time_created,time_updated,data)
             VALUES ('m1','ses_1','user',1,1000,1000,'{\"time\":{\"created\":1000},\"text\":\"你好\"}')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_message (id,session_id,type,seq,time_created,time_updated,data)
             VALUES ('m2','ses_1','assistant',2,1001,2000,'{\"time\":{\"created\":1001},\"agent\":\"build\",\"model\":{\"id\":\"big-pickle\",\"providerID\":\"opencode\"},\"content\":[{\"type\":\"reasoning\",\"text\":\"先想\"},{\"type\":\"text\",\"text\":\"你好呀\"}]}')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_message (id,session_id,type,seq,time_created,time_updated,data)
             VALUES ('m3','ses_2','user',1,1001,1001,'{\"text\":\"x\"}')",
            [],
        )
        .unwrap();
        db
    }

    #[test]
    fn scan_lists_sessions_and_null_model_guard() {
        let dir = tempdir().unwrap();
        seed_db(dir.path());
        let metas = scan_sqlite(dir.path());
        assert_eq!(metas.len(), 2);
        // 按 time_updated 倒序：ses_2(2001) 在前。
        assert_eq!(metas[0]["sessionId"], "ses_2");
        assert_eq!(metas[0]["model"], Value::Null);
        assert_eq!(metas[1]["sessionId"], "ses_1");
        assert_eq!(metas[1]["model"], "big-pickle");
        assert_eq!(metas[1]["title"], "任务 A");
        assert_eq!(metas[1]["messageCount"], 2);
        assert!(metas[1]["sourcePath"].as_str().unwrap().ends_with("opencode.db"));
        assert_eq!(metas[1]["providerId"], "opencode");
    }

    #[test]
    fn scan_missing_db_returns_empty() {
        let dir = tempdir().unwrap();
        assert!(scan_sqlite(dir.path()).is_empty());
    }

    #[test]
    fn messages_normalize_user_and_assistant_blocks() {
        let dir = tempdir().unwrap();
        let db = seed_db(dir.path());
        let (messages, meta) = parse_sqlite_messages(&db, "ses_1").unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["role"], "user");
        assert_eq!(messages[0]["content"], "你好");
        assert_eq!(messages[0]["turnId"], "t1");
        assert_eq!(messages[1]["role"], "assistant");
        let blocks = messages[1]["blocks"].as_array().unwrap();
        assert_eq!(blocks[0]["type"], "thinking");
        assert_eq!(blocks[0]["text"], "先想");
        assert_eq!(blocks[1]["type"], "text");
        assert_eq!(blocks[1]["text"], "你好呀");
        assert_eq!(messages[1]["meta"]["model"], "big-pickle");
        let detail = meta.unwrap();
        assert_eq!(detail["providerId"], "opencode");
        assert_eq!(detail["sessionId"], "ses_1");
        assert_eq!(detail["model"], "big-pickle");
    }

    #[test]
    fn messages_unknown_session_returns_empty_with_null_model() {
        let dir = tempdir().unwrap();
        let db = seed_db(dir.path());
        let (messages, meta) = parse_sqlite_messages(&db, "ses_missing").unwrap();
        assert!(messages.is_empty());
        assert_eq!(meta.unwrap()["model"], Value::Null);
    }

    #[test]
    fn delete_handler_safely_refuses_and_keeps_db() {
        let dir = tempdir().unwrap();
        let db = seed_db(dir.path());
        let result = delete_handler(&json!({ "providerId": "opencode", "sessionId": "ses_1" }), dir.path())
            .unwrap();
        assert_eq!(result["success"], false);
        assert!(result["error"].as_str().unwrap().contains("opencode.db"));
        assert!(db.exists(), "拒绝删除时数据库必须完好");
    }

    #[test]
    fn model_id_from_column_handles_object_string_plain_and_null() {
        assert_eq!(
            model_id_from_column(Some(r#"{"id":"m1","providerID":"opencode"}"#.to_string())),
            Some("m1".to_string())
        );
        assert_eq!(model_id_from_column(Some("plain-model".to_string())), Some("plain-model".to_string()));
        assert_eq!(model_id_from_column(Some("  ".to_string())), None);
        assert_eq!(model_id_from_column(None), None);
    }
}
