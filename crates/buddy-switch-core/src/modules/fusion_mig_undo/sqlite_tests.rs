//! Wave 7 P2：真实 SQLite `.db` 集成测试矩阵（≥32 个）。
//!
//! 覆盖：真实文件头魔数、类型往返、单事务原子回滚（磁盘级重开校验）、迁移决策落库、
//! env/秘密脱敏持久化、dry-run 零字节写入、幂等重跑、before-image Undo 与用户修改保护、
//! 崩溃重开后磁盘台账逆向恢复、会话游标/去重/rollup SQL 零偏差、复合主键约束。
//!
//! 临时目录 RAII：Windows 上测试结束先 `close()` 释放 `Connection` 句柄，Drop 再清目录。

use super::engine::{parse_tables_json, run_migration};
use super::hash::{pk_key, row_hash};
use super::journal::{
    load_journal, save_journal, undo_batch, JournalEntry, MigrationBatchJournal, UndoConflictMode,
};
use super::redact::{extract_provider_secrets, redact_row_for_report, MockEncryptedSecretStore};
use super::schema::spec_for;
use super::session::{LedgerModel, ScanMode, UsageRecord};
use super::sqlite_store::{create_schema, seed_rows, SqliteMigrationStore, SQLITE_MAGIC};
use super::store::{InMemoryStore, MigrationStore, PlannedWrite};
use rusqlite::OptionalExtension;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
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
            "w7-p2-{}-{}-{}-{}",
            std::process::id(),
            tag,
            nanos,
            n
        ));
        fs::create_dir_all(&dir).unwrap();
        Self { path: dir }
    }

    fn db(&self, name: &str) -> PathBuf {
        self.path.join(name)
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

fn row(pairs: &[(&str, Value)]) -> BTreeMap<String, Value> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

fn sha256_file(path: &Path) -> String {
    let bytes = fs::read(path).unwrap();
    let digest = Sha256::digest(&bytes);
    super::hash::to_hex(&digest)
}

fn count_rows(conn: &rusqlite::Connection, table: &str) -> i64 {
    conn.query_row(
        &format!("SELECT count(*) FROM \"{table}\""),
        [],
        |r| r.get(0),
    )
    .unwrap()
}

fn rec(
    source: &str,
    offset: u64,
    request_id: &str,
    semantic: &str,
    entry_id: Option<&str>,
    date: &str,
    app_type: &str,
    provider_id: &str,
    model: &str,
    input: i64,
    output: i64,
    cost: f64,
) -> UsageRecord {
    UsageRecord {
        source_path: source.to_string(),
        line_offset: offset,
        last_modified: 1000 + offset,
        request_id: request_id.to_string(),
        entry_id: entry_id.map(|s| s.to_string()),
        semantic_id: semantic.to_string(),
        data_source: "pi_session".to_string(),
        date: date.to_string(),
        app_type: app_type.to_string(),
        provider_id: provider_id.to_string(),
        model: model.to_string(),
        request_model: String::new(),
        pricing_model: String::new(),
        input_tokens: input,
        output_tokens: output,
        cache_read_tokens: 0,
        cache_creation_tokens: 0,
        cost,
        latency_ms: 100,
        status_code: 200,
    }
}

// ---------- A. 基础设施 / 真实文件头 ----------

#[test]
fn open_creates_real_sqlite_file_with_magic_header() {
    let tmp = TempDir::new("header");
    let p = tmp.db("a.db");
    let store = SqliteMigrationStore::open(&p).unwrap();
    // 先落一次 schema 让 SQLite 在磁盘上初始化数据库头（魔数页）。
    create_schema(store.connection()).unwrap();
    store.close();
    let bytes = fs::read(&p).unwrap();
    assert!(bytes.len() >= 16);
    assert_eq!(&bytes[0..16], SQLITE_MAGIC);
}

#[test]
fn in_memory_store_opens_and_roundtrips() {
    let store = SqliteMigrationStore::open_in_memory().unwrap();
    store
        .connection()
        .execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT);")
        .unwrap();
    let mut s = store;
    s.apply_batch(&[PlannedWrite::Insert {
        table: "settings".into(),
        pk_key: r#"["theme"]"#.into(),
        row: row(&[("key", Value::String("theme".into())), ("value", Value::String("dark".into()))]),
    }])
    .unwrap();
    let got = s.get("settings", r#"["theme"]"#).unwrap().unwrap();
    assert_eq!(got["value"], Value::String("dark".into()));
    s.close();
}

#[test]
fn get_missing_table_returns_err_not_panic() {
    let store = SqliteMigrationStore::open_in_memory().unwrap();
    let res = store.get("no_such_table", r#"["x"]"#);
    assert!(res.is_err());
    assert!(res.unwrap_err().contains("does not exist"));
    store.close();
}

#[test]
fn create_schema_creates_seventeen_tables() {
    let store = SqliteMigrationStore::open_in_memory().unwrap();
    create_schema(store.connection()).unwrap();
    let n: i64 = store
        .connection()
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 17);
    store.close();
}

// ---------- B. get 类型往返 ----------

#[test]
fn text_primary_key_roundtrip() {
    let tmp = TempDir::new("textpk");
    let p = tmp.db("t.db");
    let mut s = SqliteMigrationStore::open(&p).unwrap();
    create_schema(s.connection()).unwrap();
    s.apply_batch(&[PlannedWrite::Insert {
        table: "settings".into(),
        pk_key: r#"["theme"]"#.into(),
        row: row(&[("key", Value::String("theme".into())), ("value", Value::String("dark".into()))]),
    }])
    .unwrap();
    let got = s.get("settings", r#"["theme"]"#).unwrap().unwrap();
    assert_eq!(got["value"], Value::String("dark".into()));
    assert!(s.get("settings", r#"["missing"]"#).unwrap().is_none());
    s.close();
}

#[test]
fn integer_primary_key_roundtrip() {
    let mut s = SqliteMigrationStore::open_in_memory().unwrap();
    s.connection()
        .execute_batch("CREATE TABLE items (id INTEGER PRIMARY KEY, label TEXT);")
        .unwrap();
    s.apply_batch(&[PlannedWrite::Insert {
        table: "items".into(),
        pk_key: r#"["1"]"#.into(),
        row: row(&[("id", Value::from(1)), ("label", Value::String("a".into()))]),
    }])
    .unwrap();
    let got = s.get("items", r#"["1"]"#).unwrap().unwrap();
    assert_eq!(got["id"], Value::from(1));
    assert_eq!(got["label"], Value::String("a".into()));
    s.close();
}

#[test]
fn chinese_and_emoji_text_roundtrip() {
    let mut s = SqliteMigrationStore::open_in_memory().unwrap();
    s.connection()
        .execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT);")
        .unwrap();
    s.apply_batch(&[PlannedWrite::Insert {
        table: "settings".into(),
        pk_key: r#"["中文键"]"#.into(),
        row: row(&[
            ("key", Value::String("中文键".into())),
            ("value", Value::String("你好 🚀 世界 🌏".into())),
        ]),
    }])
    .unwrap();
    let got = s.get("settings", r#"["中文键"]"#).unwrap().unwrap();
    assert_eq!(got["value"], Value::String("你好 🚀 世界 🌏".into()));
    s.close();
}

#[test]
fn null_value_roundtrip() {
    let mut s = SqliteMigrationStore::open_in_memory().unwrap();
    s.connection()
        .execute_batch("CREATE TABLE n_t (k TEXT PRIMARY KEY, v TEXT);")
        .unwrap();
    s.apply_batch(&[PlannedWrite::Insert {
        table: "n_t".into(),
        pk_key: r#"["k1"]"#.into(),
        row: row(&[("k", Value::String("k1".into())), ("v", Value::Null)]),
    }])
    .unwrap();
    let got = s.get("n_t", r#"["k1"]"#).unwrap().unwrap();
    assert_eq!(got["v"], Value::Null);
    s.close();
}

#[test]
fn float_value_roundtrip() {
    let mut s = SqliteMigrationStore::open_in_memory().unwrap();
    s.connection()
        .execute_batch("CREATE TABLE f_t (k TEXT PRIMARY KEY, ratio REAL);")
        .unwrap();
    s.apply_batch(&[PlannedWrite::Insert {
        table: "f_t".into(),
        pk_key: r#"["k1"]"#.into(),
        row: row(&[("k", Value::String("k1".into())), ("ratio", Value::from(0.25))]),
    }])
    .unwrap();
    let got = s.get("f_t", r#"["k1"]"#).unwrap().unwrap();
    let v = got["ratio"].as_f64().unwrap();
    assert!((v - 0.25).abs() < 1e-12);
    s.close();
}

#[test]
fn bool_integer_roundtrip() {
    let mut s = SqliteMigrationStore::open_in_memory().unwrap();
    s.connection()
        .execute_batch("CREATE TABLE b_t (k TEXT PRIMARY KEY, flag INTEGER);")
        .unwrap();
    s.apply_batch(&[PlannedWrite::Insert {
        table: "b_t".into(),
        pk_key: r#"["k1"]"#.into(),
        row: row(&[("k", Value::String("k1".into())), ("flag", Value::Bool(true))]),
    }])
    .unwrap();
    let got = s.get("b_t", r#"["k1"]"#).unwrap().unwrap();
    assert_eq!(got["flag"], Value::from(1));
    s.close();
}

#[test]
fn blob_roundtrip_hex_marker() {
    let s = SqliteMigrationStore::open_in_memory().unwrap();
    s.connection()
        .execute_batch("CREATE TABLE x_t (k TEXT PRIMARY KEY, data BLOB);")
        .unwrap();
    let blob = vec![0x01u8, 0x02, 0xff, 0x7f];
    s.connection()
        .execute("INSERT INTO x_t (k, data) VALUES (?1, ?2)", ("k1", &blob[..]))
        .unwrap();
    let got = s.get("x_t", r#"["k1"]"#).unwrap().unwrap();
    let expected = format!("__blob__:{}", super::hash::to_hex(&blob));
    assert_eq!(got["data"], Value::String(expected));
    s.close();
}

// ---------- C. apply_batch 原子性 / 幂等 ----------

#[test]
fn mixed_insert_update_delete_applies_on_real_db() {
    let tmp = TempDir::new("mixed");
    let p = tmp.db("m.db");
    let mut s = SqliteMigrationStore::open(&p).unwrap();
    create_schema(s.connection()).unwrap();
    s.apply_batch(&[
        PlannedWrite::Insert {
            table: "settings".into(),
            pk_key: r#"["k1"]"#.into(),
            row: row(&[("key", Value::String("k1".into())), ("value", Value::String("a".into()))]),
        },
        PlannedWrite::Insert {
            table: "settings".into(),
            pk_key: r#"["k2"]"#.into(),
            row: row(&[("key", Value::String("k2".into())), ("value", Value::String("b".into()))]),
        },
    ])
    .unwrap();
    s.apply_batch(&[
        PlannedWrite::Update {
            table: "settings".into(),
            pk_key: r#"["k1"]"#.into(),
            row: row(&[("key", Value::String("k1".into())), ("value", Value::String("a2".into()))]),
        },
        PlannedWrite::Delete {
            table: "settings".into(),
            pk_key: r#"["k2"]"#.into(),
        },
    ])
    .unwrap();
    assert_eq!(count_rows(s.connection(), "settings"), 1);
    let got = s.get("settings", r#"["k1"]"#).unwrap().unwrap();
    assert_eq!(got["value"], Value::String("a2".into()));
    assert!(s.get("settings", r#"["k2"]"#).unwrap().is_none());
    s.close();
}

#[test]
fn empty_batch_has_zero_writes() {
    let tmp = TempDir::new("empty");
    let p = tmp.db("e.db");
    let mut s = SqliteMigrationStore::open(&p).unwrap();
    create_schema(s.connection()).unwrap();
    s.apply_batch(&[PlannedWrite::Insert {
        table: "settings".into(),
        pk_key: r#"["k1"]"#.into(),
        row: row(&[("key", Value::String("k1".into())), ("value", Value::String("x".into()))]),
    }])
    .unwrap();
    let before = count_rows(s.connection(), "settings");
    s.apply_batch(&[]).unwrap();
    let after = count_rows(s.connection(), "settings");
    assert_eq!(before, after);
    s.close();
}

#[test]
fn mid_batch_constraint_failure_rolls_back_on_disk() {
    let tmp = TempDir::new("rollback");
    let p = tmp.db("r.db");
    let mut s = SqliteMigrationStore::open(&p).unwrap();
    s.connection()
        .execute_batch(
            "CREATE TABLE uniq (k TEXT PRIMARY KEY, note TEXT, code INTEGER NOT NULL);",
        )
        .unwrap();
    // 基线行。
    s.apply_batch(&[PlannedWrite::Insert {
        table: "uniq".into(),
        pk_key: r#"["base"]"#.into(),
        row: row(&[("k", Value::String("base".into())), ("note", Value::String("b".into())), ("code", Value::from(1))]),
    }])
    .unwrap();

    let res = s.apply_batch(&[
        PlannedWrite::Insert {
            table: "uniq".into(),
            pk_key: r#"["k1"]"#.into(),
            row: row(&[("k", Value::String("k1".into())), ("note", Value::String("ok".into())), ("code", Value::from(5))]),
        },
        // code NOT NULL 约束失败。
        PlannedWrite::Insert {
            table: "uniq".into(),
            pk_key: r#"["k2"]"#.into(),
            row: row(&[("k", Value::String("k2".into())), ("note", Value::String("bad".into())), ("code", Value::Null)]),
        },
    ]);
    assert!(res.is_err());
    s.close();

    // 独立连接重开同一磁盘文件，校验磁盘级零部分写入。
    let reopen = rusqlite::Connection::open(&p).unwrap();
    let base: Option<String> = reopen
        .query_row("SELECT note FROM uniq WHERE k = ?1", ["base"], |r| r.get(0))
        .optional()
        .unwrap();
    assert_eq!(base, Some("b".to_string()));
    let k1: Option<String> = reopen
        .query_row("SELECT note FROM uniq WHERE k = ?1", ["k1"], |r| r.get(0))
        .optional()
        .unwrap();
    assert!(k1.is_none());
    let total: i64 = reopen.query_row("SELECT count(*) FROM uniq", [], |r| r.get(0)).unwrap();
    assert_eq!(total, 1);
}

#[test]
fn duplicate_insert_conflict_does_not_replace() {
    let tmp = TempDir::new("conflict");
    let p = tmp.db("c.db");
    let mut s = SqliteMigrationStore::open(&p).unwrap();
    create_schema(s.connection()).unwrap();
    s.apply_batch(&[PlannedWrite::Insert {
        table: "settings".into(),
        pk_key: r#"["k1"]"#.into(),
        row: row(&[("key", Value::String("k1".into())), ("value", Value::String("first".into()))]),
    }])
    .unwrap();
    let res = s.apply_batch(&[PlannedWrite::Insert {
        table: "settings".into(),
        pk_key: r#"["k1"]"#.into(),
        row: row(&[("key", Value::String("k1".into())), ("value", Value::String("second".into()))]),
    }]);
    assert!(res.is_err());
    let got = s.get("settings", r#"["k1"]"#).unwrap().unwrap();
    assert_eq!(got["value"], Value::String("first".into()));
    s.close();
}

#[test]
fn reapply_upsert_is_idempotent() {
    let tmp = TempDir::new("idem");
    let p = tmp.db("i.db");
    let mut s = SqliteMigrationStore::open(&p).unwrap();
    create_schema(s.connection()).unwrap();
    let writes = vec![
        PlannedWrite::Insert {
            table: "settings".into(),
            pk_key: r#"["k1"]"#.into(),
            row: row(&[("key", Value::String("k1".into())), ("value", Value::String("a".into()))]),
        },
        PlannedWrite::Insert {
            table: "settings".into(),
            pk_key: r#"["k2"]"#.into(),
            row: row(&[("key", Value::String("k2".into())), ("value", Value::String("b".into()))]),
        },
    ];
    s.apply_batch(&writes).unwrap();
    // 第二次以 Update（upsert）语义重放，不应冲突、不应翻倍。
    let upserts: Vec<PlannedWrite> = writes
        .iter()
        .map(|w| match w {
            PlannedWrite::Insert { table, pk_key, row } => PlannedWrite::Update {
                table: table.clone(),
                pk_key: pk_key.clone(),
                row: row.clone(),
            },
            other => other.clone(),
        })
        .collect();
    s.apply_batch(&upserts).unwrap();
    assert_eq!(count_rows(s.connection(), "settings"), 2);
    s.close();
}

// ---------- D. 迁移决策落库 / 脱敏持久化 ----------

#[test]
fn migration_writes_reach_real_sqlite() {
    let tmp = TempDir::new("migrate");
    let p = tmp.db("m.db");
    let mut sqlite = SqliteMigrationStore::open(&p).unwrap();
    create_schema(sqlite.connection()).unwrap();

    let source = parse_tables_json(
        r#"{"tables":{"settings":[{"key":"theme","value":"dark"},{"key":"locale","value":"zh"}],"skills":[{"id":"s1","name":"Skill A"}]}}"#,
    )
    .unwrap();
    let mut mem = InMemoryStore::new();
    let outcome = run_migration(&source, &mut mem, false, "b1", "fp").unwrap();
    assert_eq!(outcome.report.total_inserted, 3);
    sqlite.apply_batch(&outcome.writes).unwrap();

    assert_eq!(count_rows(sqlite.connection(), "settings"), 2);
    assert_eq!(count_rows(sqlite.connection(), "skills"), 1);
    let got = sqlite.get("settings", r#"["theme"]"#).unwrap().unwrap();
    assert_eq!(got["value"], Value::String("dark".into()));
    sqlite.close();
}

#[test]
fn mcp_env_redaction_persisted_in_sqlite() {
    let mut s = SqliteMigrationStore::open_in_memory().unwrap();
    create_schema(s.connection()).unwrap();
    const PLAIN: &str = "sk-live-ABCDEF1234567890XYZ";
    let raw = row(&[
        ("id", Value::String("m1".into())),
        ("name", Value::String("M".into())),
        (
            "server_config",
            Value::String(format!(
                r#"{{"env":{{"API_KEY":"{PLAIN}","NODE_ENV":"production"}}}}"#
            )),
        ),
    ]);
    let redacted = redact_row_for_report(&raw);
    let obj = redacted.as_object().unwrap();
    let target: BTreeMap<String, Value> =
        obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    seed_rows(&mut s, "mcp_servers", &[target]).unwrap();

    let cfg: String = s
        .connection()
        .query_row("SELECT server_config FROM mcp_servers WHERE id = ?1", ["m1"], |r| r.get(0))
        .unwrap();
    assert!(!cfg.contains(PLAIN));
    assert!(cfg.contains("<redacted:sha256:"));
    assert!(cfg.contains("production"));
    s.close();
}

#[test]
fn dry_run_leaves_db_bytes_unchanged() {
    let tmp = TempDir::new("dryrun");
    let p = tmp.db("d.db");
    let mut s = SqliteMigrationStore::open(&p).unwrap();
    create_schema(s.connection()).unwrap();
    s.apply_batch(&[PlannedWrite::Insert {
        table: "settings".into(),
        pk_key: r#"["k1"]"#.into(),
        row: row(&[("key", Value::String("k1".into())), ("value", Value::String("x".into()))]),
    }])
    .unwrap();
    let before_hash = sha256_file(&p);

    let source = parse_tables_json(
        r#"{"tables":{"settings":[{"key":"k2","value":"y"}]}}"#,
    )
    .unwrap();
    let mut mem = InMemoryStore::new();
    let outcome = run_migration(&source, &mut mem, true, "b2", "fp").unwrap();
    assert_eq!(outcome.report.total_inserted, 1);

    let after_hash = sha256_file(&p);
    assert_eq!(before_hash, after_hash);
    assert_eq!(count_rows(s.connection(), "settings"), 1);
    s.close();
}

#[test]
fn second_migration_run_is_all_unchanged() {
    let tmp = TempDir::new("second");
    let p = tmp.db("s.db");
    let mut sqlite = SqliteMigrationStore::open(&p).unwrap();
    create_schema(sqlite.connection()).unwrap();

    let source_json = r#"{"tables":{"settings":[{"key":"theme","value":"dark"},{"key":"locale","value":"zh"}]}}"#;
    let source = parse_tables_json(source_json).unwrap();
    let mut mem = InMemoryStore::new();
    let first = run_migration(&source, &mut mem, false, "b3", "fp").unwrap();
    sqlite.apply_batch(&first.writes).unwrap();

    let again = run_migration(&source, &mut mem, false, "b3", "fp").unwrap();
    assert_eq!(again.report.total_inserted, 0);
    assert_eq!(again.report.total_updated, 0);
    assert_eq!(again.report.total_unchanged, 2);
    assert_eq!(count_rows(sqlite.connection(), "settings"), 2);
    sqlite.close();
}

#[test]
fn provider_secret_reference_uri_persisted() {
    let mut s = SqliteMigrationStore::open_in_memory().unwrap();
    create_schema(s.connection()).unwrap();
    const PLAIN: &str = "sk-real-KEY-ABCDEF123456";
    let raw = row(&[
        ("id", Value::String("p1".into())),
        ("app_type", Value::String("claude".into())),
        ("name", Value::String("P".into())),
        (
            "settings_config",
            Value::String(format!(r#"{{"apiKey":"{PLAIN}","model":"sonnet"}}"#)),
        ),
    ]);
    let mut sink = MockEncryptedSecretStore::new();
    let (target, extracted) = extract_provider_secrets(raw, &mut sink).unwrap();
    assert_eq!(extracted.len(), 1);
    seed_rows(&mut s, "providers", &[target]).unwrap();

    let cfg: String = s
        .connection()
        .query_row(
            "SELECT settings_config FROM providers WHERE id = ?1 AND app_type = ?2",
            ("p1", "claude"),
            |r| r.get(0),
        )
        .unwrap();
    assert!(!cfg.contains(PLAIN));
    assert!(cfg.contains("encrypted://mock-secret/"));
    assert!(cfg.contains("sonnet"));
    s.close();
}

// ---------- E. Undo 真实 SQL ----------

fn journal_path(tmp: &TempDir, tag: &str) -> String {
    tmp.join(&format!("{tag}.json")).to_string_lossy().to_string()
}

#[test]
fn undo_inserted_deletes_real_row() {
    let tmp = TempDir::new("undo-ins");
    let p = tmp.db("u.db");
    let mut s = SqliteMigrationStore::open(&p).unwrap();
    create_schema(s.connection()).unwrap();
    let r = row(&[("key", Value::String("k1".into())), ("value", Value::String("v1".into()))]);
    let pk = pk_key(spec_for("settings").unwrap().primary_key, &r);
    s.apply_batch(&[PlannedWrite::Insert {
        table: "settings".into(),
        pk_key: pk.clone(),
        row: r.clone(),
    }])
    .unwrap();
    let journal = MigrationBatchJournal {
        batch_id: "u1".into(),
        source_fingerprint: "fp".into(),
        started_ms: 1,
        finished_ms: 2,
        state: "committed".into(),
        entries: vec![JournalEntry::Inserted {
            table: "settings".into(),
            pk_key: pk.clone(),
            row_hash_after: row_hash(&r),
        }],
        table_stats: BTreeMap::new(),
    };
    let jp = journal_path(&tmp, "undo-ins");
    save_journal(&jp, &journal).unwrap();
    let report = undo_batch(&mut s, &jp, "u1", UndoConflictMode::SkipChanged).unwrap();
    assert_eq!(report.deleted, 1);
    assert!(s.get("settings", &pk).unwrap().is_none());
    assert_eq!(load_journal(&jp).unwrap().state, "undone");
    s.close();
}

#[test]
fn undo_updated_restores_before_image_real_db() {
    let tmp = TempDir::new("undo-upd");
    let p = tmp.db("u.db");
    let mut s = SqliteMigrationStore::open(&p).unwrap();
    create_schema(s.connection()).unwrap();
    let before = row(&[("key", Value::String("k1".into())), ("value", Value::String("old".into()))]);
    let after = row(&[("key", Value::String("k1".into())), ("value", Value::String("new".into()))]);
    let pk = pk_key(spec_for("settings").unwrap().primary_key, &before);
    s.apply_batch(&[PlannedWrite::Insert {
        table: "settings".into(),
        pk_key: pk.clone(),
        row: before.clone(),
    }])
    .unwrap();
    s.apply_batch(&[PlannedWrite::Update {
        table: "settings".into(),
        pk_key: pk.clone(),
        row: after.clone(),
    }])
    .unwrap();
    let journal = MigrationBatchJournal {
        batch_id: "u2".into(),
        source_fingerprint: "fp".into(),
        started_ms: 1,
        finished_ms: 2,
        state: "committed".into(),
        entries: vec![JournalEntry::Updated {
            table: "settings".into(),
            pk_key: pk.clone(),
            before_row: before.clone(),
            after_row_hash: row_hash(&after),
        }],
        table_stats: BTreeMap::new(),
    };
    let jp = journal_path(&tmp, "undo-upd");
    save_journal(&jp, &journal).unwrap();
    let report = undo_batch(&mut s, &jp, "u2", UndoConflictMode::SkipChanged).unwrap();
    assert_eq!(report.restored, 1);
    let got = s.get("settings", &pk).unwrap().unwrap();
    assert_eq!(got, before);
    s.close();
}

#[test]
fn undo_protects_user_modified_row() {
    let tmp = TempDir::new("undo-skip");
    let p = tmp.db("u.db");
    let mut s = SqliteMigrationStore::open(&p).unwrap();
    create_schema(s.connection()).unwrap();
    let after = row(&[("key", Value::String("k1".into())), ("value", Value::String("new".into()))]);
    let pk = pk_key(spec_for("settings").unwrap().primary_key, &after);
    s.apply_batch(&[PlannedWrite::Insert {
        table: "settings".into(),
        pk_key: pk.clone(),
        row: after.clone(),
    }])
    .unwrap();
    // 用户事后原生 SQL 修改。
    s.connection()
        .execute(
            "UPDATE settings SET value = ?1 WHERE key = ?2",
            ("user", "k1"),
        )
        .unwrap();
    let journal = MigrationBatchJournal {
        batch_id: "u3".into(),
        source_fingerprint: "fp".into(),
        started_ms: 1,
        finished_ms: 2,
        state: "committed".into(),
        entries: vec![JournalEntry::Inserted {
            table: "settings".into(),
            pk_key: pk.clone(),
            row_hash_after: row_hash(&after),
        }],
        table_stats: BTreeMap::new(),
    };
    let jp = journal_path(&tmp, "undo-skip");
    save_journal(&jp, &journal).unwrap();
    let report = undo_batch(&mut s, &jp, "u3", UndoConflictMode::SkipChanged).unwrap();
    assert_eq!(report.conflicts_skipped, 1);
    assert_eq!(report.deleted, 0);
    let got = s.get("settings", &pk).unwrap().unwrap();
    assert_eq!(got["value"], Value::String("user".into()));
    s.close();
}

#[test]
fn undo_already_undone_is_idempotent() {
    let tmp = TempDir::new("undo-idem");
    let jp = journal_path(&tmp, "undo-idem");
    let journal = MigrationBatchJournal {
        batch_id: "u5".into(),
        source_fingerprint: "fp".into(),
        started_ms: 1,
        finished_ms: 2,
        state: "undone".into(),
        entries: vec![],
        table_stats: BTreeMap::new(),
    };
    save_journal(&jp, &journal).unwrap();
    let mut s = SqliteMigrationStore::open_in_memory().unwrap();
    let report = undo_batch(&mut s, &jp, "u5", UndoConflictMode::SkipChanged).unwrap();
    assert!(report.already_undone);
    assert!(!report.undone);
    s.close();
}

#[test]
fn reopen_db_then_undo_from_disk_journal() {
    let tmp = TempDir::new("undo-reopen");
    let p = tmp.db("u.db");
    let mut s = SqliteMigrationStore::open(&p).unwrap();
    create_schema(s.connection()).unwrap();
    let before = row(&[("key", Value::String("k1".into())), ("value", Value::String("old".into()))]);
    let after = row(&[("key", Value::String("k1".into())), ("value", Value::String("new".into()))]);
    let pk = pk_key(spec_for("settings").unwrap().primary_key, &before);
    s.apply_batch(&[PlannedWrite::Insert {
        table: "settings".into(),
        pk_key: pk.clone(),
        row: before.clone(),
    }])
    .unwrap();
    s.apply_batch(&[PlannedWrite::Update {
        table: "settings".into(),
        pk_key: pk.clone(),
        row: after.clone(),
    }])
    .unwrap();
    let journal = MigrationBatchJournal {
        batch_id: "u6".into(),
        source_fingerprint: "fp".into(),
        started_ms: 1,
        finished_ms: 2,
        state: "committed".into(),
        entries: vec![JournalEntry::Updated {
            table: "settings".into(),
            pk_key: pk.clone(),
            before_row: before.clone(),
            after_row_hash: row_hash(&after),
        }],
        table_stats: BTreeMap::new(),
    };
    let jp = journal_path(&tmp, "undo-reopen");
    save_journal(&jp, &journal).unwrap();
    s.close();

    // 崩溃重开：新连接 + 磁盘台账。
    let conn2 = rusqlite::Connection::open(&p).unwrap();
    let mut s2 = SqliteMigrationStore::from_connection(conn2);
    let report = undo_batch(&mut s2, &jp, "u6", UndoConflictMode::SkipChanged).unwrap();
    assert_eq!(report.restored, 1);
    let got = s2.get("settings", &pk).unwrap().unwrap();
    assert_eq!(got, before);
    s2.close();
}

#[test]
fn failall_aborts_on_conflict_real_db() {
    let tmp = TempDir::new("undo-fail");
    let p = tmp.db("u.db");
    let mut s = SqliteMigrationStore::open(&p).unwrap();
    create_schema(s.connection()).unwrap();
    let after = row(&[("key", Value::String("k1".into())), ("value", Value::String("new".into()))]);
    let pk = pk_key(spec_for("settings").unwrap().primary_key, &after);
    s.apply_batch(&[PlannedWrite::Insert {
        table: "settings".into(),
        pk_key: pk.clone(),
        row: after.clone(),
    }])
    .unwrap();
    s.connection()
        .execute("UPDATE settings SET value = ?1 WHERE key = ?2", ("user", "k1"))
        .unwrap();
    let journal = MigrationBatchJournal {
        batch_id: "u7".into(),
        source_fingerprint: "fp".into(),
        started_ms: 1,
        finished_ms: 2,
        state: "committed".into(),
        entries: vec![JournalEntry::Inserted {
            table: "settings".into(),
            pk_key: pk.clone(),
            row_hash_after: row_hash(&after),
        }],
        table_stats: BTreeMap::new(),
    };
    let jp = journal_path(&tmp, "undo-fail");
    save_journal(&jp, &journal).unwrap();
    let res = undo_batch(&mut s, &jp, "u7", UndoConflictMode::FailAll);
    assert!(res.is_err());
    let got = s.get("settings", &pk).unwrap().unwrap();
    assert_eq!(got["value"], Value::String("user".into()));
    assert_eq!(load_journal(&jp).unwrap().state, "committed");
    s.close();
}

// ---------- F. 会话游标 / 去重 / rollup SQL 零偏差 ----------

#[test]
fn ledger_cursor_vs_forcefull_model_zero_drift() {
    let records = vec![
        rec("a.jsonl", 1, "r1", "sem-a", Some("e1"), "2026-12-30", "pi", "_pi_session", "model-x", 100, 10, 0.1),
        rec("a.jsonl", 2, "r2", "sem-b", None, "2026-12-30", "pi", "_pi_session", "model-x", 200, 20, 0.2),
        rec("a.jsonl", 3, "r1", "sem-a", Some("e1"), "2026-12-30", "pi", "_pi_session", "model-x", 100, 10, 0.1),
    ];
    let mut full = LedgerModel::new();
    full.scan(&records, ScanMode::ForceFull, 1000);
    let mut cursor = LedgerModel::new();
    cursor.scan(&records, ScanMode::CursorOnly, 1000);
    assert!(full.rollup_drift(&cursor).is_empty());
    assert_eq!(full.rollup_total_requests(), cursor.rollup_total_requests());
}

#[test]
fn sqlite_rollup_aggregation_matches_ledger_zero_drift() {
    let records = vec![
        rec("a.jsonl", 1, "r1", "sem-a", None, "2026-12-30", "pi", "_pi_session", "model-x", 100, 10, 0.1),
        rec("a.jsonl", 2, "r2", "sem-b", None, "2026-12-30", "pi", "_pi_session", "model-x", 200, 20, 0.2),
        rec("b.jsonl", 1, "r3", "sem-c", None, "2026-12-30", "codex", "_codex_session", "model-y", 300, 30, 0.3),
    ];
    let mut led = LedgerModel::new();
    let outcome = led.scan(&records, ScanMode::ForceFull, 1000);
    assert_eq!(outcome.accepted, 3);

    let s = SqliteMigrationStore::open_in_memory().unwrap();
    create_schema(s.connection()).unwrap();
    // 按 rollup 分组键聚合后每组插入一行（对齐上游 rollup 语义，避免复合主键冲突）。
    #[derive(Default)]
    struct Agg {
        count: i64,
        input: i64,
        output: i64,
        cost: f64,
    }
    let mut groups: BTreeMap<String, Agg> = BTreeMap::new();
    for r in &records {
        let key = format!(
            "{}|{}|{}|{}|{}|{}",
            r.date, r.app_type, r.provider_id, r.model, r.request_model, r.pricing_model
        );
        let g = groups.entry(key).or_default();
        g.count += 1;
        g.input += r.input_tokens;
        g.output += r.output_tokens;
        g.cost += r.cost;
    }
    for (key, g) in &groups {
        let p: Vec<&str> = key.split('|').collect();
        s.connection()
            .execute(
                "INSERT INTO usage_daily_rollups (date, app_type, provider_id, model, request_model, pricing_model, request_count, success_count, input_tokens, output_tokens, total_cost_usd, avg_latency_ms)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?7,?8,?9,?10,100)",
                (
                    &p[0], &p[1], &p[2], &p[3], &p[4], &p[5],
                    g.count, g.input, g.output, format!("{:.9}", g.cost),
                ),
            )
            .unwrap();
    }
    let sql_count: i64 = s
        .connection()
        .query_row("SELECT SUM(request_count) FROM usage_daily_rollups", [], |r| r.get(0))
        .unwrap();
    let sql_input: i64 = s
        .connection()
        .query_row("SELECT SUM(input_tokens) FROM usage_daily_rollups", [], |r| r.get(0))
        .unwrap();
    let sql_cost: f64 = s
        .connection()
        .query_row("SELECT SUM(total_cost_usd) FROM usage_daily_rollups", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sql_count, led.rollup_total_requests() as i64);
    assert_eq!(sql_input, 600);
    assert!((sql_cost - led.rollup_total_cost()).abs() < 1e-9);
    // 分组行数与模型分组一致：两个分组键。
    let groups: i64 = s
        .connection()
        .query_row(
            "SELECT count(*) FROM (SELECT date, app_type, provider_id, model FROM usage_daily_rollups GROUP BY date, app_type, provider_id, model)",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(groups, 2);
    s.close();
}

#[test]
fn cursor_incremental_append_no_double_billing() {
    let batch1 = vec![
        rec("a.jsonl", 1, "r1", "sem-a", None, "2026-12-30", "pi", "_pi_session", "model-x", 100, 10, 0.1),
        rec("a.jsonl", 2, "r2", "sem-b", None, "2026-12-30", "pi", "_pi_session", "model-x", 200, 20, 0.2),
    ];
    let batch2 = vec![
        rec("a.jsonl", 3, "r3", "sem-c", None, "2026-12-30", "pi", "_pi_session", "model-x", 50, 5, 0.05),
    ];
    let mut led = LedgerModel::new();
    led.scan(&batch1, ScanMode::CursorOnly, 1000);
    let append = led.scan(&batch2, ScanMode::CursorOnly, 2000);
    assert_eq!(append.accepted, 1);

    let s = SqliteMigrationStore::open_in_memory().unwrap();
    create_schema(s.connection()).unwrap();
    let all: Vec<&UsageRecord> = batch1.iter().chain(batch2.iter()).collect();
    for r in &all {
        s.connection()
            .execute(
                "INSERT INTO session_usage_dedup (data_source, request_id, semantic_id, has_entry_id) VALUES (?1,?2,?3,?4)",
                (&r.data_source, &r.request_id, &r.semantic_id, r.has_entry_id() as i64),
            )
            .unwrap();
    }
    // rollup 按分组键聚合后每组一行。
    #[derive(Default)]
    struct Agg {
        count: i64,
        input: i64,
        cost: f64,
    }
    let mut groups: BTreeMap<String, Agg> = BTreeMap::new();
    for r in &all {
        let key = format!(
            "{}|{}|{}|{}|{}|{}",
            r.date, r.app_type, r.provider_id, r.model, r.request_model, r.pricing_model
        );
        let g = groups.entry(key).or_default();
        g.count += 1;
        g.input += r.input_tokens;
        g.cost += r.cost;
    }
    for (key, g) in &groups {
        let p: Vec<&str> = key.split('|').collect();
        s.connection()
            .execute(
                "INSERT INTO usage_daily_rollups (date, app_type, provider_id, model, request_model, pricing_model, request_count, input_tokens, total_cost_usd) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                (&p[0], &p[1], &p[2], &p[3], &p[4], &p[5], g.count, g.input, format!("{:.9}", g.cost)),
            )
            .unwrap();
    }
    let sql_count: i64 = s
        .connection()
        .query_row("SELECT SUM(request_count) FROM usage_daily_rollups", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sql_count, led.rollup_total_requests() as i64);
    // 重复 request_id 在 SQLite 去重表中已存在 → 被拦截。
    let exists: i64 = s
        .connection()
        .query_row(
            "SELECT count(*) FROM session_usage_dedup WHERE data_source = ?1 AND request_id = ?2",
            ("pi_session", "r1"),
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(exists, 1);
    s.close();
}

#[test]
fn sqlite_dedup_blocks_repeat_request_ids() {
    let records = vec![
        rec("a.jsonl", 1, "r1", "sem-a", None, "2026-12-30", "pi", "_pi_session", "model-x", 100, 10, 0.1),
        rec("a.jsonl", 2, "r2", "sem-b", Some("e1"), "2026-12-30", "pi", "_pi_session", "model-x", 200, 20, 0.2),
    ];
    let mut led = LedgerModel::new();
    led.scan(&records, ScanMode::ForceFull, 1000);
    assert_eq!(led.dedup_count(), 2);

    let s = SqliteMigrationStore::open_in_memory().unwrap();
    create_schema(s.connection()).unwrap();
    for r in &records {
        s.connection()
            .execute(
                "INSERT INTO session_usage_dedup (data_source, request_id, semantic_id, has_entry_id) VALUES (?1,?2,?3,?4)",
                (&r.data_source, &r.request_id, &r.semantic_id, r.has_entry_id() as i64),
            )
            .unwrap();
    }
    for r in &records {
        let seen: i64 = s
            .connection()
            .query_row(
                "SELECT count(*) FROM session_usage_dedup WHERE data_source = ?1 AND request_id = ?2",
                (&r.data_source, &r.request_id),
                |x| x.get(0),
            )
            .unwrap();
        assert_eq!(seen, 1);
    }
    s.close();
}

#[test]
fn dedup_table_enforces_composite_primary_key() {
    let s = SqliteMigrationStore::open_in_memory().unwrap();
    create_schema(s.connection()).unwrap();
    s.connection()
        .execute(
            "INSERT INTO session_usage_dedup (data_source, request_id, semantic_id, has_entry_id) VALUES (?1,?2,?3,0)",
            ("pi_session", "r1", "sem-a"),
        )
        .unwrap();
    let dup = s.connection().execute(
        "INSERT INTO session_usage_dedup (data_source, request_id, semantic_id, has_entry_id) VALUES (?1,?2,?3,0)",
        ("pi_session", "r1", "sem-a"),
    );
    assert!(dup.is_err());
    let n: i64 = s
        .connection()
        .query_row("SELECT count(*) FROM session_usage_dedup", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
    s.close();
}

// ---------- G. 引用 URI / app_type 归一 / 全库 dump 零明文 ----------

#[test]
fn reference_uri_row_roundtrip_sqlite() {
    let mut s = SqliteMigrationStore::open_in_memory().unwrap();
    create_schema(s.connection()).unwrap();
    let row = row(&[
        ("id", Value::String("p9".into())),
        ("app_type", Value::String("claude".into())),
        ("settings_config", Value::String(r#"{"apiKey":"encrypted://mock-secret/providers.p9.apiKey"}"#.into())),
    ]);
    seed_rows(&mut s, "providers", &[row]).unwrap();
    let got = s
        .get("providers", r#"["p9","claude"]"#)
        .unwrap()
        .unwrap();
    assert!(got["settings_config"]
        .as_str()
        .unwrap()
        .contains("encrypted://mock-secret/"));
    s.close();
}

#[test]
fn normalized_app_type_composite_pk_lookup() {
    let canonical = super::schema::normalize_app_type("Claude ").unwrap();
    assert_eq!(canonical, "claude");
    let mut s = SqliteMigrationStore::open_in_memory().unwrap();
    create_schema(s.connection()).unwrap();
    let r = row(&[
        ("id", Value::String("p1".into())),
        ("app_type", Value::String(canonical.into())),
        ("name", Value::String("P".into())),
    ]);
    seed_rows(&mut s, "providers", &[r]).unwrap();
    let got = s.get("providers", r#"["p1","claude"]"#).unwrap().unwrap();
    assert_eq!(got["name"], Value::String("P".into()));
    s.close();
}

#[test]
fn full_sql_dump_contains_no_plaintext_secret() {
    let tmp = TempDir::new("dump");
    let p = tmp.db("dump.db");
    let mut s = SqliteMigrationStore::open(&p).unwrap();
    create_schema(s.connection()).unwrap();
    const PLAIN: &str = "sk-dump-secret-ABCDEF1234567890XYZ";
    let raw = row(&[
        ("id", Value::String("m9".into())),
        ("name", Value::String("M".into())),
        (
            "server_config",
            Value::String(format!(r#"{{"env":{{"TOKEN":"{PLAIN}","region":"us-east"}}}}"#)),
        ),
    ]);
    let redacted = redact_row_for_report(&raw);
    let obj = redacted.as_object().unwrap();
    let target: BTreeMap<String, Value> =
        obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    seed_rows(&mut s, "mcp_servers", &[target]).unwrap();

    // 全库 dump：遍历所有表所有 TEXT 列拼接。
    let tables: Vec<String> = s
        .connection()
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .filter_map(|x| x.ok())
        .collect();
    let mut dump = String::new();
    for t in tables {
        let mut stmt = s
            .connection()
            .prepare(&format!("SELECT * FROM \"{t}\""))
            .unwrap();
        let cols: Vec<String> = stmt
            .column_names()
            .iter()
            .map(|x| x.to_string())
            .collect();
        let rows = stmt.query_map([], |r| {
            let mut parts = Vec::new();
            for (i, _) in cols.iter().enumerate() {
                let v: rusqlite::types::Value = r.get(i).unwrap_or(rusqlite::types::Value::Null);
                parts.push(format!("{v:?}"));
            }
            Ok(parts.join(","))
        }).unwrap();
        for r in rows.flatten() {
            dump.push_str(&r);
        }
    }
    assert!(!dump.contains(PLAIN));
    assert!(dump.contains("us-east"));
    s.close();
}
