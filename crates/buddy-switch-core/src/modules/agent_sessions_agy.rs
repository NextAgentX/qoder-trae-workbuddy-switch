//! Antigravity CLI / IDE / ACP 会话扫描（移植自 cc-switch providers/agy.rs，2026-12 口径）。
//!
//! ## 落盘
//! - CLI：`~/.gemini/antigravity-cli/brain/<brain-uuid>/.system_generated/logs/transcript_full.jsonl`
//! - IDE：`~/.gemini/antigravity-ide/brain/...`；ACP：`~/.gemini/antigravity-acp/brain/...`
//! - 桌面版 `~/.gemini/antigravity/brain` 已由既有 gemini provider 覆盖，这里不再重复扫描。
//!
//! 记录字段与 gemini 转录同构：`source`（USER_EXPLICIT/MODEL）、`type`、`created_at`、
//! `content`、顶层 `model`、`input_tokens`/`output_tokens`、可选 `thinking`、`tool_calls`。
//!
//! ## 取舍
//! - 删除固定拒绝（GUI/CLI 历史由客户端自管，外部删除会破坏其索引）。
//! - 无稳定 CLI resume 契约，不伪造续跑命令；本机无数据时路径扫描正确、列表为空。

use std::{env, fs, path::{Path, PathBuf}};

use serde_json::{json, Map, Value};

use rusqlite::{Connection, OpenFlags};

use super::{collect_jsonl_files, for_each_jsonl, parse_ts, truncate_chars, extra_common::*};

pub(crate) const PROVIDER_ID: &str = "agy";
pub(crate) const LABEL: &str = "Antigravity CLI";

/// 排序后的直接子目录（非目录条目 / 符号链接目录跳过；与参考口径一致）。
fn sorted_subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flat_map(|rd| {
            rd.filter_map(|entry| {
                entry.ok().and_then(|e| {
                    e.file_type()
                        .ok()
                        .and_then(|t| t.is_dir().then(|| e.path()))
                })
            })
        })
        .collect();
    out.sort();
    out
}

/// Orca 槽位目录名：会话 id 哈希前 32 位十六进制。
fn is_orca_slot(dir: &Path) -> bool {
    dir.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| {
            name.len() == 32 && name.bytes().all(|b| b.is_ascii_hexdigit())
        })
}

/// AGY 扫描根：本机 CLI / IDE / ACP 槽位 + T3 Code 实例槽位 + Orca 会话槽位。
/// 桌面版 `~/.gemini/antigravity/brain` 已由既有 gemini provider 覆盖，这里不再重复扫描。
pub(crate) fn roots(home: &Path) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = [
        "antigravity-cli",
        "antigravity-ide",
        "antigravity-acp",
    ]
    .map(|slot| home.join(".gemini").join(slot).join("brain"))
    .to_vec();

    // T3 Code：<t3_home>/{userdata,dev}/providers/antigravity/<instance>/antigravity-acp/brain。
    let mut t3_homes: Vec<PathBuf> = Vec::new();
    if let Some(env_home) = env::var_os("T3CODE_HOME").filter(|v| !v.is_empty()) {
        t3_homes.push(PathBuf::from(env_home));
    }
    t3_homes.push(home.join(".t3"));
    for t3 in t3_homes {
        for state in ["userdata", "dev"] {
            let instances = t3.join(state).join("providers").join("antigravity");
            for instance in sorted_subdirs(&instances) {
                roots.push(instance.join("antigravity-acp").join("brain"));
            }
        }
    }

    // Orca 槽位：<appdata>/orca/agy-sessions/<32hex>/brain；~/.gemini/sessions/<32hex>/brain。
    let app_data = dirs::config_dir().unwrap_or_else(|| home.to_path_buf());
    let slot_roots = [
        app_data.join("orca").join("agy-sessions"),
        home.join(".gemini").join("sessions"),
    ];
    for slot_root in slot_roots {
        for slot in sorted_subdirs(&slot_root).into_iter().filter(|p: &PathBuf| is_orca_slot(p)) {
            roots.push(slot.join("brain"));
        }
    }

    roots
}

/// 会话 id 形态：非空且仅含字母数字 / 连字符（对齐 cc-switch agy.rs:358-360）。
fn valid_session_id(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// brain 根下是否存在路径含该会话 id 的转录文件（索引守卫用，对齐参考 valid_transcript）。
fn transcript_exists_under(root: &Path, id: &str) -> bool {
    let mut files = Vec::new();
    collect_jsonl_files(root, &mut files);
    files
        .iter()
        .any(|f| f.to_string_lossy().contains(id))
}

/// 从 `workspace_uris` JSON 数组取首个 `file://` URI 并解码为本地路径；失败返回 `None`。
fn parse_first_file_uri(uris_json: &str) -> Option<String> {
    let uris: Vec<String> = serde_json::from_str(uris_json).ok()?;
    let uri = uris.into_iter().find(|u| u.starts_with("file://"))?;
    let rest = uri.strip_prefix("file://")?;
    // Windows 标准 file URI 为 file:///C:/... ：去掉开头斜杠后保留盘符。
    let path = if rest.len() >= 3 && rest.as_bytes()[0] == b'/' && rest.as_bytes()[2] == b':' {
        &rest[1..]
    } else {
        rest
    };
    Some(urlencoding::decode(path).ok()?.into_owned())
}

/// 解析索引库时间：优先 RFC3339（parse_ts），其次 `YYYY-MM-DD HH:MM:SS%.f%:z`，
/// 最后按 UTC 解释的无时区格式（对齐 cc-switch agy.rs:758-763）。
fn parse_db_datetime(raw: &str) -> Option<i64> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if let Some(ms) = parse_ts(&Value::String(raw.to_string())) {
        return Some(ms);
    }
    if let Ok(dt) = chrono::DateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S%.f%:z") {
        return Some(dt.timestamp_millis());
    }
    chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S%.f")
        .ok()
        .map(|dt| dt.and_utc().timestamp_millis())
}

/// 扫描 agy 客户端索引库 `conversation_summaries.db`，补充转录文件缺失时的索引-only 会话。
///
/// 对齐 cc-switch `session_manager/providers/agy.rs::read_summaries`（690-789）：
/// - 仅主会话（`nesting_depth == 0` 且 `agent_name` 为空）、`step_count > 0`；
/// - `conversations/` 目录存在但该会话既无 `<id>.db` 也无 brain 转录时跳过（陈旧索引守卫，
///   参考 agy.rs:741-746）；
/// - `workspace_uris` 首个 file:// URI 解析为 projectDir；标题缺省回退 preview 截断；
/// - 索引-only 行**不带 sourcePath**，前端展示诚实空态，不伪造消息正文。
pub(crate) fn scan_index(home: &Path) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for root in roots(home) {
        let Some(base) = root.parent() else {
            continue;
        };
        let db_path = base.join("conversation_summaries.db");
        if !db_path.is_file() {
            continue;
        }
        let Ok(conn) = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        else {
            continue;
        };
        let sql = "SELECT conversation_id, title, workspace_uris, preview, last_modified_time, step_count, nesting_depth, agent_name FROM conversation_summaries";
        let fallback = "SELECT conversation_id, title, workspace_uris, preview, last_modified_time, 1, 0, '' FROM conversation_summaries";
        let Ok(mut stmt) = conn.prepare(sql).or_else(|_| conn.prepare(fallback)) else {
            continue;
        };
        let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                r.get::<_, Option<i64>>(5)?.unwrap_or(1),
                r.get::<_, Option<i64>>(6)?.unwrap_or(0),
                r.get::<_, Option<String>>(7)?.unwrap_or_default(),
            ))
        }) else {
            continue;
        };
        let conv_dir = base.join("conversations");
        let has_conv_dir = conv_dir.is_dir();
        for row in rows.flatten() {
            let (id, title, uris, preview, modified, step_count, nesting_depth, agent_name) = row;
            if !valid_session_id(&id) {
                continue;
            }
            if nesting_depth > 0 || !agent_name.trim().is_empty() {
                continue;
            }
            if step_count <= 0 {
                continue;
            }
            // conversations/ 存在但该会话既无独立 db 也无 brain 转录 → 陈旧索引，跳过。
            if has_conv_dir
                && !conv_dir.join(format!("{id}.db")).is_file()
                && !transcript_exists_under(&root, &id)
            {
                continue;
            }
            let project_dir = parse_first_file_uri(&uris);
            let last_active_at = parse_db_datetime(&modified);
            let preview_text = preview.trim();
            let title = {
                let t = title.trim();
                if !t.is_empty() {
                    t.to_string()
                } else if !preview_text.is_empty() {
                    truncate_chars(preview_text, 80)
                } else {
                    // 无标题也无预览：不伪造标题，跳过。
                    continue;
                }
            };
            let mut meta = Map::new();
            meta.insert("providerId".into(), json!(PROVIDER_ID));
            meta.insert("sessionId".into(), json!(id));
            meta.insert("title".into(), json!(title));
            if !preview_text.is_empty() {
                meta.insert("summary".into(), json!(truncate_chars(preview_text, 160)));
            }
            if let Some(dir) = project_dir {
                meta.insert("projectDir".into(), json!(dir));
            }
            if let Some(ts) = last_active_at {
                meta.insert("lastActiveAt".into(), json!(ts));
            }
            meta.insert("slot".into(), json!(slot_of(&root)));
            meta.insert("indexOnly".into(), json!(true));
            out.push(Value::Object(meta));
        }
    }
    out
}

fn transcript_kind(path: &Path) -> Option<&'static str> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    match name {
        "transcript_full.jsonl" => Some("full"),
        "transcript.jsonl" => Some("short"),
        _ => None,
    }
}

/// 从转录路径反推所属槽位（cli / ide / acp）；仅 CLI 槽位有 `agy --conversation` 续跑契约。
fn slot_of(path: &Path) -> &'static str {
    let name = path.to_string_lossy();
    if name.contains("antigravity-cli") {
        "cli"
    } else if name.contains("antigravity-ide") {
        "ide"
    } else if name.contains("antigravity-acp") {
        "acp"
    } else {
        "unknown"
    }
}

/// 从转录路径反推 brain UUID。
fn brain_session_id(path: &Path) -> Option<String> {
    let mut dir = path.parent();
    while let Some(d) = dir {
        let parent_is_brain = d
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            == Some("brain");
        if parent_is_brain {
            return d.file_name().and_then(|n| n.to_str()).map(str::to_string);
        }
        dir = d.parent();
    }
    path.file_stem().and_then(|s| s.to_str()).map(str::to_string)
}

/// 列表索引缓存依赖：精简份 `transcript.jsonl` 依赖同目录完整份是否存在。
pub(crate) fn list_cache_deps(path: &Path) -> Vec<PathBuf> {
    if transcript_kind(path) == Some("short") {
        if let Some(parent) = path.parent() {
            return vec![parent.join("transcript_full.jsonl")];
        }
    }
    Vec::new()
}

fn record_role(record: &Value) -> Option<&str> {
    match record.get("source").and_then(Value::as_str) {
        Some("USER_EXPLICIT") => Some("user"),
        Some("MODEL") => Some("assistant"),
        _ => None,
    }
}

/// 扫描单个 AGY 会话文件；无有效记录返回 None。
pub(crate) fn scan_file(path: &Path) -> Option<Value> {
    transcript_kind(path)?;
    let mut message_count = 0u32;
    let mut first_user: Option<String> = None;
    let mut last_text: Option<String> = None;
    let mut model: Option<String> = None;
    let mut created_at: Option<i64> = None;
    let mut last_active_at: Option<i64> = None;

    let _ = for_each_jsonl(path, |record| {
        let Some(role) = record_role(record) else {
            return;
        };
        message_count += 1;
        let text = content_text(record.get("content"));
        if !text.trim().is_empty() {
            if role == "user" && first_user.is_none() {
                first_user = Some(text.trim().to_string());
            }
            last_text = Some(text.trim().to_string());
        }
        if model.is_none() {
            model = record
                .get("model")
                .and_then(Value::as_str)
                .map(str::to_string);
        }
        let ts = parse_ts(record.get("created_at").unwrap_or(&Value::Null));
        if let Some(ts) = ts {
            created_at = Some(created_at.map_or(ts, |old| old.min(ts)));
            last_active_at = Some(last_active_at.map_or(ts, |old| old.max(ts)));
        }
    });

    if message_count == 0 {
        return None;
    }

    let session_id = brain_session_id(path)?;
    let title = first_user.and_then(|s| title_of(&s));
    let summary = last_text.as_deref().and_then(summary_of);

    let mut meta = Map::new();
    meta.insert("providerId".into(), json!(PROVIDER_ID));
    meta.insert("sessionId".into(), json!(session_id));
    if let Some(title) = title {
        meta.insert("title".into(), json!(title));
    }
    if let Some(summary) = summary {
        meta.insert("summary".into(), json!(summary));
    }
    if let Some(created_at) = created_at {
        meta.insert("createdAt".into(), json!(created_at));
    }
    if let Some(last_active_at) = last_active_at {
        meta.insert("lastActiveAt".into(), json!(last_active_at));
    }
    meta.insert("sourcePath".into(), json!(path.to_string_lossy()));
    meta.insert("slot".into(), json!(slot_of(path)));
    meta.insert("messageCount".into(), json!(message_count));
    meta.insert("model".into(), json!(model));
    Some(Value::Object(meta))
}

/// 读取 AGY 会话消息，归一化为简化 blocks。
pub(crate) fn parse_messages(path: &Path) -> Result<(Vec<Value>, Option<Value>), String> {
    let mut messages: Vec<Value> = Vec::new();
    let mut session_model: Option<String> = None;
    let mut turn = 0u32;

    let _ = for_each_jsonl(path, |record| {
        let Some(role) = record_role(record) else {
            return;
        };
        let ts = parse_ts(record.get("created_at").unwrap_or(&Value::Null));
        let id = record.get("id").and_then(Value::as_str).map(str::to_string);

        let mut blocks: Vec<Value> = Vec::new();
        if let Some(text) = record.get("content").and_then(Value::as_str) {
            if let Some(b) = text_block(text) {
                blocks.push(b);
            }
        }
        if let Some(thinking) = record.get("thinking").and_then(Value::as_str) {
            if let Some(b) = thinking_block(thinking) {
                blocks.push(b);
            }
        }
        if let Some(calls) = record.get("tool_calls").and_then(Value::as_array) {
            for call in calls {
                let input = call.get("args").or_else(|| call.get("arguments"));
                blocks.push(tool_call_block(
                    call.get("id").and_then(Value::as_str),
                    call.get("name").and_then(Value::as_str),
                    input,
                ));
            }
        }
        // cc-switch agy.rs::media_images：record.media[] 内联 base64 / data URL / 本地 uri。
        if let Some(media) = record.get("media") {
            blocks.extend(super::content::extract_media_images(media));
        }

        if blocks.is_empty() {
            return;
        }
        if role == "user" {
            turn += 1;
        }
        let model = record.get("model").and_then(Value::as_str).map(str::to_string);
        if model.is_some() {
            session_model = model.clone();
        }
        let tokens = tokens_meta(Some(record));

        let mut msg = Map::new();
        msg.insert("role".into(), json!(role));
        if let Some(ts) = ts {
            msg.insert("ts".into(), json!(ts));
        }
        if let Some(id) = id {
            msg.insert("id".into(), json!(id));
        }
        if role == "user" {
            msg.insert("turnId".into(), json!(format!("t{turn}")));
        }
        msg.insert("blocks".into(), json!(blocks));
        if let Some(meta) = message_meta(model.as_deref(), tokens.as_ref()) {
            msg.insert("meta".into(), meta);
        }
        messages.push(Value::Object(msg));
    });

    let meta = json!({
        "providerId": PROVIDER_ID,
        "sessionId": brain_session_id(path),
        "model": session_model,
    });
    Ok((messages, Some(meta)))
}

/// AGY 会话由客户端自管，会话页固定拒绝删除。
pub(crate) fn delete_handler(_payload: &Value, _home: &Path) -> Result<Value, String> {
    refuse_delete(
        "Antigravity 会话由 Antigravity CLI / IDE 自行管理，暂不支持在会话页删除；请在客户端内删除会话。",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn write_transcript(dir: &Path, session: &str, name: &str, content: &str) -> PathBuf {
        let path = dir
            .join(".gemini")
            .join("antigravity-cli")
            .join("brain")
            .join(session)
            .join(".system_generated")
            .join("logs")
            .join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn scan_reads_user_model_and_model_field() {
        let dir = tempdir().unwrap();
        let events = [
            r#"{"source":"USER_EXPLICIT","type":"USER_INPUT","created_at":"2026-03-06T10:00:00Z","content":"跑一下基准"}"#,
            r#"{"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"2026-03-06T10:00:01Z","model":"gemini-4-hydrogen-high","content":"收到","thinking":"先看依赖"}"#,
        ]
        .join("\n");
        let path = write_transcript(dir.path(), "brain-1", "transcript_full.jsonl", &events);

        let meta = scan_file(&path).expect("应解析");
        assert_eq!(meta["providerId"], "agy");
        assert_eq!(meta["sessionId"], "brain-1");
        assert_eq!(meta["title"], "跑一下基准");
        assert_eq!(meta["messageCount"], 2);
        assert_eq!(meta["model"], "gemini-4-hydrogen-high");
        assert_eq!(meta["slot"], "cli");

        let (messages, detail) = parse_messages(&path).unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[1]["blocks"][1]["type"], "thinking");
        assert_eq!(detail.unwrap()["sessionId"], "brain-1");
    }

    #[test]
    fn scan_rejects_step_product_files() {
        let dir = tempdir().unwrap();
        let path = write_transcript(dir.path(), "brain-2", "00000001.jsonl", "{}");
        assert!(scan_file(&path).is_none());
    }

    #[test]
    fn roots_include_t3_instances_and_orca_slots() {
        let dir = tempdir().unwrap();
        // T3 实例槽位：<t3>/userdata/providers/antigravity/<instance>/antigravity-acp/brain。
        let t3_inst = dir
            .path()
            .join(".t3/userdata/providers/antigravity/inst-a/antigravity-acp/brain");
        fs::create_dir_all(&t3_inst).unwrap();
        // Orca 槽位：~/.gemini/sessions/<32hex>/brain。
        let slot = "a1b2c3d4e5f6a7b8c9d0e1f2a3b4c5d6";
        let orca = dir.path().join(".gemini/sessions").join(slot).join("brain");
        fs::create_dir_all(&orca).unwrap();
        // 非槽位目录（长度 / 字符不符）不被当成 Orca 槽位。
        let junk = dir.path().join(".gemini/sessions").join("not-a-slot");
        fs::create_dir_all(&junk).unwrap();

        let roots = roots(dir.path());
        assert!(roots.iter().any(|r| r == &t3_inst));
        assert!(roots.iter().any(|r| r == &orca));
        assert!(!roots.iter().any(|r| r == &junk));
    }

    #[test]
    fn delete_is_refused() {
        let result = delete_handler(&json!({"sourcePath":"x"}), Path::new("/")).unwrap();
        assert_eq!(result["success"], false);
    }

    /// 建一个与本机 conversation_summaries.db 同构的最小表（仅测试用到的列）。
    fn create_summaries_db(path: &Path) -> Connection {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE conversation_summaries (
                conversation_id TEXT PRIMARY KEY, title TEXT NOT NULL DEFAULT '',
                preview TEXT NOT NULL DEFAULT '', step_count INTEGER NOT NULL DEFAULT 0,
                last_modified_time DATETIME NOT NULL, workspace_uris TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT '', source TEXT NOT NULL DEFAULT '',
                project_id TEXT NOT NULL DEFAULT '', agent_name TEXT NOT NULL DEFAULT '',
                parent_conversation_id TEXT NOT NULL DEFAULT '', nesting_depth INTEGER NOT NULL DEFAULT 0,
                battle_id TEXT NOT NULL DEFAULT '', winning_conversation_id TEXT NOT NULL DEFAULT '',
                not_fully_idle NUMERIC NOT NULL DEFAULT false, killed NUMERIC NOT NULL DEFAULT false,
                last_user_input_time DATETIME NOT NULL DEFAULT '2026-12-03 11:20:35.4191883+00:00', last_user_input_step_index INTEGER NOT NULL DEFAULT -1,
                app_data_dir TEXT NOT NULL DEFAULT '', raw_summary BLOB, group_id TEXT NOT NULL DEFAULT ''
            );",
        )
        .unwrap();
        conn
    }

    #[allow(clippy::too_many_arguments)]
    fn insert_summary(
        conn: &Connection,
        id: &str,
        title: &str,
        preview: &str,
        step_count: i64,
        workspace_uris: &str,
        nesting_depth: i64,
        agent_name: &str,
    ) {
        conn.execute(
            "INSERT INTO conversation_summaries
                (conversation_id,title,preview,step_count,last_modified_time,workspace_uris,nesting_depth,agent_name)
             VALUES (?1,?2,?3,?4,'2026-12-03 11:20:35.4191883+00:00',?5,?6,?7)",
            rusqlite::params![id, title, preview, step_count, workspace_uris, nesting_depth, agent_name],
        )
        .unwrap();
    }

    #[test]
    fn scan_index_reads_main_session_and_maps_fields() {
        let dir = tempdir().unwrap();
        let base = dir.path().join(".gemini/antigravity-cli");
        fs::create_dir_all(base.join("brain")).unwrap();
        let conn = create_summaries_db(&base.join("conversation_summaries.db"));
        insert_summary(
            &conn,
            "c81649f4-1914-4abb-bf7e-7e18ce2551d0",
            "",
            "你好",
            2,
            r#"["file:///D:/WorkBuddy/demo"]"#,
            0,
            "",
        );
        drop(conn);

        let rows = scan_index(dir.path());
        assert_eq!(rows.len(), 1, "{rows:?}");
        let row = &rows[0];
        assert_eq!(row["sessionId"], "c81649f4-1914-4abb-bf7e-7e18ce2551d0");
        // 标题缺省回退 preview。
        assert_eq!(row["title"], "你好");
        assert_eq!(row["summary"], "你好");
        assert_eq!(row["projectDir"], "D:/WorkBuddy/demo");
        assert_eq!(row["slot"], "cli");
        assert_eq!(row["indexOnly"], true);
        assert!(row["lastActiveAt"].as_i64().unwrap() > 0);
        // 索引-only 行不伪造 sourcePath（前端据此展示诚实空态）。
        assert!(row.get("sourcePath").is_none());
    }

    #[test]
    fn scan_index_skips_stale_row_when_conversations_dir_has_no_db_or_transcript() {
        let dir = tempdir().unwrap();
        let base = dir.path().join(".gemini/antigravity-cli");
        fs::create_dir_all(base.join("brain")).unwrap();
        // 空 conversations/ 目录触发陈旧索引守卫（参考 agy.rs:741-746）。
        fs::create_dir_all(base.join("conversations")).unwrap();
        let conn = create_summaries_db(&base.join("conversation_summaries.db"));
        insert_summary(&conn, "c81649f4-1914-4abb-bf7e-7e18ce2551d0", "标题", "预览", 2, "[]", 0, "");
        drop(conn);

        assert!(scan_index(dir.path()).is_empty());
    }

    #[test]
    fn scan_index_filters_subagents_and_zero_steps() {
        let dir = tempdir().unwrap();
        let base = dir.path().join(".gemini/antigravity-ide");
        fs::create_dir_all(base.join("brain")).unwrap();
        let conn = create_summaries_db(&base.join("conversation_summaries.db"));
        // 子代理（nesting_depth>0）。
        insert_summary(&conn, "sub-1", "子代理", "x", 2, "[]", 1, "");
        // 命名 agent 会话。
        insert_summary(&conn, "agent-1", "Agent", "x", 2, "[]", 0, "reviewer");
        // 零步会话。
        insert_summary(&conn, "zero-1", "零步", "x", 0, "[]", 0, "");
        drop(conn);

        assert!(scan_index(dir.path()).is_empty());
    }

    #[test]
    fn scan_index_returns_empty_without_db() {
        let dir = tempdir().unwrap();
        fs::create_dir_all(dir.path().join(".gemini/antigravity-cli/brain")).unwrap();
        assert!(scan_index(dir.path()).is_empty());
    }

    #[test]
    fn parse_first_file_uri_and_db_datetime() {
        assert_eq!(
            parse_first_file_uri(r#"["file:///D:/WorkBuddy/demo%20x"]"#).as_deref(),
            Some("D:/WorkBuddy/demo x")
        );
        assert_eq!(parse_first_file_uri("[]"), None);
        assert!(parse_db_datetime("2026-12-03 11:20:35.4191883+00:00").is_some());
        assert!(parse_db_datetime("2026-12-03 11:20:35").is_some());
        assert_eq!(parse_db_datetime(""), None);
    }
}
