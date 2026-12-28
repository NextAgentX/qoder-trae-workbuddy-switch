//! 国内版 CodeBuddy 的 IDE / CLI 共用 projects。会话表只有账号，模型取自请求。
use super::{
    build_source_limits, collect_rate_limit_errors, is_attempt_record, is_success_record, nonempty,
    parse_source_error, scan_source, table_columns, ClientLimitEntry, ClientSource, FileScan,
    Region, SessionMeta,
};
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashMap, path::Path, time::Duration};

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub(super) struct Activity {
    attempt: i64,
    success: i64,
}

/// 只在解析当前文件时保留请求映射，缓存不存请求 ID 或消息内容。
#[derive(Default)]
pub(super) struct Requests {
    models: HashMap<String, String>,
}

fn field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

impl Requests {
    pub(super) fn observe(&mut self, scan: &mut FileScan, row: &Value, timestamp: i64) {
        let Some(provider) = row.get("providerData") else {
            return;
        };
        let request = field(provider, "conversationRequestId");
        let direct = field(provider, "requestModelId").or_else(|| field(provider, "model"));
        if let (Some(id), Some(model)) = (request, direct) {
            if self.models.get(id).map(String::as_str) != Some(model) {
                self.models.insert(id.to_owned(), model.to_owned());
            }
        }
        // 按追加顺序读取，只能回看同一请求。后续换模型不能改写历史错误。
        let model =
            direct.or_else(|| request.and_then(|id| self.models.get(id).map(String::as_str)));
        let error = provider.get("error").filter(|v| v.is_object());
        if let Some(err) = error {
            if let Some(mut record) =
                parse_source_error(row, err, timestamp, ClientSource::CodeBuddy)
            {
                if record.session_id.is_empty() {
                    record.session_id.clone_from(&scan.session_id);
                }
                record.request_model = model.map(str::to_owned);
                scan.errors.push(record);
            }
        }
        let Some(model) = model else { return };
        let activity = scan.model_activity.entry(model.to_owned()).or_default();
        if is_attempt_record(row) {
            activity.attempt = activity.attempt.max(timestamp);
        }
        if error.is_none() && is_success_record(row) {
            activity.success = activity.success.max(timestamp);
        }
    }
}

/// 同一标识若对应不同账号则放弃归属，不能根据当前登录状态猜测。
fn session_meta(path: &Path) -> SessionMeta {
    let mut meta = SessionMeta::new();
    let Ok(conn) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return meta;
    };
    let _ = conn.busy_timeout(Duration::from_secs(2));
    let columns = table_columns(&conn, "conversations");
    let runtime = if columns.iter().any(|key| key == "runtime_session_id") {
        "runtime_session_id"
    } else {
        "NULL"
    };
    let sql = format!("SELECT id, {runtime}, user_id FROM conversations");
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return meta;
    };
    let Ok(mut rows) = stmt.query([]) else {
        return meta;
    };
    while let Ok(Some(row)) = rows.next() {
        let uid = nonempty(row.get::<_, String>(2).ok());
        for column in [0, 1] {
            let Some(key) = nonempty(row.get::<_, String>(column).ok()) else {
                continue;
            };
            let entry = meta.entry(key).or_insert_with(|| (None, uid.clone()));
            if entry.1 != uid {
                entry.1 = None;
            }
        }
    }
    meta
}

pub(super) fn limits_in(
    root: &Path,
    since_ms: i64,
    names: &HashMap<String, String>,
    now: i64,
) -> (Vec<ClientLimitEntry>, usize, usize) {
    let scans = scan_source(&root.join("projects"), since_ms, ClientSource::CodeBuddy);
    if scans.iter().all(|scan| scan.errors.is_empty()) {
        return (Vec::new(), 0, 0);
    }
    let meta = session_meta(&root.join("codebuddy.db"));
    // 收集所有会话，包括限流后新开的、只有成功产出的会话。
    let mut by_uid: HashMap<&str, HashMap<String, Activity>> = HashMap::new();
    for scan in &scans {
        let Some((_, Some(uid))) = meta.get(&scan.session_id) else {
            continue;
        };
        let models = by_uid.entry(uid).or_default();
        for (model, activity) in &scan.model_activity {
            let item = models.entry(model.clone()).or_default();
            item.success = item.success.max(activity.success);
            item.attempt = item.attempt.max(activity.attempt);
        }
    }
    let (mut errors, skipped) = collect_rate_limit_errors(scans);
    for error in &mut errors {
        let Some(model) = &error.request_model else {
            continue;
        };
        let Some((_, Some(uid))) = meta.get(&error.session_id) else {
            continue;
        };
        if let Some(activity) = by_uid.get(uid.as_str()).and_then(|m| m.get(model.as_str())) {
            error.file_success_ms = activity.success;
            error.file_attempt_ms = activity.attempt;
        }
    }
    let scanned = errors.len();
    let entries = build_source_limits(
        ClientSource::CodeBuddy,
        Region::Cn,
        errors,
        &meta,
        names,
        now,
    );
    (entries, scanned, skipped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::client_limits::LimitState;
    use serde_json::json;

    fn line(session: &str, ts: i64, data: Value) -> String {
        let mut row = json!({"type":"message","role":"assistant","status":"completed",
            "sessionId":session,"timestamp":ts,"providerData":data});
        if row["providerData"]["error"].is_object() {
            row["status"] = json!("failed");
        }
        format!("{row}\n")
    }

    fn fixture() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("projects")).unwrap();
        Connection::open(dir.path().join("codebuddy.db"))
            .unwrap()
            .execute_batch(
                "
            CREATE TABLE conversations(id TEXT, runtime_session_id TEXT, user_id TEXT);
            INSERT INTO conversations VALUES ('a','s1','u1'),('s2','other','u1'),
                ('s3','collision','u2'), ('s4','collision','u1');",
            )
            .unwrap();
        dir
    }

    #[test]
    fn request_model_survives_switch_and_warm_refresh_until_same_model_succeeds() {
        let dir = fixture();
        let root = dir.path();
        let names = HashMap::from([("u1".to_owned(), "first".to_owned())]);
        let rows = line(
            "s1",
            10,
            json!({"conversationRequestId":"r","requestModelId":"pro","model":"alias"}),
        ) + &line(
            "s1",
            11,
            json!({"conversationRequestId":"x","model":"flash"}),
        ) + &line(
            "s1",
            12,
            json!({"conversationRequestId":"r","error":{"code":6004,"status":429,
                "message":"429 使用量已超出频率限制，将在 2026-12-28 14:40:36 UTC+8 重置"}}),
        ) + &line(
            "s1",
            13,
            json!({"conversationRequestId":"x","model":"flash"}),
        );
        let path = root.join("projects/s1.jsonl");
        std::fs::write(&path, &rows).unwrap();
        std::fs::write(
            root.join("projects/s3.jsonl"),
            line("s3", 14, json!({"model":"pro"})),
        )
        .unwrap();
        for since in [0, 9] {
            let (entries, scanned, skipped) = limits_in(root, since, &names, 20);
            assert_eq!((entries.len(), scanned, skipped), (1, 1, 0));
            let entry = &entries[0];
            assert_eq!(entry.account.as_deref(), Some("first"));
            assert_eq!(entry.model.as_deref(), Some("pro"));
            assert_eq!(entry.state, LimitState::Unknown);
            assert_eq!(json!(entry)["source"], "codebuddy");
            assert_eq!(
                limits_in(root, since, &names, entry.reset_at.unwrap()).0[0].state,
                LimitState::Recovered
            );
        }
        std::fs::write(
            &path,
            rows + &line(
                "s1",
                15,
                json!({"model":"pro","error":{"status":502,"code":502}}),
            ),
        )
        .unwrap();
        let (entries, _, skipped) = limits_in(root, 0, &names, 20);
        assert_eq!(skipped, 1);
        assert_eq!(entries[0].state, LimitState::Active);
        std::fs::write(
            root.join("projects/s2.jsonl"),
            line("s2", 16, json!({"model":"pro"})),
        )
        .unwrap();
        let entry = limits_in(root, 0, &names, 20).0.remove(0);
        assert_eq!(entry.evidence_at, Some(16));
        assert_eq!(entry.state, LimitState::Recovered);
        assert_eq!(limits_in(root, 13, &names, 20).1, 0);
    }

    #[test]
    fn missing_model_conflicting_owners_and_unavailable_db_preserve_events() {
        let dir = fixture();
        let root = dir.path();
        let rows = line("collision", 1, json!({"error":{"code":6020,"status":429}}))
            + &line("collision", 2, json!({"error":{"code":6020,"status":429}}))
            + &line(
                "collision",
                3,
                json!({"requestModelId":"pro","error":{"status":429}}),
            )
            + &line("collision", 4, json!({"model":"pro"}))
            + "{incomplete";
        std::fs::write(root.join("projects/collision.jsonl"), rows).unwrap();
        let names = HashMap::new();
        for missing in [false, true] {
            if missing {
                std::fs::remove_file(root.join("codebuddy.db")).unwrap();
            }
            let (entries, count, _) = limits_in(root, 0, &names, 10);
            assert_eq!(count, 3);
            assert_eq!(entries.len(), 2);
            assert!(entries.iter().all(|e| e.account_uid.is_none()));
            let queued = entries.iter().find(|e| e.code == Some(6020)).unwrap();
            assert_eq!(queued.occurrences, 2);
            assert!(queued.model.is_none());
            assert_eq!(queued.state, LimitState::Unknown);
            assert_eq!(root.join("codebuddy.db").exists(), !missing);
        }
    }
}
