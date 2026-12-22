//! 使用量统计 —— 过滤、`overview` 聚合与 `logs` 分页。
//!
//! 所有聚合都基于 `records.json` 快照（同步时由扫描器写入），本模块只读不写。
//! 出参字段名 / 形状严格对齐前端 `src/lib/api/usage-stats.ts` 的接口：
//! 金额一律 6 位小数字符串，比率为 0–1 的数字。

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::usage_stats_model::{
    money6, ms_to_date_string, opt_i64_any, opt_str_any, UsageRecord, UsageStore,
};

/// 按查询条件过滤记录（overview 与 logs 共用）。
///
/// 支持键（camelCase 优先，snake_case 兜底）：
/// `startDate/start_date`、`endDate/end_date`（毫秒时间戳，闭区间）、
/// `appType/app_type`、`providerName/provider_name`、`model`（大小写不敏感精确匹配）、
/// `statusCode/status_code`。
pub(crate) fn filter_records(records: &[UsageRecord], query: &Value) -> Vec<UsageRecord> {
    let start = opt_i64_any(query, &["startDate", "start_date"]);
    let end = opt_i64_any(query, &["endDate", "end_date"]);
    let app_type = opt_str_any(query, &["appType", "app_type"]).map(str::to_lowercase);
    let provider_name = opt_str_any(query, &["providerName", "provider_name"]).map(str::to_lowercase);
    let model = opt_str_any(query, &["model"]).map(str::to_lowercase);
    // 特殊约定：-1 = 成功（statusCode < 400），-2 = 失败（>= 400）；其余按精确状态码匹配。
    let status_code = opt_i64_any(query, &["statusCode", "status_code"]);

    records
        .iter()
        .filter(|r| {
            if let Some(start) = start {
                if r.created_at < start {
                    return false;
                }
            }
            if let Some(end) = end {
                if r.created_at > end {
                    return false;
                }
            }
            if let Some(app_type) = &app_type {
                if &r.app_type.to_lowercase() != app_type {
                    return false;
                }
            }
            if let Some(provider_name) = &provider_name {
                if &r.provider_name.to_lowercase() != provider_name {
                    return false;
                }
            }
            if let Some(model) = &model {
                if r.model.to_lowercase() != *model {
                    return false;
                }
            }
            if let Some(code) = status_code {
                let matched = match code {
                    -1 => r.status_code < 400,
                    -2 => r.status_code >= 400,
                    other => r.status_code as i64 == other,
                };
                if !matched {
                    return false;
                }
            }
            true
        })
        .cloned()
        .collect()
}

/// `overview` 入口：`{ startDate?, endDate?, appType?, providerName?, model? }`。
pub(crate) fn build_overview(store: &UsageStore, payload: Value) -> Result<Value, String> {
    let snapshot = store.load_records();
    let all = &snapshot.records;
    let filtered = filter_records(all, &payload);

    // ---- summary ----
    let mut total_cost = 0.0f64;
    let mut total_input = 0u64;
    let mut total_output = 0u64;
    let mut total_cache_creation = 0u64;
    let mut total_cache_read = 0u64;
    let mut success_count = 0u64;
    for r in &filtered {
        total_cost += r.total_cost_usd;
        total_input += r.input_tokens;
        total_output += r.output_tokens;
        total_cache_creation += r.cache_creation_tokens;
        total_cache_read += r.cache_read_tokens;
        if r.status_code < 400 {
            success_count += 1;
        }
    }
    let total_requests = filtered.len() as u64;
    let real_total_tokens =
        total_input + total_output + total_cache_creation + total_cache_read;
    let success_rate = rate(success_count, total_requests);
    let cacheable_input = total_input + total_cache_creation + total_cache_read;
    let cache_hit_rate = rate(total_cache_read, cacheable_input);

    // ---- daily（按本地日期升序）----
    let mut daily_map: BTreeMap<String, DailyAcc> = BTreeMap::new();
    for r in &filtered {
        let date = ms_to_date_string(r.created_at);
        let acc = daily_map.entry(date.clone()).or_insert_with(|| DailyAcc {
            date,
            ..Default::default()
        });
        acc.request_count += 1;
        acc.total_cost += r.total_cost_usd;
        acc.input += r.input_tokens;
        acc.output += r.output_tokens;
        acc.cache_creation += r.cache_creation_tokens;
        acc.cache_read += r.cache_read_tokens;
        acc.total_tokens +=
            r.input_tokens + r.output_tokens + r.cache_creation_tokens + r.cache_read_tokens;
    }
    let daily: Vec<Value> = daily_map
        .into_values()
        .map(|d| {
            json!({
                "date": d.date,
                "requestCount": d.request_count,
                "totalCost": money6(d.total_cost),
                "totalTokens": d.total_tokens,
                "totalInputTokens": d.input,
                "totalOutputTokens": d.output,
                "totalCacheCreationTokens": d.cache_creation,
                "totalCacheReadTokens": d.cache_read,
            })
        })
        .collect();

    // ---- providers（按成本降序）----
    let mut provider_map: BTreeMap<String, ProviderAcc> = BTreeMap::new();
    for r in &filtered {
        let acc = provider_map.entry(r.provider_id.clone()).or_insert_with(|| ProviderAcc {
            provider_id: r.provider_id.clone(),
            app_type: r.app_type.clone(),
            provider_name: r.provider_name.clone(),
            ..Default::default()
        });
        acc.request_count += 1;
        acc.total_cost += r.total_cost_usd;
        acc.total_tokens +=
            r.input_tokens + r.output_tokens + r.cache_creation_tokens + r.cache_read_tokens;
        acc.cache_read += r.cache_read_tokens;
        acc.cacheable_input += r.input_tokens + r.cache_creation_tokens + r.cache_read_tokens;
        if r.status_code < 400 {
            acc.success_count += 1;
        }
        if let Some(latency) = r.latency_ms {
            acc.latency_sum += latency;
            acc.latency_count += 1;
        }
    }
    let mut providers: Vec<ProviderAcc> = provider_map.into_values().collect();
    providers.sort_by(|a, b| {
        b.total_cost
            .partial_cmp(&a.total_cost)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.provider_id.cmp(&b.provider_id))
    });
    let providers_json: Vec<Value> = providers
        .iter()
        .map(|p| {
            json!({
                "providerId": p.provider_id,
                "appType": p.app_type,
                "providerName": p.provider_name,
                "requestCount": p.request_count,
                "totalTokens": p.total_tokens,
                "totalCost": money6(p.total_cost),
                "successRate": rate(p.success_count, p.request_count),
                "avgLatencyMs": p.latency_sum.checked_div(p.latency_count).unwrap_or(0),
                "cacheReadTokens": p.cache_read,
                "cacheableInputTokens": p.cacheable_input,
            })
        })
        .collect();

    // ---- models（按成本降序）----
    let mut model_map: BTreeMap<String, ModelAcc> = BTreeMap::new();
    for r in &filtered {
        let acc = model_map.entry(r.model.clone()).or_insert_with(|| ModelAcc {
            model: r.model.clone(),
            ..Default::default()
        });
        acc.request_count += 1;
        acc.total_cost += r.total_cost_usd;
        acc.total_tokens +=
            r.input_tokens + r.output_tokens + r.cache_creation_tokens + r.cache_read_tokens;
        acc.cache_read += r.cache_read_tokens;
        acc.cacheable_input += r.input_tokens + r.cache_creation_tokens + r.cache_read_tokens;
        if r.status_code < 400 {
            acc.success_count += 1;
        }
    }
    let mut models: Vec<ModelAcc> = model_map.into_values().collect();
    models.sort_by(|a, b| {
        b.total_cost
            .partial_cmp(&a.total_cost)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.model.cmp(&b.model))
    });
    let models_json: Vec<Value> = models
        .iter()
        .map(|m| {
            let avg = if m.request_count > 0 {
                m.total_cost / m.request_count as f64
            } else {
                0.0
            };
            json!({
                "model": m.model,
                "requestCount": m.request_count,
                "totalTokens": m.total_tokens,
                "totalCost": money6(m.total_cost),
                "avgCostPerRequest": money6(avg),
                "successRate": rate(m.success_count, m.request_count),
                "cacheReadTokens": m.cache_read,
                "cacheableInputTokens": m.cacheable_input,
            })
        })
        .collect();

    // ---- appTypes：始终基于全量快照（筛选后选项不应消失），排序去重 ----
    let mut app_types: Vec<String> = all
        .iter()
        .map(|r| r.app_type.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    app_types.sort();

    // ---- firstDate / lastSync ----
    let first_date = all
        .iter()
        .map(|r| r.created_at)
        .min()
        .map(ms_to_date_string);
    let last_sync = if all.is_empty() {
        None
    } else {
        snapshot.last_sync
    };

    Ok(json!({
        "summary": {
            "totalRequests": total_requests,
            "totalCost": money6(total_cost),
            "totalInputTokens": total_input,
            "totalOutputTokens": total_output,
            "totalCacheCreationTokens": total_cache_creation,
            "totalCacheReadTokens": total_cache_read,
            "successRate": success_rate,
            "realTotalTokens": real_total_tokens,
            "cacheHitRate": cache_hit_rate,
        },
        "daily": daily,
        "providers": providers_json,
        "models": models_json,
        "appTypes": app_types,
        "firstDate": first_date,
        "lastSync": last_sync,
    }))
}

/// `logs` 入口：`{ filters?, page?, pageSize? }` 或 `{ filters?, offset?, limit? }`
/// → `{ data, total, page, pageSize, offset, limit, hasMore }`（page/pageSize 旧契约不变）。
pub(crate) fn build_logs(store: &UsageStore, payload: Value) -> Result<Value, String> {
    let snapshot = store.load_records();

    let filters = payload
        .get("filters")
        .and_then(|f| f.as_object())
        .cloned()
        .unwrap_or_default();
    let query = Value::Object(filters);
    let mut filtered = filter_records(&snapshot.records, &query);
    // 按创建时间倒序，同时间按 requestId 倒序保证稳定。
    filtered.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.request_id.cmp(&a.request_id))
    });

    let total = filtered.len() as u64;
    // A6：limit 与 pageSize 同义（limit 优先）；默认 20、clamp 1..=200。
    let page_size = opt_i64_any(&payload, &["limit", "pageSize", "page_size"])
        .unwrap_or(20)
        .clamp(1, 200) as u64;

    // 两种分页口径：显式 offset（0 基）优先；否则 page/pageSize（1 基，旧契约保持不变）。
    let (start, page, offset) = if let Some(offset_raw) = opt_i64_any(&payload, &["offset"]) {
        let offset = offset_raw.max(0) as u64;
        let start = offset as usize;
        let page = offset / page_size + 1;
        (start, page, offset)
    } else {
        let page = opt_i64_any(&payload, &["page"]).unwrap_or(1).max(1) as u64;
        let offset = (page - 1) * page_size;
        (offset as usize, page, offset)
    };

    let end = (start + page_size as usize).min(filtered.len());
    let page_records = if start >= filtered.len() {
        Vec::new()
    } else {
        filtered[start..end].to_vec()
    };
    // hasMore：本页之后是否还有记录（越界页恒为 false）。
    let has_more = (start as u64) + page_size < total;

    let data: Vec<Value> = page_records.iter().map(record_to_json).collect();

    Ok(json!({
        "data": data,
        "total": total,
        "page": page,
        "pageSize": page_size,
        "offset": offset,
        "limit": page_size,
        "hasMore": has_more,
    }))
}

/// 记录 → 前端 `RequestLog` JSON（成本为 6 位字符串）。
fn record_to_json(r: &UsageRecord) -> Value {
    json!({
        "requestId": r.request_id,
        "providerId": r.provider_id,
        "providerName": r.provider_name,
        "appType": r.app_type,
        "model": r.model,
        "requestModel": r.request_model,
        "pricingModel": r.pricing_model,
        "inputTokens": r.input_tokens,
        "freshInputTokens": r.fresh_input_tokens,
        "outputTokens": r.output_tokens,
        "cacheReadTokens": r.cache_read_tokens,
        "cacheCreationTokens": r.cache_creation_tokens,
        "inputCostUsd": money6(r.input_cost_usd),
        "outputCostUsd": money6(r.output_cost_usd),
        "cacheReadCostUsd": money6(r.cache_read_cost_usd),
        "cacheCreationCostUsd": money6(r.cache_creation_cost_usd),
        "totalCostUsd": money6(r.total_cost_usd),
        "latencyMs": r.latency_ms,
        "statusCode": r.status_code,
        "errorMessage": r.error_message,
        "createdAt": r.created_at,
        "dataSource": r.data_source,
    })
}

/// 0–1 比率，保留 4 位小数避免浮点噪音；分母为 0 时返回 0。
fn rate(numerator: u64, denominator: u64) -> f64 {
    if denominator == 0 {
        return 0.0;
    }
    let r = numerator as f64 / denominator as f64;
    (r * 10000.0).round() / 10000.0
}

#[derive(Default)]
struct DailyAcc {
    date: String,
    request_count: u64,
    total_cost: f64,
    total_tokens: u64,
    input: u64,
    output: u64,
    cache_creation: u64,
    cache_read: u64,
}

#[derive(Default)]
struct ProviderAcc {
    provider_id: String,
    app_type: String,
    provider_name: String,
    request_count: u64,
    total_tokens: u64,
    total_cost: f64,
    success_count: u64,
    latency_sum: u64,
    latency_count: u64,
    cache_read: u64,
    cacheable_input: u64,
}

#[derive(Default)]
struct ModelAcc {
    model: String,
    request_count: u64,
    total_tokens: u64,
    total_cost: f64,
    success_count: u64,
    cache_read: u64,
    cacheable_input: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::usage_stats_model::{RecordsSnapshot, UsageRecord};

    fn rec(id: &str, app: &str, model: &str, created_at: i64, cost: f64, status: u32) -> UsageRecord {
        UsageRecord {
            request_id: id.into(),
            provider_id: format!("{app}-sessions"),
            provider_name: format!("{app} 会话日志"),
            app_type: app.into(),
            model: model.into(),
            request_model: None,
            pricing_model: None,
            input_tokens: 100,
            fresh_input_tokens: Some(100),
            output_tokens: 50,
            cache_read_tokens: 20,
            cache_creation_tokens: 10,
            input_cost_usd: cost * 0.5,
            output_cost_usd: cost * 0.5,
            cache_read_cost_usd: 0.0,
            cache_creation_cost_usd: 0.0,
            total_cost_usd: cost,
            latency_ms: Some(120),
            status_code: status,
            error_message: None,
            created_at,
            data_source: "test".into(),
        }
    }

    fn seed_store(store: &UsageStore, records: Vec<UsageRecord>) {
        store
            .save_records(&RecordsSnapshot {
                version: 1,
                last_sync: Some(1_700_000_000_000),
                records,
            })
            .unwrap();
    }

    #[test]
    fn overview_empty_store_returns_zero_shape() {
        let dir = tempfile::tempdir().unwrap();
        let store = UsageStore::new(dir.path());
        let value = build_overview(&store, json!({})).unwrap();
        let summary = value.get("summary").unwrap();
        assert_eq!(summary.get("totalRequests").unwrap(), &json!(0));
        assert_eq!(summary.get("totalCost").unwrap(), &json!("0.000000"));
        assert_eq!(summary.get("successRate").unwrap(), &json!(0.0));
        assert_eq!(value.get("daily").unwrap().as_array().unwrap().len(), 0);
        assert_eq!(value.get("providers").unwrap().as_array().unwrap().len(), 0);
        assert_eq!(value.get("models").unwrap().as_array().unwrap().len(), 0);
        assert_eq!(value.get("appTypes").unwrap().as_array().unwrap().len(), 0);
        assert!(value.get("firstDate").unwrap().is_null());
        assert!(value.get("lastSync").unwrap().is_null());
    }

    #[test]
    fn overview_filters_and_aggregates() {
        let dir = tempfile::tempdir().unwrap();
        let store = UsageStore::new(dir.path());
        seed_store(
            &store,
            vec![
                rec("r1", "claude-code", "claude-sonnet-4-6", 1_700_000_000_000, 1.0, 200),
                rec("r2", "claude-code", "claude-sonnet-4-6", 1_700_000_001_000, 2.0, 200),
                rec("r3", "codex", "gpt-4o", 1_700_000_002_000, 3.0, 500),
            ],
        );

        // 全量：3 条、成本 6、成功率 2/3。
        let all = build_overview(&store, json!({})).unwrap();
        assert_eq!(all["summary"]["totalRequests"], json!(3));
        assert_eq!(all["summary"]["totalCost"], json!("6.000000"));
        assert_eq!(all["summary"]["successRate"], json!(0.6667));
        assert_eq!(all["appTypes"].as_array().unwrap().len(), 2);
        assert!(all["firstDate"].is_string());
        assert_eq!(all["lastSync"], json!(1_700_000_000_000_i64));

        // appType 过滤。
        let claude = build_overview(&store, json!({"appType": "claude-code"})).unwrap();
        assert_eq!(claude["summary"]["totalRequests"], json!(2));
        assert_eq!(claude["summary"]["totalCost"], json!("3.000000"));
        assert_eq!(claude["providers"].as_array().unwrap().len(), 1);
        assert_eq!(claude["models"].as_array().unwrap().len(), 1);

        // model 过滤（大小写不敏感）。
        let by_model = build_overview(&store, json!({"model": "GPT-4O"})).unwrap();
        assert_eq!(by_model["summary"]["totalRequests"], json!(1));
        assert_eq!(by_model["summary"]["totalCost"], json!("3.000000"));

        // 时间范围过滤（闭区间）。
        let by_time = build_overview(
            &store,
            json!({"startDate": 1_700_000_001_000_i64, "endDate": 1_700_000_001_000_i64}),
        )
        .unwrap();
        assert_eq!(by_time["summary"]["totalRequests"], json!(1));
    }

    #[test]
    fn logs_pagination_filters_and_order() {
        let dir = tempfile::tempdir().unwrap();
        let store = UsageStore::new(dir.path());
        seed_store(
            &store,
            vec![
                rec("r1", "claude-code", "m1", 1000, 1.0, 200),
                rec("r2", "claude-code", "m1", 2000, 1.0, 200),
                rec("r3", "codex", "m2", 3000, 1.0, 500),
                rec("r4", "codex", "m2", 4000, 1.0, 200),
            ],
        );

        let page1 = build_logs(&store, json!({"page": 1, "pageSize": 2})).unwrap();
        assert_eq!(page1["total"], json!(4));
        assert_eq!(page1["page"], json!(1));
        assert_eq!(page1["pageSize"], json!(2));
        assert_eq!(page1["data"].as_array().unwrap().len(), 2);
        // 倒序：最新在前。
        assert_eq!(page1["data"][0]["requestId"], json!("r4"));

        // 越界页返回空 data，total 不变。
        let far = build_logs(&store, json!({"page": 99, "pageSize": 2})).unwrap();
        assert_eq!(far["data"].as_array().unwrap().len(), 0);
        assert_eq!(far["total"], json!(4));

        // statusCode 精确过滤。
        let errors = build_logs(&store, json!({"filters": {"statusCode": 500}})).unwrap();
        assert_eq!(errors["total"], json!(1));
        assert_eq!(errors["data"][0]["requestId"], json!("r3"));

        // -1 成功 / -2 失败区间过滤。
        let ok_only = build_logs(&store, json!({"filters": {"statusCode": -1}})).unwrap();
        assert_eq!(ok_only["total"], json!(3));
        let err_only = build_logs(&store, json!({"filters": {"statusCode": -2}})).unwrap();
        assert_eq!(err_only["total"], json!(1));
        assert_eq!(err_only["data"][0]["requestId"], json!("r3"));

        // pageSize 上限 200。
        let big = build_logs(&store, json!({"pageSize": 9999})).unwrap();
        assert_eq!(big["pageSize"], json!(200));

        // 出口成本为字符串。
        let first = build_logs(&store, json!({"page": 1, "pageSize": 1})).unwrap();
        assert!(first["data"][0]["totalCostUsd"].is_string());

        // A6：page 模式也回 offset/limit/hasMore（旧字段不变）。
        assert_eq!(page1["offset"], json!(0));
        assert_eq!(page1["limit"], json!(2));
        assert_eq!(page1["hasMore"], json!(true));
        let last_page = build_logs(&store, json!({"page": 2, "pageSize": 2})).unwrap();
        assert_eq!(last_page["hasMore"], json!(false));

        // A6：offset/limit 模式（0 基），与 page 口径一致。
        let off = build_logs(&store, json!({"offset": 2, "limit": 2})).unwrap();
        assert_eq!(off["offset"], json!(2));
        assert_eq!(off["limit"], json!(2));
        assert_eq!(off["page"], json!(2));
        assert_eq!(off["hasMore"], json!(false));
        assert_eq!(off["data"].as_array().unwrap().len(), 2);
        // 倒序下 offset=2 取第 3、4 条（r2、r1）。
        assert_eq!(off["data"][0]["requestId"], json!("r2"));
    }
}
