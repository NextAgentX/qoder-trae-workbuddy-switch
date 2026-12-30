//! SQLite 表结构与底层写入/账本/游标日志持久化（`request_ledger`、`deleted_rows`、`usage_meta`、
//! `proxy_request_logs`、`detached_usage_facts`）。
//!
//! - `request_ledger`：网关（`origin="gateway"` / `source=""`）、会话文件（`origin="session"` /
//!   `source="log"`）、外部上报（`origin="reported"` / `source="reported"`）、远端同步（`origin="remote"`）
//!   统一账本；`id` 为 `u_<20hex>`（由记录不可修字段生成的 SHA-256 前 10 字节 hex，绝不含 token/model/价格），
//!   `seq` 随变化递增，`ver_hash` 未变时幂等重扫不推高 `seq`。
//! - `deleted_rows`：删除墓碑 `{id, seq}`，默认保留 30 天（`FEED_KEEP_SECS`），清理墓碑时推进 `floor`，
//!   早于 `floor` 的游标拒绝为 `410 cursor_expired`。
//! - `proxy_request_logs`：`CC-PRX-43` 精确移植 cc-switch `logger.rs` 的 `request_id` 语义去重、
//!   `session_log`/`agy_session` 先导占位行替换、`agy` 非计费流补充诊断、`<id>:collision:<sha256>` 碰撞回退
//!   以及回退键真 SHA 冲突拒写。

use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

use super::api::UsageRow;
use super::ingest::ReportedRecord;
use super::{random_hex, sha256_hex, LedgerError};

pub const FEED_KEEP_SECS: i64 = 30 * 24 * 3600;

pub fn create_core_tables(conn: &Connection) -> Result<(), LedgerError> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
        PRAGMA foreign_keys = ON;
        PRAGMA busy_timeout = 10000;
        CREATE TABLE IF NOT EXISTS usage_meta (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS request_ledger (
            id TEXT PRIMARY KEY,
            seq INTEGER NOT NULL,
            source TEXT NOT NULL DEFAULT '',
            origin TEXT NOT NULL DEFAULT '',
            t_ns INTEGER NOT NULL,
            client TEXT NOT NULL DEFAULT '',
            agent TEXT NOT NULL DEFAULT '',
            provider TEXT NOT NULL DEFAULT '',
            model TEXT NOT NULL DEFAULT '',
            req TEXT NOT NULL DEFAULT '',
            served TEXT NOT NULL DEFAULT '',
            upstream TEXT NOT NULL DEFAULT '',
            host TEXT NOT NULL DEFAULT '',
            session TEXT NOT NULL DEFAULT '',
            subagent TEXT NOT NULL DEFAULT '',
            request_id TEXT NOT NULL DEFAULT '',
            original_request_id TEXT NOT NULL DEFAULT '',
            response_id TEXT NOT NULL DEFAULT '',
            msg TEXT NOT NULL DEFAULT '',
            client_response_id TEXT NOT NULL DEFAULT '',
            endpoint TEXT NOT NULL DEFAULT '',
            operation TEXT NOT NULL DEFAULT '',
            kind TEXT NOT NULL DEFAULT '',
            purpose TEXT NOT NULL DEFAULT '',
            effort TEXT NOT NULL DEFAULT '',
            account TEXT NOT NULL DEFAULT '',
            provider_account TEXT NOT NULL DEFAULT '',
            caller_key_id TEXT NOT NULL DEFAULT '',
            caller_key_name TEXT NOT NULL DEFAULT '',
            computer TEXT NOT NULL DEFAULT '',
            via_label TEXT NOT NULL DEFAULT '',
            route_id INTEGER NOT NULL DEFAULT 0,
            status INTEGER NOT NULL DEFAULT 0,
            err TEXT NOT NULL DEFAULT '',
            err_type TEXT NOT NULL DEFAULT '',
            input INTEGER NOT NULL DEFAULT 0,
            output INTEGER NOT NULL DEFAULT 0,
            cache_read INTEGER NOT NULL DEFAULT 0,
            cache_write INTEGER NOT NULL DEFAULT 0,
            cache_write_1h INTEGER NOT NULL DEFAULT 0,
            cache_unknown INTEGER NOT NULL DEFAULT 0,
            reasoning INTEGER NOT NULL DEFAULT 0,
            ms INTEGER NOT NULL DEFAULT 0,
            ttft_ms INTEGER NOT NULL DEFAULT 0,
            first_text_ms INTEGER NOT NULL DEFAULT 0,
            flow_ms INTEGER NOT NULL DEFAULT 0,
            tries INTEGER NOT NULL DEFAULT 1,
            handed_on INTEGER NOT NULL DEFAULT 0,
            cost_usd REAL NOT NULL DEFAULT 0,
            priced INTEGER NOT NULL DEFAULT 1,
            rejected INTEGER NOT NULL DEFAULT 0,
            probe INTEGER NOT NULL DEFAULT 0,
            session_file TEXT NOT NULL DEFAULT '',
            session_line INTEGER NOT NULL DEFAULT 0,
            ver_hash TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_ledger_seq ON request_ledger (seq);
        CREATE INDEX IF NOT EXISTS idx_ledger_time ON request_ledger (t_ns);
        CREATE INDEX IF NOT EXISTS idx_ledger_session_file ON request_ledger (session_file);
        CREATE INDEX IF NOT EXISTS idx_ledger_caller_key ON request_ledger (caller_key_id);
        CREATE INDEX IF NOT EXISTS idx_ledger_request_id ON request_ledger (original_request_id);

        CREATE TABLE IF NOT EXISTS deleted_rows (
            id TEXT PRIMARY KEY,
            seq INTEGER NOT NULL,
            gone_at_unix INTEGER NOT NULL,
            caller_key_id TEXT NOT NULL DEFAULT '',
            agent TEXT NOT NULL DEFAULT '',
            provider TEXT NOT NULL DEFAULT '',
            model TEXT NOT NULL DEFAULT '',
            account TEXT NOT NULL DEFAULT '',
            via TEXT NOT NULL DEFAULT ''
        );
        CREATE INDEX IF NOT EXISTS idx_deleted_seq ON deleted_rows (seq);

        CREATE TABLE IF NOT EXISTS detached_usage_facts (
            row_id INTEGER PRIMARY KEY AUTOINCREMENT,
            kept_key_hex TEXT NOT NULL,
            trash TEXT NOT NULL DEFAULT '',
            agent TEXT NOT NULL,
            month TEXT NOT NULL,
            session TEXT NOT NULL,
            t_ns INTEGER NOT NULL,
            call_json TEXT NOT NULL,
            input INTEGER NOT NULL,
            output INTEGER NOT NULL,
            cache_read INTEGER NOT NULL,
            cache_write INTEGER NOT NULL,
            reasoning INTEGER NOT NULL,
            cost_usd REAL NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_detached_kept_key ON detached_usage_facts (kept_key_hex);
        CREATE INDEX IF NOT EXISTS idx_detached_trash ON detached_usage_facts (trash);
        CREATE INDEX IF NOT EXISTS idx_detached_agent_month ON detached_usage_facts (agent, month);

        CREATE TABLE IF NOT EXISTS proxy_request_logs (
            request_id TEXT PRIMARY KEY,
            data_source TEXT,
            app_type TEXT NOT NULL,
            provider_id TEXT NOT NULL,
            model TEXT NOT NULL,
            input_token_semantics INTEGER NOT NULL,
            input_tokens INTEGER NOT NULL,
            output_tokens INTEGER NOT NULL,
            cache_read_tokens INTEGER NOT NULL,
            cache_creation_tokens INTEGER NOT NULL,
            status_code INTEGER NOT NULL,
            latency_ms INTEGER NOT NULL DEFAULT 0,
            first_token_ms INTEGER,
            error_message TEXT
        );
        ",
    )?;
    Ok(())
}

pub fn init_meta_defaults(conn: &Connection) -> Result<(), LedgerError> {
    if meta_get(conn, "epoch").is_none() {
        meta_set(conn, "epoch", &random_hex(16))?;
    }
    if meta_get(conn, "seq").is_none() {
        meta_set(conn, "seq", "0")?;
    }
    if meta_get(conn, "floor").is_none() {
        meta_set(conn, "floor", "0")?;
    }
    Ok(())
}

pub fn meta_get(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row(
        "SELECT value FROM usage_meta WHERE key = ?1",
        params![key],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

pub fn meta_set(conn: &Connection, key: &str, value: &str) -> Result<(), LedgerError> {
    conn.execute(
        "INSERT INTO usage_meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn current_seq(conn: &Connection) -> i64 {
    meta_get(conn, "seq")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0)
}

pub fn current_floor(conn: &Connection) -> i64 {
    meta_get(conn, "floor")
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(0)
}

pub fn current_epoch(conn: &Connection) -> String {
    meta_get(conn, "epoch").unwrap_or_else(|| "unknown".to_string())
}

pub fn alloc_seq(conn: &Connection) -> Result<i64, LedgerError> {
    let next = current_seq(conn) + 1;
    meta_set(conn, "seq", &next.to_string())?;
    Ok(next)
}

pub fn reset_feed_journal(conn: &Connection) -> Result<(), LedgerError> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM deleted_rows", [])?;
    meta_set(&tx, "epoch", &random_hex(16))?;
    meta_set(&tx, "seq", "0")?;
    meta_set(&tx, "floor", "0")?;
    tx.commit()?;
    Ok(())
}

pub fn prune_tombstones(conn: &Connection, now_unix: i64) -> Result<usize, LedgerError> {
    let cut = now_unix - FEED_KEEP_SECS;
    let mut stmt = conn.prepare("SELECT MAX(seq) FROM deleted_rows WHERE gone_at_unix < ?1")?;
    let max_gone: Option<i64> = stmt.query_row(params![cut], |r| r.get(0)).unwrap_or(None);
    let removed = conn.execute(
        "DELETE FROM deleted_rows WHERE gone_at_unix < ?1",
        params![cut],
    )?;
    if let Some(ms) = max_gone {
        let floor = current_floor(conn).max(ms);
        meta_set(conn, "floor", &floor.to_string())?;
    }
    Ok(removed)
}

// ---------------------------------------------------------------------------
// CC-PRX-43：cc-switch `UsageSemantic` 与 `UsageLogger` 语义去重/碰撞回退
// ---------------------------------------------------------------------------

/// cc-switch `src-tauri/src/proxy/usage/logger.rs:31-41` `UsageSemantic` 精确字段与类型。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageSemantic {
    pub app_type: String,
    pub provider_id: String,
    pub model: String,
    pub input_token_semantics: i64,
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub cache_read_tokens: u32,
    pub cache_creation_tokens: u32,
    pub status_code: u16,
}

impl UsageSemantic {
    /// 上游 `sha256()`：对 9 元组 `serde_json::to_vec` 后 SHA-256 小写 hex。
    pub fn sha256(&self) -> String {
        let encoded = serde_json::to_vec(&(
            &self.app_type,
            &self.provider_id,
            &self.model,
            self.input_token_semantics,
            self.input_tokens,
            self.output_tokens,
            self.cache_read_tokens,
            self.cache_creation_tokens,
            self.status_code,
        ))
        .unwrap_or_default();
        sha256_hex(&encoded)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProxyLogInput {
    pub request_id: String,
    pub data_source: String,
    pub semantic: UsageSemantic,
    pub is_streaming: bool,
    pub latency_ms: i64,
    pub first_token_ms: Option<i64>,
    pub error_message: Option<String>,
    pub cost_usd: f64,
    pub caller_key_id: String,
    pub session: String,
    pub route_id: i64,
}

impl Default for ProxyLogInput {
    fn default() -> Self {
        Self {
            request_id: String::new(),
            data_source: "proxy".to_string(),
            semantic: UsageSemantic {
                app_type: "claude".to_string(),
                provider_id: "p".to_string(),
                model: "m".to_string(),
                input_token_semantics: 1,
                input_tokens: 0,
                output_tokens: 0,
                cache_read_tokens: 0,
                cache_creation_tokens: 0,
                status_code: 200,
            },
            is_streaming: false,
            latency_ms: 0,
            first_token_ms: None,
            error_message: None,
            cost_usd: 0.0,
            caller_key_id: String::new(),
            session: String::new(),
            route_id: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ProxyLogOutcome {
    pub request_id: String,
    pub inserted: bool,
    pub deduped: bool,
    pub replaced_session: bool,
    pub collision: bool,
    pub enriched: bool,
}

fn load_existing_semantic(
    conn: &Connection,
    request_id: &str,
) -> Result<Option<(Option<String>, UsageSemantic)>, LedgerError> {
    conn.query_row(
        "SELECT data_source, app_type, provider_id, model, input_token_semantics,
                input_tokens, output_tokens, cache_read_tokens, cache_creation_tokens, status_code
         FROM proxy_request_logs WHERE request_id = ?1",
        params![request_id],
        |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                UsageSemantic {
                    app_type: row.get(1)?,
                    provider_id: row.get(2)?,
                    model: row.get(3)?,
                    input_token_semantics: row.get(4)?,
                    input_tokens: row.get::<_, i64>(5)? as u32,
                    output_tokens: row.get::<_, i64>(6)? as u32,
                    cache_read_tokens: row.get::<_, i64>(7)? as u32,
                    cache_creation_tokens: row.get::<_, i64>(8)? as u32,
                    status_code: row.get::<_, i64>(9)? as u16,
                },
            ))
        },
    )
    .optional()
    .map_err(|e| LedgerError::Sqlite(format!("查询 usage request_id 失败: {e}")))
}

/// 记录代理请求（对齐 cc-switch `log_request`）并把生效的代理行镜像进 `request_ledger`。
pub fn log_proxy_request(
    conn: &Connection,
    log: &ProxyLogInput,
    now_unix_ms: i64,
) -> Result<ProxyLogOutcome, LedgerError> {
    if log.request_id.is_empty() {
        return Err(LedgerError::InvalidArgument(
            "proxy log request_id must not be empty".to_string(),
        ));
    }
    let tx = conn.unchecked_transaction()?;
    let input_token_semantics = log.semantic.input_token_semantics;
    let existing = load_existing_semantic(&tx, &log.request_id)?;

    // cc-switch agy 分支：先导会话计数比流回调先到，代理回调没有计费 token 时只补诊断，不把真实计数清零
    if log.semantic.app_type == "agy"
        && log.is_streaming
        && log.semantic.input_tokens == 0
        && log.semantic.output_tokens == 0
        && log.semantic.cache_read_tokens == 0
        && log.semantic.cache_creation_tokens == 0
    {
        if let Some((Some(src), _)) = &existing {
            if src == "agy_session" {
                tx.execute(
                    "UPDATE proxy_request_logs SET provider_id=?2, latency_ms=?3,
                        first_token_ms=COALESCE(?4, first_token_ms), status_code=?5,
                        error_message=?6 WHERE request_id=?1 AND data_source='agy_session'",
                    params![
                        log.request_id,
                        log.semantic.provider_id,
                        log.latency_ms,
                        log.first_token_ms,
                        i64::from(log.semantic.status_code),
                        log.error_message
                    ],
                )?;
                tx.commit()?;
                return Ok(ProxyLogOutcome {
                    request_id: log.request_id.clone(),
                    inserted: false,
                    deduped: false,
                    replaced_session: false,
                    collision: false,
                    enriched: true,
                });
            }
        }
    }

    let (resolved_id, replace_session_log, collision, dedup) = match &existing {
        None => (log.request_id.clone(), false, false, false),
        Some((data_source, _)) if matches!(data_source.as_deref(), Some("session_log" | "agy_session")) => {
            (log.request_id.clone(), true, false, false)
        }
        Some((data_source, sem))
            if data_source.as_deref().unwrap_or("proxy") == "proxy" && *sem == log.semantic =>
        {
            (log.request_id.clone(), false, false, true)
        }
        Some(_) => {
            let fallback = format!("{}:collision:{}", log.request_id, log.semantic.sha256());
            match load_existing_semantic(&tx, &fallback)? {
                Some((ds, sem)) => {
                    if ds.as_deref().unwrap_or("proxy") == "proxy" && sem == log.semantic {
                        (fallback, false, true, true)
                    } else {
                        return Err(LedgerError::CollisionConflict(format!(
                            "usage collision fallback 主键发生 SHA-256 冲突: {fallback}"
                        )));
                    }
                }
                None => (fallback, false, true, false),
            }
        }
    };

    if dedup {
        return Ok(ProxyLogOutcome {
            request_id: resolved_id,
            inserted: false,
            deduped: true,
            replaced_session: false,
            collision,
            enriched: false,
        });
    }

    if replace_session_log {
        tx.execute(
            "DELETE FROM proxy_request_logs WHERE request_id = ?1",
            params![resolved_id],
        )?;
    }
    tx.execute(
        "INSERT INTO proxy_request_logs (
            request_id, data_source, app_type, provider_id, model, input_token_semantics,
            input_tokens, output_tokens, cache_read_tokens, cache_creation_tokens,
            status_code, latency_ms, first_token_ms, error_message
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            resolved_id,
            "proxy",
            log.semantic.app_type,
            log.semantic.provider_id,
            log.semantic.model,
            input_token_semantics,
            i64::from(log.semantic.input_tokens),
            i64::from(log.semantic.output_tokens),
            i64::from(log.semantic.cache_read_tokens),
            i64::from(log.semantic.cache_creation_tokens),
            i64::from(log.semantic.status_code),
            log.latency_ms,
            log.first_token_ms,
            log.error_message
        ],
    )?;

    // 镜像进统一账本：同 resolved_id 更新原网关行（幂等，token 变化才推 seq）
    let id = format!("u_{}", &sha256_hex(format!("proxy:{}", resolved_id).as_bytes())[..20]);
    let t_ns = now_unix_ms.saturating_mul(1_000_000);
    let row = UsageRow {
        id: id.clone(),
        seq: 0,
        source: String::new(),
        origin: "gateway".to_string(),
        t_ns,
        client: String::new(),
        agent: log.semantic.app_type.clone(),
        provider: log.semantic.provider_id.clone(),
        model: log.semantic.model.clone(),
        req: log.semantic.model.clone(),
        served: log.semantic.model.clone(),
        upstream: String::new(),
        host: String::new(),
        session: log.session.clone(),
        subagent: String::new(),
        request_id: resolved_id.clone(),
        original_request_id: log.request_id.clone(),
        response_id: String::new(),
        msg: String::new(),
        client_response_id: String::new(),
        endpoint: String::new(),
        operation: String::new(),
        kind: String::new(),
        purpose: String::new(),
        effort: String::new(),
        account: String::new(),
        provider_account: String::new(),
        caller_key_id: log.caller_key_id.clone(),
        caller_key_name: String::new(),
        computer: String::new(),
        via_label: String::new(),
        route_id: log.route_id,
        status: i64::from(log.semantic.status_code),
        err: log.error_message.clone().unwrap_or_default(),
        err_type: String::new(),
        input: i64::from(log.semantic.input_tokens),
        output: i64::from(log.semantic.output_tokens),
        cache_read: i64::from(log.semantic.cache_read_tokens),
        cache_write: i64::from(log.semantic.cache_creation_tokens),
        cache_write_1h: 0,
        cache_unknown: 0,
        reasoning: 0,
        ms: log.latency_ms,
        ttft_ms: log.first_token_ms.unwrap_or(0),
        first_text_ms: 0,
        flow_ms: 0,
        tries: 1,
        handed_on: false,
        cost_usd: log.cost_usd,
        priced: true,
        rejected: false,
        probe: false,
        session_file: String::new(),
        session_line: 0,
        ver_hash: String::new(),
    };
    upsert_usage_row(&tx, &row, now_unix_ms)?;

    tx.commit()?;
    Ok(ProxyLogOutcome {
        request_id: resolved_id,
        inserted: true,
        deduped: false,
        replaced_session: replace_session_log,
        collision,
        enriched: false,
    })
}

// ---------------------------------------------------------------------------
// 统一账本 `request_ledger` 读写与墓碑
// ---------------------------------------------------------------------------

/// 上游 `feedVersion`：行数值与结果字段的哈希（token/状态/错误/模型/供应商/Key/延迟/重试等）；
/// 明确**不含目录价格 `cost_usd`**——上游注释：价格目录更新不能重推整张账本（OwnCost 才进版本）。
pub fn feed_version_hash(r: &UsageRow) -> String {
    let fields: Vec<String> = vec![
        r.input.to_string(),
        r.output.to_string(),
        r.cache_read.to_string(),
        r.cache_write.to_string(),
        r.cache_write_1h.to_string(),
        r.reasoning.to_string(),
        r.status.to_string(),
        r.err.clone(),
        r.err_type.clone(),
        r.model.clone(),
        r.served.clone(),
        r.req.clone(),
        r.provider.clone(),
        if r.provider_account.is_empty() { r.account.clone() } else { r.provider_account.clone() },
        r.agent.clone(),
        r.source.clone(),
        r.caller_key_id.clone(),
        r.ms.to_string(),
        r.ttft_ms.to_string(),
        r.tries.to_string(),
        r.handed_on.to_string(),
        r.rejected.to_string(),
        r.effort.clone(),
        r.kind.clone(),
    ];
    let raw = fields.join("\x00");
    sha256_hex(raw.as_bytes())
}

/// 会话文件来源的稳定 `feedKey`（上游 `feedKey` 的 `r.Source == "log"` 分支逐字段 NUL 拼接）。
pub fn session_feed_key(
    client_or_agent: &str,
    t_ns: i64,
    session: &str,
    subagent: &str,
    request_id: &str,
    response_id: &str,
    msg_id: &str,
) -> String {
    format!(
        "n\0{}\0{}\0{}\0{}\0{}\0{}\0{}\0",
        client_or_agent, t_ns, session, subagent, request_id, response_id, msg_id
    )
}

pub fn session_feed_id(feed_key: &str, again: usize) -> String {
    let key = if again > 0 {
        format!("{feed_key}\u{1}{again}")
    } else {
        feed_key.to_string()
    };
    format!("u_{}", &sha256_hex(key.as_bytes())[..20])
}

pub fn upsert_usage_row(conn: &Connection, r: &UsageRow, _now_unix_ms: i64) -> Result<i64, LedgerError> {
    // 恢复回来的行已重新成为当前行，`deleted` 只列当前不存在的 id，清掉旧墓碑
    conn.execute("DELETE FROM deleted_rows WHERE id = ?1", params![r.id])?;
    let ver = feed_version_hash(r);
    let existing: Option<(i64, String)> = conn
        .query_row(
            "SELECT seq, ver_hash FROM request_ledger WHERE id = ?1",
            params![r.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;

    let seq = match existing {
        Some((old_seq, old_ver)) if old_ver == ver => {
            // 非数值元数据（如展示标签）可就地更新而不扰动增量游标
            conn.execute(
                "UPDATE request_ledger SET caller_key_name=?2, computer=?3, session_file=?4, session_line=?5 WHERE id=?1",
                params![r.id, r.caller_key_name, r.computer, r.session_file, r.session_line],
            )?;
            old_seq
        }
        Some((_, _)) => {
            let s = alloc_seq(conn)?;
            conn.execute(
                "UPDATE request_ledger SET
                    seq=?2, source=?3, origin=?4, t_ns=?5, client=?6, agent=?7, provider=?8, model=?9,
                    req=?10, served=?11, upstream=?12, host=?13, session=?14, subagent=?15,
                    request_id=?16, original_request_id=?17, response_id=?18, msg=?19,
                    client_response_id=?20, endpoint=?21, operation=?22, kind=?23, purpose=?24,
                    effort=?25, account=?26, provider_account=?27, caller_key_id=?28, caller_key_name=?29,
                    computer=?30, via_label=?31, route_id=?32, status=?33, err=?34, err_type=?35,
                    input=?36, output=?37, cache_read=?38, cache_write=?39, cache_write_1h=?40,
                    cache_unknown=?41, reasoning=?42, ms=?43, ttft_ms=?44, first_text_ms=?45,
                    flow_ms=?46, tries=?47, handed_on=?48, cost_usd=?49, priced=?50, rejected=?51,
                    probe=?52, session_file=?53, session_line=?54, ver_hash=?55
                 WHERE id=?1",
                params![
                    r.id, s, r.source, r.origin, r.t_ns, r.client, r.agent, r.provider, r.model,
                    r.req, r.served, r.upstream, r.host, r.session, r.subagent, r.request_id,
                    r.original_request_id, r.response_id, r.msg, r.client_response_id, r.endpoint,
                    r.operation, r.kind, r.purpose, r.effort, r.account, r.provider_account,
                    r.caller_key_id, r.caller_key_name, r.computer, r.via_label, r.route_id, r.status,
                    r.err, r.err_type, r.input, r.output, r.cache_read, r.cache_write, r.cache_write_1h,
                    r.cache_unknown, r.reasoning, r.ms, r.ttft_ms, r.first_text_ms, r.flow_ms, r.tries,
                    r.handed_on, r.cost_usd, i64::from(r.priced), i64::from(r.rejected), i64::from(r.probe),
                    r.session_file, r.session_line, ver
                ],
            )?;
            s
        }
        None => {
            let s = alloc_seq(conn)?;
            conn.execute(
                "INSERT INTO request_ledger (
                    id, seq, source, origin, t_ns, client, agent, provider, model, req, served,
                    upstream, host, session, subagent, request_id, original_request_id, response_id,
                    msg, client_response_id, endpoint, operation, kind, purpose, effort, account,
                    provider_account, caller_key_id, caller_key_name, computer, via_label, route_id,
                    status, err, err_type, input, output, cache_read, cache_write, cache_write_1h,
                    cache_unknown, reasoning, ms, ttft_ms, first_text_ms, flow_ms, tries, handed_on,
                    cost_usd, priced, rejected, probe, session_file, session_line, ver_hash
                 ) VALUES (
                    ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18,
                    ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34,
                    ?35, ?36, ?37, ?38, ?39, ?40, ?41, ?42, ?43, ?44, ?45, ?46, ?47, ?48, ?49, ?50,
                    ?51, ?52, ?53, ?54, ?55
                 )",
                params![
                    r.id, s, r.source, r.origin, r.t_ns, r.client, r.agent, r.provider, r.model, r.req,
                    r.served, r.upstream, r.host, r.session, r.subagent, r.request_id, r.original_request_id,
                    r.response_id, r.msg, r.client_response_id, r.endpoint, r.operation, r.kind, r.purpose,
                    r.effort, r.account, r.provider_account, r.caller_key_id, r.caller_key_name,
                    r.computer, r.via_label, r.route_id, r.status, r.err, r.err_type, r.input, r.output,
                    r.cache_read, r.cache_write, r.cache_write_1h, r.cache_unknown, r.reasoning, r.ms,
                    r.ttft_ms, r.first_text_ms, r.flow_ms, r.tries, r.handed_on, r.cost_usd,
                    i64::from(r.priced), i64::from(r.rejected), i64::from(r.probe), r.session_file,
                    r.session_line, ver
                ],
            )?;
            s
        }
    };
    Ok(seq)
}

/// 记录删除墓碑（row 从 `request_ledger` 删除，`deleted_rows` 写 `{id, seq}` 及过滤摘要，保留 30 天）。
pub fn tombstone_row(conn: &Connection, r: &UsageRow, now_unix: i64) -> Result<(), LedgerError> {
    conn.execute("DELETE FROM request_ledger WHERE id = ?1", params![r.id])?;
    let seq = alloc_seq(conn)?;
    let via = r.via();
    conn.execute(
        "INSERT INTO deleted_rows (id, seq, gone_at_unix, caller_key_id, agent, provider, model, account, via)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(id) DO UPDATE SET seq=excluded.seq, gone_at_unix=excluded.gone_at_unix,
             caller_key_id=excluded.caller_key_id, agent=excluded.agent, provider=excluded.provider,
             model=excluded.model, account=excluded.account, via=excluded.via",
        params![
            r.id, seq, now_unix, r.caller_key_id, r.agent, r.provider, r.model, r.account, via
        ],
    )?;
    Ok(())
}

pub fn insert_reported_records_tx(
    conn: &Connection,
    recs: &[ReportedRecord],
    now_unix_ms: i64,
) -> Result<Vec<bool>, LedgerError> {
    let tx = conn.unchecked_transaction()?;
    let mut batch: HashSet<String> = HashSet::new();
    let mut took = Vec::with_capacity(recs.len());
    for rec in recs {
        let already: bool = tx
            .query_row(
                "SELECT 1 FROM request_ledger WHERE origin = 'reported' AND (request_id = ?1 OR original_request_id = ?1) LIMIT 1",
                params![rec.rid],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if rec.rid.is_empty() || batch.contains(&rec.rid) || already {
            took.push(false);
            continue;
        }
        batch.insert(rec.rid.clone());
        let row = UsageRow {
            id: format!(
                "u_{}",
                &sha256_hex(format!("reported:{}", rec.rid).as_bytes())[..20]
            ),
            seq: 0,
            source: "reported".to_string(),
            origin: "reported".to_string(),
            t_ns: rec.t_ns,
            client: String::new(),
            agent: rec.agent.clone(),
            provider: rec.provider.clone(),
            model: rec.model.clone(),
            req: rec.req.clone(),
            served: rec.served.clone(),
            upstream: String::new(),
            host: String::new(),
            session: rec.session.clone(),
            subagent: String::new(),
            request_id: rec.rid.clone(),
            original_request_id: rec.rid.clone(),
            response_id: String::new(),
            msg: String::new(),
            client_response_id: String::new(),
            endpoint: String::new(),
            operation: String::new(),
            kind: String::new(),
            purpose: String::new(),
            effort: rec.effort.clone(),
            account: String::new(),
            provider_account: rec.provider_account.clone(),
            // 上游 reported.go:127：显式清空 CallerKeyID/Name/IssuerID，不占任何 Key 的预算与配额
            caller_key_id: String::new(),
            caller_key_name: String::new(),
            computer: String::new(),
            via_label: String::new(),
            route_id: 0,
            status: i64::from(rec.status),
            err: rec.err.clone(),
            err_type: String::new(),
            input: rec.input,
            output: rec.output,
            cache_read: rec.cache_read,
            cache_write: rec.cache_write,
            cache_write_1h: rec.cache_write_1h,
            cache_unknown: 0,
            reasoning: rec.reasoning,
            ms: rec.ms,
            ttft_ms: rec.ttft_ms,
            first_text_ms: rec.first_text_ms,
            flow_ms: rec.flow_ms,
            tries: 1,
            handed_on: false,
            cost_usd: rec.cost.unwrap_or(0.0),
            priced: rec.cost.is_some(),
            rejected: false,
            probe: false,
            session_file: String::new(),
            session_line: 0,
            ver_hash: String::new(),
        };
        upsert_usage_row(&tx, &row, now_unix_ms)?;
        took.push(true);
    }
    tx.commit()?;
    Ok(took)
}

/// 记录一条通用账本行（供会话/网关/远端来源直接入库）。
pub fn insert_ledger_row(
    conn: &Connection,
    row: &UsageRow,
    now_unix_ms: i64,
) -> Result<i64, LedgerError> {
    let tx = conn.unchecked_transaction()?;
    let seq = upsert_usage_row(&tx, row, now_unix_ms)?;
    tx.commit()?;
    Ok(seq)
}

pub fn load_usage_rows(conn: &Connection) -> Result<Vec<UsageRow>, LedgerError> {
    let mut stmt = conn.prepare("SELECT * FROM request_ledger ORDER BY t_ns DESC, id ASC")?;
    let rows = stmt.query_map([], |r| Ok(UsageRow::from_rusqlite(r)))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn count_ledger_rows(conn: &Connection) -> Result<i64, LedgerError> {
    Ok(conn.query_row("SELECT COUNT(*) FROM request_ledger", [], |r| r.get(0))?)
}

pub fn ledger_tombstones(conn: &Connection) -> Result<Vec<Value>, LedgerError> {
    let mut stmt = conn.prepare("SELECT id, seq FROM deleted_rows ORDER BY seq ASC")?;
    let rows = stmt.query_map([], |r| Ok(json!({"id": r.get::<_, String>(0)?, "seq": r.get::<_, i64>(1)?})))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

/// 墓碑在增量游标下按过滤条件与受限 Key 范围过滤后返回 `{id, seq}` 对象。
pub fn tombstones_matching(
    conn: &Connection,
    filter: &crate::modules::fusion_ledger_honesty::params::Filter,
    effective_key: &str,
) -> Result<Vec<(i64, String, Value)>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT id, seq, caller_key_id, agent, provider, model, account, via FROM deleted_rows ORDER BY seq ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, String>(7)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, seq, ck, agent, provider, model, account, via) = row?;
        if !effective_key.is_empty() && ck != effective_key {
            continue;
        }
        // 用与 Filter 相同的字段比较规则（注意 via 字符串也是 SourceOf 的 "through"/"direct"/"reported"/""）
        let pseudo = UsageRow {
            id: id.clone(),
            seq,
            source: String::new(),
            origin: String::new(),
            t_ns: 0,
            client: String::new(),
            agent,
            provider,
            model,
            req: String::new(),
            served: String::new(),
            upstream: String::new(),
            host: String::new(),
            session: String::new(),
            subagent: String::new(),
            request_id: String::new(),
            original_request_id: String::new(),
            response_id: String::new(),
            msg: String::new(),
            client_response_id: String::new(),
            endpoint: String::new(),
            operation: String::new(),
            kind: String::new(),
            purpose: String::new(),
            effort: String::new(),
            account,
            provider_account: String::new(),
            caller_key_id: ck,
            caller_key_name: String::new(),
            computer: String::new(),
            via_label: via.clone(),
            route_id: 0,
            status: 0,
            err: String::new(),
            err_type: String::new(),
            input: 0,
            output: 0,
            cache_read: 0,
            cache_write: 0,
            cache_write_1h: 0,
            cache_unknown: 0,
            reasoning: 0,
            ms: 0,
            ttft_ms: 0,
            first_text_ms: 0,
            flow_ms: 0,
            tries: 1,
            handed_on: false,
            cost_usd: 0.0,
            priced: true,
            rejected: false,
            probe: false,
            session_file: String::new(),
            session_line: 0,
            ver_hash: String::new(),
        };
        // via_label 上面借存的是 via 字符串，构造临时覆盖 `via()` 比对：手动比对非 time/via 字段后再比 via
        let mut f_no_via = filter.clone();
        let via_want = std::mem::take(&mut f_no_via.via);
        if !f_no_via.keeps_inner(&pseudo, false) {
            continue;
        }
        if !via_want.is_empty() && via_want != via {
            continue;
        }
        out.push((seq, id.clone(), json!({"id": id, "seq": seq})));
    }
    Ok(out)
}

pub fn load_rows_by_session_file(
    conn: &Connection,
    session_file: &str,
) -> Result<Vec<UsageRow>, LedgerError> {
    let mut stmt =
        conn.prepare("SELECT * FROM request_ledger WHERE session_file = ?1 ORDER BY session_line ASC")?;
    let rows = stmt.query_map(params![session_file], |r| Ok(UsageRow::from_rusqlite(r)))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

/// 判断一个外部请求 rid 是否已被接受上报过。
pub fn reported_rid_exists(conn: &Connection, rid: &str) -> Result<bool, LedgerError> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM request_ledger WHERE origin='reported' AND (request_id=?1 OR original_request_id=?1) LIMIT 1",
            params![rid],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// 从 `KeptStore` 目录重建 SQLite `detached_usage_facts` 镜像表；返回镜像行数。
pub fn rebuild_detached_usage_facts(
    conn: &Connection,
    entries: &[crate::modules::fusion_ledger_honesty::kept::KeptCall],
) -> Result<usize, LedgerError> {
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM detached_usage_facts", [])?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO detached_usage_facts (
                kept_key_hex, trash, agent, month, session, t_ns, call_json,
                input, output, cache_read, cache_write, reasoning, cost_usd
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        )?;
        for item in entries {
            let c = &item.call;
            let t_ns = c.t_unix_ns()?;
            let month = super::month_utc_of_ns(t_ns).unwrap_or_default();
            let key_hex = sha256_hex(crate::modules::fusion_ledger_honesty::kept::kept_key(c).as_bytes());
            let call_json = serde_json::to_string(c)?;
            stmt.execute(params![
                key_hex,
                item.trash,
                c.agent,
                month,
                c.session,
                t_ns,
                call_json,
                c.input,
                c.output,
                c.cache_read,
                c.cache_write,
                c.reasoning,
                c.cost_usd
            ])?;
        }
    }
    tx.commit()?;
    Ok(entries.len())
}

pub fn count_detached_usage_facts(conn: &Connection) -> Result<i64, LedgerError> {
    Ok(conn.query_row("SELECT COUNT(*) FROM detached_usage_facts", [], |r| r.get(0))?)
}

/// 把 `detached_usage_facts` 的 SQL 行加载回 `SessionCall`（验证镜像与文件一致）。
pub fn load_detached_usage_facts(
    conn: &Connection,
) -> Result<Vec<(String, crate::modules::fusion_ledger_honesty::kept::SessionCall)>, LedgerError> {
    let mut stmt = conn.prepare(
        "SELECT trash, call_json FROM detached_usage_facts ORDER BY t_ns ASC, row_id ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        let trash: String = r.get(0)?;
        let json_text: String = r.get(1)?;
        Ok((trash, json_text))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (trash, json_text) = row?;
        let call: crate::modules::fusion_ledger_honesty::kept::SessionCall =
            serde_json::from_str(&json_text)?;
        out.push((trash, call));
    }
    Ok(out)
}

/// 导出 `usage_meta` 当前快照（调试用）。
pub fn meta_snapshot(conn: &Connection) -> Result<HashMap<String, String>, LedgerError> {
    let mut stmt = conn.prepare("SELECT key, value FROM usage_meta ORDER BY key")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut m = HashMap::new();
    for row in rows {
        let (k, v) = row?;
        m.insert(k, v);
    }
    Ok(m)
}
