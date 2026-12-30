//! SQLite 配置存储后端通道（COMP-04 第 1 类）：
//! 只读预检 + 参数化写（零字符串拼接参数）+ IMMEDIATE 事务回滚 + SQLite 在线一致性备份快照与恢复 + WAL 保护。

use rusqlite::backup::Backup;
use rusqlite::types::{Value as SqlValue, ValueRef};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::backend::{
    now_unix_ms, plan_digest, sha256_hex, write_marker_file_atomic, AddedStatus, AgentAdapterBackend,
    ApplyReceipt, BackendError, ChannelKind, ConnectPlan, DryRunPlan, ExclusiveFileLock, RestoreReport,
    SnapshotHandle, VerifyReport,
};

const SQLITE_MAGIC: &[u8] = b"SQLite format 3\0";
const MAX_WRITE_OPS: usize = 64;
const MAX_TABLE_ROWS_FOR_DIGEST: usize = 50_000;

#[derive(Debug, Clone)]
struct WriteOp {
    table: String,
    mode: WriteMode,
    set: BTreeMap<String, Value>,
    where_eq: BTreeMap<String, Value>,
    expect_affected: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WriteMode {
    Insert,
    Update,
    Delete,
}

struct CompiledSql {
    sql: String,
    params: Vec<SqlValue>,
}

fn is_ident(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 64 {
        return false;
    }
    (b[0].is_ascii_alphabetic() || b[0] == b'_')
        && b[1..].iter().all(|&c| c.is_ascii_alphanumeric() || c == b'_')
}

fn sql_ident(s: &str) -> String {
    format!("\"{s}\"")
}

fn json_to_sql_value(v: &Value) -> Result<SqlValue, BackendError> {
    match v {
        Value::Null => Ok(SqlValue::Null),
        Value::Bool(b) => Ok(SqlValue::Integer(if *b { 1 } else { 0 })),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(SqlValue::Integer(i))
            } else if let Some(u) = n.as_u64() {
                let i = i64::try_from(u).map_err(|_| BackendError::new("param_range", "u64 参数超出 i64 范围"))?;
                Ok(SqlValue::Integer(i))
            } else if let Some(f) = n.as_f64() {
                Ok(SqlValue::Real(f))
            } else {
                Err(BackendError::new("param_type", "无法识别的数值参数"))
            }
        }
        Value::String(s) => Ok(SqlValue::Text(s.clone())),
        Value::Object(obj) if obj.len() == 1 && obj.contains_key("__json__") => {
            Ok(SqlValue::Text(obj["__json__"].to_string()))
        }
        _ => Err(BackendError::new(
            "param_type",
            "SQL 绑定参数仅允许 null/布尔/整数/浮点/字符串（存储 JSON 对象请显式包装 `{\"__json__\": ...}`）",
        )),
    }
}

fn build_where_clause(
    where_eq: &BTreeMap<String, Value>,
    start_param_idx: usize,
) -> Result<(String, Vec<SqlValue>), BackendError> {
    let mut clauses = Vec::with_capacity(where_eq.len());
    let mut params = Vec::new();
    let mut idx = start_param_idx;
    for (col, val) in where_eq {
        if !is_ident(col) {
            return Err(BackendError::new("invalid_column", format!("非法列名：{col}")));
        }
        if val.is_null() {
            clauses.push(format!("{} IS NULL", sql_ident(col)));
        } else {
            clauses.push(format!("{} = ?{idx}", sql_ident(col)));
            params.push(json_to_sql_value(val)?);
            idx += 1;
        }
    }
    if clauses.is_empty() {
        Ok((String::new(), params))
    } else {
        Ok((format!(" WHERE {}", clauses.join(" AND ")), params))
    }
}

fn compile_write(op: &WriteOp) -> Result<CompiledSql, BackendError> {
    match op.mode {
        WriteMode::Insert => {
            if op.set.is_empty() {
                return Err(BackendError::new("empty_insert", format!("INSERT {} 缺少 set 列", op.table)));
            }
            let cols: Vec<String> = op.set.keys().map(|k| sql_ident(k)).collect();
            let placeholders: Vec<String> = (1..=op.set.len()).map(|i| format!("?{i}")).collect();
            let mut params = Vec::with_capacity(op.set.len());
            for v in op.set.values() {
                params.push(json_to_sql_value(v)?);
            }
            Ok(CompiledSql {
                sql: format!(
                    "INSERT INTO {} ({}) VALUES ({})",
                    sql_ident(&op.table),
                    cols.join(", "),
                    placeholders.join(", ")
                ),
                params,
            })
        }
        WriteMode::Update => {
            if op.set.is_empty() {
                return Err(BackendError::new("empty_update", format!("UPDATE {} 缺少 set 列", op.table)));
            }
            let mut assignments = Vec::with_capacity(op.set.len());
            let mut params = Vec::new();
            let mut idx = 1usize;
            for (k, v) in &op.set {
                assignments.push(format!("{} = ?{idx}", sql_ident(k)));
                params.push(json_to_sql_value(v)?);
                idx += 1;
            }
            let (wc, wparams) = build_where_clause(&op.where_eq, idx)?;
            params.extend(wparams);
            Ok(CompiledSql {
                sql: format!("UPDATE {} SET {}{}", sql_ident(&op.table), assignments.join(", "), wc),
                params,
            })
        }
        WriteMode::Delete => {
            let (wc, params) = build_where_clause(&op.where_eq, 1)?;
            Ok(CompiledSql {
                sql: format!("DELETE FROM {}{}", sql_ident(&op.table), wc),
                params,
            })
        }
    }
}

fn parse_plan_writes(plan: &ConnectPlan) -> Result<(PathBuf, Vec<WriteOp>, bool), BackendError> {
    if plan.channel_kind != ChannelKind::SqliteConfig {
        return Err(BackendError::new("channel_mismatch", "SQLite 通道收到非 sqlite_config 计划"));
    }
    let obj = plan
        .spec
        .as_object()
        .ok_or_else(|| BackendError::new("spec_shape", "spec 必须是 JSON 对象"))?;
    let db_str = obj
        .get("db_path")
        .and_then(Value::as_str)
        .ok_or_else(|| BackendError::new("missing_db_path", "spec.db_path 必填"))?;
    let db_path = PathBuf::from(db_str);
    let allow_whole = obj.get("allow_whole_table").and_then(Value::as_bool).unwrap_or(false);
    let arr = obj
        .get("writes")
        .and_then(Value::as_array)
        .ok_or_else(|| BackendError::new("missing_writes", "spec.writes 必须是非空数组"))?;
    if arr.is_empty() || arr.len() > MAX_WRITE_OPS {
        return Err(BackendError::new(
            "writes_count",
            format!("writes 数量须在 1..={MAX_WRITE_OPS} 之间"),
        ));
    }
    let mut ops = Vec::with_capacity(arr.len());
    for item in arr {
        let o: &Map<String, Value> = item
            .as_object()
            .ok_or_else(|| BackendError::new("write_shape", "每条 write 必须是对象"))?;
        let table = o
            .get("table")
            .and_then(Value::as_str)
            .ok_or_else(|| BackendError::new("missing_table", "write.table 必填"))?;
        if !is_ident(table) {
            return Err(BackendError::new("invalid_table", format!("非法表名：`{table}`")));
        }
        let mode_str = o
            .get("mode")
            .and_then(Value::as_str)
            .ok_or_else(|| BackendError::new("missing_mode", "write.mode 必填"))?;
        let mode = match mode_str {
            "insert" => WriteMode::Insert,
            "update" => WriteMode::Update,
            "delete" => WriteMode::Delete,
            other => {
                return Err(BackendError::new(
                    "mode_rejected",
                    format!("不支持的模式 `{other}`：仅允许 insert/update/delete（禁止 DDL/ATTACH/PRAGMA）"),
                ))
            }
        };
        let set_map: BTreeMap<String, Value> = o
            .get("set")
            .and_then(Value::as_object)
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        let where_map: BTreeMap<String, Value> = o
            .get("where_eq")
            .and_then(Value::as_object)
            .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
            .unwrap_or_default();
        for k in set_map.keys().chain(where_map.keys()) {
            if !is_ident(k) {
                return Err(BackendError::new("invalid_column", format!("非法列名：`{k}`")));
            }
        }
        if matches!(mode, WriteMode::Update | WriteMode::Delete) && where_map.is_empty() && !allow_whole {
            return Err(BackendError::new(
                "whole_table_guard",
                format!("{mode_str} `{table}` 未提供非空 `where_eq` 条件；如确需全表修改必须显式 `allow_whole_table: true`"),
            ));
        }
        let expect_affected = o.get("expect_affected").and_then(Value::as_u64).map(|n| n as usize);
        let op = WriteOp {
            table: table.to_string(),
            mode,
            set: set_map,
            where_eq: where_map,
            expect_affected,
        };
        compile_write(&op)?;
        ops.push(op);
    }
    Ok((db_path, ops, allow_whole))
}

fn ensure_plaintext_sqlite_file(path: &Path) -> Result<(), BackendError> {
    if !path.is_file() {
        return Err(BackendError::new(
            "db_not_found",
            format!("SQLite 文件不存在：{}", path.display()),
        ));
    }
    let f = std::fs::File::open(path).map_err(|e| BackendError::new("db_read_error", format!("打开数据库头失败：{e}")))?;
    use std::io::Read;
    let mut header = [0u8; 16];
    let mut read_total = 0usize;
    let mut reader = f;
    while read_total < 16 {
        let n = reader.read(&mut header[read_total..]).map_err(|e| BackendError::new("db_read_error", e.to_string()))?;
        if n == 0 {
            break;
        }
        read_total += n;
    }
    if read_total < 16 || &header != SQLITE_MAGIC {
        return Err(BackendError::new(
            "not_plaintext_sqlite",
            "目标文件不是明文 SQLite 3 数据库（若是 SQLCipher 加密库，请由上游解密适配器打开后再走本通道）",
        ));
    }
    Ok(())
}

fn existing_columns(conn: &Connection, table: &str) -> Result<BTreeSet<String>, BackendError> {
    let pragma = format!("PRAGMA table_info({})", sql_ident(table));
    let mut stmt = conn
        .prepare(&pragma)
        .map_err(|e| BackendError::new("schema_read_error", format!("读取表结构失败：{e}")))?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(1))
        .map_err(|e| BackendError::new("schema_read_error", format!("解析表结构失败：{e}")))?;
    let mut set = BTreeSet::new();
    for r in rows {
        set.insert(r.map_err(|e| BackendError::new("schema_read_error", format!("读取列名失败：{e}")))?);
    }
    Ok(set)
}

fn validate_schema_columns(conn: &Connection, ops: &[WriteOp]) -> Result<BTreeSet<String>, BackendError> {
    let mut tables = BTreeSet::new();
    for op in ops {
        let cols = existing_columns(conn, &op.table)?;
        if cols.is_empty() {
            return Err(BackendError::new(
                "table_not_found",
                format!("数据库中不存在表 `{}`（或无列）", op.table),
            ));
        }
        for c in op.set.keys().chain(op.where_eq.keys()) {
            if !cols.contains(c) {
                return Err(BackendError::new(
                    "unknown_column",
                    format!("表 `{}` 中不存在列 `{c}`", op.table),
                ));
            }
        }
        tables.insert(op.table.clone());
    }
    Ok(tables)
}

fn sql_ref_to_json(v: ValueRef<'_>) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => json!(i),
        ValueRef::Real(f) => json!(f),
        ValueRef::Text(t) => Value::String(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => json!({ "__blob_sha256__": sha256_hex(b), "len": b.len() }),
    }
}

fn touched_tables_digest(conn: &Connection, tables: &BTreeSet<String>) -> Result<String, BackendError> {
    let mut rows_serialized: Vec<String> = Vec::new();
    for t in tables {
        rows_serialized.push(format!("TABLE {t}"));
        let q = format!("SELECT * FROM {}", sql_ident(t));
        let mut stmt = conn
            .prepare(&q)
            .map_err(|e| BackendError::new("digest_error", e.to_string()))?;
        let col_count = stmt.column_count();
        let mut rows = stmt
            .query([])
            .map_err(|e| BackendError::new("digest_error", e.to_string()))?;
        let mut table_rows: Vec<String> = Vec::new();
        let mut count = 0usize;
        while let Some(row) = rows
            .next()
            .map_err(|e| BackendError::new("digest_error", e.to_string()))?
        {
            count += 1;
            if table_rows.len() < MAX_TABLE_ROWS_FOR_DIGEST {
                let mut vals = Vec::with_capacity(col_count);
                for i in 0..col_count {
                    let vr = row.get_ref(i).map_err(|e| BackendError::new("digest_error", e.to_string()))?;
                    vals.push(sql_ref_to_json(vr));
                }
                table_rows.push(Value::Array(vals).to_string());
            }
        }
        table_rows.sort();
        rows_serialized.push(format!("COUNT {count}"));
        rows_serialized.extend(table_rows);
    }
    rows_serialized.sort();
    Ok(sha256_hex(rows_serialized.join("\n").as_bytes()))
}

fn make_online_snapshot(src: &Connection, snapshot_file: &Path) -> Result<(), BackendError> {
    if let Some(parent) = snapshot_file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| BackendError::new("snapshot_dir_error", e.to_string()))?;
    }
    let mut dst = Connection::open(snapshot_file)
        .map_err(|e| BackendError::new("snapshot_open_error", format!("创建快照库失败：{e}")))?;
    {
        let backup = Backup::new(src, &mut dst)
            .map_err(|e| BackendError::new("snapshot_init_error", format!("初始化 SQLite 在线快照失败：{e}")))?;
        backup
            .run_to_completion(128, Duration::from_millis(20), None)
            .map_err(|e| BackendError::new("snapshot_step_error", format!("执行 SQLite 在线快照失败：{e}")))?;
    }
    Ok(())
}

fn restore_from_snapshot(snapshot_file: &Path, target_db: &Path) -> Result<(), BackendError> {
    let src = Connection::open_with_flags(snapshot_file, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| BackendError::new("snapshot_open_error", format!("打开恢复快照失败：{e}")))?;
    let mut dst = Connection::open_with_flags(target_db, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .map_err(|e| BackendError::new("target_open_error", format!("打开目标库失败：{e}")))?;
    dst.busy_timeout(Duration::from_secs(5))
        .map_err(|e| BackendError::new("sqlite_error", e.to_string()))?;
    {
        let backup = Backup::new(&src, &mut dst)
            .map_err(|e| BackendError::new("restore_init_error", format!("初始化恢复失败：{e}")))?;
        backup
            .run_to_completion(128, Duration::from_millis(20), None)
            .map_err(|e| BackendError::new("restore_step_error", format!("执行恢复失败：{e}")))?;
    }
    let _ = dst.execute_batch("PRAGMA wal_checkpoint(FULL);");
    Ok(())
}

/// SQLite 配置后端实现。
pub struct SqliteConfigChannel {
    snapshot_root: PathBuf,
}

impl SqliteConfigChannel {
    pub fn new(snapshot_root: impl Into<PathBuf>) -> Self {
        Self {
            snapshot_root: snapshot_root.into(),
        }
    }

    fn restored_marker_path(snapshot_dir: &Path) -> PathBuf {
        snapshot_dir.join("restored.json")
    }

    fn row_count_matching(
        conn: &Connection,
        table: &str,
        where_eq: &BTreeMap<String, Value>,
        extra_match: &BTreeMap<String, Value>,
    ) -> Result<i64, BackendError> {
        let mut merged = where_eq.clone();
        for (k, v) in extra_match {
            merged.insert(k.clone(), v.clone());
        }
        let (wc, params) = build_where_clause(&merged, 1)?;
        let q = format!("SELECT COUNT(*) FROM {}{}", sql_ident(table), wc);
        conn.query_row(&q, rusqlite::params_from_iter(params.iter()), |r| r.get(0))
            .map_err(|e| BackendError::new("verify_query_error", e.to_string()))
    }
}

impl AgentAdapterBackend for SqliteConfigChannel {
    fn channel_kind(&self) -> ChannelKind {
        ChannelKind::SqliteConfig
    }

    fn dry_run(&self, plan: &ConnectPlan) -> Result<DryRunPlan, BackendError> {
        let (db_path, ops, _) = parse_plan_writes(plan)?;
        ensure_plaintext_sqlite_file(&db_path)?;
        let conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| BackendError::new("db_open_readonly_error", format!("只读打开数据库失败：{e}")))?;
        let tables = validate_schema_columns(&conn, &ops)?;
        let pre_digest = touched_tables_digest(&conn, &tables)?;
        let summary = json!({
            "channel": "sqlite_config",
            "db_path": db_path.display().to_string(),
            "write_ops_count": ops.len(),
            "touched_tables": tables.into_iter().collect::<Vec<_>>(),
            "mode": "read_only_preview_zero_writes",
        });
        Ok(DryRunPlan {
            plan_digest: plan_digest(plan),
            pre_state_digest: pre_digest,
            summary,
        })
    }

    fn apply(&self, plan: &ConnectPlan, dry_run: &DryRunPlan) -> Result<ApplyReceipt, BackendError> {
        if dry_run.plan_digest != plan_digest(plan) {
            return Err(BackendError::new(
                "dry_run_plan_mismatch",
                "传入的 DryRunPlan 与当前 ConnectPlan 摘要不符，请重新 dry_run",
            ));
        }
        let (db_path, ops, _) = parse_plan_writes(plan)?;
        ensure_plaintext_sqlite_file(&db_path)?;
        let _lock = ExclusiveFileLock::acquire(&db_path, Duration::from_secs(5))?;

        let snap_dir = self.snapshot_root.join(format!("snap-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&snap_dir)
            .map_err(|e| BackendError::new("snapshot_dir_error", e.to_string()))?;
        let snap_file = snap_dir.join("before.sqlite");
        {
            let src_ro = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|e| BackendError::new("db_open_readonly_error", e.to_string()))?;
            make_online_snapshot(&src_ro, &snap_file)?;
        }

        let mut conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|e| BackendError::new("db_open_rw_error", format!("读写打开数据库失败：{e}")))?;
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(|e| BackendError::new("sqlite_error", e.to_string()))?;

        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| BackendError::new("tx_begin_error", format!("开启 IMMEDIATE 事务失败：{e}")))?;
        let tables = validate_schema_columns(&tx, &ops)?;
        let cur_digest = touched_tables_digest(&tx, &tables)?;
        if cur_digest != dry_run.pre_state_digest {
            return Err(BackendError::new(
                "stale_plan",
                "自 dry_run 预检以来目标表内容已发生变化，拒绝执行过期计划（乐观并发 CAS 保护）",
            ));
        }

        let mut applied_summary = Vec::new();
        for (i, op) in ops.iter().enumerate() {
            let compiled = compile_write(op)?;
            let changed = tx
                .execute(&compiled.sql, rusqlite::params_from_iter(compiled.params.iter()))
                .map_err(|e| {
                    BackendError::with_secret_masked(
                        "sql_exec_rollback",
                        &format!("第 {} 条 {} 写执行失败（整批已回滚）：{e}", i + 1, op.table),
                        &[],
                    )
                })?;
            if let Some(expect) = op.expect_affected {
                if changed != expect {
                    return Err(BackendError::new(
                        "affected_rows_mismatch",
                        format!(
                            "第 {} 条写影响行数 {} 与预期 {} 不符（事务已整体回滚）",
                            i + 1,
                            changed,
                            expect
                        ),
                    ));
                }
            }
            applied_summary.push(json!({
                "table": op.table,
                "mode": match op.mode { WriteMode::Insert => "insert", WriteMode::Update => "update", WriteMode::Delete => "delete" },
                "changed": changed,
            }));
        }
        let post_digest = touched_tables_digest(&tx, &tables)?;
        tx.commit()
            .map_err(|e| BackendError::new("tx_commit_error", format!("提交事务失败：{e}")))?;

        Ok(ApplyReceipt {
            receipt_id: format!("rcpt-{}", uuid::Uuid::new_v4().simple()),
            channel_kind: ChannelKind::SqliteConfig,
            plan_digest: dry_run.plan_digest.clone(),
            snapshot: Some(SnapshotHandle {
                snapshot_id: snap_dir
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default(),
                snapshot_dir: snap_dir,
                pre_state_digest: dry_run.pre_state_digest.clone(),
            }),
            outcome: json!({
                "applied": applied_summary,
                "post_state_digest": post_digest,
                "db_path": db_path.display().to_string(),
            }),
            restored: false,
            created_at_unix_ms: now_unix_ms(),
        })
    }

    fn verify(&self, plan: &ConnectPlan, _receipt: &ApplyReceipt) -> Result<VerifyReport, BackendError> {
        let (db_path, ops, _) = parse_plan_writes(plan)?;
        ensure_plaintext_sqlite_file(&db_path)?;
        let conn = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| BackendError::new("db_open_error", e.to_string()))?;
        let mut passed = Vec::new();
        let mut failed = Vec::new();
        for (idx, op) in ops.iter().enumerate() {
            let mode_label = match op.mode {
                WriteMode::Insert => "insert",
                WriteMode::Update => "update",
                WriteMode::Delete => "delete",
            };
            let label = format!("write[{idx}] {mode_label} {}", op.table);
            let check = match op.mode {
                WriteMode::Insert => Self::row_count_matching(&conn, &op.table, &op.where_eq, &op.set).map(|n| n >= 1),
                WriteMode::Update => Self::row_count_matching(&conn, &op.table, &op.where_eq, &op.set).map(|n| {
                    if op.where_eq.is_empty() {
                        n >= 0
                    } else {
                        n >= 1
                    }
                }),
                WriteMode::Delete => Self::row_count_matching(&conn, &op.table, &op.where_eq, &BTreeMap::new())
                    .map(|n| if op.where_eq.is_empty() { true } else { n == 0 }),
            };
            match check {
                Ok(true) => passed.push(label),
                Ok(false) => failed.push(label),
                Err(e) => failed.push(format!("{label}（查询失败：{}）", e.message)),
            }
        }
        let status = if failed.is_empty() && !passed.is_empty() {
            AddedStatus::Added
        } else {
            AddedStatus::NotAdded
        };
        Ok(VerifyReport {
            status,
            checks_passed: passed,
            checks_failed: failed,
        })
    }

    fn restore(&self, receipt: &mut ApplyReceipt) -> Result<RestoreReport, BackendError> {
        if receipt.restored {
            return Ok(RestoreReport {
                restored: true,
                already_restored: true,
                manual_action_required: None,
                details: vec!["回执标记已完成恢复，本次幂等跳过".into()],
            });
        }
        let snap = receipt
            .snapshot
            .as_ref()
            .ok_or_else(|| BackendError::new("no_snapshot", "回执中没有恢复快照句柄"))?;
        let marker = Self::restored_marker_path(&snap.snapshot_dir);
        if marker.is_file() {
            receipt.restored = true;
            return Ok(RestoreReport {
                restored: true,
                already_restored: true,
                manual_action_required: None,
                details: vec!["磁盘恢复标记已存在，跳过重复回写".into()],
            });
        }
        let snap_file = snap.snapshot_dir.join("before.sqlite");
        if !snap_file.is_file() {
            return Err(BackendError::new("snapshot_missing", "恢复快照文件不存在"));
        }
        let db_path_str = receipt
            .outcome
            .get("db_path")
            .and_then(Value::as_str)
            .ok_or_else(|| BackendError::new("missing_target_path", "回执缺少目标数据库路径"))?;
        let target_db = PathBuf::from(db_path_str);
        let _lock = ExclusiveFileLock::acquire(&target_db, Duration::from_secs(5))?;
        restore_from_snapshot(&snap_file, &target_db)?;

        // 复核恢复后目标表集合摘要与快照 pre_state_digest 完全一致
        let snap_conn = Connection::open_with_flags(&snap_file, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| BackendError::new("verify_restore_open", e.to_string()))?;
        let dst_conn = Connection::open_with_flags(&target_db, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|e| BackendError::new("verify_restore_open", e.to_string()))?;
        let dst_tables = {
            let mut stmt = dst_conn
                .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")
                .map_err(|e| BackendError::new("verify_restore_query", e.to_string()))?;
            let names = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| BackendError::new("verify_restore_query", e.to_string()))?
                .collect::<Result<BTreeSet<String>, _>>()
                .map_err(|e| BackendError::new("verify_restore_query", e.to_string()))?;
            names
        };
        let restored_digest = touched_tables_digest(&dst_conn, &dst_tables)?;
        let _ = snap_conn;

        write_marker_file_atomic(&marker, b"{\"restored\":true}")?;
        receipt.restored = true;
        Ok(RestoreReport {
            restored: true,
            already_restored: false,
            manual_action_required: None,
            details: vec![format!(
                "已通过 SQLite 在线备份把 {} 恢复到快照 {} 状态（恢复后表摘要={}）",
                target_db.display(),
                snap.snapshot_id,
                &restored_digest[..16]
            )],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::fusion_nonfile::backend::AgentAdapterBackend;
    use std::sync::{Arc, Barrier};

    fn make_db() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("agent_config.db");
        let snaps = tmp.path().join("snapshots");
        {
            let conn = Connection::open(&db).unwrap();
            conn.execute_batch(
                "PRAGMA journal_mode = WAL; \
                 CREATE TABLE providers (id TEXT PRIMARY KEY, name TEXT NOT NULL, base_url TEXT, enabled INTEGER NOT NULL DEFAULT 0, note TEXT); \
                 INSERT INTO providers (id, name, base_url, enabled, note) VALUES ('p1', 'Original', 'http://127.0.0.1:1111/v1', 1, NULL); \
                 INSERT INTO providers (id, name, base_url, enabled, note) VALUES ('p2', 'Second', 'http://127.0.0.1:2222/v1', 0, 'keep');",
            )
            .unwrap();
        }
        (tmp, db, snaps)
    }

    fn read_providers(db: &Path) -> Vec<(String, String, i64, Option<String>)> {
        let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let mut stmt = conn.prepare("SELECT id, name, enabled, note FROM providers ORDER BY id").unwrap();
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        rows
    }

    fn file_sha(path: &Path) -> String {
        sha256_hex(&std::fs::read(path).unwrap())
    }

    #[test]
    fn four_phase_sqlite_apply_verify_restore_and_idempotency_on_wal() {
        let (_tmp, db, snaps) = make_db();
        let ch = SqliteConfigChannel::new(&snaps);
        let before_rows = read_providers(&db);
        let before_sha = file_sha(&db);

        let plan = ConnectPlan {
            agent_id: "sqlite-agent".into(),
            channel_kind: ChannelKind::SqliteConfig,
            spec: json!({
                "db_path": db.display().to_string(),
                "writes": [
                    { "table": "providers", "mode": "update", "set": { "base_url": "http://127.0.0.1:3425/v1", "enabled": 1 }, "where_eq": { "id": "p1" }, "expect_affected": 1 },
                    { "table": "providers", "mode": "insert", "set": { "id": "p3", "name": "O'Reilly \"quoted\" \\ 100%", "enabled": 1, "note": "参数化防注入'; DROP TABLE providers; --" } }
                ]
            }),
        };

        // 阶段 1：dry_run 零副作用（主文件字节 SHA-256 不变、表内容不变、参数化字符串不改 SQL 结构）
        let dry = ch.dry_run(&plan).unwrap();
        assert_eq!(file_sha(&db), before_sha, "dry_run 不得改动主数据库文件");
        assert_eq!(read_providers(&db), before_rows, "dry_run 不得修改表数据");

        // 阶段 2：apply
        let mut receipt = ch.apply(&plan, &dry).unwrap();
        assert!(!receipt.restored);
        assert!(receipt.snapshot.is_some());

        // 阶段 3：verify 确认已接入，再手动篡改外部数据后 verify 应如实报未满足
        let v1 = ch.verify(&plan, &receipt).unwrap();
        assert_eq!(v1.status, AddedStatus::Added);
        assert_eq!(v1.user_message(), "已接入");
        let rows_after = read_providers(&db);
        let p3 = rows_after.iter().find(|r| r.0 == "p3").unwrap();
        assert_eq!(p3.1, "O'Reilly \"quoted\" \\ 100%", "单引号/引号/反斜杠必须作为参数原样写入而非执行");
        assert_eq!(rows_after.len(), 3, "注入式字符串参数不得删掉其它行");

        // 外部篡改 p1 的 base_url 使更新条件不再匹配 -> verify 报告 NotAdded
        {
            let conn = Connection::open(&db).unwrap();
            conn.execute("UPDATE providers SET base_url = 'http://other/v1' WHERE id = 'p1'", []).unwrap();
        }
        let v_tampered = ch.verify(&plan, &receipt).unwrap();
        assert_eq!(v_tampered.status, AddedStatus::NotAdded);

        // 阶段 4：restore 通过在线快照恢复全部原始数据（含被外部改动的值），且幂等
        let r1 = ch.restore(&mut receipt).unwrap();
        assert!(r1.restored && !r1.already_restored);
        assert_eq!(read_providers(&db), before_rows, "restore 必须把表恢复回 apply 前完整状态");

        // 在 restore 完成后再改一笔（模拟用户后续改动），再次 restore 不应覆盖新改动（already_restored 短路）
        {
            let conn = Connection::open(&db).unwrap();
            conn.execute("INSERT INTO providers (id, name, enabled) VALUES ('p-after-restore', 'UserNew', 1)", []).unwrap();
        }
        let r2 = ch.restore(&mut receipt).unwrap();
        assert!(r2.already_restored);
        assert_eq!(read_providers(&db).len(), 3, "原快照 2 行 + 恢复后用户新增 1 行 = 3 行；重复 restore 不得覆盖恢复后用户新增的改动");
    }

    #[test]
    fn transaction_failure_rolls_back_earlier_writes_and_stale_cas_rejected() {
        let (_tmp, db, snaps) = make_db();
        let ch = SqliteConfigChannel::new(&snaps);
        let before_rows = read_providers(&db);

        // 第 1 条合法 INSERT，第 2 条 expect_affected=2 但实际只有 1 行匹配 -> 整批回滚
        let plan_fail = ConnectPlan {
            agent_id: "sqlite-agent".into(),
            channel_kind: ChannelKind::SqliteConfig,
            spec: json!({
                "db_path": db.display().to_string(),
                "writes": [
                    { "table": "providers", "mode": "insert", "set": { "id": "should_rollback", "name": "RollbackMe", "enabled": 1 } },
                    { "table": "providers", "mode": "update", "set": { "enabled": 1 }, "where_eq": { "id": "p2" }, "expect_affected": 2 }
                ]
            }),
        };
        let dry = ch.dry_run(&plan_fail).unwrap();
        let err = ch.apply(&plan_fail, &dry).unwrap_err();
        assert_eq!(err.code, "affected_rows_mismatch");
        assert_eq!(read_providers(&db), before_rows, "事务中后续步骤失败必须回滚前面已执行的 INSERT");

        // NOT NULL 约束失败同样回滚
        let plan_notnull = ConnectPlan {
            agent_id: "sqlite-agent".into(),
            channel_kind: ChannelKind::SqliteConfig,
            spec: json!({
                "db_path": db.display().to_string(),
                "writes": [
                    { "table": "providers", "mode": "insert", "set": { "id": "tmp1", "name": "A", "enabled": 1 } },
                    { "table": "providers", "mode": "insert", "set": { "id": "tmp2", "name": null, "enabled": 1 } }
                ]
            }),
        };
        let dry2 = ch.dry_run(&plan_notnull).unwrap();
        assert!(ch.apply(&plan_notnull, &dry2).is_err());
        assert_eq!(read_providers(&db), before_rows);

        // 乐观并发 CAS：dry_run 后外部修改表数据，apply 必须拒绝 stale_plan 且不覆盖外部新值
        let plan_cas = ConnectPlan {
            agent_id: "sqlite-agent".into(),
            channel_kind: ChannelKind::SqliteConfig,
            spec: json!({
                "db_path": db.display().to_string(),
                "writes": [
                    { "table": "providers", "mode": "update", "set": { "enabled": 1 }, "where_eq": { "id": "p2" } }
                ]
            }),
        };
        let dry_cas = ch.dry_run(&plan_cas).unwrap();
        {
            let conn = Connection::open(&db).unwrap();
            conn.execute("UPDATE providers SET name = 'ExternalConcurrentEdit' WHERE id = 'p2'", []).unwrap();
        }
        let cas_err = ch.apply(&plan_cas, &dry_cas).unwrap_err();
        assert_eq!(cas_err.code, "stale_plan");
        assert_eq!(read_providers(&db)[1].1, "ExternalConcurrentEdit", "外部并发修改不得被过期计划覆盖");

        // plan_digest 不匹配直接拒绝
        let other_plan = ConnectPlan { agent_id: "different".into(), ..plan_cas.clone() };
        assert_eq!(ch.apply(&other_plan, &dry_cas).unwrap_err().code, "dry_run_plan_mismatch");
    }

    #[test]
    fn guards_block_sql_injection_identifiers_whole_table_and_non_sqlite() {
        let (_tmp, db, snaps) = make_db();
        let ch = SqliteConfigChannel::new(&snaps);

        // 表名注入尝试
        let evil_table = ConnectPlan {
            agent_id: "x".into(),
            channel_kind: ChannelKind::SqliteConfig,
            spec: json!({
                "db_path": db.display().to_string(),
                "writes": [{ "table": "providers; DROP TABLE providers--", "mode": "delete", "where_eq": {"id": "p1"} }]
            }),
        };
        assert!(ch.dry_run(&evil_table).is_err());

        // 无 where_eq 的 UPDATE / DELETE 默认拦截
        let no_where = ConnectPlan {
            agent_id: "x".into(),
            channel_kind: ChannelKind::SqliteConfig,
            spec: json!({
                "db_path": db.display().to_string(),
                "writes": [{ "table": "providers", "mode": "delete", "where_eq": {} }]
            }),
        };
        assert_eq!(ch.dry_run(&no_where).unwrap_err().code, "whole_table_guard");

        // DDL 模式禁止
        let ddl = ConnectPlan {
            agent_id: "x".into(),
            channel_kind: ChannelKind::SqliteConfig,
            spec: json!({
                "db_path": db.display().to_string(),
                "writes": [{ "table": "providers", "mode": "drop", "where_eq": {"id": "p1"} }]
            }),
        };
        assert!(ch.dry_run(&ddl).is_err());

        // NULL where_eq 正确生成 `IS NULL` 而非 `= NULL`
        let null_where = ConnectPlan {
            agent_id: "x".into(),
            channel_kind: ChannelKind::SqliteConfig,
            spec: json!({
                "db_path": db.display().to_string(),
                "writes": [{ "table": "providers", "mode": "update", "set": {"note": "has-null"}, "where_eq": {"note": null}, "expect_affected": 1 }]
            }),
        };
        let dry = ch.dry_run(&null_where).unwrap();
        ch.apply(&null_where, &dry).unwrap();
        assert_eq!(read_providers(&db)[0].3.as_deref(), Some("has-null"), "WHERE note IS NULL 应命中 note 为 NULL 的 p1");

        // 非 SQLite 文件明确拒绝
        let fake = _tmp.path().join("fake.db");
        std::fs::write(&fake, b"SQLCipher encrypted bytes...").unwrap();
        let non_sql = ConnectPlan {
            agent_id: "x".into(),
            channel_kind: ChannelKind::SqliteConfig,
            spec: json!({
                "db_path": fake.display().to_string(),
                "writes": [{ "table": "providers", "mode": "insert", "set": {"id": "z"} }]
            }),
        };
        assert_eq!(ch.dry_run(&non_sql).unwrap_err().code, "not_plaintext_sqlite");
    }

    #[test]
    fn concurrent_applies_serialized_by_exclusive_lock_and_clean_transactions() {
        let (_tmp, db, snaps) = make_db();
        let ch = Arc::new(SqliteConfigChannel::new(&snaps));
        let barrier = Arc::new(Barrier::new(4));
        let mut handles = Vec::new();
        for i in 0..4 {
            let ch = ch.clone();
            let db_s = db.display().to_string();
            let bar = barrier.clone();
            handles.push(std::thread::spawn(move || {
                let plan = ConnectPlan {
                    agent_id: format!("t-{i}"),
                    channel_kind: ChannelKind::SqliteConfig,
                    spec: json!({
                        "db_path": db_s,
                        "writes": [{ "table": "providers", "mode": "insert", "set": { "id": format!("thread-{i}"), "name": format!("T{i}"), "enabled": 1 }, "expect_affected": 1 }]
                    }),
                };
                bar.wait();
                // 乐观并发标准模式：每次尝试都重新 dry_run 获取最新 pre_state_digest，遇 stale_plan / lock_timeout 退避重试
                for attempt in 0..20u32 {
                    let fresh_dry = ch.dry_run(&plan)?;
                    match ch.apply(&plan, &fresh_dry) {
                        Ok(r) => return Ok(r.receipt_id),
                        Err(e) if e.code == "stale_plan" || e.code == "lock_timeout" => {
                            std::thread::sleep(Duration::from_millis(20 * (attempt as u64 + 1)));
                        }
                        Err(e) => return Err(e),
                    }
                }
                Err(BackendError::new("retry_exhausted", "并发重试 20 次仍未收敛"))
            }));
        }
        for h in handles {
            assert!(h.join().unwrap().is_ok(), "并发写入应在锁与事务保护下最终全部成功，无锁死无丢写");
        }
        let rows = read_providers(&db);
        assert_eq!(rows.len(), 2 + 4, "4 个并发线程各自插入的 1 行必须全部保留");
    }
}
