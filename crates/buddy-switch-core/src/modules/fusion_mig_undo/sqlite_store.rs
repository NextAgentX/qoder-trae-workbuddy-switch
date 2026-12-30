//! Wave 7 P2：真实 `rusqlite` 适配器 `SqliteMigrationStore`。
//!
//! 为 [`super::store::MigrationStore`] 提供落盘 SQLite 实现：
//! - `get` → 真实 `SELECT * FROM ... WHERE <主键列> = ?`；
//! - `apply_batch` → 单事务 `BEGIN IMMEDIATE`，逐条参数化写入，全部成功才 `COMMIT`，
//!   任一 SQL 失败事务 drop 时自动 `ROLLBACK`，磁盘文件不留半批写入；
//! - 表名 / 列名走标识符白名单校验后双引号包裹；所有值一律参数绑定，绝不拼接进 SQL；
//! - [`serde_json::Value`] ↔ [`rusqlite::types::Value`] 类型规范化；blob 以
//!   `__blob__:<hex>` 文本策略落库读出（本模块内核不处理二进制，见下文边界）。
//!
//! 线程注意：`Connection` 不是 `Sync`，本适配器按单所有者同步调用使用；跨线程使用时
//! 应由宿主包在 `spawn_blocking` 或专用线程内持有，不要 `Arc` 共享 `Connection`。

use super::hash::to_hex;
use super::schema::spec_for;
use super::store::{MigrationStore, PlannedWrite};
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// SQLite 文件头魔数（前 16 字节）。
pub const SQLITE_MAGIC: &[u8] = b"SQLite format 3\0";

/// 合法标识符：`^[A-Za-z_][A-Za-z0-9_]*$`，长度上限 64。
fn is_ident(s: &str) -> bool {
    let b = s.as_bytes();
    if b.is_empty() || b.len() > 64 {
        return false;
    }
    (b[0].is_ascii_alphabetic() || b[0] == b'_')
        && b[1..].iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

fn quoted(ident: &str) -> String {
    format!("\"{ident}\"")
}

fn check_ident(ident: &str, kind: &str) -> Result<(), String> {
    if is_ident(ident) {
        Ok(())
    } else {
        Err(format!("invalid {kind} identifier: {ident:?}"))
    }
}

/// [`Value`] → [`SqlValue`]：对象/数组序列化为紧凑 JSON 字符串落库（内核行格式不保留嵌套结构）。
fn json_to_sql(v: &Value) -> Result<SqlValue, String> {
    match v {
        Value::Null => Ok(SqlValue::Null),
        Value::Bool(b) => Ok(SqlValue::Integer(if *b { 1 } else { 0 })),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(SqlValue::Integer(i))
            } else if let Some(u) = n.as_u64() {
                i64::try_from(u)
                    .map(SqlValue::Integer)
                    .map_err(|_| "u64 参数超出 i64 范围".to_string())
            } else if let Some(f) = n.as_f64() {
                Ok(SqlValue::Real(f))
            } else {
                Err("numeric value out of range".to_string())
            }
        }
        Value::String(s) => Ok(SqlValue::Text(s.clone())),
        other => Ok(SqlValue::Text(other.to_string())),
    }
}

/// [`SqlValue`] → [`Value`]：blob 以 `__blob__:<hex>` 文本往返（内核不消费二进制）。
fn sql_to_json(v: SqlValue) -> Value {
    match v {
        SqlValue::Null => Value::Null,
        SqlValue::Integer(i) => Value::from(i),
        SqlValue::Real(f) => Value::from(f),
        SqlValue::Text(s) => Value::String(s),
        SqlValue::Blob(b) => Value::String(format!("__blob__:{}", to_hex(&b))),
    }
}

/// 列类型启发式：成本/价格列 → REAL；计数/令牌/延迟/标志位等 → INTEGER；其余 TEXT。
fn col_type(col: &str) -> &'static str {
    let l = col.to_ascii_lowercase();
    if l.contains("cost") || l.contains("price") || l.contains("multiplier") {
        "REAL"
    } else if l.contains("count")
        || l.contains("token")
        || l.contains("latency")
        || l.contains("sort_index")
        || l.contains("success")
        || l.contains("enabled")
        || l.contains("healthy")
        || l.contains("queue")
        || l.contains("current")
        || l.contains("retries")
        || l.contains("offset")
        || l.contains("fingerprint")
        || l.contains("synced")
        || l.contains("entry_id")
        || l.contains("modified")
        || l.contains("port")
        || l.contains("threshold")
        || l.contains("minimum")
        || l.contains("consecutive")
        || l.contains("timeout")
    {
        "INTEGER"
    } else {
        "TEXT"
    }
}

/// 按 `TABLE_SPECS` 生成 17 张上游表的 `CREATE TABLE IF NOT EXISTS` 语句集合。
pub fn build_ddl_for_specs() -> String {
    let mut out = String::new();
    for spec in super::schema::TABLE_SPECS {
        check_ident(spec.name, "table").expect("spec table ident");
        let mut cols: Vec<String> = Vec::with_capacity(spec.columns.len());
        for col in spec.columns {
            check_ident(col, "column").expect("spec column ident");
            cols.push(format!("  {} {}", quoted(col), col_type(col)));
        }
        if spec.primary_key.len() == 1 {
            let pk = spec.primary_key[0];
            if let Some(decl) = cols.iter_mut().find(|c| c.starts_with(&format!("  {} ", quoted(pk)))) {
                decl.push_str(" PRIMARY KEY");
            }
        }
        let pk_clause = if spec.primary_key.len() > 1 {
            let pks: Vec<String> = spec.primary_key.iter().map(|p| quoted(p)).collect();
            format!(",\n  PRIMARY KEY ({})", pks.join(", "))
        } else {
            String::new()
        };
        out.push_str(&format!(
            "CREATE TABLE IF NOT EXISTS {q} ({cols}{pk_clause});\n",
            q = quoted(spec.name),
            cols = cols.join(",\n"),
        ));
    }
    out
}

/// 在给定连接上创建上游 17 张表（`IF NOT EXISTS`，可重复调用）。
pub fn create_schema(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(&build_ddl_for_specs())
        .map_err(|e| format!("create_schema: {e}"))
}

/// 真实 SQLite 迁移存储适配器。
pub struct SqliteMigrationStore {
    conn: Connection,
    /// 显式主键列覆盖（表名 → 主键列顺序）。
    pk_overrides: HashMap<String, Vec<String>>,
    pk_cache: HashMap<String, Vec<String>>,
}

impl SqliteMigrationStore {
    fn configure(conn: &Connection) -> Result<(), String> {
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")
            .map_err(|e| format!("PRAGMA setup failed: {e}"))
    }

    /// 打开/创建磁盘 `.db` 文件。
    pub fn open(path: &Path) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(|e| format!("open db: {e}"))?;
        Self::configure(&conn)?;
        Ok(Self::new(conn))
    }

    /// 打开纯内存数据库（不落盘）。
    pub fn open_in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(|e| format!("open in-memory: {e}"))?;
        Self::configure(&conn)?;
        Ok(Self::new(conn))
    }

    /// 包装宿主已有连接。
    ///
    /// 注意：`apply_batch` 内部自己开启 `IMMEDIATE` 事务；调用方在调用期间不得持有未提交
    /// 的外层事务，否则会嵌套事务冲突。
    pub fn from_connection(conn: Connection) -> Self {
        Self::new(conn)
    }

    fn new(conn: Connection) -> Self {
        Self {
            conn,
            pk_overrides: HashMap::new(),
            pk_cache: HashMap::new(),
        }
    }

    /// 底层连接只读句柄（测试用原生 SQL 校验数据库状态）。
    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// 消费自身并交还底层连接（Windows 上释放文件句柄后再清理临时目录）。
    pub fn close(self) -> Connection {
        self.conn
    }

    /// 在单事务内执行一条原生 SQL，参数以原生 [`SqlValue`] 绑定（支持 BLOB）。
    ///
    /// 与 [`MigrationStore::apply_batch`] 一样：任一失败事务 drop 自动 `ROLLBACK`，磁盘不留
    /// 半批写入。**SQL 文本的标识符安全由调用方负责**；参数一律参数化绑定，绝不拼进 SQL。
    /// 返回受影响行数（rusqlite `execute` 的 changes）。
    pub fn apply_sql_with_params(
        &mut self,
        sql: &str,
        params: Vec<SqlValue>,
    ) -> Result<usize, String> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| format!("begin immediate: {e}"))?;
        let result = tx
            .execute(sql, rusqlite::params_from_iter(params.iter()))
            .map_err(|e| format!("execute native sql: {e}"));
        match result {
            Ok(changed) => {
                tx.commit().map_err(|e| format!("commit: {e}"))?;
                Ok(changed)
            }
            Err(e) => {
                let _ = tx.rollback();
                Err(e)
            }
        }
    }

    /// 白名单校验标识符后，按原生参数 upsert 一行（支持原生 BLOB 列）。
    ///
    /// 列名 / 表名走 [`check_ident`] 校验；主键冲突时 `DO UPDATE SET` 非主键列。`params`
    /// 与 `columns` 一一对应，类型完全由调用方给定（`SqlValue::Blob` / `Text` / `Integer` …）。
    pub fn upsert_native_row(
        &mut self,
        table: &str,
        columns: &[&str],
        params: Vec<SqlValue>,
    ) -> Result<(), String> {
        check_ident(table, "table")?;
        if columns.is_empty() {
            return Err("native upsert: columns 为空".to_string());
        }
        if columns.len() != params.len() {
            return Err("native upsert: columns 与 params 数量不一致".to_string());
        }
        for c in columns {
            check_ident(c, "column")?;
        }
        let pk = Self::pk_on_conn(&self.conn, table, self.pk_overrides.get(table))?;
        let col_sql: Vec<String> = columns.iter().map(|c| quoted(c)).collect();
        let placeholders: Vec<String> = (1..=columns.len()).map(|i| format!("?{i}")).collect();
        let update_cols: Vec<&str> = columns
            .iter()
            .copied()
            .filter(|c| !pk.iter().any(|p| p.as_str() == *c))
            .collect();
        let conflict_action = if update_cols.is_empty() {
            "DO NOTHING".to_string()
        } else {
            let set_clause: String = update_cols
                .iter()
                .map(|c| format!("{} = excluded.{}", quoted(c), quoted(c)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("DO UPDATE SET {set_clause}")
        };
        let pk_target: Vec<String> = pk.iter().map(|c| quoted(c)).collect();
        let sql = format!(
            "INSERT INTO {} ({}) VALUES ({}) ON CONFLICT ({}) {}",
            quoted(table),
            col_sql.join(", "),
            placeholders.join(", "),
            pk_target.join(", "),
            conflict_action
        );
        self.apply_sql_with_params(&sql, params)?;
        Ok(())
    }

    /// 显式覆盖某表的主键列（按顺序）。
    pub fn with_primary_key(&mut self, table: &str, columns: &[&str]) -> Result<(), String> {
        check_ident(table, "table")?;
        for c in columns {
            check_ident(c, "primary key column")?;
        }
        self.pk_overrides
            .insert(table.to_string(), columns.iter().map(|s| s.to_string()).collect());
        self.pk_cache.remove(table);
        Ok(())
    }

    fn table_exists(&self, table: &str) -> Result<bool, String> {
        let n: i64 = self
            .conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |r| r.get(0),
            )
            .map_err(|e| format!("lookup table {table}: {e}"))?;
        Ok(n > 0)
    }

    /// 解析 `pk_key`（规范 JSON 数组，如 `["p1","claude"]`）；非数组字面量整体作为单值。
    fn parse_pk_values(pk_key: &str) -> Vec<Value> {
        if let Ok(v) = serde_json::from_str::<Value>(pk_key) {
            if let Some(arr) = v.as_array() {
                return arr.clone();
            }
        }
        vec![Value::String(pk_key.to_string())]
    }

    /// 按主键列类型规范化绑定值：INTEGER 亲和列且值可解析 i64 时绑整数，否则绑文本。
    fn bind_pk_value(v: &Value, col_type: &str) -> SqlValue {
        let ltype = col_type.to_ascii_lowercase();
        if ltype.contains("integer") {
            if let Some(i) = v.as_i64() {
                return SqlValue::Integer(i);
            }
            if let Some(s) = v.as_str() {
                if let Ok(i) = s.parse::<i64>() {
                    return SqlValue::Integer(i);
                }
            }
        }
        json_to_sql(v).unwrap_or(SqlValue::Null)
    }

    /// 解析某表主键列：显式覆盖 > `PRAGMA table_info` 序号 > 上游 spec > 回退 `id`。
    fn pk_on_conn(conn: &Connection, table: &str, override_pk: Option<&Vec<String>>) -> Result<Vec<String>, String> {
        if let Some(pk) = override_pk {
            return Ok(pk.to_vec());
        }
        let mut stmt = conn
            .prepare(&format!("PRAGMA table_info({})", quoted(table)))
            .map_err(|e| format!("pragma pk {table}: {e}"))?;
        let mut rows: Vec<(i64, String)> = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(5)?, r.get::<_, String>(1)?)))
            .map_err(|e| format!("read pk {table}: {e}"))?
            .filter_map(|r| r.ok())
            .filter(|(ord, name)| *ord > 0 && !name.is_empty())
            .collect();
        rows.sort_by_key(|(ord, _)| *ord);
        let mut pk: Vec<String> = rows.into_iter().map(|(_, name)| name).collect();
        if pk.is_empty() {
            pk = spec_for(table)
                .map(|s| s.primary_key.iter().map(|c| c.to_string()).collect())
                .unwrap_or_else(|| vec!["id".to_string()]);
        }
        for c in &pk {
            check_ident(c, "primary key column")?;
        }
        Ok(pk)
    }

    fn pk_col_types(&self, table: &str) -> Result<HashMap<String, String>, String> {
        let mut stmt = self
            .conn
            .prepare(&format!("PRAGMA table_info({})", quoted(table)))
            .map_err(|e| format!("pragma coltype {table}: {e}"))?;
        let map: HashMap<String, String> = stmt
            .query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, String>(2)?)))
            .map_err(|e| format!("read coltype {table}: {e}"))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(map)
    }
}

impl MigrationStore for SqliteMigrationStore {
    fn get(&self, table: &str, pk_key: &str) -> Result<Option<BTreeMap<String, Value>>, String> {
        check_ident(table, "table")?;
        if !self.table_exists(table)? {
            return Err(format!("table '{table}' does not exist"));
        }
        let pk = Self::pk_on_conn(&self.conn, table, self.pk_overrides.get(table))?;
        let values = Self::parse_pk_values(pk_key);
        if values.len() != pk.len() {
            return Err(format!(
                "pk_key {pk_key} has {} values but table '{table}' has {} primary key columns",
                values.len(),
                pk.len()
            ));
        }
        let col_types = self.pk_col_types(table)?;
        let where_clause: Vec<String> = pk
            .iter()
            .enumerate()
            .map(|(i, col)| format!("{} = ?{}", quoted(col), i + 1))
            .collect();
        let where_clause = where_clause.join(" AND ");
        let sql = format!("SELECT * FROM {} WHERE {where_clause}", quoted(table));
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| format!("prepare get {table}: {e}"))?;
        let cols: Vec<String> = stmt
            .column_names()
            .iter()
            .map(|s| s.to_string())
            .collect();
        let params: Vec<SqlValue> = pk
            .iter()
            .zip(values.iter())
            .map(|(col, v)| {
                let t = col_types.get(col).cloned().unwrap_or_default();
                Self::bind_pk_value(v, &t)
            })
            .collect();
        let row = stmt
            .query_row(rusqlite::params_from_iter(params.iter()), |r| {
                let mut map = BTreeMap::new();
                for (idx, name) in cols.iter().enumerate() {
                    let v: SqlValue = r.get(idx)?;
                    map.insert(name.clone(), sql_to_json(v));
                }
                Ok(map)
            })
            .optional()
            .map_err(|e| format!("query get {table}: {e}"))?;
        Ok(row)
    }

    fn apply_batch(&mut self, writes: &[PlannedWrite]) -> Result<(), String> {
        if writes.is_empty() {
            return Ok(());
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| format!("begin immediate: {e}"))?;

        let result = (|| -> Result<(), String> {
            for write in writes {
                match write {
                    PlannedWrite::Insert { table, pk_key, row } => {
                        Self::apply_insert(&tx, table, pk_key, row, self.pk_overrides.get(table))?;
                    }
                    PlannedWrite::Update { table, pk_key, row } => {
                        Self::apply_upsert(&tx, table, pk_key, row, self.pk_overrides.get(table))?;
                    }
                    PlannedWrite::Delete { table, pk_key } => {
                        Self::apply_delete(&tx, table, pk_key, self.pk_overrides.get(table))?;
                    }
                }
            }
            Ok(())
        })();

        match result {
            Ok(()) => tx.commit().map_err(|e| format!("commit: {e}")),
            Err(e) => {
                // Transaction drop 自动 ROLLBACK；显式回滚一次保证状态明确。
                let _ = tx.rollback();
                Err(e)
            }
        }
    }
}

impl SqliteMigrationStore {
    fn resolve_write_columns(
        tx: &Connection,
        table: &str,
        row: &BTreeMap<String, Value>,
        pk: &[String],
    ) -> Result<(Vec<String>, Vec<SqlValue>), String> {
        let mut stmt = tx
            .prepare(&format!("PRAGMA table_info({})", quoted(table)))
            .map_err(|e| format!("pragma cols {table}: {e}"))?;
        let real_cols: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(1))
            .map_err(|e| format!("read cols {table}: {e}"))?
            .filter_map(|c| c.ok())
            .collect();
        let mut cols: Vec<String> = Vec::new();
        for col in &real_cols {
            if row.contains_key(col) || pk.contains(col) {
                cols.push(col.clone());
            }
        }
        let mut params: Vec<SqlValue> = Vec::with_capacity(cols.len());
        for col in &cols {
            let v = row.get(col).cloned().unwrap_or(Value::Null);
            params.push(json_to_sql(&v)?);
        }
        Ok((cols, params))
    }

    fn pk_params(
        tx: &Connection,
        table: &str,
        pk: &[String],
        pk_key: &str,
    ) -> Result<Vec<SqlValue>, String> {
        let values = Self::parse_pk_values(pk_key);
        if values.len() != pk.len() {
            return Err(format!(
                "pk_key {pk_key} length mismatch for table '{table}' primary key"
            ));
        }
        let mut stmt = tx
            .prepare(&format!("PRAGMA table_info({})", quoted(table)))
            .map_err(|e| format!("pragma coltype {table}: {e}"))?;
        let col_types: HashMap<String, String> = stmt
            .query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, String>(2)?)))
            .map_err(|e| format!("read coltype {table}: {e}"))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(pk
            .iter()
            .zip(values.iter())
            .map(|(col, v)| {
                let t = col_types.get(col).cloned().unwrap_or_default();
                Self::bind_pk_value(v, &t)
            })
            .collect())
    }

    fn apply_insert(
        tx: &Connection,
        table: &str,
        pk_key: &str,
        row: &BTreeMap<String, Value>,
        override_pk: Option<&Vec<String>>,
    ) -> Result<(), String> {
        check_ident(table, "table")?;
        let pk = Self::pk_on_conn(tx, table, override_pk)?;
        let (mut cols, mut params) = Self::resolve_write_columns(tx, table, row, &pk)?;
        // 行内缺主键列时，把 pk_key 值补写进主键列。
        let values = Self::parse_pk_values(pk_key);
        for (idx, col) in pk.iter().enumerate() {
            if !cols.contains(col) {
                cols.push(col.clone());
                let v = values.get(idx).cloned().unwrap_or(Value::Null);
                params.push(json_to_sql(&v)?);
            }
        }
        for c in &cols {
            check_ident(c, "column")?;
        }
        let col_sql: Vec<String> = cols.iter().map(|c| quoted(c)).collect();
        let placeholders: Vec<String> = (1..=cols.len()).map(|i| format!("?{i}")).collect();
        let sql = format!(
            "INSERT INTO {} ({}) VALUES ({})",
            quoted(table),
            col_sql.join(", "),
            placeholders.join(", ")
        );
        tx.execute(&sql, rusqlite::params_from_iter(params.iter()))
            .map_err(|e| format!("insert {table}: {e}"))?;
        Ok(())
    }

    fn apply_upsert(
        tx: &Connection,
        table: &str,
        pk_key: &str,
        row: &BTreeMap<String, Value>,
        override_pk: Option<&Vec<String>>,
    ) -> Result<(), String> {
        check_ident(table, "table")?;
        let pk = Self::pk_on_conn(tx, table, override_pk)?;
        let (mut cols, mut params) = Self::resolve_write_columns(tx, table, row, &pk)?;
        // 行内缺主键列时，把 pk_key 值补写进主键列（与 Insert 对齐）。
        let values = Self::parse_pk_values(pk_key);
        for (idx, col) in pk.iter().enumerate() {
            if !cols.contains(col) {
                cols.push(col.clone());
                let v = values.get(idx).cloned().unwrap_or(Value::Null);
                params.push(json_to_sql(&v)?);
            }
        }
        let update_cols: Vec<String> = cols.iter().filter(|c| !pk.contains(c)).cloned().collect();
        for c in &cols {
            check_ident(c, "column")?;
        }
        let col_sql: Vec<String> = cols.iter().map(|c| quoted(c)).collect();
        let placeholders: Vec<String> = (1..=cols.len()).map(|i| format!("?{i}")).collect();
        let pk_target: Vec<String> = pk.iter().map(|c| quoted(c)).collect();
        let conflict_action = if update_cols.is_empty() {
            "DO NOTHING".to_string()
        } else {
            let set_clause: String = update_cols
                .iter()
                .map(|c| format!("{} = excluded.{}", quoted(c), quoted(c)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("DO UPDATE SET {set_clause}")
        };
        let sql = format!(
            "INSERT INTO {} ({}) VALUES ({}) ON CONFLICT ({}) {}",
            quoted(table),
            col_sql.join(", "),
            placeholders.join(", "),
            pk_target.join(", "),
            conflict_action
        );
        tx.execute(&sql, rusqlite::params_from_iter(params.iter()))
            .map_err(|e| format!("upsert {table}: {e}"))?;
        Ok(())
    }

    fn apply_delete(
        tx: &Connection,
        table: &str,
        pk_key: &str,
        override_pk: Option<&Vec<String>>,
    ) -> Result<(), String> {
        check_ident(table, "table")?;
        let pk = Self::pk_on_conn(tx, table, override_pk)?;
        let params = Self::pk_params(tx, table, &pk, pk_key)?;
        let where_clause: Vec<String> = pk
            .iter()
            .enumerate()
            .map(|(i, col)| format!("{} = ?{}", quoted(col), i + 1))
            .collect();
        let where_clause = where_clause.join(" AND ");
        let sql = format!("DELETE FROM {} WHERE {where_clause}", quoted(table));
        tx.execute(&sql, rusqlite::params_from_iter(params.iter()))
            .map_err(|e| format!("delete {table}: {e}"))?;
        Ok(())
    }
}

/// 便捷种子：按 `Insert` 语义把一批行写入指定表（单事务，测试/预览用）。
pub fn seed_rows(
    store: &mut SqliteMigrationStore,
    table: &str,
    rows: &[BTreeMap<String, Value>],
) -> Result<(), String> {
    let writes: Vec<PlannedWrite> = rows
        .iter()
        .map(|row| PlannedWrite::Insert {
            table: table.to_string(),
            pk_key: pk_key_for_row(table, row),
            row: row.clone(),
        })
        .collect();
    store.apply_batch(&writes)
}

fn pk_key_for_row(table: &str, row: &BTreeMap<String, Value>) -> String {
    let cols = spec_for(table).map(|s| s.primary_key).unwrap_or(&["id"]);
    super::hash::pk_key(cols, row)
}

#[cfg(test)]
mod store_tests {
    use super::*;

    #[test]
    fn ident_validation_rejects_injection() {
        assert!(is_ident("settings"));
        assert!(is_ident("_private"));
        assert!(is_ident("col1"));
        assert!(!is_ident("a; DROP TABLE x"));
        assert!(!is_ident("\"quote\""));
        assert!(!is_ident(""));
    }

    #[test]
    fn json_value_normalization_roundtrip() {
        assert_eq!(sql_to_json(json_to_sql(&Value::Null).unwrap()), Value::Null);
        assert_eq!(
            sql_to_json(json_to_sql(&Value::Bool(true)).unwrap()),
            Value::from(1)
        );
        assert_eq!(
            sql_to_json(json_to_sql(&Value::from(42)).unwrap()),
            Value::from(42)
        );
        assert_eq!(
            sql_to_json(json_to_sql(&Value::from(1.5)).unwrap()),
            Value::from(1.5)
        );
        assert_eq!(
            sql_to_json(json_to_sql(&Value::String("中文".into())).unwrap()),
            Value::String("中文".into())
        );
    }
}
