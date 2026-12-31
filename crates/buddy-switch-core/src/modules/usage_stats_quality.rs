//! A4 质量账本：按「模型 × 账号」聚合请求记录（纯函数 + 存储入口）。
//!
//! ## 两个数据源（第三轮合并）
//! 1. **usage_records**：`usage_stats/records.json`（客户端会话导入的请求级记录，
//!    含 statusCode / errorMessage / latencyMs / tokens / totalCostUsd）。
//! 2. **gateway_logs**：主网关 append-only 用量流水
//!    `<store_dir>/gateway_usage/<YYYY-MM-DD>.jsonl`（`RequestLog::record` 写入，
//!    是环形缓冲 `gateway_logs.json` 的持久化事实表；字段为 account/accountUid/model/
//!    status/promptTokens/completionTokens/cachedTokens/credit/ts）。
//!
//! 两源按同一 `(model, account)` 分组键合并，每组追加 `sources` 与 `sourceCounts`。
//!
//! ## 诚实边界（不造假）
//! - gateway 流水**刻意裁剪**了 `latencyMs` / `error` / USD 成本（`credit` 是上游积分，
//!   非 USD，不做汇率换算）：gateway-only 组 `avgLatencyMs=0`、`topError=null`、
//!   `estimatedCostUsd="0.000000"`；这些维度只能由 usage_records 源覆盖。
//! - 环形 `gateway_logs.json`（缺省仅 200 条滚动窗口，含 latency/error）未纳入 30 天聚合，
//!   以免与持久流水对同一请求重复计数；如需延迟/错误 enrichment 可后续按 ts+accountUid+model
//!   匹配回填。
//! - 两源来自不同管线、无共享请求 id，合并为**相加口径**（不做跨源去重）；同一物理请求
//!   若既被客户端会话导入又经过网关，可能在两源各计一次。
//!
//! success：`statusCode < 400`；failed：`>= 400`；status 缺失/不可解析记为未判定
//! （计入 total，但不计 success/failed，successRate 因此如实偏低）。

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{json, Value};

use super::usage_stats_model::{money6, now_ms, UsageRecord, UsageStore};

const DEFAULT_DAYS: u32 = 30;
const MAX_DAYS: u32 = 3650;

/// 数据来源标记（输出到 `sources` / `sourceCounts`）。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    UsageRecords,
    GatewayLogs,
}

impl Source {
    fn key(self) -> &'static str {
        match self {
            Source::UsageRecords => "usage_records",
            Source::GatewayLogs => "gateway_logs",
        }
    }
}

/// 归一化后的请求行（两源共用同一聚合器）。
struct QRow {
    ts_ms: i64,
    model: String,
    account: String,
    account_name: String,
    status_code: u32,
    judged: bool,
    latency_ms: Option<u64>,
    tokens: u64,
    cost_usd: f64,
    error: Option<String>,
    source: Source,
}

impl QRow {
    fn from_usage(record: &UsageRecord) -> Self {
        QRow {
            ts_ms: record.created_at,
            model: record.model.clone(),
            account: record.provider_id.clone(),
            account_name: record.provider_name.clone(),
            status_code: record.status_code,
            judged: true,
            latency_ms: record.latency_ms,
            tokens: super::usage_stats_aggregate::fresh_input_tokens(record)
                + record.output_tokens
                + record.cache_read_tokens
                + record.cache_creation_tokens,
            cost_usd: record.total_cost_usd,
            error: record.error_message.clone(),
            source: Source::UsageRecords,
        }
    }

    /// 解析 gateway_usage 流水行；缺 ts / model 或行不是对象时返回 None（跳过，不造假）。
    fn from_gateway(entry: &Value) -> Option<Self> {
        let obj = entry.as_object()?;
        let ts_ms = obj.get("ts").and_then(Value::as_i64)?;
        let model = obj
            .get("model")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())?
            .to_string();
        let account = obj
            .get("account")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                obj.get("accountUid")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "unknown".to_string());
        let status_raw = obj.get("status");
        let status_code = status_raw
            .and_then(|v| v.as_u64())
            .map(|n| n as u32)
            .or_else(|| {
                status_raw
                    .and_then(Value::as_str)
                    .and_then(|s| s.trim().parse::<u32>().ok())
            });
        let tokens = |key: &str| obj.get(key).and_then(Value::as_u64).unwrap_or(0);
        Some(QRow {
            ts_ms,
            model,
            account_name: account.clone(),
            account,
            status_code: status_code.unwrap_or(0),
            judged: status_code.is_some(),
            // 持久流水刻意不写 latencyMs / error / USD 成本。
            latency_ms: None,
            tokens: tokens("promptTokens") + tokens("completionTokens") + tokens("cachedTokens"),
            cost_usd: 0.0,
            error: None,
            source: Source::GatewayLogs,
        })
    }
}

#[derive(Default)]
struct Acc {
    model: String,
    account: String,
    account_name: String,
    total: u64,
    success: u64,
    failed: u64,
    latency_sum: u64,
    latency_n: u64,
    tokens: u64,
    cost: f64,
    errors: BTreeMap<String, u64>,
    usage_count: u64,
    gateway_count: u64,
}

impl Acc {
    fn ingest(&mut self, row: &QRow) {
        self.total += 1;
        match row.source {
            Source::UsageRecords => self.usage_count += 1,
            Source::GatewayLogs => self.gateway_count += 1,
        }
        if row.judged {
            if row.status_code < 400 {
                self.success += 1;
            } else {
                self.failed += 1;
                if let Some(error) = row.error.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    *self.errors.entry(error.to_string()).or_insert(0) += 1;
                }
            }
        }
        if let Some(latency) = row.latency_ms {
            self.latency_sum += latency;
            self.latency_n += 1;
        }
        self.tokens += row.tokens;
        if row.cost_usd.is_finite() && row.cost_usd > 0.0 {
            self.cost += row.cost_usd;
        }
        if self.account_name.is_empty() && !row.account_name.is_empty() {
            self.account_name = row.account_name.clone();
        }
    }

    fn top_error(&self) -> Option<&str> {
        // 计数最大；并列时字典序最小（max_by 比较器：计数升序、键降序 ⇒ 小键胜出）。
        self.errors
            .iter()
            .max_by(|(a, ca), (b, cb)| ca.cmp(cb).then_with(|| b.cmp(a)))
            .map(|(error, _)| error.as_str())
    }

    fn sources(&self) -> Vec<&'static str> {
        let mut sources = Vec::new();
        if self.usage_count > 0 {
            sources.push(Source::UsageRecords.key());
        }
        if self.gateway_count > 0 {
            sources.push(Source::GatewayLogs.key());
        }
        sources
    }

    fn to_json(&self) -> Value {
        let success_rate = if self.total > 0 {
            ((self.success as f64 / self.total as f64) * 10000.0).round() / 10000.0
        } else {
            0.0
        };
        let avg_latency = if self.latency_n > 0 {
            (self.latency_sum as f64 / self.latency_n as f64).round() as u64
        } else {
            0
        };
        json!({
            "model": self.model,
            "account": self.account,
            "accountName": self.account_name,
            "totalRequests": self.total,
            "successCount": self.success,
            "failedCount": self.failed,
            "successRate": success_rate,
            "avgLatencyMs": avg_latency,
            "totalTokens": self.tokens,
            "estimatedCostUsd": money6(self.cost),
            "topError": self.top_error(),
            "sources": self.sources(),
            "sourceCounts": {
                "usage_records": self.usage_count,
                "gateway_logs": self.gateway_count,
            }
        })
    }
}

/// 行级聚合核心（纯函数）：按 `model × account` 分组并按最近 `days` 天过滤。
fn aggregate_rows(rows: &[QRow], days: u32, now_ms: i64) -> Value {
    let cutoff = now_ms - days as i64 * 86_400_000;
    let mut groups: BTreeMap<(String, String), Acc> = BTreeMap::new();
    let mut top_usage = 0u64;
    let mut top_gateway = 0u64;

    for row in rows {
        if row.ts_ms < cutoff {
            continue;
        }
        match row.source {
            Source::UsageRecords => top_usage += 1,
            Source::GatewayLogs => top_gateway += 1,
        }
        let key = (row.model.clone(), row.account.clone());
        let acc = groups.entry(key).or_insert_with(|| Acc {
            model: row.model.clone(),
            account: row.account.clone(),
            ..Acc::default()
        });
        acc.ingest(row);
    }

    let mut group_values: Vec<Value> = groups.values().map(Acc::to_json).collect();
    group_values.sort_by(|a, b| {
        b["totalRequests"]
            .as_u64()
            .unwrap_or(0)
            .cmp(&a["totalRequests"].as_u64().unwrap_or(0))
            .then_with(|| a["model"].as_str().unwrap_or("").cmp(b["model"].as_str().unwrap_or("")))
            .then_with(|| a["account"].as_str().unwrap_or("").cmp(b["account"].as_str().unwrap_or("")))
    });

    let mut total_requests = 0u64;
    let mut success_count = 0u64;
    let mut failed_count = 0u64;
    let mut latency_sum = 0u64;
    let mut latency_n = 0u64;
    let mut total_tokens = 0u64;
    let mut total_cost = 0.0f64;
    for group in groups.values() {
        total_requests += group.total;
        success_count += group.success;
        failed_count += group.failed;
        latency_sum += group.latency_sum;
        latency_n += group.latency_n;
        total_tokens += group.tokens;
        total_cost += group.cost;
    }
    let success_rate = if total_requests > 0 {
        ((success_count as f64 / total_requests as f64) * 10000.0).round() / 10000.0
    } else {
        0.0
    };
    let avg_latency = if latency_n > 0 {
        (latency_sum as f64 / latency_n as f64).round() as u64
    } else {
        0
    };
    let mut top_sources = Vec::new();
    if top_usage > 0 {
        top_sources.push(Source::UsageRecords.key());
    }
    if top_gateway > 0 {
        top_sources.push(Source::GatewayLogs.key());
    }

    json!({
        "days": days,
        "generatedAt": now_ms,
        "sources": top_sources,
        "sourceCounts": {
            "usage_records": top_usage,
            "gateway_logs": top_gateway,
        },
        "groups": group_values,
        "totals": {
            "totalRequests": total_requests,
            "successCount": success_count,
            "failedCount": failed_count,
            "successRate": success_rate,
            "avgLatencyMs": avg_latency,
            "totalTokens": total_tokens,
            "estimatedCostUsd": money6(total_cost),
        }
    })
}

/// 仅 usage_records 源（保留旧签名，供既有单测）。生产入口走
/// [`aggregate_quality_with_gateway`]（双源合并），故本函数仅测试编译。
#[cfg(test)]
pub(crate) fn aggregate_quality(records: &[UsageRecord], days: u32, now_ms: i64) -> Value {
    let rows: Vec<QRow> = records.iter().map(QRow::from_usage).collect();
    aggregate_rows(&rows, days, now_ms)
}

/// 合并 usage_records + gateway_usage 流水（纯函数，gateway_entries 为原始 JSON 行）。
pub(crate) fn aggregate_quality_with_gateway(
    records: &[UsageRecord],
    gateway_entries: &[Value],
    days: u32,
    now_ms: i64,
) -> Value {
    let mut rows: Vec<QRow> = records.iter().map(QRow::from_usage).collect();
    rows.extend(gateway_entries.iter().filter_map(QRow::from_gateway));
    aggregate_rows(&rows, days, now_ms)
}

/// 只读加载主网关持久用量流水 `<store_dir>/gateway_usage/*.jsonl`（逐行容错）。
fn load_gateway_usage_entries() -> Vec<Value> {
    let dir: PathBuf = crate::modules::config::store_dir().join("gateway_usage");
    let Ok(read_dir) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for item in read_dir.flatten() {
        let path = item.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("jsonl") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if let Ok(value) = serde_json::from_str::<Value>(line) {
                entries.push(value);
            }
        }
    }
    entries
}

/// 存储入口：`{ days?: u32 }`（默认 30，clamp 1..=3650）。
pub(crate) fn build_quality_ledger(store: &UsageStore, payload: Value) -> Result<Value, String> {
    let days = payload
        .get("days")
        .and_then(Value::as_u64)
        .map(|value| value as u32)
        .unwrap_or(DEFAULT_DAYS)
        .clamp(1, MAX_DAYS);
    let snapshot = store.load_records_arc();
    let gateway_entries = load_gateway_usage_entries();
    Ok(aggregate_quality_with_gateway(
        &snapshot.records,
        &gateway_entries,
        days,
        now_ms(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::usage_stats_model::{now_ms, UsageRecord};

    // 测试夹具：每个入参对应一份独立记录字段，命名参数化反而更难读，局部放行 too_many_arguments。
    #[allow(clippy::too_many_arguments)]
    fn record(
        model: &str,
        account: &str,
        status: u32,
        latency: Option<u64>,
        tokens: u64,
        cost: f64,
        error: Option<&str>,
        age_days: i64,
    ) -> UsageRecord {
        let now = now_ms();
        UsageRecord {
            request_id: String::new(),
            provider_id: account.into(),
            provider_name: format!("{account}-name"),
            app_type: String::new(),
            model: model.into(),
            request_model: None,
            pricing_model: None,
            input_tokens: tokens,
            fresh_input_tokens: None,
            input_token_semantics: None,
            output_tokens: 0,
            cache_read_tokens: 0,
            cache_creation_tokens: 0,
            input_cost_usd: 0.0,
            output_cost_usd: 0.0,
            cache_read_cost_usd: 0.0,
            cache_creation_cost_usd: 0.0,
            cost_multiplier: 1.0,
            pricing_tier: None,
            total_cost_usd: cost,
            latency_ms: latency,
            status_code: status,
            error_message: error.map(str::to_string),
            created_at: now - age_days * 86_400_000,
            data_source: String::new(),
        }
    }

    fn gateway_entry(model: &str, account: &str, status: u32, tokens: u64, age_days: i64) -> Value {
        json!({
            "ts": now_ms() - age_days * 86_400_000,
            "account": account,
            "accountUid": "uid-1",
            "model": model,
            "status": status,
            "promptTokens": tokens,
            "completionTokens": 0,
            "cachedTokens": null,
            "credit": 0.5,
            "endpoint": "/v1/responses",
            "keyId": "k1",
            "keyScope": "unified",
        })
    }

    #[test]
    fn aggregates_by_model_account_and_top_error() {
        let records = vec![
            record("m1", "acc-a", 200, Some(100), 1000, 0.10, None, 1),
            record("m1", "acc-a", 500, Some(300), 2000, 0.20, Some("500 Internal"), 2),
            record("m1", "acc-a", 502, Some(400), 3000, 0.30, Some("500 Internal"), 3),
            record("m2", "acc-b", 200, Some(50), 500, 0.05, None, 1),
            // 超出 30 天窗口，必须被过滤。
            record("m1", "acc-a", 200, Some(999), 9999, 9.99, None, 40),
        ];
        let value = aggregate_quality(&records, 30, now_ms());
        let groups = value["groups"].as_array().unwrap();
        assert_eq!(groups.len(), 2);
        // 按 totalRequests 降序：m1/acc-a 3 条在前。
        assert_eq!(groups[0]["model"], "m1");
        assert_eq!(groups[0]["account"], "acc-a");
        assert_eq!(groups[0]["totalRequests"], 3);
        assert_eq!(groups[0]["successCount"], 1);
        assert_eq!(groups[0]["failedCount"], 2);
        assert_eq!(groups[0]["successRate"], 0.3333);
        assert_eq!(groups[0]["avgLatencyMs"], 267); // (100+300+400)/3 = 266.67 → 267
        assert_eq!(groups[0]["totalTokens"], 6000);
        assert_eq!(groups[0]["estimatedCostUsd"], "0.600000");
        assert_eq!(groups[0]["topError"], "500 Internal");
        assert_eq!(groups[1]["model"], "m2");
        assert!(groups[1]["topError"].is_null());
        // 仅 usage 源时 sources 只含 usage_records。
        assert_eq!(groups[0]["sources"], json!(["usage_records"]));
        assert_eq!(groups[0]["sourceCounts"]["usage_records"], 3);

        let totals = &value["totals"];
        assert_eq!(totals["totalRequests"], 4);
        assert_eq!(totals["failedCount"], 2);
        assert_eq!(totals["totalTokens"], 6500);
        assert_eq!(totals["estimatedCostUsd"], "0.650000");
        assert_eq!(value["sources"], json!(["usage_records"]));
    }

    #[test]
    fn empty_records_yield_empty_groups() {
        let value = aggregate_quality(&[], 30, now_ms());
        assert!(value["groups"].as_array().unwrap().is_empty());
        assert_eq!(value["totals"]["totalRequests"], 0);
        assert_eq!(value["totals"]["estimatedCostUsd"], "0.000000");
        assert!(value["sources"].as_array().unwrap().is_empty());
    }

    #[test]
    fn merges_gateway_logs_into_same_and_separate_groups() {
        // 同一 model×account：usage 与 gateway 合并到一组。
        let records = vec![record("m1", "Jackey", 200, Some(120), 1000, 0.10, None, 1)];
        let gateway = vec![
            gateway_entry("m1", "Jackey", 200, 2000, 1),
            // gateway-only 组（不同账号）：无 latency/error/USD。
            gateway_entry("m2", "other-account", 500, 300, 2),
            // 超窗口的 gateway 行被过滤。
            gateway_entry("m3", "old", 200, 1, 40),
        ];
        let value = aggregate_quality_with_gateway(&records, &gateway, 30, now_ms());
        let groups = value["groups"].as_array().unwrap();
        // m1/Jackey 与 m2/other-account 两组（m3 超窗剔除）。
        assert_eq!(groups.len(), 2);

        let merged = groups
            .iter()
            .find(|g| g["model"] == "m1" && g["account"] == "Jackey")
            .expect("同键必须合并");
        assert_eq!(merged["totalRequests"], 2);
        assert_eq!(merged["sourceCounts"]["usage_records"], 1);
        assert_eq!(merged["sourceCounts"]["gateway_logs"], 1);
        assert_eq!(merged["sources"], json!(["usage_records", "gateway_logs"]));
        // 成本只来自 usage 源（gateway credit 不换算 USD）。
        assert_eq!(merged["estimatedCostUsd"], "0.100000");
        // 延迟只来自 usage 源（gateway 流水无 latencyMs）。
        assert_eq!(merged["avgLatencyMs"], 120);

        let gateway_only = groups
            .iter()
            .find(|g| g["model"] == "m2")
            .expect("gateway-only 组存在");
        assert_eq!(gateway_only["totalRequests"], 1);
        assert_eq!(gateway_only["failedCount"], 1);
        assert_eq!(gateway_only["sources"], json!(["gateway_logs"]));
        assert_eq!(gateway_only["avgLatencyMs"], 0);
        assert!(gateway_only["topError"].is_null());
        assert_eq!(gateway_only["estimatedCostUsd"], "0.000000");

        assert_eq!(value["sourceCounts"]["usage_records"], 1);
        assert_eq!(value["sourceCounts"]["gateway_logs"], 2);
        assert_eq!(value["sources"], json!(["usage_records", "gateway_logs"]));
    }
}
