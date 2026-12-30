//! `LedgerStore` 公开外观与 `GET /v1/magpie/usage`、`GET /v1/magpie/usage/requests`、
//! `POST /v1/magpie/usage/requests`、`GET /v1/magpie/quotas/history` 纯逻辑 HTTP 处理器。
//!
//! 对应上游：
//! - `internal/gateway/usage_api.go`（权限、`refuseHeld`、`usageFeed`/`usageFeedRefused`、
//!   `OwnPage`、`heldKey` 强制 `callerKey`）
//! - `internal/usageapi/usageapi.go`（`Ledger` JSON 字段：`rows, total, offset, by, through, direct,
//!   reported, callerKeys...`；游标 feed 的 `rows/deleted/next_cursor/has_more`）
//! - `internal/usage/feed.go`（`c1.<base64url_no_pad(epoch.seq.fp)>` 游标、`floor` 过期、墓碑 30 天、
//!   `period`/`day` 对 feed 不生效、过滤与 Key 绑定指纹 `fp`）
//! - `docs/reference.md` Files 节（保留 `$10`、重扫不双计、受限 Key 只拿自身数据）。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use base64::Engine;
use chrono::Local;
use rusqlite::Connection;
use serde_json::{json, Map, Value};

use super::alerts::{
    check_checkin_alerts_db, check_quota_alerts_db, CheckinAlert, CheckinCandidate, QuotaAlert,
    QuotaAlertAccount,
};
use super::history::{
    quota_history_bundle, record_quota_observation, RecordHistoryOutcome, QuotaInput,
};
use super::ingest::ingest_reported;
use super::kept::{kept_key, with_kept, KeptCall, KeptStore, SessionCall};
use super::params::{
    period_param, read_requests_query, summary_query, Filter, ParamError, PeriodSpec, RawQuery,
    SOURCE_GATEWAY, SOURCE_REPORTED, SOURCE_SESSION,
};
use super::store::{
    alloc_seq, count_detached_usage_facts, count_ledger_rows, current_epoch, current_floor,
    current_seq, init_meta_defaults, insert_ledger_row, load_rows_by_session_file, load_usage_rows,
    log_proxy_request, meta_get, meta_set, rebuild_detached_usage_facts, reset_feed_journal,
    tombstone_row, tombstones_matching, upsert_usage_row, ProxyLogInput, ProxyLogOutcome,
};
use super::{
    format_rfc3339_ns, random_hex, refuse_held_reply, sha256_hex, write_error_reply, CallerIdentity,
    HttpReply, LedgerError, USAGE_REFUSED,
};

const AGENT_CANCELED: &str = "the agent canceled the request";
const STATUS_CANCELED: i64 = 499;
const CANCELED_ERR_TYPE: &str = "agent_canceled";

fn gs(r: &rusqlite::Row<'_>, k: &str) -> String {
    r.get::<_, String>(k).unwrap_or_default()
}
fn gi(r: &rusqlite::Row<'_>, k: &str) -> i64 {
    r.get::<_, i64>(k).unwrap_or(0)
}
fn gf(r: &rusqlite::Row<'_>, k: &str) -> f64 {
    r.get::<_, f64>(k).unwrap_or(0.0)
}
fn gb(r: &rusqlite::Row<'_>, k: &str) -> bool {
    gi(r, k) != 0
}

/// 统一请求行（网关、会话文件、外部上报、远端同步与保留数字都映射到此结构参与过滤与汇总）。
#[derive(Clone, Debug, PartialEq)]
pub struct UsageRow {
    pub id: String,
    pub seq: i64,
    pub source: String,
    pub origin: String,
    pub t_ns: i64,
    pub client: String,
    pub agent: String,
    pub provider: String,
    pub model: String,
    pub req: String,
    pub served: String,
    pub upstream: String,
    pub host: String,
    pub session: String,
    pub subagent: String,
    pub request_id: String,
    pub original_request_id: String,
    pub response_id: String,
    pub msg: String,
    pub client_response_id: String,
    pub endpoint: String,
    pub operation: String,
    pub kind: String,
    pub purpose: String,
    pub effort: String,
    pub account: String,
    pub provider_account: String,
    pub caller_key_id: String,
    pub caller_key_name: String,
    pub computer: String,
    pub via_label: String,
    pub route_id: i64,
    pub status: i64,
    pub err: String,
    pub err_type: String,
    pub input: i64,
    pub output: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub cache_write_1h: i64,
    pub cache_unknown: i64,
    pub reasoning: i64,
    pub ms: i64,
    pub ttft_ms: i64,
    pub first_text_ms: i64,
    pub flow_ms: i64,
    pub tries: i64,
    pub handed_on: bool,
    pub cost_usd: f64,
    pub priced: bool,
    pub rejected: bool,
    pub probe: bool,
    pub session_file: String,
    pub session_line: i64,
    pub ver_hash: String,
}

impl Default for UsageRow {
    fn default() -> Self {
        Self {
            id: String::new(),
            seq: 0,
            source: String::new(),
            origin: "gateway".to_string(),
            t_ns: 0,
            client: String::new(),
            agent: String::new(),
            provider: String::new(),
            model: String::new(),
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
            account: String::new(),
            provider_account: String::new(),
            caller_key_id: String::new(),
            caller_key_name: String::new(),
            computer: String::new(),
            via_label: String::new(),
            route_id: 0,
            status: 200,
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
        }
    }
}

impl UsageRow {
    pub fn from_rusqlite(r: &rusqlite::Row<'_>) -> Self {
        Self {
            id: gs(r, "id"),
            seq: gi(r, "seq"),
            source: gs(r, "source"),
            origin: gs(r, "origin"),
            t_ns: gi(r, "t_ns"),
            client: gs(r, "client"),
            agent: gs(r, "agent"),
            provider: gs(r, "provider"),
            model: gs(r, "model"),
            req: gs(r, "req"),
            served: gs(r, "served"),
            upstream: gs(r, "upstream"),
            host: gs(r, "host"),
            session: gs(r, "session"),
            subagent: gs(r, "subagent"),
            request_id: gs(r, "request_id"),
            original_request_id: gs(r, "original_request_id"),
            response_id: gs(r, "response_id"),
            msg: gs(r, "msg"),
            client_response_id: gs(r, "client_response_id"),
            endpoint: gs(r, "endpoint"),
            operation: gs(r, "operation"),
            kind: gs(r, "kind"),
            purpose: gs(r, "purpose"),
            effort: gs(r, "effort"),
            account: gs(r, "account"),
            provider_account: gs(r, "provider_account"),
            caller_key_id: gs(r, "caller_key_id"),
            caller_key_name: gs(r, "caller_key_name"),
            computer: gs(r, "computer"),
            via_label: gs(r, "via_label"),
            route_id: gi(r, "route_id"),
            status: gi(r, "status"),
            err: gs(r, "err"),
            err_type: gs(r, "err_type"),
            input: gi(r, "input"),
            output: gi(r, "output"),
            cache_read: gi(r, "cache_read"),
            cache_write: gi(r, "cache_write"),
            cache_write_1h: gi(r, "cache_write_1h"),
            cache_unknown: gi(r, "cache_unknown"),
            reasoning: gi(r, "reasoning"),
            ms: gi(r, "ms"),
            ttft_ms: gi(r, "ttft_ms"),
            first_text_ms: gi(r, "first_text_ms"),
            flow_ms: gi(r, "flow_ms"),
            tries: gi(r, "tries"),
            handed_on: gb(r, "handed_on"),
            cost_usd: gf(r, "cost_usd"),
            priced: gb(r, "priced"),
            rejected: gb(r, "rejected"),
            probe: gb(r, "probe"),
            session_file: gs(r, "session_file"),
            session_line: gi(r, "session_line"),
            ver_hash: gs(r, "ver_hash"),
        }
    }

    pub fn from_session_call(c: &SessionCall, id: String, seq: i64, session_file: &str, session_line: i64) -> Self {
        Self {
            id,
            seq,
            source: "log".to_string(),
            origin: "session".to_string(),
            t_ns: c.t_unix_ns().unwrap_or(0),
            client: String::new(),
            agent: c.agent.clone(),
            provider: c.upstream.clone(),
            model: c.model.clone(),
            req: c.requested.clone(),
            served: c.model.clone(),
            upstream: c.upstream.clone(),
            host: String::new(),
            session: c.session.clone(),
            subagent: String::new(),
            request_id: c.request_id.clone(),
            original_request_id: c.request_id.clone(),
            response_id: c.response_id.clone(),
            msg: c.msg.clone(),
            client_response_id: String::new(),
            endpoint: String::new(),
            operation: String::new(),
            kind: String::new(),
            purpose: String::new(),
            effort: c.effort.clone(),
            account: String::new(),
            provider_account: c.account_id.clone(),
            caller_key_id: String::new(),
            caller_key_name: String::new(),
            computer: String::new(),
            via_label: String::new(),
            route_id: 0,
            status: if c.error.is_empty() { 200 } else { 500 },
            err: c.error.clone(),
            err_type: String::new(),
            input: c.input,
            output: c.output,
            cache_read: c.cache_read,
            cache_write: c.cache_write,
            cache_write_1h: c.cache_write_1h,
            cache_unknown: 0,
            reasoning: c.reasoning,
            ms: c.ms,
            ttft_ms: c.ttft_ms,
            first_text_ms: 0,
            flow_ms: 0,
            tries: 1,
            handed_on: false,
            cost_usd: c.cost_usd,
            priced: c.cost_usd != 0.0 || (c.input == 0 && c.output == 0 && c.cache_read == 0 && c.cache_write == 0),
            rejected: false,
            probe: false,
            session_file: session_file.to_string(),
            session_line,
            ver_hash: String::new(),
        }
    }

    pub fn to_session_call(&self) -> SessionCall {
        SessionCall {
            response_id: self.response_id.clone(),
            t: format_rfc3339_ns(self.t_ns),
            agent: self.agent.clone(),
            session: self.session.clone(),
            thread_id: String::new(),
            model: self.model.clone(),
            requested: self.req.clone(),
            input: self.input,
            output: self.output,
            cache_read: self.cache_read,
            cache_write: self.cache_write,
            cache_write_1h: self.cache_write_1h,
            reasoning: self.reasoning,
            effort: self.effort.clone(),
            request_id: self.original_request_id.clone(),
            upstream: self.upstream.clone(),
            account_id: self.provider_account.clone(),
            user_id: String::new(),
            credits: None,
            error: if self.status >= 400 && self.err.is_empty() {
                "http_error".to_string()
            } else {
                self.err.clone()
            },
            error_text: String::new(),
            ttft_ms: self.ttft_ms,
            compaction: false,
            ms: self.ms,
            compact_ms: 0,
            cwd: String::new(),
            file: String::new(),
            from: 0,
            to: 0,
            msg: self.msg.clone(),
            cost_usd: self.cost_usd,
        }
    }

    /// 从保留数字转成的会话来源行（`origin="session"`, `source="log"`, `via="direct"`）。
    pub fn from_kept_call(k: &KeptCall) -> Self {
        let c = &k.call;
        let mut row = UsageRow::from_session_call(c, String::new(), 0, "", 0);
        row.id = format!(
            "u_{}",
            &sha256_hex(kept_key(c).as_bytes())[..20]
        );
        // kept 行与 live 行的原始 request_id 保持原样，便于 dedup 后展示
        row
    }

    /// 上游 `SourceOf(r)`：`through` / `direct` / `reported` / `""`（本地拒绝与探针为空）。
    pub fn via(&self) -> String {
        if self.rejected || self.probe {
            return String::new();
        }
        if self.source == "log" {
            SOURCE_SESSION.to_string()
        } else if self.source == SOURCE_REPORTED || self.origin == "reported" {
            SOURCE_REPORTED.to_string()
        } else {
            SOURCE_GATEWAY.to_string()
        }
    }

    pub fn canceled(&self) -> bool {
        self.status == STATUS_CANCELED
            && (self.err_type == CANCELED_ERR_TYPE || self.err == AGENT_CANCELED)
    }

    pub fn failed(&self) -> bool {
        (self.status >= 400 || !self.err.is_empty()) && !self.canceled()
    }

    pub fn answered(&self) -> bool {
        !self.failed() && !self.canceled()
    }

    pub fn retried_request(&self) -> bool {
        !self.handed_on && self.answered() && self.tries > 1
    }

    pub fn failed_try(&self) -> bool {
        self.failed() || self.retried_request()
    }

    pub fn effective_purpose(&self) -> String {
        if !self.purpose.is_empty() {
            return self.purpose.clone();
        }
        if !self.kind.is_empty() {
            return self.kind.clone();
        }
        "chat".to_string()
    }

    /// 上游 `Record.Account()`：`provider_account` 优先，否则取 `host` 里最后一个 `" as "` 之后部分。
    pub fn effective_account(&self) -> String {
        if !self.provider_account.is_empty() {
            return self.provider_account.clone();
        }
        if !self.account.is_empty() {
            return self.account.clone();
        }
        if let Some(pos) = self.host.rfind(" as ") {
            return self.host[pos + 4..].to_string();
        }
        String::new()
    }

    pub fn local_date(&self) -> String {
        let secs = self.t_ns.div_euclid(1_000_000_000);
        let sub = self.t_ns.rem_euclid(1_000_000_000) as u32;
        chrono::DateTime::<chrono::Utc>::from_timestamp(secs, sub)
            .unwrap_or_else(chrono::Utc::now)
            .with_timezone(&Local)
            .format("%Y-%m-%d")
            .to_string()
    }

    pub fn to_row_json(&self) -> Value {
        let mut o = Map::new();
        o.insert("id".to_string(), json!(self.id));
        o.insert("seq".to_string(), json!(self.seq));
        o.insert("t".to_string(), json!(format_rfc3339_ns(self.t_ns)));
        o.insert("t_ms".to_string(), json!(self.t_ns.div_euclid(1_000_000)));
        o.insert("origin".to_string(), json!(self.origin));
        o.insert("source".to_string(), json!(self.via()));
        o.insert("agent".to_string(), json!(self.agent));
        o.insert("provider".to_string(), json!(self.provider));
        o.insert("model".to_string(), json!(self.model));
        if !self.req.is_empty() {
            o.insert("req".to_string(), json!(self.req));
        }
        if !self.served.is_empty() && self.served != self.model {
            o.insert("served".to_string(), json!(self.served));
        }
        o.insert("in".to_string(), json!(self.input));
        o.insert("out".to_string(), json!(self.output));
        o.insert("cache_read".to_string(), json!(self.cache_read));
        o.insert("cache_write".to_string(), json!(self.cache_write));
        o.insert("reasoning".to_string(), json!(self.reasoning));
        o.insert("ms".to_string(), json!(self.ms));
        if self.ttft_ms > 0 {
            o.insert("ttft_ms".to_string(), json!(self.ttft_ms));
        }
        if self.first_text_ms > 0 {
            o.insert("first_text_ms".to_string(), json!(self.first_text_ms));
        }
        o.insert("status".to_string(), json!(self.status));
        o.insert("cost".to_string(), json!(self.cost_usd));
        o.insert("priced".to_string(), json!(self.priced));
        o.insert("tries".to_string(), json!(self.tries));
        if self.handed_on {
            o.insert("handedOn".to_string(), json!(true));
        }
        if !self.effort.is_empty() {
            o.insert("effort".to_string(), json!(self.effort));
        }
        if !self.caller_key_id.is_empty() {
            o.insert("callerKeyId".to_string(), json!(self.caller_key_id));
        }
        if !self.caller_key_name.is_empty() {
            o.insert("callerKeyName".to_string(), json!(self.caller_key_name));
        }
        let acct = self.effective_account();
        if !acct.is_empty() {
            o.insert("account".to_string(), json!(acct));
        }
        if !self.computer.is_empty() {
            o.insert("computer".to_string(), json!(self.computer));
        }
        o.insert("purpose".to_string(), json!(self.effective_purpose()));
        o.insert("failed".to_string(), json!(self.failed()));
        o.insert("retried".to_string(), json!(self.retried_request()));
        if !self.err_type.is_empty() {
            o.insert("errType".to_string(), json!(self.err_type));
        }

        // `original_ids`：来源给了哪个才写哪个，绝不编造（reference.md 4148-4154）
        let mut orig = Map::new();
        let req_id = if !self.original_request_id.is_empty() {
            &self.original_request_id
        } else {
            &self.request_id
        };
        if !req_id.is_empty() {
            orig.insert("request_id".to_string(), json!(req_id));
        }
        if !self.response_id.is_empty() {
            orig.insert("response_id".to_string(), json!(self.response_id));
        }
        if !self.client_response_id.is_empty() {
            orig.insert("client_response_id".to_string(), json!(self.client_response_id));
        }
        if !self.msg.is_empty() {
            orig.insert("message_id".to_string(), json!(self.msg));
        }
        if !self.session.is_empty() {
            orig.insert("session_id".to_string(), json!(self.session));
        }
        o.insert("original_ids".to_string(), Value::Object(orig));
        Value::Object(o)
    }
}

/// `usage.Totals` 累加器（对齐 `Calls/Errors/Retried/Canceled/Input/Output/CacheRead/CacheWrite/Reasoning/Cost/Unpriced`）。
#[derive(Default, Clone, Debug)]
struct TotalsAcc {
    calls: i64,
    errors: i64,
    retried: i64,
    canceled: i64,
    input: i64,
    output: i64,
    cache_read: i64,
    cache_write: i64,
    cache_write_1h: i64,
    cache_unknown: i64,
    reasoning: i64,
    cost: f64,
    unpriced: i64,
}

impl TotalsAcc {
    fn add(&mut self, r: &UsageRow) {
        if r.rejected {
            return;
        }
        self.calls += 1;
        if r.canceled() {
            self.canceled += 1;
        } else if r.failed() {
            self.errors += 1;
        }
        if r.retried_request() {
            self.retried += 1;
        }
        self.input += r.input;
        self.output += r.output;
        self.cache_read += r.cache_read;
        self.cache_write += r.cache_write;
        self.cache_write_1h += r.cache_write_1h;
        self.cache_unknown += r.cache_unknown;
        self.reasoning += r.reasoning;
        if r.priced {
            self.cost += r.cost_usd;
        } else if r.input + r.output + r.cache_read + r.cache_write > 0 {
            self.unpriced += 1;
        }
    }

    fn cache_hit_rate(&self) -> Option<f64> {
        let denom = self.input + self.cache_read + self.cache_write - self.cache_unknown;
        if denom <= 0 {
            None
        } else {
            Some(self.cache_read as f64 / denom as f64)
        }
    }

    fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("calls".to_string(), json!(self.calls));
        m.insert("errors".to_string(), json!(self.errors));
        m.insert("retried".to_string(), json!(self.retried));
        m.insert("canceled".to_string(), json!(self.canceled));
        m.insert("input".to_string(), json!(self.input));
        m.insert("output".to_string(), json!(self.output));
        m.insert("cache_read".to_string(), json!(self.cache_read));
        m.insert("cache_write".to_string(), json!(self.cache_write));
        if self.cache_write_1h > 0 {
            m.insert("cache_write_1h".to_string(), json!(self.cache_write_1h));
        }
        m.insert("reasoning".to_string(), json!(self.reasoning));
        m.insert("cost".to_string(), json!(self.cost));
        m.insert("unpriced".to_string(), json!(self.unpriced));
        if let Some(r) = self.cache_hit_rate() {
            m.insert("cache_hit_rate".to_string(), json!(r));
        }
        Value::Object(m)
    }
}

fn merge_totals_json(target: &mut Map<String, Value>, t: &TotalsAcc) {
    if let Value::Object(tm) = t.to_json() {
        for (k, v) in tm {
            target.insert(k, v);
        }
    }
}

fn group_shares(rows: &[&UsageRow], key_fn: impl Fn(&UsageRow) -> String) -> Vec<Value> {
    let mut groups: BTreeMap<String, TotalsAcc> = BTreeMap::new();
    for r in rows {
        let k = key_fn(r);
        if k.is_empty() {
            continue;
        }
        groups.entry(k).or_default().add(r);
    }
    let mut vec: Vec<(String, TotalsAcc)> = groups.into_iter().collect();
    vec.sort_by(|a, b| {
        let ca = a.1.input + a.1.output;
        let cb = b.1.input + b.1.output;
        cb.cmp(&ca).then_with(|| a.0.cmp(&b.0))
    });
    vec.into_iter()
        .map(|(k, t)| {
            let mut m = Map::new();
            m.insert("id".to_string(), json!(k));
            merge_totals_json(&mut m, &t);
            Value::Object(m)
        })
        .collect()
}

fn cursor_fingerprint(f: &Filter, effective_key: &str) -> String {
    // 上游 feedFingerprint(req)：只哈希 Filter（period/day 对 feed 无影响，limit 也可换页大小）与 req.Key
    let mut fc = f.clone();
    fc.day.clear();
    if !effective_key.is_empty() {
        fc.caller_key = effective_key.to_string();
    }
    let bytes = serde_json::to_vec(&json!({"F": fc, "K": effective_key})).unwrap_or_default();
    sha256_hex(&bytes)[..8].to_string()
}

fn encode_cursor(epoch: &str, seq: i64, fp: &str) -> String {
    let raw = format!("{epoch}.{seq}.{fp}");
    format!(
        "c1.{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(raw.as_bytes())
    )
}

fn parse_cursor(s: &str) -> Option<(String, i64, String)> {
    let rest = s.strip_prefix("c1.")?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(rest.as_bytes())
        .ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let seq = parts[1].parse::<i64>().ok()?;
    if seq < 0 {
        return None;
    }
    Some((parts[0].to_string(), seq, parts[2].to_string()))
}

fn feed_error_reply(status: u16, code: &str, message: &str) -> HttpReply {
    HttpReply::new(
        status,
        json!({
            "error": {
                "message": message,
                "type": "invalid_request_error",
                "code": code,
            }
        }),
    )
}

fn period_in_bounds(t_ns: i64, since_ns: Option<i64>, until_ns: Option<i64>) -> bool {
    if let Some(s) = since_ns {
        if t_ns < s {
            return false;
        }
    }
    if let Some(u) = until_ns {
        if t_ns >= u {
            return false;
        }
    }
    true
}

fn lock_conn<'a>(m: &'a Mutex<Connection>) -> Result<MutexGuard<'a, Connection>, LedgerError> {
    m.lock()
        .map_err(|_| LedgerError::Sqlite("ledger connection mutex poisoned".to_string()))
}

/// 账本主存储（线程安全的 SQLite 连接 + 同目录 `kept-calls/` 文件保留库 + `detached_usage_facts` 镜像）。
pub struct LedgerStore {
    pub(crate) conn: Mutex<Connection>,
    pub(crate) kept: KeptStore,
    pub(crate) db_path: Option<PathBuf>,
}

impl std::fmt::Debug for LedgerStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LedgerStore")
            .field("db_path", &self.db_path)
            .field("kept_root", &self.kept.root())
            .finish()
    }
}

impl LedgerStore {
    /// 在磁盘 SQLite 文件上打开（自动建表与索引；同目录创建 `kept-calls/`）。可安全关闭后重新打开模拟进程重启。
    pub fn open(db_path: impl AsRef<Path>) -> Result<Self, LedgerError> {
        let p = db_path.as_ref().to_path_buf();
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let settings_dir = p.parent().unwrap_or_else(|| Path::new("."));
        let kept = KeptStore::new(settings_dir);
        let conn = Connection::open(&p)?;
        Self::init_conn(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            kept,
            db_path: Some(p),
        })
    }

    /// 内存 SQLite + 指定配置目录下的 `kept-calls/` 文件目录。
    pub fn open_in_memory(settings_dir: impl AsRef<Path>) -> Result<Self, LedgerError> {
        let settings_dir = settings_dir.as_ref();
        std::fs::create_dir_all(settings_dir)?;
        let kept = KeptStore::new(settings_dir);
        let conn = Connection::open_in_memory()?;
        Self::init_conn(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            kept,
            db_path: None,
        })
    }

    fn init_conn(conn: &Connection) -> Result<(), LedgerError> {
        super::store::create_core_tables(conn)?;
        super::history::create_history_tables(conn)?;
        super::alerts::create_alert_tables(conn)?;
        init_meta_defaults(conn)?;
        // 兼容早期打开数据库时 WAL pragma 需在非事务内设置
        conn.busy_timeout(std::time::Duration::from_secs(10))?;
        Ok(())
    }

    pub fn kept_store(&self) -> &KeptStore {
        &self.kept
    }

    /// 在持有连接锁的情况下执行自定义查询（供测试或宿主高级查询使用）。
    pub fn with_conn<R>(
        &self,
        f: impl FnOnce(&Connection) -> Result<R, LedgerError>,
    ) -> Result<R, LedgerError> {
        let guard = lock_conn(&self.conn)?;
        f(&guard)
    }

    pub fn ledger_row_count(&self) -> Result<i64, LedgerError> {
        let guard = lock_conn(&self.conn)?;
        count_ledger_rows(&guard)
    }

    /// 上游 `request_ledger` 中 `origin="session"` 的行数（不含网关或上报）。
    pub fn session_row_count(&self) -> Result<i64, LedgerError> {
        let guard = lock_conn(&self.conn)?;
        Ok(guard.query_row(
            "SELECT COUNT(*) FROM request_ledger WHERE origin = 'session'",
            [],
            |r| r.get(0),
        )?)
    }

    // -----------------------------------------------------------------------
    // 会话扫描入库、删除保留（kept-calls + detached_usage_facts）、恢复与自愈
    // -----------------------------------------------------------------------

    /// 会话文件扫描入库（幂等）：`id` 由 `feedKey` 派生、同批次同 `feedKey` 第 N 次出现以 `again` 区分；
    /// 同文件重扫相同内容不推高 `seq`；文件内消失的 `id` 转为墓碑；网关已服务的 `request_id` 不再以会话来源重复计数。
    pub fn record_session_scan(
        &self,
        session_file: &str,
        calls: &[SessionCall],
        now_unix_ms: i64,
    ) -> Result<usize, LedgerError> {
        let guard = lock_conn(&self.conn)?;
        let mut gateway_req_ids: HashSet<String> = HashSet::new();
        {
            let mut stmt = guard.prepare(
                "SELECT original_request_id FROM request_ledger WHERE origin IN ('gateway','reported') AND original_request_id != ''",
            )?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            for r in rows {
                gateway_req_ids.insert(r?);
            }
        }

        let mut keep_rows: Vec<UsageRow> = Vec::new();
        let mut seen_ids: HashSet<String> = HashSet::new();
        let mut again_counts: HashMap<String, usize> = HashMap::new();
        for (idx, c) in calls.iter().enumerate() {
            // 网关已经服务过的同一请求：会话行不重复入账（其会话行若在旧扫描中写入，下方转为墓碑）
            if !c.request_id.is_empty() && gateway_req_ids.contains(&c.request_id) {
                continue;
            }
            let agent_for_key = if !c.agent.is_empty() {
                c.agent.as_str()
            } else {
                ""
            };
            let t_ns = c.t_unix_ns()?;
            let fkey = super::store::session_feed_key(
                agent_for_key,
                t_ns,
                &c.session,
                "",
                &c.request_id,
                &c.response_id,
                &c.msg,
            );
            let counter = again_counts.entry(fkey.clone()).or_insert(0);
            let again = *counter;
            *counter += 1;
            let id = super::store::session_feed_id(&fkey, again);
            seen_ids.insert(id.clone());
            keep_rows.push(UsageRow::from_session_call(
                c,
                id,
                0,
                session_file,
                idx as i64,
            ));
        }

        let tx = guard.unchecked_transaction()?;
        let existing = load_rows_by_session_file(&tx, session_file)?;
        let mut upserted = 0usize;
        for mut row in keep_rows {
            row.seq = upsert_usage_row(&tx, &row, now_unix_ms)?;
            upserted += 1;
        }
        for old in existing {
            if !seen_ids.contains(&old.id) {
                tombstone_row(&tx, &old, now_unix_ms.div_euclid(1000))?;
            }
        }
        tx.commit()?;
        Ok(upserted)
    }

    /// 删除会话前保留数字：写 `<settings>/kept-calls/<agent>/<YYYY-MM>.json` 并同步 SQLite
    /// `detached_usage_facts` 表，返回涉及的 `"<agent>/<YYYY-MM>"` 列表。
    pub fn keep_session_numbers(
        &self,
        calls: &[SessionCall],
        trash: &str,
    ) -> Result<Vec<String>, LedgerError> {
        let months = self.kept.keep_call_numbers(calls, trash)?;
        self.rebuild_detached_mirror()?;
        Ok(months)
    }

    /// 完整“删除会话”动作模拟：先把数字保留到 `kept-calls/`（`trash` 标签），再把 live 会话行清空（转墓碑）。
    pub fn delete_session_transcript(
        &self,
        session_file: &str,
        calls: &[SessionCall],
        trash: &str,
        now_unix_ms: i64,
    ) -> Result<Vec<String>, LedgerError> {
        // 严格按上游顺序：先保留数字，成功后移除 live 行
        let months = self.keep_session_numbers(calls, trash)?;
        self.record_session_scan(session_file, &[], now_unix_ms)?;
        Ok(months)
    }

    /// 恢复会话文件：重新扫描 live 文件并 `unkeepTrash` 移除对应 `trash` 的保留项（双保险不双计）。
    pub fn restore_session_transcript(
        &self,
        session_file: &str,
        calls: &[SessionCall],
        trash: &str,
        months: &[String],
        now_unix_ms: i64,
    ) -> Result<(), LedgerError> {
        self.record_session_scan(session_file, calls, now_unix_ms)?;
        self.kept.unkeep_trash(trash, months)?;
        self.rebuild_detached_mirror()?;
        Ok(())
    }

    pub fn unkeep_trash(&self, trash: &str, months: &[String]) -> Result<usize, LedgerError> {
        let n = self.kept.unkeep_trash(trash, months)?;
        self.rebuild_detached_mirror()?;
        Ok(n)
    }

    pub fn rebuild_detached_mirror(&self) -> Result<i64, LedgerError> {
        let entries = self.kept.list_all_kept()?;
        let guard = lock_conn(&self.conn)?;
        rebuild_detached_usage_facts(&guard, &entries)?;
        count_detached_usage_facts(&guard)
    }

    pub fn detached_mirror_count(&self) -> Result<i64, LedgerError> {
        let guard = lock_conn(&self.conn)?;
        count_detached_usage_facts(&guard)
    }

    pub fn list_kept_all(&self) -> Result<Vec<KeptCall>, LedgerError> {
        self.kept.list_all_kept()
    }

    /// 网关请求直接入库（非 `proxy_request_logs` 通路时也可用）。
    pub fn record_gateway_row(&self, row: &UsageRow, now_unix_ms: i64) -> Result<i64, LedgerError> {
        let mut r = row.clone();
        r.origin = "gateway".to_string();
        if r.source == "log" {
            r.source = String::new();
        }
        let guard = lock_conn(&self.conn)?;
        insert_ledger_row(&guard, &r, now_unix_ms)
    }

    pub fn record_proxy_request(
        &self,
        log: &ProxyLogInput,
        now_unix_ms: i64,
    ) -> Result<ProxyLogOutcome, LedgerError> {
        let guard = lock_conn(&self.conn)?;
        log_proxy_request(&guard, log, now_unix_ms)
    }

    // -----------------------------------------------------------------------
    // GET /v1/magpie/usage —— 汇总（上游 `usageSummary`）
    // -----------------------------------------------------------------------

    pub fn get_summary(&self, raw_query: &str, now_unix_ms: i64, caller: &CallerIdentity) -> HttpReply {
        if !caller.allowed_read() {
            return write_error_reply(403, USAGE_REFUSED, None, None);
        }
        if caller.is_held() {
            return refuse_held_reply(
                "this gateway key is held to a budget, models or accounts, so it is told its own calls alone: GET /v1/magpie/usage/requests",
            );
        }
        let q = RawQuery::parse(raw_query);
        let (period, filter) = match summary_query(&q) {
            Ok(v) => v,
            Err(pe) => return pe.to_reply(),
        };
        let guard = match lock_conn(&self.conn) {
            Ok(g) => g,
            Err(e) => return write_error_reply(500, &e.to_string(), None, None),
        };
        let rows = match load_usage_rows(&guard) {
            Ok(r) => r,
            Err(e) => return write_error_reply(500, &e.to_string(), None, None),
        };
        let now_ns = now_unix_ms.saturating_mul(1_000_000);
        let since_ns = period.since_ns(now_ns);
        let until_ns = period.until_ns(now_ns);
        // 上游 `usageSummary` 的 `SummarizeWhere` 统计本机 usage 日志（gateway 与 reported 进 usage.jsonl）；
        // 会话文件读取的行由 `/v1/magpie/usage/requests` 汇总。
        let matched: Vec<&UsageRow> = rows
            .iter()
            .filter(|r| {
                r.origin != "session"
                    && r.source != "log"
                    && !r.rejected
                    && period_in_bounds(r.t_ns, since_ns, until_ns)
                    && filter.keeps(r)
            })
            .collect();

        Self::build_summary_json(&period, &filter, &matched, since_ns)
    }

    fn build_summary_json(
        period: &PeriodSpec,
        filter: &Filter,
        matched: &[&UsageRow],
        since_ns: Option<i64>,
    ) -> HttpReply {
        let mut total = TotalsAcc::default();
        for r in matched {
            total.add(r);
        }
        let mut by = Map::new();
        by.insert("agent".to_string(), json!(group_shares(matched, |r| r.agent.clone())));
        by.insert("model".to_string(), json!(group_shares(matched, |r| r.model.clone())));
        by.insert("provider".to_string(), json!(group_shares(matched, |r| r.provider.clone())));
        by.insert("account".to_string(), json!(group_shares(matched, |r| r.effective_account())));
        by.insert("callerKey".to_string(), json!(group_shares(matched, |r| r.caller_key_id.clone())));

        let agents: Vec<Value> = group_shares(matched, |r| r.agent.clone());
        let providers: Vec<Value> = group_shares(matched, |r| r.provider.clone());

        let mut obj = Map::new();
        obj.insert("period".to_string(), json!(period));
        if let Some(s) = since_ns {
            obj.insert(
                "since".to_string(),
                json!(format_rfc3339_ns(s)),
            );
        }
        merge_totals_json(&mut obj, &total);
        obj.insert("by".to_string(), Value::Object(by));
        obj.insert("agents".to_string(), json!(agents));
        obj.insert("providers".to_string(), json!(providers));
        obj.insert("through".to_string(), Self::totals_for_via(matched, SOURCE_GATEWAY));
        obj.insert("direct".to_string(), Self::totals_for_via(matched, SOURCE_SESSION));
        obj.insert("reported".to_string(), Self::totals_for_via(matched, SOURCE_REPORTED));
        let _ = filter;
        HttpReply::new(200, Value::Object(obj))
    }

    fn totals_for_via(matched: &[&UsageRow], via: &str) -> Value {
        let mut t = TotalsAcc::default();
        for r in matched {
            if r.via() == via {
                t.add(r);
            }
        }
        t.to_json()
    }

    // -----------------------------------------------------------------------
    // GET /v1/magpie/usage/requests —— offset 分页 + cursor 增量 feed（上游 `usageRequests`）
    // -----------------------------------------------------------------------

    pub fn get_requests(&self, raw_query: &str, now_unix_ms: i64, caller: &CallerIdentity) -> HttpReply {
        if !caller.allowed_read() {
            return write_error_reply(403, USAGE_REFUSED, None, None);
        }
        let q = RawQuery::parse(raw_query);
        let rq = match read_requests_query(&q) {
            Ok(v) => v,
            Err(pe) => return pe.to_reply(),
        };
        let held = caller.is_held();
        let effective_key = if held { caller.key_id.clone() } else { String::new() };

        let guard = match lock_conn(&self.conn) {
            Ok(g) => g,
            Err(e) => return write_error_reply(500, &e.to_string(), None, None),
        };

        let limit: usize = if rq.limit <= 0 { 100 } else { rq.limit.min(500) as usize };

        if let Some(cursor_str) = rq.cursor.as_deref() {
            let fp = cursor_fingerprint(&rq.filter, &effective_key);
            let epoch = current_epoch(&guard);
            let cur_seq = current_seq(&guard);
            let floor = current_floor(&guard);

            if cursor_str == "now" {
                let next = encode_cursor(&epoch, cur_seq, &fp);
                return HttpReply::new(
                    200,
                    json!({
                        "rows": Vec::<Value>::new(),
                        "deleted": Vec::<Value>::new(),
                        "next_cursor": next,
                        "has_more": false,
                    }),
                );
            }

            let mut f = rq.filter.clone();
            if held {
                f.caller_key = effective_key.clone();
            }

            if cursor_str == "start" {
                // 读取当前台账快照，`deleted` 为空（reference.md: Reading with cursor=start lists the ledger as it is and no deleted ids）
                let all = match load_usage_rows(&guard) {
                    Ok(a) => a,
                    Err(e) => return write_error_reply(500, &e.to_string(), None, None),
                };
                let mut matched: Vec<&UsageRow> = all
                    .iter()
                    .filter(|r| {
                        (effective_key.is_empty() || r.caller_key_id == effective_key)
                            && f.keeps_inner(r, false)
                    })
                    .collect();
                matched.sort_by(|a, b| a.seq.cmp(&b.seq).then_with(|| a.id.cmp(&b.id)));
                let has_more = matched.len() > limit;
                let page_rows: Vec<Value> = matched
                    .iter()
                    .take(limit)
                    .map(|r| r.to_row_json())
                    .collect();
                let last_seq = if !has_more {
                    cur_seq
                } else {
                    matched
                        .get(limit.saturating_sub(1))
                        .map(|r| r.seq)
                        .unwrap_or(cur_seq)
                };
                let next = encode_cursor(&epoch, last_seq, &fp);
                return HttpReply::new(
                    200,
                    json!({
                        "rows": page_rows,
                        "deleted": Vec::<Value>::new(),
                        "next_cursor": next,
                        "has_more": has_more,
                    }),
                );
            }

            // 精确上游游标校验顺序（feed.go:312-324）
            let Some((c_epoch, c_seq, c_fp)) = parse_cursor(cursor_str) else {
                return feed_error_reply(
                    400,
                    "cursor_invalid",
                    "this cursor is not one magpie gave; start again with cursor=start, or cursor=now for what comes after this moment",
                );
            };
            if c_epoch != epoch {
                return feed_error_reply(
                    410,
                    "cursor_reset",
                    "this cursor is of another feed (magpie's usage-feed.jsonl was lost or replaced); read the ledger again with cursor=start and drop what you hold of it",
                );
            }
            if c_fp != fp {
                return feed_error_reply(
                    400,
                    "cursor_filter_changed",
                    "this cursor was given for other filters (or another key); a cursor is read with the filters it was given with, start again with cursor=start for new ones",
                );
            }
            if c_seq < floor {
                return feed_error_reply(
                    410,
                    "cursor_expired",
                    "this cursor is older than the changes magpie keeps; read the ledger again with cursor=start and drop what you hold of it",
                );
            }
            if c_seq > cur_seq {
                return feed_error_reply(
                    400,
                    "cursor_invalid",
                    "this cursor is ahead of this magpie's feed; start again with cursor=start",
                );
            }

            let all = match load_usage_rows(&guard) {
                Ok(a) => a,
                Err(e) => return write_error_reply(500, &e.to_string(), None, None),
            };
            // (seq, kind: 0=upsert 1=deleted, id, json)
            let mut events: Vec<(i64, i32, String, Value)> = Vec::new();
            for r in all.iter() {
                if r.seq <= c_seq {
                    continue;
                }
                if !effective_key.is_empty() && r.caller_key_id != effective_key {
                    continue;
                }
                if f.keeps_inner(r, false) {
                    events.push((r.seq, 0, r.id.clone(), r.to_row_json()));
                }
            }
            if let Ok(tombs) = tombstones_matching(&guard, &f, &effective_key) {
                for (t_seq, id, tj) in tombs {
                    if t_seq > c_seq {
                        events.push((t_seq, 1, id, tj));
                    }
                }
            }
            events.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.cmp(&b.2)));
            let has_more = events.len() > limit;
            let mut page_rows = Vec::new();
            let mut page_deleted = Vec::new();
            for (_, kind, _, v) in events.iter().take(limit) {
                if *kind == 0 {
                    page_rows.push(v.clone());
                } else {
                    page_deleted.push(v.clone());
                }
            }
            let last_seq = if !has_more {
                cur_seq
            } else {
                events
                    .get(limit.saturating_sub(1))
                    .map(|e| e.0)
                    .unwrap_or(cur_seq)
            };
            let next = encode_cursor(&epoch, last_seq, &fp);
            return HttpReply::new(
                200,
                json!({
                    "rows": page_rows,
                    "deleted": page_deleted,
                    "next_cursor": next,
                    "has_more": has_more,
                }),
            );
        }

        // offset 分页模式（无 cursor 键）：包含网关、会话文件、保留数字与 reported 完整请求账本
        let mut f = rq.filter.clone();
        if held {
            f.caller_key = effective_key.clone();
        }
        let now_ns = now_unix_ms.saturating_mul(1_000_000);
        let since_ns = rq.period.since_ns(now_ns);
        let until_ns = rq.period.until_ns(now_ns);

        // 注意：不能在持有 guard 可变借用时调用会获取锁的重建；先复制需要的数据，放开 guard 再做 kept 合并
        let base_all = match load_usage_rows(&guard) {
            Ok(a) => a,
            Err(e) => return write_error_reply(500, &e.to_string(), None, None),
        };
        drop(guard);

        let mut non_session = Vec::new();
        let mut live_session: Vec<UsageRow> = Vec::new();
        for r in base_all {
            if r.rejected || r.probe {
                continue;
            }
            if !period_in_bounds(r.t_ns, since_ns, until_ns) {
                continue;
            }
            if r.origin == "session" || r.source == "log" {
                live_session.push(r);
            } else {
                non_session.push(r);
            }
        }

        let live_calls: Vec<SessionCall> = live_session.iter().map(UsageRow::to_session_call).collect();
        let mut kept = match self.kept.kept_calls_of(since_ns, "") {
            Ok(k) => k,
            Err(e) => return write_error_reply(500, &e.to_string(), None, None),
        };
        if let Some(u) = until_ns {
            kept.retain(|c| c.t_unix_ns().map(|t| t < u).unwrap_or(false));
        }
        let (merged_session, again) = with_kept(&live_calls, &kept);

        let mut all_rows = non_session;
        for (i, c) in merged_session.into_iter().enumerate() {
            if i < live_calls.len() {
                all_rows.push(live_session[i].clone());
            } else {
                all_rows.push(UsageRow::from_kept_call(&KeptCall {
                    trash: String::new(),
                    call: c,
                }));
            }
        }
        if !again.is_empty() {
            if let Ok(n) = self.kept.kept_drop(&again) {
                if n > 0 {
                    let _ = self.rebuild_detached_mirror();
                }
            }
        }

        // 过滤前在 period 内、不做日过滤的菜单全集（用于菜单/分组）；`f.keeps` 含 `day` 过滤
        let period_rows: Vec<UsageRow> = all_rows;
        let matched: Vec<&UsageRow> = period_rows
            .iter()
            .filter(|r| {
                (effective_key.is_empty() || r.caller_key_id == effective_key) && f.keeps(r)
            })
            .collect();

        // 与上游 `Ledger` 一致：total 和 by/through/direct 覆盖所有匹配行，rows 只是当页切片
        let total = matched.len();
        let mut sum = TotalsAcc::default();
        let mut through = TotalsAcc::default();
        let mut direct = TotalsAcc::default();
        let mut reported = TotalsAcc::default();
        for r in &matched {
            sum.add(r);
            match r.via().as_str() {
                SOURCE_GATEWAY => through.add(r),
                SOURCE_SESSION => direct.add(r),
                SOURCE_REPORTED => reported.add(r),
                _ => {}
            }
        }

        // `by` 分组（维度本身被 pick 时上游 `Without` 会去掉该 pick；这里对分组按所有匹配行给出真实分布，
        // 受限 Key 因 effective_key 已限定，by.callerKey 只会有自己的 Key）
        let mut by = Map::new();
        by.insert("agent".to_string(), json!(group_shares(&matched, |r| r.agent.clone())));
        by.insert("model".to_string(), json!(group_shares(&matched, |r| r.model.clone())));
        by.insert("provider".to_string(), json!(group_shares(&matched, |r| r.provider.clone())));
        by.insert("modelAt".to_string(), json!(group_shares(&matched, |r| {
            if r.provider.is_empty() { r.model.clone() } else { format!("{} · {}", r.model, r.provider) }
        })));
        by.insert("account".to_string(), json!(group_shares(&matched, |r| r.effective_account())));
        by.insert("callerKey".to_string(), json!(group_shares(&matched, |r| {
            if r.caller_key_id.is_empty() {
                "none".to_string()
            } else {
                r.caller_key_id.clone()
            }
        })));
        if held {
            if let Some(Value::Array(arr)) = by.get_mut("callerKey") {
                arr.retain(|g| g.get("id").and_then(Value::as_str) == Some(effective_key.as_str()));
            }
        }

        // `callerKeys` 分组（上游 Group.CallerKeyID：无 Key 为 ""；OwnPage 对 held key 只保留自己的）
        let mut caller_keys = group_shares(&matched, |r| r.caller_key_id.clone());
        if held {
            caller_keys.retain(|g| {
                g.get("id").and_then(Value::as_str) == Some(effective_key.as_str())
            });
        }

        // 分页行按时间倒序（最新在前）
        let mut sorted_refs: Vec<&UsageRow> = matched.clone();
        sorted_refs.sort_by(|a, b| b.t_ns.cmp(&a.t_ns).then_with(|| b.seq.cmp(&a.seq)).then_with(|| a.id.cmp(&b.id)));
        let offset = (rq.offset.max(0)) as usize;
        let page_slice: Vec<Value> = if offset >= sorted_refs.len() {
            Vec::new()
        } else {
            sorted_refs
                .iter()
                .skip(offset)
                .take(limit)
                .map(|r| r.to_row_json())
                .collect()
        };

        let purposes: Vec<String> = {
            let mut set: Vec<String> = Vec::new();
            for r in &period_rows {
                if effective_key.is_empty() || r.caller_key_id == effective_key {
                    let p = r.effective_purpose();
                    if !set.contains(&p) {
                        set.push(p);
                    }
                }
            }
            set.sort();
            set
        };

        let mut resp = Map::new();
        resp.insert("period".to_string(), json!(rq.period));
        resp.insert("rows".to_string(), Value::Array(page_slice));
        resp.insert("offset".to_string(), json!(offset));
        resp.insert("limit".to_string(), json!(limit));
        resp.insert("total".to_string(), json!(total));
        resp.insert("bucket".to_string(), json!("day"));
        resp.insert("series".to_string(), json!([]));
        resp.insert("by".to_string(), Value::Object(by));
        resp.insert("through".to_string(), through.to_json());
        resp.insert("direct".to_string(), direct.to_json());
        resp.insert("reported".to_string(), reported.to_json());
        resp.insert("callerKeys".to_string(), json!(caller_keys));
        let agents_menu: Vec<Value> = group_shares(&matched, |r| r.agent.clone());
        let providers_menu: Vec<Value> = group_shares(&matched, |r| r.provider.clone());
        resp.insert("agents".to_string(), json!(agents_menu));
        resp.insert("providers".to_string(), json!(providers_menu));
        resp.insert("purposes".to_string(), json!(purposes));
        resp.insert("day".to_string(), json!(f.day));
        merge_totals_json(&mut resp, &sum);
        HttpReply::new(200, Value::Object(resp))
    }

    // -----------------------------------------------------------------------
    // POST /v1/magpie/usage/requests —— 外部上报（上游 `usageIngest`）
    // -----------------------------------------------------------------------

    pub fn post_usage_ingest(
        &self,
        body: &[u8],
        content_type: &str,
        now_unix_ms: i64,
        caller: &CallerIdentity,
    ) -> HttpReply {
        let guard = match lock_conn(&self.conn) {
            Ok(g) => g,
            Err(e) => return write_error_reply(500, &e.to_string(), None, None),
        };
        ingest_reported(&guard, body, content_type, now_unix_ms, caller)
    }

    // -----------------------------------------------------------------------
    // GET /v1/magpie/quotas/history —— 配额/余额历史曲线（含断网失败区间 source="cache"+reason）
    // -----------------------------------------------------------------------

    pub fn record_quota_observation(
        &self,
        q: &QuotaInput,
        now_unix: i64,
    ) -> Result<RecordHistoryOutcome, LedgerError> {
        let guard = lock_conn(&self.conn)?;
        record_quota_observation(&guard, q, now_unix)
    }

    pub fn get_quota_history(
        &self,
        raw_query: &str,
        now_unix: i64,
        caller: &CallerIdentity,
    ) -> HttpReply {
        if !caller.allowed_read() {
            return write_error_reply(403, USAGE_REFUSED, None, None);
        }
        if caller.is_held() {
            return refuse_held_reply(
                "this gateway key is held to a budget, models or accounts, so it is told nothing of this magpie's accounts: GET /v1/magpie/limit tells it its own limit",
            );
        }
        let q = RawQuery::parse(raw_query);
        for k in q.ordered_keys() {
            if !["provider", "user", "kind", "window", "period", "step", "since", "until"].contains(&k.as_str()) {
                return ParamError::new(
                    k.clone(),
                    format!("unknown query parameter {k:?}: this endpoint takes provider, user, kind, window, period, step"),
                )
                .to_reply();
            }
        }
        let provider = q.get("provider");
        if provider.is_empty() {
            return ParamError::new("provider", "provider is required").to_reply();
        }
        let kind = {
            let k = q.get("kind");
            if k.is_empty() {
                "quota".to_string()
            } else {
                if k != "quota" && k != "balance" {
                    return ParamError::new("kind", format!("kind {k:?} is not quota or balance")).to_reply();
                }
                k
            }
        };
        let period = if q.has("period") {
            match period_param(&q) {
                Ok(p) => p,
                Err(pe) => return pe.to_reply(),
            }
        } else {
            PeriodSpec::Week
        };
        let mut step_secs: i64 = 3600;
        let step_s = q.get("step");
        if !step_s.is_empty() {
            match step_s.parse::<i64>() {
                Ok(n) if n > 0 && n <= 86_400 => step_secs = n,
                _ => {
                    return ParamError::new(
                        "step",
                        format!("step {step_s:?} is not a whole number of seconds in 1..=86400"),
                    )
                    .to_reply()
                }
            }
        }

        let now_ns = now_unix.saturating_mul(1_000_000_000);
        let mut since_unix = period
            .since_ns(now_ns)
            .map(|ns| ns.div_euclid(1_000_000_000))
            .unwrap_or(now_unix - 30 * 86_400);
        let mut until_unix = period
            .until_ns(now_ns)
            .map(|ns| ns.div_euclid(1_000_000_000))
            .unwrap_or(now_unix);
        for (field, target) in [("since", &mut since_unix), ("until", &mut until_unix)] {
            let raw = q.get(field);
            if raw.is_empty() {
                continue;
            }
            if let Ok(v) = raw.parse::<i64>() {
                if !(0..=253_402_300_799).contains(&v) {
                    return ParamError::new(
                        field,
                        format!("{field} {raw:?} is outside unix seconds 0..=253402300799"),
                    )
                    .to_reply();
                }
                *target = v;
            } else if let Some(ns) = super::parse_rfc3339_ns(&raw) {
                *target = ns.div_euclid(1_000_000_000);
            }
        }
        if since_unix >= until_unix {
            return ParamError::new("since", "since must be before until").to_reply();
        }

        let guard = match lock_conn(&self.conn) {
            Ok(g) => g,
            Err(e) => return write_error_reply(500, &e.to_string(), None, None),
        };
        // 若未给 user，自动取该 provider 最近有读数的账户（常见单账户卡片便利参数；给了 user 则精确按 provider|lower(user)）
        let mut user = q.get("user");
        if user.is_empty() {
            let found: Option<String> = guard
                .query_row(
                    "SELECT user FROM quota_history WHERE provider = ?1 ORDER BY at_unix DESC LIMIT 1",
                    [provider.as_str()],
                    |r| r.get(0),
                )
                .ok()
                .or_else(|| {
                    guard
                        .query_row(
                            "SELECT user FROM quota_misses WHERE provider = ?1 ORDER BY id DESC LIMIT 1",
                            [provider.as_str()],
                            |r| r.get(0),
                        )
                        .ok()
                });
            if let Some(u) = found {
                user = u;
            }
        }

        let mut window_key = q.get("window");
        if kind == "quota" && window_key.is_empty() {
            let found: Option<String> = guard
                .query_row(
                    "SELECT window_key FROM quota_history WHERE provider = ?1 ORDER BY at_unix DESC LIMIT 1",
                    [provider.as_str()],
                    |r| r.get(0),
                )
                .ok();
            window_key = found.unwrap_or_else(|| "default".to_string());
        }

        match quota_history_bundle(
            &guard,
            &provider,
            &user,
            &window_key,
            &kind,
            since_unix,
            until_unix,
            step_secs,
        ) {
            Ok(mut bundle) => {
                if let Value::Object(ref mut m) = bundle {
                    m.insert("period".to_string(), json!(period));
                }
                HttpReply::new(200, bundle)
            }
            Err(e) => write_error_reply(500, &e.to_string(), None, None),
        }
    }

    /// 上游原生 `GET /v1/magpie/quotas/history`（`days`/`provider`/`user`，`{"object":"list","data":[...]}`，
    /// `now_unix` 参数单位为 **Unix 秒**；附 `series` 诚实曲线 `source` 与 `reason` 扩展字段）。
    pub fn get_quotas_history(
        &self,
        raw_query: &str,
        now_unix: i64,
        caller: &CallerIdentity,
    ) -> HttpReply {
        let guard = match lock_conn(&self.conn) {
            Ok(g) => g,
            Err(e) => return write_error_reply(500, &e.to_string(), None, None),
        };
        super::history::quotas_history_list(&guard, raw_query, now_unix, caller)
    }

    // -----------------------------------------------------------------------
    // 配额/余额告警与签到告警持久去重（SQLite 后端）
    // -----------------------------------------------------------------------

    pub fn check_quota_alerts(
        &self,
        qs: &[QuotaAlertAccount],
        pct: i64,
        bal: f64,
        now_unix: i64,
    ) -> Result<Vec<QuotaAlert>, LedgerError> {
        let guard = lock_conn(&self.conn)?;
        check_quota_alerts_db(&guard, qs, pct, bal, now_unix)
    }

    pub fn check_checkin_alerts(
        &self,
        candidates: &[CheckinCandidate],
        now_unix: i64,
    ) -> Result<Vec<CheckinAlert>, LedgerError> {
        let guard = lock_conn(&self.conn)?;
        check_checkin_alerts_db(&guard, candidates, now_unix)
    }

    // -----------------------------------------------------------------------
    // Feed 游标维护（30 天墓碑清理、feed journal 重置）
    // -----------------------------------------------------------------------

    /// 清理超过 `FEED_KEEP_SECS`（30 天）的墓碑并推进 `floor`；早于 `floor` 的游标后续返回 410 `cursor_expired`。
    pub fn prune_tombstones(&self, now_unix: i64) -> Result<usize, LedgerError> {
        let guard = lock_conn(&self.conn)?;
        super::store::prune_tombstones(&guard, now_unix)
    }

    /// 模拟 `usage-feed.jsonl` 丢失/重建：新 `epoch`、游标序列归零；旧 epoch 游标返回 410 `cursor_reset`。
    pub fn reset_feed_journal(&self) -> Result<(), LedgerError> {
        let guard = lock_conn(&self.conn)?;
        reset_feed_journal(&guard)
    }

    pub fn meta_value(&self, key: &str) -> Result<Option<String>, LedgerError> {
        let guard = lock_conn(&self.conn)?;
        Ok(meta_get(&guard, key))
    }

    pub fn insert_raw_ledger_row(&self, row: &UsageRow, now_unix_ms: i64) -> Result<i64, LedgerError> {
        let guard = lock_conn(&self.conn)?;
        insert_ledger_row(&guard, row, now_unix_ms)
    }

    /// 直接为测试构造外部会话行并保留进 `detached_usage_facts` + `kept-calls/`（避免依赖内部私有方法）。
    pub fn allocate_manual_row_id(&self, label: &str) -> String {
        format!("u_{}", &sha256_hex(format!("{label}:{}", random_hex(4)).as_bytes())[..20])
    }

    pub fn bump_manual_seq(&self) -> Result<i64, LedgerError> {
        let guard = lock_conn(&self.conn)?;
        alloc_seq(&guard)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<(), LedgerError> {
        let guard = lock_conn(&self.conn)?;
        meta_set(&guard, key, value)
    }
}
