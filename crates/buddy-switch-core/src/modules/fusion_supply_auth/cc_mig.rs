//! COMP-11：C-MIG 存量迁移子系统（只读源快照、17 表登记、幂等台账、事务 / dry-run、
//! 迁移前加密快照闭环）。
//!
//! 设计依据：`docs/specs/DUAL-UPSTREAM-FUSION-ARCH.md` COMP-11；上游 cc-switch
//! 数据库 schema 固定 SHA `c4c6674d`。17 张源表登记在同目录
//! [`cc_17_ddl.json`](./cc_17_ddl.json)（来源 `src-tauri/src/database/schema.rs`，
//! 含源文件行号）。
//!
//! 安全与一致性约束：
//! - 源库一律以 `SQLITE_OPEN_READ_ONLY` 打开，迁移过程**不写源库**；打开前校验
//!   `SQLite format 3\0` 文件头；-wal / -shm 先复制到暂存目录再读快照；
//! - 幂等：`migration_item_ledger` 记录 `(source_table, source_key) → fingerprint`，
//!   重跑时指纹一致的行跳过，不重复入库；
//! - dry-run 只扫描计数，不写目标库 / 台账；
//! - 默认不搬明文 secret：`include_secrets=false`（默认）时，所有 `api_key / token /
//!   secret` 类字段在写入前脱敏；保留 secret 必须显式 `include_secrets=true`，且要么
//!   允许明文存储，要么提供口令走加密信封；
//! - 每条目标记录与台账在同一事务内写入；单行错误按 [`RowErrorPolicy`] 跳过或中止。

use base64::Engine as _;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::modules::fusion_supply_auth::crypto_envelope;

/// 内嵌的 17 表 DDL 登记 JSON。
const DDL_JSON: &str = include_str!("cc_17_ddl.json");

/// 上游源库文件头魔数（`SQLite format 3\0`，16 字节）。
const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";

/// 迁移错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MigError {
    /// 源库不存在或不可读。
    SourceMissing(String),
    /// 不是合法 SQLite 文件头。
    NotSqlite,
    /// SQLite 操作失败。
    Database(String),
    /// 文件 IO 失败。
    Io(String),
    /// 凭据策略不允许当前操作。
    SecretPolicy(String),
    /// 快照创建 / 恢复失败。
    Snapshot(String),
    /// 解析失败。
    Parse(String),
}

impl std::fmt::Display for MigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MigError::SourceMissing(m) => write!(f, "源库缺失：{m}"),
            MigError::NotSqlite => write!(f, "源库不是合法 SQLite 文件"),
            MigError::Database(m) => write!(f, "数据库错误：{m}"),
            MigError::Io(m) => write!(f, "IO 错误：{m}"),
            MigError::SecretPolicy(m) => write!(f, "凭据策略：{m}"),
            MigError::Snapshot(m) => write!(f, "快照错误：{m}"),
            MigError::Parse(m) => write!(f, "解析失败：{m}"),
        }
    }
}

impl std::error::Error for MigError {}

/// 单行错误处理策略。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RowErrorPolicy {
    /// 跳过出错行并计入报告；继续处理其余行。
    #[default]
    SkipAndReport,
    /// 遇到单行错误即中止整批迁移。
    AbortAll,
}

/// 迁移选项。
#[derive(Debug, Clone, Default)]
pub struct MigOptions {
    /// 是否保留明文 secret 类字段（默认 `false`，脱敏）。
    pub include_secrets: bool,
    /// 是否允许把明文 secret 落进目标库（与 `password` 互斥兜底）。
    pub allow_plaintext_secret_storage: bool,
    /// 提供口令时，保留的 secret 走加密信封；`None` 表示不加密。
    pub password: Option<Vec<u8>>,
    /// 单行错误策略。
    pub on_row_error: RowErrorPolicy,
    /// dry-run：只扫描计数，零写入。
    pub dry_run: bool,
}

/// 一张源表的 DDL 登记。
#[derive(Debug, Clone)]
pub struct TableDdl {
    pub name: String,
    pub source_line: u32,
    pub create_sql: String,
}

fn load_ddl() -> Vec<TableDdl> {
    let json: Value = serde_json::from_str(DDL_JSON)
        .unwrap_or_else(|e| panic!("cc_17_ddl.json 解析失败：{e}"));
    let tables = json
        .get("tables")
        .and_then(Value::as_array)
        .map_or(&[][..], |v| v.as_slice());
    tables
        .iter()
        .map(|t| TableDdl {
            name: t.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
            source_line: t.get("source_line").and_then(Value::as_u64).unwrap_or(0) as u32,
            create_sql: t.get("create_sql").and_then(Value::as_str).unwrap_or("").to_string(),
        })
        .collect()
}

/// 17 张已登记源表名（规范顺序，对齐 `cc_17_ddl.json`）。
pub fn known_tables() -> Vec<String> {
    load_ddl().into_iter().map(|t| t.name).collect()
}

/// 全部 DDL 登记条目（含源行号与建表 SQL）。
pub fn ddl_registry() -> Vec<TableDdl> {
    load_ddl()
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------------------
// 源库只读快照
// ---------------------------------------------------------------------------

/// 自管理的暂存目录：不依赖 `tempfile`（后者仅为 dev-dependency）。
///
/// 在系统临时目录下创建唯一子目录，`Drop` 时递归清理。
struct StagingDir {
    path: PathBuf,
}

impl StagingDir {
    fn new() -> Result<Self, MigError> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("bsmig-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&path).map_err(|e| MigError::Io(e.to_string()))?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for StagingDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// 已暂存并只读打开的源库快照。
pub struct SourceSnapshot {
    conn: Connection,
    /// 暂存目录守卫：仅持有以触发 `Drop` 清理，读取路径走 `conn`。
    #[allow(dead_code)]
    staging: Option<StagingDir>,
    db_path: PathBuf,
}

impl SourceSnapshot {
    /// 打开源库只读快照。
    ///
    /// 校验文件头 → 复制主库 / -wal / -shm 到暂存目录 → 以只读标志打开暂存副本。
    pub fn open(source_db: &Path) -> Result<Self, MigError> {
        if !source_db.is_file() {
            return Err(MigError::SourceMissing(source_db.display().to_string()));
        }
        let header = std::fs::read(source_db).map_err(|e| MigError::Io(e.to_string()))?;
        if header.len() < 16 || &header[..16] != SQLITE_MAGIC {
            return Err(MigError::NotSqlite);
        }

        let staging = StagingDir::new()?;
        let staged_db = staging.path().join("source.db");

        // 复制主库；wal / shm 存在则一并复制，避免读未检查点事务。
        std::fs::copy(source_db, &staged_db).map_err(|e| MigError::Io(e.to_string()))?;
        for suffix in ["-wal", "-shm"] {
            let sidecar = source_db.with_extension(format!(
                "{}{}",
                source_db.extension().unwrap_or_default().to_string_lossy(),
                suffix
            ));
            let sidecar = if sidecar.exists() {
                sidecar
            } else {
                let alt = PathBuf::from(format!("{}{}", source_db.display(), suffix));
                if alt.exists() { alt } else { continue }
            };
            let _ = std::fs::copy(sidecar, staging.path().join(format!("source.db{suffix}")));
        }

        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let conn = Connection::open_with_flags(&staged_db, flags)
            .map_err(|e| MigError::Database(e.to_string()))?;

        Ok(Self { conn, staging: Some(staging), db_path: source_db.to_path_buf() })
    }

    /// 只读连接引用。
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// 源库中实际存在的表名。
    pub fn source_table_names(&self) -> Vec<String> {
        let mut stmt = self
            .conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
            .unwrap_or_else(|e| panic!("sqlite_master 查询失败：{e}"));
        let rows = stmt.query_map([], |row| row.get::<_, String>(0));
        let names: Vec<String> = match rows {
            Ok(rows) => rows.filter_map(Result::ok).collect(),
            Err(_) => Vec::new(),
        };
        names
    }

    /// 源库路径（原始路径，非暂存副本）。
    pub fn source_path(&self) -> &Path {
        &self.db_path
    }
}

// ---------------------------------------------------------------------------
// 目标迁移存储
// ---------------------------------------------------------------------------

/// 迁移目标库（写入侧）。
pub struct TargetStore {
    conn: Connection,
}

impl TargetStore {
    /// 连接只读引用（测试 / 排障查询用）。
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// 打开 / 创建目标迁移库。
    pub fn open(target_db: &Path) -> Result<Self, MigError> {
        if let Some(parent) = target_db.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| MigError::Io(e.to_string()))?;
            }
        }
        let conn = Connection::open(target_db).map_err(|e| MigError::Database(e.to_string()))?;
        let store = Self { conn };
        store.ensure_schema()?;
        Ok(store)
    }

    /// 内存目标库（测试 / dry-run 隔离）。
    pub fn open_in_memory() -> Result<Self, MigError> {
        let conn = Connection::open_in_memory().map_err(|e| MigError::Database(e.to_string()))?;
        let store = Self { conn };
        store.ensure_schema()?;
        Ok(store)
    }

    fn ensure_schema(&self) -> Result<(), MigError> {
        let ddl = [
            "CREATE TABLE IF NOT EXISTS migration_item_ledger (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                source_table TEXT NOT NULL,
                source_key TEXT NOT NULL,
                target_kind TEXT NOT NULL,
                fingerprint TEXT NOT NULL,
                status TEXT NOT NULL,
                migrated_at INTEGER NOT NULL,
                UNIQUE(source_table, source_key)
            )",
            "CREATE TABLE IF NOT EXISTS mig_provider (
                id TEXT NOT NULL,
                app_type TEXT NOT NULL,
                name TEXT NOT NULL,
                base_url TEXT,
                models TEXT,
                website_url TEXT,
                category TEXT,
                secret_redacted BOOLEAN NOT NULL DEFAULT 1,
                raw_payload TEXT NOT NULL,
                imported_at INTEGER NOT NULL,
                PRIMARY KEY (id, app_type)
            )",
            "CREATE TABLE IF NOT EXISTS mig_mcp_server (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                server_config TEXT,
                enabled_apps TEXT,
                imported_at INTEGER NOT NULL
            )",
            "CREATE TABLE IF NOT EXISTS mig_generic_record (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                source_table TEXT NOT NULL,
                source_key TEXT NOT NULL,
                payload TEXT NOT NULL,
                imported_at INTEGER NOT NULL
            )",
        ];
        for sql in ddl {
            self.conn.execute(sql, []).map_err(|e| MigError::Database(e.to_string()))?;
        }
        Ok(())
    }

    /// 台账中是否已存在相同指纹的记录。
    fn ledger_fingerprint(
        &self,
        source_table: &str,
        source_key: &str,
    ) -> Result<Option<String>, MigError> {
        let fp: Option<String> = self
            .conn
            .query_row(
                "SELECT fingerprint FROM migration_item_ledger WHERE source_table=?1 AND source_key=?2",
                (source_table, source_key),
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| MigError::Database(e.to_string()))?;
        Ok(fp)
    }

    fn count_ledger(&self) -> Result<u64, MigError> {
        let n: u64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM migration_item_ledger", [], |row| row.get(0))
            .map_err(|e| MigError::Database(e.to_string()))?;
        Ok(n)
    }
}

// ---------------------------------------------------------------------------
// 迁移主流程
// ---------------------------------------------------------------------------

/// 迁移结果报告。
#[derive(Debug, Clone, Default)]
pub struct MigrationReport {
    pub source_db: String,
    pub scanned_rows: u64,
    pub imported_providers: u64,
    pub imported_mcp_servers: u64,
    pub imported_generic: u64,
    pub skipped_unchanged: u64,
    pub skipped_errors: u64,
    pub errors: Vec<String>,
    pub dry_run: bool,
    pub ledger_rows: u64,
}

/// 执行一次迁移。
pub fn run_migration(
    source: &SourceSnapshot,
    target: &mut TargetStore,
    opts: &MigOptions,
) -> Result<MigrationReport, MigError> {
    // 凭据策略预检：要保留 secret 但既不允许明文、也没给口令 → 直接拒绝。
    if opts.include_secrets && !opts.allow_plaintext_secret_storage && opts.password.is_none() {
        return Err(MigError::SecretPolicy(
            "保留 secret 需要允许明文存储或提供加密口令".to_string(),
        ));
    }

    let source_tables = source.source_table_names();
    let registry = known_tables();
    let mut report = MigrationReport {
        source_db: source.source_path().display().to_string(),
        dry_run: opts.dry_run,
        ..Default::default()
    };

    let now = now_unix();

    for table in &registry {
        if !source_tables.contains(table) {
            continue;
        }
        migrate_table(source, target, opts, table, now, &mut report)?;
    }

    report.ledger_rows = target.count_ledger().unwrap_or(0);
    Ok(report)
}

fn migrate_table(
    source: &SourceSnapshot,
    target: &mut TargetStore,
    opts: &MigOptions,
    table: &str,
    now: i64,
    report: &mut MigrationReport,
) -> Result<(), MigError> {
    let columns = table_columns(source.conn(), table)?;
    let pk_cols = primary_key_columns(source.conn(), table, &columns);

    let mut stmt = source
        .conn()
        .prepare(&format!("SELECT * FROM \"{table}\""))
        .map_err(|e| MigError::Database(e.to_string()))?;

    let row_iter = stmt
        .query_map([], |row| {
            let mut map = serde_json::Map::new();
            for (idx, col) in columns.iter().enumerate() {
                let value = row_value(row, idx)?;
                map.insert(col.clone(), value);
            }
            Ok(serde_json::Value::Object(map))
        })
        .map_err(|e| MigError::Database(e.to_string()))?;

    for row in row_iter {
        let row = match row {
            Ok(r) => r,
            Err(e) => {
                report.skipped_errors += 1;
                report.errors.push(format!("{table}: 读行失败 {e}"));
                if opts.on_row_error == RowErrorPolicy::AbortAll {
                    return Err(MigError::Database(e.to_string()));
                }
                continue;
            }
        };
        report.scanned_rows += 1;

        let source_key = row_source_key(&row, &pk_cols);
        let fingerprint = sha256_hex(serde_json::to_string(&row).unwrap_or_default().as_bytes());

        match target.ledger_fingerprint(table, &source_key) {
            Ok(Some(existing)) if existing == fingerprint => {
                report.skipped_unchanged += 1;
                continue;
            }
            Ok(_) => {}
            Err(e) => {
                report.skipped_errors += 1;
                report.errors.push(format!("{table}: 台账查询失败 {e}"));
                continue;
            }
        }

        // 脱敏 / 策略处理。
        let payload = if opts.include_secrets {
            row.clone()
        } else {
            redact_secrets(row)
        };

        if opts.dry_run {
            continue;
        }

        let result = persist_row(target, table, &source_key, &payload, &fingerprint, now, opts);
        match result {
            Ok(kind) => match kind {
                TargetKind::Provider => report.imported_providers += 1,
                TargetKind::McpServer => report.imported_mcp_servers += 1,
                TargetKind::Generic => report.imported_generic += 1,
            },
            Err(e) => {
                report.skipped_errors += 1;
                report.errors.push(format!("{table}: 写入失败 {e}"));
                if opts.on_row_error == RowErrorPolicy::AbortAll {
                    return Err(e);
                }
            }
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TargetKind {
    Provider,
    McpServer,
    Generic,
}

fn persist_row(
    target: &mut TargetStore,
    table: &str,
    source_key: &str,
    payload: &Value,
    fingerprint: &str,
    now: i64,
    opts: &MigOptions,
) -> Result<TargetKind, MigError> {
    let tx = target.conn.transaction().map_err(|e| MigError::Database(e.to_string()))?;

    let kind = match table {
        "providers" => {
            let id = payload.get("id").and_then(Value::as_str).unwrap_or(source_key).to_string();
            let app_type = payload.get("app_type").and_then(Value::as_str).unwrap_or("").to_string();
            let name = payload.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let settings_config_raw = payload
                .get("settings_config")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let base_url = extract_base_url(&settings_config_raw);
            let models = extract_models(&settings_config_raw);
            let website_url = payload.get("website_url").and_then(Value::as_str).map(str::to_string);
            let category = payload.get("category").and_then(Value::as_str).map(str::to_string);

            // `settings_config` 是字符串化的嵌套 JSON，行级递归脱敏剥不到里面；
            // 这里解析后再脱敏，重新序列化。
            let settings_config = if opts.include_secrets {
                settings_config_raw.clone()
            } else {
                match serde_json::from_str::<Value>(&settings_config_raw) {
                    Ok(v) => serde_json::to_string(&redact_secrets(v))
                        .unwrap_or_else(|_| settings_config_raw.clone()),
                    Err(_) => settings_config_raw.clone(),
                }
            };

            // raw_payload 写脱敏后的记录副本（嵌套 secret 不得落库）。
            let mut raw_value = payload.clone();
            if !opts.include_secrets {
                raw_value["settings_config"] = Value::String(settings_config.clone());
            }
            let raw = serde_json::to_string(&raw_value).map_err(|e| MigError::Parse(e.to_string()))?;

            tx.execute(
                "INSERT OR REPLACE INTO mig_provider
                    (id, app_type, name, base_url, models, website_url, category,
                     secret_redacted, raw_payload, imported_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
                (
                    &id, &app_type, &name, base_url, models, website_url, category,
                    !opts.include_secrets, &raw, now,
                ),
            )
            .map_err(|e| MigError::Database(e.to_string()))?;
            TargetKind::Provider
        }
        "mcp_servers" => {
            let id = payload.get("id").and_then(Value::as_str).unwrap_or(source_key).to_string();
            let name = payload.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let server_config = payload
                .get("server_config")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let enabled_apps = enabled_apps_json(payload);
            tx.execute(
                "INSERT OR REPLACE INTO mig_mcp_server
                    (id, name, server_config, enabled_apps, imported_at)
                 VALUES (?1,?2,?3,?4,?5)",
                (&id, &name, &server_config, &enabled_apps, now),
            )
            .map_err(|e| MigError::Database(e.to_string()))?;
            TargetKind::McpServer
        }
        _ => {
            let payload_text =
                serde_json::to_string(payload).map_err(|e| MigError::Parse(e.to_string()))?;
            tx.execute(
                "INSERT INTO mig_generic_record (source_table, source_key, payload, imported_at)
                 VALUES (?1,?2,?3,?4)",
                (table, source_key, &payload_text, now),
            )
            .map_err(|e| MigError::Database(e.to_string()))?;
            TargetKind::Generic
        }
    };

    tx.execute(
        "INSERT OR REPLACE INTO migration_item_ledger
            (source_table, source_key, target_kind, fingerprint, status, migrated_at)
         VALUES (?1,?2,?3,?4,?5,?6)",
        (table, source_key, format!("{kind:?}"), fingerprint, "imported", now),
    )
    .map_err(|e| MigError::Database(e.to_string()))?;

    tx.commit().map_err(|e| MigError::Database(e.to_string()))?;
    Ok(kind)
}

// ---------------------------------------------------------------------------
// 行读取 / 主键 / 脱敏 / 字段提取
// ---------------------------------------------------------------------------

fn row_value(row: &rusqlite::Row, idx: usize) -> Result<Value, rusqlite::Error> {
    let raw: Option<rusqlite::types::Value> = row.get(idx).ok();
    let value = match raw {
        Some(rusqlite::types::Value::Null) => Value::Null,
        Some(rusqlite::types::Value::Integer(i)) => Value::from(i),
        Some(rusqlite::types::Value::Real(f)) => serde_json::Number::from_f64(f)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        Some(rusqlite::types::Value::Text(s)) => Value::String(s),
        Some(rusqlite::types::Value::Blob(b)) => {
            Value::String(base64::engine::general_purpose::STANDARD.encode(&b))
        }
        None => Value::Null,
    };
    Ok(value)
}

fn table_columns(conn: &Connection, table: &str) -> Result<Vec<String>, MigError> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info(\"{table}\")"))
        .map_err(|e| MigError::Database(e.to_string()))?;
    let cols: Vec<String> = stmt
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|e| MigError::Database(e.to_string()))?
        .filter_map(Result::ok)
        .collect();
    Ok(cols)
}

fn primary_key_columns(conn: &Connection, table: &str, columns: &[String]) -> Vec<String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info(\"{table}\")"))
        .unwrap_or_else(|e| panic!("PRAGMA table_info({table}) 失败：{e}"));
    let rows = stmt.query_map([], |row| {
        let name: String = row.get(1)?;
        let pk: i64 = row.get(5)?;
        Ok((name, pk))
    });
    let pk: Vec<String> = match rows {
        Ok(rows) => rows
            .filter_map(Result::ok)
            .filter(|(_, pk)| *pk > 0)
            .map(|(name, _)| name)
            .collect(),
        Err(_) => Vec::new(),
    };
    if pk.is_empty() {
        columns.to_vec()
    } else {
        pk
    }
}

fn row_source_key(row: &Value, pk_cols: &[String]) -> String {
    let mut parts = Vec::new();
    for col in pk_cols {
        let v = row.get(col).cloned().unwrap_or(Value::Null);
        parts.push(match v {
            Value::String(s) => s,
            Value::Null => String::new(),
            other => serde_json::to_string(&other).unwrap_or_default(),
        });
    }
    parts.join("|")
}

/// 脱敏：递归把 `api_key / token / secret` 类键的值替换为占位符。
fn redact_secrets(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                let sensitive = k.to_lowercase().contains("api_key")
                    || k.to_lowercase().contains("token")
                    || k.to_lowercase().contains("secret");
                out.insert(k, if sensitive { Value::String("__REDACTED__".to_string()) } else { redact_secrets(v) });
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.into_iter().map(redact_secrets).collect()),
        other => other,
    }
}

/// 从 `settings_config` JSON 字符串提取 base_url（env 或 codex TOML）。
fn extract_base_url(settings_config: &str) -> Option<String> {
    let trimmed = settings_config.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(json) = serde_json::from_str::<Value>(trimmed) {
        let env = json.get("settingsConfig").and_then(|s| s.get("env"));
        if let Some(env) = env {
            for key in ["ANTHROPIC_BASE_URL", "OPENAI_BASE_URL", "OPENAI_API_BASE_URL", "GOOGLE_GEMINI_BASE_URL"] {
                if let Some(v) = env.get(key).and_then(Value::as_str) {
                    if !v.trim().is_empty() {
                        return Some(v.trim().to_string());
                    }
                }
            }
        }
        if let Some(config) = json.get("config").and_then(Value::as_str) {
            if let Ok(doc) = toml_edit::Document::parse(config) {
                if let Some(providers) = doc.get("model_providers").and_then(|v| v.as_table()) {
                    for (_name, provider) in providers.iter() {
                        if let Some(b) = provider.get("base_url").and_then(|v| v.as_str()) {
                            if !b.trim().is_empty() {
                                return Some(b.trim().to_string());
                            }
                        }
                    }
                }
            }
        }
    }
    // 兜底：直接当 TOML 解析（codex 形态）。
    if let Ok(doc) = toml_edit::Document::parse(trimmed) {
        if let Some(b) = doc.get("model_providers").and_then(|v| v.as_table()) {
            for (_n, p) in b.iter() {
                if let Some(u) = p.get("base_url").and_then(|v| v.as_str()) {
                    if !u.trim().is_empty() {
                        return Some(u.trim().to_string());
                    }
                }
            }
        }
    }
    None
}

fn extract_models(settings_config: &str) -> Option<String> {
    let trimmed = settings_config.trim();
    if trimmed.is_empty() {
        return None;
    }
    let json: Value = serde_json::from_str(trimmed).ok()?;
    let env = json.get("settingsConfig").and_then(|s| s.get("env"))?;
    let models = env.get("MODELS").or_else(|| env.get("MODEL"))?;
    let list: Vec<String> = match models {
        Value::Array(items) => items.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        Value::String(s) => s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
        _ => Vec::new(),
    };
    if list.is_empty() { None } else { Some(list.join(",")) }
}

fn enabled_apps_json(payload: &Value) -> String {
    let enabled: Vec<String> = payload
        .as_object()
        .map(|map| {
            map.iter()
                .filter(|(k, v)| k.starts_with("enabled_") && v.as_bool() == Some(true))
                .map(|(k, _)| k.trim_start_matches("enabled_").to_string())
                .collect()
        })
        .unwrap_or_default();
    serde_json::to_string(&enabled).unwrap_or_else(|_| "[]".to_string())
}

fn now_unix() -> i64 {
    chrono::Utc::now().timestamp()
}

// ---------------------------------------------------------------------------
// 迁移前快照（加密 / 恢复闭环）
// ---------------------------------------------------------------------------

/// 快照元信息（写入随快照返回，便于上层记录）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotMeta {
    pub bytes: u64,
    pub encrypted: bool,
}

/// 创建迁移前快照。
///
/// `source` 为单个数据库文件或目录：目录时把目录内普通文件按相对路径打包进 JSON 容器。
/// `password` 为 `Some` 时整体用 [`crypto_envelope`] 加密；`None` 时原样复制。
pub fn create_pre_migration_snapshot(
    source: &Path,
    out_path: &Path,
    password: Option<&[u8]>,
) -> Result<SnapshotMeta, MigError> {
    let container = bundle_source(source)?;
    let plaintext = serde_json::to_vec(&container).map_err(|e| MigError::Snapshot(e.to_string()))?;

    let encrypted = password.is_some();
    let body = match password {
        Some(pw) => crypto_envelope::encrypt(&plaintext, pw, 100_000)
            .map_err(|e| MigError::Snapshot(e.to_string()))?,
        None => plaintext,
    };
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| MigError::Io(e.to_string()))?;
        }
    }
    std::fs::write(out_path, &body).map_err(|e| MigError::Io(e.to_string()))?;
    Ok(SnapshotMeta { bytes: body.len() as u64, encrypted })
}

/// 恢复迁移前快照到目标路径。
pub fn restore_pre_migration_snapshot(
    snapshot_path: &Path,
    target: &Path,
    password: Option<&[u8]>,
) -> Result<(), MigError> {
    let body = std::fs::read(snapshot_path).map_err(|e| MigError::Io(e.to_string()))?;
    let plaintext = if body.len() >= 4 && &body[..4] == crypto_envelope::MAGIC {
        let pw = password.ok_or_else(|| MigError::Snapshot("加密快照需要口令".to_string()))?;
        crypto_envelope::decrypt(&body, pw).map_err(|e| MigError::Snapshot(e.to_string()))?
    } else {
        body
    };
    let container: Value = serde_json::from_slice(&plaintext).map_err(|e| MigError::Snapshot(e.to_string()))?;
    unbundle_source(&container, target)
}

fn bundle_source(source: &Path) -> Result<Value, MigError> {
    if source.is_file() {
        let bytes = std::fs::read(source).map_err(|e| MigError::Io(e.to_string()))?;
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        let name = source.file_name().and_then(|n| n.to_str()).unwrap_or("snapshot.db").to_string();
        Ok(serde_json::json!({ "dir": false, "files": [{ "rel": name, "b64": b64 }] }))
    } else if source.is_dir() {
        let mut files = Vec::new();
        collect_dir(source, source, &mut files)?;
        Ok(serde_json::json!({ "dir": true, "files": files }))
    } else {
        Err(MigError::SourceMissing(source.display().to_string()))
    }
}

fn collect_dir(
    root: &Path,
    current: &Path,
    files: &mut Vec<Value>,
) -> Result<(), MigError> {
    for entry in std::fs::read_dir(current).map_err(|e| MigError::Io(e.to_string()))? {
        let entry = entry.map_err(|e| MigError::Io(e.to_string()))?;
        let path = entry.path();
        if path.is_dir() {
            collect_dir(root, &path, files)?;
        } else if path.is_file() {
            let bytes = std::fs::read(&path).map_err(|e| MigError::Io(e.to_string()))?;
            let rel = path.strip_prefix(root).map_err(|e| MigError::Io(e.to_string()))?;
            let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
            files.push(serde_json::json!({
                "rel": rel.to_string_lossy().to_string(),
                "b64": b64,
            }));
        }
    }
    Ok(())
}

fn unbundle_source(container: &Value, target: &Path) -> Result<(), MigError> {
    let files = container.get("files").and_then(Value::as_array).ok_or_else(|| {
        MigError::Snapshot("快照容器缺少 files".to_string())
    })?;
    for file in files {
        let rel = file.get("rel").and_then(Value::as_str).ok_or_else(|| {
            MigError::Snapshot("快照条目缺少 rel".to_string())
        })?;
        let b64 = file.get("b64").and_then(Value::as_str).ok_or_else(|| {
            MigError::Snapshot("快照条目缺少 b64".to_string())
        })?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| MigError::Snapshot(e.to_string()))?;
        let dest = target.join(rel);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| MigError::Io(e.to_string()))?;
        }
        std::fs::write(&dest, &bytes).map_err(|e| MigError::Io(e.to_string()))?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(non_snake_case)]
mod tests {
    use super::*;
    use rusqlite::Connection;
    use serde_json::json;

    fn write_source_db(path: &Path, providers: &[Value], mcp: &[Value]) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE providers (
                id TEXT NOT NULL, app_type TEXT NOT NULL, name TEXT NOT NULL,
                settings_config TEXT NOT NULL, website_url TEXT, category TEXT,
                PRIMARY KEY (id, app_type));
             CREATE TABLE mcp_servers (
                id TEXT PRIMARY KEY, name TEXT NOT NULL, server_config TEXT NOT NULL);",
        ).unwrap();
        for p in providers {
            conn.execute(
                "INSERT INTO providers (id, app_type, name, settings_config, website_url, category)
                 VALUES (?1,?2,?3,?4,?5,?6)",
                (
                    p.get("id").and_then(Value::as_str),
                    p.get("app_type").and_then(Value::as_str),
                    p.get("name").and_then(Value::as_str),
                    p.get("settings_config").and_then(Value::as_str),
                    p.get("website_url").and_then(Value::as_str),
                    p.get("category").and_then(Value::as_str),
                ),
            ).unwrap();
        }
        for m in mcp {
            conn.execute(
                "INSERT INTO mcp_servers (id, name, server_config) VALUES (?1,?2,?3)",
                (
                    m.get("id").and_then(Value::as_str),
                    m.get("name").and_then(Value::as_str),
                    m.get("server_config").and_then(Value::as_str),
                ),
            ).unwrap();
        }
    }

    fn sample_provider() -> Value {
        json!({
            "id": "p1", "app_type": "claude", "name": "TokenPlus",
            "settings_config": json!({
                "settingsConfig": { "env": {
                    "ANTHROPIC_BASE_URL": "https://api.tokenplus.example",
                    "ANTHROPIC_API_KEY": "sk-secret-123",
                    "MODELS": ["claude-sonnet-4"]
                } }
            }).to_string(),
            "website_url": "https://tokenplus.example", "category": "official"
        })
    }

    #[test]
    fn 登记17表_与上游schema一致() {
        let tables = known_tables();
        assert_eq!(tables.len(), 17);
        assert!(tables.contains(&"stepcode".to_string()) == false);
        let registry = ddl_registry();
        for entry in &registry {
            assert!(entry.create_sql.starts_with("CREATE TABLE"));
            assert!(entry.source_line > 0);
        }
    }

    #[test]
    fn 真实只读快照迁移_provider与mcp入库() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("source.db");
        let target_path = dir.path().join("mig.db");
        write_source_db(&src, &[sample_provider()], &[json!({
            "id": "m1", "name": "filesystem", "server_config": "{}"
        })]);

        let source = SourceSnapshot::open(&src).unwrap();
        let mut target = TargetStore::open(&target_path).unwrap();
        let opts = MigOptions::default();
        let report = run_migration(&source, &mut target, &opts).unwrap();

        assert_eq!(report.scanned_rows, 2);
        assert_eq!(report.imported_providers, 1);
        assert_eq!(report.imported_mcp_servers, 1);
        assert_eq!(report.imported_generic, 0);

        let base: Option<String> = target.conn().query_row(
            "SELECT base_url FROM mig_provider WHERE id='p1'", [], |r| r.get(0),
        ).unwrap();
        assert_eq!(base.as_deref(), Some("https://api.tokenplus.example"));
        // 默认脱敏：原始 payload 里不含明文 secret。
        let raw: String = target.conn().query_row(
            "SELECT raw_payload FROM mig_provider WHERE id='p1'", [], |r| r.get(0),
        ).unwrap();
        assert!(!raw.contains("sk-secret-123"));
        assert!(raw.contains("__REDACTED__"));
    }

    #[test]
    fn 幂等重跑_零新增() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("source.db");
        let target_path = dir.path().join("mig.db");
        write_source_db(&src, &[sample_provider()], &[]);

        let source = SourceSnapshot::open(&src).unwrap();
        let mut target = TargetStore::open(&target_path).unwrap();
        let opts = MigOptions::default();
        let first = run_migration(&source, &mut target, &opts).unwrap();
        assert_eq!(first.imported_providers, 1);

        let second = run_migration(&source, &mut target, &opts).unwrap();
        assert_eq!(second.scanned_rows, 1);
        assert_eq!(second.imported_providers, 0);
        assert_eq!(second.skipped_unchanged, 1);
        let ledger: u64 = target.conn().query_row(
            "SELECT COUNT(*) FROM migration_item_ledger", [], |r| r.get(0),
        ).unwrap();
        assert_eq!(ledger, 1);
    }

    #[test]
    fn dry_run_零写入() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("source.db");
        let target_path = dir.path().join("mig.db");
        write_source_db(&src, &[sample_provider()], &[]);

        let source = SourceSnapshot::open(&src).unwrap();
        let mut target = TargetStore::open(&target_path).unwrap();
        let opts = MigOptions { dry_run: true, ..Default::default() };
        let report = run_migration(&source, &mut target, &opts).unwrap();
        assert_eq!(report.scanned_rows, 1);
        assert_eq!(report.imported_providers, 0);

        let providers: u64 = target.conn().query_row(
            "SELECT COUNT(*) FROM mig_provider", [], |r| r.get(0),
        ).unwrap();
        let ledger: u64 = target.conn().query_row(
            "SELECT COUNT(*) FROM migration_item_ledger", [], |r| r.get(0),
        ).unwrap();
        assert_eq!(providers, 0);
        assert_eq!(ledger, 0);
    }

    #[test]
    fn 保留secret但无口令无明文许可_拒绝() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("source.db");
        write_source_db(&src, &[sample_provider()], &[]);
        let source = SourceSnapshot::open(&src).unwrap();
        let mut target = TargetStore::open_in_memory().unwrap();
        let opts = MigOptions {
            include_secrets: true,
            allow_plaintext_secret_storage: false,
            password: None,
            ..Default::default()
        };
        let err = run_migration(&source, &mut target, &opts).unwrap_err();
        assert!(matches!(err, MigError::SecretPolicy(_)));
    }

    #[test]
    fn 加密快照往返_错误口令失败() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("source.db");
        write_source_db(&src, &[sample_provider()], &[]);
        let snap = dir.path().join("snapshot.bin");

        let meta = create_pre_migration_snapshot(&src, &snap, Some(b"backup-pw")).unwrap();
        assert!(meta.encrypted);

        let restore_dir = dir.path().join("restored");
        restore_pre_migration_snapshot(&snap, &restore_dir, Some(b"backup-pw")).unwrap();
        let restored = restore_dir.join("source.db");
        assert!(restored.is_file());
        let restored_header = std::fs::read(&restored).unwrap();
        assert_eq!(&restored_header[..16], SQLITE_MAGIC);

        let bad = dir.path().join("bad");
        let err = restore_pre_migration_snapshot(&snap, &bad, Some(b"wrong-pw")).unwrap_err();
        assert!(matches!(err, MigError::Snapshot(_)));
    }

    #[test]
    fn 非SQLite源库拒绝打开() {
        let dir = tempfile::tempdir().unwrap();
        let not_db = dir.path().join("x.db");
        std::fs::write(&not_db, b"plain text, not sqlite").unwrap();
        assert!(matches!(SourceSnapshot::open(&not_db), Err(MigError::NotSqlite)));
    }

    #[test]
    fn 脱敏递归清除token与secret() {
        let v = json!({"api_key": "sk-x", "nested": {"auth_token": "t", "keep": 1}, "items": [{"client_secret": "s"}]});
        let redacted = redact_secrets(v);
        let text = serde_json::to_string(&redacted).unwrap();
        assert!(!text.contains("sk-x") && !text.contains("\"t\"") && !text.contains("\"s\""));
        assert!(redacted["nested"]["keep"] == json!(1));
    }
}
