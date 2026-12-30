//! POST `/v1/magpie/usage/requests` 外部用量上报（COMP-23 子任务 4 的写侧 + CC/MG 对齐）。
//!
//! 逐行对应 Magpie `internal/gateway/usage_ingest.go`（全文 400 行）与 `internal/usage/reported.go`：
//! - 权限/媒体类型/大小边界顺序：非本机未共享 403 → 浏览器无网关 Key 403 → `heldKey` 预算/模型/账户受限 403 →
//!   非 `application/json` 415 → 体 >32 MiB 413。
//! - 请求体可以是单个对象或数组；数组空则 400，条数 >5000 则 400；字段白名单按字典序首个未知字段报错
//!   （`index` 为记录在数组中的下标，`0..N`；整包错误 `index` 省略）。
//! - 必填 `rid`、`agent`、`provider`、`model`、`t`、`status`（注意：`status` 在上游 `usage_ingest.go:377` 是
//!   `whole("status", 599, true)` 必填 100..=599！）。`t` 须在 `2000-01-01T00:00:00Z` 之后且不超前本机时间 1 小时。
//! - `cache_write_1h <= cache_write`；`first_text_ms <= ms` 且 `first_text_ms >= ttft_ms`（当二者非零）；
//!   `flow_ms <= ms*10/8+1`（整数运算）；token 单项 ≤100,000,000；`ms`/`ttft_ms` 等 ≤86,400,000；`cost` ∈ `[0,10000]` USD。
//! - **整批原子性**：全部记录校验通过才进入写库事务；任意一条坏则整批 400，一条都不写。
//! - **幂等跳过**：`rid` 已在上游 reported 账本中（跨重启持久，因为存 SQLite）或同批次内重复 → `skipped`；
//!   批次内第一条仍是 `accepted`。写入 `source="reported"`，清空 `caller_key_id`/`caller_key_name`（上游 `reported.go:127`
//!   明确清空，使外部上报**绝不占用任何网关 Key 的预算、配额、窗口或告警**）。

use std::collections::{BTreeSet, HashSet};

use rusqlite::Connection;
use serde_json::{json, Map, Value};

use super::store::insert_reported_records_tx;
use super::{
    format_rfc3339_ns, parse_rfc3339_ns, write_error_reply, CallerIdentity, HttpReply, LedgerError,
    USAGE_REFUSED,
};

pub const INGEST_MAX_BODY: usize = 32 << 20;
pub const INGEST_MAX_RECORDS: usize = 5000;
pub const INGEST_MAX_TOKENS: i64 = 100_000_000;
pub const INGEST_MAX_MILLIS: i64 = 86_400_000;
pub const INGEST_MAX_COST: f64 = 10_000.0;
pub const INGEST_MAX_TEXT: usize = 256;
pub const INGEST_FUTURE_SECS: i64 = 3600;
pub const INGEST_EARLIEST_SECS: i64 = 946_684_800; // 2000-01-01T00:00:00Z UTC
pub const INGEST_ERR_MAX_BYTES: usize = 4096;

pub const INGEST_FIELDS: [&str; 24] = [
    "t",
    "agent",
    "provider",
    "model",
    "req",
    "served",
    "in",
    "out",
    "cache_read",
    "cache_write",
    "cache_write_1h",
    "reasoning",
    "ms",
    "ttft_ms",
    "first_text_ms",
    "flow_ms",
    "status",
    "rid",
    "cost",
    "effort",
    "session",
    "err",
    "providerAccount",
    "providerKeyName",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestFault {
    /// 数组内记录的下标；整包（body 级别）错误为 `-1`（响应中省略 `index`）。
    pub index: i64,
    pub field: String,
    pub detail: String,
}

impl IngestFault {
    pub fn message(&self) -> String {
        format!("record {}: {}: {}", self.index, self.field, self.detail)
    }

    pub fn to_reply(&self) -> HttpReply {
        let mut v = Map::new();
        v.insert("message".to_string(), json!(self.message()));
        v.insert("type".to_string(), json!("invalid_request_error"));
        v.insert("param".to_string(), json!(self.field));
        if self.index >= 0 {
            v.insert("index".to_string(), json!(self.index));
        }
        HttpReply::new(
            400,
            Value::Object(Map::from_iter([("error".to_string(), Value::Object(v))])),
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReportedRecord {
    pub rid: String,
    pub agent: String,
    pub provider: String,
    pub model: String,
    pub req: String,
    pub served: String,
    pub effort: String,
    pub session: String,
    pub provider_account: String,
    pub provider_key_name: String,
    pub err: String,
    pub t_ns: i64,
    pub t_rfc3339: String,
    pub input: i64,
    pub output: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub cache_write_1h: i64,
    pub reasoning: i64,
    pub ms: i64,
    pub ttft_ms: i64,
    pub first_text_ms: i64,
    pub flow_ms: i64,
    pub status: u16,
    pub cost: Option<f64>,
}

fn field_text(
    obj: &Map<String, Value>,
    k: &str,
    need: bool,
    idx: usize,
) -> Result<String, IngestFault> {
    let i = idx as i64;
    let Some(v) = obj.get(k) else {
        if need {
            return Err(IngestFault {
                index: i,
                field: k.to_string(),
                detail: "required".to_string(),
            });
        }
        return Ok(String::new());
    };
    if v.is_null() {
        if need {
            return Err(IngestFault {
                index: i,
                field: k.to_string(),
                detail: "required".to_string(),
            });
        }
        return Ok(String::new());
    }
    let Some(s) = v.as_str() else {
        return Err(IngestFault {
            index: i,
            field: k.to_string(),
            detail: "must be a string".to_string(),
        });
    };
    let s = s.trim();
    if need && s.is_empty() {
        return Err(IngestFault {
            index: i,
            field: k.to_string(),
            detail: "required".to_string(),
        });
    }
    if k != "err" && s.chars().count() > INGEST_MAX_TEXT {
        return Err(IngestFault {
            index: i,
            field: k.to_string(),
            detail: format!("longer than {INGEST_MAX_TEXT} characters"),
        });
    }
    if k != "err" && s.chars().any(|c| (c as u32) < 0x20 || (c as u32) == 0x7f) {
        return Err(IngestFault {
            index: i,
            field: k.to_string(),
            detail: "has a control character".to_string(),
        });
    }
    Ok(s.to_string())
}

fn field_whole(
    obj: &Map<String, Value>,
    k: &str,
    max: i64,
    need: bool,
    idx: usize,
) -> Result<i64, IngestFault> {
    let i = idx as i64;
    let Some(v) = obj.get(k) else {
        if need {
            return Err(IngestFault {
                index: i,
                field: k.to_string(),
                detail: "required".to_string(),
            });
        }
        return Ok(0);
    };
    if v.is_null() {
        if need {
            return Err(IngestFault {
                index: i,
                field: k.to_string(),
                detail: "required".to_string(),
            });
        }
        return Ok(0);
    }
    // 字符串、布尔、浮点表示（如 1.5 或 1e0）都不是整数字面量；serde_json 整数 Number 的 as_i64 才返回 Some
    let Some(x) = v.as_i64() else {
        if v.is_string() || !v.is_number() {
            return Err(IngestFault {
                index: i,
                field: k.to_string(),
                detail: "must be a number".to_string(),
            });
        }
        return Err(IngestFault {
            index: i,
            field: k.to_string(),
            detail: "must be a whole number".to_string(),
        });
    };
    if x < 0 {
        return Err(IngestFault {
            index: i,
            field: k.to_string(),
            detail: "must not be negative".to_string(),
        });
    }
    if x > max {
        return Err(IngestFault {
            index: i,
            field: k.to_string(),
            detail: format!("over {max}, more than one call can be"),
        });
    }
    Ok(x)
}

pub fn parse_reported_value(idx: usize, val: &Value, now_unix_secs: i64) -> Result<ReportedRecord, IngestFault> {
    let i = idx as i64;
    let Some(obj) = val.as_object() else {
        return Err(IngestFault {
            index: i,
            field: "record".to_string(),
            detail: "not a JSON object".to_string(),
        });
    };
    // 上游按排序后的字段名报错，保证同一 body 每次点名同一个字段
    let mut keys: BTreeSet<&str> = BTreeSet::new();
    for k in obj.keys() {
        keys.insert(k.as_str());
    }
    for k in keys {
        if !INGEST_FIELDS.contains(&k) {
            return Err(IngestFault {
                index: i,
                field: k.to_string(),
                detail: format!(
                    "not a field a reported record takes ({})",
                    INGEST_FIELDS.join(", ")
                ),
            });
        }
    }

    let rid = field_text(obj, "rid", true, idx)?;
    let agent = field_text(obj, "agent", true, idx)?;
    let provider = field_text(obj, "provider", true, idx)?;
    let model = field_text(obj, "model", true, idx)?;
    let req = field_text(obj, "req", false, idx)?;
    let served = field_text(obj, "served", false, idx)?;
    let effort = field_text(obj, "effort", false, idx)?;
    let session = field_text(obj, "session", false, idx)?;
    let provider_account = field_text(obj, "providerAccount", false, idx)?;
    let provider_key_name = field_text(obj, "providerKeyName", false, idx)?;
    let mut err = field_text(obj, "err", false, idx)?;
    if err.len() > INGEST_ERR_MAX_BYTES {
        let mut cut = INGEST_ERR_MAX_BYTES;
        while cut > 0 && !err.is_char_boundary(cut) {
            cut -= 1;
        }
        err.truncate(cut);
    }

    let Some(t_val) = obj.get("t").filter(|v| !v.is_null()) else {
        return Err(IngestFault {
            index: i,
            field: "t".to_string(),
            detail: "required".to_string(),
        });
    };
    let Some(ts) = t_val.as_str() else {
        return Err(IngestFault {
            index: i,
            field: "t".to_string(),
            detail: "must be an RFC 3339 time, as a string".to_string(),
        });
    };
    let Some(when_ns) = parse_rfc3339_ns(ts) else {
        return Err(IngestFault {
            index: i,
            field: "t".to_string(),
            detail: "must be an RFC 3339 time (2026-10-13T08:00:00Z)".to_string(),
        });
    };
    let future_bound_ns = (now_unix_secs + INGEST_FUTURE_SECS).saturating_mul(1_000_000_000);
    if when_ns > future_bound_ns {
        return Err(IngestFault {
            index: i,
            field: "t".to_string(),
            detail: "is in the future".to_string(),
        });
    }
    let earliest_ns = INGEST_EARLIEST_SECS * 1_000_000_000;
    if when_ns < earliest_ns {
        return Err(IngestFault {
            index: i,
            field: "t".to_string(),
            detail: "is before 2000-01-01T00:00:00Z, the earliest a call may be dated".to_string(),
        });
    }

    let input = field_whole(obj, "in", INGEST_MAX_TOKENS, false, idx)?;
    let output = field_whole(obj, "out", INGEST_MAX_TOKENS, false, idx)?;
    let cache_read = field_whole(obj, "cache_read", INGEST_MAX_TOKENS, false, idx)?;
    let cache_write = field_whole(obj, "cache_write", INGEST_MAX_TOKENS, false, idx)?;
    let cache_write_1h = field_whole(obj, "cache_write_1h", INGEST_MAX_TOKENS, false, idx)?;
    let reasoning = field_whole(obj, "reasoning", INGEST_MAX_TOKENS, false, idx)?;

    if cache_write_1h > cache_write {
        return Err(IngestFault {
            index: i,
            field: "cache_write_1h".to_string(),
            detail: "more than cache_write, which counts it".to_string(),
        });
    }

    let ms = field_whole(obj, "ms", INGEST_MAX_MILLIS, false, idx)?;
    let ttft_ms = field_whole(obj, "ttft_ms", INGEST_MAX_MILLIS, false, idx)?;
    let first_text_ms = field_whole(obj, "first_text_ms", INGEST_MAX_MILLIS, false, idx)?;
    let has_ms = obj.get("ms").map(|v| !v.is_null()).unwrap_or(false);
    if has_ms && first_text_ms > ms {
        return Err(IngestFault {
            index: i,
            field: "first_text_ms".to_string(),
            detail: "after ms, the end of the call it is in".to_string(),
        });
    }
    if ttft_ms > 0 && first_text_ms > 0 && first_text_ms < ttft_ms {
        return Err(IngestFault {
            index: i,
            field: "first_text_ms".to_string(),
            detail: "before ttft_ms: the first text is content too, so it can't come before the first content"
                .to_string(),
        });
    }

    let flow_ms = field_whole(obj, "flow_ms", INGEST_MAX_MILLIS, false, idx)?;
    if has_ms && flow_ms > ms * 10 / 8 + 1 {
        return Err(IngestFault {
            index: i,
            field: "flow_ms".to_string(),
            detail: "over ms×10/8: the content took longer to come than the call took".to_string(),
        });
    }

    let st = field_whole(obj, "status", 599, true, idx)?;
    if st < 100 {
        return Err(IngestFault {
            index: i,
            field: "status".to_string(),
            detail: "must be an HTTP status, 100 to 599".to_string(),
        });
    }

    let mut cost: Option<f64> = None;
    if let Some(cv) = obj.get("cost").filter(|v| !v.is_null()) {
        if !cv.is_number() {
            return Err(IngestFault {
                index: i,
                field: "cost".to_string(),
                detail: "must be a number of USD".to_string(),
            });
        }
        let Some(c) = cv.as_f64() else {
            return Err(IngestFault {
                index: i,
                field: "cost".to_string(),
                detail: "must be a number of USD".to_string(),
            });
        };
        if !c.is_finite() || c < 0.0 {
            return Err(IngestFault {
                index: i,
                field: "cost".to_string(),
                detail: "must not be negative".to_string(),
            });
        }
        if c > INGEST_MAX_COST {
            return Err(IngestFault {
                index: i,
                field: "cost".to_string(),
                detail: format!("over {INGEST_MAX_COST:.0} USD, more than one call can cost"),
            });
        }
        cost = Some(c);
    }

    Ok(ReportedRecord {
        rid,
        agent,
        provider,
        model,
        req,
        served,
        effort,
        session,
        provider_account,
        provider_key_name,
        err,
        t_ns: when_ns,
        t_rfc3339: format_rfc3339_ns(when_ns),
        input,
        output,
        cache_read,
        cache_write,
        cache_write_1h,
        reasoning,
        ms,
        ttft_ms,
        first_text_ms,
        flow_ms,
        status: st as u16,
        cost,
    })
}

/// 上游 `parseIngest`：接受单个 JSON 对象或数组；返回按输入顺序排列的校验后记录。
pub fn parse_ingest_records(body: &[u8], now_unix_secs: i64) -> Result<Vec<ReportedRecord>, IngestFault> {
    let trimmed_str = std::str::from_utf8(body).ok().map(str::trim);
    let Some(ts) = trimmed_str else {
        return Err(IngestFault {
            index: -1,
            field: "body".to_string(),
            detail: "send a JSON record, or an array of them".to_string(),
        });
    };
    if ts.starts_with('[') {
        let raws: Result<Vec<Value>, _> = serde_json::from_str(ts);
        let Ok(raws) = raws else {
            return Err(IngestFault {
                index: -1,
                field: "body".to_string(),
                detail: "not a JSON array of records".to_string(),
            });
        };
        if raws.is_empty() {
            return Err(IngestFault {
                index: -1,
                field: "body".to_string(),
                detail: "the array has no records".to_string(),
            });
        }
        if raws.len() > INGEST_MAX_RECORDS {
            return Err(IngestFault {
                index: -1,
                field: "body".to_string(),
                detail: format!(
                    "{} records: send at most {INGEST_MAX_RECORDS} a post",
                    raws.len()
                ),
            });
        }
        let mut out = Vec::with_capacity(raws.len());
        for (i, raw) in raws.iter().enumerate() {
            out.push(parse_reported_value(i, raw, now_unix_secs)?);
        }
        Ok(out)
    } else if ts.starts_with('{') {
        let v: Value = match serde_json::from_str(ts) {
            Ok(v) => v,
            Err(_) => {
                return Err(IngestFault {
                    index: 0,
                    field: "record".to_string(),
                    detail: "not a JSON object".to_string(),
                })
            }
        };
        Ok(vec![parse_reported_value(0, &v, now_unix_secs)?])
    } else {
        Err(IngestFault {
            index: -1,
            field: "body".to_string(),
            detail: "send a JSON record, or an array of them".to_string(),
        })
    }
}

fn media_type_is_json(content_type: &str) -> bool {
    if content_type.trim().is_empty() {
        return false;
    }
    let mut parts = content_type.split(';');
    let Some(mt) = parts.next() else {
        return false;
    };
    if mt.trim().to_lowercase() != "application/json" {
        return false;
    }
    // mime.ParseMediaType 校验分号后的参数语法：每个非空参数须有 `key=value` 形状
    for param in parts {
        let p = param.trim();
        if p.is_empty() {
            return false;
        }
        if !p.contains('=') {
            return false;
        }
    }
    true
}

/// 完整 POST 上报处理入口（传入 `store.rs` 中 `LedgerStore` 的 `&Connection`）：
/// 纯校验完成后在单个 SQLite `IMMEDIATE` 事务内完成查重与写入。
pub fn ingest_reported(
    conn: &Connection,
    body: &[u8],
    content_type: &str,
    now_unix_ms: i64,
    caller: &CallerIdentity,
) -> HttpReply {
    if !caller.allowed_read() {
        return write_error_reply(403, USAGE_REFUSED, None, None);
    }
    if caller.from_browser && caller.key_id.is_empty() {
        return write_error_reply(
            403,
            "a browser page may report usage only with an enabled magpie gateway key (Authorization: Bearer <key>): a page has no say in what this computer's usage counts",
            None,
            None,
        );
    }
    if caller.is_held() {
        return write_error_reply(
            403,
            "this gateway key is held to a budget, models or accounts, so it may not report usage",
            None,
            None,
        );
    }
    if !media_type_is_json(content_type) {
        return write_error_reply(
            415,
            "send the records as JSON, with Content-Type: application/json",
            None,
            None,
        );
    }
    if body.len() > INGEST_MAX_BODY {
        // writeErrorSaid 在非 holdWriter 下给 413 附上容量说明提示
        let msg = format!(
            "the body is over {INGEST_MAX_BODY} bytes: send at most {INGEST_MAX_RECORDS} records a post — This is a request-body byte limit, not the model's context: compact the conversation (/compact in Codex or Claude Code), or start a new one with a short summary; fewer images or smaller tool results also help."
        );
        return write_error_reply(413, &msg, None, None);
    }
    let now_secs = now_unix_ms.div_euclid(1000);
    let recs = match parse_ingest_records(body, now_secs) {
        Ok(r) => r,
        Err(fault) => return fault.to_reply(),
    };
    let write_res: Result<Vec<bool>, LedgerError> =
        insert_reported_records_tx(conn, &recs, now_unix_ms);
    match write_res {
        Ok(took) => {
            let mut accepted = 0usize;
            let mut skipped = 0usize;
            let mut records = Vec::with_capacity(recs.len());
            for (i, (rec, ok)) in recs.iter().zip(took.iter()).enumerate() {
                let status_str = if *ok {
                    accepted += 1;
                    "accepted"
                } else {
                    skipped += 1;
                    "skipped"
                };
                records.push(json!({
                    "index": i,
                    "rid": rec.rid,
                    "status": status_str,
                }));
            }
            HttpReply::new(
                200,
                json!({
                    "accepted": accepted,
                    "skipped": skipped,
                    "records": records,
                }),
            )
        }
        Err(e) => write_error_reply(
            500,
            &format!("the records could not be written: {e}"),
            None,
            None,
        ),
    }
}

/// 报告去重辅助（纯函数，测试可用）：给定已上报 rid 集合与一批 rid，返回每个是否首次。
pub fn first_time_rids<I, S>(already: &HashSet<String>, rids: I) -> Vec<bool>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut batch: HashSet<String> = HashSet::new();
    rids.into_iter()
        .map(|r| {
            let r = r.as_ref();
            if r.is_empty() || already.contains(r) || !batch.insert(r.to_string()) {
                false
            } else {
                true
            }
        })
        .collect()
}
