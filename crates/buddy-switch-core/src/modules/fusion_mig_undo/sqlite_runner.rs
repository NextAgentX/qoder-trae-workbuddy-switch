//! 真实落盘 `.db` 文件迁移执行器 + 跨进程重开 Undo 运行器。
//!
//! - [`run_sqlite_file_migration`]：在真实磁盘 `.db` 上建表、用泛型 [`run_migration`]
//!   把源表写入 SQLite，前后按表统计写入台账 JSON；`dry_run=true` 时数据库文件字节不变
//!   （文件原本不存在则不被创建），仍产出预览统计。
//! - [`undo_sqlite_file_migration`]：关闭旧连接后重新打开 `.db`、从磁盘读取台账，按
//!   [`UndoConflictMode::SkipChanged`] 逆向回滚；迁移之后被外部 SQL UPDATE 改过的行
//!   不盲覆盖，计入冲突。
//!
//! 线程注意：`rusqlite::Connection` 非 `Sync`，本模块全部为同步函数，调用方在专用线程 /
//! `spawn_blocking` 内使用；返回报告只含标量与 JSON，不含连接句柄。

use super::engine::run_migration;
use super::journal::{
    load_journal, undo_batch, ConflictRecord, MigrationBatchJournal, UndoConflictMode,
};
use super::schema::TABLE_SPECS;
use super::sqlite_store::{create_schema, SqliteMigrationStore, SQLITE_MAGIC};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// 一次真实 `.db` 迁移的执行报告。
#[derive(Debug, Clone)]
pub struct SqliteRunReport {
    pub db_path: PathBuf,
    pub journal_path: PathBuf,
    pub batch_id: String,
    pub applied: bool,
    pub table_stats_before: Value,
    pub table_stats_after: Value,
    pub rows_written: u64,
}

/// 一次真实 `.db` Undo 的报告。
#[derive(Debug, Clone)]
pub struct UndoSqliteReport {
    pub db_path: PathBuf,
    pub journal_path: PathBuf,
    pub undone: bool,
    pub already_undone: bool,
    pub deleted: u64,
    pub restored: u64,
    pub already_gone: u64,
    pub conflicts_skipped: u64,
    pub conflicts: Vec<ConflictRecord>,
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("读取数据库失败 {path:?}: {e}"))?;
    Ok(to_hex(&Sha256::digest(&bytes)))
}

fn to_hex(digest: impl AsRef<[u8]>) -> String {
    digest.as_ref().iter().map(|b| format!("{:02x}", b)).collect()
}

/// 读取每个已存在上游表的行数与内容指纹（对真实 SQL 查询结果聚合）。
fn table_stats(conn: &rusqlite::Connection) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    for spec in TABLE_SPECS {
        let exists: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [spec.name],
                |r| r.get(0),
            )
            .map_err(|e| format!("lookup table {table}: {e}", table = spec.name))?;
        if exists == 0 {
            continue;
        }
        let count: i64 = conn
            .query_row(&format!("SELECT count(*) FROM \"{}\"", spec.name), [], |r| r.get(0))
            .map_err(|e| format!("count table {table}: {e}", table = spec.name))?;

        let mut hasher = Sha256::new();
        let mut stmt = conn
            .prepare(&format!("SELECT * FROM \"{}\"", spec.name))
            .map_err(|e| format!("prepare {table}: {e}", table = spec.name))?;
        let cols: Vec<String> = stmt
            .column_names()
            .iter()
            .map(|s| s.to_string())
            .collect();
        let rows = stmt
            .query_map([], |row| {
                let mut parts: Vec<String> = Vec::with_capacity(cols.len());
                for (idx, name) in cols.iter().enumerate() {
                    parts.push(match row.get::<_, rusqlite::types::Value>(idx) {
                        Ok(v) => format!("{name}={v:?}"),
                        Err(_) => format!("{name}=<unavailable>"),
                    });
                }
                Ok(parts.join("|"))
            })
            .map_err(|e| format!("scan {table}: {e}", table = spec.name))?;
        for row in rows.flatten() {
            hasher.update(row.as_bytes());
            hasher.update(b"\n");
        }
        out.insert(
            spec.name.to_string(),
            serde_json::json!({
                "rows": count,
                "fingerprint": to_hex(hasher.finalize()),
            }),
        );
    }
    Ok(Value::Object(out))
}

/// 基于源表行计数的预览统计（dry-run 不触碰数据库）。
fn source_preview_stats(source: &BTreeMap<String, Vec<BTreeMap<String, Value>>>) -> Value {
    let mut out = serde_json::Map::new();
    for (table, rows) in source {
        out.insert(
            table.clone(),
            serde_json::json!({
                "rows": rows.len(),
                "fingerprint": to_hex(Sha256::digest(format!("{table}:{}", rows.len()))),
            }),
        );
    }
    Value::Object(out)
}

/// 打开真实数据库前的文件头校验（文件已存在且非空时）。
fn verify_existing_header(db_path: &Path) -> Result<(), String> {
    let bytes = fs::read(db_path).map_err(|e| format!("读取数据库头失败: {e}"))?;
    if bytes.len() >= 16 && &bytes[0..16] != SQLITE_MAGIC {
        return Err(format!("数据库文件头不是 SQLite format 3: {db_path:?}"));
    }
    Ok(())
}

/// 在真实落盘 `.db` 上执行整批迁移。
///
/// - 自动创建父目录；`db_path` 已存在时校验 SQLite 文件头魔数；
/// - `dry_run = false`：建表 → 泛型 [`run_migration`] 写入 → 前后统计 → 台账落盘；
/// - `dry_run = true`：只读打开已有库读取 before 统计，after 统计来自源表；**数据库字节
///   完全不变**（文件原本不存在则不被创建），台账仍以 `preview` 状态落盘。
pub fn run_sqlite_file_migration(
    db_path: &Path,
    source_tables: &BTreeMap<String, Vec<BTreeMap<String, Value>>>,
    journal_path: &Path,
    dry_run: bool,
    batch_id: &str,
) -> Result<SqliteRunReport, String> {
    if let Some(parent) = db_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("创建数据库父目录: {e}"))?;
        }
    }
    let existed = db_path.exists();
    let before_hash = if existed {
        verify_existing_header(db_path)?;
        sha256_file(db_path)?
    } else {
        String::new()
    };

    if dry_run {
        let before = if existed {
            let conn = rusqlite::Connection::open_with_flags(
                db_path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .map_err(|e| format!("只读打开数据库: {e}"))?;
            let stats = table_stats(&conn)?;
            drop(conn);
            stats
        } else {
            serde_json::json!({})
        };
        let after = source_preview_stats(source_tables);

        let journal = MigrationBatchJournal {
            batch_id: batch_id.to_string(),
            source_fingerprint: to_hex(Sha256::digest(serde_json::to_vec(source_tables).unwrap_or_default())),
            started_ms: now_ms(),
            finished_ms: now_ms(),
            state: "preview".to_string(),
            entries: Vec::new(),
            table_stats: BTreeMap::new(),
        };
        save_journal(journal_path, &journal)?;

        if existed {
            let after_hash = sha256_file(db_path)?;
            if after_hash != before_hash {
                return Err("dry-run 改动了数据库文件（哈希前后不一致）".to_string());
            }
        } else if db_path.exists() {
            return Err("dry-run 不应创建原本不存在的数据库文件".to_string());
        }

        return Ok(SqliteRunReport {
            db_path: db_path.to_path_buf(),
            journal_path: journal_path.to_path_buf(),
            batch_id: batch_id.to_string(),
            applied: false,
            table_stats_before: before,
            table_stats_after: after,
            rows_written: 0,
        });
    }

    let mut store = SqliteMigrationStore::open(db_path)?;
    create_schema(store.connection())?;
    let table_stats_before = table_stats(store.connection())?;

    let fingerprint = to_hex(Sha256::digest(
        serde_json::to_vec(source_tables).unwrap_or_default(),
    ));
    let outcome = run_migration(source_tables, &mut store, false, batch_id, &fingerprint)?;

    let table_stats_after = table_stats(store.connection())?;
    let rows_written = outcome.report.total_inserted + outcome.report.total_updated;
    save_journal(journal_path, &outcome.journal)?;

    store.close();

    Ok(SqliteRunReport {
        db_path: db_path.to_path_buf(),
        journal_path: journal_path.to_path_buf(),
        batch_id: batch_id.to_string(),
        applied: true,
        table_stats_before,
        table_stats_after,
        rows_written,
    })
}

/// 重新打开 `.db` 并按台账逆向 Undo（SkipChanged 冲突保护）。
///
/// 模拟新进程：函数内部打开全新连接，结束即关闭；被外部 SQL UPDATE 改过的行不被覆盖，
/// 计入 `conflicts`。台账由 [`undo_batch`] 在成功后标记为 `undone` 并回写磁盘。
pub fn undo_sqlite_file_migration(
    db_path: &Path,
    journal_path: &Path,
) -> Result<UndoSqliteReport, String> {
    verify_existing_header(db_path)?;
    let journal = load_journal(&journal_path.to_string_lossy())?;
    let batch_id = journal.batch_id.clone();

    let mut store = SqliteMigrationStore::open(db_path)?;
    let report = undo_batch(
        &mut store,
        &journal_path.to_string_lossy(),
        &batch_id,
        UndoConflictMode::SkipChanged,
    )?;
    store.close();

    Ok(UndoSqliteReport {
        db_path: db_path.to_path_buf(),
        journal_path: journal_path.to_path_buf(),
        undone: report.undone,
        already_undone: report.already_undone,
        deleted: report.deleted,
        restored: report.restored,
        already_gone: report.already_gone,
        conflicts_skipped: report.conflicts_skipped,
        conflicts: report.conflicts,
    })
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn save_journal(path: &Path, journal: &MigrationBatchJournal) -> Result<(), String> {
    super::journal::save_journal(&path.to_string_lossy(), journal)
}
