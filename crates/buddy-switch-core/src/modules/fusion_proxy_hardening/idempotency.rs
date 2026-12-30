//! Idempotency-Key 维度的请求幂等扣费与结果重放台账（CC-PRX-43 幂等去重键的请求级尾款）。
//!
//! 边界诚实说明：`CC-PRX-43` 的 `request_id` 语义去重、会话先导行替换与
//! `<id>:collision:<sha256>` 碰撞回退已由主 Agent 的 `fusion_ledger_honesty` 完整实现并测绿，
//! 本模块**不重复实现**撞键入库。这里只覆盖另一维度：调用方携带的 `Idempotency-Key`
//! （及 `X-Idempotency-Key`）请求级幂等——
//! 1. 首次执行：扣费/记账并落库结果摘要与金额；
//! 2. 同键同请求体重放：直接返回缓存结果，**不二次扣费**；
//! 3. 同键但请求体/方法/路径指纹不同：返回 409 冲突，不扣第二次费；
//! 4. 超过 TTL 的记录视为过期，按新请求处理。
//!
//! 台账用 rusqlite 持久化（`:memory:` 或临时文件重开均可），跨重启仍不重复扣费。
//! 临界区内完成「查-占位-持久化」，charge 闭包不回调本台账，避免同锁重入死锁。

use std::sync::Mutex;

use rusqlite::Connection;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// 幂等记录存活窗口：24 小时（保守默认；上游未给固定常量，宿主可按策略覆盖）。
pub const IDEMPOTENCY_TTL_SECS: i64 = 24 * 60 * 60;

/// 幂等台账记录。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdemRecord {
    pub key: String,
    pub payload_hash: String,
    pub method: String,
    pub target_path: String,
    pub status: u16,
    pub result_json: String,
    pub amount: i64,
    pub created_at: i64,
    pub expires_at: i64,
}

/// 一次 `execute` 的判定结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdemOutcome {
    /// 首次执行：已扣费并落库。
    First(IdemRecord),
    /// 同键同体重放：返回缓存结果，未扣费。
    Replay(IdemRecord),
    /// 同键不同体：冲突（409），未扣费。
    Conflict(IdemRecord),
    /// 未提供幂等键：直接执行扣费，不落台账。
    NoKeyBilled {
        amount: i64,
        result_json: String,
        status: u16,
    },
}

/// 扣费闭包返回：金额、结果摘要 JSON、上游状态码。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChargeOutcome {
    pub amount: i64,
    pub result_json: String,
    pub status: u16,
}

/// 台账内部错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdemError {
    Sqlite(String),
}

impl std::fmt::Display for IdemError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            IdemError::Sqlite(m) => write!(f, "sqlite error: {m}"),
        }
    }
}

impl std::error::Error for IdemError {}

impl From<rusqlite::Error> for IdemError {
    fn from(e: rusqlite::Error) -> Self {
        IdemError::Sqlite(e.to_string())
    }
}

fn sha256_hex(data: &[u8]) -> String {
    let sum = Sha256::digest(data);
    let mut s = String::with_capacity(64);
    for b in sum {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// 请求体指纹：`method|target_path|payload_json` 的 SHA-256（同键不同体判冲突依据）。
pub fn payload_fingerprint(method: &str, target_path: &str, payload_json: &str) -> String {
    sha256_hex(format!("{method}|{target_path}|{payload_json}").as_bytes())
}

/// 从请求头表提取规范化幂等键（`Idempotency-Key` 优先，其次 `X-Idempotency-Key`）。
pub fn extract_idempotency_key(headers: &[(&str, &str)]) -> Option<String> {
    let mut key: Option<String> = None;
    for (name, value) in headers {
        let n = name.to_ascii_lowercase();
        if n == "idempotency-key" || n == "x-idempotency-key" {
            let v = value.trim().to_string();
            if !v.is_empty() {
                key = Some(v);
                if n == "idempotency-key" {
                    break;
                }
            }
        }
    }
    key
}

/// 幂等台账（rusqlite 持久化）。
pub struct IdempotencyLedger {
    conn: Mutex<Connection>,
}

impl IdempotencyLedger {
    /// 打开台账。`Some(path)` 落文件（可跨重启），`None` 为内存库。
    pub fn open(path: Option<&str>) -> Result<Self, IdemError> {
        let conn = match path {
            Some(p) => Connection::open(p)?,
            None => Connection::open_in_memory()?,
        };
        Self::init(conn)
    }

    /// 内存台账（测试夹具）。
    pub fn open_in_memory() -> Result<Self, IdemError> {
        Self::open(None)
    }

    fn init(conn: Connection) -> Result<Self, IdemError> {
        conn.execute(
            "CREATE TABLE IF NOT EXISTS idempotency_records (
                key TEXT PRIMARY KEY,
                payload_hash TEXT NOT NULL,
                method TEXT NOT NULL,
                target_path TEXT NOT NULL,
                status INTEGER NOT NULL,
                result_json TEXT NOT NULL,
                amount INTEGER NOT NULL,
                state TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                expires_at INTEGER NOT NULL
            )",
            [],
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn load(conn: &Connection, key: &str) -> rusqlite::Result<Option<IdemRecord>> {
        let mut stmt = conn.prepare(
            "SELECT key, payload_hash, method, target_path, status, result_json, amount,
                    created_at, expires_at
             FROM idempotency_records WHERE key = ?1",
        )?;
        let row = stmt.query_row([key], |r| {
            Ok(IdemRecord {
                key: r.get(0)?,
                payload_hash: r.get(1)?,
                method: r.get(2)?,
                target_path: r.get(3)?,
                status: r.get(4)?,
                result_json: r.get(5)?,
                amount: r.get(6)?,
                created_at: r.get(7)?,
                expires_at: r.get(8)?,
            })
        });
    match row {
        Ok(rec) => Ok(Some(rec)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e),
    }
}

    /// 执行一次请求：按幂等语义决定扣费/重放/冲突。
    ///
    /// `charge` 闭包只在首次（或过期重算）时调用；闭包内不得回调本台账的方法，
    /// 临界区不跨方法重入锁。
    pub fn execute<F>(
        &self,
        key: Option<&str>,
        method: &str,
        target_path: &str,
        payload_json: &str,
        now: i64,
        ttl_secs: i64,
        charge: F,
    ) -> Result<IdemOutcome, IdemError>
    where
        F: FnOnce() -> ChargeOutcome,
    {
        let key = key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
    let Some(key) = key else {
            let outcome = charge();
            return Ok(IdemOutcome::NoKeyBilled {
                amount: outcome.amount,
                result_json: outcome.result_json,
                status: outcome.status,
            });
        };

    let fingerprint = payload_fingerprint(method, target_path, payload_json);
    let conn = self.conn.lock().map_err(|e| IdemError::Sqlite(e.to_string()))?;

    if let Some(existing) = Self::load(&conn, &key)? {
        if now < existing.expires_at {
            if existing.payload_hash == fingerprint
                && existing.method == method
                && existing.target_path == target_path
            {
                return Ok(IdemOutcome::Replay(existing));
            }
            return Ok(IdemOutcome::Conflict(existing));
        }
        // 过期记录：落到下面重新计费并覆盖。
    }

    let outcome = charge();
    let expires_at = now.saturating_add(ttl_secs);
    conn.execute(
        "INSERT INTO idempotency_records
            (key, payload_hash, method, target_path, status, result_json, amount, state, created_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'done', ?8, ?9)
         ON CONFLICT(key) DO UPDATE SET
            payload_hash = excluded.payload_hash,
            method = excluded.method,
            target_path = excluded.target_path,
            status = excluded.status,
            result_json = excluded.result_json,
            amount = excluded.amount,
            state = 'done',
            created_at = excluded.created_at,
            expires_at = excluded.expires_at",
        rusqlite::params![
            key,
            fingerprint,
            method,
            target_path,
            outcome.status as i64,
            outcome.result_json,
            outcome.amount,
            now,
            expires_at
        ],
    )?;

    let record = IdemRecord {
        key,
        payload_hash: fingerprint,
        method: method.to_string(),
        target_path: target_path.to_string(),
        status: outcome.status,
        result_json: outcome.result_json,
        amount: outcome.amount,
        created_at: now,
        expires_at,
    };
    Ok(IdemOutcome::First(record))
    }

    /// 台账记录条数（测试/观测用）。
    pub fn record_count(&self) -> Result<usize, IdemError> {
        let conn = self.conn.lock().map_err(|e| IdemError::Sqlite(e.to_string()))?;
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM idempotency_records", [], |r| r.get(0))?;
        Ok(n as usize)
    }

    /// 读取指定键的记录（测试/观测用）。
    pub fn get(&self, key: &str) -> Result<Option<IdemRecord>, IdemError> {
        let conn = self.conn.lock().map_err(|e| IdemError::Sqlite(e.to_string()))?;
        Ok(Self::load(&conn, key)?)
    }

    /// 清理过期记录。
    pub fn prune_expired(&self, now: i64) -> Result<usize, IdemError> {
        let conn = self.conn.lock().map_err(|e| IdemError::Sqlite(e.to_string()))?;
        let n = conn.execute("DELETE FROM idempotency_records WHERE expires_at <= ?1", [now])?;
        Ok(n)
    }
}

/// 结果摘要 JSON 的便捷构造（宿主记账时填模型/用量/金额等字段）。
pub fn summarize_result(model: &str, usage_input: i64, usage_output: i64, amount: i64) -> Value {
    serde_json::json!({
        "model": model,
        "usage": { "input": usage_input, "output": usage_output },
        "amount": amount,
    })
}
