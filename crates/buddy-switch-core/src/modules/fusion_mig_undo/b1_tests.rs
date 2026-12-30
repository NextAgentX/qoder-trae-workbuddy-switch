//! Wave 8 B1 新增自测：泛型引擎落 SQLite、原生 BLOB、真实 `.db` 迁移/Undo、源发现与加密快照。
//!
//! 全部为真实行为断言；临时目录自写 RAII，不依赖 `tempfile` crate；临时目录 Drop 前先
//! 释放 `Connection` 句柄。

use super::engine::run_migration;
use super::store::MigrationStore;
use super::sqlite_runner::{run_sqlite_file_migration, undo_sqlite_file_migration};
use super::sqlite_store::{create_schema, SqliteMigrationStore, SQLITE_MAGIC};
use super::source_snapshot::{
    create_encrypted_source_snapshot, discover_cc_switch_sources, open_encrypted_source_snapshot,
};
use rusqlite::types::Value as SqlValue;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "w8-b1-{}-{}-{}-{}",
            std::process::id(),
            tag,
            nanos,
            n
        ));
        fs::create_dir_all(&dir).unwrap();
        Self { path: dir }
    }

    fn join(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn kv(k: &str, v: &str) -> BTreeMap<String, Value> {
    let mut m = BTreeMap::new();
    m.insert("key".to_string(), Value::String(k.to_string()));
    m.insert("value".to_string(), Value::String(v.to_string()));
    m
}

fn settings_source(rows: &[(&str, &str)]) -> BTreeMap<String, Vec<BTreeMap<String, Value>>> {
    let mut map = BTreeMap::new();
    map.insert(
        "settings".to_string(),
        rows.iter().map(|(k, v)| kv(k, v)).collect(),
    );
    map
}

fn count_rows(conn: &rusqlite::Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT count(*) FROM \"{table}\""), [], |r| r.get(0))
        .unwrap()
}

// ---------------------------------------------------------------------------
// B2. 泛型引擎：同一个 run_migration 直接写进真实 SQLite
// ---------------------------------------------------------------------------

#[test]
fn generic_engine_writes_into_sqlite_store() {
    let mut s = SqliteMigrationStore::open_in_memory().unwrap();
    create_schema(s.connection()).unwrap();
    let source = settings_source(&[("k1", "v1"), ("k2", "v2")]);

    let outcome = run_migration(&source, &mut s, false, "b1-generic", "fp").unwrap();
    assert_eq!(outcome.report.total_inserted, 2);
    assert!(s.get("settings", r#"["k1"]"#).unwrap().is_some());
    assert!(s.get("settings", r#"["k2"]"#).unwrap().is_some());
    let again = run_migration(&source, &mut s, false, "b1-generic-again", "fp").unwrap();
    assert_eq!(again.report.total_unchanged, 2);
    s.close();
}

#[test]
fn generic_engine_dry_run_leaves_sqlite_untouched() {
    let mut s = SqliteMigrationStore::open_in_memory().unwrap();
    create_schema(s.connection()).unwrap();
    let source = settings_source(&[("k1", "v1")]);
    let outcome = run_migration(&source, &mut s, true, "b1-dry", "fp").unwrap();
    assert_eq!(outcome.report.total_inserted, 1);
    assert!(s.get("settings", r#"["k1"]"#).unwrap().is_none());
    s.close();
}

// ---------------------------------------------------------------------------
// B2. 原生 BLOB：typeof = blob，0x00 / 0xff 字节往返一致；文本仍是 text
// ---------------------------------------------------------------------------

#[test]
fn native_blob_roundtrip_with_null_and_ff_bytes() {
    let mut s = SqliteMigrationStore::open_in_memory().unwrap();
    s.connection()
        .execute_batch("CREATE TABLE b1_blob (id TEXT PRIMARY KEY, payload BLOB);")
        .unwrap();
    let blob = vec![0x00u8, 0xff, 0x10, 0x00, 0xab, 0xcd, 0x7f];
    s.upsert_native_row(
        "b1_blob",
        &["id", "payload"],
        vec![SqlValue::Text("b1".into()), SqlValue::Blob(blob.clone())],
    )
    .unwrap();

    let (kind, back): (String, Vec<u8>) = s
        .connection()
        .query_row(
            "SELECT typeof(payload), payload FROM b1_blob WHERE id = ?1",
            ["b1"],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(kind, "blob");
    assert_eq!(back, blob);
    s.close();
}

#[test]
fn plain_text_value_stored_as_text_not_blob() {
    let mut s = SqliteMigrationStore::open_in_memory().unwrap();
    s.connection()
        .execute_batch("CREATE TABLE b1_txt (id TEXT PRIMARY KEY, label TEXT);")
        .unwrap();
    s.upsert_native_row(
        "b1_txt",
        &["id", "label"],
        vec![SqlValue::Text("t1".into()), SqlValue::Text("deadbeef".into())],
    )
    .unwrap();
    let kind: String = s
        .connection()
        .query_row(
            "SELECT typeof(label) FROM b1_txt WHERE id = ?1",
            ["t1"],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kind, "text");
    let text: String = s
        .connection()
        .query_row(
            "SELECT label FROM b1_txt WHERE id = ?1",
            ["t1"],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(text, "deadbeef");
    s.close();
}

#[test]
fn apply_sql_with_params_binds_native_blob() {
    let mut s = SqliteMigrationStore::open_in_memory().unwrap();
    s.connection()
        .execute_batch("CREATE TABLE b1_sql (id TEXT PRIMARY KEY, payload BLOB);")
        .unwrap();
    let changed = s
        .apply_sql_with_params(
            "INSERT INTO b1_sql (id, payload) VALUES (?1, ?2)",
            vec![SqlValue::Text("sql1".into()), SqlValue::Blob(vec![1, 2, 3, 254])],
        )
        .unwrap();
    assert_eq!(changed, 1);
    let (kind, back): (String, Vec<u8>) = s
        .connection()
        .query_row(
            "SELECT typeof(payload), payload FROM b1_sql WHERE id = ?1",
            ["sql1"],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(kind, "blob");
    assert_eq!(back, vec![1, 2, 3, 254]);
    s.close();
}

#[test]
fn upsert_native_row_replaces_existing_row_on_conflict() {
    let mut s = SqliteMigrationStore::open_in_memory().unwrap();
    s.connection()
        .execute_batch("CREATE TABLE b1_up (id TEXT PRIMARY KEY, payload BLOB);")
        .unwrap();
    s.upsert_native_row(
        "b1_up",
        &["id", "payload"],
        vec![SqlValue::Text("u1".into()), SqlValue::Blob(vec![1, 2, 3])],
    )
    .unwrap();
    s.upsert_native_row(
        "b1_up",
        &["id", "payload"],
        vec![SqlValue::Text("u1".into()), SqlValue::Blob(vec![9, 8, 7])],
    )
    .unwrap();
    let (kind, back): (String, Vec<u8>) = s
        .connection()
        .query_row(
            "SELECT typeof(payload), payload FROM b1_up WHERE id = ?1",
            ["u1"],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(kind, "blob");
    assert_eq!(back, vec![9, 8, 7]);
    s.close();
}

#[test]
fn apply_sql_text_param_is_bound_as_text() {
    let mut s = SqliteMigrationStore::open_in_memory().unwrap();
    s.connection()
        .execute_batch("CREATE TABLE b1_txt2 (id TEXT PRIMARY KEY, label TEXT);")
        .unwrap();
    let changed = s
        .apply_sql_with_params(
            "INSERT INTO b1_txt2 (id, label) VALUES (?1, ?2)",
            vec![
                SqlValue::Text("t1".into()),
                SqlValue::Text("hello".into()),
            ],
        )
        .unwrap();
    assert_eq!(changed, 1);
    let kind: String = s
        .connection()
        .query_row(
            "SELECT typeof(label) FROM b1_txt2 WHERE id = ?1",
            ["t1"],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kind, "text");
    s.close();
}

#[test]
fn discover_priority_follows_input_root_order() {
    let tmp = TempDir::new("discover-priority");
    let r1 = tmp.join("home1");
    let r2 = tmp.join("home2");
    fs::create_dir_all(&r1).unwrap();
    fs::create_dir_all(&r2).unwrap();
    fs::write(r1.join("config.json"), b"{}").unwrap();
    fs::write(r2.join(".claude.json"), b"{}").unwrap();
    let sources = discover_cc_switch_sources(&[r1.clone(), r2.clone()]);
    assert_eq!(sources.len(), 2);
    let first = sources.iter().find(|x| x.path.ends_with("config.json")).unwrap();
    let second = sources.iter().find(|x| x.path.ends_with(".claude.json")).unwrap();
    assert_eq!(first.priority, 0);
    assert_eq!(second.priority, 1);
}

// ---------------------------------------------------------------------------
// B3. 真实落盘 `.db` 迁移 + 跨进程重开 Undo
// ---------------------------------------------------------------------------

#[test]
fn real_db_migration_writes_rows_and_writes_journal() {
    let tmp = TempDir::new("real-migrate");
    let db = tmp.join("cc-switch.db");
    let journal = tmp.join("journal.json");
    let source = settings_source(&[("k1", "v1"), ("k2", "v2"), ("k3", "v3")]);

    let report = run_sqlite_file_migration(&db, &source, &journal, false, "b1-batch").unwrap();
    assert!(report.applied);
    assert_eq!(report.batch_id, "b1-batch");
    assert_eq!(report.rows_written, 3);
    assert!(journal.exists());

    let conn = rusqlite::Connection::open(&db).unwrap();
    assert_eq!(count_rows(&conn, "settings"), 3);
    drop(conn);

    let bytes = fs::read(&db).unwrap();
    assert_eq!(&bytes[0..16], SQLITE_MAGIC);
}

#[test]
fn dry_run_nonexistent_db_is_not_created() {
    let tmp = TempDir::new("dry-nonexist");
    let db = tmp.join("missing.db");
    let journal = tmp.join("journal.json");
    let source = settings_source(&[("k1", "v1")]);
    assert!(!db.exists());

    let report = run_sqlite_file_migration(&db, &source, &journal, true, "b1-dry").unwrap();
    assert!(!report.applied);
    assert!(!db.exists(), "dry-run 不得创建原本不存在的数据库");
    assert!(journal.exists(), "dry-run 仍应产出预览台账");
    assert_eq!(report.rows_written, 0);
}

#[test]
fn dry_run_existing_db_hash_unchanged() {
    let tmp = TempDir::new("dry-existing");
    let db = tmp.join("cc-switch.db");
    let journal1 = tmp.join("j1.json");
    let journal2 = tmp.join("j2.json");
    let seed = settings_source(&[("k1", "v1")]);
    run_sqlite_file_migration(&db, &seed, &journal1, false, "b1-seed").unwrap();

    let before = fs::read(&db).unwrap();
    let source = settings_source(&[("k2", "v2"), ("k3", "v3")]);
    let report = run_sqlite_file_migration(&db, &source, &journal2, true, "b1-dry2").unwrap();
    assert!(!report.applied);
    let after = fs::read(&db).unwrap();
    assert_eq!(before, after, "dry-run 不得改动已有数据库字节");

    let conn = rusqlite::Connection::open(&db).unwrap();
    assert_eq!(count_rows(&conn, "settings"), 1);
    drop(conn);
}

#[test]
fn undo_real_db_deletes_inserted_rows() {
    let tmp = TempDir::new("undo-delete");
    let db = tmp.join("cc-switch.db");
    let journal = tmp.join("journal.json");
    let source = settings_source(&[("k1", "v1"), ("k2", "v2")]);
    run_sqlite_file_migration(&db, &source, &journal, false, "b1-undo").unwrap();

    let undo = undo_sqlite_file_migration(&db, &journal).unwrap();
    assert!(undo.undone);
    assert_eq!(undo.deleted, 2);
    assert_eq!(undo.restored, 0);

    let conn = rusqlite::Connection::open(&db).unwrap();
    assert_eq!(count_rows(&conn, "settings"), 0);
    drop(conn);
}

#[test]
fn undo_protects_row_changed_by_external_sql() {
    let tmp = TempDir::new("undo-conflict");
    let db = tmp.join("cc-switch.db");
    let journal = tmp.join("journal.json");
    let source = settings_source(&[("k1", "v1"), ("k2", "v2")]);
    run_sqlite_file_migration(&db, &source, &journal, false, "b1-conflict").unwrap();

    // 外部 SQL 事后改过 k1（模拟用户迁移后修改）。
    {
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute("UPDATE settings SET value = 'user-changed' WHERE key = 'k1'", [])
            .unwrap();
        drop(conn);
    }

    let undo = undo_sqlite_file_migration(&db, &journal).unwrap();
    assert_eq!(undo.conflicts_skipped, 1);
    assert_eq!(undo.deleted, 1);
    assert_eq!(undo.conflicts.len(), 1);

    let conn = rusqlite::Connection::open(&db).unwrap();
    let kept: String = conn
        .query_row("SELECT value FROM settings WHERE key = 'k1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(kept, "user-changed");
    let k2_gone: i64 = conn
        .query_row("SELECT count(*) FROM settings WHERE key = 'k2'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(k2_gone, 0);
    drop(conn);
}

#[test]
fn undo_second_run_is_idempotent_already_undone() {
    let tmp = TempDir::new("undo-idem");
    let db = tmp.join("cc-switch.db");
    let journal = tmp.join("journal.json");
    let source = settings_source(&[("k1", "v1")]);
    run_sqlite_file_migration(&db, &source, &journal, false, "b1-idem").unwrap();
    let first = undo_sqlite_file_migration(&db, &journal).unwrap();
    assert!(first.undone);
    let second = undo_sqlite_file_migration(&db, &journal).unwrap();
    assert!(second.already_undone);
    assert!(!second.undone);
}

#[test]
fn undo_restores_before_image_for_updated_row() {
    let tmp = TempDir::new("undo-update");
    let db = tmp.join("cc-switch.db");
    let journal1 = tmp.join("j1.json");
    let journal2 = tmp.join("j2.json");
    let first = settings_source(&[("k1", "old")]);
    run_sqlite_file_migration(&db, &first, &journal1, false, "b1-upd-1").unwrap();
    let second = settings_source(&[("k1", "new")]);
    run_sqlite_file_migration(&db, &second, &journal2, false, "b1-upd-2").unwrap();

    let undo = undo_sqlite_file_migration(&db, &journal2).unwrap();
    assert_eq!(undo.restored, 1);
    let conn = rusqlite::Connection::open(&db).unwrap();
    let kept: String = conn
        .query_row("SELECT value FROM settings WHERE key = 'k1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(kept, "old");
    drop(conn);
}

// ---------------------------------------------------------------------------
// C. 源目录只读发现
// ---------------------------------------------------------------------------

#[test]
fn discover_finds_sqlite_and_json_sources_read_only() {
    let tmp = TempDir::new("discover");
    let home1 = tmp.join("home1");
    let home2 = tmp.join("home2");
    fs::create_dir_all(&home1).unwrap();
    fs::create_dir_all(&home2).unwrap();
    fs::write(home1.join("config.json"), r#"{"token":"x"}"#).unwrap();
    fs::write(home1.join("cc-switch.db"), b"not-a-real-db").unwrap();
    fs::write(home2.join(".claude.json"), b"{}").unwrap();

    let sources = discover_cc_switch_sources(&[home1.clone(), home2.clone()]);
    assert_eq!(sources.len(), 3);
    let kinds: Vec<&str> = sources.iter().map(|s| s.kind.as_str()).collect();
    assert!(kinds.contains(&"sqlite"));
    assert!(kinds.iter().filter(|k| **k == "json").count() == 2);
    assert_eq!(sources[0].priority, 0);
    for s in &sources {
        assert_eq!(s.sha256.len(), 64);
        assert!(s.size > 0);
    }

    // 第二次扫描：路径 / 哈希 / mtime 完全不变（只读）。
    let again = discover_cc_switch_sources(&[home1, home2]);
    assert_eq!(again, sources);
}

#[test]
fn discover_dedups_same_file_seen_in_multiple_roots() {
    let tmp = TempDir::new("discover-dedup");
    let home = tmp.join("home");
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join("config.json"), b"{}").unwrap();
    let sources = discover_cc_switch_sources(&[home.clone(), home.clone()]);
    assert_eq!(sources.len(), 1);
}

// ---------------------------------------------------------------------------
// C. 导入前自动加密快照
// ---------------------------------------------------------------------------

fn secret_bundle_envelope(tmp: &TempDir, secret: &str) -> (PathBuf, PathBuf) {
    let src = tmp.join("config.json");
    fs::write(
        &src,
        serde_json::json!({ "token": secret, "n": 1 }).to_string(),
    )
    .unwrap();
    let env = tmp.join("envelope.bin");
    let receipt =
        create_encrypted_source_snapshot(&[src.clone()], &env, "pw-strong-123").unwrap();
    assert_eq!(receipt.file_count, 1);
    (src, env)
}

#[test]
fn snapshot_roundtrip_byte_identical() {
    let tmp = TempDir::new("snap-round");
    let (src, env) = secret_bundle_envelope(&tmp, "sk-round-12345");
    let restore = tmp.join("restore");
    let restored = open_encrypted_source_snapshot(&env, "pw-strong-123", &restore).unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(fs::read(&restored[0]).unwrap(), fs::read(&src).unwrap());
}

#[test]
fn envelope_does_not_contain_source_secret_plaintext() {
    let tmp = TempDir::new("snap-secret");
    let secret = "sk-snapshot-super-secret-12345";
    let (_src, env) = secret_bundle_envelope(&tmp, secret);
    let env_bytes = fs::read(&env).unwrap();
    let needle = secret.as_bytes();
    let leaked = env_bytes.windows(needle.len()).any(|w| w == needle);
    assert!(!leaked, "信封原始字节泄露了源文件 secret");
}

#[test]
fn snapshot_wrong_password_fails() {
    let tmp = TempDir::new("snap-wrongpw");
    let (_src, env) = secret_bundle_envelope(&tmp, "sk-wrongpw-12345");
    let restore = tmp.join("restore");
    let res = open_encrypted_source_snapshot(&env, "password-wrong", &restore);
    assert!(res.is_err());
}

#[test]
fn snapshot_tampered_last_byte_fails() {
    let tmp = TempDir::new("snap-tamper");
    let (_src, env) = secret_bundle_envelope(&tmp, "sk-tamper-12345");
    let mut bytes = fs::read(&env).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    let tampered = tmp.join("tampered.bin");
    fs::write(&tampered, &bytes).unwrap();
    let restore = tmp.join("restore");
    let res = open_encrypted_source_snapshot(&tampered, "pw-strong-123", &restore);
    assert!(res.is_err());
}

#[test]
fn snapshot_rejects_path_traversal_member() {
    let tmp = TempDir::new("snap-traversal");
    let env = tmp.join("evil.bin");
    let bundle = serde_json::json!({
        "version": 1,
        "files": [{
            "name": "../evil.json",
            "source_id": "x",
            "sha256": "x",
            "size": 1,
            "data": base64_encode(b"x")
        }]
    });
    let plain = serde_json::to_vec(&bundle).unwrap();
    let sealed = crate::modules::fusion_backup_sec::seal(&plain, "pw-strong-123").unwrap();
    fs::write(&env, &sealed).unwrap();
    let restore = tmp.join("restore");
    let res = open_encrypted_source_snapshot(&env, "pw-strong-123", &restore);
    assert!(res.is_err());
}

#[test]
fn snapshot_two_files_receipt_and_roundtrip() {
    let tmp = TempDir::new("snap-two");
    let a = tmp.join("config.json");
    let b = tmp.join(".claude.json");
    fs::write(&a, b"{\"a\":1}").unwrap();
    fs::write(&b, b"{}").unwrap();
    let env = tmp.join("envelope.bin");
    let receipt = create_encrypted_source_snapshot(&[a.clone(), b.clone()], &env, "pw-strong-123").unwrap();
    assert_eq!(receipt.file_count, 2);
    assert_eq!(receipt.bytes, fs::metadata(&a).unwrap().len() + fs::metadata(&b).unwrap().len());
    assert_eq!(receipt.source_sha256.len(), 2);

    let restore = tmp.join("restore");
    let restored = open_encrypted_source_snapshot(&env, "pw-strong-123", &restore).unwrap();
    assert_eq!(restored.len(), 2);
    assert_eq!(fs::read(&restored[0]).unwrap(), fs::read(&a).unwrap());
    assert_eq!(fs::read(&restored[1]).unwrap(), fs::read(&b).unwrap());
}

fn base64_encode(data: &[u8]) -> String {
    use base64::engine::general_purpose::STANDARD as B64;
    use base64::Engine;
    B64.encode(data)
}
